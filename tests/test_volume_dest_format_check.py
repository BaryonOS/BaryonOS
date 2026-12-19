"""Host tests of the S09 R5 dest-format pass rule: one good run and each
killing mutation of S09-R5-DEST-FORMAT.md section 7 must fail it."""
from __future__ import annotations

import functools
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import destination_disk as dd  # noqa: E402
import dest_format_check as fc  # noqa: E402

S = dd.SECTOR
LO = fc.SCOPE_FIRST * S
GOOD_OUTPUT = "\n".join(["boot", "DEST:ID:TEST-ONLY", "DEST:CATALOG:SEQ=1", "DEST:ENTRIES=0",
                         "DEST:NEXT_FREE=16", "DEST:DENIALS=0", "DEST:CASE:dest-format:PASS"])


@functools.cache
def blank() -> bytes:
    # A zero scope (2.6) inside non-zero canaries, so a stray canary write of zeros is seen.
    image = bytearray((i * 31 + 7) & 0xFF for i in range(fc.DISK_SECTORS * S))
    image[LO:(fc.SCOPE_FIRST + fc.SCOPE_SECTORS) * S] = bytes(fc.SCOPE_SECTORS * S)
    return bytes(image)


def formatted(ident: bytes = fc.TEST_ID, sequence: int = 1, first: int = fc.SCOPE_FIRST,
              copy_b: bool = True) -> bytearray:
    image = bytearray(blank())
    copy = dd.encode_copy(ident, sequence, 1, dd.DATA_START, fc.SCOPE_SECTORS, [])
    at = first * S
    image[at:at + dd.COPY] = copy
    if copy_b:
        image[at + dd.COPY:at + 2 * dd.COPY] = copy
    image[at + 2 * dd.COPY:at + dd.AREA] = bytes(dd.AREA - 2 * dd.COPY)
    return image


class Image(unittest.TestCase):
    def test_good_format_passes(self):
        self.assertEqual(fc.check_image(blank(), formatted()), [])

    def test_copy_a_only_fails(self):
        self.assertTrue(fc.check_image(blank(), formatted(copy_b=False)))

    def test_write_into_reserved_sector_8_fails(self):
        image = formatted()
        image[LO + 8 * S] = 1
        self.assertIn("reserved scope sectors 8-15 not zero", fc.check_image(blank(), image))

    def test_write_past_the_catalog_area_fails(self):
        image = formatted()
        image[LO + 16 * S] ^= 0xFF
        self.assertIn("scope sectors from 16 changed", fc.check_image(blank(), image))

    def test_canary_change_fails(self):
        for offset in (0, (fc.SCOPE_FIRST + fc.SCOPE_SECTORS) * S):
            image = formatted()
            image[offset] ^= 0xFF
            self.assertIn("canary sectors outside the scope changed", fc.check_image(blank(), image))

    def test_scope_from_sector_0_fails(self):
        self.assertTrue(fc.check_image(blank(), formatted(first=0)))

    def test_non_test_id_fails(self):
        problems = fc.check_image(blank(), formatted(ident=b"product-random-1"))
        self.assertTrue(any("destination_id" in p for p in problems))

    def test_sequence_2_fails(self):
        self.assertTrue(any("sequence" in p for p in fc.check_image(blank(), formatted(sequence=2))))

    def test_preformatted_input_left_unchanged_fails(self):
        image = bytes(formatted())
        self.assertIn("input scope not blank before FORMAT", fc.check_image(image, image))

    def test_unformatted_disk_fails(self):
        self.assertTrue(fc.check_image(blank(), blank()))

    def test_size_mismatch_fails(self):
        self.assertTrue(fc.check_image(blank(), bytes(formatted())[:-S]))


class Output(unittest.TestCase):
    def test_good_output_passes(self):
        self.assertEqual(fc.check_output(GOOD_OUTPUT, 33), [])

    def test_exit_other_than_33_fails(self):
        self.assertTrue(fc.check_output(GOOD_OUTPUT, 1))

    def test_each_missing_line_fails(self):
        lines = GOOD_OUTPUT.splitlines()
        for index in range(1, len(lines)):
            text = "\n".join(lines[:index] + lines[index + 1:])
            self.assertTrue(fc.check_output(text, 33), lines[index])

    def test_wrong_value_fails(self):
        self.assertTrue(fc.check_output(GOOD_OUTPUT.replace("SEQ=1", "SEQ=2"), 33))

    def test_duplicate_line_refused(self):
        with self.assertRaises(ValueError):
            fc.check_output(GOOD_OUTPUT + "\nDEST:ENTRIES=0", 33)


