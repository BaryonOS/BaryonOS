"""Host tests of the S09 R5 dest-format pass rule: one good run and each
killing mutation of S09-R5-DEST-FORMAT.md section 7 must fail it."""
from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import destination_disk as dd  # noqa: E402
import dest_format_check as fc  # noqa: E402

S = dd.SECTOR
LO = fc.SCOPE_FIRST * S
GOOD_OUTPUT = "\n".join(["boot", "DEST:ID:TEST-ONLY", "DEST:CATALOG:SEQ=1", "DEST:ENTRIES=0",
                         "DEST:NEXT_FREE=16", "DEST:DENIALS=0", "DEST:CASE:dest-format:PASS"])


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


if __name__ == "__main__":
    unittest.main()
