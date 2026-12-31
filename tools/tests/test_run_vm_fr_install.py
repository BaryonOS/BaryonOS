"""Host-only checks of the VM-FR installer serial evidence."""
import hashlib
import json
from pathlib import Path
import tempfile
import sys
import unittest
import uuid
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import install_disk
from run_vm_fr_install import ROOT, PLAN_HD, DRIVES_HD, inspect_drives, check_cancelled, check_frame, check_serial, copy_medium, ends, fill, panel_hash

STAGES = (
    b"BOOT:INSTALLER_PREVIEW:READY",
    b"BOOT:INSTALLER_PREVIEW:CONTINUE",
    b"BOOT:INSTALLER:TOKEN",
    b"BOOT:SIGNED:OK",
    b"BOOT:EBS_OK",
    b"INSTALLER:START",
    b"WINDOW:DISPLAY:WIDTH:00000000000000001280",
    b"WINDOW:DISPLAY:HEIGHT:00000000000000000720",
    b"INSTALLER:TARGET:00000000000067108864",
)
SERIAL = b"\n".join(STAGES) + b"\n"


class DriveInspection(unittest.TestCase):
    def test_the_disk_with_parts_has_two_whole_tables(self):
        with tempfile.TemporaryDirectory() as tmp:
            disk = Path(tmp) / "disk.img"
            with disk.open("xb") as file:
                file.truncate(34_000_000_000)
            written = fill(disk)
            self.assertEqual(ends(disk), written)
            with disk.open("rb") as file:
                entries = install_disk._gpt(file, disk.stat().st_size // 512)[1]
        self.assertEqual(entries[:16], uuid.UUID("c12a7328-f81f-11d2-ba4b-00a0c93ec93b").bytes_le)
        self.assertEqual(entries[56:78].decode("utf-16-le"), "EFI system ")

    def test_changed_full_hd_plan_blocks_input(self):
        with tempfile.TemporaryDirectory(dir=ROOT) as tmp:
            machine = Mock()
            machine.lines.return_value = b""
            frames = iter([b"plan", b"changed outside the panel"])

            def dump(command, args):
                (ROOT / args["filename"]).write_bytes(next(frames))

            machine.control.command.side_effect = dump
            machine.until.side_effect = lambda visible: self.assertTrue(visible())
            with patch("run_vm_fr_install.panel_hash", return_value=PLAN_HD):
                with self.assertRaisesRegex(ValueError, "plan changed"):
                    inspect_drives(machine, Path(tmp), full_hd=True)
            machine.keys.assert_not_called()

    def test_escape_requires_restored_pixels_outside_the_panel(self):
        for restored in (True, False):
            with self.subTest(restored=restored), tempfile.TemporaryDirectory(dir=ROOT) as tmp:
                machine = Mock()
                machine.lines.return_value = b""
                frames = iter([b"plan", b"plan", b"list", b"partial", b"plan" if restored else b"partial"])

                def dump(command, args):
                    self.assertEqual(command, "screendump")
                    (ROOT / args["filename"]).write_bytes(next(frames))

                def until(visible):
                    if not visible() and not visible():
                        raise TimeoutError

                machine.control.command.side_effect = dump
                machine.until.side_effect = until
                with patch("run_vm_fr_install.install.press"), \
                        patch("run_vm_fr_install.panel_hash", side_effect=[PLAN_HD, PLAN_HD, DRIVES_HD, PLAN_HD, PLAN_HD]):
                    if restored:
                        inspect_drives(machine, Path(tmp), full_hd=True)
                        self.assertEqual((Path(tmp) / "back.ppm").read_bytes(), b"plan")
                    else:
                        with self.assertRaises(TimeoutError):
                            inspect_drives(machine, Path(tmp), full_hd=True)


class VmFrPreviewCancellation(unittest.TestCase):
    ready = STAGES[0] + b"\n"
    cancelled = b"BOOT:INSTALLER_PREVIEW:CANCELLED\n"

    def test_cancel_requires_visible_instructions_then_a_new_message(self):
        from run_vm_fr_install import check_cancel_frames

        def frame(*widths):
            rows = [b"abc" * n + bytes(3 * (80 - n)) + bytes(240) for n in widths]
            return b"P6\n80 20\n255\n" + b"".join(rows).ljust(4800, b"\0")

        ready = frame(28, 25, 20, 49, 46)
        stopped = frame(46)
        check_cancel_frames(ready, stopped)
        check_cancel_frames(frame(28, 31, 25, 20, 49, 46), stopped)
        for before, after in ((frame(), stopped), (ready, frame()), (ready, frame(1)),
                              (frame(28, 25, 20, 49), stopped), (ready, frame(28)),
                              (ready, frame(46, 25)), (ready, stopped[:-1]),
                              (ready, stopped.replace(b"80 20", b"40 40"))):
            with self.subTest(length=len(after)), self.assertRaises(ValueError):
                check_cancel_frames(before, after)

    def test_complete_preview_then_cancellation(self):
        for newline in (b"\n", b"\r\n"):
            with self.subTest(newline=newline):
                self.assertIsNone(check_cancelled((self.ready + self.cancelled).replace(b"\n", newline)))

    def test_requires_exactly_one_complete_ordered_pair(self):
        ready, cancelled = self.ready, self.cancelled
        for trace in (b"", ready, cancelled, cancelled + ready, ready * 2 + cancelled,
                      ready + cancelled * 2, ready + cancelled[:-1], ready + cancelled + b"partial"):
            with self.subTest(trace=trace), self.assertRaises(ValueError):
                check_cancelled(trace)

    def test_cancellation_cannot_hide_handover_or_failure(self):
        for marker in (*STAGES[1:6], b"BOOT:FAIL:FORMAT", b"WINDOW:FAIL:TIMEOUT", b"KERNEL:PANIC"):
            line = marker + b"\n"
            for trace in (self.ready + line + self.cancelled, self.ready + self.cancelled + line):
                with self.subTest(trace=trace), self.assertRaises(ValueError):
                    check_cancelled(trace)


class VmFrInstallSerial(unittest.TestCase):
    def test_serial_requires_the_requested_resolution(self):
        wide = SERIAL.replace(b"1280\n", b"1920\n").replace(b"0720\n", b"1080\n")
        check_serial(wide, full_hd=True)
        with self.assertRaises(ValueError):
            check_serial(wide)
        with self.assertRaises(ValueError):
            check_serial(SERIAL, full_hd=True)

    def test_frame_requires_exact_dimensions_complete_pixels_and_contrast(self):
        for full_hd, width, height in ((False, 1280, 720), (True, 1920, 1080)):
            header = f"P6\n{width} {height}\n255\n".encode()
            pixels = b"abcxyz" * (width * height // 2)
            raw = header + pixels
            check_frame(raw, full_hd=full_hd)
            with self.assertRaises(ValueError):
                check_frame(raw, full_hd=not full_hd)
            for bad in (raw[:-1], header + b"abc" * (width * height),
                        f"P6\n{height} {width}\n255\n".encode() + pixels):
                with self.assertRaises(ValueError):
                    check_frame(bad, full_hd=full_hd)

    def test_complete_boot_through_target(self):
        for newline in (b"\n", b"\r\n"):
            with self.subTest(newline=newline):
                self.assertIsNone(check_serial(SERIAL.replace(b"\n", newline)))

    def test_every_stage_required_in_order(self):
        for stage in STAGES:
            with self.subTest(missing=stage), self.assertRaises(ValueError):
                check_serial(SERIAL.replace(stage + b"\n", b""))
        for first, second in zip(STAGES, STAGES[1:]):
            with self.subTest(swapped=(first, second)), self.assertRaises(ValueError):
                check_serial(SERIAL.replace(first + b"\n" + second, second + b"\n" + first))

    def test_wrong_mode_capacity_or_field_width(self):
        for stage, wrong in zip(STAGES[-3:], (1920, 1080, 524288)):
            prefix, _, value = stage.rpartition(b":")
            for replacement in (b"%020d" % wrong, value[1:], b"0" + value):
                with self.subTest(field=prefix, value=replacement), self.assertRaises(ValueError):
                    check_serial(SERIAL.replace(stage, prefix + b":" + replacement))

    def test_repeated_queries_must_report_the_same_full_target(self):
        self.assertIsNone(check_serial(SERIAL + STAGES[-1] + b"\n"))
        for raw in (SERIAL[:-1], SERIAL + STAGES[-1][:-1] + b"5\n",
                    SERIAL + STAGES[-1][:-1], SERIAL + STAGES[1] + b"\n",
                    SERIAL + STAGES[-2] + b"\n"):
            with self.subTest(length=len(raw)), self.assertRaises(ValueError):
                check_serial(raw)

    def test_failure_or_write_right_invalidates_even_a_complete_trace(self):
        for marker in (b"BOOT:FAIL:FORMAT", b"WINDOW:FAIL:TIMEOUT", b"M2:PANIC_LINE:12",
                       b"KERNEL:PANIC", b"INSTALLER:WRITE_RIGHT"):
            for pos in (SERIAL.index(STAGES[-1]), len(SERIAL)):
                with self.subTest(marker=marker, pos=pos), self.assertRaises(ValueError):
                    check_serial(SERIAL[:pos] + marker + b"\n" + SERIAL[pos:])


class StoppedEvidenceTests(unittest.TestCase):
    def test_running_or_stopping_guest_cannot_supply_final_write_counters(self):
        from run_vm_fr_install import stop_for_evidence
        for status in ("running", "prelaunch", "shutdown", "internal-error"):
            with self.subTest(status=status):
                machine = Mock()
                machine.control.command.side_effect = [None, {"status": status}]
                with self.assertRaises(ValueError):
                    stop_for_evidence(machine)
                self.assertEqual([call.args[0] for call in machine.control.command.call_args_list],
                                 ["stop", "query-status"])


class PanelHashTests(unittest.TestCase):
    def test_hash_covers_only_the_centered_rgb_rows(self):
        for full_hd, width, height, half, left, top, panel_width, rows_count in (
            (False, 1280, 720, 2, 320, 358, 640, 4),
            (True, 1920, 1080, 3, 320, 534, 1280, 12),
        ):
            with self.subTest(full_hd=full_hd):
                header = f"P6\n{width} {height}\n255\n".encode()
                right, bottom = left + panel_width - 1, top + rows_count - 1
                rows = [bytes((i, 42, 137)) * panel_width for i in range(rows_count)]
                body = [b"abc" * width] * height
                for i, row in enumerate(rows):
                    body[top + i] = b"abc" * left + row + b"abc" * left
                raw = header + b"".join(body)
                expected = hashlib.sha256(b"".join(rows)).hexdigest()
                self.assertEqual(panel_hash(raw, half, full_hd=full_hd), expected)
                for x, y, inside in (
                    (left, top, True), (right, bottom, True),
                    (left - 1, top, False), (right + 1, bottom, False),
                    (left, top - 1, False), (right, bottom + 1, False),
                ):
                    changed = bytearray(raw)
                    changed[len(header) + (y * width + x) * 3 + 2] ^= 1
                    actual = panel_hash(bytes(changed), half, full_hd=full_hd)
                    self.assertEqual(actual != expected, inside, (x, y))

                with self.assertRaises(ValueError):
                    panel_hash(raw, half, full_hd=not full_hd)
                for invalid in (0, -1, (270 if full_hd else 360) + 1):
                    with self.assertRaises(ValueError):
                        panel_hash(raw, invalid, full_hd=full_hd)
                for bad in (raw[:-1], b"P5" + raw[2:]):
                    with self.assertRaises(ValueError):
                        panel_hash(bad, half, full_hd=full_hd)


class MediumTests(unittest.TestCase):
    def test_only_a_matching_completed_run_can_supply_the_medium(self):
        with tempfile.TemporaryDirectory() as folder:
            output = Path(folder)
            run = output / "install-empty-12345678"
            run.mkdir()
            image = run / "installation.img"
            image.write_bytes(b"fixture")
            sha = hashlib.sha256(image.read_bytes()).hexdigest()
            result = dict(case="empty", source_sha256="current", passed=True,
                          directory=run.name, install={"medium_sha256": sha})
            report = output / "install-empty.json"
            target = output / "medium.img"
            for change in (dict(passed=False), dict(case="other"), dict(source_sha256="old"),
                           dict(directory="../" + run.name), dict(install={"medium_sha256": "bad"})):
                report.write_text(json.dumps(result | change))
                with self.subTest(change=change), self.assertRaises(ValueError):
                    copy_medium(output, target, "current")
                self.assertFalse(target.exists())
            report.write_text(json.dumps(result))
            self.assertEqual(copy_medium(output, target, "current"), sha)
            self.assertEqual(target.read_bytes(), image.read_bytes())
