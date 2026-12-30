"""Host-only tests for the B03 P1 product-boot runner. Synthetic transcripts and
variable stores are never emulator evidence; they pin that the verdict rejects
what it must and that the floor-record parser reads the edk2 layout."""
from __future__ import annotations
import struct
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import run_product_boot as rpb  # noqa: E402


def record(state: int, value: int, guid: bytes = rpb.FLOOR_GUID) -> bytes:
    data = struct.pack("<Q", value)
    header = struct.pack("<HBBIQ16sIII", 0x55AA, state, 0, 7, 0, bytes(16), 0, len(rpb.FLOOR_NAME), len(data))
    return header + guid + rpb.FLOOR_NAME + data


class FloorRecords(unittest.TestCase):
    def test_live_record_and_deleted_history(self):
        store = b"\xff" * 64 + record(0x3C, 0) + b"\xff" * 8 + record(rpb.VAR_ADDED, 1)
        self.assertEqual([state for state, _, _ in rpb.floor_records(store)], [0x3C, rpb.VAR_ADDED])
        self.assertEqual(rpb.live_floor(store), 1)

    def test_other_guid_and_absent_floor(self):
        self.assertEqual(rpb.floor_records(b"\xff" * 64 + record(rpb.VAR_ADDED, 1, bytes(16))), [])
        self.assertIsNone(rpb.live_floor(b"\xff" * 256))

    def test_two_live_records_are_refused(self):
        with self.assertRaises(ValueError):
            rpb.live_floor(b"\xff" * 64 + record(rpb.VAR_ADDED, 1) + record(rpb.VAR_ADDED, 2))


class Verdict(unittest.TestCase):
    def test_every_case_passes_only_its_exact_transcript(self):
        for name, case in rpb.CASES.items():
            with self.subTest(name):
                lines = rpb.expected_lines(case["lines"], case["boots"])
                good = "\n".join(["noise", *lines, ""])
                rc = 33 if case["boots"] else 35
                self.assertEqual(rpb.evaluate(case["lines"], case["boots"], good, rc, False), lines)
                for bad_rc, timed_out in ((33 if rc == 35 else 35, False), (rc, True)):
                    with self.assertRaises(ValueError):
                        rpb.evaluate(case["lines"], case["boots"], good, bad_rc, timed_out)
                with self.assertRaises(ValueError):
                    rpb.evaluate(case["lines"], case["boots"], good + "KERNEL:ENTRY\n", rc, False)

    def test_a_stop_shows_its_reason_and_a_start_shows_nothing(self):
        for name, case in rpb.CASES.items():
            with self.subTest(name):
                reasons = [line[10:] for line in case["lines"] if line.startswith("BOOT:FAIL:")]
                text = "" if case["boots"] else f"Baryon OS did not start.\r\n\r\nReason: {rpb.CODES[reasons[-1]]} ({reasons[-1]})\r\n"
                rpb.screen(case["lines"], case["boots"], text)
                for bad in ("Baryon OS did not start.\n" + text, text + "Reason: OTHER\n"):
                    with self.assertRaises(ValueError):
                        rpb.screen(case["lines"], case["boots"], bad)
        rpb.screen(["BOOT:FAIL:TPM_UNENROLLED", "BOOT:FAIL:UEFI_FLOOR_MISSING"], False,
                   "Baryon OS did not start.\r\nReason: L5 (TPM_UNENROLLED)\r\n")
        for length in (60, 61):
            text = f"Baryon OS did not start.\r\n{'x' * length}\r\nReason: L7 (NO_STORE)\r\n"
            with self.assertRaises(ValueError) if length > 60 else self.subTest(length):
                rpb.screen(["BOOT:FAIL:NO_STORE"], False, text)

    def test_halts_never_reach_the_kernel_and_only_v1_or_recovery_boots(self):
        for name, case in rpb.CASES.items():
            with self.subTest(name):
                lines = rpb.expected_lines(case["lines"], case["boots"])
                self.assertEqual("KERNEL:ENTRY" in lines, case["boots"])
                self.assertNotIn("BOOT:SLOT:B:VERSION:2", lines)
                if case["boots"]:
                    recovery = [line for line in lines if line.startswith("BOOT:MODE:RECOVERY:")]
                    self.assertEqual(len(recovery) + lines.count("BOOT:SLOT:A:VERSION:1"), 1)


if __name__ == "__main__":
    unittest.main()
