"""Host tests for the table v4 reader in tools/volume_disk.py (issue 1198
part D: domain 2, objects 16..23, private chunks 64..71, per-slot extension
at sector 644) and for its explicit 580/676 canary scope.

Oracle: RUST_VOLUMES are the SHA-256 digests of the 676-sector volumes that
volume-core at d7a822a84 wrote through `Service`/`Client` for COMMITS (a
scratch replay outside the repository, not committed). The tests rebuild
the same volumes with the independent Python encoder; equal digests bind
the Python v4 layout to the Rust writer byte for byte.
"""
from __future__ import annotations
import hashlib
import struct
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import volume_disk as vd  # noqa: E402
from test_volume_disk_v3 import installed, patched, reseal  # noqa: E402

V4_SCOPE = vd.VOLUME_SECTORS_V4
RUST_VOLUMES = {
    3: "8cd0fb1b11e7f5040a8d2f441648929684ba72303645c7afb14878ac6ad7888b",
    5: "c9678485ad32942fa9628767a6c9bba57a07e0a4d90e8d3a590b1b9482e8cb0f",
}


def version(obj, revision, name, length, chunks):
    data = vd.fixture(obj, revision, length)
    sums = [vd.fnv(data[i * vd.CHUNK:(i + 1) * vd.CHUNK]) for i in range(len(chunks))]
    return dict(vd.empty_version(), revision=revision, length=length, name=name,
                content_sum=vd.fnv(data), chunks=list(chunks), sums=sums)


def entry(obj, revision, request_id, created, modified, name, length, chunks, history=()):
    return dict(vd.empty_entry(), revision=revision, request_id=request_id, created=created,
                modified=modified, present=True, current=version(obj, revision, name, length, chunks),
                history=list(history))


DOC = entry(0, 1, 100, 1, 1, b"Doc", 5000, [0, 1])
OTHER = entry(8, 1, 200, 1, 1, b"Other", 300, [2])
SETTINGS = entry(16, 1, 300, 1, 1, b"Settings", 2 * vd.CHUNK + 7, [64, 65, 66])
DOC2 = entry(0, 2, 400, 1, 2, b"Doc", 10, [3], [DOC["current"]])
THEME = entry(17, 1, 500, 2, 2, b"Theme", 1, [67])
# generation: (format, request, clocks, objects) of the copy that commit wrote.
COMMITS = {
    1: (2, 100, [1, 0], {0: DOC}),
    2: (2, 200, [1, 1], {0: DOC, 8: OTHER}),
    3: (4, 300, [1, 1, 1], {0: DOC, 8: OTHER, 16: SETTINGS}),
    4: (4, 400, [2, 1, 1], {0: DOC2, 8: OTHER, 16: SETTINGS}),
    5: (4, 500, [2, 1, 2], {0: DOC2, 8: OTHER, 16: SETTINGS, 17: THEME}),
}


def copy(generation, objects=None, fmt=None):
    default_fmt, request, clocks, default_objects = COMMITS[generation]
    fmt = fmt or default_fmt
    entries = [vd.empty_entry() for _ in range(vd.ALL_OBJECTS if fmt == vd.V4 else vd.OBJECTS)]
    for obj, value in (default_objects if objects is None else objects).items():
        entries[obj] = value
    return vd.encode_table(generation, request, entries, clocks=clocks, fmt=fmt)


def put(volume: bytearray, generation, sectors):
    for index, sector in enumerate(sectors):
        at = vd.address(generation % 2, index) * vd.SECTOR
        volume[at:at + vd.SECTOR] = sector


def rust_volume(generation) -> bytearray:
    """The volume after COMMITS up to `generation` (3 or 5): the two newest
    copies and every chunk the commits wrote."""
    volume = bytearray(V4_SCOPE * vd.SECTOR)
    for obj, value in ((0, DOC), (8, OTHER), (16, SETTINGS), (0, DOC2), (17, THEME))[:generation]:
        current = value["current"]
        data = vd.fixture(obj, current["revision"], current["length"])
        for index, chunk in enumerate(current["chunks"]):
            part = data[index * vd.CHUNK:(index + 1) * vd.CHUNK]
            at = (vd.DATA_START + chunk * vd.CHUNK_SECTORS) * vd.SECTOR
            volume[at:at + len(part)] = part
    put(volume, generation - 1, copy(generation - 1))
    put(volume, generation, copy(generation))
    return volume


def image(volume: bytes) -> bytes:
    raw = bytearray(vd.empty_image_bytes(V4_SCOPE))
    raw[vd.FIRST * vd.SECTOR:(vd.FIRST + V4_SCOPE) * vd.SECTOR] = volume
    return bytes(raw)


def write_sector(volume: bytearray, sector: int, data: bytes):
    volume[sector * vd.SECTOR:(sector + 1) * vd.SECTOR] = data


