"""N38 host oracles: native holder-death outcomes require separate QEMU evidence."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import run_volume as rv  # noqa: E402


OFFLINE = {
    "RESET_START:MASK": 0, "RESET_UNACKED:MASK": 0, "ERROR": 13,
    "BEFORE_WRITE_MASK": 0, "WRITE_SECTOR": 1, "AFTER_WRITE_MASK": 1,
    "BEFORE_FLUSH_MASK": 1, "FLUSH": 1, "AFTER_FLUSH_MASK": 3,
    "AFTER_KILL_MASK": 3, "REGRANT_MASK": 3,
}
KILL = {
    "PREPARE_BEFORE_MASK": 0, "PREPARE_AFTER_MASK": 1,
    "PREPARE_PUBLICATIONS": 0, "PUBLISHED_SECTOR": 6,
    "BEFORE_KILL_MASK": 1, "AFTER_KILL_MASK": 3, "REGRANT_MASK": 3,
}


def evidence(prefix, values):
    return {f"VOLUME:{prefix}:{name}:": value for name, value in values.items()}


def output(marks):
    return "\n".join(f"{label}{value:020d}" for label, value in marks.items())


class N38DeathOracle(unittest.TestCase):
    volume = b"V" * (8 * rv.SECTOR)
    archive = b"A" * (8 * rv.SECTOR)

    def test_offline_requires_each_latch_and_unchanged_disks(self):
        marks = evidence("OFFLINE", OFFLINE)
        serial = output(marks)
        rv.check_offline(serial, marks, self.volume, self.volume, self.archive, self.archive)
        for label in marks:
            broken = dict(marks)
            del broken[label]
            with self.subTest(label=label), self.assertRaises(ValueError):
                rv.check_offline(serial, broken, self.volume, self.volume, self.archive, self.archive)
        reordered = serial.splitlines()
        reordered[0], reordered[1] = reordered[1], reordered[0]
        with self.assertRaisesRegex(ValueError, "sequence"):
            rv.check_offline("\n".join(reordered), marks, self.volume, self.volume,
                             self.archive, self.archive)
        changed = bytearray(self.archive)
        changed[rv.SECTOR] ^= 1
        with self.assertRaisesRegex(ValueError, "changed"):
            rv.check_offline(serial, marks, self.volume, self.volume, self.archive, bytes(changed))

    def test_kill_requires_uncompleted_publication_and_bounds_disk_change(self):
        marks = evidence("KILL", KILL)
        serial = output(marks)
        changed = bytearray(self.archive)
        changed[6 * rv.SECTOR:7 * rv.SECTOR] = bytes([0xa5]) * rv.SECTOR
        rv.check_kill(serial, marks, self.volume, self.volume, self.archive, bytes(changed))
        broken = dict(marks)
        broken["VOLUME:KILL:AFTER_KILL_MASK:"] = 1
        with self.assertRaisesRegex(ValueError, "AFTER_KILL_MASK"):
            rv.check_kill(serial, broken, self.volume, self.volume, self.archive, bytes(changed))
        reordered = serial.splitlines()
        reordered[3], reordered[5] = reordered[5], reordered[3]
        with self.assertRaisesRegex(ValueError, "sequence"):
            rv.check_kill("\n".join(reordered), marks, self.volume, self.volume,
                          self.archive, bytes(changed))
        changed[rv.SECTOR] ^= 1
        with self.assertRaisesRegex(ValueError, "changed"):
            rv.check_kill(serial, marks, self.volume, self.volume, self.archive, bytes(changed))


if __name__ == "__main__":
    unittest.main()
