"""The verdict and the machine of the shutdown cases with an absent or refusing data disk."""
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_session_stop as stop  # noqa: E402

CLEAN = b"WINDOW:CLEANUP:PASS\nPOWER:S5:WRITE\n"
REFUSED = b"WINDOW:FAIL:DISK_REQUEST\n" + CLEAN


class SessionStopTest(unittest.TestCase):
    def test_verdict(self):
        self.assertIsNone(stop.evaluate("no-disk", CLEAN, 0, 1))
        self.assertIsNone(stop.evaluate("write-fail", REFUSED, 0, 2))
        for case, serial, raw_exit, requests in (
                ("no-disk", REFUSED, 0, 1), ("no-disk", CLEAN, None, 9), ("no-disk", CLEAN, 33, 1),
                ("no-disk", b"WINDOW:CLEANUP:PASS\n", 0, 1), ("no-disk", b"WINDOW:FAIL:BROKERS_NOT_IDLE\n", 0, 1),
                ("write-fail", CLEAN, 0, 2), ("write-fail", REFUSED, 0, 1)):
            with self.subTest(case=case, serial=serial, raw_exit=raw_exit, requests=requests):
                self.assertIsNotNone(stop.evaluate(case, serial, raw_exit, requests))

    def test_machine(self):
        normal = stop.net.guest_command(Path("qemu"))
        absent, refusing = (stop.command_for(case, Path("qemu")) for case in ("no-disk", "write-fail"))
        self.assertTrue(any("drive=volume" in item for item in normal))
        self.assertFalse(any("volume" in item for item in absent))
        self.assertEqual([a for a, b in zip(normal, refusing) if a != b], [stop.DRIVE])


if __name__ == "__main__":
    unittest.main()
