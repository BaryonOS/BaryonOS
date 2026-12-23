"""Host-only checks of the disk layout cases: what each disk holds, and that every deviation of a start is found."""
from pathlib import Path
import struct
import sys
import tempfile
import unittest
import unittest.mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import hw_inventory_image as esp
import install_disk as disk
import run_disk_layouts as layouts


class DiskTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        store, image = b"synthetic store".ljust(disk.STORE_SECTORS * 512, b"\x5a"), esp.product_image(b"kernel", b"loader")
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


class VerdictTests(unittest.TestCase):
    def good(self, case):
        """A start as it must be."""
        drives, reason, marks, target = layouts.CASES[case]
        ends = reason != "NO_STORE"
        return dict(
            loader=layouts.desktop.CASES["release"][1] if not reason else ["another start"],
            refusals=[f"BOOT:DISK:REJECTED:{reason}"] if reason and reason != "NO_STORE" else [],
            kernel=marks + (["WINDOW:CASE:PASS", "POWER:S5:WRITE"] if ends else []),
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

    def test_only_the_volume_may_change(self):
        first, used = 2048, (4 + layouts.SCOPE) * 512
        before = bytes(first * 512 + used + 512)
        with unittest.mock.patch.object(layouts, "soak_check") as check:
            check.return_value = dict(objects=[dict(versions=[dict(content_hex=b"note".hex())])])
            for at in (0, first * 512 - 1, first * 512, first * 512 + 4 * 512 - 1, first * 512 + used, len(before) - 1):
                raw = bytearray(before)
                raw[at] = 1
                with self.assertRaisesRegex(ValueError, "outside the volume"):
                    layouts.stored(bytes(raw), (first, 9999), before, None, b"note")
            raw = bytearray(before)
            raw[first * 512 + 4 * 512] = raw[first * 512 + used - 1] = 1
            layouts.stored(bytes(raw), (first, 9999), before, None, b"note")
            with self.assertRaisesRegex(ValueError, "text differs"):
                layouts.stored(before, (first, 9999), before, None, b"other")

    def test_a_loader_that_stops_gives_its_reason_and_one_that_goes_on_does_not(self):
        machine = unittest.mock.Mock()
        machine.lines.return_value = b"BOOT:FAIL:UEFI_FLOOR_MISSING\r\nBOOT:RECOVERY:REQUIRED\r\n"
        with self.assertRaisesRegex(ValueError, "UEFI_FLOOR_MISSING"):
            layouts.halted(machine)
        machine.lines.return_value = b"BOOT:FAIL:NO_VALID_SLOT\r\nBOOT:SIGNED:OK\n"
        self.assertFalse(layouts.halted(machine))

    def test_recovery_mode_is_not_an_installed_release(self):
        with self.assertRaisesRegex(ValueError, "recovery mode did: TPM_UNENROLLED, UEFI_FLOOR_MISSING"):
            layouts.not_recovery(["BOOT:FAIL:TPM_UNENROLLED", "BOOT:FAIL:UEFI_FLOOR_MISSING",
                                  "BOOT:MODE:RECOVERY:SLOT:0:VERSION:2", "BOOT:SIGNED:OK"])
        layouts.not_recovery(["BOOT:FLOOR:1", "BOOT:MODE:KNOWN_GOOD", "BOOT:SLOT:A:VERSION:1", "BOOT:SIGNED:OK"])


if __name__ == "__main__":
    unittest.main()
