"""The verdict and the machine of the shutdown cases with an absent or refusing device."""
import hashlib
from pathlib import Path
import sys
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_session_stop as stop  # noqa: E402

CLEAN = b"SYSTEM:LOCK:LOCKED\nWINDOW:CLEANUP:PASS\nPOWER:S5:WRITE\n"
REFUSED = b"WINDOW:FAIL:DISK_REQUEST\n" + CLEAN


class SessionStopTest(unittest.TestCase):
    def test_verdict(self):
        self.assertIsNone(stop.evaluate("no-disk", CLEAN, 0, 1))
        self.assertIsNone(stop.evaluate("write-fail", REFUSED, 0, 2))
        self.assertIsNone(stop.evaluate("write-fail", REFUSED, 0, 3))
        for case, log, raw_exit, requests in (
                ("no-disk", REFUSED, 0, 1), ("no-disk", CLEAN, None, 9), ("no-disk", CLEAN, 33, 1),
                ("no-disk", CLEAN.split(b"\n", 1)[1], 0, 1), ("no-disk", CLEAN + CLEAN[:19], 0, 1),
                ("no-disk", b"WINDOW:CLEANUP:PASS\nSYSTEM:LOCK:LOCKED\nPOWER:S5:WRITE\n", 0, 1),
                ("no-disk", b"WINDOW:CLEANUP:PASS\nPOWER:S5:WRITE\nSYSTEM:LOCK:LOCKED\n", 0, 1),
                ("no-disk", b"SYSTEM:LOCK:LOCKED\nWINDOW:CLEANUP:PASS\n", 0, 1), ("no-disk", b"WINDOW:FAIL:BROKERS_NOT_IDLE\n", 0, 1),
                ("no-disk", CLEAN, 0, 2), ("write-fail", CLEAN, 0, 2), ("write-fail", REFUSED, 0, 1)):
            with self.subTest(case=case, log=log, raw_exit=raw_exit, requests=requests):
                self.assertIsNotNone(stop.evaluate(case, log, raw_exit, requests))

    def test_machine(self):
        normal = stop.net.guest_command(Path("qemu"))
        absent, refusing = (stop.command_for(case, Path("qemu")) for case in ("no-disk", "write-fail"))
        self.assertTrue(any("drive=volume" in item for item in normal))
        self.assertFalse(any("volume" in item for item in absent))
        self.assertIn("-no-shutdown", absent)
        self.assertNotIn("-no-shutdown", refusing)
        without = stop.command_for("no-random", Path("qemu"))
        self.assertTrue(any("rng" in item for item in normal))
        self.assertFalse(any("rng" in item for item in without))
        self.assertTrue(any("drive=volume" in item for item in without))
        self.assertEqual([a for a, b in zip(normal, refusing) if a != b], [stop.DRIVE])

    def test_table_size(self):
        table = bytearray(b"DSDT" + (100).to_bytes(4, "little") + bytes(92))
        table[9] = -sum(table) % 256
        self.assertEqual(stop.dsdt_size(b"DSDT\x24\0\0\0" + bytes(9) + table + b"DSDT"), 100)
        self.assertEqual(stop.dsdt_size(b"none"), 0)

    def test_no_clock(self):
        command = stop.command_for("no-clock", Path("qemu"))
        self.assertTrue(command[command.index("-machine") + 1].endswith(",pit=off"))
        self.assertFalse(any("debug-exit" in item for item in command))
        stopped, picture = b"M1:FAIL:NO_CLOCK_TICK\nSESSION:RESTART\n", b"P6\n1 1\n255\nabc"
        with mock.patch.object(stop, "NO_CLOCK_TEXT", hashlib.sha256(b"abc").hexdigest()):
            self.assertIsNone(stop.evaluate_no_clock(stopped, picture))
            for log, shown in ((b"", picture), (b"WINDOW:INIT_PID:1\n" + stopped, picture), (stopped, picture[:-1] + b"d")):
                with self.subTest(log=log, shown=shown):
                    self.assertIsNotNone(stop.evaluate_no_clock(log, shown))

    def test_picture(self):
        width, height = 40, 100
        dark = bytearray(width * height * 3)
        head = b"P6\n%d %d\n255\n" % (width, height)
        self.assertFalse(stop.desktop_open(head + dark))
        dark[(96 * width + 18) * 3] = 200
        self.assertTrue(stop.desktop_open(head + dark))
        with self.assertRaises(ValueError):
            stop.desktop_open(head + dark[1:])


if __name__ == "__main__":
    unittest.main()
