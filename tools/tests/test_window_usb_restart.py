"""Restart checkpoints use the same serial stream and deadline as the USB session."""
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
        for bad in (raw + compositor(1), raw + b"PS2:ABSENT\n",
                    raw + marker("FAULT_SLOT", 4), raw + marker("RESTART_GENERATION", 2)):
            with self.assertRaises(TimeoutError):
                self.check_trace(bad)
