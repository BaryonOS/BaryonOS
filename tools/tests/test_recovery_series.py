"""The recovery series records the points in order and picks the same moments again."""
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import recovery_series as series

CASE = {"case": "network-exit", "component": "network", "injection": "exit", "load": "idle",
        "runs": 1, "expected": "recovered", "limit_s": 5, "storage_check": False}


def points(*lines: str) -> series.Points:
    result = series.Points()
    for now, line in enumerate(lines, 1):
        result.line(line.encode() + b"\r\n", now)
    return result


class RecoverySeries(unittest.TestCase):
    def test_points_of_one_replacement(self):
        found = points("NET:STATUS:LEASES:1", "RECOVERY:T0:8", "WINDOW:FAULT_SLOT:8", "NET:STATUS:NIC:0",
                       "SERVICE:RESTART_SLOT:8", "NET:STATUS:NIC:1", "NET:STATUS:LEASES:0", "NET:STATUS:LEASES:1")
        self.assertEqual((found.outcome, found.times), ("recovered", {"T0": 2, "T1": 3, "T2": 5, "T3": 6, "T4": 8}))

    def test_an_old_lease_is_no_recovery(self):
        found = points("RECOVERY:T0:8", "NET:STATUS:NIC:1", "NET:STATUS:LEASES:1")
        self.assertEqual((found.outcome, found.times), (None, {"T0": 1}))

    def test_the_last_replacement_counts(self):
        found = points("RECOVERY:T0:8", "SERVICE:RESTART_SLOT:8", "NET:STATUS:NIC:1", "SERVICE:RESTART_SLOT:8",
                       "NET:STATUS:NIC:1", "NET:STATUS:LEASES:1")
        self.assertEqual((found.replacements, found.times["T3"]), (2, 5))

    def test_the_limit(self):
        self.assertEqual(points("RECOVERY:T0:8", "WINDOW:FAULT_SLOT:8", "SERVICE:LIMIT:8").outcome, "limited")

    def test_the_seed_fixes_the_moment(self):
        chosen = [series.fault(7, CASE, run) for run in range(1, 50)]
        self.assertEqual(chosen, [series.fault(7, CASE, run) for run in range(1, 50)])
        self.assertGreater(len(set(chosen)), 40)
        self.assertRegex(chosen[0], r"^8 0 \d{4} 1$")
        self.assertRegex(series.fault(7, CASE | {"injection": "exit-repeated"}, 1), r" 9$")

    def test_other_cases_are_refused(self):
        series.check_cases({"cases": [CASE]})
        for change in ({"component": "display"}, {"injection": "hang"}, {"load": "full"},
                       {"storage_check": True}, {"expected": "limited"}):
            with self.assertRaises(ValueError):
                series.check_cases({"cases": [CASE | change]})


if __name__ == "__main__":
    unittest.main()
