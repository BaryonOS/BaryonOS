"""Host-only checks of the order of an installation: every unsafe order is found."""
from pathlib import Path
import struct
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import install_order as order

TOTAL = 1000
SYNC = (0, 0, order.FLUSH)
FILES, STORE, BACKUP, HEADER = (34, 8, 0), (100, 867, 0), (967, 33, 0), (0, 34, 0)


class InstallOrderTests(unittest.TestCase):
    def check(self, *entries, magic=order.MAGIC):
        """The data of each write looks like entries itself, so a wrong step is found."""
        log = struct.pack("<QQQI", magic, 1, len(entries), 512).ljust(512, b"\0")
        for first, length, flags in entries:
            log += struct.pack("<4Q", first, length, flags, 0).ljust(512, b"\0")
            log += b"\xff" * (0 if flags & order.DISCARD else length * 512)
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "target.log"
            path.write_bytes(log)
            return order.check(path, TOTAL)

    def test_a_safe_order_is_accepted(self):
        self.assertEqual(self.check((34, 933, order.DISCARD), FILES, SYNC, STORE, SYNC, BACKUP, HEADER, SYNC),
                         dict(content_writes=3, table_writes=2, flushes=3))

    def test_every_unsafe_order_is_refused(self):
        for reason, *entries in (
                ("before the rest is flushed", FILES, SYNC, STORE, HEADER, SYNC),
                ("before the rest is flushed", (34, 933, order.DISCARD), BACKUP, SYNC),
                ("after the partition table", FILES, SYNC, HEADER, SYNC, STORE, SYNC),
                ("covers the partition table", FILES, SYNC, (33, 2, 0), SYNC),
                ("covers the partition table", FILES, SYNC, (966, 2, 0), SYNC),
                ("past the disk", (999, 2, 0), SYNC),
                ("without a partition table", FILES, SYNC, HEADER),
                ("without a partition table", FILES, SYNC),
                ("without a partition table",)):
            with self.subTest(reason=reason, entries=entries), self.assertRaisesRegex(ValueError, reason):
                self.check(*entries)
        with self.assertRaisesRegex(ValueError, "no write log"):
            self.check(HEADER, SYNC, magic=1)


if __name__ == "__main__":
    unittest.main()
