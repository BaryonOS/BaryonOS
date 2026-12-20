"""FR-A05 interim: host checks of the download-portal build opt-in.

These tests never claim a guest run. The native evidence is
tools/run_download_portal.py --smoke.
"""
import os
import sys
import json
import subprocess
import tempfile
from contextlib import contextmanager, ExitStack
from pathlib import Path
import unittest
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import build
import run_download_portal as runner


class FormatAppOptIn(unittest.TestCase):
    def test_portal_in_a_non_probe_kernel_is_refused_before_building(self):
        with patch.dict(os.environ, {"NOS_FORMAT_APP": "download-portal"}), \
                patch.object(build, "source_hash", return_value="0" * 64), \
                patch.object(build, "ensure_lockfile"), \
                patch.object(build, "run_logged") as run_logged:
            with self.assertRaises(ValueError) as refused:
                build.build(None, None)
            self.assertEqual(
                str(refused.exception),
                "NOS_FORMAT_APP must be one of ['diagnostics-help', 'download-portal', "
                "'image-viewer', 'table-editor'] and requires --kernel-feature native-window-session-probe",
            )
            run_logged.assert_not_called()

    def test_runner_selects_the_portal_build_inputs(self):
        self.assertEqual(runner.ELF.name, "download-portal-app.elf")
        self.assertTrue(runner.MANIFEST.is_file())

    def test_run_validation_refuses_a_missing_portal_binary(self):
        frozen = "f" * 64
        manifest = {"kernel_feature": runner.FEATURE, "loader_feature": "desktop-mode",
                    "source_sha256": frozen, "source_fingerprint_version": 3}
        with tempfile.TemporaryDirectory(dir=runner.ROOT) as temporary, \
                patch.object(runner, "BUILD", Path(temporary)), \
                patch.object(runner, "ELF", Path(temporary) / "missing.elf"), \
                patch.object(runner, "check_esp") as check_esp:
            (Path(temporary) / "manifest.json").write_text(json.dumps(manifest))
            with self.assertRaisesRegex(ValueError, "Missing/nonregular FPU artifact"):
                runner.validate_build(frozen)
            check_esp.assert_not_called()


