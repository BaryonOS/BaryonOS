from pathlib import Path
import sys
import unittest
import unittest.mock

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
    def test_only_initial_sign_in_opens_files_and_keeps_the_requested_screen(self):
        mock = unittest.mock
        for screen in (day.FILES, day.kept.QUESTION):
            with self.subTest(screen=screen), mock.patch.object(day.layouts.cold, "product_ready", return_value=True), \
                    mock.patch.object(day.Day, "desktop_visible", return_value=True), \
                    mock.patch.object(day.installer, "open_account_files") as launch, \
                    mock.patch.object(day.installer, "wait_account_frame") as visible:
                machine = mock.Mock()
                machine.kernel.return_value = b""
                machine.wait_files.return_value = dict(PID=8, BINDING_EPOCH=9, PRESENTED_GENERATION=10)
                machine.attach_mock(launch, "launch")
                machine.attach_mock(visible, "visible")
                session = day.Day(machine, [], screen)
                session.password()
                order = [c for c in machine.mock_calls if c[0] in ("launch", "wait_files", "visible")]
                expected = [mock.call.launch(machine, welcome=False), mock.call.wait_files(screen)]
                if screen == day.kept.QUESTION:
                    expected.append(mock.call.visible(machine, day.restore_focused))
                self.assertEqual(order, expected)
                self.assertEqual((session.identity, session.generation), ((8, 9), 10))

    def test_kept_requires_visible_restore_focus_and_discard(self):
        picture = bytearray(b"P6\n1280 720\n255\n")
        offset = len(picture)
        picture.extend(bytes(1280 * 720 * 3))
        for y in (369, 421, 365, 366, 415, 416):
            self.assertFalse(day.restore_focused(bytes(picture)))
            start = offset + (y * 1280 + 100) * 3
            picture[start:start + 640 * 3] = bytes((255, 122, 110) if y == 421 else (238, 241, 248)) * 640
        self.assertTrue(day.restore_focused(bytes(picture)))

    def test_the_last_report_gives_the_text_size(self):
        self.assertIsNone(day.text_size(b""))
        self.assertIsNone(day.text_size(b"WINDOW:SETTINGS:SHOWN:%020d\r\n" % 0))
        self.assertEqual(200, day.text_size(line(100) + line(200)))
        self.assertEqual(100, day.text_size(line(100) + line(200)[:-3]))

    def test_search_locks_at_once_or_through_session(self):
        for enters in (1, 2):
            self.assertEqual(["lock"], lock(Desktop(enters)))

    def test_the_end_needs_the_lines_of_the_installed_nvme_disk(self):
        ready = [b"USB:STARTED", b"IOMMU:DISK:CONTAINED", b"NVME:INSTALLED", b"DISK:CAPTURED",
                 b"WINDOW:MANIFEST:PASS", b"WINDOW:CASE:PASS", b"NVME:STOPPED", b"POWER:S5:WRITE"]
        for lines, passes in ((ready, True), ([line for line in ready if line != b"NVME:INSTALLED"], False)):
            trial = object.__new__(day.Day)
            trial.parts, trial.machine = [], unittest.mock.Mock()
            trial.machine.kernel.return_value = b"\r\n".join(lines)
            trial.machine.lines.return_value = b"\n".join(lines)
            trial.machine.control.command.return_value = {"status": "shutdown"}
            with unittest.mock.patch.object(day.layouts.cold, "product_acks", return_value=[]), \
                    unittest.mock.patch.object(day.layouts, "quit_now"):
                if passes:
                    trial.shut_down(saves=0)
                    self.assertEqual(["shut down"], trial.parts)
                else:
                    with self.assertRaisesRegex(ValueError, "cleanly"):
                        trial.shut_down(saves=0)

    def test_no_lock_fails(self):
        with self.assertRaises(TimeoutError):
            lock(Desktop(3))

    def test_a_desktop_that_stays_visible_fails(self):
        with self.assertRaisesRegex(ValueError, "still visible"):
            lock(Desktop(1), visible=True)


if __name__ == "__main__":
    unittest.main()
