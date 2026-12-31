"""The host half of tools/run_window_projects.py must reject what it exists to find."""
from pathlib import Path
import struct
import sys
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import run_window_projects as gate
import test_volume_disk_v5 as v5
import volume_disk


def log(*entries: tuple[int, bytes, int]) -> bytes:
    raw = struct.pack("<QQQI", 0x6A736677736872, 1, len(entries), 512).ljust(512, b"\0")
    for sector, data, flags in entries:
        raw += struct.pack("<QQQQ", sector, len(data) // 512, flags, 0).ljust(512, b"\0") + data
    return raw


class WindowProjects(unittest.TestCase):
    def test_write_log(self):
        data = b"a" * 1024
        self.assertEqual(gate.writes(log((3, data, 0), (0, b"", 1))), [(1536, data)])
        for bad in (log((3, data, 0))[:-1], log((3, data, 4)), b"\0" * 512):
            with self.assertRaises(ValueError):
                gate.writes(bad)

    def test_project_without_key_state_is_refused(self):
        blank = volume_disk.empty_image_bytes(gate.SCOPE)
        volume = v5.rust_volume()
        v5.put(volume, 4, v5.upgraded({gate.PROJECT: v5.PROJECT}))
        final = v5.image(volume)
        self.assertEqual(gate.objects(final), (0, 1))
        with self.assertRaisesRegex(ValueError, "write 1 left a project without a key state"):
            gate.cuts(blank, [(0, final)], final)

    def test_log_must_reproduce_the_disk(self):
        blank = volume_disk.empty_image_bytes(gate.SCOPE)
        with self.assertRaisesRegex(ValueError, "does not reproduce"):
            gate.cuts(blank, [], blank[:-1] + b"\1")

    def test_outcome_keeps_order_and_refusals(self):
        line = "WINDOW:PROJECTS:{}:{:020}\n".format
        serial = "".join(line("KEY_STATE", n) for n in (0, 1, 1, 3)).encode()
        self.assertEqual(gate.outcome(serial)["key_state"], [1, 3])
        # Init that keeps a key management link differs from every expected outcome.
        self.assertEqual([gate.outcome(line("ADMIN_HELD", n).encode())["admin_held"] for n in (0, 1)], [[0], [1]])
        self.assertTrue(all(case["admin_held"] == [0] for case in (gate.works(0), gate.REFUSED, gate.FAULTED)))
        used = lambda project, volume: (line("STACK", project) + line("VOLUME_STACK", volume)).encode()
        self.assertEqual(gate.stack_use(used(48 << 10, 56 << 10)), [48 << 10, 56 << 10])
        for bad in (used((48 << 10) + 1, 1), used(1, (56 << 10) + 1), used(1, 0), line("STACK", 1).encode()):
            with self.assertRaisesRegex(ValueError, "stack use"):
                gate.stack_use(bad)

    def test_a_stopped_desktop_is_refused(self):
        def serial(*lines):
            return "".join(f"WINDOW:{name}:{value:020}\n" for name, value in lines).encode()
        ready, shown, ended = ("INITMASK", gate.READY), ("SETTINGS:SHOWN", 5), ("PROJECTS:ENDED", 0)
        self.assertEqual(gate.desktop(serial(ready, shown)), [5])
        self.assertEqual(gate.desktop(serial(ready, shown, ended, ("SETTINGS:SHOWN", 7)), gate.ENDED), [7])
        for lines, after in (((shown,), b""), ((ready, ("SETTINGS:SHOWN", 0)), b""), ((ready, shown, ended), gate.ENDED)):
            with self.assertRaisesRegex(ValueError, "no running desktop"):
                gate.desktop(serial(*lines), after)

    def test_a_failure_names_every_reason(self):
        with patch.object(gate.net, "evaluate_product", return_value=(True, None)):
            passed, error = gate.verdict(b"", gate.FAULTED, gate.FAULT)
        self.assertFalse(passed)
        self.assertRegex(error, "expected {.*; no running desktop")
        with patch.object(gate.net, "evaluate_product", return_value=(True, None)), \
                patch.object(gate, "desktop"), patch.object(gate, "outcome", return_value=gate.FAULTED):
            self.assertEqual(gate.verdict(b"", gate.FAULTED, gate.FAULT), (True, None))


if __name__ == "__main__":
    unittest.main()
