"""Expose synthetic AHCI host checks to existing M6 unittest discovery.

No emulator, hardware or guest execution is performed by these tests.
"""
import importlib.util
from pathlib import Path
import sys
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
from build import M6A_CASES
from test_m6 import ahci_guest_complete


class CompositeEvidence(unittest.TestCase):
    def receipt(self):
        # Explicitly synthetic host evidence, never guest-produced logs.
        return {"passed": True, "cases": [
            {"passed": True, "preexisting": preexisting, "raw_qemu_exit": raw,
             "timed_out": False, "disk_oracle_passed": True,
             "fresh_hba_created": not preexisting, "source_sha256": "synthetic-frozen",
             "source_unchanged": True}
            for preexisting, raw in ((False, 33), (True, 35))]}

    def test_exact_positive_and_refusal_pair_is_required(self):
        report = self.receipt()
        self.assertTrue(ahci_guest_complete(report, "synthetic-frozen"))
        for cases in ([], report["cases"][:1], report["cases"] * 2,
                      list(reversed(report["cases"])), [report["cases"][0]] * 2):
            with self.subTest(cases=cases):
                self.assertFalse(ahci_guest_complete({"passed": True, "cases": cases}, "synthetic-frozen"))
        report["passed"] = False
        self.assertFalse(ahci_guest_complete(report, "synthetic-frozen"))
        self.assertFalse(ahci_guest_complete(None, "synthetic-frozen"))

    def test_each_case_needs_all_evidence_and_matching_source(self):
        for index in (0, 1):
            for key in self.receipt()["cases"][index]:
                report = self.receipt()
                del report["cases"][index][key]
                with self.subTest(case=index, missing=key):
                    self.assertFalse(ahci_guest_complete(report, "synthetic-frozen"))
            for key, value in (("passed", False), ("disk_oracle_passed", False),
                               ("timed_out", True), ("source_unchanged", False),
                               ("source_sha256", "other-source"), ("raw_qemu_exit", 0),
                               ("preexisting", int(bool(index))),
                               ("fresh_hba_created", bool(index))):
                report = self.receipt()
                report["cases"][index][key] = value
                with self.subTest(case=index, wrong=key):
                    self.assertFalse(ahci_guest_complete(report, "synthetic-frozen"))


class ExistingM6Coverage(unittest.TestCase):
    def test_existing_case_prefix_and_uniqueness_are_preserved(self):
        # Independent pre-AHCI baseline: test_m6 uses this 17-case prefix.
        required = ("service-errors", "device-rights", "full", "write-error", "flush-error",
                    "write-timeout", "flush-timeout", "reset-timeout", "no-flush", "readonly",
                    "bad-descriptor", "used-write", "used-flush", "torn-tail", "corrupt-all",
                    "stale-generation", "no-device")
        self.assertEqual(M6A_CASES[:17], required)
        self.assertEqual(len(M6A_CASES), len(set(M6A_CASES)))

    def test_opt_in_ahci_case_does_not_replace_legacy_gate_coverage(self):
        self.assertNotIn("ahci-guest", M6A_CASES[:17])
        self.assertIn("ahci-guest", M6A_CASES[17:])


def load_tests(loader, tests, pattern):
    path = ROOT / "experiments/hardware/ahci-guest-probe/test_run.py"
    spec = importlib.util.spec_from_file_location("m6_ahci_guest_host_tests", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    tests.addTests(loader.loadTestsFromModule(module))
    return tests


if __name__ == "__main__":
    unittest.main()
