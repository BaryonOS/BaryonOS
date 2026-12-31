"""Host checks of what tools/run_window_files_projects.py reads from a screen and a disk."""
import json
import sys
import tempfile
import unittest
from unittest import mock
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import run_window_files_projects as files
import run_window_sheets as sheets


def screen(*lit) -> bytes:
    pixels = bytearray(1280 * 720 * 3)
    for x, y in lit:
        pixels[(y * 1280 + x) * 3:(y * 1280 + x) * 3 + 3] = b"\xff\xff\xff"
    return b"P6\n1280 720\n255\n" + bytes(pixels)


# The name " UTC" after the clock moves its digits to the left.
CLOCKS = {"09": files.UTC_HOURS, "12": files.HOURS}


def clock_screen(hour, *extra) -> bytes:
    # Native fixed-RTC captures, cropped to both Inter 100% hour digits.
    packed = {
        "09": "0000000000000000000000003c3c2666624242424266423c621026183c0c0000000000000000000000000000",
        "12": "000000000000000000000000183c16661042106010201010100810047e7e0000000000000000000000000000",
    }
    bits = int.from_bytes(bytes.fromhex(packed[hour]), "little")
    left, top, *_ = CLOCKS[hour]
    ink = [(left + i % 16, top + i // 16) for i in range(16 * 22) if bits >> i & 1]
    return screen(*ink, *extra)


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

    def test_partial_screendump_preserves_the_original_failure(self):
        with self.desktop() as desktop:
            report = {"error": "QMP timed out", "passed": False}
            desktop.last = screen()[:-1]
            (desktop.directory / "screen-01.ppm").write_bytes(desktop.last)
            files.failure_evidence(report, desktop, desktop.directory.parent)
        self.assertEqual(report["error"], "QMP timed out")
        self.assertFalse(report["passed"])
        self.assertNotIn("screen", report)
        self.assertNotIn("status_line", report)
        self.assertIn("screen_error", report)
        self.assertFalse((desktop.directory.parent / "failed-screen.png").exists())

    def test_complete_failure_screen_keeps_status_and_png(self):
        with self.desktop() as desktop:
            report = {"error": "timeout", "passed": False}
            desktop.last = screen()
            path = desktop.directory / "screen-01.ppm"
            path.write_bytes(desktop.last)
            with mock.patch.object(files, "BUILD", desktop.directory.parent):
                files.failure_evidence(report, desktop, desktop.directory.parent)
        self.assertEqual(report["screen"], "guest/screen-01.ppm")
        self.assertEqual(report["status_line"], files.fingerprint(desktop.last, files.STATUS))
        self.assertEqual((desktop.directory.parent / "failed-screen.png").read_bytes(),
                         files.encode_png(desktop.last))

    def test_sheets_main_keeps_last_frame_without_reopening_qmp(self):
        build = self.directory.parent / "sheets"
        build.mkdir()
        qemu = build / "qemu"
        qemu.write_bytes(b"inert host fixture")
        source = "0" * 64
        (build / "manifest.json").write_text(json.dumps({
            "kernel_feature": sheets.FEATURE, "source_sha256": source,
        }))

        def desktop(directory, *args):
            directory.mkdir()
            frame = screen()
            (directory / "screen-00.ppm").write_bytes(frame)
            return mock.Mock(directory=directory, last=frame, steps=[], remaining_s=[])

        def fails(start):
            start("again", None)
            raise TimeoutError("G0 shared deadline")

        with (mock.patch.object(sheets, "BUILD", build),
              mock.patch.object(files, "BUILD", build),
              mock.patch.object(sheets, "source_hash", return_value=source),
              mock.patch.object(sheets.net, "check_esp"),
              mock.patch.object(sheets, "environment", return_value={"PATH": ""}),
              mock.patch.object(sheets.shutil, "which", return_value=str(qemu)),
              mock.patch.object(sheets, "Desktop", side_effect=desktop),
              mock.patch.object(sheets.v, "create_image",
                                side_effect=lambda path, *_: path.write_bytes(b"fixture")),
              mock.patch.object(sheets, "CASES", {sheets.FEATURE: fails}),
              mock.patch.object(sheets.argparse.ArgumentParser, "parse_args",
                                return_value=mock.Mock(reopen=False)),
              mock.patch("builtins.print")):
            self.assertEqual(sheets.main(), 1)

        report = json.loads((build / f"window-sheets-{sheets.FEATURE}-report.json").read_text())
        self.assertFalse(report["passed"])
        self.assertEqual(report["error"], "G0 shared deadline")
        root = build / report["run_directory"]
        self.assertEqual((root / "failed-screen.png").read_bytes(), files.encode_png(screen()))
        self.assertEqual(report["screen"], str((root / "again/screen-00.ppm").relative_to(build)))
        self.popen.assert_not_called()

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
                for other in (b"", b"LANGUAGE:FIRMWARE:%020d\n" % 0):
                    desktop.serial = mock.Mock(return_value=other)
                    self.assertRaisesRegex(ValueError, "language of the firmware", desktop.stop)
                english = b"LANGUAGE:FIRMWARE:%020d\n" % int.from_bytes(b"en", "little")
                desktop.serial = mock.Mock(return_value=english)
                self.assertEqual(desktop.stop(), b"disk")
        self.assert_reaped()
        self.pipe.return_value.close.assert_called_once_with()


class WaitTests(unittest.TestCase):
    def test_clock_uses_the_confirmed_hour_and_waits_for_the_restored_zone(self):
        first, second = mock.MagicMock(), mock.MagicMock()
        for desktop in (first, second):
            desktop.__enter__.return_value = desktop
            desktop.until.side_effect = lambda name, check: next(
                value for _ in range(10) if (value := check()))
        # A partial repaint and a single wrong sample must not become the reference.
        utc, local = "6122ee12b769e78e", "47c3cc74740cc841"
        first.frame.side_effect = [utc, "partial", utc, local, local, "late"]
        second.frame.side_effect = [local] * 4 + [utc, utc]

        def shown(zone):
            return f"WINDOW:SETTINGS:SHOWN:{zone << 9:020d}\r\n".encode()

        first.serial.side_effect = [shown(n) for n in (2, 3, 4, 5, 4, 5, 5, 5, 5, 5)]
        second.serial.side_effect = [b"", shown(0), shown(5), shown(5), shown(1), shown(1)]
        with (mock.patch.object(files, "fingerprint", side_effect=lambda frame, box: frame),
              mock.patch.object(files, "lit", return_value=b"\x01")):
            files.time_zone(mock.Mock(side_effect=[first, second]), b"")
        self.assertEqual(first.frame.call_count, 5)
        self.assertEqual(second.frame.call_count, 6)

    def test_clock_rejects_blank_regions_before_reference_and_after_cold_start(self):
        first, second = mock.MagicMock(), mock.MagicMock()
        for desktop in (first, second):
            desktop.__enter__.return_value = desktop
            desktop.until.side_effect = lambda name, check: next(
                value for _ in range(20) if (value := check()))
        blank = screen()
        utc, local = clock_screen("09"), clock_screen("12")
        first.frame.side_effect = [blank, utc, blank, blank, utc, local, local]
        second.frame.side_effect = [blank, local, local, utc, utc]

        def shown(zone):
            return f"WINDOW:SETTINGS:SHOWN:{zone << 9:020d}\r\n".encode()

        first.serial.side_effect = [shown(n) for n in (2, 3, 4, 5, 4, 5)] + [shown(5)] * 10
        second.serial.side_effect = [shown(5)] * 3 + [shown(1)] * 2
        files.time_zone(mock.Mock(side_effect=[first, second]), b"")
        self.assertEqual(first.frame.call_count, 7)
        self.assertEqual(second.frame.call_count, 5)

    def test_clock_hour_excludes_colon_and_minute_repaints(self):
        for hour, expected in (("09", "6122ee12b769e78e"), ("12", "47c3cc74740cc841")):
            with self.subTest(hour=hour):
                box = CLOCKS[hour]
                original = clock_screen(hour)
                repainted = clock_screen(hour, *[(x, y) for y in range(690, 712)
                                                for x in range(box[2], box[2] + 22)])
                self.assertEqual(files.fingerprint(original, box), expected)
                self.assertEqual(files.fingerprint(repainted, box), expected)

    def test_clock_does_not_learn_a_bright_overlay_as_the_hour(self):
        first, second = mock.MagicMock(), mock.MagicMock()
        for desktop in (first, second):
            desktop.__enter__.return_value = desktop
            desktop.until.side_effect = lambda name, check: next(
                value for _ in range(20) if (value := check()))
        utc, local = clock_screen("09"), clock_screen("12")
        covered = screen(*[(x, y) for y in range(690, 712) for x in range(1159, 1228)])
        first.frame.side_effect = [utc, covered, covered, local, local]
        second.frame.side_effect = [local, local, utc, utc]

        def shown(zone):
            return f"WINDOW:SETTINGS:SHOWN:{zone << 9:020d}\r\n".encode()

        first.serial.side_effect = [shown(n) for n in (2, 3, 4, 5, 4, 5)] + [shown(5)] * 8
        second.serial.side_effect = [shown(5)] * 2 + [shown(1)] * 2
        files.time_zone(mock.Mock(side_effect=[first, second]), b"")
        self.assertEqual(first.frame.call_count, 5)
        self.assertEqual(second.frame.call_count, 4)

    def test_expired_wait_identifies_the_pending_step_without_claiming_it(self):
        desktop = object.__new__(files.Desktop)
        desktop.steps, desktop.remaining_s, desktop.deadline = ["opened"], [50.0], 240.0
        with mock.patch.object(files.time, "monotonic", side_effect=[202.5, 240.1]):
            with self.assertRaisesRegex(TimeoutError, "before send.*cold cells.*37.6s.*37.5s"):
                desktop.until("cold cells", mock.Mock(side_effect=TimeoutError("before send")))
        self.assertEqual(desktop.steps, ["opened"])
        self.assertEqual(desktop.remaining_s, [50.0])
        self.assertEqual(desktop.deadline, 240.0)

    def test_matching_frame_after_deadline_is_not_a_pass(self):
        desktop = object.__new__(files.Desktop)
        desktop.steps, desktop.remaining_s, desktop.deadline = [], [], 240.0
        with mock.patch.object(files.time, "monotonic", side_effect=[239.9, 240.01, 240.02]):
            with self.assertRaisesRegex(TimeoutError, "^desktop deadline elapsed before confirming late frame$"):
                desktop.until("late frame", lambda: b"frame")
        self.assertEqual((desktop.steps, desktop.remaining_s), ([], []))

    def test_completed_wait_records_repeated_steps_and_remaining_time(self):
        desktop = object.__new__(files.Desktop)
        desktop.steps, desktop.remaining_s, desktop.deadline = [], [], 240.0
        with mock.patch.object(files.time, "monotonic", side_effect=[202.5, 225.8, 226.0, 233.0]):
            for _ in range(2):
                self.assertEqual(desktop.until("ready", lambda: b"frame"), b"frame")
        self.assertEqual(desktop.steps, ["ready", "ready"])
        self.assertEqual(desktop.remaining_s, [14.2, 7.0])

    def test_sheets_checks_the_header_on_the_same_capture_as_the_cells(self):
        desktop = object.__new__(sheets.Desktop)
        desktop.steps, desktop.remaining_s, desktop.deadline = [], [], 240.0
        desktop.pace = 1.0
        first = screen((104, 218))
        second = screen((104, 218), (320, 130))
        desktop.frame = mock.Mock(side_effect=[first, second])
        desktop.serial = mock.Mock(return_value=b"")
        with mock.patch.object(files.time, "sleep"), mock.patch.object(
                files.time, "monotonic", side_effect=range(20)):
            cells = desktop.settled("wider", lambda now: now == files.lit(first, sheets.CELLS)
                                    and desktop.last == second)
        self.assertEqual(cells, files.lit(second, sheets.CELLS))
        self.assertEqual(desktop.frame.call_count, 2)
        self.assertEqual(desktop.steps, ["wider"])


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
