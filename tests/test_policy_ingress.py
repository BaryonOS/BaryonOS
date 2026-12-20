"""Host-only tests for the B04 policy-ingress runner. Synthetic bytes are never
emulator evidence; they pin that the two floor variables are told apart and
that each envelope mutation changes what it claims to change."""
from __future__ import annotations
import io
import json
import struct
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import run_policy_ingress as rpi  # noqa: E402
import run_product_boot as rpb  # noqa: E402


def record(name: bytes, value: int | bytes) -> bytes:
    data = value if isinstance(value, bytes) else struct.pack("<Q", value)
    header = struct.pack("<HBBIQ16sIII", 0x55AA, rpb.VAR_ADDED, 0, 3, 0, bytes(16), 0, len(name), len(data))
    return header + rpb.FLOOR_GUID + name + data


def anchor_bytes(version: int, digest: bytes) -> bytes:
    return (b"B03ANC01" + struct.pack("<H", 1) + bytes(6) + b"B03-QEMU-TEST01\0"
            + struct.pack("<QQQ", 1, version, 1) + digest + bytes(32))


class PolicyIngressRunner(unittest.TestCase):
    def test_nested_boot_reports_keep_launch_and_diagnostic_paths_private(self):
        # A failed run still writes a report. No guest acceptance is simulated.
        with tempfile.TemporaryDirectory(dir=ROOT) as temp:
            out = Path(temp)
            (out / "esp").mkdir()
            (out / "esp-product").mkdir()
            code = out / "code.fd"
            code.write_bytes(b"fixture")
            executable = str(out / "bin" / "qemu-system-x86_64")

            def pack(path):
                Path(path).write_bytes(b"store")

            for runner, name in ((rpb, "absent"), (rpi, "missing")):
                console = io.StringIO()
                with self.subTest(case=name), redirect_stdout(console), \
                        patch.object(runner, "OUT", out), patch.object(runner, "firmware", return_value=(code,)), \
                        patch.object(rpb, "pack", side_effect=lambda env, path, *_: pack(path)), \
                        patch.object(rpi.ru, "update_tool", side_effect=lambda *args: pack(args[3])), \
                        patch.object(rpi.ru, "execute", return_value=(1, "raw", "", False, None, False)) as launch, \
                        patch.object(rpb, "evaluate", side_effect=ValueError(f"unreadable {code}")):
                    if runner is rpb:
                        rpb.run_case(name, {}, executable, code, b"", "fixture")
                    else:
                        rpi.run_case(name, {}, executable, b"", "fixture")
                    report = json.loads((out / f"{name}.json").read_text())
                    self.assertFalse(report["passed"])
                    self.assertIn("unreadable", report["error"])
                    self.assertEqual(launch.call_args.args[0][0], executable)
                    self.assertEqual(report["command"], [Path(executable).name, *launch.call_args.args[0][1:]])
                    self.assertEqual((ROOT / report["run_directory"] / "serial.txt").read_text(), "raw")
                    self.assertNotIn(str(ROOT), json.dumps(report) + console.getvalue())

    def test_image_floor_and_policy_anchor_are_separate_variables(self):
        digest = bytes(range(32))
        anchor = anchor_bytes(2, digest)
        store = b"\xff" * 32 + record(rpb.FLOOR_NAME, 1) + b"\xff" * 8 + record(rpi.POLICY_ANCHOR_NAME, anchor)
        self.assertEqual(rpi.floors(store), (1, 2))
        self.assertEqual(rpi.anchor(store), (2, digest.hex()))
        self.assertEqual(rpi.floors(b"\xff" * 64), (None, None))
        with self.assertRaises(ValueError):
            rpi.anchor(record(rpi.POLICY_ANCHOR_NAME, 2))  # the old 8-byte version-only floor

    def test_runtime_access_marks_only_the_live_record(self):
        deleted = bytearray(record(rpb.FLOOR_NAME, 9))
        deleted[2] = 0x3C  # a deleted record of the same name stays untouched
        store = b"\xff" * 16 + bytes(deleted) + record(rpb.FLOOR_NAME, 1) + record(rpi.POLICY_ANCHOR_NAME, anchor_bytes(2, bytes(range(32))))
        changed = rpi.with_runtime_access(store, rpb.FLOOR_NAME)
        self.assertEqual([a for _, a, _ in rpb.floor_records(changed)], [3, 7])
        self.assertEqual(rpb.floor_records(changed, rpi.POLICY_ANCHOR_NAME),
                         rpb.floor_records(store, rpi.POLICY_ANCHOR_NAME))
        self.assertEqual(rpi.floors(changed), rpi.floors(store))
        with self.assertRaises(ValueError):
            rpi.with_runtime_access(b"\xff" * 64, rpb.FLOOR_NAME)

    def test_fixture_lineage_and_bindings_are_declared(self):
        for name, (_, _, predecessor) in rpi.POLICIES.items():
            if predecessor:
                self.assertLess(list(rpi.POLICIES).index(predecessor), list(rpi.POLICIES).index(name))
        self.assertEqual(rpi.POLICIES["v2"][2], "v1")
        self.assertNotEqual(rpi.POLICIES["v2-broken"][2], "v1")
        # restore-revoked: v3 names v2 and lists v2's revoked TEST pair as active.
        self.assertEqual(rpi.POLICIES["v3-restore"][2], "v2")
        self.assertIn("TEST:revoked", rpi.POLICIES["v2"][0].split(","))
        self.assertIn("TEST", rpi.POLICIES["v3-restore"][0].split(","))
        self.assertEqual(rpi.CASES["restore-revoked"]["lines"][-2:],
                         ("BOOT:POLICY:LINEAGE:REVOCATION", "BOOT:FAIL:POLICY_LINEAGE"))
        self.assertNotIn("prev", rpi.CASES["prev-missing"])
        self.assertEqual(rpi.CASES["prev-oversized"]["prev_mutate"], "exceed-buffer")
        self.assertIn("BOOT:POLICY:LINEAGE:READ", rpi.CASES["prev-oversized"]["lines"])
        self.assertIn("BOOT:SLOT:A:REJECTED:BINDING:FORMAT", rpi.CASES["bind-oversized"]["lines"])
        for name, case in rpi.CASES.items():
            # every host change names a known mutation (mutate raises otherwise)
            for key in ("mutate", "prev_mutate", "binding_mutate"):
                rpi.mutate(b"\0" * 4096, case.get(key))
        for binding in rpi.BINDINGS:
            manifest, policy = binding.split("-", 1)
            self.assertIn(manifest, rpi.MANIFESTS)
            self.assertIn(policy, rpi.POLICIES)
        for name, case in rpi.CASES.items():
            with self.subTest(name):
                self.assertIn(case.get("start", "rotate-v2"), (*rpi.SEQUENCE, *rpi.CHAINED, "template"))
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
        exceeded = rpi.mutate(envelope, "exceed-buffer")
        self.assertEqual((len(exceeded), exceeded[:len(envelope)]), (rpi.MAX_FILE_SIZE + 1, envelope))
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
