import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import run_try_desktop as rtd

NONE = dict.fromkeys(rtd.COUNTERS, 0)


def counters(**changes):
    return {disk: {**NONE, **changes.get(disk, {})} for disk in (rtd.STICK, *rtd.INTERNAL)}


class TryDesktopTest(unittest.TestCase):
    FACTS = dict(stick="a", nvme="b", sata="c", volume="d", tpm={"x": 1}, variables="e")

    def report(self, first=(), second=(), control=("volume", "volume:wr_operations")):
        return {name: {"changed": list(found)} for name, found in
                (("first", first), ("second", second), ("control", control))}

    def test_every_change_and_request_is_named(self):
        same = counters(stick={"rd_operations": 170})
        self.assertEqual(rtd.changed(self.FACTS, dict(self.FACTS), same), [])
        for name in self.FACTS:
            self.assertEqual(rtd.changed(self.FACTS, {**self.FACTS, name: "other"}, same), [name])
        # A write of the same bytes changes no copy, and still counts.
        for disk in (rtd.STICK, *rtd.INTERNAL):
            for name in rtd.COUNTERS[1:]:
                self.assertEqual(rtd.changed(self.FACTS, self.FACTS, counters(**{disk: {name: 1}})), [f"{disk}:{name}"])
        self.assertEqual(rtd.changed(self.FACTS, self.FACTS, counters(nvme={"rd_operations": 1})), ["nvme:rd_operations"])

    def test_the_verdict_needs_a_control_that_changes_a_disk(self):
        rtd.judge(self.report(first=["variables"], second=["variables"]))
        for bad in (dict(first=["tpm"]), dict(second=["stick"]), dict(second=["sata:rd_operations"]),
                    dict(control=[]), dict(control=["volume"])):
            with self.assertRaises(ValueError):
                rtd.judge(self.report(**bad))

    def test_only_one_first_save_counts(self):
        line = b"SAVE:ACK:COUNT:%020d\r\nSAVE:ACK:OBJECT:%020d\r\nSAVE:ACK:LENGTH:%020d\r\n"
        self.assertTrue(rtd.saved(line % (1, 0, 5)))
        for other in (b"", line % (1, 1, 5), line % (1, 0, 4), line % (1, 0, 5) + line % (2, 0, 5)):
            self.assertFalse(rtd.saved(other))


if __name__ == "__main__":
    unittest.main()
