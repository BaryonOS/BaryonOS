"""HOST_ONLY checks for the FR-R02 cold-start runner's parsing and statistics."""
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_fr_r02_cold as cold

SCRIPT = '''    $arguments = @(
        "-L", ".",
        "-accel", $acceleratorArgument,
        "-m", "256M",
        "-display", "sdl",
        "-serial", "file:state/serial.txt",
        "-no-reboot"
    )
'''


class ColdStartRunner(unittest.TestCase):
    def test_launcher_parity_replaces_only_accel_display_serial(self):
        self.assertEqual(cold.launcher_args(SCRIPT, "state/s.txt", "/q.sock"), [
            "-L", ".", "-accel", "kvm", "-m", "256M", "-display", "none",
            "-serial", "file:state/s.txt", "-no-reboot", "-qmp", "unix:/q.sock,server=on,wait=off"])

    def test_unknown_launcher_variable_is_refused(self):
        with self.assertRaises(ValueError):
            cold.launcher_args(SCRIPT.replace('"256M"', "$memory"), "s", "q")

    def test_nearest_rank(self):
        values = [float(v) for v in range(1, 101)]
        self.assertEqual((cold.nearest_rank(values, 50), cold.nearest_rank(values, 95)), (50.0, 95.0))
        self.assertEqual(cold.nearest_rank([3.0], 95), 3.0)

    def test_ready_marker_is_exact(self):
        self.assertTrue(cold.READY.search(b"x\nWINDOW:INITMASK:00000000000000000031\n"))
        self.assertFalse(cold.READY.search(b"WINDOW:INITMASK:00000000000000000310\n"))


if __name__ == "__main__":
    unittest.main()