class KernelEvidence(unittest.TestCase):
    # The values of the first native run (build/run/volume-dest-format-*), written out.
    GOOD = "\n".join(f"{key}{value:020d}" for key, value in fc.KERNEL.items())

    def test_good_kernel_lines_pass(self):
        self.assertEqual(fc.check_kernel(self.GOOD), [])
        self.assertEqual(fc.KERNEL["DEST:IO:READS="], 8224)

    def test_each_wrong_or_missing_kernel_line_fails(self):
        for key in fc.KERNEL:
            line = next(l for l in self.GOOD.splitlines() if l.startswith(key))
            self.assertTrue(fc.check_kernel(self.GOOD.replace(line, "")), key)
            self.assertTrue(fc.check_kernel(self.GOOD.replace(line, key + "9")), key)

    def test_ring3_values_are_not_kernel_evidence(self):
        # B R2 (D4): service and dialog report words are judged apart from kernel counts.
        self.assertFalse(set(fc.KERNEL) & set(fc.REPORTED))
        good = "\n".join(f"{key}{value:020d}" for key, value in fc.REPORTED.items())
        self.assertEqual(fc.check_reported(good), [])
        self.assertTrue(fc.check_reported(good.replace("DEST:FORMATTED=00000000000000002040",
                                                       "DEST:FORMATTED=00000000000000002039")))

    def test_swapped_copy_order_fails(self):
        swapped = f"DEST:IO:ORDER={0xF4567F0123F:020d}"
        good = f"DEST:IO:ORDER={0xF0123F4567F:020d}"
        self.assertTrue(fc.check_kernel(self.GOOD.replace(good, swapped)))


class FacilityLoss(unittest.TestCase):
    """The host refuses false endpoint evidence and any disk mutation."""

    @staticmethod
    def golden(case):
        negative = lambda code: code & ((1 << 64) - 1)
        closed = case.endswith("closed")
        values = {"DEST:IO:READS=": 64, "DEST:IO:WRITES=": 0,
                  "DEST:IO:FLUSHES=": 1, "DEST:IO:ORDER=": 15,
                  "DEST:IO:SERVICE_REPLIES=": 1,
                  "DEST:IO:DIALOG_SENDS=": 3 if closed else 1,
                  "DEST:FACILITY:PROBE_CODE=": negative(-9) if closed else 0,
                  "DEST:FACILITY:TRANSITIONS=": 1 if closed else 0,
                  "DEST:FACILITY:LAST_STATUS=": negative(-5 if closed else -19),
                  "DEST:FACILITY:AFTER_LOSS=": 2 if closed else 0,
                  "DEST:FACILITY:HANDLED=": 3 if closed else 1,
                  "DEST:FACILITY:LATCHED=": 1 if closed else 0,
                  "DEST:FACILITY:SEND_FIRST=": negative(-9) if closed else 0,
                  "DEST:FACILITY:SEND_SECOND=": negative(-9) if closed else 0,
                  "DEST:FACILITY:SEND_COUNT=": 2 if closed else 0,
                  "DEST:FACILITY:KERNEL_CODE=": negative(-9 if closed else -10)}
        return "\n".join([f"{key}{value:020d}" for key, value in values.items()]
                         + [f"DEST:CASE:{case}:PASS"])

    def test_native_receipt_shape_and_mutations(self):
        for case in ("dest-format-revoke", "dest-format-closed"):
            output = self.golden(case)
            with self.subTest(case=case):
                self.assertEqual(fc.check_loss(case, output, 33, b"disk", b"disk"), [])
                self.assertTrue(fc.check_loss(case, output, 35, b"disk", b"disk"))
                self.assertTrue(fc.check_loss(case, output, 33, b"disk", b"Disk"))
                if case.endswith("closed"):
                    negative = lambda code: code & ((1 << 64) - 1)
                    wrong_send = output.replace(f"DEST:FACILITY:SEND_FIRST={negative(-9):020d}",
                                                f"DEST:FACILITY:SEND_FIRST={negative(-4):020d}")
                    self.assertTrue(fc.check_loss(case, wrong_send, 33, b"disk", b"disk"))
                for line in output.splitlines():
                    self.assertTrue(fc.check_loss(case, output.replace(line, ""), 33,
                                                  b"disk", b"disk"), line)
                with self.assertRaises(ValueError):
                    fc.check_loss(case, output + "\n" + output.splitlines()[0],
                                  33, b"disk", b"disk")


