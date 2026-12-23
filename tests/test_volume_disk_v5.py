"""Host tests for the table v5 reader in tools/volume_disk.py (domain 3, objects
24..31, private chunks 76..475, second extension at sector 3876).

RUST_VOLUME is the FNV-1a sum that `v5_volume_matches_the_independent_reader` in
services/volume/tests/table_v4.rs asserts for the volume written by the Rust
service. The same volume is rebuilt here with the independent Python encoder.
"""
from pathlib import Path
import struct
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import volume_disk as vd  # noqa: E402
from test_volume_disk_v3 import patched  # noqa: E402
from test_volume_disk_v4 import DOC, OTHER, SETTINGS, copy, entry, put, write_sector  # noqa: E402

SCOPE = vd.VOLUME_SECTORS_V5
RUST_VOLUME = 0x192F_E0EA_BBC0_EFD5
PROJECT = entry(24, 1, 900, 1, 1, b"Project", 2 * vd.CHUNK + 7, [76, 77, 78])
OBJECTS = {0: DOC, 8: OTHER, 16: SETTINGS, 24: PROJECT}


def upgraded(objects=OBJECTS):
    entries = [vd.empty_entry() for _ in range(vd.V5_OBJECTS)]
    for obj, value in objects.items():
        entries[obj] = value
    return vd.encode_table(4, 900, entries, clocks=[1, 1, 1, 1], fmt=vd.V5)


def rust_volume() -> bytearray:
    """The v4 copy of generation 3 and the v5 upgrade, with every chunk."""
    volume = bytearray(SCOPE * vd.SECTOR)
    for obj, value in OBJECTS.items():
        data = vd.fixture(obj, 1, value["current"]["length"])
        for index, chunk in enumerate(value["current"]["chunks"]):
            part = data[index * vd.CHUNK:(index + 1) * vd.CHUNK]
            at = (vd.DATA_START + chunk * vd.CHUNK_SECTORS) * vd.SECTOR
            volume[at:at + len(part)] = part
    put(volume, 3, copy(3))
    put(volume, 4, upgraded())
    return volume


def image(volume: bytes) -> bytes:
    raw = bytearray(vd.empty_image_bytes(SCOPE))
    raw[vd.FIRST * vd.SECTOR:(vd.FIRST + SCOPE) * vd.SECTOR] = volume
    return bytes(raw)


class TableV5(unittest.TestCase):
    def test_python_volume_equals_the_rust_written_volume(self):
        self.assertEqual(hex(vd.fnv(rust_volume())), hex(RUST_VOLUME))

    def test_upgrade_decodes_every_domain(self):
        oracle = vd.analyse(image(rust_volume()), scope=SCOPE)
        self.assertEqual((oracle["generation"], oracle["clocks"], oracle["chunks_used"]), (4, [1, 1, 1, 1], 9))
        self.assertEqual([o["object"] for o in oracle["objects"] if o["present"]], [0, 8, 16, 24])
        self.assertEqual(oracle["objects"][24]["versions"][0]["chunks"], [76, 77, 78])

    def test_torn_extensions_fall_back_to_v4(self):
        for index in (vd.TABLE_SECTORS, vd.copy_sectors(vd.V4), vd.copy_sectors(vd.V5) - 1):
            volume = rust_volume()
            write_sector(volume, vd.address(0, index), bytes(vd.SECTOR))
            oracle = vd.analyse(image(volume), scope=SCOPE)
            self.assertEqual((oracle["generation"], oracle["slots"][0][0]), (3, -1), index)

    def test_older_readers_and_scopes_refuse_v5(self):
        volume = bytes(rust_volume())
        with self.assertRaisesRegex(ValueError, "other table copy unexplained"):
            vd.choose(volume, allow_v4=True)
        with self.assertRaisesRegex(ValueError, "v5 table extension outside the volume scope"):
            vd.choose(volume[:vd.VOLUME_SECTORS_V4 * vd.SECTOR], allow_v4=True)
        with self.assertRaisesRegex(ValueError, "image size"):
            vd.analyse(image(volume), scope=vd.VOLUME_SECTORS_V4)

    def test_v4_after_v5_is_a_downgrade(self):
        volume = rust_volume()
        entries = [vd.empty_entry() for _ in range(vd.ALL_OBJECTS)]
        entries[0], entries[8], entries[16] = dict(DOC, request_id=901), OTHER, SETTINGS
        put(volume, 5, vd.encode_table(5, 901, entries, clocks=[3, 1, 1], fmt=vd.V4))
        with self.assertRaisesRegex(ValueError, "downgraded"):
            vd.choose(bytes(volume), allow_v5=True)

    def test_domain_rules(self):
        def project(**change):
            return {**OBJECTS, 24: dict(PROJECT, **change)}

        def chunk(obj, number):
            value = OBJECTS[obj]
            return {**OBJECTS, obj: dict(value, current=dict(
                value["current"], chunks=[number] + value["current"]["chunks"][1:]))}

        cases = [(chunk(24, n), "pool") for n in (5, 70, 75)] + \
                [(chunk(0, 100), "pool"), (chunk(16, 100), "pool"), (chunk(24, vd.V5_CHUNKS), "version chunks"),
                 (project(collection=1), "domain 3 has no collections"), (project(modified=2), "domain clock")]
        for objects, message in cases:
            with self.assertRaisesRegex(ValueError, message):
                vd.decode_table(0, upgraded(objects), allow_v5=True)
        for offset, value in ((10, vd.ALL_OBJECTS), (12, vd.ALL_CHUNKS)):
            sectors = patched(upgraded(), 4, [(0, offset, struct.pack("<H", value))])
            with self.assertRaisesRegex(ValueError, "table header"):
                vd.decode_table(0, sectors, allow_v5=True)

    def test_unmarked_volume_is_scanned_to_its_end(self):
        empty = vd.empty_image_bytes(SCOPE)
        self.assertEqual(len(empty), vd.IMAGE_SECTORS_V5 * vd.SECTOR)
        self.assertEqual(vd.analyse(empty, scope=SCOPE)["generation"], 0)
        for sector, message in ((SCOPE - 1, "nonzero data"), (SCOPE, "outside the granted scope")):
            stray = bytearray(empty)
            stray[(vd.FIRST + sector) * vd.SECTOR] ^= 0xB5
            with self.assertRaisesRegex(ValueError, message):
                vd.analyse(bytes(stray), scope=SCOPE)


if __name__ == "__main__":
    unittest.main()
