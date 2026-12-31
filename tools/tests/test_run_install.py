"""Host-only checks of the installer test disks: a write that is not allowed never passes."""
import json
import os
from pathlib import Path
import struct
import sys
import tempfile
import unittest
import unittest.mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import install_disk
import install_order
import run_install as ri
try:
    from test_install_disk import firmware
except ModuleNotFoundError:  # Imported from another directory, as `tools.tests.…`.
    from tools.tests.test_install_disk import firmware


class MediumPayloadTests(unittest.TestCase):
    def test_only_the_two_valid_gpt_copies_may_differ(self):
        with tempfile.TemporaryDirectory() as tmp:
            first, second = (Path(tmp) / name for name in ("first.img", "second.img"))
            for path in (first, second):
                install_disk.write(path, b"store", firmware(), ri.SIZE, medium=True)
            self.assertNotEqual(ri.digest(first), ri.digest(second))
            expected = ri.medium_payload(first, ri.SIZE)
            self.assertEqual(ri.medium_payload(second, ri.SIZE, expected), expected)
            raw = ri.digest(second)
            evidence = ri.service.medium_evidence(second, ri.SIZE, raw)
            self.assertEqual(evidence, {"medium_sha256": raw, "medium_payload_sha256": expected})
            with self.assertRaisesRegex(ValueError, "medium was written"):
                ri.service.medium_evidence(second, ri.SIZE, ri.digest(first))
            with second.open("r+b") as disk:
                disk.seek((ri.FIRST + install_disk.FIRMWARE) * install_disk.SECTOR)
                disk.write(b"other")
            with self.assertRaisesRegex(ValueError, "payload"):
                ri.medium_payload(second, ri.SIZE, expected)
            with first.open("r+b") as disk:
                disk.seek(-install_disk.SECTOR, 2)
                disk.write(b"!")
            with self.assertRaises(ValueError):
                ri.medium_payload(first, ri.SIZE, expected)


class FinalWriteTests(unittest.TestCase):
    def test_write_during_stop_is_counted_even_if_the_bytes_did_not_change(self):
        machine = unittest.mock.Mock()
        counters = dict.fromkeys(ri.COUNTERS, 0)
        def command(name):
            if name == "stop":
                counters["wr_operations"] += 1
            if name == "query-status":
                return {"status": "paused"}
            if name == "query-blockstats":
                return [{"device": "target", "stats": counters.copy()}]
            return None

        machine.control.command.side_effect = command
        self.assertEqual(ri.service.final_writes(machine, [("target",)]), ["target"])
        self.assertEqual(machine.control.command.call_args_list, [
            unittest.mock.call(name) for name in ("stop", "query-status", "query-blockstats", "quit")])
        machine.process.wait.assert_called_once()

    def test_running_guest_cannot_supply_final_counters(self):
        machine = unittest.mock.Mock()
        machine.control.command.side_effect = [None, {"status": "running"}]
        with self.assertRaises(ValueError):
            ri.service.final_writes(machine, [("target",)])