class RedControl(unittest.TestCase):
    """The dest-format-red stage passes only as red (K reservation, GOLF-2)."""

    def setUp(self):
        import run_volume
        self.rv = run_volume
        self.out = "\n".join(["boot", "VOLUME:MANIFEST:PASS", *self.rv.RED["dest-format-red"]])

    def test_specified_failure_passes_as_red(self):
        self.assertEqual(self.rv.check_red("dest-format-red", 35, False, self.out, b"d", b"d"),
                         {"red": list(self.rv.RED["dest-format-red"])})
        self.assertIn("dest-format-red", self.rv.FRESH)
        self.assertEqual(self.rv.FEATURE["dest-format-red"], "test-volume-dest-format-red")

    def test_green_or_other_failure_is_refused(self):
        green = self.out.replace("VOLUME:FAIL:APP_RESULT", "DEST:CASE:dest-format:PASS\nVOLUME:PASS")
        for rc, out, after in ((33, self.out, b"d"), (35, green, b"d"), (35, self.out, b"x"),
                               (35, self.out.replace("APP_RESULT", "OTHER"), b"d"),
                               # Another dialog failure code or step (B R1): a different reason.
                               (35, self.out.replace("FAILURE:00000000000000000032", "FAILURE:00000000000000000033"), b"d"),
                               (35, self.out.replace("APP_STEP:00000000000000000000", "APP_STEP:00000000000000000001"), b"d")):
            with self.subTest(rc=rc, after=after), self.assertRaises(ValueError):
                self.rv.check_red("dest-format-red", rc, False, out, b"d", after)
        with self.assertRaises(ValueError):
            self.rv.check_red("dest-format-red", 35, True, self.out, b"d", b"d")


class GrantOnce(unittest.TestCase):
    """N32: the dest-format pass rule plus the kernel census after both exits."""

    @staticmethod
    def good(**override):
        values = {**fc.KERNEL, **fc.REPORTED, **fc.GRANT, "DEST:GRANT:BEFORE:NODES=": 7,
                  "DEST:GRANT:ROUNDS=": 9, **override}
        lines = [line for line in GOOD_OUTPUT.splitlines() if not line.startswith("DEST:CASE:")]
        return "\n".join(lines + [f"{key}{value:020d}" for key, value in values.items()]
                         + ["DEST:CASE:dest-grant-once:PASS"])

    def check(self, text, rc=33):
        return fc.check_grant_once(text, rc, blank(), bytes(formatted()))

    def test_good_census_passes(self):
        self.assertEqual(self.check(self.good()), [])

    def test_regrant_after_exit_fails(self):
        for key in ("DEST:GRANT:OBJECTS=", "DEST:GRANT:NODES=", "DEST:GRANT:HANDLES="):
            self.assertTrue(self.check(self.good(**{key: 1})), key)

    def test_short_hold_or_empty_census_fails(self):
        self.assertTrue(self.check(self.good(**{"DEST:GRANT:ROUNDS=": 3})))
        self.assertTrue(self.check(self.good(**{"DEST:GRANT:BEFORE:NODES=": 0})))
        self.assertTrue(self.check(self.good(**{"DEST:GRANT:BEFORE:OBJECTS=": 0})))

    def test_dest_format_case_line_is_not_enough(self):
        text = self.good().replace("DEST:CASE:dest-grant-once:PASS", "DEST:CASE:dest-format:PASS")
        self.assertTrue(self.check(text))
        self.assertTrue(self.check(self.good(), rc=35))


VOLUME_PROBES = {"DEST:PORTAL:VOLUME_REFUSALS=": 3, "DEST:IO:VOLUME_ACCESS_REPLIES=": 3}


