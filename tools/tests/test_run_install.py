"""Host-only checks of the installer test disks: a write that is not allowed never passes."""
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
        # The store of a medium: every slot has other bytes, so a copy of the wrong one shows.
        slot = (install_disk.STORE_SECTORS - 2) // 6 * 512
        cls.store = b"H" * 512 + b"".join(bytes([at]) * slot for at in b"ABIRST") + b"H" * 512
        on_disk = install_disk.installed_store(cls.store, b"\7" * 32)
        good = cls.run_dir / "target.img"
        install_disk.write(good, on_disk, install_disk.esp.product_image(b"kernel", b"loader"), ri.SIZE)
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
        for case in ("used", "never-started", "flush-fails", "last-write-fails"):
            with self.subTest(case=case), self.assertRaises(ValueError):
                ri.judge(case, self.run_dir / "target.img", log, "", self.store)

    def test_the_store_of_the_disk_is_not_that_of_the_medium(self):
        installed = install_disk.installed_store(self.store, b"\7" * 32)
        a, inbox = (install_disk.REGIONS[name][0] * 512 for name in ("A", "inbox"))
        self.assertEqual((installed[a], installed[a - 1], installed[-1]), (ord("I"), ord("H"), ord("H")))
        self.assertEqual(set(installed[a:inbox - (inbox - a) // 2]), {ord("I")})
        self.assertFalse(any(installed[inbox + 48:-512]))
        disk = Path(self.enterContext(tempfile.TemporaryDirectory())) / "target.img"
        image = install_disk.esp.product_image(b"kernel", b"loader")
        for store in (self.store, install_disk.installed_store(self.store, bytes(32)), installed[:inbox] + self.store[inbox:]):
            install_disk.write(disk, store, image, ri.SIZE)
            with self.assertRaises(ValueError):
                ri.installed(disk, self.store)
            disk.unlink()

    def test_the_first_start_clears_the_token_and_nothing_else(self):
        data = (self.run_dir / "target.img").read_bytes()
        self.assertEqual(data[ri.TOKEN * 512:][:48], install_disk.TOKEN_MAGIC + b"\7" * 32)

        def after(change):
            """`layouts.run` with starts that leave the disk as `change` makes it; what it compares with."""
            seen = []
            with tempfile.TemporaryDirectory() as directory, \
                    unittest.mock.patch.object(ri.layouts, "prepare"), \
                    unittest.mock.patch.object(ri.layouts, "verdict", lambda *_: []), \
                    unittest.mock.patch.object(ri.layouts, "boot", lambda path, *_: change(path / "disk.img") or dict(loader=[])), \
                    unittest.mock.patch.object(ri.layouts, "stored", lambda raw, _, before, *__: seen.append(raw == before)), \
                    unittest.mock.patch.dict(ri.layouts.CASES, probe=(
                        [("disk", 5, 0, lambda path: path.write_bytes(data) and (0, 0))], "", [], "disk")):
                ri.layouts.run("probe", Path(directory), (), "", 0, {}, cleared=ri.TOKEN)
            return seen

        def zeroed(count):
            def change(path):
                with path.open("r+b") as file:
                    file.seek(ri.TOKEN * 512)
                    file.write(bytes(count))
            return change
        self.assertEqual(after(zeroed(512)), [True, True])
        self.assertEqual(after(zeroed(0)), [False, False])
        self.assertEqual(after(zeroed(40)), [False, False])

    def test_the_firmware_holds_the_hash_of_the_token(self):
        def records(floor=(), pending=(), registered=()):
            found = [[(ri.rpb.VAR_ADDED, 3, data) for data in one] for one in (floor, pending, registered)]
            return unittest.mock.patch.object(ri.medium, "records", lambda _: found)
        right = ri.medium.pending(ri.hashlib.sha256(b"\7" * 32).digest())
        with records(pending=[right]):
            ri.firmware_after("empty", self.run_dir)
            with self.assertRaises(ValueError):
                ri.firmware_after("no-tpm", self.run_dir)
        with records():
            ri.firmware_after("no-tpm", self.run_dir)
        for wrong in (dict(), dict(pending=[ri.medium.pending()]), dict(pending=[right, right]),
                      dict(pending=[right], floor=[b"1"]), dict(pending=[right], registered=[b"1"])):
            with self.subTest(wrong), records(**wrong), self.assertRaises(ValueError):
                ri.firmware_after("empty", self.run_dir)

    def test_a_cut_disk_is_not_installed(self):
        for case in ("cut-content", "cut-table", "cut-second-table", "foreign-byte"):
            with self.subTest(case=case):
                disk = self.make(case)
                self.assertNotEqual(ri.digest(disk), ri.digest(self.run_dir / "target.img"))
                with self.assertRaises(ValueError):
                    ri.installed(disk, self.store)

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


class MarkTests(unittest.TestCase):
    START = ["INSTALLER:START", "INSTALLER:TARGET:BLANK"]
    RIGHT = [*START, "INSTALLER:WRITE_RIGHT", "INSTALLER:STEP:1"]

    def test_each_outcome_has_its_own_end(self):
        for case, lines in {"empty": [*self.RIGHT, "INSTALLER:DONE"], "foreign-byte": [*self.RIGHT, "INSTALLER:STOPPED:NOT_BLANK"],
                            "flush-fails": [*self.RIGHT, "INSTALLER:STOPPED:DISK"], "used": self.START,
                            "no-tpm": [ri.NO_TPM, *self.START]}.items():
            self.assertEqual(ri.said(case, ["M2:PASS", *lines]), lines)

    def test_a_wrong_report_fails(self):
        done = [*self.RIGHT, "INSTALLER:DONE"]
        for case, lines in (("empty", self.RIGHT), ("empty", []), ("empty", [*self.START, "INSTALLER:DONE"]),
                            ("empty", [*self.RIGHT, "INSTALLER:WRITE_RIGHT", "INSTALLER:DONE"]),
                            ("empty", [*done, "INSTALLER:STEP:2"]), ("empty", [*done, "INSTALLER:DONE"]),
                            ("flush-fails", done), ("foreign-byte", done), ("too-small", done),
                            ("used", [*self.START, "INSTALLER:WRITE_RIGHT"]), ("empty", ["INSTALLER:START"]), ("empty", [ri.NO_TPM, *done]), ("no-tpm", self.START),
                            ("no-tpm", [ri.NO_TPM, *self.RIGHT]), ("no-tpm", ["INSTALLER:NO_TOKEN:2", *self.START])):
            with self.subTest(case, lines=lines), self.assertRaises(ValueError):
                ri.said(case, lines)


if __name__ == "__main__":
    unittest.main()
