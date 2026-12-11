"""FR-A10: host checks of the diagnostics/help build opt-in.

These tests never claim a guest run. The native evidence is
tools/run_diagnostics_help.py --smoke.
"""
import os
import sys
import json
import tempfile
from contextlib import ExitStack
from pathlib import Path
import unittest
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import build
import run_diagnostics_help as runner


class FormatAppOptIn(unittest.TestCase):
    def test_other_profiles_are_refused_before_building(self):
        with patch.dict(os.environ, {"NOS_FORMAT_APP": "diagnostics-help"}), \
                patch.object(build, "source_hash", return_value="0" * 64), \
                patch.object(build, "ensure_lockfile"), \
                patch.object(build, "run_logged") as run_logged:
            with self.assertRaisesRegex(ValueError, "NOS_FORMAT_APP"):
                build.build(None, None)
            run_logged.assert_not_called()

    def test_runner_targets_the_diagnostics_binary(self):
        self.assertEqual(runner.ELF.name, "diagnostics-help-app.elf")
        self.assertTrue(runner.MANIFEST.is_file())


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
                    return {name: (b"", "2" * 64) for name in ("help", "diagnostics")}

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
                self.assertEqual(json.loads((Path(report["run_directory"]) / "result.json").read_text()), report)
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
