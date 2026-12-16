"""The resilience gate must run and prove every M6c fault case (S07 coverage)."""
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from m6c_faults import FAULT_CASES
import test_storage_resilience as gate


class FaultCaseCoverage(unittest.TestCase):
    def test_every_fault_case_requires_an_unknown_outcome_and_recovery(self):
        self.assertEqual(set(gate.UNCERTAIN), set(FAULT_CASES))
        self.assertTrue(set(FAULT_CASES) <= set(gate.RECOVERABLE))
        self.assertNotIn("corrupt", gate.RECOVERABLE)


if __name__ == "__main__":
    unittest.main()
