"""Host-only checks of the disk layout cases: what each disk holds, and that every deviation of a start is found."""
from pathlib import Path
import hashlib
import struct
import sys
import tempfile
import unittest
import unittest.mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import hw_inventory_image as esp
import install_disk as disk
import run_disk_layouts as layouts
try:
    from test_install_disk import firmware
except ModuleNotFoundError:  # Imported from another directory, as `tools.tests.…`.
    from tools.tests.test_install_disk import firmware


class DiskTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        store, image = b"synthetic store".ljust(disk.STORE_SECTORS * 512, b"\x5a"), firmware()
        for name, value in (("store_image", store), ("boot_image", image)):
            patch = unittest.mock.patch.object(layouts, name, return_value=value)
            patch.start()
            cls.addClassCleanup(patch.stop)

    def rows(self, make):
        """The partitions of a new disk; both copies of its table are valid and equal."""
        with tempfile.TemporaryDirectory() as scratch:
            path = Path(scratch) / "disk.img"
            make(path)
            total = path.stat().st_size // 512
            with path.open("rb") as file:
                table = disk._table(file, 1, total - 1, 2, total)
                self.assertEqual(disk._table(file, total - 1, 1, total - 33, total), table)
        rows = [struct.unpack_from("<16s16sQQQ", table[1], at) for at in range(0, len(table[1]), 128)]
        return [(row[0], row[2], row[3]) for row in rows if any(row[0])]

    def test_each_change_makes_exactly_its_own_fault(self):
        firmware, store, data = good = self.rows(layouts.installed())
        other, first, last = layouts.OTHER_TYPE.bytes_le, data[1], data[2]
        middle = self.rows(layouts.installed(layouts.two_data))[3][1]
        for change, expected in (
                (layouts.retype(1), [firmware, (other, *store[1:]), data]),
                (layouts.retype(2), [firmware, store, (other, *data[1:])]),
                (layouts.two_data, [firmware, store, (data[0], first, middle - 1), (data[0], middle, last)]),
                (layouts.data_over_store, [firmware, store, (data[0], store[2] - 2047, last)]),
                (layouts.other_over_data, [*good, (other, first, first + 2047)])):
            self.assertEqual(self.rows(layouts.installed(change)), expected)
        self.assertTrue(first < middle < last and middle % 2048 == 0)
        self.assertEqual(self.rows(layouts.store_with_table), [(other, disk.STORE, disk.STORE + 4095)])


class HeldTests(unittest.TestCase):
    OUTPUT = "serial_write write addr 0x00 val 0x{:02x}", "serial_write [0x00] <- 0x{:02x}"  # QEMU 8 and 11.

    def trace(self, *events, output=OUTPUT[0]):
        lines = []
        for event in events:
            if isinstance(event, bytes):
                lines += [output.format(byte) for byte in event]
            else:
                lines.append(event)
        return "\n".join(lines)

    def test_every_use_of_the_controller_after_the_loader_is_found(self):
        firmware, handoff = "pci_nvme_admin_cmd cid 1", layouts.HANDOFF
        # The interrupt register of the serial port is no output, and another device may be used.
        good = (firmware, "serial_write write addr 0x01 val 0x41", "serial_write [0x01] <- 0x41", layouts.desktop.SIGNED,
                "pci_nvme_io_cmd cid 1", handoff,  # The firmware can still flush while the loader works.
                "pci_cfg_write virtio-rng-pci 00:06.0 @0x4 <- 0x2")
        for output in self.OUTPUT:
            layouts.untouched(self.trace(*good, output=output))
            with self.assertRaises(ValueError):
                layouts.untouched(self.trace(*good, "pci_nvme_io_cmd cid 1", output=output))
        for event in ("pci_cfg_write nvme 00:09.0 @0x4 <- 0x6", "pci_nvme_mmio_read addr 0x1c size 4",
                      "pci_nvme_mmio_write addr 0x14 data 0x0 size 4", "pci_nvme_io_cmd cid 1"):
            with self.assertRaises(ValueError):
                layouts.untouched(self.trace(*good, event))
        for broken in ((handoff,), (firmware,), (firmware, handoff[:-1])):  # A trace that saw too little proves nothing.
            with self.assertRaises(ValueError):
                layouts.untouched(self.trace(*broken))


