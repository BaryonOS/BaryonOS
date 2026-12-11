#!/usr/bin/env python3
"""Host tests for the window-session network smoke verdict; no QEMU or native evidence."""
from __future__ import annotations
from contextlib import ExitStack, redirect_stdout
import io
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_window_session_net as runner  # noqa: E402


def record(**fields: int) -> bytes:
    values = {**runner.EXPECTED, **fields}
    body = b"".join(b"NET:STATUS:%s:%020d\n" % (key.encode(), value) for key, value in values.items())
    return b"NET:STATUS:BEGIN\n" + body + b"NET:STATUS:END\n"


MANIFESTS = b"NET:MANIFEST:PASS\nWINDOW:MANIFEST:PASS\n"
STARTING = record(IPV4=0, GATEWAY=0, PREFIX=0, LEASES=0)


class Verdict(unittest.TestCase):
    def test_expected_lease_after_startup_record_passes(self):
        transcript = MANIFESTS + STARTING + record()
        self.assertEqual(runner.evaluate(transcript), (True, None))
        self.assertEqual(runner.records(transcript)[-1]["IPV4"], 0x0A00020F)

    def test_missing_manifest_marker_fails(self):
        for missing in (b"NET:MANIFEST:PASS\n", b"WINDOW:MANIFEST:PASS\n"):
            transcript = MANIFESTS.replace(missing, b"") + record()
            self.assertFalse(runner.evaluate(transcript)[0])

    def test_failure_marker_wins_over_a_good_record(self):
        # B C1: any subsystem's failure marker after the lease, not only the network ones.
        for marker in (b"WINDOW:FAIL:CRITICAL_SERVICE_EXIT\n", b"NET:FAIL:X\n", b"NETSVC:FAIL:TIMEOUT\n",
                       b"KEYRING:FAIL:UNLOCK\n", b"M5:FAIL\n", b"M1:FAIL:\n"):
            passed, error = runner.evaluate(MANIFESTS + record() + marker)
            self.assertFalse(passed)
            self.assertIn("FAIL", error)

    def test_words_containing_fail_are_not_markers(self):
        self.assertEqual(runner.evaluate(MANIFESTS + record() + b"NET:FAILOVER:0\nM1:FAILSAFE\n"), (True, None))

    def test_no_lease_fails(self):
        self.assertEqual(runner.evaluate(MANIFESTS + STARTING), (False, "no lease record"))

    def test_first_lease_must_match_exactly(self):
        for wrong in (dict(GATEWAY=0), dict(IPV4=0x0A000210), dict(PREFIX=16), dict(NIC=0), dict(WITHDRAWALS=1)):
            self.assertFalse(runner.evaluate(MANIFESTS + record(**wrong) + record())[0], wrong)

    def test_a_later_withdrawal_or_lease_change_fails(self):
        withdrawn = record(IPV4=0, GATEWAY=0, PREFIX=0, WITHDRAWALS=1)
        for later in (withdrawn, record(GATEWAY=0x0A000201), record(LEASES=2)):
            passed, error = runner.evaluate(MANIFESTS + STARTING + record() + later)
            self.assertFalse(passed, later)
            self.assertIn("unexpected lease records", error)

    def test_serial_head_reads_at_most_the_limit(self):
        import tempfile
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "serial.txt"
            self.assertEqual(runner.serial_head(path), b"")
            path.write_bytes(b"x" * (runner.SERIAL_LIMIT + 10))
            self.assertEqual(len(runner.serial_head(path)), runner.SERIAL_LIMIT)

    def test_truncated_record_is_ignored(self):
        transcript = MANIFESTS + record()[:-len(b"NET:STATUS:END\n")]
        self.assertEqual(runner.records(transcript), [])
        self.assertFalse(runner.evaluate(transcript)[0])

    def test_only_the_net_and_release_profiles_are_accepted(self):
        good = {"loader_feature": runner.LOADER, "source_sha256": "s", "source_fingerprint_version": 3}
        for feature in ("native-window-session-net", "native-window-session-release"):
            self.assertEqual(runner.mismatches({**good, "kernel_feature": feature}, "s"), [])
        for feature in ("native-window-session", "native-window-session-release-x", None):
            self.assertEqual(runner.mismatches({**good, "kernel_feature": feature}, "s"), ["kernel_feature"])
        self.assertEqual(runner.mismatches({**good, "kernel_feature": "native-window-session-release"}, "t"),
                         ["source_sha256"])

    def test_network_stays_inside_qemu_user_networking(self):
        netdevs = [runner.NETWORK[i + 1] for i, item in enumerate(runner.NETWORK) if item == "-netdev"]
        self.assertEqual(netdevs, ["user,id=net0,restrict=off,ipv6=off"])
        self.assertNotIn("hostfwd", " ".join(runner.NETWORK))


