"""The host half of tools/run_window_documents.py must reject what it exists to find."""
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import run_window_documents as gate

GOOD = gate.END | {"INIT_TICKS": 9, "SAVE_TICKS": 80, "SENT": 500, "FULL": 9000, "DROPPED_SAVES": 1}


def serial(closed: int = 1, **changed: int) -> bytes:
    lines = [f"WINDOW:DOCUMENTS:{name}:{value:020}\n" for name, value in (GOOD | changed).items()]
    return "".join(lines + ["WINDOW:VOLUME:CLOSED\n"] * closed).encode()


class WindowDocuments(unittest.TestCase):
    def test_only_the_complete_result_passes(self):
        self.assertIsNone(gate.verdict(serial()))
        self.assertIsNone(gate.verdict(serial(0, FILES=1, CLOSE=0) + serial()))
        for bad in ({"FILES": 4}, {"FIRST_FAILED": 170}, {"RIGHTS_ENDED": 0}, {"CLOSE": 2}, {"FULL": 0}, {"SENT": 0},
                    {"INIT_TICKS": 201}, {"SAVE_TICKS": 1001}, {"DROPPED_SAVES": 0}, {"closed": 0}, {"closed": 2}):
            with self.subTest(bad=bad):
                self.assertIsNotNone(gate.verdict(serial(**bad)))
        self.assertIsNotNone(gate.verdict(b""))


if __name__ == "__main__":
    unittest.main()