class SaveTests(unittest.TestCase):
    ACK = b"SAVE:ACK:COUNT:1\nSAVE:ACK:OBJECT:0\nSAVE:ACK:LENGTH:6\n"

    def machine(self, before=b"", saved=b"", late=b"", tail=b""):
        control = unittest.mock.Mock()
        machine = layouts.Machine(None, None, control, 0)
        serial = bytearray(before)
        machine.kernel = lambda: bytes(serial)
        machine.pause = unittest.mock.Mock()
        machine.until = lambda ready: self.assertTrue(ready())
        # These tests isolate ACK/teardown handling; readiness has separate
        # real-wait tests below. Preserve their original pause schedule.
        def wait_files(screen=1, **_):
            if screen == 2:
                machine.pause(1)
            return {"PID": 4, "BINDING_EPOCH": 1, "PRESENTED_GENERATION": screen}
        machine.wait_files = unittest.mock.Mock(side_effect=wait_files)

        def keys(*codes):
            if codes == ("ctrl", "s"):
                serial.extend(saved)
            if codes == ("f10",):
                serial.extend(late + b"WINDOW:EXIT_SLOT:10\nPOWER:S5:WRITE\n" + tail)

        machine.keys = unittest.mock.Mock(side_effect=keys)
        control.command.return_value = {"status": "shutdown"}
        return machine

    def test_only_the_timed_out_layout_boot_can_supply_the_failure_screen(self):
        frame = b"P6\n1 1\n255\n\x00\x22\x44"
        with (
            tempfile.TemporaryDirectory() as folder,
            unittest.mock.patch.object(layouts, "prepare"),
            unittest.mock.patch.dict(layouts.CASES, one=([("disk", 1, 1, lambda path: {})], None, None, "disk")),
            unittest.mock.patch.object(layouts, "volume_baseline"),
            unittest.mock.patch.object(layouts, "boot", side_effect=TimeoutError("pending")),
        ):
            root = Path(folder)
            screen = root / "failed-screen.png"
            (root / "pending-2.ppm").write_bytes(frame)
            for raw in (b"partial", frame):
                (root / "pending-1.ppm").write_bytes(raw)
                with self.assertRaisesRegex(TimeoutError, "pending"):
                    layouts.run("one", root, (), "qemu", 1, {})
                if raw == frame:
                    self.assertTrue(screen.read_bytes().startswith(b"\x89PNG"))
                else:
                    self.assertFalse(screen.exists())

    def test_layout_timeout_names_the_start_and_phase_only_for_layouts(self):
        with tempfile.TemporaryDirectory() as folder, (
            unittest.mock.patch.object(layouts.subprocess, "Popen")
        ), unittest.mock.patch.object(layouts.preview, "QmpPipe"):
            for number, expected in ((1, "^deadline$"), (2, "^start 2, Files list and presentation readiness: deadline$")):
                with self.assertRaisesRegex(TimeoutError, expected):
                    with layouts.started(Path(folder), number, (), "qemu", 1, base_env={}) as machine:
                        machine.layout_diagnostics = number == 2
                        machine.pause = unittest.mock.Mock(side_effect=TimeoutError("deadline"))
                        machine.save(number)

    def test_missing_ack_captures_once_and_still_times_out(self):
        machine = self.machine()
        machine.layout_diagnostics = True
        machine.deadline = 240
        machine.until = layouts.Machine.until.__get__(machine)
        machine.pause.side_effect = [None, None, None, TimeoutError("deadline")]
        with unittest.mock.patch.object(layouts.time, "monotonic", side_effect=[100, 231, 232]):
            with self.assertRaisesRegex(TimeoutError, "deadline"):
                machine.save_and_shutdown(1)
        self.assertIn("SAVE:ACK", machine.phase)
        machine.control.command.assert_called_once_with("screendump", {"filename": "pending-1.ppm"})
        self.assertNotIn(unittest.mock.call("f10"), machine.keys.call_args_list)
        self.assertEqual(machine.deadline, 240)

    def test_a_missing_stop_captures_once_and_sends_no_second_f10(self):
        machine = self.machine(saved=self.ACK)
        machine.save(1)
        machine.save = lambda *_: layouts.cold.product_acks(machine.kernel())
        machine.keys = unittest.mock.Mock()  # The desktop does nothing after F10.
        machine.layout_diagnostics = True
        machine.deadline = 240
        machine.until = layouts.Machine.until.__get__(machine)
        machine.pause = unittest.mock.Mock(side_effect=[None, None, TimeoutError("deadline")])
        with unittest.mock.patch.object(layouts.time, "monotonic", side_effect=[100, 231, 232]):
            with self.assertRaisesRegex(TimeoutError, "deadline"):
                machine.save_and_shutdown(1)
        self.assertEqual(machine.phase, "F10 and S5 shutdown")
        machine.control.command.assert_called_once_with("screendump", {"filename": "pending-1.ppm"})
        machine.keys.assert_called_once_with("f10")

    def test_prompt_ack_and_other_sessions_never_capture(self):
        for diagnostic in (True, False):
            machine = self.machine(saved=self.ACK)
            machine.layout_diagnostics = diagnostic
            machine.save(1)
            machine.control.command.assert_not_called()
        machine = self.machine()
        machine.until = layouts.Machine.until.__get__(machine)
        machine.pause.side_effect = [None, TimeoutError("deadline")]
        with self.assertRaises(TimeoutError):
            machine.save(1)
        machine.control.command.assert_not_called()

    def test_save_cannot_claim_an_earlier_ack(self):
        for split in (len(self.ACK), self.ACK.index(b"OBJECT")):
            with self.subTest(split=split):
                machine = self.machine(self.ACK[:split], self.ACK[split:])
                with self.assertRaises(ValueError):
                    machine.save(1)
                self.assertNotIn(unittest.mock.call("ctrl", "s"), machine.keys.call_args_list)

    def test_shutdown_cannot_add_a_save(self):
        second = self.ACK.replace(b"COUNT:1", b"COUNT:2")
        for usable, late in ((True, second), (False, self.ACK)):
            with self.subTest(usable=usable):
                machine = self.machine(saved=self.ACK if usable else b"", late=late)
                with self.assertRaises(ValueError):
                    machine.save_and_shutdown(1, usable)

    def test_partial_marker_must_resolve_before_ctrl_s(self):
        for split in range(1, len(b"SAVE:ACK:")):
            with self.subTest(split=split):
                machine = self.machine()
                machine.kernel = unittest.mock.Mock(side_effect=[b"READY\r\n" + self.ACK[:split],
                                                                 b"READY\r\n" + self.ACK])
                with self.assertRaises(ValueError):
                    machine.save(1)
                self.assertNotIn(unittest.mock.call("ctrl", "s"), machine.keys.call_args_list)

    def test_partial_marker_can_resolve_to_an_unrelated_line(self):
        machine = self.machine()
        machine.kernel = unittest.mock.Mock(side_effect=[b"S", b"SYST", b"SYSTEM\n" + self.ACK,
                                                         b"SYSTEM\n" + self.ACK])
        self.assertEqual(machine.save(1), [dict(count=1, object=0, length=6)])

    def test_save_cannot_replace_the_serial_prefix(self):
        machine = self.machine()
        machine.kernel = unittest.mock.Mock(side_effect=[b"READY\n", self.ACK, self.ACK])
        with self.assertRaises(ValueError):
            machine.save(1)

    def test_live_partial_line_and_no_save_are_allowed(self):
        machine = self.machine(b"WINDOW:INI", b"T\n" + self.ACK)
        self.assertEqual(machine.save_and_shutdown(1), ([dict(count=1, object=0, length=6)], "shutdown"))
        self.assertEqual(self.machine().save_and_shutdown(1, False), ([], "shutdown"))

    def test_shutdown_rejects_an_unfinished_ack(self):
        for tail in (b"SAVE:ACK:COUNT:2\n", b"SAVE:ACK:COUNT:2", b"SAVE:A", b"SAVE:AC\r\n"):
            with self.subTest(tail=tail), self.assertRaises(ValueError):
                self.machine(saved=self.ACK, tail=tail).save_and_shutdown(1)

    def test_exit_before_shutdown_is_not_a_normal_exit(self):
        with self.assertRaises(ValueError):
            self.machine(saved=self.ACK + b"WINDOW:EXIT_SLOT:10\n").save_and_shutdown(1)

    def test_shutdown_cannot_replace_the_serial_prefix(self):
        machine = self.machine(saved=self.ACK)
        machine.control.command.side_effect = lambda _: self.replace_serial(machine)
        with self.assertRaises(ValueError):
            machine.save_and_shutdown(1)

    def replace_serial(self, machine):
        machine.kernel = lambda: b"POWER:S5:WRITE\n"
        return {"status": "shutdown"}


