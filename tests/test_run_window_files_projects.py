"""Host checks of what tools/run_window_files_projects.py reads from a screen and a disk."""
import sys
import tempfile
import unittest
from unittest import mock
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import run_window_files_projects as files


def screen(*lit) -> bytes:
    pixels = bytearray(1280 * 720 * 3)
    for x, y in lit:
        pixels[(y * 1280 + x) * 3:(y * 1280 + x) * 3 + 3] = b"\xff\xff\xff"
    return b"P6\n1280 720\n255\n" + bytes(pixels)


class DesktopCleanupTests(unittest.TestCase):
    def setUp(self):
        # Concurrent reproducibility checks include untracked files in Git status.
        root = files.private_path(Path(__file__).resolve().parents[1] / "build")
        root.mkdir(exist_ok=True)
        directory = tempfile.TemporaryDirectory(dir=root)
        self.addCleanup(directory.cleanup)
        self.directory = Path(directory.name) / "guest"
        self.enterContext(mock.patch.object(files.net, "stage"))
        self.popen = self.enterContext(mock.patch.object(files.subprocess, "Popen"))
        self.pipe = self.enterContext(mock.patch.object(files.preview, "QmpPipe"))
        self.process = self.popen.return_value
        self.process.poll.side_effect = lambda: 0 if self.process.wait.called else None

    def desktop(self):
        return files.Desktop(self.directory, b"disk", mock.Mock(timeout=10), Path("qemu"), {})

    def assert_reaped(self):
        self.process.terminate.assert_called_once_with()
        self.process.wait.assert_called_once()
        self.assertTrue(self.popen.call_args.kwargs["stderr"].closed)

    def test_failed_handshake_reaps_guest_and_preserves_error(self):
        failure = TimeoutError("missing QMP greeting")
        self.pipe.side_effect = failure
        with self.assertRaises(TimeoutError) as raised:
            self.desktop()
        self.assertIs(raised.exception, failure)
        self.assert_reaped()
        self.process.stdin.close.assert_called_once_with()
        self.process.stdout.close.assert_called_once_with()

    def test_stop_followed_by_context_exit_closes_control_once(self):
        with mock.patch.object(files.projects, "outcome", return_value={"admin_held": [0]}):
            with self.desktop() as desktop:
                self.assertEqual(desktop.stop(), b"disk")
        self.assert_reaped()
        self.pipe.return_value.close.assert_called_once_with()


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
    def test_lit_threshold_uses_all_channels_in_row_order_inside_the_box(self):
        rows = (
            ((120, 0, 0), (0, 121, 0), (0, 0, 120), (121, 0, 0)),
            ((0, 0, 121), (0, 120, 0), (120, 120, 120), (0, 0, 0)),
        )
        x, y = 31, 17
        frame = bytearray(screen((x - 1, y), (x + 4, y), (x, y - 1), (x, y + 2)))
        pixels = memoryview(frame)[-1280 * 720 * 3:]
        for i, row in enumerate(rows):
            offset = ((y + i) * 1280 + x) * 3
            pixels[offset:offset + 3 * len(row)] = b"".join(bytes(rgb) for rgb in row)
        expected = bytes(max(rgb) > 120 for row in rows for rgb in row)
        self.assertEqual(files.lit(bytes(frame), (x, y, x + 4, y + 2)), expected)

    def test_lit_refuses_regions_that_would_wrap_to_the_next_row(self):
        with self.assertRaises(ValueError):
            files.lit(screen((0, 1)), (1279, 0, 1281, 1))

    def test_lit_rejects_truncation_even_after_the_box(self):
        with self.assertRaises(ValueError):
            files.lit(screen()[:-1], (31, 17, 35, 19))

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


class InitialInputTests(unittest.TestCase):
    def test_initial_input_requires_one_current_desktop_and_files_snapshot(self):
        from tools.tests.test_run_disk_layouts import files_frame, ready_init

        desktop = object.__new__(files.Desktop)
        init = ready_init()
        shown = b"WINDOW:SETTINGS:SHOWN:00000000000000000001\n"
        for state in (1, 2):  # Damaged project keys still allow ordinary Files.
            serving = f"WINDOW:PROJECTS:SERVING:{state:020d}\n".encode()
            base = init + shown + serving
            ready = files_frame()
            for raw, expected in (
                (base, False),
                (base + files_frame(screen=2), False),
                (base + ready + files_frame(ready=0, screen=0, generation=0), False),
                (init + serving + ready, False),
                (init + shown + ready, False),
                (base + ready, True),
            ):
                desktop.serial = mock.Mock(return_value=raw)
                with self.subTest(state=state, expected=expected, size=len(raw)):
                    desktop.until = lambda step, look: self.assertEqual(look(), expected)
                    desktop.ready(state)
                    desktop.serial.assert_called_once_with()


if __name__ == "__main__":
    unittest.main()
