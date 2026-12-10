"""Host checks of the FR-L04 window-session qsim runner oracle; never OS execution."""
from pathlib import Path
import sys
import tempfile
import unittest
import unittest.mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import build
import run_window_qsim as runner


def number(label, value):
    return f"{label}{value:020}"


def transcript(**overrides):
    """A complete accepted serial shape; overrides replace whole lines by key."""
    parts = {
        "boot": ["BOOT:EBS_OK", "KERNEL:ENTRY", "M2:PASS"],
        "manifest": ["WINDOW:MANIFEST:PASS", "QSIMJOB:MANIFEST:PASS"],
        "early": [number("WINDOW:INITMASK:", 3)],
        "fields": [number("QSIMJOB:SERVICE_PID:", 9), number("QSIMJOB:CLIENT_PID:", 10),
                   number("QSIMJOB:SERVICE_MAX_WORK:", 29312), number("QSIMJOB:SERVICE_PEAK_ARENA:", 2560),
                   number("QSIMJOB:JOB_TICKS:", 42)],
        "cases": list(runner.JOB_CASES),
        "cleanup": [number("QSIMJOB:CLEANUP_FRAMES:", 100), "QSIMJOB:CLEANUP:PASS", "QSIMJOB:PASS",
                    number("QSIMJOB:SESSION_ALIVE_TICKS:", 1), "QSIMJOB:SESSION:ALIVE"],
        "ready": [runner.SERVICES_READY, number("WINDOW:EXIT_SLOT:", 0)],
        "extra": [],
        "end": list(runner.SESSION_END),
    }
    parts.update(overrides)
    return "\n".join(line for part in parts.values() for line in part) + "\n"


class WindowQsimOracle(unittest.TestCase):
    def test_complete_transcript_is_accepted_with_job_evidence(self):
        observed = runner.validate_serial(transcript())
        self.assertEqual((observed["service_pid"], observed["client_pid"]), (9, 10))
        self.assertEqual(observed["job_ticks"], 42)
        self.assertEqual(observed["session_alive_ticks"], 1)

    def test_job_failure_lost_process_or_session_fault_is_rejected(self):
        for line in ("QSIMJOB:JOB_FAILED:TIMEOUT", number("QSIMJOB:LEFT_SLOT:", 8),
                     number("WINDOW:FAULT_SLOT:", 4), number("WINDOW:RESTART_GENERATION:", 2),
                     "WINDOW:FAIL:CRITICAL_SERVICE_EXIT", "PANIC"):
            with self.subTest(line=line), self.assertRaises(ValueError):
                runner.validate_serial(transcript(extra=[line]))

    def test_missing_alive_or_session_cleanup_is_rejected(self):
        without_alive = transcript(cleanup=[number("QSIMJOB:CLEANUP_FRAMES:", 100),
                                            "QSIMJOB:CLEANUP:PASS", "QSIMJOB:PASS"])
        with self.assertRaises(ValueError):
            runner.validate_serial(without_alive)
        with self.assertRaises(ValueError):
            runner.validate_serial(transcript(end=["WINDOW:CLEANUP:PASS", "WINDOW:CASE:PASS"]))

    def test_job_after_session_end_or_without_ready_services_is_rejected(self):
        # Complete job evidence, only placed after the session ended.
        job = transcript(boot=[], manifest=[], early=[], ready=[], end=[]).splitlines()
        with self.assertRaisesRegex(ValueError, "Session did not end"):
            runner.validate_serial(transcript(fields=[], cases=[], cleanup=[], end=[*runner.SESSION_END, *job]))
        with self.assertRaisesRegex(ValueError, "exactly once: WINDOW:CLEANUP:PASS"):
            runner.validate_serial(transcript(fields=[], cases=[], cleanup=[],
                                              end=[*runner.SESSION_END, *job, *runner.SESSION_END]))
        with self.assertRaisesRegex(ValueError, "Session services never became ready"):
            runner.validate_serial(transcript(ready=[]))

    def test_reordered_or_duplicated_cases_are_rejected(self):
        cases = list(runner.JOB_CASES)
        with self.assertRaises(ValueError):
            runner.validate_serial(transcript(cases=[cases[1], cases[0], *cases[2:]]))
        with self.assertRaises(ValueError):
            runner.validate_serial(transcript(cases=cases + [cases[2]]))

    def test_identity_quota_and_deadline_bounds(self):
        base = [number("QSIMJOB:SERVICE_PID:", 9), number("QSIMJOB:CLIENT_PID:", 10),
                number("QSIMJOB:SERVICE_MAX_WORK:", 29312), number("QSIMJOB:SERVICE_PEAK_ARENA:", 2560),
                number("QSIMJOB:JOB_TICKS:", 42)]
        # The client value stays distinct from the service PID 9, so only the identity rule rejects it.
        for index, value, reason in ((0, 1, "identities"), (1, 11, "identities"), (2, 0, "Missing runtime"),
                                     (3, 65537, "quota or deadline"), (4, runner.JOB_TIMEOUT_TICKS, "quota or deadline")):
            changed = list(base)
            label = changed[index][:-20]
            changed[index] = number(label, value)
            with self.subTest(label=label, value=value), self.assertRaisesRegex(ValueError, reason):
                runner.validate_serial(transcript(fields=changed))

    def test_malformed_number_is_rejected(self):
        with self.assertRaises(ValueError):
            runner.validate_serial(transcript(fields=["QSIMJOB:SERVICE_PID:9", *[
                number("QSIMJOB:CLIENT_PID:", 10), number("QSIMJOB:SERVICE_MAX_WORK:", 1),
                number("QSIMJOB:SERVICE_PEAK_ARENA:", 1), number("QSIMJOB:JOB_TICKS:", 1)]]))

    def test_live_serial_poll_tolerates_only_a_truncated_final_character(self):
        # Decoding only: a system temp folder, with the checkout-path guard stubbed out.
        with tempfile.TemporaryDirectory() as folder, unittest.mock.patch.object(runner, "private_path", lambda path, **_: path):
            path = Path(folder) / "serial.txt"
            path.write_bytes("M1:PASS\n".encode() + "\u2713".encode()[:2])
            self.assertEqual(runner.serial(path, live=True), "M1:PASS\n")
            with self.assertRaises(UnicodeDecodeError):
                runner.serial(path)
            path.write_bytes(b"M1:\xffPASS\n")
            with self.assertRaises(UnicodeDecodeError):
                runner.serial(path, live=True)

    def test_failed_build_check_removes_an_older_passing_result(self):
        with tempfile.TemporaryDirectory() as folder:
            build_dir = Path(folder)
            stale = build_dir / "native-window-qsim-result.json"
            stale.write_text('{"passed": true}')
            with unittest.mock.patch.multiple(runner, BUILD=build_dir, private_path=lambda path, **_: path,
                                              source_hash=lambda: "0" * 64,
                                              validate_build=unittest.mock.Mock(side_effect=ValueError("stale build"))):
                with self.assertRaisesRegex(ValueError, "stale build"):
                    runner.run(timeout=1, bios_rom=build_dir / "bios", vga_rom=build_dir / "vga")
            self.assertFalse(stale.exists())

    def test_profile_is_in_the_window_and_kernel_feature_lists(self):
        self.assertIn(runner.FEATURE, build.WINDOW_FEATURES)
        self.assertIn(runner.FEATURE, build.KERNEL_FEATURES)


if __name__ == "__main__":
    unittest.main()
