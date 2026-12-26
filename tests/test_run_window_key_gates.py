"""tools/run_window_key_gates.py must not pass a run that skipped or repeated a case."""
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import run_window_key_gates as gate


ERASED = "WINDOW:STACK_ERASED:SLOT:{:020}\n".format(1)


def serial(runs=range(gate.RUNS), opened=20, last="WINDOW:GATES:PASS\n", erased=ERASED) -> bytes:
    lines = ["WINDOW:GATES:RUN:{:020}\n".format(n) for n in runs]
    return "".join(lines + ["KEYS:OPEN:{:020}\n".format(2)] * opened + [erased, last]).encode()


class WindowKeyGates(unittest.TestCase):
    def test_every_run_and_opening_counts(self):
        self.assertEqual(gate.check(None, serial(), None), (True, None))
        for bad in (serial(runs=range(gate.RUNS - 1)), serial(runs=[0, *range(gate.RUNS)]), serial(opened=19),
                    serial(opened=21), serial(last=""), serial(erased=""), b""):
            self.assertFalse(gate.check(None, bad, None)[0])

    def test_a_failed_check_is_named(self):
        self.assertEqual(gate.check(None, serial(last="WINDOW:FAIL:GATES_LEAK\n"), None),
                         (False, "WINDOW:FAIL:GATES_LEAK"))


if __name__ == "__main__":
    unittest.main()
