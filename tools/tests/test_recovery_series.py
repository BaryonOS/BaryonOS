"""The recovery series records the points in order and picks the same moments again."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import recovery_series as series

CASE = {"case": "network-exit", "component": "network", "injection": "exit", "load": "idle",
        "runs": 1, "expected": "recovered", "limit_s": 5, "storage_check": False}


POPEN = subprocess.Popen


def start(component: str, script: str, after=lambda process: None):
    """One run in which a Python child stands for the virtual machine."""
    case = CASE | {"component": component}
    if component == "system":
        case |= {"injection": "none", "expected": "undisturbed"}
    with tempfile.TemporaryDirectory() as name:
        root = Path(name)
        base, logs = root / "base", root / "logs"
        for directory in (root / "run", base / "esp", logs):
            directory.mkdir(parents=True)
        for rom in ("OVMF_CODE.fd", "bios-256k.bin", "VGA.rom"):
            (base / rom).touch()

        def child(command, **options):
            process = POPEN([sys.executable, "-c", script], **options)
            after(process)
            return process

        command = ["qemu", "file:serial.txt", "-fw_cfg", "name=opt/baryonos/fault,string="]
        with mock.patch.object(series, "BUILD", root), \
                mock.patch.object(series.net, "firmware", return_value=(None, base / "VGA.rom")), \
                mock.patch.object(series.net, "environment", return_value=None), \
                mock.patch.object(series.volume_disk, "create_image"), \
                mock.patch.object(series.volume_disk, "scope_for"), \
                mock.patch.object(series.subprocess, "Popen", child):
            return series.start(case, 1, 7, {"directory": base, "command": command, "fault": 3, "feature": None},
                                [min(os.sched_getaffinity(0))], logs)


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
                                    b"NET:STATUS:NIC:1", b"WINDOW:INITMASK:31", b"NET:STATUS:LEASES:1"), 1):
            found.line(line + b"\n", now)
        # T3 is the ready report of the replacement, not the line that says it was built.
        self.assertEqual((found.ready, found.outcome, found.times), (True, None, {"T0": 2, "T1": 3, "T2": 4, "T3": 7}))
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

    def test_a_machine_that_already_ended_is_still_recorded(self):
        # Exited but not collected: its resource numbers are still there.
        ended = lambda process: os.waitid(os.P_PID, process.pid, os.WEXITED | os.WNOWAIT)
        # Collected by someone else, as the QMP client does: they are lost.
        for after in (ended, lambda process: process.wait()):
            found = start("network", "print('NET:STATUS:NIC:1')", after)
            self.assertEqual((found["outcome"], found["cause"]), ("stopped", "ended"))
            self.assertTrue(0 <= found["foreign_load"] <= 1)

    def test_the_screen_may_talk_until_the_run_ends(self):
        left = []

        def refuse(directory, process, deadline):
            left.append(deadline - time.monotonic())
            raise RuntimeError

        with mock.patch.object(series.net.LinkControl, "_connect", side_effect=refuse):
            found = start("display", "import time; time.sleep(30)")
        self.assertEqual(found["cause"], "screen-runtimeerror")
        self.assertGreater(left[0], series.START_S + series.RECOVERY_S)

    def test_a_report_before_the_ready_line_fails_a_quiet_run(self):
        script = "import time; print('WINDOW:FAULT_SLOT:2\\nWINDOW:INITMASK:31', flush=True); time.sleep(30)"
        with mock.patch.object(series, "QUIET_S", 0.2):
            found = start("system", script)
        self.assertEqual((found["outcome"], found["cause"], found["times"]), ("stopped", "early-report", {}))

    def test_the_kept_picture_is_a_fresh_one(self):
        for answers, expected in ((True, b"fresh"), (False, None)):
            with tempfile.TemporaryDirectory() as name:
                picture = Path(name) / "screen.ppm"
                picture.write_bytes(b"old")

                def command(*_):
                    if not answers:
                        raise OSError
                    picture.write_bytes(b"fresh")

                screen = series.Screen(Path(name), None, series.Points("display"), 0)
                screen.measure = mock.Mock(side_effect=TimeoutError)
                with mock.patch.object(series.net.LinkControl, "_connect",
                                       return_value=(mock.Mock(command=command), os.dup(0))):
                    screen.run()
                self.assertEqual(picture.read_bytes() if picture.exists() else None, expected)
                self.assertEqual(screen.cause, "screen-timeouterror")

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

    def test_another_process_can_be_the_load(self):
        looped = CASE | {"load": "loop-3"}
        series.check_cases({"cases": [looped]})
        self.assertRegex(series.fault(7, looped, 1), r"^3 2 900 1;8 0 \d{4} 1$")
        for change in ({"load": "loop-8"}, {"component": "display", "load": "loop-4"}):
            with self.assertRaisesRegex(ValueError, "loops the slot"):
                series.check_cases({"cases": [CASE | change]})
        with self.assertRaises(ValueError):
            series.check_cases({"cases": [CASE | {"load": "loop-10"}]})
        with mock.patch.dict(series.LOADS, {"idle": ["0 2 900 1"] * 4}), self.assertRaisesRegex(ValueError, "plans"):
            series.check_cases({"cases": [CASE]})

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
