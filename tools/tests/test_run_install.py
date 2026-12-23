"""Host-only checks of the installer test disks: a write that is not allowed never passes."""
import os
from pathlib import Path
import sys
import tempfile
import unittest
import unittest.mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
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


if __name__ == "__main__":
    unittest.main()
