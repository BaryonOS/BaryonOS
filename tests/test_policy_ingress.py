"""Host-only tests for the B04 policy-ingress runner. Synthetic bytes are never
emulator evidence; they pin that the two floor variables are told apart and
that each envelope mutation changes what it claims to change."""
from __future__ import annotations
import struct
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import run_policy_ingress as rpi  # noqa: E402
import run_product_boot as rpb  # noqa: E402


def record(name: bytes, value: int) -> bytes:
    data = struct.pack("<Q", value)
    header = struct.pack("<HBBIQ16sIII", 0x55AA, rpb.VAR_ADDED, 0, 7, 0, bytes(16), 0, len(name), len(data))
    return header + rpb.FLOOR_GUID + name + data


class PolicyIngressRunner(unittest.TestCase):
    def test_image_and_policy_floors_are_separate_variables(self):
        store = b"\xff" * 32 + record(rpb.FLOOR_NAME, 1) + b"\xff" * 8 + record(rpi.POLICY_FLOOR_NAME, 2)
        self.assertEqual(rpi.floors(store), (1, 2))
        self.assertEqual(rpi.floors(b"\xff" * 64), (None, None))

    def test_mutations(self):
        envelope = bytes(range(256)) * 40
        self.assertEqual(rpi.mutate(envelope, None), envelope)
        flipped = rpi.mutate(envelope, "flip")
        self.assertEqual([i for i in range(len(envelope)) if flipped[i] != envelope[i]], [60])
        unsigned = rpi.mutate(envelope, "zero-signatures")
        self.assertEqual(unsigned[:-rpi.SIGNATURES], envelope[:-rpi.SIGNATURES])
        self.assertEqual(unsigned[-rpi.SIGNATURES:], bytes(rpi.SIGNATURES))
        self.assertEqual(rpi.mutate(envelope, "append"), envelope + b"\0")
        with self.assertRaises(ValueError):
            rpi.mutate(envelope, "other")

    def test_every_refusal_ends_in_a_loader_failure_without_handover(self):
        for name, case in rpi.CASES.items():
            with self.subTest(name):
                if case["boots"]:
                    self.assertIn(name, rpi.SEQUENCE)
                    continue
                lines = case["lines"]
                self.assertTrue(lines[-1].startswith("BOOT:FAIL:"))
                self.assertEqual([line for line in lines if line.startswith("BOOT:FAIL:")], [lines[-1]])
                expected = rpb.expected_lines(lines, False)
                self.assertNotIn("BOOT:SIGNED:OK", expected)
                self.assertFalse([line for line in expected if line.startswith("M1:")], expected)

    def test_refusals_are_judged_on_the_exact_observed_output(self):
        case = rpi.CASES["revoked"]
        good = "\n".join(rpb.expected_lines(case["lines"], False)) + "\n"
        self.assertEqual(rpb.evaluate(case["lines"], False, good, 35, False), list(case["lines"]))
        for bad, rc in ((good + "BOOT:SIGNED:OK\n", 35), (good.replace("KEY_REVOKED", "SIGNATURE"), 35), (good, 33)):
            with self.subTest(bad=bad[-40:], rc=rc), self.assertRaises(ValueError):
                rpb.evaluate(case["lines"], False, bad, rc, False)

    def test_a_refused_revocation_still_raises_the_policy_floor_and_blocks_replay(self):
        first, replay = rpi.CASES["revoked-first"], rpi.CASES["replay-v1"]
        self.assertIn("BOOT:POLICY:FLOOR_RAISED:2", first["lines"])
        self.assertEqual(first["after"], (1, 2))
        self.assertEqual(replay["start"], "revoked-first")
        self.assertIn("revoked-first", rpi.CHAINED)
        self.assertEqual(replay["lines"][-1], "BOOT:FAIL:POLICY_ROLLBACK")
        names = list(rpi.CASES)
        self.assertLess(names.index("revoked-first"), names.index("replay-v1"))


if __name__ == "__main__":
    unittest.main()
