"""Host-only checks of the installed disk layout: every single deviation is found."""
from pathlib import Path
import struct
import sys
import tempfile
import unittest
import zlib

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import hw_inventory_image as esp
import install_disk as disk
import volume_disk

SIZE = 256 * 1024 * 1024
TOTAL = SIZE // 512


class InstallDiskTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        scratch = tempfile.TemporaryDirectory()
        cls.addClassCleanup(scratch.cleanup)
        cls.path = Path(scratch.name) / "target.img"
        cls.store = b"synthetic store".ljust(disk.STORE_SECTORS * 512, b"\x5a")
        disk.write(cls.path, cls.store, esp.product_image(b"kernel", b"loader"), SIZE)

    def check(self):
        return disk.check(self.path, self.store)

    def refused(self, changes, reason, check=None):
        """Apply {offset: bytes}, expect a refusal, and restore the disk."""
        with self.path.open("r+b") as file:
            old = {}
            for at, data in changes.items():
                file.seek(at)
                old[at] = file.read(len(data))
                file.seek(at)
                file.write(data)
            file.flush()
            try:
                self.assertNotEqual(old, changes)
                with self.assertRaisesRegex(ValueError, reason):
                    (check or self.check)()
            finally:
                for at, data in old.items():
                    file.seek(at)
                    file.write(data)

    def table(self, change):
        """Both tables with changed entries and correct checksums."""
        with self.path.open("rb") as file:
            file.seek(512)
            head = file.read(92)
            file.seek(1024)
            entries = bytearray(file.read(disk.TABLE * 512))
            file.seek(SIZE - 512)
            backup = file.read(92)
        change(entries)
        result = {1024: bytes(entries), SIZE - 512 * (1 + disk.TABLE): bytes(entries)}
        for at, raw in ((512, bytearray(head)), (SIZE - 512, bytearray(backup))):
            struct.pack_into("<I", raw, 88, zlib.crc32(entries))
            raw[16:20] = bytes(4)
            struct.pack_into("<I", raw, 16, zlib.crc32(raw))
            result[at] = bytes(raw)
        return result

    def test_disk_copy_keeps_trailing_zeros_and_independent_writes(self):
        with tempfile.TemporaryDirectory() as scratch:
            src, dst = Path(scratch) / "base", Path(scratch) / "copy"
            data = bytes(65536) + b"payload" + bytes(3 * 65536 + 1)
            src.write_bytes(data)
            disk.copy_image(src, dst)
            self.assertEqual(dst.read_bytes(), data)
            dst.write_bytes(b"changed")
            self.assertEqual(src.read_bytes(), data)
            with self.assertRaises(FileExistsError):
                disk.copy_image(src, dst)
            self.assertEqual(dst.read_bytes(), b"changed")

    def test_zero_ranges_preserve_data_and_exclusive_creation(self):
        with tempfile.TemporaryDirectory() as scratch:
            path = Path(scratch) / "sparse.img"
            payload = b"first" + bytes(3 * 65536) + b"last"
            disk.write(path, payload, esp.product_image(b"kernel", b"loader"), SIZE)
            self.assertEqual(path.stat().st_size, SIZE)
            with path.open("rb") as stream:
                stream.seek((esp.PART_START + disk.FIRMWARE) * disk.SECTOR)
                self.assertEqual(stream.read(len(payload)), payload)
            with self.assertRaises(FileExistsError):
                disk.write(path, payload, b"", SIZE)

    def test_the_written_layout_is_accepted(self):
        self.assertEqual(self.check(), dict(firmware=(2048, 131072), store=(133120, 198656), data=(331776, 190464), token=False))

    def test_the_token_is_reported_and_nothing_else_may_be_there(self):
        path, at = self.path.with_name("token"), disk.INBOX_MANIFEST * 512
        store = self.store[:at] + bytes(512) + self.store[at + 512:]
        for after, reason in ((b"\x07" * 32, None), (b"\x07" * 33, "not the one"), (bytes(32), "not the one")):
            path.unlink(missing_ok=True)
            sector = (disk.TOKEN_MAGIC + after).ljust(512, b"\0")
            disk.write(path, store[:at] + sector + store[at + 512:], esp.product_image(b"kernel", b"loader"), SIZE)
            if reason:
                with self.assertRaisesRegex(ValueError, reason):
                    disk.check(path, store)
            else:
                self.assertTrue(disk.check(path, store)["token"])

    def test_an_installation_medium_is_no_installed_disk(self):
        path = self.path.with_name("medium")
        with self.path.open("rb") as file:
            image = file.read((disk.esp.PART_END + 1) * 512)
        disk.write(path, self.store, image, SIZE, medium=True)
        raw = path.read_bytes()
        self.assertEqual(raw[1024 + 128:1024 + 144], disk.MEDIUM_STORE_TYPE.bytes_le)
        self.assertFalse(any(raw[1024 + 256:1024 + disk.TABLE * 512]))
        with self.assertRaisesRegex(ValueError, "not firmware, store and data"):
            disk.check(path, self.store)

    def test_medium_metadata_with_matching_checksums(self):
        self.path = self.path.with_name("metadata.img")
        disk.write(self.path, b"store", b"", SIZE, medium=True)

        def check():
            disk.check_medium(self.path, SIZE)

        with self.path.open("rb") as file:
            file.seek(512 + 56)
            disk_id = file.read(16)
            file.seek(1024 + 16)
            first_id = file.read(16)
        for label, offset, data in (
            ("same partition IDs", 128 + 16, first_id),
            ("disk ID reused", 16, disk_id),
            ("firmware attributes", 48, b"\x01"),
            ("store attributes", 128 + 55, b"\x80"),
            ("firmware label", 56, b"X"),
            ("store label padding", 128 + 127, b"X"),
        ):
            with self.subTest(label=label):
                def change(entries):
                    entries[offset:offset + len(data)] = data
                self.refused(self.table(change), "unexpected installation medium partition", check)
        check()

    def test_medium_requires_space_for_the_backup_table_before_creation(self):
        path = self.path.with_name("short")
        image = esp.product_image(b"kernel", b"loader")
        first_free = esp.PART_START + disk.FIRMWARE + disk.STORE
        for size in (SIZE + 1, (first_free + disk.TABLE) * 512):
            with self.subTest(size=size), self.assertRaises(ValueError):
                disk.write(path, self.store, image, size, medium=True)
            self.assertFalse(path.exists())
        exact = (first_free + disk.TABLE + 1) * 512
        disk.write(path, self.store, image, exact, medium=True)
        self.assertEqual(path.stat().st_size, exact)

    def test_copying_to_a_larger_capacity_requires_a_new_backup_table(self):
        path = self.path.with_name("larger")
        image = esp.product_image(b"kernel", b"loader")
        disk.write(path, self.store, image, SIZE, medium=True)
        bigger = SIZE + 4096
        with path.open("r+b") as file:
            file.truncate(bigger)
        for capacity in (SIZE, bigger):
            with self.subTest(capacity=capacity), self.assertRaises(ValueError):
                disk.check_medium(path, capacity)
        fitted = self.path.with_name("fitted")
        disk.write(fitted, self.store, image, bigger, medium=True)
        disk.check_medium(fitted, bigger)
        with fitted.open("r+b") as file:
            file.seek(-512, 2)
            file.write(b"X")
        with self.assertRaises(ValueError):
            disk.check_medium(fitted, bigger)

    def test_every_structural_change_is_refused(self):
        def bounds(index, first=0, last=0):
            def change(entries):
                at = index * 128 + 32
                old = struct.unpack_from("<QQ", entries, at)
                struct.pack_into("<QQ", entries, at, old[0] + first, old[1] + last)
            return change

        def swap(entries):
            entries[128:256], entries[256:384] = entries[256:384], entries[128:256]

        def put(at, data):
            return lambda entries: entries.__setitem__(slice(at, at + len(data)), data)

        layout = "overlap, are out of order or lie outside"
        for name, change, reason in (
            ("data overlaps the store", bounds(2, first=-2048), layout),
            ("store overlaps the firmware volume", bounds(1, first=-2048, last=-2048), layout),
            ("unaligned", bounds(2, first=1), layout),
            ("data beyond the table", bounds(2, last=4096), layout),
            ("data ends before it starts", bounds(2, last=-200000), layout),
            ("store too small", bounds(1, last=-1), "wrong size"),
            ("firmware volume too small", bounds(0, last=-1), "wrong size"),
            ("space left over", bounds(2, last=-2048), "wrong size"),
            ("other order", swap, "not firmware, store and data"),
            ("foreign type", put(256, bytes(range(16))), "not firmware, store and data"),
            ("fourth partition", put(384, b"\x01"), "not firmware, store and data"),
            ("no GUID", put(128 + 16, bytes(16)), "name of its own"),
        ):
            with self.subTest(name):
                self.refused(self.table(change), reason)

    def test_every_damaged_part_is_refused(self):
        backup = SIZE - 512
        for name, changes, reason in (
            ("boot record", {510: b"\0"}, "protective"),
            ("second record in the boot sector", {462: b"\x01"}, "protective"),
            ("protective length", {458: b"\0"}, "protective"),
            ("primary header", {512 + 56: b"\0\0\0\0"}, "sector 1 has a wrong checksum"),
            ("primary entries", {1024 + 60: b"\xff"}, "sector 1 has a wrong checksum"),
            ("backup header", {backup: b"X"}, f"sector {TOTAL - 1} is wrong"),
            ("backup entries", {backup - 512 * disk.TABLE: b"X"}, f"sector {TOTAL - 1} has a wrong checksum"),
            ("no tables, as after a cut", {0: bytes(34 * 512)}, "protective"),
            ("firmware volume", {2048 * 512 + 82: b"X"}, "FAT32"),
            ("first byte of the store", {133120 * 512: b"X"}, "not the one of the medium"),
            ("last byte of the store", {(133120 + disk.STORE_SECTORS) * 512 - 1: b"X"}, "not the one of the medium"),
            ("data volume in use", {331776 * 512: b"X"}, "in use"),
            ("old volume", {(331776 + 4) * 512: b"X"}, "in use"),
            ("end of an old volume", {(331776 + 4 + volume_disk.VOLUME_SECTORS_V5) * 512 - 1: b"X"}, "in use"),
        ):
            with self.subTest(name):
                self.refused(changes, reason)

    def test_two_correct_but_different_tables_are_refused(self):
        changes = self.table(lambda entries: entries.__setitem__(56 + 1, 0x41))
        self.refused({at: data for at, data in changes.items() if at < SIZE // 2}, "tables differ")

    def test_the_table_of_another_encoder_is_read(self):
        """`hw_inventory_image` has its own writer: the table is accepted, the layout is not."""
        other = self.path.with_name("other.img")
        other.write_bytes(esp.product_image(b"kernel", b"loader"))
        with self.assertRaisesRegex(ValueError, "not firmware, store and data"):
            disk.check(other, self.store)


if __name__ == "__main__":
    unittest.main()
