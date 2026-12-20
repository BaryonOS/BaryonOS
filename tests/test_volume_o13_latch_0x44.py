"""Host tests for S09 O13 N38 (f/d/g/l) (tools/run_volume.py
check_latch_0x44).

The native run is `tools/run_volume.py --case o13-latch-0x44` after
`tools/build.py --kernel-feature test-volume-o13-latch-0x44`; these tests only
show that the oracle refuses a transcript or disk that lacks the required
evidence, one mutation per sub-case marker.
"""
from __future__ import annotations
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import run_volume as rv  # noqa: E402

SECTOR = rv.SECTOR
SECTORS = 40
EVENTS = [line for _, line in rv.LATCH44_EVENTS]


def transcript(events: list[str] | None = None, values: dict[str, int] | None = None,
               after_ready: list[str] | None = None) -> str:
    """A passing kernel transcript of the o13-latch-0x44 case, with changes."""
    evidence = dict(rv.LATCH44_EVIDENCE, **(values or {}))
    lines = ["VOLUME:MANIFEST:PASS", *(EVENTS if events is None else events), "VOLUME:READY",
             *(after_ready or [])]
    lines += [f"{label}{value:020d}" for label, value in evidence.items()]
    lines.append("VOLUME:CASE:O13_LATCH_0X44:PASS")
    return "\n".join(lines) + "\n"


def disks(sector_bytes: dict[int, bytes] | None = None) -> tuple[bytes, bytes]:
    before = rv.disk1_image(SECTORS)
    after = bytearray(before)
    for index, data in {3: rv.LATCH_WRITTEN, 12: rv.LATCH_LAST, 14: b"\x69" * rv.SECTOR,
                        35: b"\x35" * rv.SECTOR, 37: b"\x37" * rv.SECTOR,
                        **(sector_bytes or {})}.items():
        after[index * SECTOR:(index + 1) * SECTOR] = data
    return before, bytes(after)


def check(out: str, before_after: tuple[bytes, bytes] | None = None) -> dict:
    before, after = before_after or disks()
    return rv.check_latch_0x44(out, rv.numbers(out), before, after)


def replaced(index: int, line: str) -> list[str]:
    events = list(EVENTS)
    events[index] = line
    return events


