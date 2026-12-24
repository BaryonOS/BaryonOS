import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_idle_rounds as rounds


def lines(ticks: int, used: int, handles: dict[int, int]) -> bytes:
    return b"".join(b"RES:%d:%d:%d:%d:%d:7:%d\n" % (ticks, 65536 - used, used, process - 1, process, count)
                    for process, count in handles.items())


class Samples(unittest.TestCase):
    def test_the_last_sample_can_be_incomplete_and_does_not_count(self):
        serial = b"boot\n" + lines(1000, 50, {1: 4, 2: 8}) + b"WINDOW:X:1\n" + lines(2000, 51, {1: 4})
        self.assertEqual([dict(ticks=1000, used=50, handles={1: 4, 2: 8}, busy={1: 7, 2: 7})],
                         rounds.samples(serial))
        self.assertEqual([], rounds.samples(b""))

    def test_a_line_cut_off_in_the_middle_is_no_line(self):
        whole = lines(1000, 50, {1: 4}) + lines(2000, 50, {1: 41})
        self.assertEqual(1, len(rounds.samples(whole)))
        self.assertEqual([], rounds.samples(whole[:-2]))

    def test_samples_that_contradict_each_other_are_refused(self):
        for serial in (lines(1000, 50, {1: 4}) * 2, lines(1000, 50, {1: 4}) + lines(1000, 51, {2: 4}),
                       lines(2000, 50, {1: 4}) + lines(1000, 50, {1: 4})):
            with self.assertRaises(ValueError):
                rounds.samples(serial)


class Compare(unittest.TestCase):
    FIRST = dict(ticks=1, used=50, handles={1: 4, 2: 8}, busy={})

    def test_the_same_or_less_memory_passes(self):
        for used in (50, 49):
            self.assertEqual([], rounds.compare(self.FIRST, self.FIRST | dict(used=used)))

    def test_one_page_or_one_handle_fails(self):
        for change in (dict(used=51), dict(handles={1: 4, 2: 9}), dict(handles={1: 3, 2: 8}),
                       dict(handles={1: 4}), dict(handles={1: 4, 3: 8})):
            self.assertTrue(rounds.compare(self.FIRST, self.FIRST | change), change)


class Missing(unittest.TestCase):
    @staticmethod
    def log(saves: int, *shown: int) -> bytes:
        return (b"".join(b"SAVE:ACK:COUNT:%020d\n" % (number + 1) for number in range(saves))
                + b"".join(b"WINDOW:SETTINGS:SHOWN:%020d\n" % one for one in shown))

    def test_a_round_needs_its_save_and_three_different_themes(self):
        before = rounds.worked(self.log(1, 9))
        self.assertEqual([], rounds.missing(before, rounds.worked(self.log(2, 9, 1, 2, 3))))
        for saves, shown in ((1, (1, 2, 3)), (2, (1, 2)), (2, (1, 2, 1)), (2, (1, 2, 3, 1)), (2, ())):
            self.assertTrue(rounds.missing(before, rounds.worked(self.log(saves, 9, *shown))), (saves, shown))


if __name__ == "__main__":
    unittest.main()
