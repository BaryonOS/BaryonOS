"""Host checks for the ordering and budgets of the interactive L02 runner."""
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_window_qsim as runner


def transcript():
    lines = ["KERNEL:ENTRY", "QSIMJOB:MANIFEST:PASS", "WINDOW:MANIFEST:PASS", runner.SERVICES_READY]
    for sequence in (1, 2):
        values = (sequence, 15, 7, 7, 16384, 1, 1, 2, 1024, 15)
        lines.extend(f"QSIMJOB:{field}:{value:020d}" for field, value in zip(runner.FIELDS, values, strict=True))
    lines += ["SYSTEM:LOCK:LOCKED", "QSIMJOB:CLEANUP:PASS", "WINDOW:LIVE_PROCESSES:" + "0" * 20,
              "WINDOW:LIVE_HANDLES:" + "0" * 20, "WINDOW:CLEANUP:PASS", "WINDOW:CASE:PASS",
              "M1:PASS", "POWER:S5:WRITE"]
    return "\n".join(lines) + "\n"


class DesktopQuantum(unittest.TestCase):
    def test_only_two_live_budgeted_jobs_and_guest_s5_are_accepted(self):
        raw = transcript()
        self.assertEqual(len(runner.validate_serial(raw, 0)), 2)
        for label, old, bad in (("DESKTOP", 2, 1), ("SERVICE_CASES", 15, 7), ("CANCELLATIONS", 1, 0),
                                ("DEADLINES", 1, 0), ("MAX_WORK", 16384, 1048577),
                                ("PEAK_ARENA", 1024, 65537), ("CALLER_CASES", 15, 0)):
            with self.subTest(field=label), self.assertRaises(ValueError):
                runner.validate_serial(raw.replace(f"{label}:{old:020d}", f"{label}:{bad:020d}", 1), 0)
        early = raw.replace(runner.SERVICES_READY + "\n", "")
        for text, status in ((raw, 33), (raw[:-1], 0), (raw + "PANIC\n", 0), (raw + raw, 0),
                             (early.replace("SYSTEM:LOCK", runner.SERVICES_READY + "\nSYSTEM:LOCK"), 0),
                             (raw.replace("QSIMJOB:CLEANUP:PASS\n", ""), 0)):
            with self.subTest(status=status, length=len(text)), self.assertRaises(ValueError):
                runner.validate_serial(text, status)

    def test_second_job_cannot_finish_after_lock(self):
        lines = transcript().splitlines()
        lock = lines.index("SYSTEM:LOCK:LOCKED")
        lines[lock - 1], lines[lock] = lines[lock], lines[lock - 1]
        with self.assertRaisesRegex(ValueError, "outside the live desktop"):
            runner.validate_serial("\n".join(lines) + "\n", 0)
