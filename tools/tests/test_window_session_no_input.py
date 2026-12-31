import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_window_session as runner

ABSENT = (b"USB:UNAVAILABLE:0000000000000001\nUSB:SUPPORT:U9\nPS2:ABSENT\n"
          b"INPUT:MISSING:0000000000000109\n")
SHOWN = b"INPUT:SHOWN:0000000000000109\n"


class NoInputTraceTests(unittest.TestCase):
    def test_the_screen_and_the_kernel_name_the_same_reason(self):
        self.assertFalse(runner.no_input_trace(ABSENT, "absent"))
        self.assertTrue(runner.no_input_trace(ABSENT + SHOWN, "absent"))
        # The next attempt to find an older keyboard changes nothing.
        self.assertTrue(runner.no_input_trace(ABSENT + SHOWN + b"PS2:ABSENT\n", "absent"))

    def test_another_reason_a_closed_screen_or_an_ended_session_is_an_error(self):
        for raw, case in ((ABSENT + SHOWN, "no-iommu"),
                          (ABSENT + SHOWN.replace(b"109", b"101"), "absent"),
                          (ABSENT + SHOWN + b"INPUT:MISSING:0000000000000000\n", "absent"),
                          (ABSENT + b"WINDOW:FAIL:INIT_EXIT\n", "absent")):
            with self.subTest(raw=raw, case=case), self.assertRaises(ValueError):
                runner.no_input_trace(raw, case)


if __name__ == "__main__":
    unittest.main()
