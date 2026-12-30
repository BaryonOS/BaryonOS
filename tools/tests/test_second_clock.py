"""The verdict and the machines of the starts on the second clock."""
from pathlib import Path
import sys
import unittest.mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_second_clock as clock  # noqa: E402

LOG = clock.STARTED + clock.READY + clock.KEYBOARD
GOOD = [(20.0, 1000, 999), (30.1, 2000, 1999), (40.0, 3000, 2999)]


class SecondClockTest(unittest.TestCase):
    def test_verdict(self):
        self.assertIsNone(clock.evaluate(LOG, GOOD, 3))
        self.assertIsNone(clock.evaluate(LOG, [], 0))
        for name, log, seen, reports in (
                ("no second clock", LOG.replace(clock.STARTED, b""), GOOD, 3),
                ("no desktop", LOG.replace(clock.READY, b""), GOOD, 3), ("no USB", LOG.replace(clock.KEYBOARD, b""), GOOD, 3),
                ("started twice", clock.STARTED + LOG, GOOD, 3),
                ("failure", LOG + b"M3:FAIL:PANIC\n", GOOD, 3), ("too few", LOG, GOOD[:2], 3),
                # The false interrupts counted as ticks.
                ("fast", LOG, [(20.0, 1000, 0), (30.0, 3000, 0)], 2),
                ("slow", LOG, [(20.0, 1000, 999), (31.0, 2000, 1999)], 2),
                ("no false interrupt", LOG, [(20.0, 1000, 0), (30.0, 2000, 0)], 2)):
            with self.subTest(name):
                self.assertIsNotNone(clock.evaluate(log, seen, reports))

    def test_machine(self):
        normal = clock.net.guest_command(Path("qemu"))
        for accel, start in (("tcg", "qemu64,"), ("kvm", "host,migratable=no,+invtsc,")):
            with unittest.mock.patch.object(clock, "qemu_accel", return_value=accel):
                for case, (machine, registers) in clock.CASES.items():
                    command = clock.command_for(case, Path("qemu"))
                    changed = [new for old, new in zip(normal, command) if old != new]
                    self.assertEqual(changed[-1], start + registers)
                    split = ",kernel-irqchip=split" if accel == "kvm" and "pic=off" in machine else ""
                    self.assertTrue(changed[0].endswith(machine + split))
                    self.assertEqual(len(changed), 2)


if __name__ == "__main__":
    unittest.main()