class RecoveryTests(unittest.TestCase):
    def trace(self, slot):
        return (b"BOOT:SLOT:A:REJECTED:DIGEST\nBOOT:SLOT:B:REJECTED:DIGEST\n"
                + f"BOOT:RECOVERY:{1-slot}:REJECTED:FORMAT\n".encode()
                + b"BOOT:FLOOR:3\nBOOT:MODE:KNOWN_GOOD\nBOOT:FAIL:NO_VALID_SLOT\n"
                + f"BOOT:MODE:RECOVERY:SLOT:{slot}:VERSION:3\n".encode()
                + b"BOOT:SIGNED:OK\nBOOT:EBS_OK\nKERNEL:ENTRY\n")

    def test_recovery_rejects_rewritten_firmware_history_and_changed_tpm_state(self):
        for firmware, tpm in (([[], [], [1, 1]], {"floor": 3}), ([[], [], [1]], {"floor": 4})):
            with self.subTest(firmware=firmware, tpm=tpm), \
                    unittest.mock.patch.object(ri.service.medium, "records", side_effect=[[[], [], [1]], firmware]), \
                    unittest.mock.patch.object(ri.run_tpm, "swtpm", return_value=("swtpm", {})), \
                    unittest.mock.patch.object(ri.service.tpm_seed, "snapshot", side_effect=[{"floor": 3}, tpm]), \
                    self.assertRaises(ValueError):
                with ri.service.unchanged_registration(Path("guest"), Path("tpm"), {}):
                    pass

    def test_installed_recovery_requires_one_signed_handover_and_a_running_desktop(self):
        for slot in (0, 1):
            raw = self.trace(slot)
            with unittest.mock.patch.object(ri.desktop.net, "evaluate_product", return_value=(True, None)) as check:
                self.assertEqual(ri.service.recovery_slot(raw, version=3), slot)
                self.assertEqual(check.call_args.kwargs["tpm_option"], "swtpm-crb")
            with self.assertRaises(ValueError):
                ri.service.recovery_slot(raw, version=3)

    def test_account_recovery_must_match_the_installed_version_and_floor(self):
        ordinary = self.trace(0)
        account = ordinary.replace(b"FLOOR:3", b"FLOOR:2").replace(b"VERSION:3", b"VERSION:2")
        with unittest.mock.patch.object(ri.desktop.net, "evaluate_product", return_value=(True, None)):
            self.assertEqual(ri.service.recovery_slot(account, version=2), 0)
            for raw, version in ((account, 3), (ordinary, 2), (account.replace(b"FLOOR:2", b"FLOOR:3"), 2),
                                 (account.replace(b"VERSION:2", b"VERSION:3"), 2)):
                with self.subTest(raw=raw, version=version), self.assertRaises(ValueError):
                    ri.service.recovery_slot(raw, version=version)

    def test_refuse_missing_or_ambiguous_installed_recovery(self):
        raw = self.trace(0)
        for bad in (raw.replace(b"MODE:RECOVERY:SLOT:0:VERSION:3", b"RECOVERY:REQUIRED"),
                    raw.replace(b"VERSION:3", b"VERSION:2"), raw.replace(b"FLOOR:3", b"FLOOR:2"),
                    raw.replace(b"SLOT:A:REJECTED:DIGEST", b"SLOT:A:REJECTED:FORMAT"),
                    raw.replace(b"BOOT:SIGNED:OK\n", b""), raw + b"BOOT:SIGNED:OK\n",
                    raw.replace(b"BOOT:FAIL:NO_VALID_SLOT\n", b"") + b"BOOT:FAIL:NO_VALID_SLOT\n"):
            with self.subTest(bad=bad), unittest.mock.patch.object(
                    ri.desktop.net, "evaluate_product", return_value=(True, None)), self.assertRaises(ValueError):
                ri.service.recovery_slot(bad, version=3)


