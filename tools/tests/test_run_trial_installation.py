"""The parts of the native trial run that decide whether it passed. Discovered by the host suite."""
import os
import sys
import unittest
import unittest.mock
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_trial_installation as trial
from release_image_gate import COMPUTER_MARK, TRIAL_MARK


class TrialRun(unittest.TestCase):
    def test_every_program_that_starts_says_that_it_is_a_trial(self):
        self.assertEqual(trial.MARK.lower(), TRIAL_MARK)
        mark, kernel = trial.MARK + b"\r\n", b"BOOT:EBS_OK\r\n"
        self.assertEqual(trial.require_marks(mark + b"BOOT:FAIL:NO_VALID_SLOT\r\n"), b"BOOT:FAIL:NO_VALID_SLOT\n")
        self.assertEqual(trial.require_marks(mark + kernel + mark + b"end"), b"BOOT:EBS_OK\nend")
        for output in (b"", kernel, mark + kernel, kernel + mark, mark * 2, mark * 3 + kernel):
            with self.subTest(output=output), self.assertRaises(ValueError):
                trial.require_marks(output)

    def test_the_kernel_for_one_computer_says_so_too(self):
        self.assertEqual(trial.COMPUTER_MARK.lower(), COMPUTER_MARK)
        mark, kernel = trial.MARK + b"\n", b"BOOT:EBS_OK\n" + trial.MARK + b"\n"
        own, same = trial.COMPUTER_MARK + b"\n", trial.SAME + b"\n"
        with unittest.mock.patch.dict(os.environ, {trial.DEVICES: "/devices"}):
            self.assertEqual(trial.require_marks(mark + kernel + own + same + b"end"), b"BOOT:EBS_OK\nend")
            for output in (mark + kernel, mark + kernel + own * 2, mark + kernel + own + same * 2):
                with self.subTest(output=output), self.assertRaises(ValueError):
                    trial.require_marks(output)

    def test_a_case_that_did_not_run_does_not_pass(self):
        good, bad = dict(name="a", passed=True), dict(name="b", passed=False)
        self.assertTrue(trial.passed(dict(cases=dict(one=[good]))))
        for report in (dict(cases={}), dict(cases=dict(one=[])), dict(cases=dict(one=[good], two=[])),
                       dict(cases=dict(one=[good, bad])), dict(cases=dict(one=[good]), error="changed")):
            with self.subTest(report=report):
                self.assertFalse(trial.passed(report))


if __name__ == "__main__":
    unittest.main()