class Latch0x44Oracle(unittest.TestCase):
    def test_passing_evidence(self):
        oracle = check(transcript())
        self.assertEqual(oracle["events"], EVENTS)
        self.assertEqual(oracle["latch"]["VOLUME:LATCH:LATCHED_MASK:"], 15)

    def test_post_exit_regrant_and_second_poll_are_ordered(self):
        tail = [
            "VOLUME:LATCH_REGRANT:EXITED:FIRST=5:COUNT=35:MASK=1",
            "VOLUME:LATCH_WRITE:SECTOR=5:REFUSED",
            "VOLUME:LATCH_WRITE:SECTOR=35:PUBLISHED",
            "VOLUME:LATCH_REGRANT:WRITE_TIMEOUT:MASK=5:POLLED=0",
            "VOLUME:LATCH_WRITE:SECTOR=36:REFUSED",
            "VOLUME:LATCH_REGRANT:POLL_ERROR:RET=-16:MASK=5",
            "VOLUME:LATCH_WRITE:SECTOR=37:PUBLISHED",
            "VOLUME:LATCH_REGRANT:MALFORMED:MASK=13:POLLED=0",
            "VOLUME:LATCH_WRITE:SECTOR=38:REFUSED",
            "VOLUME:LATCH_REGRANT:POLL_ERROR:RET=-16:MASK=13",
            "VOLUME:LATCH_WRITE:SECTOR=14:PUBLISHED",
            "VOLUME:LATCH_REGRANT:POLL_OK:MASK=13",
            "VOLUME:LATCH_REGRANT:POLL_AGAIN:RET=-1:MASK=13",
            "VOLUME:LATCH_CALL:DEVICE=1:FIRST=5:COUNT=35:WRITE=1:RET=0:MASK=15",
            "VOLUME:LATCH_WRITE:SECTOR=14:REFUSED",
        ]
        self.assertEqual(EVENTS[13:], tail)
        for i in range(len(tail)):
            with self.subTest(missing=i), self.assertRaises(ValueError):
                check(transcript(EVENTS[:13] + tail[:i] + tail[i + 1:]))
        for i, old, new in ((0, "FIRST=5", "FIRST=0"), (1, "REFUSED", "PUBLISHED"),
                            (3, "POLLED=0", "POLLED=1"), (3, "MASK=5", "MASK=1"),
                            (4, "REFUSED", "PUBLISHED"), (5, "RET=-16", "RET=-12"),
                            (7, "POLLED=0", "POLLED=1"), (7, "MASK=13", "MASK=5"),
                            (8, "REFUSED", "PUBLISHED"), (9, "RET=-16", "RET=-12"),
                            (12, "RET=-1", "RET=0"), (12, "MASK=13", "MASK=15"),
                            (13, "MASK=15", "MASK=13"), (14, "REFUSED", "PUBLISHED")):
            with self.subTest(index=i, field=old), self.assertRaises(ValueError):
                check(transcript(replaced(13 + i, tail[i].replace(old, new))))

    def test_reset_requires_a_new_latch_before_ack_and_refusal_after_recovery(self):
        reset = [
            "VOLUME:LATCH_RESET:READ_TIMEOUT:MASK=0",
            "VOLUME:LATCH_CALL:DEVICE=1:FIRST=0:COUNT=15:WRITE=1:RET=0:MASK=1",
            "VOLUME:LATCH_RESET:IN_RESET",
            "VOLUME:LATCH_RESET:ACK",
            "VOLUME:LATCH_WRITE:SECTOR=3:REFUSED",
        ]
        self.assertEqual(EVENTS[5:10], reset)
        for invalid in (
                [], reset[1:], reset[:2] + reset[3:],
                [reset[0], reset[3], *reset[1:3], reset[4]],
                [reset[0].replace("MASK=0", "MASK=1"), *reset[1:]],
                [reset[0], reset[1].replace("MASK=1", "MASK=0"), *reset[2:]],
                [*reset[:-1], reset[-1].replace("REFUSED", "PUBLISHED")]):
            with self.subTest(events=invalid), self.assertRaises(ValueError):
                check(transcript(EVENTS[:5] + invalid + EVENTS[10:]))

    def test_each_sub_case_mutation_is_refused(self):
        call = "VOLUME:LATCH_CALL:DEVICE=1:"
        mutations = {
            # f3: 0x44 that always latches, or that latches a partial entry.
            "f3 no entry": (0, call + "FIRST=25:COUNT=10:WRITE=1:RET=0:MASK=0"),
            "f3 part of one entry": (1, call + "FIRST=15:COUNT=10:WRITE=1:RET=0:MASK=2"),
            # f2: a READ-only holder that latches (or is shown holding WRITE).
            "f2 READ-only holder": (2, call + "FIRST=0:COUNT=15:WRITE=0:RET=0:MASK=3"),
            # f3: a refused call that latched something after all.
            "f3 nothing latched": (3, "VOLUME:LATCH_WRITE:SECTOR=3:REFUSED"),
            # f4: -5 for a mixed overlap, or the partly overlapped entry latched.
            "f1/f4 latch call": (6, call + "FIRST=0:COUNT=15:WRITE=1:RET=-5:MASK=0"),
            # f1: a 0x44 that returns 0 but does not latch.
            "f1 WRITE refused": (11, "VOLUME:LATCH_WRITE:SECTOR=3:PUBLISHED"),
            "f4 WRITE admitted": (12, "VOLUME:LATCH_WRITE:SECTOR=12:REFUSED"),
        }
        for label, (index, line) in mutations.items():
            with self.subTest(label), self.assertRaisesRegex(ValueError, label):
                check(transcript(replaced(index, line)))
        with self.subTest("f2 WRITE right"), self.assertRaisesRegex(ValueError, "f2"):
            check(transcript(replaced(2, call + "FIRST=0:COUNT=15:WRITE=1:RET=-5:MASK=0")))
        with self.subTest("f4 partial entry latched"), self.assertRaisesRegex(ValueError, "f1/f4"):
            check(transcript(replaced(6, call + "FIRST=0:COUNT=15:WRITE=1:RET=0:MASK=3")))

    def test_missing_extra_or_late_events_are_refused(self):
        with self.assertRaisesRegex(ValueError, "f4 WRITE admitted"):
            check(transcript(EVENTS[:12] + EVENTS[13:]))
        with self.assertRaisesRegex(ValueError, "after the script"):
            check(transcript(EVENTS + ["VOLUME:LATCH_WRITE:SECTOR=4:PUBLISHED"]))
        with self.assertRaisesRegex(ValueError, "precede VOLUME:READY"):
            check(transcript(EVENTS[:-1], after_ready=EVENTS[-1:]))

    def test_final_evidence_is_exact(self):
        for label, value in (("VOLUME:LATCH:LATCHED_MASK:", 1), ("VOLUME:LATCH:ENTRIES:", 1),
                             ("VOLUME:BROKER:ARCHIVE_DISK_WRITES:", 3),
                             ("VOLUME:BROKER:ARCHIVE_DISK_READS:", 0),
                             ("VOLUME:BROKER:TIMEOUTS:", 0)):
            with self.subTest(label), self.assertRaisesRegex(ValueError, label):
                check(transcript(values={label: value}))

    def test_disk_is_checked(self):
        for sector in (35, 37):
            with self.subTest(sector=sector), self.assertRaisesRegex(ValueError, "admitted WRITE"):
                check(transcript(), disks({sector: rv.LATCH_REFUSED}))
        with self.assertRaisesRegex(ValueError, "admitted WRITE"):
            check(transcript(), disks({14: rv.LATCH_REFUSED}))
        with self.assertRaisesRegex(ValueError, "admitted WRITE"):
            check(transcript(), disks({3: rv.LATCH_REFUSED}))
        with self.assertRaisesRegex(ValueError, "admitted WRITE"):
            check(transcript(), disks({12: rv.LATCH_WRITTEN}))
        with self.assertRaisesRegex(ValueError, "outside the admitted"):
            check(transcript(), disks({4: rv.LATCH_REFUSED}))


if __name__ == "__main__":
    unittest.main()