class RustParity(unittest.TestCase):
    def test_python_volumes_equal_the_rust_written_volumes(self):
        for generation, digest in RUST_VOLUMES.items():
            self.assertEqual(hashlib.sha256(rust_volume(generation)).hexdigest(), digest, generation)

    def test_upgrade_volume_decodes_with_domain_2(self):
        oracle = vd.analyse(image(rust_volume(3)), scope=V4_SCOPE)
        self.assertEqual((oracle["generation"], oracle["clocks"]), (3, [1, 1, 1]))
        self.assertEqual(len(oracle["objects"]), vd.ALL_OBJECTS)
        settings = oracle["objects"][16]
        self.assertEqual(settings["versions"][0]["chunks"], [64, 65, 66])
        self.assertEqual(settings["versions"][0]["content_revision"], 1)
        self.assertEqual(oracle["chunks_used"], 6)
        self.assertEqual(len(oracle["digests"]), vd.DOMAINS)

    def test_both_v4_copies_and_reencoding(self):
        volume = bytes(rust_volume(5))
        table = vd.choose(volume, allow_v4=True)
        self.assertEqual((table["format"], table["generation"], table["clocks"]), (4, 5, [2, 1, 2]))
        sectors = vd.encode_table(5, table["request_id"], table["entries"], table["collections"],
                                  table["clocks"], fmt=table["format"])
        self.assertEqual(sectors, copy(5))
        oracle = vd.analyse(image(volume), scope=V4_SCOPE)
        self.assertEqual([v["content_revision"] for v in oracle["objects"][0]["versions"]], [2, 1])


class Scope(unittest.TestCase):
    def test_v4_volume_is_refused_on_a_580_scope(self):
        raw = image(rust_volume(3))
        with self.assertRaisesRegex(ValueError, "outside the granted scope"):
            vd.analyse(raw)
        with self.assertRaisesRegex(ValueError, "extension outside the volume scope"):
            vd.choose(bytes(rust_volume(3)[:vd.VOLUME_SECTORS * vd.SECTOR]), allow_v4=True)

    def test_v4_table_inside_580_sectors_is_still_refused(self):
        # Only the base copies inside the 580-sector scope: the frozen reader
        # refuses the v4 header, so no canary bypass yields a table.
        volume = bytearray(rust_volume(3)[:vd.VOLUME_SECTORS * vd.SECTOR])
        raw = bytearray(vd.empty_image_bytes())
        raw[vd.FIRST * vd.SECTOR:(vd.FIRST + vd.VOLUME_SECTORS) * vd.SECTOR] = volume
        with self.assertRaisesRegex(ValueError, "other table copy unexplained"):
            vd.analyse(bytes(raw))

    def test_frozen_and_v3_readers_refuse_v4(self):
        volume = bytes(rust_volume(5))
        for allow_v3 in (False, True):
            with self.assertRaises(ValueError):
                vd.choose(volume, allow_v3=allow_v3)

    def test_676_scope_canaries_and_empty_volume(self):
        empty = vd.empty_image_bytes(V4_SCOPE)
        self.assertEqual(vd.analyse(empty, scope=V4_SCOPE)["generation"], 0)
        changed = bytearray(empty)
        at = (vd.FIRST + V4_SCOPE) * vd.SECTOR
        changed[at] ^= 1
        with self.assertRaisesRegex(ValueError, rf"\[{vd.FIRST + V4_SCOPE}\]"):
            vd.analyse(bytes(changed), scope=V4_SCOPE)
        with self.assertRaisesRegex(ValueError, "unsupported volume scope"):
            vd.analyse(empty, scope=600)

    def test_676_scope_refuses_stray_bytes_past_580_in_an_unmarked_volume(self):
        # Mirrors recover_with_state_scoped: the zero scan reaches the kernel grant.
        for sector in (vd.VOLUME_SECTORS, 612, V4_SCOPE - 1):
            with self.subTest(sector=sector):
                stray = bytearray(vd.empty_image_bytes(V4_SCOPE))
                stray[(vd.FIRST + sector) * vd.SECTOR] = 0xb5
                with self.assertRaisesRegex(ValueError, "nonzero data in an unmarked volume"):
                    vd.analyse(bytes(stray), scope=V4_SCOPE)

    def test_v2_volume_reads_the_same_in_both_scopes(self):
        volume = bytearray(V4_SCOPE * vd.SECTOR)
        put(volume, 1, copy(1))
        put(volume, 2, copy(2))
        for obj, value in ((0, DOC), (8, OTHER)):
            current = value["current"]
            data = vd.fixture(obj, 1, current["length"])
            for index, chunk in enumerate(current["chunks"]):
                at = (vd.DATA_START + chunk * vd.CHUNK_SECTORS) * vd.SECTOR
                volume[at:at + len(data[index * vd.CHUNK:(index + 1) * vd.CHUNK])] = \
                    data[index * vd.CHUNK:(index + 1) * vd.CHUNK]
        small = bytearray(vd.empty_image_bytes())
        small[vd.FIRST * vd.SECTOR:(vd.FIRST + vd.VOLUME_SECTORS) * vd.SECTOR] = \
            volume[:vd.VOLUME_SECTORS * vd.SECTOR]
        self.assertEqual(vd.analyse(bytes(small)), vd.analyse(image(volume), scope=V4_SCOPE))


