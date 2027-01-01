"""Host tests for the U05-N1 settings oracle and damage helpers (no QEMU).

Records are built here byte by byte with hashlib, independent of
settings-core and of the runner's encoder, then decoded by the runner's
oracle. Damage helpers run on synthetic volume images from tools/volume_disk.py.
"""
from __future__ import annotations
import hashlib
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import run_settings as rs  # noqa: E402
import volume_disk as vd  # noqa: E402


def settings(theme: int, motion: int, scale: int, contrast: int = 0, size: int = 0, flags: int = 0) -> bytes:
    return bytes([theme, motion]) + scale.to_bytes(2, "little") + bytes([contrast, size, flags, 0])


def record(generation: int, current: bytes, previous: bytes | None, *, schema: int = 3,
           patch: dict[int, int] | None = None) -> bytes:
    body = bytearray(64)
    body[0:8] = b"BOSSET01"
    body[8:12] = schema.to_bytes(4, "little")
    body[12] = 1 if previous is not None else 0
    body[16:24] = generation.to_bytes(8, "little")
    body[24:32] = current
    body[32:40] = previous or bytes(8)
    for offset, value in (patch or {}).items():
        body[offset] = value
    return bytes(body) + hashlib.sha256(bytes(body)).digest()


A1, A2 = settings(1, 0, 100), settings(2, 1, 150, 1)
B1, B2 = settings(0, 0, 125, 1), settings(1, 1, 200)


def value(raw: bytes) -> int:
    return int.from_bytes(raw, "little")


def synthetic(commits):
    """Volume image after `commits` [(object, content)], one revision per
    commit, each into a fresh chunk; the last two generations hold tables."""
    image = bytearray(vd.empty_image_bytes())
    entries = [vd.empty_entry() for _ in range(vd.OBJECTS)]
    clocks = [0] * vd.DOMAINS
    tables = []
    for generation, (obj, content) in enumerate(commits, start=1):
        domain = obj // vd.PER_DOMAIN
        clocks[domain] += 1
        chunk = generation - 1
        start = (vd.FIRST + vd.DATA_START + chunk * vd.CHUNK_SECTORS) * vd.SECTOR
        image[start:start + len(content)] = content
        old = entries[obj]
        version = {"revision": old["revision"] + 1, "length": len(content), "name": rs.SLOT_NAMES[obj % 8].encode(),
                   "content_sum": vd.fnv(content), "chunks": [chunk], "sums": [vd.fnv(content)]}
        history = ([old["current"]] + old["history"])[:vd.HISTORY] if old["present"] else []
        entries[obj] = dict(old, revision=old["revision"] + 1, request_id=100 + generation,
                            created=old["created"] or clocks[domain], modified=clocks[domain],
                            present=True, current=version, history=history)
        tables.append((generation, vd.encode_table(generation, 100 + generation,
                                                   [dict(e) for e in entries], clocks=list(clocks))))
    for generation, sectors in tables[-2:]:
        for index, sector in enumerate(sectors):
            offset = (vd.FIRST + (generation % 2) * vd.TABLE_SECTORS + index) * vd.SECTOR
            image[offset:offset + vd.SECTOR] = sector
    return bytes(image)


def step3_image() -> bytes:
    """Domain 0 and 1 after the writable steps 1 and 3 (init, set, revert)."""
    return synthetic([(0, record(1, A1, None)), (8, record(1, B1, None)),
                      (1, record(2, A2, A1)), (9, record(2, B2, B1)),
                      (0, record(3, A1, A2)), (8, record(3, B1, B2))])


