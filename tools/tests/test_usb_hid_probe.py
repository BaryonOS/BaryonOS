"""Negative oracles and process-lifetime checks for the native USB fixture."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run
import run_usb_hid as probe


def transcript(case="reports"):
    table = "ACPI:UNAVAILABLE:NO_DMAR" if case.startswith("amd-") else "ACPI:DISCOVERY:MCFG_DMAR\nIOMMU:INTERRUPTS:CLOSED"
    return "\n".join((*probe.BOOT, table, *probe.lines_of(case))) + "\n"


class OracleTests(unittest.TestCase):
    def reject(self, output, case="reports", code=33, timed_out=False):
        with self.assertRaises(ValueError):
            probe.evaluate(case, output, code, timed_out)

    def test_every_case_accepts_only_its_own_evidence(self):
        for case in probe.CASES:
            with self.subTest(case=case):
                self.assertEqual(probe.evaluate(case, transcript(case), 33, False)["markers"],
                                 list(probe.lines_of(case)))
        self.reject(transcript("replug"))
        self.reject(transcript("reports"), case="hub")

    def test_input_lines_are_the_four_bytes_of_the_call(self):
        self.assertEqual([probe.record(1, 4, 1), probe.record(2, 0, 1), probe.record(3, 7, -3), probe.record(4)],
                         ["USB:INPUT:0000000001040100", "USB:INPUT:0000000002000100",
                          "USB:INPUT:000000000307fd00", "USB:INPUT:0000000004000000"])

    def test_a_missing_repeated_reordered_or_unknown_line_rejects(self):
        for case in probe.CASES:
            lines = transcript(case).splitlines()
            for at, line in enumerate(lines):
                if line.startswith("ACPI:"):
                    continue
                with self.subTest(case=case, at=at, line=line):
                    self.reject("\n".join(lines[:at] + lines[at + 1:]) + "\n", case)
                    self.reject("\n".join(lines[:at] + [line] + lines[at:]) + "\n", case)
                    other = at + 1
                    if line.startswith(("USB:", "XHCI:")) and other < len(lines) and lines[other] != line:
                        self.reject("\n".join(lines[:at] + [lines[other], line] + lines[other + 1:]) + "\n", case)
            self.reject(transcript(case) + "USB:UNKNOWN\n", case)
            self.reject(transcript(case) + "XHCI:UNKNOWN\n", case)

    def test_the_table_of_the_other_iommu_rejects(self):
        self.reject(transcript().replace("ACPI:DISCOVERY:MCFG_DMAR", "ACPI:UNAVAILABLE:NO_DMAR"))
        self.reject(transcript("amd-reports").replace("ACPI:UNAVAILABLE:NO_DMAR", "ACPI:DISCOVERY:MCFG_DMAR"),
                    "amd-reports")

    def test_open_interrupts_reject(self):
        self.reject(transcript().replace("INTERRUPTS:CLOSED", "INTERRUPTS:OPEN:HARDWARE"))

    def test_failure_timeout_and_wrong_exit_reject(self):
        self.reject(transcript() + "PANIC\n")
        self.reject(transcript() + "M3:FAIL\n")
        self.reject(transcript(), timed_out=True)
        for code in (0, 35, None):
            self.reject(transcript(), code=code)

    def test_cases_and_storage_path_are_closed(self):
        for call in (probe.lines_of, lambda case: probe.evaluate(case, "", 33, False)):
            with self.assertRaises(ValueError):
                call("physical")
        with self.assertRaises(ValueError):
            probe.devices("refuse-storage", "disk.img,readonly=on")

    def test_device_arguments(self):
        self.assertEqual(probe.devices("reports", "x"),
                         ["-device", "usb-kbd,id=keyboard,bus=xhci.0,port=1,usb_version=1",
                          "-device", "usb-mouse,id=mouse,bus=xhci.0,port=2,usb_version=1"])
        self.assertEqual(probe.devices("refuse-storage", "x.img")[:4],
                         ["-drive", "if=none,id=refused-disk,format=raw,file=x.img",
                          "-device", "usb-storage,id=refused,bus=xhci.0,port=1,drive=refused-disk"])


class Guest:
    """A guest that answers each step of the case; `change` may alter what it shows for a step."""

    def __init__(self, case, path, change=lambda step, lines: lines, fail_at=None, stay=False):
        self.case, self.steps, self.path, self.change = case, probe.CASES[case][1], path, change
        self.fail_at, self.stay = fail_at, stay
        self.returncode, self.reaped, self.closed, self.trace = None, False, False, []

    def start(self, *_args, **_kwargs):
        self.show(probe.start_of(self.case))
        self.answer(0)
        return self

    def show(self, lines):
        with self.path.open("ab") as stream:
            stream.write("".join(line + "\n" for line in lines if line).encode())

    def answer(self, step):
        self.show(self.change(step, self.steps[step][2]))
        if step == len(self.steps) - 1 and not self.stay:
            self.show(probe.END)
            self.returncode = 33

    # The QMP side.
    def command(self, name, arguments=None):
        self.trace.append((name, arguments))
        if len(self.trace) == self.fail_at:
            raise RuntimeError("QMP command failed: GenericError")
        self.answer(len(self.trace))

    def close(self):
        self.closed = True

    # The process side.
    def poll(self):
        return self.returncode

    def kill(self):
        self.returncode = -9

    def wait(self, timeout=None):
        if self.returncode is None:
            raise subprocess.TimeoutExpired("fixture", timeout)
        self.reaped = True
        return self.returncode


class LifecycleTests(unittest.TestCase):
    def run_guest(self, case, timeout=5, **options):
        with tempfile.TemporaryDirectory() as directory:
            guest = Guest(case, Path(directory) / "usb-stdout.bin", **options)
            with patch.object(probe.subprocess, "Popen", guest.start), \
                    patch.object(probe, "QmpPipe", lambda _process, _deadline: guest), \
                    patch.object(probe.time, "sleep"):
                result = probe.controlled_guest(["qemu", "-serial", "stdio"], cwd=directory, env={},
                                                timeout=timeout, run_dir=directory, case=case)
        self.assertTrue(guest.closed and guest.reaped)
        return guest, result

    def test_every_case_sends_its_steps_in_order_and_ends_by_itself(self):
        for case, (_devices, steps) in probe.CASES.items():
            with self.subTest(case=case):
                guest, result = self.run_guest(case)
                self.assertEqual(guest.trace, [step[:2] for step in steps if step[0] is not None])
                self.assertEqual((result["returncode"], result["timed_out"], result["error"]), (33, False, None))
                shown = tuple(result["stdout"].decode().splitlines())
                self.assertEqual(shown, probe.lines_of(case))

    def test_a_wrong_line_stops_the_run_at_that_step(self):
        wrong = {"repeated": lambda lines: (*lines, *lines), "other": lambda _lines: (probe.record(1, 9, 1),),
                 "unknown": lambda lines: ("USB:UNKNOWN", *lines), "panic": lambda _lines: ("PANIC",),
                 "stopped": lambda _lines: ("USB:STOPPED",)}
        for name, change in wrong.items():
            with self.subTest(name=name):
                guest, result = self.run_guest(
                    "reports", change=lambda step, lines: change(lines) if step == 1 else lines)
                self.assertIsNotNone(result["error"])
                self.assertEqual(result["returncode"], -9)
                self.assertLessEqual(len(guest.trace), 2)

    def test_a_silent_guest_or_one_that_never_ends_times_out(self):
        for options in ({"change": lambda step, lines: () if step == 2 else lines}, {"stay": True}):
            with self.subTest(options=options):
                _guest, result = self.run_guest("reports", timeout=0.2, **options)
                self.assertTrue(result["timed_out"])
                self.assertEqual(result["returncode"], -9)

    def test_a_refused_command_ends_the_run(self):
        guest, result = self.run_guest("replug", fail_at=4)
        self.assertEqual(len(guest.trace), 4)
        self.assertIn("GenericError", result["error"])
        self.assertEqual(result["returncode"], -9)

    def test_an_unknown_case_expired_time_or_other_command_line_never_starts(self):
        with tempfile.TemporaryDirectory() as directory, patch.object(probe.subprocess, "Popen") as popen:
            for args, timeout, case in ((["-serial", "stdio"], 1, "physical"), (["-serial", "stdio"], 0, "reports"),
                                        ([], 1, "reports"), (["-serial", "stdio", "-qmp", "stdio"], 1, "reports")):
                with self.subTest(args=args, timeout=timeout, case=case), self.assertRaises(ValueError):
                    probe.controlled_guest(args, cwd=directory, env={}, timeout=timeout, run_dir=directory, case=case)
            popen.assert_not_called()


class RunCaseTests(unittest.TestCase):
    def run_case(self, *, hashes=("s", "s"), manifest=(), guest=(), changes_manifest=False):
        with tempfile.TemporaryDirectory() as directory:
            build = Path(directory)
            path = build / "manifest.json"
            path.write_text(json.dumps({"kernel_feature": probe.FEATURE, "source_fingerprint_version": 3,
                                        "source_sha256": "s", "kernel": {"sha256": "k"}, "loader": {"sha256": "l"},
                                        **dict(manifest)}))

            def run_guest(*_args, **_kwargs):
                if changes_manifest:
                    path.write_text(path.read_text() + " ")
                return {"stdout": transcript(), "raw_qemu_exit": 33, "timed_out": False, "passed": True,
                        "artifact_binding_passed": True, "source_sha256": "s", **dict(guest)}

            with patch.object(probe, "BUILD", build), patch.object(run, "run_guest", run_guest), \
                    patch.object(probe, "source_hash", side_effect=hashes):
                try:
                    probe.run_case("reports")
                except ValueError:
                    pass  # The report below must say that the run failed.
            return json.loads((build / "usb-hid-reports-report.json").read_text())["passed"]

    def test_only_an_unchanged_bound_run_passes(self):
        self.assertTrue(self.run_case())
        for name, options in {
                "source": {"hashes": ("s", "t")}, "manifest": {"changes_manifest": True},
                "guest source": {"guest": {"source_sha256": "t"}}, "guest": {"guest": {"passed": False}},
                "artifact": {"guest": {"artifact_binding_passed": False}},
                "feature": {"manifest": {"kernel_feature": "native-window-session"}},
                "loader": {"manifest": {"loader_feature": "x"}}, "build": {"manifest": {"source_sha256": "t"}},
                "transcript": {"guest": {"stdout": transcript("replug")}}}.items():
            with self.subTest(name=name):
                self.assertFalse(self.run_case(**options))


if __name__ == "__main__":
    unittest.main()
