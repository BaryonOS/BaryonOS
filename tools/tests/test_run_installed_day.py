from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_installed_day as day
import run_settings


def line(size: int) -> bytes:
    return b"WINDOW:SETTINGS:SHOWN:%020d\r\n" % ((1 << 56) | run_settings.settings_value(2, True, size))


class Desktop:
    """Only what `Day.lock` uses: keys and the lines that the system prints for them."""
    def __init__(self, enters: int):
        self.raw, self.enters = line(125), enters

    def keys(self, *codes):
        if codes == ("ret",):
            self.enters -= 1
            if self.enters == 0:
                self.raw += day.LOCKED + b"\r\n"

    def kernel(self):
        return self.raw

    def pause(self, _seconds):
        pass

    def until(self, ready):
        if not ready():
            raise TimeoutError


def lock(machine: Desktop, visible: bool = False) -> list[str]:
    trial = object.__new__(day.Day)
    trial.machine, trial.parts, trial.desktop_visible = machine, [], lambda: visible
    trial.lock()
    return trial.parts


class InstalledDay(unittest.TestCase):
    def test_the_last_report_gives_the_text_size(self):
        self.assertIsNone(day.text_size(b""))
        self.assertIsNone(day.text_size(b"WINDOW:SETTINGS:SHOWN:%020d\r\n" % 0))
        self.assertEqual(200, day.text_size(line(100) + line(200)))
        self.assertEqual(100, day.text_size(line(100) + line(200)[:-3]))

    def test_search_locks_at_once_or_through_session(self):
        for enters in (1, 2):
            self.assertEqual(["lock"], lock(Desktop(enters)))

    def test_no_lock_fails(self):
        with self.assertRaises(TimeoutError):
            lock(Desktop(3))

    def test_a_desktop_that_stays_visible_fails(self):
        with self.assertRaisesRegex(ValueError, "still visible"):
            lock(Desktop(1), visible=True)


if __name__ == "__main__":
    unittest.main()