class DiskTests(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.directory = Path(scratch.name)
        size = unittest.mock.patch.object(ri, "SIZE", 64 * 1024)
        size.start()
        self.addCleanup(size.stop)

    def run_disks(self, target=None, counter="wr_operations", **writes):
        """One run in which QEMU reports `writes` in `counter`, zero everywhere else."""
        disks = ri.Disks(target)
        disks.create(self.directory)
        stats = [dict(device=name, stats=dict.fromkeys(ri.COUNTERS, 0) | {counter: writes.get(name, 0)}) for name in ri.FIXTURES]
        qmp = unittest.mock.Mock(command=lambda name: {"query-blockstats": stats}[name])
        disks.watch(self.directory, 0).connect = lambda *_: (qmp, None)
        return disks

    def write(self, name, data=b"x"):
        with (self.directory / f"{name}.img").open("r+b") as file:
            file.seek(40000)
            file.write(data)

    def test_an_untouched_run_passes_and_names_every_disk(self):
        disks = self.run_disks()
        disks.monitor(b"", None)
        result = disks.check(self.directory)
        self.assertEqual(result["writes"], dict.fromkeys(ri.FIXTURES, 0))
        self.assertEqual(result["guarded"], list(ri.FIXTURES))
        self.assertEqual(result["sha256"]["empty"], result["sha256"]["twin"])
        self.assertEqual(len(set(result["sha256"].values())), 4)

    def test_changed_bytes_fail_without_a_counted_write(self):
        for name in ri.FIXTURES:
            with self.subTest(name), tempfile.TemporaryDirectory(dir=self.directory) as inner:
                outer, self.directory = self.directory, Path(inner)
                try:
                    disks = self.run_disks()
                    disks.monitor(b"", None)
                    self.write(name)
                    with self.assertRaisesRegex(ValueError, f"without permission: {name}$"):
                        disks.check(self.directory)
                finally:
                    self.directory = outer

    def test_a_counted_write_fails_with_unchanged_bytes(self):
        disks = self.run_disks(twin=1)
        with self.assertRaisesRegex(RuntimeError, "without permission: twin$"):
            disks.monitor(b"", None)
        with self.assertRaisesRegex(ValueError, "without permission: twin$"):
            disks.check(self.directory)

    def test_a_discard_and_a_refused_attempt_count_as_writes(self):
        for counter in ri.COUNTERS:
            with self.subTest(counter), tempfile.TemporaryDirectory(dir=self.directory) as inner, \
                    unittest.mock.patch.object(self, "directory", Path(inner)):
                disks = self.run_disks(counter=counter, twin=1)
                with self.assertRaisesRegex(RuntimeError, "without permission: twin$"):
                    disks.monitor(b"", None)

    def test_only_the_target_may_change(self):
        disks = self.run_disks("empty", empty=5)
        disks.monitor(b"", None)
        self.write("empty")
        self.assertNotIn("empty", disks.check(self.directory)["guarded"])
        self.write("twin")
        with self.assertRaisesRegex(ValueError, "without permission: twin$"):
            disks.check(self.directory)
        with self.assertRaises(ValueError):
            ri.Disks("another")

    def test_a_missing_counter_is_no_zero(self):
        disks = self.run_disks()
        with self.assertRaisesRegex(ValueError, "counters were not read"):
            disks.check(self.directory)
        qmp = unittest.mock.Mock(command=lambda _: [dict(device="empty", stats=dict.fromkeys(ri.COUNTERS, 0))])
        disks.monitor.connect = lambda *_: (qmp, None)
        with self.assertRaises(KeyError):
            disks.monitor(b"", None)

    def test_a_disk_is_a_new_private_file(self):
        (self.directory / "twin.img").symlink_to("/dev/null")
        with self.assertRaises(FileExistsError):
            ri.Disks().create(self.directory)
        with self.assertRaisesRegex(ValueError, "private regular file"):
            ri.digest(self.directory / "twin.img")
        with self.assertRaisesRegex(ValueError, "private regular file"):
            ri.digest(Path(os.devnull))
        os.link(self.directory / "empty.img", self.directory / "linked.img")
        with self.assertRaisesRegex(ValueError, "private regular file"):
            ri.digest(self.directory / "empty.img")


class InstallCasesTests(unittest.TestCase):
    """Each case with a good installation whose write log is made here, in the order of the writer."""

    @classmethod
    def setUpClass(cls):
        scratch = tempfile.TemporaryDirectory()
        cls.addClassCleanup(scratch.cleanup)
        cls.run_dir = Path(scratch.name)
        cls.store = b"synthetic store".ljust(install_disk.STORE_SECTORS * 512, b"\x5a")
        good = cls.run_dir / "target.img"
        install_disk.write(good, cls.store, firmware(), ri.SIZE)
        total, middle = ri.SIZE // 512, ri.FIRST + install_disk.FIRMWARE
        with good.open("rb") as disk, (cls.run_dir / "target.log").open("xb") as log:
            steps = [(ri.FIRST, 1024), (middle, install_disk.STORE), None, (2, 32), (total - 33, 32), None,
                     (0, 1), (total - 1, 1), None, (1, 1), None]
            log.write(struct.pack("<QQQI", install_order.MAGIC, 1, len(steps), 512).ljust(512, b"\0"))
            for step in steps:
                first, length = step or (0, 0)
                disk.seek(first * 512)
                log.write(struct.pack("<4Q", first, length, step is None, 0).ljust(512, b"\0"))
                log.write(disk.read(length * 512))

    def make(self, case):
        disk = Path(self.enterContext(tempfile.TemporaryDirectory())) / "target.img"
        ri.INSTALLS[case][0](self.run_dir, disk)
        return disk

    def test_the_good_run_is_installed(self):
        log = self.run_dir / "target.log"
        result = ri.judge("empty", self.run_dir / "target.img", log, "", self.store)
        self.assertEqual((result["content_writes"], result["table_writes"]), (2, 5))
        for case in ("installed", "flush-fails", "last-write-fails"):
            with self.subTest(case=case), self.assertRaises(ValueError):
                ri.judge(case, self.run_dir / "target.img", log, "", self.store)

    def test_firmware_copy_includes_the_last_sector(self):
        target = self.make("installed")
        original = self.run_dir / "target.img"
        span = (ri.FIRST, install_disk.FIRMWARE)
        ri.service.check_firmware(original, target, span)
        with target.open("r+b") as file:
            file.seek(sum(span) * 512 - 1)
            file.write(b"\x01")
        with self.assertRaisesRegex(ValueError, "firmware"):
            ri.service.check_firmware(original, target, span)

    def test_a_cut_disk_is_not_installed(self):
        for case in ("cut-content", "cut-table", "cut-second-table", "foreign-byte"):
            with self.subTest(case=case):
                disk = self.make(case)
                self.assertNotEqual(ri.digest(disk), ri.digest(self.run_dir / "target.img"))
                with self.assertRaises(ValueError):
                    install_disk.check(disk, self.store)

    def test_a_refused_disk_keeps_every_byte(self):
        disk = self.make("too-small")
        before, log = ri.digest(disk), disk.with_suffix(".log")
        log.touch()
        self.assertEqual(ri.judge("too-small", disk, log, before, self.store), {})
        with self.assertRaisesRegex(ValueError, "was written"):
            ri.judge("too-small", disk, self.run_dir / "target.log", before, self.store)
        with disk.open("r+b") as file:
            file.write(b"\1")
        with self.assertRaisesRegex(ValueError, "disk changed"):
            ri.judge("too-small", disk, log, before, self.store)


class MediumTests(unittest.TestCase):
    def test_reject_a_different_kernel_before_signing(self):
        with tempfile.TemporaryDirectory() as d, unittest.mock.patch.object(ri.rpb, "OUT", Path(d)):
            (Path(d) / "d1.elf").write_bytes(b"tested")
            (Path(d) / "d3.elf").write_bytes(b"changed")
            released = dict(passed=True, source_sha256="source")
            for case in ("desktop-release", "install-empty", "install-untouched"):
                (Path(d) / f"{case}.json").write_text(json.dumps(released))
            args = ["run_install.py", "--case", "empty", "--bios-rom", "bios", "--vga-rom", "vga"]
            with unittest.mock.patch.object(sys, "argv", args), \
                    unittest.mock.patch.object(ri, "source_hash", return_value="source"), \
                    unittest.mock.patch.object(ri, "environment", return_value={"PATH": ""}), \
                    unittest.mock.patch.object(ri.shutil, "which", return_value="qemu"):
                self.assertEqual(ri.main(), 1)
            self.assertEqual(json.loads((Path(d) / "install-untouched.json").read_text()), released)
            failed = json.loads((Path(d) / "install-empty.json").read_text())
            self.assertFalse(failed["passed"])
            self.assertIn("differs from the tested release", failed["error"])
            self.assertFalse((Path(d) / "s3.elf").exists())

    def test_matching_copies_still_need_the_product_build(self):
        with tempfile.TemporaryDirectory() as d, unittest.mock.patch.object(ri.rpb, "OUT", Path(d)), \
                unittest.mock.patch.object(ri.desktop, "BUILD", Path(d)):
            root = Path(d)
            loader = root / "esp-desktop/EFI/BOOT/BOOTX64.EFI"
            loader.parent.mkdir(parents=True)
            loader.write_bytes(b"loader")
            for name in ("d1.elf", "d3.elf", "d4.elf"):
                (root / name).write_bytes(b"release")
            manifest = dict(source_sha256="source", kernel_feature=ri.desktop.FEATURE,
                            kernel=dict(sha256=ri.digest(root / "d1.elf")),
                            loader=dict(sha256=ri.digest(loader)))
            path = root / "logs/build-signed-desktop-manifest.json"
            path.parent.mkdir()
            path.write_text(json.dumps(manifest))
            ri.require_release("source")
            (root / "d4.elf").write_bytes(b"untested")
            with self.assertRaises(ValueError):
                ri.require_release("source")
            (root / "d4.elf").write_bytes(b"release")
            with self.assertRaises(ValueError):
                ri.require_release("old")
            loader.write_bytes(b"other loader")
            with self.assertRaises(ValueError):
                ri.require_release("source")
            loader.write_bytes(b"loader")
            for name in ("d1.elf", "d3.elf", "d4.elf"):
                (root / name).write_bytes(b"other kernel")
            with self.assertRaises(ValueError):
                ri.require_release("source")

    def test_recovery_stays_in_its_inbox_until_the_loader_starts(self):
        slots = {"A": 0, "inbox": 1, "recovery-0": 2, "recovery-inbox": 3}

        def place(store, region, name):
            store[slots[region]] = {"d3": 1, "s3": 2, "d4": 4}[name]

        def sign(env, store, image, version):
            self.assertEqual((env, bytes(store), image, version), ({}, bytes([0, 1, 2, 4]), b"efi", 3))
            store[0] = 3

        with unittest.mock.patch.object(ri.rpb, "place", side_effect=place), \
                unittest.mock.patch.object(ri.service.medium, "sign_copy", side_effect=sign):
            medium, installed = ri.stores({}, bytes(4), b"efi")
        self.assertEqual(medium, bytes([3, 1, 2, 4]))
        self.assertEqual(installed, bytes([1, 0, 0, 4]))


class MarkTests(unittest.TestCase):
    START = ["INSTALLER:START", "INSTALLER:TARGET:BLANK"]
    RIGHT = [*START, "INSTALLER:WRITE_RIGHT", "INSTALLER:STEP:1"]

    def test_incomplete_preview_does_not_authorise_preparation(self):
        machine = unittest.mock.Mock()
        machine.until.side_effect = lambda ready: ri.layouts.Machine.until(machine, ready)
        medium = ri.service.medium
        ready = medium.READY + b"\n"
        # Finish the line only after the wait has yielded once.
        machine.lines.side_effect = [medium.READY, ready, ready + medium.CONTINUE + b"\n"]
        machine.pause.side_effect = lambda _: machine.keys.assert_not_called()
        ri.prepare_medium(machine)
        machine.pause.assert_called_once()
        machine.keys.assert_called_once_with("f8")

    def test_complete_preview_is_checked_on_the_observed_lines(self):
        machine = unittest.mock.Mock()
        machine.until.side_effect = lambda ready: ri.layouts.Machine.until(machine, ready)
        medium = ri.service.medium
        ready = medium.READY + b"\n"
        continued = ready + medium.CONTINUE + b"\n"
        machine.lines.return_value = ready
        # The next boot message starts just after the complete CONTINUE line.
        machine.keys.side_effect = lambda key: setattr(machine.lines, "side_effect",
                                                      [continued, continued + b"BOOT:"])
        ri.prepare_medium(machine)
        machine.keys.assert_called_once_with("f8")

    def test_prepare_requires_complete_continue_before_exit_boot_services(self):
        medium = ri.service.medium
        ready = medium.READY + b"\n"
        continued = medium.CONTINUE + b"\n"
        ebs = b"BOOT:EBS_OK\n"
        for tail in (ebs + continued, b"trace " + continued + ebs + continued,
                     continued + continued + ebs, continued + ebs):
            with self.subTest(tail=tail):
                machine = unittest.mock.Mock()
                machine.until.side_effect = lambda ready: ri.layouts.Machine.until(machine, ready)
                machine.lines.side_effect = [ready, ready + tail]
                if tail == continued + ebs:
                    ri.prepare_medium(machine)
                else:
                    with self.assertRaises(ValueError):
                        ri.prepare_medium(machine)
                machine.keys.assert_called_once_with("f8")

    def test_prepare_requires_one_explicit_preview(self):
        medium = ri.service.medium
        refused = "the loader did not allow installation preparation"
        unexpected = "unexpected installation preview sequence"
        for first, reason in ((medium.READY + b" later", unexpected),
                              (medium.CANCELLED, unexpected),
                              (medium.CONTINUE, unexpected),
                              (medium.READY + b"\n" + medium.READY, unexpected),
                              (medium.READY + b"\nBOOT:FAIL:DISK", refused),
                              (medium.READY + b"\nBOOT:EBS_OK", refused)):
            with self.subTest(first=first):
                machine = unittest.mock.Mock()
                machine.until.side_effect = lambda ready: ri.layouts.Machine.until(machine, ready)
                machine.lines.side_effect = [b"\n", first + b"\n"]
                with self.assertRaisesRegex(ValueError, reason):
                    ri.prepare_medium(machine)
                machine.pause.assert_called_once()
                machine.keys.assert_not_called()

    def test_each_key_waits_for_a_changed_screen_or_a_fresh_list(self):
        target = b"INSTALLER:TARGET:00000000000000524288\n"
        def wait(ready):
            if not ready():
                raise TimeoutError("no new reply")

        for offered, drawn, filled, pressed in (
                (True, True, False, 8), (True, False, False, 1), (False, True, False, 6), (False, True, True, 7)):
            # A disk that is not empty has a button of its own before "Look again".
            keys = ["ret", "tab", "tab", "ret", "tab", *["tab"] * filled, "ret", "tab", "ret"]
            machine = unittest.mock.Mock()
            machine.kernel.return_value = b"INSTALLER:START\n" + target * 2
            machine.until.side_effect = wait
            # A key changes the picture, or this machine does not draw at all.
            picture = lambda _path: str(machine.keys.call_count if drawn else 0)
            with self.subTest(offered=offered, drawn=drawn), unittest.mock.patch.object(ri, "digest", picture):
                if pressed == len(keys):
                    ri.choose_target(machine, offered, filled)
                else:
                    with self.assertRaisesRegex(TimeoutError, "no new reply"):
                        ri.choose_target(machine, offered, filled)
                self.assertEqual([call.args[0] for call in machine.keys.call_args_list], keys[:pressed])

    def test_each_outcome_has_its_own_end(self):
        for case, lines in {"empty": [*self.RIGHT, "INSTALLER:DONE"], "foreign-byte": [*self.RIGHT, f"INSTALLER:STOPPED:{5:020d}"],
                            "flush-fails": [*self.RIGHT, f"INSTALLER:STOPPED:{3:020d}"], "installed": self.START}.items():
            self.assertEqual(ri.said(case, ["M2:PASS", *lines]), lines)

    def test_session_failure_is_not_a_refusal(self):
        with self.assertRaisesRegex(ValueError, "WINDOW:FAIL:DISK_REQUEST"):
            ri.said("large-sectors", [*self.START, "WINDOW:FAIL:DISK_REQUEST", "WINDOW:CASE:PASS"])

    def test_usb_install_must_select_the_nvme_target_once(self):
        done = [*self.RIGHT, "INSTALLER:DONE"]
        beside = ["USB:STARTED", "IOMMU:DISK:CONTAINED"]
        for wrong in ([], ["NVME:INSTALLED"], ["NVME:TARGET"] * 2):
            with self.subTest(wrong=wrong), self.assertRaises(ValueError):
                ri.said("usb-nvme", [*beside, *wrong, *done])
        for wrong in ([], ["USB:SUPPORT:U10", beside[1]], beside[:1], beside[1:], [beside[0], "IOMMU:DISK:ABSENT"],
                      ["USB:SUPPORT:U10", *beside], [beside[0], *beside]):
            with self.subTest(wrong=wrong), self.assertRaises(ValueError):
                ri.said("usb-nvme", [*wrong, "NVME:TARGET", *done])
        self.assertEqual(ri.said("usb-nvme", [*beside, "NVME:TARGET", *done]), done)

    def test_the_wrong_refusal_does_not_prove_the_requested_fault(self):
        for case in ("foreign-byte", "flush-fails"):
            with self.subTest(case=case), self.assertRaises(ValueError):
                ri.said(case, [*self.RIGHT, f"INSTALLER:STOPPED:{2:020d}"])

    def test_a_wrong_report_fails(self):
        done = [*self.RIGHT, "INSTALLER:DONE"]
        for case, lines in (("empty", self.RIGHT), ("empty", []), ("empty", [*self.START, "INSTALLER:DONE"]),
                            ("empty", [*self.RIGHT, "INSTALLER:WRITE_RIGHT", "INSTALLER:DONE"]),
                            ("empty", [*done, "INSTALLER:STEP:2"]), ("empty", [*done, "INSTALLER:DONE"]),
                            ("flush-fails", done), ("foreign-byte", done), ("too-small", done),
                            ("installed", [*self.START, "INSTALLER:WRITE_RIGHT"]), ("empty", ["INSTALLER:START"])):
            with self.subTest(case, lines=lines), self.assertRaises(ValueError):
                ri.said(case, lines)


if __name__ == "__main__":
    unittest.main()
