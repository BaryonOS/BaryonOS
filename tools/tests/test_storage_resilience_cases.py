"""Drift guard: the resilience gate's case lists must name every M6c fault case (S07 coverage).

The gate itself boots each case in QEMU in storage-resilience.yml. This host test fails when the
gate's lists and m6c_faults drift apart in either direction, or when 'corrupt' becomes recoverable.
"""
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from m6c_faults import FAULT_CASES
import test_storage_resilience as gate


class FaultCaseCoverage(unittest.TestCase):
    def test_every_fault_case_requires_an_unknown_outcome_and_recovery(self):
        self.assertEqual(set(gate.UNCERTAIN), set(FAULT_CASES))
        self.assertLessEqual(set(FAULT_CASES), set(gate.RECOVERABLE))
        self.assertNotIn("corrupt", gate.RECOVERABLE)


if __name__ == "__main__":
    unittest.main()
