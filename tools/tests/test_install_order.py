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
    def check(self, *entries, magic=order.MAGIC, fail=None):
        """The data of each write looks like entries itself, so a wrong step is found."""
        log = struct.pack("<QQQI", magic, 1, len(entries), 512).ljust(512, b"\0")
        for first, length, flags in entries:
            log += struct.pack("<4Q", first, length, flags, 0).ljust(512, b"\0")
            log += b"\xff" * (0 if flags & order.DISCARD else length * 512)
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "target.log"
            path.write_bytes(log)
            return order.check(path, TOTAL, fail)

    def test_a_safe_order_is_accepted(self):
        self.assertEqual(self.check((34, 933, order.DISCARD), FILES, SYNC, STORE, SYNC, BACKUP, HEADER, SYNC),
                         dict(content_writes=3, table_writes=2, flushes=3))

    def test_the_rest_of_an_earlier_attempt_may_be_removed_first(self):
        path = Path(self.enterContext(tempfile.TemporaryDirectory())) / "target.log"
        for data, table in ((b"\0", 1), (b"\0" * 511 + b"\1", None)):
            log = struct.pack("<QQQI", order.MAGIC, 1, 5, 512).ljust(512, b"\0")
            for (first, length, flags), fill in ((HEADER, data), (FILES, b"\1"), (SYNC, b""), (HEADER, b"\1"),
                                                 (SYNC, b"")):
                log += struct.pack("<4Q", first, length, flags, 0).ljust(512, b"\0")
                log += (fill * 512)[:512] * length
            path.write_bytes(log)
            if table:
                self.assertEqual(order.check(path, TOTAL)["table_writes"], table)
            else:
                with self.assertRaisesRegex(ValueError, "after the partition table"):
                    order.check(path, TOTAL)

    def test_an_old_table_is_cleared_before_a_new_copy(self):
        path = Path(self.enterContext(tempfile.TemporaryDirectory())) / "target.log"
        rest = (FILES, b"\1"), (SYNC, b""), (BACKUP, b"\1"), (HEADER, b"\1"), (SYNC, b"")
        clear = (HEADER, b"\0"), (BACKUP, b"\0"), (SYNC, b"")
        for steps, safe in ((clear, True), (clear[:2], False), (clear[::2], False), (clear[1:], False), ((), False)):
            log = struct.pack("<QQQI", order.MAGIC, 1, len(steps + rest), 512).ljust(512, b"\0")
            for (first, length, flags), fill in steps + rest:
                log += struct.pack("<4Q", first, length, flags, 0).ljust(512, b"\0") + fill * 512 * length
            path.write_bytes(log)
            with self.subTest(steps=steps):
                order.check(path, TOTAL)
                if safe:
                    order.check(path, TOTAL, replaces=True)
                else:
                    with self.assertRaisesRegex(ValueError, "old partition table"):
                        order.check(path, TOTAL, replaces=True)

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

    def test_a_refusal_leaves_no_table(self):
        for fail, *entries in ((100, FILES, SYNC), ("flush", FILES, SYNC), (1, FILES, SYNC, BACKUP)):
            with self.subTest(fail=fail):
                self.check(*entries, fail=fail)
        for fail in (100, 966, "flush"):
            with self.subTest(fail=fail), self.assertRaisesRegex(ValueError, "although the disk refused"):
                self.check(FILES, SYNC, HEADER, SYNC, fail=fail)

    def test_the_drive_refuses_what_is_asked(self):
        self.assertNotIn("blkdebug", order.drive("target"))
        self.assertIn("iotype=write,inject-error.0.sector=100,image.driver=blklogwrites", order.drive("target", 100))
        self.assertIn("iotype=flush,image.driver=blklogwrites", order.drive("target", "flush"))


if __name__ == "__main__":
    unittest.main()
