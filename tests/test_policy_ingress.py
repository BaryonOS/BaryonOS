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


def record(name: bytes, value: int | bytes) -> bytes:
    data = value if isinstance(value, bytes) else struct.pack("<Q", value)
    header = struct.pack("<HBBIQ16sIII", 0x55AA, rpb.VAR_ADDED, 0, 7, 0, bytes(16), 0, len(name), len(data))
    return header + rpb.FLOOR_GUID + name + data


class PolicyIngressRunner(unittest.TestCase):
    def test_image_floor_and_policy_anchor_are_separate_variables(self):
        digest = bytes(range(32))
        anchor = (b"B03ANC01" + struct.pack("<H", 1) + bytes(6) + b"B03-QEMU-TEST01\0"
                  + struct.pack("<QQQ", 1, 2, 1) + digest + bytes(32))
        store = b"\xff" * 32 + record(rpb.FLOOR_NAME, 1) + b"\xff" * 8 + record(rpi.POLICY_ANCHOR_NAME, anchor)
        self.assertEqual(rpi.floors(store), (1, 2))
        self.assertEqual(rpi.anchor(store), (2, digest.hex()))
        self.assertEqual(rpi.floors(b"\xff" * 64), (None, None))
        with self.assertRaises(ValueError):
            rpi.anchor(record(rpi.POLICY_ANCHOR_NAME, 2))  # the old 8-byte version-only floor

    def test_fixture_lineage_and_bindings_are_declared(self):
        for name, (_, _, predecessor) in rpi.POLICIES.items():
            if predecessor:
                self.assertLess(list(rpi.POLICIES).index(predecessor), list(rpi.POLICIES).index(name))
        self.assertEqual(rpi.POLICIES["v2"][2], "v1")
        self.assertNotEqual(rpi.POLICIES["v2-broken"][2], "v1")
        for binding in rpi.BINDINGS:
            manifest, policy = binding.split("-", 1)
            self.assertIn(manifest, rpi.MANIFESTS)
            self.assertIn(policy, rpi.POLICIES)
        for name, case in rpi.CASES.items():
            with self.subTest(name):
                self.assertIn(case.get("start", "rotate-v2"), (*rpi.SEQUENCE, "template"))
                if case["boots"]:
                    self.assertIn(f"{case['slot']}-{case['policy']}", rpi.BINDINGS)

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
                else:
                    self.assertTrue(case["lines"][-1].startswith("BOOT:FAIL:"))
                    self.assertNotIn("BOOT:SIGNED:OK", rpb.expected_lines(case["lines"], False))


if __name__ == "__main__":
    unittest.main()
