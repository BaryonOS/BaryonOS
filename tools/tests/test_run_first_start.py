"""Which first starts are repeated: one that says nothing, and one exact stop of the emulated TPM."""
from contextlib import nullcontext
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_first_start as runner
import run_update


class SilentStarts(unittest.TestCase):
    def boots(self, *outputs):
        """What one case with these starts returns per start, its report and the number of starts."""
        computer = object.__new__(runner.Computer)
        computer.name = "new"
        computer.state = computer.qemu = computer.env = computer.enrollment = None
        computer.tpm, computer.report = Path("tpm"), {}
        with mock.patch.object(runner.run_tpm, "backend", lambda *_: nullcontext()), \
                mock.patch.object(runner.rpb, "boot", side_effect=[dict(stdout=text) for text in outputs]) as boot:
            found = computer.boot("strict", None)["stdout"]
            return found, computer.report.get("silent_starts", 0), boot.call_count

    def test_only_a_start_without_output_is_repeated(self):
        self.assertEqual(self.boots("x", "y"), ("x", 0, 1))
        self.assertEqual(self.boots("", "x", "y"), ("x", 1, 2))
        self.assertEqual(self.boots("", "", "x", "y"), ("x", 2, 3))

    def test_a_third_silent_start_is_a_failure(self):
        self.assertEqual(self.boots("", "", "", "x"), ("", 2, 3))

    def test_the_limit_ends_only_a_run_without_output(self):
        for text, ended in (("", True), ("echo x;", False)):
            result = run_update.execute(["sh", "-c", f"{text} exec sleep 2"], dict(os.environ), timeout=20, silent=1)
            self.assertEqual(result[3], ended, text)


class TpmStops(unittest.TestCase):
    STOP = f"{runner.TPM_STOP}\nBOOT:REGISTRATION:STOPPED:6\nBOOT:FAIL:REGISTRATION\nStart the computer from the installation medium.\nReason: 6\n"
    GOOD = "\n".join((runner.DONE, *runner.NORMAL, "M1:PASS"))

    def start(self, *outputs, writes=False):
        """The report of one start that must register, and the number of starts it took."""
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        computer = object.__new__(runner.Computer)
        computer.name, computer.state, computer.tpm, computer.report = "new", Path(directory.name), None, dict(starts=[])
        computer.qemu = computer.env = computer.enrollment = None
        (computer.state / "store.img").write_bytes(b"disk")
        texts = iter(outputs)

        def boot(*_, **__):
            if writes:
                (computer.state / "store.img").write_bytes(b"other")
            text = next(texts)
            return dict(stdout=text, timed_out=False, raw_qemu_exit=33 if "M1:PASS" in text else 35, duration_s=146.0)

        with mock.patch.object(runner.rpb, "boot", boot):
            try:
                computer.start(33, runner.DONE, *runner.NORMAL)
                return True, computer.report
            except ValueError:
                return False, computer.report

    def test_the_exact_stop_gets_one_new_start_that_must_succeed(self):
        passed, report = self.start(self.STOP, self.GOOD)
        self.assertTrue(passed)
        self.assertEqual(report["tpm_stops"], [dict(code=runner.TPM_STOP, duration_s=146.0)])
        self.assertEqual(len(report["starts"]), 2)
        passed, report = self.start(self.STOP, self.STOP, self.GOOD)
        self.assertEqual((passed, len(report["starts"])), (False, 2))

    def test_another_code_step_or_a_changed_disk_still_fails(self):
        for old, new in (("0007", "0009"), ("INDICES", "PROOF"), ("SUBMIT", "CODE"), ("0007", "00070")):
            passed, report = self.start(self.STOP.replace(old, new), self.GOOD)
            self.assertEqual((passed, len(report["starts"]), "tpm_stops" in report), (False, 1, False), new)
        passed, report = self.start(self.STOP, self.GOOD, writes=True)
        self.assertEqual((passed, len(report["starts"]), "tpm_stops" in report), (False, 1, False))


if __name__ == "__main__":
    unittest.main()
