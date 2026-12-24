"""A first start that says nothing is repeated, at most twice per case; any other start never is."""
from contextlib import nullcontext
import os
from pathlib import Path
import sys
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_first_start as runner
import run_update


class SilentStarts(unittest.TestCase):
    def boots(self, *outputs):
        """What one case with these starts returns per start, its report and the number of starts."""
        computer = object.__new__(runner.Computer)
        computer.name = "new"
        computer.state = computer.qemu = computer.env = computer.enrollment = None
        computer.tpm, computer.report = Path("tpm"), {}
        with mock.patch.object(runner.run_tpm, "backend", lambda *_: nullcontext()), \
                mock.patch.object(runner.rpb, "boot", side_effect=[dict(stdout=text) for text in outputs]) as boot:
            found = computer.boot("strict", None)["stdout"]
            return found, computer.report.get("silent_starts", 0), boot.call_count

    def test_only_a_start_without_output_is_repeated(self):
        self.assertEqual(self.boots("x", "y"), ("x", 0, 1))
        self.assertEqual(self.boots("", "x", "y"), ("x", 1, 2))
        self.assertEqual(self.boots("", "", "x", "y"), ("x", 2, 3))

    def test_a_third_silent_start_is_a_failure(self):
        self.assertEqual(self.boots("", "", "", "x"), ("", 2, 3))

    def test_the_limit_ends_only_a_run_without_output(self):
        for text, ended in (("", True), ("echo x;", False)):
            result = run_update.execute(["sh", "-c", f"{text} exec sleep 2"], dict(os.environ), timeout=20, silent=1)
            self.assertEqual(result[3], ended, text)


if __name__ == "__main__":
    unittest.main()
