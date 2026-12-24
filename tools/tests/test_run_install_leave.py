import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_install_leave as leave


class Verdict(unittest.TestCase):
    def test_a_start_counts_only_when_nothing_was_written_and_it_ended_as_asked(self):
        off = ["INSTALLER:START", "INSTALLER:TARGET:1", leave.OFF]
        self.assertEqual(leave.verdict("chosen", off, [], []), [])
        self.assertEqual(leave.verdict("waits", off[:1], [], []), [])
        for case, lines, changed, written in (
                ("plan", off[:1], [], []), ("waits", off, [], []), ("plan", off[2:], [], []),
                ("plan", off, ["target"], []), ("plan", off, [], ["medium"]),
                ("chosen", [*off[:2], "INSTALLER:WRITE_RIGHT", leave.OFF], [], [])):
            self.assertEqual(len(leave.verdict(case, lines, changed, written)), 1, (case, lines, changed, written))


if __name__ == "__main__":
    unittest.main()
