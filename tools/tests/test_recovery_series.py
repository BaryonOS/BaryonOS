"""The recovery series records the points in order and picks the same moments again."""
import os
from pathlib import Path
import sys
import unittest
from unittest import mock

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

    def test_the_display_needs_the_screen(self):
        found = series.Points("display")
        for now, line in enumerate((b"WINDOW:INITMASK:31", b"RECOVERY:T0:4", b"WINDOW:FAULT_SLOT:4",
                                    b"WINDOW:PRESENTATION_RETIRED:1", b"WINDOW:RESTART_GENERATION:2",
                                    b"WINDOW:INITMASK:31", b"NET:STATUS:NIC:1", b"NET:STATUS:LEASES:1"), 1):
            found.line(line + b"\n", now)
        self.assertEqual((found.ready, found.outcome, found.times), (True, None, {"T0": 2, "T1": 3, "T2": 4, "T3": 5}))
        self.assertRegex(series.fault(7, CASE | {"component": "display"}, 1), r"^4 0 ")

    def test_the_screen_thread_ends_with_its_run(self):
        # No process is asked: the run tells the thread that it is over.
        screen = series.Screen(None, None, series.Points("display"), 0)
        screen.stopped.set()
        with self.assertRaises(InterruptedError):
            screen.until(lambda: False, 0)
        with mock.patch.object(series.net.LinkControl, "_connect", return_value=(mock.Mock(), os.dup(0))):
            screen.run()
        self.assertIsNone(screen.cause)

    def test_pictures_are_compared_by_pixel(self):
        one = b"P6\n100 20\n255\n" + bytes(6000)
        for pixels, expected in ((0, True), (2, True), (3, False)):
            self.assertIs(series.same(one, one[:-3 * pixels or None] + b"\1\0\0" * pixels), expected)
        self.assertFalse(series.same(one, one + b"\0"))

    def test_the_limit(self):
        self.assertEqual(points("RECOVERY:T0:8", "WINDOW:FAULT_SLOT:8", "SERVICE:LIMIT:8").outcome, "limited")

    def test_a_hang_is_detected_by_its_record(self):
        found = points("RECOVERY:T0:8", "SERVICE:SILENT:4", "SERVICE:SILENT:8")
        self.assertEqual((found.outcome, found.times), (None, {"T0": 1, "T1": 3}))

    def test_any_report_in_a_quiet_run_is_a_false_one(self):
        for line, times in ((b"NET:STATUS:NIC:1", {"T0": 1}), (b"SERVICE:SILENT:2", {"T0": 1, "T1": 2}),
                            (b"SERVICE:RESTART_SLOT:8", {"T0": 1, "T1": 2})):
            found = series.Points("system")
            found.line(b"WINDOW:INITMASK:31\n", 1)
            found.line(line + b"\n", 2)
            self.assertEqual(found.times, times)

    def test_the_load_starts_before_the_fault(self):
        self.assertLess(series.LOAD_TICK, series.TICKS[0])
        self.assertRegex(series.fault(7, CASE | {"load": "processor"}, 1), r"^7 2 900 1;8 0 \d{4} 1$")
        quiet = CASE | {"component": "system", "injection": "none", "expected": "undisturbed"}
        self.assertEqual((series.fault(7, quiet, 1), series.fault(7, quiet | {"load": "processor"}, 1)), ("", "7 2 900 1"))
        series.check_cases({"cases": [quiet]})

    def test_the_seed_fixes_the_moment(self):
        chosen = [series.fault(7, CASE, run) for run in range(1, 50)]
        self.assertEqual(chosen, [series.fault(7, CASE, run) for run in range(1, 50)])
        self.assertGreater(len(set(chosen)), 40)
        self.assertRegex(chosen[0], r"^8 0 \d{4} 1$")
        self.assertRegex(series.fault(7, CASE | {"injection": "exit-repeated"}, 1), r" 9$")

    def test_other_cases_are_refused(self):
        series.check_cases({"cases": [CASE]})
        for change in ({"component": "volume"}, {"component": "display", "injection": "exit-repeated"}, {"injection": "hang-repeated"},
                       {"injection": "none"}, {"component": "system"}, {"load": "full"},
                       {"storage_check": True}, {"expected": "limited"}):
            with self.assertRaises(ValueError):
                series.check_cases({"cases": [CASE | change]})


if __name__ == "__main__":
    unittest.main()