class VerdictTests(unittest.TestCase):
    def test_the_disk_with_other_partitions_keeps_no_place_of_the_installer(self):
        store = b"synthetic store".ljust(disk.STORE_SECTORS * 512, b"\x5a")
        with tempfile.TemporaryDirectory() as folder, \
                unittest.mock.patch.object(layouts, "store_image", return_value=store), \
                unittest.mock.patch.object(layouts, "boot_image", return_value=firmware()):
            path = Path(folder) / "disk.img"
            data = layouts.among_others(path)
            with path.open("rb") as file:
                _, entries, first, last = disk._gpt(file, path.stat().st_size // 512)
                rows = [struct.unpack_from("<16s16sQQ", entries, at * 128) for at in range(8)]
                own = {row[0]: row[2:] for row in (rows[1], rows[3], rows[5])}
                place, end = own[esp.ESP_TYPE.bytes_le]
                esp.check_loaders(disk._read(file, place, end - place + 1))
                held = own[disk.STORE_TYPE.bytes_le]
                self.assertEqual(disk._read(file, held[0], disk.STORE_SECTORS), store)
        self.assertEqual((data[0], data[0] + data[1] - 1), own[disk.DATA_TYPE.bytes_le])
        self.assertFalse({2048, 133_120, 921_600} & {at for at, _ in own.values()})
        self.assertEqual(rows[7], (bytes(16), bytes(16), 0, 0))
        spans = sorted(row[2:] for row in rows[:7])
        self.assertTrue(first <= spans[0][0] and spans[-1][1] <= last)
        self.assertTrue(all(left[1] < right[0] for left, right in zip(spans, spans[1:])))
        self.assertTrue(all(at % 2048 == 0 and (end + 1) % 2048 == 0 for at, end in spans))

    def test_uncertain_disk_identity_stops_before_handover(self):
        for case, reason in (("clone", "COPY"), ("unreadable-peer", "OTHER_UNREAD"),
                             ("copy-before-error", "COPY"), ("copy-after-error", "COPY")):
            with self.subTest(case=case):
                boot = self.good(case)
                self.assertEqual(boot["kernel"], [f"BOOT:FAIL:{reason}"])
                self.assertEqual(boot["written"], [])
                for continued in (["DISK:REJECTED"], ["DISK:CAPTURED"]):
                    problems = layouts.verdict(case, boot | {"kernel": continued}, b"")
                    self.assertEqual([problem.partition(":")[0] for problem in problems], ["kernel"])

    def good(self, case):
        """A start as it must be."""
        drives, reason, marks, target = layouts.CASES[case]
        ends = reason not in layouts.STOPS and case not in (layouts.HELD, layouts.SILENT)
        return dict(
            loader=layouts.desktop.CASES["release"][1] if not reason else ["another start"],
            refusals=[f"BOOT:DISK:REJECTED:{reason}"] if reason and ends else [],
            kernel=marks + (["WINDOW:CASE:PASS", *["NVME:STOPPED"] * ("NVME:INSTALLED" in marks), "POWER:S5:WRITE"]
                            if ends else []),
            acks=[dict(count=1, object=0, length=6)] if target else [], status="shutdown" if ends else None,
            changed=[target] if target else [], written=[target] if target else [])

    def test_every_deviation_is_found(self):
        for case, (drives, reason, _, target) in layouts.CASES.items():
            good = self.good(case)
            self.assertEqual(layouts.verdict(case, good, b"baryon"), [], case)
            wrong = dict(refusals=["BOOT:DISK:REJECTED:OTHER"], kernel=good["kernel"][1:] or ["DISK:CAPTURED"],
                         acks=[dict(count=2, object=0, length=6)], status="running",
                         changed=[name for name, *_ in drives if name != target] or [], written=["other", "disk"])
            if not reason:
                wrong["loader"] = good["loader"][1:]
            for key, value in wrong.items():
                if value != good[key]:
                    with self.subTest(case=case, key=key):
                        self.assertEqual(len(layouts.verdict(case, good | {key: value}, b"baryon")), 1)

    def test_only_the_interrupted_start_relaxes_page_validation(self):
        make = unittest.mock.Mock(return_value=(0, 1))
        drives = [("disk", 9, 1, make)]
        with (unittest.mock.patch.dict(layouts.CASES, {layouts.STUCK_STOP: (drives, "", [], "disk")}),
              unittest.mock.patch.object(layouts, "prepare"),
              unittest.mock.patch.object(layouts, "volume_baseline", return_value="before"),
              unittest.mock.patch.object(layouts, "boot", return_value={}),
              unittest.mock.patch.object(layouts, "verdict", return_value=[]),
              unittest.mock.patch.object(layouts, "stored", return_value={}) as stored):
            layouts.run(layouts.STUCK_STOP, Path("unused"), (), "qemu", 240, {})
        self.assertEqual([call.kwargs for call in stored.call_args_list],
                         [dict(torn=True, cut=True), dict(torn=False, cut=False)])

    def test_hash_skips_only_the_specified_sectors(self):
        with tempfile.TemporaryDirectory() as scratch:
            path = Path(scratch) / "disk.img"
            raw = b"".join(bytes([n % 251]) * 512 for n in range(4100))
            path.write_bytes(raw)
            expected = raw[:512] + raw[1024:2051 * 512] + raw[2053 * 512:]
            self.assertEqual(layouts.outside(path, (1, 1), (2051, 2)), hashlib.sha256(expected).hexdigest())
            for ranges in (((1, 2), (2, 1)), ((2, 1), (1, 1)), ((4099, 2),), ((-1, 1),), ((4100, 0),)):
                with self.subTest(ranges=ranges), self.assertRaises(ValueError):
                    layouts.outside(path, *ranges)

    def test_standalone_volume_keeps_its_canaries(self):
        with tempfile.TemporaryDirectory() as scratch, unittest.mock.patch.object(layouts, "soak_check") as check:
            path = Path(scratch) / "volume.img"
            data = layouts.volume(path)
            before = layouts.volume_baseline(path, data)
            check.return_value = dict(objects=[dict(versions=[dict(content_hex=b"note".hex())])])
            layouts.stored(path, data, before, None, b"note")
            self.assertEqual(check.call_args.args[0], path.read_bytes())
            with path.open("ab") as file:
                file.write(bytes(512))
            with self.assertRaisesRegex(ValueError, "outside the volume"):
                layouts.stored(path, data, before, None, b"note")

    def test_large_blank_partition_scope_excludes_neither_head_nor_neighbour(self):
        first, count = 2048, 64 * 2048
        self.assertEqual(layouts.partition_scope((first, count - 1)), layouts.SCOPE)
        self.assertEqual(layouts.partition_scope((0, count)), layouts.SCOPE)
        data = first, count
        self.assertEqual(layouts.partition_scope(data), count - 4)
        with tempfile.TemporaryDirectory() as scratch:
            path = Path(scratch) / "blank.img"
            with path.open("wb") as file:
                file.truncate((first + count + 1) * 512)
            before = layouts.volume_baseline(path, data)
            for sector in (first + 3, first + count):
                with path.open("r+b") as file:
                    file.seek(sector * 512)
                    file.write(b"x")
                with self.assertRaisesRegex(ValueError, "outside the volume"):
                    layouts.stored(path, data, before, None, b"note")
                with path.open("r+b") as file:
                    file.seek(sector * 512)
                    file.write(b"\0")
            # An unchanged disk cannot stand in for an acknowledged save.
            with self.assertRaisesRegex(ValueError, "table sectors"):
                layouts.stored(path, data, before, None, b"note")
            with path.open("r+b") as file:
                file.seek((first + 4 + layouts.volume_disk.TABLE_SECTORS) * 512)
                file.write(b"NOSVOL02")
            with self.assertRaisesRegex(ValueError, "former second table"):
                layouts.stored(path, data, before, None, b"note")

    def test_only_the_volume_may_change(self):
        first, used = 2048, (4 + layouts.SCOPE) * 512
        before = bytes(first * 512 + used + 512)
        with tempfile.TemporaryDirectory() as scratch, unittest.mock.patch.object(layouts, "soak_check") as check:
            path = Path(scratch) / "disk.img"
            path.write_bytes(before)
            data = (first, 4 + layouts.SCOPE + 1)
            baseline = layouts.volume_baseline(path, data)
            check.return_value = dict(objects=[dict(versions=[dict(content_hex=b"note".hex())])])
            for at in (0, first * 512 - 1, first * 512, first * 512 + 4 * 512 - 1, first * 512 + used, len(before) - 1):
                raw = bytearray(before)
                raw[at] = 1
                path.write_bytes(raw)
                with self.assertRaisesRegex(ValueError, "outside the volume"):
                    layouts.stored(path, data, baseline, None, b"note")
            raw = bytearray(before)
            raw[first * 512 + 4 * 512] = raw[first * 512 + used - 1] = 1
            path.write_bytes(raw)
            layouts.stored(path, data, baseline, None, b"note")
            with self.assertRaisesRegex(ValueError, "text differs"):
                layouts.stored(path, data, baseline, None, b"other")


def files_frame(pid=4, epoch=1, ready=1, screen=1, generation=2):
    fields = (("PID", pid), ("BINDING_EPOCH", epoch), ("READY", ready),
              ("SCREEN", screen), ("PRESENTED_GENERATION", generation))
    return (b"WINDOW:FILES:SNAPSHOT:BEGIN\n"
            + b"".join(f"WINDOW:FILES:{name}:{value:020d}\n".encode() for name, value in fields)
            + b"WINDOW:FILES:SNAPSHOT:END\n")


def ready_init():
    fields = (("INIT_PID", 1), ("INITMASK", 255), ("INIT_STARTED", 1),
              ("STORAGE_STATE", 2), ("GENERATION", 1), ("RECOVERIES", 0), ("REBIND_ACKS", 0))
    return (b"\n".join(marker.encode() for marker in layouts.cold.preview.BOOT)
            + b"\nWINDOW:MANIFEST:PASS\nWINDOW:INIT:SNAPSHOT:BEGIN\n"
            + b"".join(f"WINDOW:{name}:{value:020d}\n".encode() for name, value in fields)
            + b"WINDOW:INIT:SNAPSHOT:END\n")


class FilesReadinessTests(unittest.TestCase):
    def test_backend_ready_is_not_completed_files_list_or_presentation(self):
        init = ready_init()
        self.assertTrue(layouts.cold.product_ready(init, viewer=True))
        self.assertIsNone(layouts.files_ready(init))
        for frame in (files_frame(ready=0, screen=0, generation=0),
                      files_frame(screen=2), files_frame(generation=0)):
            self.assertIsNone(layouts.files_ready(init + frame))
        self.assertEqual(layouts.files_ready(init + files_frame())["PID"], 4)

    def test_last_frame_and_current_init_binding_are_required(self):
        init, ready = ready_init(), files_frame()
        for raw in (init + ready + files_frame(ready=0, screen=0, generation=0),
                    init + ready + ready_init().split(b"WINDOW:MANIFEST:PASS\n")[1],
                    init + ready + b"WINDOW:FILES:SNAPSHOT:BEG"):
            self.assertIsNone(layouts.files_ready(raw))
        for identity in ((5, 1), (4, 2)):
            self.assertIsNone(layouts.files_ready(init + ready, identity=identity))
        self.assertIsNone(layouts.files_ready(init + ready, after_generation=2))
        editor = init + ready + files_frame(screen=2, generation=3)
        self.assertEqual(layouts.files_ready(editor, 2, identity=(4, 1), after_generation=2)["PRESENTED_GENERATION"], 3)

    def test_torn_duplicate_noncanonical_and_overflowing_frames_never_certify(self):
        good = files_frame()
        lines = good.splitlines(keepends=True)
        wrong = [b"", b"".join(lines[:-1]), b"".join(lines[1:]),
                 b"".join([*lines[:2], lines[1], *lines[2:]]),
                 good.replace(b":READY:00000000000000000001", b":READY:00000000000000000002"),
                 good.replace(b":PID:00000000000000000004", b":PID:00000000000000000000"),
                 good.replace(b":BINDING_EPOCH:00000000000000000001", b":BINDING_EPOCH:18446744073709551616"),
                 good.replace(b":SCREEN:00000000000000000001", b":SCREEN:1"),
                 good.replace(b":SCREEN:", b":OTHER:"),
                 b"".join([lines[0], lines[2], lines[1], *lines[3:]]),
                 good.replace(lines[0], lines[0] * 2)]
        for raw in wrong:
            with self.subTest(raw=raw):
                self.assertIsNone(layouts.files_ready(ready_init() + raw))

    def test_one_enter_then_editor_confirmation_precedes_first_character(self):
        serial = bytearray(ready_init() + files_frame(ready=0, screen=0, generation=0))
        machine = layouts.Machine(None, None, unittest.mock.Mock(), 240)
        machine.kernel = lambda: bytes(serial)
        pending = [files_frame()]
        keys = []
        def pause(seconds):
            if pending:
                serial.extend(pending.pop(0))
            else:
                self.assertIn(SaveTests.ACK, serial, "wait after readiness but before save")
                self.assertEqual(seconds, 1)  # Existing post-ACK no-extra-write observation.
        machine.pause = pause
        def press(*codes):
            if codes == ("ret",):
                self.assertEqual(layouts.files_ready(bytes(serial))["SCREEN"], 1)
                serial.extend(files_frame(ready=0, screen=0, generation=0))
                pending.append(files_frame(screen=2, generation=3))
            elif len(codes) == 1:
                self.assertEqual(layouts.files_ready(bytes(serial), 2)["SCREEN"], 2)
            if codes == ("ctrl", "s"):
                serial.extend(SaveTests.ACK)
            keys.append(codes)
        machine.keys = press
        self.assertEqual(machine.save(1), [dict(count=1, object=0, length=6)])
        self.assertEqual(keys, [("ret",), *(tuple(char) for char in "baryon"), ("ctrl", "s")])
        self.assertEqual(machine.deadline, 240)

    def test_pending_files_sends_no_initial_key_and_offline_cases_keep_their_oracle(self):
        machine = layouts.Machine(None, None, unittest.mock.Mock(), 240)
        machine.kernel = lambda: ready_init() + files_frame(ready=0, screen=0, generation=0)
        machine.keys = unittest.mock.Mock()
        machine.pause = unittest.mock.Mock(side_effect=TimeoutError("unchanged deadline"))
        with self.assertRaisesRegex(TimeoutError, "unchanged deadline"):
            machine.save(1)
        machine.keys.assert_not_called()
        offline = SaveTests().machine()
        offline.save_and_shutdown(1, False)
        offline.wait_files.assert_not_called()


class NotClosedTests(unittest.TestCase):
    def test_the_app_that_did_not_close_is_named_once_per_app(self):
        for transcript, names in (
            (b"WINDOW:EXIT_SLOT:7\n", ""),
            (b"WINDOW:APP_NOT_CLOSED:7", ""),  # the line is not complete yet
            (b"x\nWINDOW:APP_NOT_CLOSED:7\r\n", "Calculator"),
            (b"WINDOW:APP_NOT_CLOSED:3\nWINDOW:APP_NOT_CLOSED:3\nWINDOW:APP_NOT_CLOSED:11\n", "Files and Diagnostics"),
            (b"WINDOW:APP_NOT_CLOSED:12\n", "the app in slot 12"),
        ):
            with self.subTest(transcript=transcript):
                self.assertEqual(layouts.not_closed(transcript), names)


class NativeFilesStateTests(unittest.TestCase):
    def test_actual_kernel_helper_rejects_dead_replaced_and_unprocessed_bindings(self):
        import shutil
        import subprocess
        source = (Path(__file__).resolve().parents[2] / "kernel/src/m2/m3/window_session.rs").read_text()
        first = source.index("fn files_state(")
        start = source.index("{", first)
        depth, end = 0, None
        for at in range(start, len(source)):
            depth += (source[at] == "{") - (source[at] == "}")
            if depth == 0:
                end = at + 1
                break
        self.assertIsNotNone(end)
        actual = source[first:end]
        harness = r'''
use std::cell::Cell;
const MATERIAL: usize = 3;
#[derive(Clone, Copy)] enum Status { Live, Dead, Dying }
#[derive(Clone, Copy)] struct Process { pid: u64, status: Status }
struct State { processes: [Process; 4], words: [u64; 100], reads: Cell<usize> }
fn word(s: &State, slot: usize, at: u64) -> u64 {
    assert!(matches!(s.processes[slot].status, Status::Live), "read of dead app");
    s.reads.set(s.reads.get() + 1); s.words[at as usize / 8]
}
''' + actual + r'''
#[test] fn current_identity_and_processed_epoch_precede_readiness() {
    let mut s = State { processes: [Process { pid: 4, status: Status::Live };4], words: [0;100], reads: Cell::new(0) };
    for (at,value) in [(400,1),(504,1),(624,7),(704,1),(712,3)] { s.words[at/8]=value; }
    assert_eq!(files_state(&s,4,3),[4,3,1,1,7]);
    s.words[400/8]=0; assert_eq!(files_state(&s,4,3),[4,3,0,0,0]);
    s.words[400/8]=1;
    assert_eq!(files_state(&s,4,4),[4,4,0,0,0]);
    s.words[704/8]=2; assert_eq!(files_state(&s,4,3),[4,3,0,0,0]);
    s.words[704/8]=1; s.words[624/8]=0; assert_eq!(files_state(&s,4,3),[4,3,0,0,0]);
    s.words[624/8]=8; s.words[504/8]=2; assert_eq!(files_state(&s,4,3),[4,3,1,2,8]);
    s.reads.set(0); assert_eq!(files_state(&s,5,3),[0,3,0,0,0]); assert_eq!(s.reads.get(),0);
    assert_eq!(files_state(&s,0,3),[0,3,0,0,0]); assert_eq!(s.reads.get(),0);
    for status in [Status::Dead, Status::Dying] {
        s.processes[MATERIAL].status=status;
        assert_eq!(files_state(&s,4,3),[0,3,0,0,0]); assert_eq!(s.reads.get(),0);
    }
}
'''
        rustup = Path("/snap/rustup/current/bin/rustup")
        command = str(rustup) if rustup.is_file() else shutil.which("rustup")
        self.assertIsNotNone(command, "Rust 1.101 is required for the actual-source host test")
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            (root / "files.rs").write_text(harness)
            compiled = subprocess.run([command, "run", "1.101.0", "rustc", "--edition=2021", "--test",
                                       str(root / "files.rs"), "-o", str(root / "files-test")],
                                      text=True, capture_output=True)
            self.assertEqual(compiled.returncode, 0, compiled.stdout + compiled.stderr)
            result = subprocess.run([str(root / "files-test")], text=True, capture_output=True)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

if __name__ == "__main__":
    unittest.main()
