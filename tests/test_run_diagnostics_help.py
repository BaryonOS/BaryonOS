"""FR-A10: host checks of the diagnostics/help build opt-in.

These tests never claim a guest run. The native evidence is
tools/run_diagnostics_help.py --smoke.
"""
import os
import sys
import json
import io
import importlib.util
import tempfile
from contextlib import ExitStack, redirect_stdout
from pathlib import Path
import unittest
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import build
import build_materiaal
import run_diagnostics_help as runner


class FormatAppOptIn(unittest.TestCase):
    def test_diagnostics_app_requires_the_window_session_probe_kernel(self):
        # NOS_FORMAT_APP chooses a binary; kernel_feature chooses the image
        # profile. None is the valid normal/default profile, not a missing arg.
        for kernel in (None, "native-window-session", "native-window-session-hidpi-probe"):
            with self.subTest(kernel=kernel), \
                    patch.dict(os.environ, {"NOS_FORMAT_APP": "diagnostics-help"}), \
                    patch.object(build, "source_hash", return_value="0" * 64), \
                    patch.object(build, "ensure_lockfile"), \
                    patch.object(build_materiaal, "build_users", return_value=({}, {"apps": []})), \
                    patch.object(build, "run_logged") as run_logged:
                with self.assertRaisesRegex(ValueError, "NOS_FORMAT_APP.*native-window-session-probe"):
                    build.build(None, kernel)
                run_logged.assert_not_called()

    def test_unknown_app_selector_is_refused_for_the_valid_probe_profile(self):
        with patch.dict(os.environ, {"NOS_FORMAT_APP": "unsupported-app"}), \
                patch.object(build, "source_hash", return_value="0" * 64), \
                patch.object(build, "ensure_lockfile"), \
                patch.object(build_materiaal, "build_users", return_value=({}, {"apps": []})), \
                patch.object(build, "run_logged") as run_logged:
            with self.assertRaisesRegex(ValueError, "NOS_FORMAT_APP.*native-window-session-probe"):
                build.build("desktop-mode", "native-window-session-probe")
            run_logged.assert_not_called()

    def test_runner_targets_the_diagnostics_binary(self):
        self.assertEqual(runner.ELF.name, "diagnostics-help-app.elf")
        self.assertTrue(runner.MANIFEST.is_file())


