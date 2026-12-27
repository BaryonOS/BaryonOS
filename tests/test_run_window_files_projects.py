"""Host checks of what tools/run_window_files_projects.py reads from a screen and a disk."""
import sys
import unittest
from unittest import mock
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import run_window_files_projects as files


def screen(*lit) -> bytes:
    pixels = bytearray(1280 * 720 * 3)
    for x, y in lit:
        pixels[(y * 1280 + x) * 3:(y * 1280 + x) * 3 + 3] = b"\xff\xff\xff"
    return b"P6\n1280 720\n255\n" + bytes(pixels)


class WaitTests(unittest.TestCase):
    def test_expired_wait_identifies_the_pending_step_without_claiming_it(self):
        desktop = object.__new__(files.Desktop)
        desktop.steps, desktop.deadline = ["opened"], 240.0
        with mock.patch.object(files.time, "monotonic", side_effect=[202.5, 240.1]):
            with self.assertRaisesRegex(TimeoutError, "before send.*cold cells.*37.6s.*37.5s"):
                desktop.until("cold cells", mock.Mock(side_effect=TimeoutError("before send")))
        self.assertEqual(desktop.steps, ["opened"])
        self.assertEqual(desktop.deadline, 240.0)

    def test_completed_wait_records_only_the_step(self):
        desktop = object.__new__(files.Desktop)
        desktop.steps, desktop.deadline = [], files.time.monotonic() + 10
        self.assertEqual(desktop.until("ready", lambda: b"frame"), b"frame")
        self.assertEqual(desktop.steps, ["ready"])


class ScreenTests(unittest.TestCase):
    def test_the_caret_is_not_text(self):
        x, y = files.TEXT[0] + 12, files.TEXT[1] + 3
        caret = [(x + 40, y + n) for n in range(22)]
        letter = [(x + n, y + n) for n in range(9)]
        self.assertEqual(files.line(screen()), b"")
        self.assertEqual(files.line(screen(*caret)), b"")
        self.assertEqual(files.line(screen(*letter, *caret)), files.line(screen(*letter)))
        self.assertNotEqual(files.line(screen(*letter)), files.line(screen(*letter[1:])))

    def test_a_status_differs_from_an_empty_line(self):
        at = (files.STATUS[0] + 5, files.STATUS[1] + 5)
        self.assertNotEqual(files.fingerprint(screen(at), files.STATUS), files.fingerprint(screen(), files.STATUS))
        self.assertEqual(len(set(files.SAYS.values())), len(files.SAYS))

    def test_every_expected_text_was_recorded_from_a_screen(self):
        for value in (*files.SAYS.values(), *files.QUESTIONS.values(), files.DOCUMENTS, files.PROTECTED,
                      files.PROTECTED_NL, files.OLDER):
            self.assertRegex(value, "^[0-9a-f]{16}$")

    def test_one_readable_word_is_enough_to_refuse_a_disk(self):
        files.absent(b"sealed", "orchard notes")
        with self.assertRaises(ValueError):
            files.absent(b"..notes..", "orchard notes")


if __name__ == "__main__":
    unittest.main()