class TornExtension(unittest.TestCase):
    def test_torn_extension_falls_back_to_the_previous_copy(self):
        for generation, fallback_format in ((3, 2), (5, 4)):
            for damage in ("zero", "other-attempt", "garbage"):
                volume = rust_volume(generation)
                sector = vd.address(generation % 2, vd.TABLE_SECTORS + 5)
                if damage == "zero":
                    write_sector(volume, sector, bytes(vd.SECTOR))
                elif damage == "other-attempt":
                    other = bytearray(volume[sector * vd.SECTOR:(sector + 1) * vd.SECTOR])
                    struct.pack_into("<Q", other, vd.TRAILER + 8, 1)
                    struct.pack_into("<Q", other, 504, vd.sector_sum(generation % 2, vd.TABLE_SECTORS + 5,
                                                                     bytes(other)))
                    write_sector(volume, sector, bytes(other))
                else:
                    volume[sector * vd.SECTOR + 100] ^= 0xFF
                table = vd.choose(bytes(volume), allow_v4=True)
                self.assertEqual((table["generation"], table["format"]), (generation - 1, fallback_format),
                                 (generation, damage))

    def test_sealed_extension_of_another_payload_is_corruption(self):
        # Every sector carries the copy's generation and attempt, but one
        # extension payload changed: the attempt digest no longer matches, so
        # the copy is uniformly sealed yet invalid and recovery stops.
        volume = rust_volume(5)
        index = vd.TABLE_SECTORS + 3
        sector = vd.address(1, index)
        changed = bytearray(volume[sector * vd.SECTOR:(sector + 1) * vd.SECTOR])
        changed[200] ^= 1
        struct.pack_into("<Q", changed, 504, vd.sector_sum(1, index, bytes(changed)))
        write_sector(volume, sector, bytes(changed))
        with self.assertRaisesRegex(ValueError, "other table copy unexplained"):
            vd.choose(bytes(volume), allow_v4=True)


    def test_analyse_reports_the_torn_copy_and_the_older_generation(self):
        volume = rust_volume(5)
        write_sector(volume, vd.address(1, vd.TABLE_SECTORS), bytes(vd.SECTOR))
        oracle = vd.analyse(image(volume), scope=V4_SCOPE)
        self.assertEqual(oracle["generation"], 4)
        self.assertEqual(oracle["slots"][1][0], -1)
        self.assertEqual(oracle["slots"][0], [4] * vd.TABLE_SECTORS)


def v3_then_v4():
    """A v3 copy (generation 2, an INSTALLed object 1) and the v4 upgrade
    copy that keeps its provenance and adds object 16."""
    legacy = [vd.empty_entry() for _ in range(vd.OBJECTS)]
    legacy[1] = installed(6, 2)
    volume = bytearray(V4_SCOPE * vd.SECTOR)
    put(volume, 2, vd.encode_table(2, 6, legacy, clocks=[2, 0], fmt=3))
    upgraded = legacy + [vd.empty_entry() for _ in range(vd.PER_DOMAIN)]
    upgraded[16] = SETTINGS
    put(volume, 3, vd.encode_table(3, 300, upgraded, clocks=[2, 0, 1], fmt=vd.V4))
    return volume


class UpgradeFromV3(unittest.TestCase):
    def test_v4_keeps_v3_provenance(self):
        table = vd.choose(bytes(v3_then_v4()), allow_v4=True)
        self.assertEqual((table["format"], table["generation"], table["clocks"]), (4, 3, [2, 0, 1]))
        self.assertEqual((table["entries"][1]["installed"], table["entries"][1]["origin"]), (3, (40, 3, 11)))
        self.assertEqual(table["entries"][1]["origins"], [30, 29, 28])

    def test_torn_extension_falls_back_to_the_v3_copy(self):
        volume = v3_then_v4()
        write_sector(volume, vd.address(1, vd.TABLE_SECTORS + 15), bytes(vd.SECTOR))
        table = vd.choose(bytes(volume), allow_v4=True)
        self.assertEqual((table["format"], table["generation"]), (3, 2))

    def test_v3_after_v4_is_a_downgrade(self):
        volume = v3_then_v4()
        legacy = [vd.empty_entry() for _ in range(vd.OBJECTS)]
        legacy[1] = installed(7, 3)
        put(volume, 4, vd.encode_table(4, 7, legacy, clocks=[4, 0], fmt=3))
        with self.assertRaisesRegex(ValueError, "downgraded"):
            vd.choose(bytes(volume), allow_v4=True)