class SmokeLifecycle(unittest.TestCase):
    def run_smoke(self, timeout, *, shutdown_delay=0, exit_at=None, shutdown_suffix=b""):
        """Exercise the runner with a simulated QEMU lifecycle and monotonic clock."""
        with tempfile.TemporaryDirectory() as temporary, ExitStack() as stack:
            root = Path(temporary)
            build = root / "build"
            (build / "esp").mkdir(parents=True)
            firmware = []
            for name in ("code.fd", "vars.fd", "bios.bin", "vga.rom", "qemu"):
                path = root / name
                path.write_bytes(b"host-only fixture")
                firmware.append(path)
            now = [0.0]
            stopped = [False]
            process = mock.Mock()
            process.returncode = None

            def poll():
                if exit_at is not None and now[0] >= exit_at and process.returncode is None:
                    process.returncode = 35
                return process.returncode

            def advance(seconds):
                now[0] += seconds

            def wait(**_kwargs):
                advance(shutdown_delay)
                stopped[0] = True
                process.returncode = -15
                return process.returncode

            def serial(_path):
                transcript = MANIFESTS + STARTING
                if now[0] >= 0.25:
                    transcript += record()
                return transcript + (shutdown_suffix if stopped[0] else b"")

            process.poll.side_effect = poll
            process.wait.side_effect = wait
            patches = (
                mock.patch("run_fpu.ROOT", root),
                mock.patch.object(runner, "BUILD", build),
                mock.patch.object(runner, "require_isolation"),
                mock.patch.object(runner, "source_hash", return_value="source"),
                mock.patch.object(runner, "validate_build", return_value={"kernel_feature": runner.FEATURES[0]}),
                mock.patch.object(runner, "environment", return_value={"PATH": str(root)}),
                mock.patch.object(runner.shutil, "which", return_value=str(firmware[4])),
                mock.patch.object(runner, "firmware", return_value=firmware[:2]),
                mock.patch.object(runner.volume_disk, "create_image"),
                mock.patch.object(runner, "check_image"),
                mock.patch.object(runner, "qemu_machine", return_value="pc-q35-8.2"),
                mock.patch.object(runner, "qemu_accel", return_value="tcg"),
                mock.patch.object(runner.time, "monotonic", side_effect=lambda: now[0]),
                mock.patch.object(runner.time, "sleep", side_effect=advance),
                mock.patch.object(runner, "serial_head", side_effect=serial),
                mock.patch.object(runner.subprocess, "Popen", return_value=process),
            )
            for patch in patches:
                stack.enter_context(patch)
            with redirect_stdout(io.StringIO()):
                report = runner.run(timeout, firmware[2], firmware[3], [])
            self.assertEqual(json.loads((build / "window-session-net-report.json").read_text()), report)
            return report

    def test_completed_live_settle_passes(self):
        report = self.run_smoke(10, shutdown_delay=2)
        self.assertTrue(report["passed"])
        self.assertTrue(report["settled_while_running"])
        self.assertTrue(report["alive_at_stop"])
        self.assertFalse(report["native_gate"])

    def test_shutdown_time_cannot_complete_settle(self):
        report = self.run_smoke(1, shutdown_delay=10)
        self.assertGreater(report["duration_s"], runner.SETTLE_S)
        self.assertTrue(report["alive_at_stop"])
        self.assertFalse(report["settled_while_running"])
        self.assertFalse(report["passed"])
        self.assertIn("before settling", report["error"])

    def test_poll_sleep_cannot_cross_the_run_deadline_and_pass(self):
        # The first lease is at 0.25 s; its settle deadline is at 5.25 s.
        report = self.run_smoke(5.2)
        self.assertFalse(report["settled_while_running"])
        self.assertFalse(report["passed"])

    def test_exit_during_last_poll_sleep_fails(self):
        report = self.run_smoke(10, exit_at=5.25)
        self.assertFalse(report["alive_at_stop"])
        self.assertFalse(report["settled_while_running"])
        self.assertFalse(report["passed"])
        self.assertEqual(report["raw_qemu_exit"], 35)

    def test_final_serial_still_overrides_a_completed_settle(self):
        for suffix in (b"KEYRING:FAIL:UNLOCK\n", record(GATEWAY=0x0A000201)):
            with self.subTest(suffix=suffix):
                report = self.run_smoke(10, shutdown_suffix=suffix)
                self.assertTrue(report["settled_while_running"])
                self.assertFalse(report["passed"])


class NamespaceWrapper(unittest.TestCase):
    def test_timeout_writes_a_failed_report_for_each_case(self):
        with tempfile.TemporaryDirectory() as temporary, ExitStack() as stack:
            build = Path(temporary)
            stack.enter_context(mock.patch("run_fpu.ROOT", build))
            stack.enter_context(mock.patch.object(runner, "BUILD", build))
            stack.enter_context(mock.patch.object(runner, "require_user_namespace"))
            stack.enter_context(mock.patch.object(runner, "namespace_ids", return_value=["user", "net", "mount", "pid"]))
            child = stack.enter_context(mock.patch.object(
                runner.subprocess, "run", side_effect=runner.subprocess.TimeoutExpired("unshare", 61)))
            for case in runner.CASES:
                with self.subTest(case=case):
                    suffix = "" if case == "default" else f"-{case}"
                    path = build / f"window-session-net{suffix}-report.json"
                    path.write_text(json.dumps({"passed": True, "native_gate": True, "raw_qemu_exit": 33}))
                    with redirect_stdout(io.StringIO()):
                        code = runner.main(["--timeout", "1", "--bios-rom", str(build / "bios.bin"),
                                            "--vga-rom", str(build / "vga.rom"), "--case", case])
                    report = json.loads(path.read_text())
                    self.assertEqual(code, 1)
                    self.assertEqual(report["case"], case)
                    self.assertFalse(report["passed"])
                    self.assertFalse(report["native_gate"])
                    self.assertIsNone(report["raw_qemu_exit"])
                    self.assertEqual(report["records"], [])
                    self.assertEqual(report["error"], "namespace wrapper timed out after 61s")
                    self.assertIn("--kill-child", child.call_args.args[0])
                    self.assertEqual(child.call_args.kwargs["timeout"], 61)


if __name__ == "__main__":
    unittest.main()