class BootReport(unittest.TestCase):
    def test_recovery_keeps_disk_and_run_in_distinct_roots(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            build = root / "private,recovery"
            run = build / "run/settings-2-sample"
            image = root / "private,settings/run/settings-chain-sample/step2.img"
            run.mkdir(parents=True)
            (build / "esp").mkdir()
            kernel = build / "esp/kernel.elf"
            kernel.write_bytes(b"fixture")
            with (patch.object(rs.shutil, "which", return_value=str(root / "qemu-system-x86_64")),
                  patch.object(rs, "firmware", return_value=(kernel, kernel)),
                  patch.object(rs, "execute", return_value=(33, "", "", False, None, None)) as launch,
                  patch.object(rs.subprocess, "run")):
                saved, *_ = rs.boot(build, run, image, True, 60, rs.sha256(kernel))
            actual = launch.call_args.args[0]
            self.assertIn("private,,settings", " ".join(actual))
            self.assertIn("private,,recovery", " ".join(actual))
            self.assertEqual(saved[0], "qemu-system-x86_64")
            self.assertNotIn("private", " ".join(saved))
            self.assertIn("file=run/settings-2-sample/OVMF_CODE.fd", " ".join(saved))
            self.assertIn("readonly=on,file=<settings-build>/run/settings-chain-sample/step2.img", " ".join(saved))


class RecordOracle(unittest.TestCase):
    def test_canonical_record_decodes(self):
        self.assertEqual(rs.decode_record(record(2, A2, A1)), ("good", 2, value(A2), value(A1)))
        self.assertEqual(rs.decode_record(record(1, B1, None)), ("good", 1, value(B1), None))
        self.assertEqual(rs.decode_record(bytes(96)), ("blank",))
        # The runner's encoder agrees byte for byte with this independent one.
        self.assertEqual(rs.encode_record(2, value(A2), value(A1)), record(2, A2, A1))

    def test_resealed_invalid_fields_stay_bad(self):
        for patch in ({13: 1}, {14: 1}, {15: 1}, {40: 1}, {63: 1}, {12: 2}, {24: 3}, {25: 2}, {28: 2}, {29: 3}, {30: 2}, {31: 1}):
            with self.subTest(patch=patch):
                self.assertEqual(rs.decode_record(record(2, A2, A1, patch=patch)), ("bad",))
        self.assertEqual(rs.decode_record(record(0, A1, None)), ("bad",))
        self.assertEqual(rs.decode_record(record(1, settings(1, 0, 74), None)), ("bad",))
        self.assertEqual(rs.decode_record(record(1, settings(1, 0, 301), None)), ("bad",))
        self.assertEqual(rs.decode_record(record(1, A1, None, patch={32: 1})), ("bad",))
        flipped = bytearray(record(1, A1, None))
        flipped[20] ^= 1
        self.assertEqual(rs.decode_record(bytes(flipped)), ("bad",))
        self.assertEqual(rs.decode_record(b"BOSSET02" + record(1, A1, None)[8:]), ("bad",))
        with self.assertRaises(ValueError):
            rs.decode_record(bytes(95))

    def test_time_zone_needs_schema_8(self):
        def zone(number):
            return bytes([A1[0], A1[1] | number << 1]) + A1[2:]
        self.assertEqual(rs.decode_record(record(1, zone(5), A1, schema=8)), ("good", 1, value(zone(5)), value(A1)))
        self.assertEqual(rs.decode_record(record(1, zone(6), None, schema=8)), ("bad",))
        self.assertEqual(rs.decode_record(record(1, zone(1), None, schema=7)), ("bad",))
        self.assertEqual(rs.decode_record(record(1, A1, zone(1), schema=7)), ("bad",))

    def test_places_after_the_first_five_need_schema_10(self):
        def place(number):
            return bytes([A1[0], A1[1] | (number & 63) << 1, A1[2], A1[3], A1[4] | number >> 6 << 1]) + A1[5:]
        for number in (6, 63, 64, 419):
            encoded = rs.encode_record(2, value(place(number)), value(A1))
            self.assertEqual(encoded, record(2, place(number), A1, schema=10))
            self.assertEqual(rs.decode_record(encoded), ("good", 2, value(place(number)), value(A1)))
            self.assertEqual(rs.decode_record(record(1, place(number), None, schema=9)), ("bad",))
        self.assertEqual(rs.decode_record(record(1, place(420), None, schema=10)), ("bad",))

    def test_hidden_document_names_need_schema_13(self):
        hidden = bytes([*A1[:4], A1[4] | 0x80]) + A1[5:]
        encoded = rs.encode_record(2, value(A1), value(hidden))
        self.assertEqual(encoded, record(2, A1, hidden, schema=13))
        self.assertEqual(rs.decode_record(encoded), ("good", 2, value(A1), value(hidden)))
        self.assertEqual(rs.decode_record(record(1, hidden, None, schema=12)), ("bad",))
        self.assertEqual(rs.decode_record(record(1, bytes([*A1[:4], A1[4] | 0x40]) + A1[5:], None, schema=13)), ("bad",))

    def test_a_correction_of_the_clock_needs_schema_11(self):
        good = ("good", 2, value(A2), value(A1))
        for quarters in (4, -4, 56, -56):
            self.assertEqual(rs.decode_record(record(2, A2, A1, schema=11, patch={13: quarters & 255})), good)
            self.assertEqual(rs.decode_record(record(2, A2, A1, schema=10, patch={13: quarters & 255})), ("bad",))
        for byte in (57, 128, 199):
            self.assertEqual(rs.decode_record(record(2, A2, A1, schema=11, patch={13: byte})), ("bad",))

    def test_a_keyboard_layout_needs_schema_12_and_is_never_damage(self):
        good = ("good", 2, value(A2), value(A1))
        for number in (1, 31, 32, 255):
            self.assertEqual(rs.decode_record(record(2, A2, A1, schema=12, patch={13: 4, 14: number})), good)
            self.assertEqual(rs.decode_record(record(2, A2, A1, schema=11, patch={13: 4, 14: number})), ("bad",))
        self.assertEqual(rs.decode_record(record(2, A2, A1, schema=12, patch={15: 1})), ("bad",))

    def test_motion_none_and_undo_require_schema_9(self):
        off = settings(1, 0x81 | (5 << 1), 125)
        reduced = settings(1, 1, 125)
        zoned = settings(1, 5 << 1, 125)
        for current, previous, schema in ((off, reduced, 9), (reduced, off, 9),
                                          (zoned, reduced, 8), (reduced, reduced, 3)):
            encoded = rs.encode_record(2, value(current), value(previous))
            self.assertEqual(encoded, record(2, current, previous, schema=schema))
            self.assertEqual(rs.decode_record(encoded), ("good", 2, value(current), value(previous)))
        older = record(1, reduced, None, schema=8)
        newer = record(2, off, reduced, schema=9)
        self.assertEqual(rs.expected_recovery([newer, older]), (2, value(off), 0))
        for schema, code in [(v, 0x81) for v in range(1, 9)] + [(9, 0x80), (9, 0x8d)]:
            invalid = settings(1, code, 125)
            for pair in ((invalid, reduced), (reduced, invalid)):
                bad = record(2, *pair, schema=schema)
                self.assertEqual(rs.decode_record(bad), ("bad",))
                self.assertEqual(rs.expected_recovery([older, bad]), (1, value(reduced), 0))

    def test_unknown_schema_with_valid_digest(self):
        self.assertEqual(rs.decode_record(record(1, A1, None, schema=14)), ("unsupported",))
        self.assertEqual(rs.decode_record(record(1, A1, None, schema=0)), ("unsupported",))

    def test_pointer_bytes_start_in_schema_3(self):
        pointer = settings(1, 0, 100, 1, 2, 1)
        self.assertEqual(rs.decode_record(record(1, pointer, None)), ("good", 1, value(pointer), None))
        for bad in (settings(1, 0, 100, 0, 3), settings(1, 0, 100, 0, 0, 2), A1[:7] + b"\x19"):
            self.assertEqual(rs.decode_record(record(1, bad, None)), ("bad",))
        # Schema 2 reads with the pointer defaults and reserves the pointer bytes.
        self.assertEqual(rs.decode_record(record(1, A2, None, schema=2)), ("good", 1, value(A2), None))
        for bad in (settings(1, 0, 100, 0, 1), settings(1, 0, 100, 0, 0, 1)):
            self.assertEqual(rs.decode_record(record(1, bad, None, schema=2)), ("bad",))

    def test_primary_button_is_independent_of_visibility_in_both_values(self):
        right = settings(1, 0, 100, 1, 2, flags=0b10)
        visible_right = settings(2, 1, 125, 0, 1, flags=0b11)
        for current, previous in ((right, A1), (A1, visible_right), (visible_right, right)):
            raw = record(2, current, previous, schema=4)
            self.assertEqual(rs.decode_record(raw), ("good", 2, value(current), value(previous)))
            self.assertEqual(rs.encode_record(2, value(current), value(previous)), raw)
            self.assertEqual(rs.expected_recovery([record(1, A1, None), raw]), (2, value(current), 0))
        for schema in (1, 2, 3, 4):
            for offset in (30, 38):
                bad = record(2, A1, A1, schema=schema, patch={offset: 4 if schema == 4 else 2})
                self.assertEqual(rs.decode_record(bad), ("bad",))
                self.assertEqual(rs.expected_recovery([record(1, A1, None), bad]), (1, value(A1), 0))

    def test_timers_use_schema_5_and_refuse_unknown_choices(self):
        blank, lock = settings(1, 0, 100, flags=4 << 2), settings(1, 0, 100, flags=0b11 | 3 << 5)
        for current, previous in ((blank, A1), (A1, lock), (lock, blank)):
            raw = record(2, current, previous, schema=5)
            self.assertEqual(rs.decode_record(raw), ("good", 2, value(current), value(previous)))
            self.assertEqual(rs.encode_record(2, value(current), value(previous)), raw)
        for flags in (5 << 2, 4 << 5):
            for pair in ((settings(1, 0, 100, flags=flags), A1), (A1, settings(1, 0, 100, flags=flags))):
                self.assertEqual(rs.decode_record(record(2, *pair, schema=5)), ("bad",))

    def test_language_uses_schema_6_and_refuses_unknown_numbers(self):
        dutch = A1[:7] + bytes([18])
        for current, previous in ((dutch, A1), (A1, dutch)):
            raw = record(2, current, previous, schema=6)
            self.assertEqual(rs.decode_record(raw), ("good", 2, value(current), value(previous)))
            self.assertEqual(rs.encode_record(2, value(current), value(previous)), raw)
        for bad, schema in ((A1[:7] + bytes([25]), 6), (dutch, 5)):
            for pair in ((bad, A1), (A1, bad)):
                self.assertEqual(rs.decode_record(record(2, *pair, schema=schema)), ("bad",))

    def test_previous_schema_decodes_with_standard_contrast_only(self):
        old, older = settings(1, 0, 100), settings(0, 0, 125)
        self.assertEqual(rs.decode_record(record(2, old, older, schema=1)), ("good", 2, value(old), value(older)))
        # Byte 4 was reserved in schema 1; a contrast value there is invalid.
        self.assertEqual(rs.decode_record(record(2, A2, A1, schema=1)), ("bad",))
        self.assertEqual(rs.decode_record(record(1, settings(1, 0, 100, 2), None)), ("bad",))

    def test_recovery_selection(self):
        good1, good2 = record(1, A1, None), record(2, A2, A1)
        bad = rs.damaged(good2)
        self.assertEqual(rs.expected_recovery([good1, good2]), (2, value(A2), 0))
        self.assertEqual(rs.expected_recovery([good1, bad]), (1, value(A1), 0))
        self.assertEqual(rs.expected_recovery([bad, rs.damaged(good1)]), (0, 0, rs.CORRUPT))
        self.assertEqual(rs.expected_recovery([good2, record(2, A1, A2)]), (0, 0, rs.CORRUPT))
        self.assertEqual(rs.expected_recovery([good2, record(1, A1, None, schema=14)]), (0, 0, rs.UNSUPPORTED))
        self.assertEqual(rs.expected_recovery([bytes(96), bytes(96)]), (0, 0, 3))

    def test_fixture_values_match_the_app_encoding(self):
        self.assertEqual((rs.S1[0], rs.S2[0], rs.S1[1], rs.S2[1]),
                         (value(A1), value(A2), value(B1), value(B2)))
        self.assertEqual(rs.S2[0], 2 | 1 << 8 | 150 << 16 | 1 << 32)


class DamageHelpers(unittest.TestCase):
    def test_synthetic_image_is_accepted(self):
        oracle = vd.analyse(step3_image(), rs.OPAQUE)
        self.assertEqual(oracle["generation"], 6)
        self.assertEqual(oracle["clocks"], [3, 3])
        for domain in range(2):
            slots, _ = rs.domain_slots(step3_image(), domain)
            self.assertEqual(rs.expected_recovery(slots), rs.STEPS[3][2][domain])

    def test_rewrite_repairs_both_table_copies(self):
        image = step3_image()
        slots, _ = rs.domain_slots(image, 0)
        changed = rs.rewrite_object(image, 0, rs.damaged(slots[0]))
        self.assertEqual(rs.domain_slots(changed, 0)[0], [rs.damaged(slots[0]), slots[1]])
        self.assertEqual(rs.domain_slots(changed, 1)[0], rs.domain_slots(image, 1)[0])
        volume = changed[vd.FIRST * vd.SECTOR:(vd.FIRST + vd.VOLUME_SECTORS) * vd.SECTOR]
        chunk = vd.choose(volume)["entries"][0]["current"]["chunks"][0]
        for slot in range(2):
            table = vd.decode_table(slot, vd.slot_states(volume, slot)[0])
            for entry in table["entries"]:
                for version in vd.retained(entry):
                    if version["chunks"] == [chunk]:
                        self.assertEqual(version["sums"], [vd.fnv(rs.damaged(slots[0]))])
        with self.assertRaises(ValueError):
            rs.rewrite_object(image, 0, bytes(95))

    def test_derived_inputs_give_the_step_expectations(self):
        image = step3_image()
        for step in (4, 5, 6):
            _, source, want = rs.STEPS[step]
            with self.subTest(step=step):
                derived = rs.derive(image, source)
                for domain in range(2):
                    self.assertEqual(rs.expected_recovery(rs.domain_slots(derived, domain)[0]), want[domain])
                self.assertEqual(rs.domain_slots(derived, 1)[0], rs.domain_slots(image, 1)[0])

    def test_unknown_source_refused(self):
        with self.assertRaises(ValueError):
            rs.derive(step3_image(), "other")


if __name__ == "__main__":
    unittest.main()