class DomainRules(unittest.TestCase):
    def assert_refused(self, sectors, message):
        with self.assertRaisesRegex(ValueError, message):
            vd.decode_table(1, sectors, allow_v4=True)

    def test_domain_2_uses_only_its_private_pool(self):
        shared = entry(16, 1, 300, 1, 1, b"Settings", 10, [5])
        self.assert_refused(copy(3, {0: DOC, 8: OTHER, 16: shared}), "pool")

    def test_domains_0_and_1_never_use_the_private_pool(self):
        private = entry(8, 1, 200, 1, 1, b"Other", 300, [70])
        self.assert_refused(copy(3, {0: DOC, 8: private, 16: SETTINGS}), "pool")
        # The v2 reader refused such a chunk before v4 and still does.
        with self.assertRaises(ValueError):
            vd.decode_table(1, copy(3, {0: DOC, 8: private}, fmt=2))

    def test_domain_2_has_no_collections(self):
        filed = dict(SETTINGS, collection=1)
        self.assert_refused(copy(3, {0: DOC, 8: OTHER, 16: filed}), "no collections")

    def test_v4_header_must_describe_24_objects_and_72_chunks(self):
        for offset, value in ((10, vd.OBJECTS), (12, vd.CHUNKS)):
            sectors = patched(copy(3), 3, [(0, offset, struct.pack("<H", value))])
            self.assert_refused(sectors, "table header")

    def test_v4_copy_without_its_extension_is_refused(self):
        self.assert_refused(reseal(copy(3)[:vd.TABLE_SECTORS], 3), "copy length")

    def test_domain_2_clock_bounds_its_objects(self):
        early = dict(SETTINGS, modified=2, revision=2,
                     current=version(16, 2, b"Settings", 2 * vd.CHUNK + 7, [64, 65, 66]))
        self.assert_refused(copy(3, {0: DOC, 8: OTHER, 16: early}), "domain clock")


class GrantScope(unittest.TestCase):
    """Disposable images follow the kernel grant: a 676-sector grant gets zeros, not canaries, up to 676."""

    def test_settings_profiles_get_a_zeroed_v4_scope(self):
        self.assertEqual(vd.scope_for("native-window-session-net"), vd.VOLUME_SECTORS_V4)
        self.assertEqual(vd.scope_for("native-window-session"), vd.VOLUME_SECTORS)
        image = vd.empty_image_bytes(vd.VOLUME_SECTORS_V4)
        volume = image[vd.FIRST * vd.SECTOR:(vd.FIRST + vd.VOLUME_SECTORS_V4) * vd.SECTOR]
        self.assertFalse(any(volume))
        end = vd.FIRST + vd.VOLUME_SECTORS_V4
        self.assertEqual(image[end * vd.SECTOR:(end + 1) * vd.SECTOR], vd.canary(end))
        self.assertEqual(vd.empty_image_bytes(), vd.empty_image_bytes(vd.VOLUME_SECTORS))

    def test_device_head_is_zero_and_still_guarded(self):
        # #1209: the volume service classifies device sectors 0 to FIRST - 1;
        # a fresh disposable disk is blank there, as a new disk is.
        image = bytearray(vd.empty_image_bytes())
        self.assertFalse(any(image[:vd.FIRST * vd.SECTOR]))
        self.assertEqual(vd.outside(vd.FIRST - 1), bytes(vd.SECTOR))
        self.assertEqual(vd.outside(vd.FIRST + vd.VOLUME_SECTORS), vd.canary(vd.FIRST + vd.VOLUME_SECTORS))
        vd.analyse(bytes(image))
        for sector in range(vd.FIRST):
            stray = bytearray(image)
            stray[sector * vd.SECTOR + 7] = 1
            with self.assertRaisesRegex(ValueError, "outside the granted scope"):
                vd.analyse(bytes(stray))


class SettingsFeatureList(unittest.TestCase):
    def test_settings_features_match_the_kernel_manifest(self):
        """Every kernel feature that enables the settings service gets the 676-sector grant."""
        import tomllib
        features = tomllib.loads((Path(__file__).resolve().parents[1] / "kernel/Cargo.toml")
                                 .read_text())["features"]

        def enables(name, seen=()):
            return name == "native-window-session-settings" or any(
                enables(dep, seen + (name,)) for dep in features.get(name, ()) if dep not in seen)

        expected = {name for name in features
                    if name != "native-window-session-settings" and enables(name)}
        self.assertEqual(set(vd.SETTINGS_FEATURES), expected)


if __name__ == "__main__":
    unittest.main()