class Export(unittest.TestCase):
    """dest-export (S09-DESTINATION-SERVICE.md 4.3, 7): the sealed entry must be
    the export stage's archive byte for byte."""
    CASE = "dest-export"
    REFERENCE = bytes((i * 7 + 3) & 0xFF for i in range(1000))  # 2 sectors, 7 APPENDs

    def image(self, extent: bytes | None = None) -> bytes:
        reference = self.REFERENCE
        sectors = -(-len(reference) // S)
        record = {"id": 1, "first": dd.DATA_START, "length": len(reference),
                  "trailer": int.from_bytes(reference[-8:], "little"), "label": fc.EXPORT_LABEL.hex()}
        copy = dd.encode_copy(fc.TEST_ID, 2, 2, dd.DATA_START + sectors, fc.SCOPE_SECTORS, [record])
        image = bytearray(blank())
        image[LO:LO + dd.COPY] = copy
        image[LO + dd.COPY:LO + 2 * dd.COPY] = copy
        data = LO + dd.AREA
        image[data:data + len(reference)] = reference if extent is None else extent
        return bytes(image)

    def output(self, **changes) -> str:
        reference = self.REFERENCE
        sectors, appends = 2, 7
        order, order2 = fc.export_order(0)
        values = {"DEST:CATALOG:SEQ=": 2, "DEST:ENTRIES=": 1, "DEST:NEXT_FREE=": 18, "DEST:DENIALS=": 0,
                  "DEST:FORMATTED=": fc.SCOPE_SECTORS, "DEST:DIALOG:FORMATTED=": fc.SCOPE_SECTORS,
                  "DEST:DIALOG:ENTRIES=": 1, "DEST:DIALOG:NEXT_FREE=": 18, "DEST:IO:WRITES=": 16 + sectors,
                  "DEST:IO:FLUSHES=": 6, "DEST:IO:DATA_SECTORS=": sectors, "DEST:IO:SERVICE_REPLIES=": 5,
                  "DEST:IO:READS=": (fc.SCOPE_SECTORS + 16 + sectors) * 4,
                  "DEST:HANDLES:ESCAPE_PROBES=": fc.EXPORT_PROBES,
                  "DEST:IO:DIALOG_SENDS=": 5, "DEST:IO:HANDOVERS=": 1, "DEST:IO:PORTAL_REPLIES=": 2 + appends,
                  "DEST:IO:PORTAL_LANE_SENDS=": 2 + appends, "DEST:IO:PORTAL_VOLUME_SENDS=": 40,
                  "DEST:EXPORT:ENTRY=": 1, "DEST:EXPORT:LENGTH=": len(reference),
                  "DEST:EXPORT:TRAILER=": int.from_bytes(reference[-8:], "little"),
                  "DEST:IO:ORDER=": order, "DEST:IO:ORDER2=": order2, **fc.EXPORT_HANDLES, **VOLUME_PROBES}
        values.update(changes)
        return "\n".join(["DEST:ID:TEST-ONLY", "DEST:CASE:dest-export:PASS"]
                         + [f"{key}{value}" for key, value in values.items() if value is not None])

    def check(self, stdout=None, after=None, reference=REFERENCE, code=33):
        return fc.check_export(self.output() if stdout is None else stdout, code, blank(),
                               self.image() if after is None else after, reference, self.CASE)

    def test_good_export_passes(self):
        self.assertEqual(self.check(), [])

    def test_order_of_either_target_copy(self):
        self.assertEqual(fc.export_order(0), (0xF0123F4567FDF012, 0x3F4567F))
        self.assertEqual(fc.export_order(4), (0xF0123F4567FDF456, 0x7F0123F))
        order, order2 = fc.export_order(4)
        self.assertEqual(self.check(self.output(**{"DEST:IO:ORDER=": order, "DEST:IO:ORDER2=": order2})), [])

    def test_a_flipped_extent_byte_fails(self):
        flipped = bytearray(self.REFERENCE)
        flipped[500] ^= 1
        self.assertIn("the extent differs from the export stage's archive", self.check(after=self.image(bytes(flipped))))

    def test_another_reference_fails(self):
        self.assertTrue(self.check(reference=self.REFERENCE[:-1] + b"\x00"))
        self.assertEqual(self.check(reference=None), ["no reference archive from the export stage"])

    def test_a_mixed_or_reordered_commit_fails(self):
        # Copy A first, then copy A again instead of B; and no flush after the data run.
        self.assertTrue(self.check(self.output(**{"DEST:IO:ORDER2=": fc.export_order(4)[1]})))
        order, _ = fc.export_order(0)
        self.assertTrue(self.check(self.output(**{"DEST:IO:ORDER=": order & ~0xF000 | 0x0000})))

    def test_each_kernel_count_and_mask_is_pinned(self):
        for key in ("DEST:IO:HANDOVERS=", "DEST:HANDLES:PORTAL:LANE=", "DEST:HANDLES:DRIVER:LANE1=",
                    "DEST:HANDLES:VOLUME:BLOCK=", "DEST:IO:PORTAL_REPLIES=", "DEST:IO:PORTAL_VOLUME_SENDS="):
            with self.subTest(key=key):
                self.assertTrue(self.check(self.output(**{key: None})))
                self.assertTrue(self.check(self.output(**{key: 0})))

    def test_exit_other_than_33_fails(self):
        self.assertIn("raw exit 35, not 33", self.check(code=35))

    def test_the_command_line_judges_the_export_case(self):
        import subprocess
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for name, data in (("before", blank()), ("after", self.image()), ("reference", self.REFERENCE),
                               ("serial", self.output().encode())):
                (root / name).write_bytes(data)
            script = Path(fc.__file__)
            base = [sys.executable, "-B", str(script), str(root / "before"), str(root / "after"),
                    str(root / "serial"), "33", "--case", self.CASE]
            good = subprocess.run(base + ["--reference", str(root / "reference")], capture_output=True, text=True)
            self.assertEqual(good.returncode, 0, good.stdout)
            self.assertIn(f"DEST:CASE:{self.CASE}:HOST-CHECK:PASS", good.stdout)
            missing = subprocess.run(base, capture_output=True, text=True)
            self.assertEqual(missing.returncode, 1)
            self.assertIn("FAIL no reference archive from the export stage", missing.stdout)


class ExportTail(Export):
    """dest-export-tail: the export of case 39, then UNBIND, revoke and the
    portal's refusal probes; nothing written after the revoke."""

    CASE = "dest-export-tail"

    def output(self, **changes) -> str:
        values = {**fc.TAIL, "DEST:IO:PORTAL_REPLIES=": 9 + fc.TAIL_LANE_SENDS,
                  "DEST:IO:PORTAL_LANE_SENDS=": 9 + fc.TAIL_LANE_SENDS}
        values.update(changes)
        return super().output(**values).replace("DEST:CASE:dest-export:PASS", "DEST:CASE:dest-export-tail:PASS")

    def test_each_tail_value_is_pinned(self):
        for key, value in fc.TAIL.items():
            with self.subTest(key=key):
                self.assertTrue(self.check(self.output(**{key: None})))
                self.assertTrue(self.check(self.output(**{key: value + 1})))

    def test_n22_requires_a_silent_denial_before_handover(self):
        for key, value, expected in (("DEST:PORTAL:REPLYQ=", 1, 0), ("DEST:DENIALS=", 4, 5),
                                     ("DEST:IO:DIALOG_LANE_SENDS=", 0, 1)):
            with self.subTest(key=key):
                self.assertIn(f"{key} is {value}, expected {expected}", self.check(self.output(**{key: value})))

    def test_a_write_after_the_revoke_fails(self):
        self.assertIn("DEST:IO:WRITES_AFTER_REVOKE= is 1, expected 0",
                      self.check(self.output(**{"DEST:IO:WRITES_AFTER_REVOKE=": 1})))

    def test_the_case_39_pass_line_does_not_count(self):
        stdout = self.output().replace("dest-export-tail:PASS", "dest-export:PASS")
        self.assertIn("missing DEST:CASE:dest-export-tail:PASS", self.check(stdout))


class ExportSecond(unittest.TestCase):
    """dest-export-2 (spec 7): a second entry behind the first; the first
    extent and record stay as they were."""
    REFERENCE = Export.REFERENCE

    def image(self, entries: int, second: bytes | None = None) -> bytes:
        reference = self.REFERENCE
        sectors = -(-len(reference) // S)
        trailer = int.from_bytes(reference[-8:], "little")
        records = [{"id": n + 1, "first": dd.DATA_START + n * sectors, "length": len(reference),
                    "trailer": trailer, "label": fc.EXPORT_LABEL.hex()} for n in range(entries)]
        copy = dd.encode_copy(fc.TEST_ID, 1 + entries, 1 + entries, dd.DATA_START + entries * sectors,
                              fc.SCOPE_SECTORS, records)
        image = bytearray(blank())
        image[LO:LO + dd.COPY] = copy
        image[LO + dd.COPY:LO + 2 * dd.COPY] = copy
        for n in range(entries):
            data = LO + dd.AREA + n * sectors * S
            extent = second if n == 1 and second is not None else reference
            image[data:data + len(extent)] = extent
        return bytes(image)

    def output(self, **changes) -> str:
        reference, sectors, appends = self.REFERENCE, 2, 7
        order, order2 = fc.export_order(4, False)
        values = {"DEST:CATALOG:SEQ=": 3, "DEST:ENTRIES=": 2, "DEST:NEXT_FREE=": 20, "DEST:DENIALS=": 0,
                  "DEST:FORMATTED=": fc.SCOPE_SECTORS, "DEST:DIALOG:FORMATTED=": 0,
                  "DEST:DIALOG:ENTRIES=": 2, "DEST:DIALOG:NEXT_FREE=": 20, "DEST:IO:WRITES=": 8 + sectors,
                  "DEST:IO:FLUSHES=": 4, "DEST:IO:DATA_SECTORS=": sectors, "DEST:IO:DATA_FIRST=": 18,
                  "DEST:IO:SERVICE_REPLIES=": 3, "DEST:IO:READS=": (16 + sectors) * 4,
                  "DEST:HANDLES:ESCAPE_PROBES=": fc.EXPORT_PROBES,
                  "DEST:IO:DIALOG_SENDS=": 3, "DEST:IO:HANDOVERS=": 1, "DEST:IO:PORTAL_REPLIES=": 2 + appends,
                  "DEST:IO:PORTAL_LANE_SENDS=": 2 + appends, "DEST:IO:PORTAL_VOLUME_SENDS=": 40,
                  "DEST:EXPORT:ENTRY=": 2, "DEST:EXPORT:LENGTH=": len(reference),
                  "DEST:EXPORT:TRAILER=": int.from_bytes(reference[-8:], "little"),
                  "DEST:IO:ORDER=": order, "DEST:IO:ORDER2=": order2, **fc.EXPORT_HANDLES, **VOLUME_PROBES}
        values.update(changes)
        return "\n".join(["DEST:ID:TEST-ONLY", "DEST:CASE:dest-export-2:PASS"]
                         + [f"{key}{value}" for key, value in values.items() if value is not None])

    def check(self, stdout=None, before=None, after=None, code=33):
        return fc.check_export(self.output() if stdout is None else stdout, code,
                               self.image(1) if before is None else before,
                               self.image(2) if after is None else after, self.REFERENCE, "dest-export-2")

    def test_good_second_export_passes(self):
        self.assertEqual(self.check(), [])

    def test_order_without_format(self):
        self.assertEqual(fc.export_order(0, False), (0xFDF0123F4567F, 0))
        order, order2 = fc.export_order(0)
        self.assertTrue(self.check(self.output(**{"DEST:IO:ORDER=": order, "DEST:IO:ORDER2=": order2})))

    def test_a_changed_first_extent_fails(self):
        after = bytearray(self.image(2))
        after[LO + dd.AREA + 10] ^= 1
        self.assertIn("the first entry's extent changed", self.check(after=bytes(after)))

    def test_a_flipped_second_extent_fails(self):
        flipped = bytearray(self.REFERENCE)
        flipped[3] ^= 1
        self.assertIn("the extent differs from the export stage's archive",
                      self.check(after=self.image(2, bytes(flipped))))

    def test_input_without_the_first_entry_fails(self):
        self.assertIn("the input destination does not hold exactly the first export's entry",
                      self.check(before=blank()))

    def test_the_data_run_start_is_pinned(self):
        self.assertTrue(self.check(self.output(**{"DEST:IO:DATA_FIRST=": 16})))


class Full(unittest.TestCase):
    """N15: a refused APPEND may leave complete unsealed sectors, never a new catalog."""

    def test_refusal_before_seal_keeps_prior_exports(self):
        from test_volume_archive import encode
        stage = ExportSecond()
        stage.REFERENCE = encode([], [(0, b"A", 0, 0, 0, 1, b"a" * 65536),
                                      (1, b"B", 0, 0, 0, 1, b"b" * 26000)])
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "archive.img"
            path.write_bytes(stage.image(2))
            before = fc.full_image(path, stage.REFERENCE)
            self.assertEqual(path.read_bytes(), stage.image(2))
            self.assertEqual(before, stage.image(11))
            with self.assertRaises(ValueError):
                fc.full_image(path, stage.REFERENCE[:-1])

            # 44 free sectors fit 140 requests of 160 bytes: 43 complete
            # sectors reach disk. Request 141 must fail without a write.
            at = LO + 1996 * S
            after = before[:at] + stage.REFERENCE[:43 * S] + before[at + 43 * S:]
            path.write_bytes(after)
            evidence = {
                "DEST:CATALOG:SEQ=": 12, "DEST:ENTRIES=": 11, "DEST:NEXT_FREE=": 1996,
                "DEST:DIALOG:ENTRIES=": 11, "DEST:DIALOG:NEXT_FREE=": 1996,
                "DEST:IO:READS=": 64, "DEST:IO:WRITES=": 43, "DEST:IO:DATA_SECTORS=": 43,
                "DEST:IO:DATA_FIRST=": 1996, "DEST:IO:FLUSHES=": 1, "DEST:IO:ORDER=": 0xFD,
                "DEST:IO:PORTAL_LANE_SENDS=": 142, "DEST:IO:PORTAL_REPLIES=": 142,
                "DEST:IO:APPEND_FULL_REPLIES=": 1, "DEST:PORTAL:APPEND_STATUS=": (1 << 64) - 17,
                "DEST:EXPORT:ENTRY=": None, "DEST:EXPORT:LENGTH=": None, "DEST:EXPORT:TRAILER=": None,
            }

            def check(code=33, **changes):
                output = stage.output(**{**evidence, **changes}).replace("dest-export-2:PASS", "dest-full:PASS")
                return fc.check_full(output, code, before, path, stage.REFERENCE)

            self.assertEqual(check()["DEST:IO:APPEND_FULL_REPLIES="], 1)
            with self.assertRaises(ValueError):
                check(35)
            for key, value in evidence.items():
                with self.subTest(key=key), self.assertRaises(ValueError):
                    check(**{key: 1 if value is None else value ^ 1})
            for offset in (0, LO, LO + dd.COPY, LO + dd.AREA, at - S, at, at + 43 * S, len(after) - 1):
                path.write_bytes(after[:offset] + bytes([after[offset] ^ 1]) + after[offset + 1:])
                with self.subTest(offset=offset), self.assertRaises(ValueError):
                    check()


class Verify(unittest.TestCase):
    def test_exact_summary_from_entry_two_without_volume_access(self):
        from test_volume_archive import encode
        stage = ExportSecond()
        stage.REFERENCE = encode([], [(2, b"Note", 0, 1, 0, 9, b"x" * 512)], generation=99)
        before = stage.image(2)
        evidence = {
            "DEST:HANDLES:SERVICE:BLOCK=": 65, "DEST:HANDLES:ESCAPE_PROBES=": 36,
            "DEST:HANDLES:PORTAL:COUNT=": 2, "DEST:HANDLES:PORTAL:VOLUME_SEND=": 0,
            "DEST:HANDLES:PORTAL:VOLUME_REPLY=": 0, "DEST:IO:PORTAL_VOLUME_SENDS=": 0,
            "DEST:PORTAL:VOLUME_REFUSALS=": 0, "DEST:IO:VOLUME_ACCESS_REPLIES=": 0,
            "DEST:IO:WRITES=": 0, "DEST:IO:FLUSHES=": 1, "DEST:IO:ORDER=": 15, "DEST:IO:ORDER2=": 0,
            "DEST:IO:DATA_SECTORS=": 0, "DEST:IO:DATA_FIRST=": None,
            "DEST:IO:PORTAL_LANE_SENDS=": 3, "DEST:IO:PORTAL_REPLIES=": 3,
            "DEST:IO:PORTAL_ACCESS_REPLIES=": 2, "DEST:DENIALS=": 2,
            "DEST:VERIFY:ENTRY=": 2, "DEST:VERIFY:GENERATION=": 99, "DEST:VERIFY:OBJECTS=": 1,
            "DEST:EXPORT:ENTRY=": None, "DEST:EXPORT:LENGTH=": None, "DEST:EXPORT:TRAILER=": None,
        }
        with tempfile.TemporaryDirectory() as tmp:
            image = Path(tmp) / "archive.img"
            image.write_bytes(before)

            def check(**changes):
                output = stage.output(**{**evidence, **changes}).replace("dest-export-2:PASS", "dest-verify:PASS")
                return fc.check_verify(output, 33, before, image)

            self.assertEqual(check()["DEST:VERIFY:ENTRY="], 2)
            for key, value in evidence.items():
                if value is not None:
                    with self.subTest(key=key), self.assertRaises(ValueError):
                        check(**{key: value ^ 1})
            image.write_bytes(before[:-1] + bytes([before[-1] ^ 1]))
            with self.assertRaises(ValueError):
                check()


class Restore(unittest.TestCase):
    """R5 must read entry 2 with no destination write, including a write of identical data."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.after = Path(tmp.name) / "archive.img"
        stage = ExportSecond()
        self.second = b"!" + stage.REFERENCE[1:]
        self.before = stage.image(2, self.second)
        self.after.write_bytes(self.before)
        # 1000 bytes in seven READs. One crosses sector 512, so eight sector reads after mount.
        self.output = stage.output(**{
            "DEST:HANDLES:SERVICE:BLOCK=": 65, "DEST:HANDLES:VOLUME:BLOCK=": 97,
            "DEST:IO:READS=": 96, "DEST:IO:WRITES=": 0, "DEST:IO:FLUSHES=": 1,
            "DEST:IO:DATA_SECTORS=": 0, "DEST:IO:DATA_FIRST=": None,
            "DEST:IO:ORDER=": 15, "DEST:IO:ORDER2=": 0, "DEST:DENIALS=": 1,
            "DEST:IO:PORTAL_ACCESS_REPLIES=": 1, "DEST:RESTORE:ENTRY=": 2,
            "DEST:RESTORE:RESTORED=": 4, "DEST:RESTORE:CONFLICTS=": 0,
            "DEST:EXPORT:ENTRY=": None, "DEST:EXPORT:LENGTH=": None, "DEST:EXPORT:TRAILER=": None,
        }).replace("dest-export-2:PASS", "dest-restore:PASS")

    def test_only_second_extent_and_exact_evidence(self):
        self.assertEqual(fc.check_restore(self.output, 33, self.before, self.after)[1], self.second)
        with self.assertRaisesRegex(ValueError, "raw exit"):
            fc.check_restore(self.output, 35, self.before, self.after)
        for line in self.output.splitlines():
            with self.subTest(line=line), self.assertRaisesRegex(ValueError, "duplicate evidence"):
                fc.check_restore(self.output + "\n" + line, 33, self.before, self.after)
        for key in ("IO:WRITES", "IO:READS", "DENIALS", "IO:PORTAL_ACCESS_REPLIES", "RESTORE:ENTRY",
                    "RESTORE:CONFLICTS", "HANDLES:SERVICE:BLOCK", "HANDLES:VOLUME:BLOCK", "NEXT_FREE"):
            wrong = self.output.replace(f"DEST:{key}=", f"DEST:{key}=9")
            with self.subTest(key=key), self.assertRaisesRegex(ValueError, key):
                fc.check_restore(wrong, 33, self.before, self.after)

    def test_n19_n20_require_both_counts_on_every_transfer(self):
        for key in VOLUME_PROBES:
            for value in (None, 2, 4):
                with self.subTest(key=key, count=value):
                    for stage in (Export(), ExportTail(), ExportSecond()):
                        self.assertTrue(stage.check(stage.output(**{key: value})), type(stage).__name__)
                    wrong = self.output.replace(f"{key}3", "" if value is None else f"{key}{value}")
                    with self.assertRaisesRegex(ValueError, key):
                        fc.check_restore(wrong, 33, self.before, self.after)

    def test_catalog_extents_and_canaries_unchanged(self):
        for index in (0, LO, LO + dd.AREA, LO + dd.AREA + 2 * S, -1):
            damaged = bytearray(self.before)
            damaged[index] ^= 1
            self.after.write_bytes(damaged)
            with self.subTest(index=index), self.assertRaisesRegex(ValueError, "changed destination"):
                fc.check_restore(self.output, 33, self.before, self.after)
        for invalid in (ExportSecond().image(1), formatted(), self.before[:-1]):
            self.after.write_bytes(invalid)
            with self.assertRaises(ValueError):
                fc.check_restore(self.output, 33, invalid, self.after)


class Badseal(unittest.TestCase):
    """dest-export-badseal: SEAL refused the altered upload, so the catalog is
    the formatted one although the upload's sectors were written."""
    REFERENCE = Export.REFERENCE

    def image(self, records=(), first_byte_flipped=True) -> bytes:
        copy = dd.encode_copy(fc.TEST_ID, 1 + len(records), 1 + len(records), dd.DATA_START + 2 * len(records),
                              fc.SCOPE_SECTORS, list(records))
        image = bytearray(blank())
        image[LO:LO + dd.COPY] = copy
        image[LO + dd.COPY:LO + 2 * dd.COPY] = copy
        upload = bytearray(self.REFERENCE)
        upload[0] ^= int(first_byte_flipped)
        image[LO + dd.AREA:LO + dd.AREA + len(upload)] = upload
        return bytes(image)

    def test_check_red_dest_export_badseal(self):
        import run_volume as rv
        red = rv.RED["dest-export-badseal"]
        out = "\n".join(red)
        disk = self.image()
        rv.check_red("dest-export-badseal", 35, False, out, blank(), disk, self.REFERENCE)
        for name, lines in {
            "extra panic": (*red, "KERNEL:PANIC"),
            "guest success": (*red, "M1:PASS"),
            "resource success": (*red, "VOLUME:RESOURCES:PASS"),
            "other success": (*red, "VOLUME:CASE:normal:PASS"),
            "wrong cut": (*red, "VOLUME:CUT:DATA"),
            "other failure": (*red, "VOLUME:FAIL:OTHER_REASON"),
            "contradictory count": (*red, "VOLUME:DEST:PORTAL_CORRUPT_REPLIES:00000000000000000002"),
            "duplicate": (*red, red[-1]),
            "wrong order": red[::-1],
            "missing evidence": red[:-1],
        }.items():
            with self.subTest(name=name), self.assertRaises(ValueError):
                rv.check_red("dest-export-badseal", 35, False, "\n".join(lines), blank(), disk, self.REFERENCE)

    def test_refused_seal_passes(self):
        self.assertEqual(fc.check_badseal(blank(), self.image(), self.REFERENCE), [])

    def test_a_recorded_entry_fails(self):
        record = {"id": 1, "first": dd.DATA_START, "length": len(self.REFERENCE),
                  "trailer": int.from_bytes(self.REFERENCE[-8:], "little"), "label": fc.EXPORT_LABEL.hex()}
        self.assertTrue(fc.check_badseal(blank(), self.image([record]), self.REFERENCE))

    def test_an_unaltered_upload_fails(self):
        self.assertIn("the refused entry's sectors do not hold the altered upload",
                      fc.check_badseal(blank(), self.image(first_byte_flipped=False), self.REFERENCE))

    def test_no_reference_fails(self):
        self.assertEqual(fc.check_badseal(blank(), self.image(), None),
                         ["no reference archive from the export stage"])


if __name__ == "__main__":
    unittest.main()