class NativeBuilderFlags(unittest.TestCase):
    def test_overridden_variable_names_are_reported_without_their_values(self):
        path = runner.MANIFEST.parent / "build.py"
        spec = importlib.util.spec_from_file_location("diagnostics_app_builder", path)
        builder = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(builder)
        expected_flags = None
        for names in ((), ("RUSTFLAGS",), ("CARGO_ENCODED_RUSTFLAGS",),
                      ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS")):
            with self.subTest(names=names):
                env = {"PATH": "host-fixture", **{name: "private-value-not-for-logs" for name in names}}
                output = io.StringIO()
                with patch.object(builder, "toolchain_environment", return_value=env), \
                        patch.object(builder, "path_remaps", return_value=[]), \
                        patch.object(builder.subprocess, "check_output", return_value=json.dumps({
                            "packages": [{"source": None, "manifest_path": str(path.with_name("Cargo.toml")),
                                          "targets": []}]})) as metadata, \
                        patch.object(builder.subprocess, "run", return_value=Mock(returncode=0)) as run, \
                        patch.object(sys, "argv", [str(path), "clippy"]), redirect_stdout(output):
                    self.assertEqual(builder.main(), 0)
                    self.assertFalse({"RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS"} & metadata.call_args.kwargs["env"].keys())
                report = json.loads(output.getvalue())
                self.assertEqual(report["overridden_rustflag_variables"], list(names))
                self.assertNotIn("private-value-not-for-logs", output.getvalue())
                flags = run.call_args.kwargs["env"]["CARGO_ENCODED_RUSTFLAGS"]
                if expected_flags is None:
                    expected_flags = flags
                self.assertEqual(flags, expected_flags, "ambient flags must not change the pinned ABI/scalar build")
                self.assertIn("target-feature=-sse,-sse2,-sse3,-ssse3,-sse4.1,-sse4.2,-avx,-avx2", flags)
                self.assertNotIn("link-arg=-T", flags)
                command = run.call_args.args[0]
                self.assertEqual(command[command.index("--") + 1:],
                                 ["-C", f"link-arg=-T{path.parent / 'linker.ld'}", "-D", "warnings"])
                self.assertNotIn("private-value-not-for-logs", flags)


class AttemptReports(unittest.TestCase):
    """Host setup fault injection only; no simulated guest success evidence."""

    def test_setup_errors_replace_an_old_success_and_preserve_attempt_failure(self):
        guest_stages = ("qmp-init", "guest-exit", "qmp-close", "process-cleanup")
        for stage in ("source", "validation", "frames", "firmware", "volume", "qemu", "spawn", *guest_stages):
            with self.subTest(stage=stage), tempfile.TemporaryDirectory(dir=runner.ROOT) as temp:
                root = Path(temp)
                build_dir = root / "build"
                build_dir.mkdir()
                (build_dir / "esp").mkdir()
                report_path = build_dir / "diagnostics-help-report.json"
                report_path.write_text(json.dumps({"passed": True, "old_success": True}))
                inputs = {}
                for name in ("code", "vars", "bios", "vga", "qemu"):
                    inputs[name] = root / name
                    inputs[name].write_bytes(b"host setup fault fixture; never booted")
                manifest = {"format_app": {"name": "diagnostics-help-app", "sha256": "1" * 64, "elf": {}}}

                def check_failure_report_before_setup(*_):
                    report = json.loads(report_path.read_text())
                    self.assertFalse(report["passed"])
                    self.assertNotIn("old_success", report)
                    if stage == "source":
                        raise ValueError("injected source failure")
                    return "0" * 64

                def host_frames(_):
                    if stage == "frames":
                        raise ValueError("injected host frame failure")
                    return {name: (b"", "2" * 64) for name in ("help", "diagnostics", "system")}

                def create_volume(path, _):
                    path.write_bytes(b"host volume fixture; never booted")

                process = Mock(returncode=2)
                process.poll.return_value = 2
                control = Mock(trace=[{"host_test_only": True}])
                if stage == "qmp-close":
                    control.close.side_effect = OSError("injected QMP close failure")
                if stage == "process-cleanup":
                    process.poll.return_value = None
                    process.wait.side_effect = OSError("injected process cleanup failure")
                with ExitStack() as stack:
                    for target, options in (
                        ("BUILD", {"new": build_dir}),
                        ("environment", {"return_value": {"PATH": "host-fixture"}}),
                        ("source_hash", {"side_effect": check_failure_report_before_setup}),
                        ("validate_build", {"side_effect": ValueError("injected build failure")}
                         if stage == "validation" else {"return_value": manifest}),
                        ("firmware", {"return_value": (inputs["code"], inputs["vars"])}),
                        ("host_frames", {"side_effect": host_frames}),
                        ("check_esp", {}),
                        ("check_image", {"side_effect": ValueError("injected image failure")} if stage == "volume" else {}),
                        ("readonly_bytes", {"return_value": 64}),
                        ("qemu_machine", {"return_value": "pc-q35-8.2"}),
                        ("qemu_accel", {"return_value": "tcg"}),
                    ):
                        stack.enter_context(patch.object(runner, target, **options))
                    stack.enter_context(patch.object(runner.shutil, "which", return_value=str(inputs["qemu"])))
                    stack.enter_context(patch.object(runner.volume_disk, "create_image", side_effect=create_volume))
                    spawn = stack.enter_context(patch.object(runner.subprocess, "Popen",
                        **({"return_value": process} if stage in guest_stages else
                           {"side_effect": OSError("injected spawn failure")})))
                    stack.enter_context(patch.object(runner, "InputTimedQmp",
                        **({"side_effect": RuntimeError("injected QMP setup failure")}
                           if stage in ("qmp-init", "process-cleanup") else {"return_value": control})))
                    stack.enter_context(patch.object(runner.subprocess, "check_output", return_value="3" * 40 + "\n"))
                    if stage == "firmware":
                        inputs["code"].unlink()
                    if stage == "qemu":
                        inputs["qemu"].unlink()
                    report = runner.run(timeout=30, bios_rom=inputs["bios"], vga_rom=inputs["vga"])
                self.assertFalse(report["passed"])
                self.assertNotIn("old_success", report)
                self.assertIn("error", report)
                self.assertEqual(json.loads(report_path.read_text()), report)
                self.assertEqual(Path(report["run_directory"]).parent, Path("run"))
                self.assertNotIn(str(build_dir), json.dumps(report))
                self.assertEqual(json.loads((build_dir / report["run_directory"] / "result.json").read_text()), report)
                if "command" in report:
                    self.assertEqual(spawn.call_args.args[0][0], str(inputs["qemu"]))
                    self.assertEqual(report["command"], ["qemu", *spawn.call_args.args[0][1:]])
                self.assertEqual(spawn.call_count, int(stage == "spawn" or stage in guest_stages))
                if stage in guest_stages:
                    self.assertEqual(report["raw_qemu_exit"], 2)
                if stage in ("guest-exit", "qmp-close"):
                    self.assertIn("QEMU exited 2", report["error"])
                    self.assertEqual(report["qmp_trace"], control.trace)
                if stage in ("qmp-close", "process-cleanup"):
                    self.assertTrue(report["cleanup_errors"])

    def test_bad_timeout_also_invalidates_the_previous_success(self):
        with tempfile.TemporaryDirectory(dir=runner.ROOT) as temp:
            build_dir = Path(temp)
            path = build_dir / "diagnostics-help-report.json"
            path.write_text('{"passed": true}')
            with patch.object(runner, "BUILD", build_dir):
                report = runner.run(timeout=1, bios_rom=build_dir / "missing", vga_rom=build_dir / "missing")
            self.assertFalse(report["passed"])
            self.assertIn("Timeout", report["error"])
            self.assertEqual(json.loads(path.read_text()), report)


if __name__ == "__main__":
    unittest.main()