class FailedRunReports(unittest.TestCase):
    """Host failure injection only: no emulated execution or guest evidence."""

    @contextmanager
    def setup_case(self):
        with tempfile.TemporaryDirectory(dir=runner.ROOT) as temporary, ExitStack() as stack:
            directory = Path(temporary)
            (directory / "esp").mkdir()
            for name in ("qemu", "code", "vars", "bios", "vga"):
                (directory / name).write_bytes(b"mock host input")
            latest = directory / "download-portal-report.json"
            latest.write_text(json.dumps({"passed": True, "old_result": True}))
            manifest = {"format_app": {"name": "download-portal-app", "sha256": "a" * 64,
                                       "elf": {}}}
            defaults = {
                "BUILD": directory, "source_hash": Mock(return_value="f" * 64),
                "validate_build": Mock(return_value=manifest),
                "environment": Mock(return_value={"PATH": "mock-path"}),
                "firmware": Mock(return_value=(directory / "code", directory / "vars")),
                "host_frames": Mock(return_value={"open": (b"", "b" * 64),
                                                   "denied": (b"", "c" * 64)}),
                "check_esp": Mock(), "check_image": Mock(), "readonly_bytes": Mock(return_value=1),
                "qemu_machine": Mock(return_value="pc"), "qemu_accel": Mock(return_value="tcg"),
            }
            for name, value in defaults.items():
                stack.enter_context(patch.object(runner, name, value))
            which = stack.enter_context(patch.object(runner.shutil, "which", return_value=str(directory / "qemu")))
            create = stack.enter_context(patch.object(runner.volume_disk, "create_image"))
            stack.enter_context(patch.object(runner.subprocess, "check_output", return_value="1" * 40 + "\n"))
            popen = stack.enter_context(patch.object(runner.subprocess, "Popen",
                                                   side_effect=AssertionError("unexpected QEMU start in host failure test")))
            yield directory, latest, defaults, which, create, popen

    def assert_failed_report(self, directory, latest):
        caught = None
        try:
            report = runner.run(timeout=60, bios_rom=directory / "bios", vga_rom=directory / "vga")
        except Exception as error:
            caught = error
            report = None
        published = json.loads(latest.read_text())
        self.assertFalse(published["passed"], f"stale passing report after {caught!r}")
        self.assertIsNone(caught, f"setup failure escaped the report boundary: {caught!r}")
        self.assertEqual(report, published)
        self.assertNotIn("old_result", report)
        self.assertEqual(Path(report["run_directory"]).parent, Path("run"))
        self.assertNotIn(str(directory), json.dumps(report))
        self.assertEqual(json.loads((directory / report["run_directory"] / "result.json").read_text()), report)
        self.assertIsNone(report.get("raw_qemu_exit"))
        self.assertEqual(report["qmp_trace"], [])
        return report

    def test_host_render_failure_replaces_previous_pass(self):
        failures = [subprocess.CalledProcessError(101, ["cargo", "test"]),
                    subprocess.TimeoutExpired(["cargo", "test"], 300),
                    ValueError("Wrong host frame dimensions")]
        for failure in failures:
            with self.subTest(failure=type(failure).__name__), self.setup_case() as case:
                directory, latest, mocks, _, _, popen = case
                mocks["host_frames"].side_effect = failure
                report = self.assert_failed_report(directory, latest)
                self.assertIn(type(failure).__name__, report["error"])
                popen.assert_not_called()

    def test_missing_qemu_replaces_previous_pass_before_host_rendering(self):
        with self.setup_case() as (directory, latest, mocks, which, _, popen):
            which.return_value = None
            report = self.assert_failed_report(directory, latest)
            self.assertIn("qemu-system-x86_64 is not on PATH", report["error"])
            mocks["host_frames"].assert_not_called()
            popen.assert_not_called()

    def test_build_firmware_esp_and_volume_failures_replace_previous_pass(self):
        for stage in ("source_hash", "validate_build", "firmware", "copytree", "create_image"):
            with self.subTest(stage=stage), self.setup_case() as case, ExitStack() as stack:
                directory, latest, mocks, _, create, popen = case
                if stage == "copytree":
                    failing = stack.enter_context(patch.object(runner.shutil, "copytree"))
                elif stage == "create_image":
                    failing = create
                else:
                    failing = mocks[stage]
                failing.side_effect = OSError(2, f"injected {stage} failure", str(directory / "private-input"))
                report = self.assert_failed_report(directory, latest)
                self.assertIn(f"injected {stage} failure", report["error"])
                popen.assert_not_called()

    def test_guest_deadline_excludes_host_setup_and_failed_run_keeps_qmp_trace(self):
        with self.setup_case() as case:
            directory, latest, mocks, _, _, popen = case
            clock = [0.0]
            frames = mocks["host_frames"].return_value

            def slow_frames(_):
                clock[0] = 701.0
                return frames

            mocks["host_frames"].side_effect = slow_frames
            process = Mock(returncode=0)
            process.poll.return_value = 0
            popen.side_effect = None
            popen.return_value = process
            control = Mock(trace=[{"mock_only": "QMP setup observed before injected failure"}])
            with patch.object(runner.time, "monotonic", side_effect=lambda: clock[0]), \
                    patch.object(runner, "InputTimedQmp", return_value=control) as qmp, \
                    patch.object(runner, "serial", side_effect=ValueError("injected guest observation failure")):
                report = runner.run(timeout=60, bios_rom=directory / "bios", vga_rom=directory / "vga")
            self.assertFalse(report["passed"])
            self.assertEqual(qmp.call_args.args[1], 761.0)
            self.assertEqual(popen.call_args.args[0][0], str(directory / "qemu"))
            self.assertEqual(report["command"], ["qemu", *popen.call_args.args[0][1:]])
            self.assertEqual(report["qmp_trace"], control.trace)
            self.assertEqual(report["setup_duration_s"], 701.0)
            self.assertEqual(report["duration_s"], 701.0)
            self.assertEqual(json.loads(latest.read_text()), report)
            control.close.assert_called_once()

    def test_process_cleanup_error_still_closes_qmp_and_publishes_failure(self):
        with self.setup_case() as case:
            directory, latest, _, _, _, popen = case
            process = Mock(returncode=None)
            process.poll.side_effect = OSError("injected process cleanup failure")
            popen.side_effect = None
            popen.return_value = process
            control = Mock(trace=[{"mock_only": "QMP setup"}])
            with patch.object(runner, "InputTimedQmp", return_value=control), \
                    patch.object(runner, "serial", side_effect=ValueError("injected guest failure")):
                report = runner.run(timeout=60, bios_rom=directory / "bios", vga_rom=directory / "vga")
            self.assertFalse(report["passed"])
            self.assertIn("injected process cleanup failure", report["cleanup_errors"][0])
            self.assertEqual(report["qmp_trace"], control.trace)
            self.assertEqual(json.loads(latest.read_text()), report)
            control.close.assert_called_once()

    def test_private_report_write_failure_still_publishes_latest_failure(self):
        with self.setup_case() as (directory, latest, mocks, _, _, popen):
            mocks["host_frames"].side_effect = ValueError("injected host render failure")
            publish = runner.publish_json

            def failing_private_report(path, report):
                if path.name == "result.json":
                    raise OSError("injected private report write failure")
                publish(path, report)

            with patch.object(runner, "publish_json", side_effect=failing_private_report):
                with self.assertRaisesRegex(OSError, "injected private report write failure"):
                    runner.run(timeout=60, bios_rom=directory / "bios", vga_rom=directory / "vga")
            report = json.loads(latest.read_text())
            self.assertFalse(report["passed"])
            self.assertNotIn("old_result", report)
            self.assertIn("injected host render failure", report["error"])
            self.assertIn("injected private report write failure", report["publication_error"])
            popen.assert_not_called()


if __name__ == "__main__":
    unittest.main()
