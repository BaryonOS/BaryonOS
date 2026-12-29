"""Explicit host fixtures for restart semantics; no native logs or causal claims."""
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_window_session as session


def marker(name, value):
    return f"WINDOW:{name}:{value:020d}\n".encode()


def compositor(generation):
    fields = {name: 0 for name in session.SNAPSHOT_FIELDS["COMPOSITOR"]}
    fields.update(PID=1, GENERATION=generation)
    return (b"WINDOW:COMPOSITOR:SNAPSHOT:BEGIN\n"
            + b"".join(marker("COMPOSITOR:" + key, value) for key, value in fields.items())
            + b"WINDOW:COMPOSITOR:SNAPSHOT:END\n")


class UsbRestart(unittest.TestCase):
    def check_trace(self, raw):
        def observe(label, ready):
            if not ready(raw):
                raise TimeoutError(label)
        session.observe_usb_restart(observe)

    def test_identifies_missing_phase_without_accepting_partial_restarts(self):
        raw = b"PS2:ABSENT\n" + compositor(1)
        for label, addition in (
            ("F12 fault", marker("FAULT_SLOT", 4) + marker("FAULT_VECTOR", 6)),
            ("presentation retirement", marker("PRESENTATION_RETIRED", 1)),
            ("restart generation", marker("RESTART_GENERATION", 2)),
            ("second PS/2 absence", b"PS2:ABSENT\n"),
            ("new compositor", compositor(2)),
        ):
            with self.subTest(label=label), self.assertRaisesRegex(TimeoutError, label):
                self.check_trace(raw + addition[:-1])
            raw += addition
        self.check_trace(raw)
        for bad in (raw + compositor(1),
                    raw + marker("FAULT_SLOT", 4), raw + marker("RESTART_GENERATION", 2)):
            with self.assertRaises(TimeoutError):
                self.check_trace(bad)

    def trace(self, before=1, after=1):
        return (b"PS2:ABSENT\n" * before + compositor(1)
                + marker("FAULT_SLOT", 4) + marker("FAULT_VECTOR", 6)
                + marker("PRESENTATION_RETIRED", 1)
                + marker("RESTART_GENERATION", 2)
                + b"PS2:ABSENT\n" * after + compositor(2))

    def test_periodic_absences_in_either_generation_are_benign(self):
        for before, after in ((1, 1), (3, 1), (1, 4), (4, 5)):
            with self.subTest(before=before, after=after):
                raw = self.trace(before, after)
                self.check_trace(raw)
                self.check_trace(raw + b"PS2:ABSENT\n" * 3)
        raw = self.trace(2, 2)
        for name, value in (("FAULT_SLOT", 4), ("FAULT_VECTOR", 6),
                            ("PRESENTATION_RETIRED", 1), ("RESTART_GENERATION", 2)):
            record = marker(name, value)
            raw = raw.replace(record, b"PS2:ABSENT\n" + record + b"PS2:ABSENT\n")
        self.check_trace(raw)

    def test_absence_history_cannot_substitute_for_new_generation_evidence(self):
        generation = marker("RESTART_GENERATION", 2)
        traces = {
            "history only": self.trace(before=3, after=0),
            "missing initial": self.trace(before=0, after=3),
            "partial new record": self.trace(after=0) + b"PS2:ABSENT",
            "new absence before GEN2 only": self.trace(after=0).replace(
                generation, b"PS2:ABSENT\n" + generation),
            "prefixed initial": self.trace().replace(b"PS2:ABSENT\n", b"OTHER:PS2:ABSENT\n", 1),
            "prefixed new": self.trace(after=0) + b"OTHER:PS2:ABSENT\n",
        }
        for name, raw in traces.items():
            with self.subTest(name=name), self.assertRaisesRegex(TimeoutError, "second PS/2 absence"):
                self.check_trace(raw)

    def test_fault_retirement_generation_and_final_compositor_remain_exact(self):
        raw = self.trace()
        for name, bad, phase in (
            ("stale compositor", raw + compositor(1), "new compositor"),
            ("duplicate GEN2", raw + marker("RESTART_GENERATION", 2), "restart generation"),
            ("wrong generation", raw.replace(marker("RESTART_GENERATION", 2), marker("RESTART_GENERATION", 1)), "restart generation"),
            ("impostor generation", raw.replace(marker("RESTART_GENERATION", 2), b"OTHER:" + marker("RESTART_GENERATION", 2)), "restart generation"),
            ("wrong fault slot", raw.replace(marker("FAULT_SLOT", 4), marker("FAULT_SLOT", 3)), "F12 fault"),
            ("wrong fault vector", raw.replace(marker("FAULT_VECTOR", 6), marker("FAULT_VECTOR", 5)), "F12 fault"),
            ("duplicate fault", raw + marker("FAULT_VECTOR", 6), "F12 fault"),
            ("impostor fault", raw.replace(marker("FAULT_SLOT", 4), b"OTHER:" + marker("FAULT_SLOT", 4)), "F12 fault"),
            ("wrong retirement", raw.replace(marker("PRESENTATION_RETIRED", 1), marker("PRESENTATION_RETIRED", 2)), "presentation retirement"),
        ):
            with self.subTest(name=name), self.assertRaisesRegex(TimeoutError, phase):
                self.check_trace(bad)
