from pathlib import Path
import re
import sys
import tempfile
import types
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_endurance as endurance


class Series(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.path = Path(folder.name)
        (self.path / "target.img").write_bytes(b"disk" * 1024)
        endurance.save_state(self.path, dict(source_sha256="this", run=3))

    def test_a_run_starts_only_from_the_untouched_state_of_the_run_before_it(self):
        self.assertEqual(endurance.load_state(self.path, 4, "this")["run"], 3)
        for number, source, message in ((3, "this", "cannot start"), (5, "this", "cannot start"),
                                        (4, "other", "another source")):
            with self.subTest(number=number, source=source), self.assertRaisesRegex(ValueError, message):
                endurance.load_state(self.path, number, source)
        (self.path / "target.img").write_bytes(b"disk" * 1023 + b"dusk")
        with self.assertRaisesRegex(ValueError, "not the one"):
            endurance.load_state(self.path, 4, "this")

    def test_the_series_has_an_end(self):
        endurance.save_state(self.path, dict(source_sha256="this", run=endurance.RUNS))
        with self.assertRaisesRegex(ValueError, "cannot start"):
            endurance.load_state(self.path, endurance.RUNS + 1, "this")


class Disk(unittest.TestCase):
    OLD = [b"new", b"old", b"older"]

    def check(self, versions, unsaved=None, *, new=None, outside="same", blocks=6, cut=False, state=None):
        state = dict(data=[0, 0], outside="same", blocks=6, versions=self.OLD) if state is None else state
        with mock.patch.object(endurance.layouts, "volume_baseline", return_value=outside), \
                mock.patch.object(endurance.kept, "image_state", return_value=(tuple(versions), unsaved)), \
                mock.patch.object(endurance, "space", return_value=blocks) as space:
            asks = endurance.check_disk(Path("disk"), state, new, cut=cut)
        self.state, self.space = state, space
        return asks

    def test_the_confirmed_text_with_its_history_and_nothing_else(self):
        self.assertFalse(self.check(self.OLD))
        for message, more in (("holds", dict(versions=[b"old", b"older"])), ("holds", dict(versions=[])),
                              ("holds", dict(versions=[b"new"], blocks=2)), ("outside", dict(outside="other")),
                              ("unsaved", dict(unsaved=b"newer")), ("7 blocks", dict(blocks=7))):
            with self.subTest(message=message, more=more), self.assertRaisesRegex(ValueError, message):
                self.check(**{"versions": self.OLD, **more})

    def test_a_power_cut_leaves_the_old_or_the_new_text(self):
        self.assertTrue(self.check(self.OLD, b"newer", new=b"newer", blocks=9, cut=True))
        self.assertEqual(self.state["versions"], self.OLD)
        self.assertFalse(self.check([b"newer", b"new", b"old"], new=b"newer", cut=True))
        self.assertEqual(self.state["versions"], [b"newer", b"new", b"old"])
        # The document is written before its kept text goes; the next start has nothing to ask.
        self.assertFalse(self.check([b"newer", b"new", b"old"], b"newer", new=b"newer", cut=True))
        self.assertFalse(self.check(self.OLD, b"new", cut=True))
        for versions, unsaved in (([b"old", b"older"], None), (self.OLD, b"garbage")):
            with self.subTest(versions=versions, unsaved=unsaved), self.assertRaises(ValueError):
                self.check(versions, unsaved, new=b"newer", cut=True)

    def test_a_clean_stop_needs_a_whole_disk(self):
        state = dict(data=[0, 0], outside="same", versions=self.OLD)
        self.check(self.OLD, blocks=5, state=state)
        self.assertEqual(state["blocks"], 5)
        self.assertEqual(self.space.call_args.kwargs, dict(clean=True, cut_before=False))
        self.check(self.OLD, cut=True, state=state)
        self.space.assert_not_called()
        self.check(self.OLD, blocks=5, state=state)
        self.assertEqual(self.space.call_args.kwargs, dict(clean=True, cut_before=True))

    def test_the_space_counts_from_the_first_full_history(self):
        state = dict(data=[0, 0], outside="same", versions=[b"new"])
        self.check([b"new"], blocks=3, state=state)
        self.assertNotIn("blocks", state)


class Load(unittest.TestCase):
    def run_load(self, *samples):
        given = iter(samples)
        self.now = None

        def idle():
            self.now = dict(next(given))
            return self.now
        session = types.SimpleNamespace(idle=idle, directory=Path("work"))
        report, state = dict(rounds=[]), dict(data=[0, 0], versions=[endurance.SHORT, endurance.LONG])
        with mock.patch.object(endurance, "one_round", return_value=([], 0.5)) as worked, \
                mock.patch.object(endurance, "space", side_effect=lambda *_: self.now.pop("disk", 6)), \
                mock.patch.object(endurance.time, "monotonic", side_effect=lambda: 0 if len(report["rounds"]) < len(samples) else 99):
            try:
                endurance.load(session, state, 1, report)
            finally:
                self.texts = [call.args[1] for call in worked.call_args_list]
        return report, state

    def test_each_round_is_compared_with_the_best_before_it(self):
        same = dict(used=10, handles={1: 4, 2: 5})
        report, state = self.run_load(same, dict(same, used=9), dict(used=9, handles={1: 4, 7: 5}))
        self.assertEqual(self.texts, [endurance.LONG, endurance.SHORT, endurance.LONG])
        self.assertEqual(state["versions"], [endurance.LONG, endurance.SHORT, endurance.LONG])
        self.assertEqual([entry["wrong"] for entry in report["rounds"]], [[], [], []])
        for now in (dict(same, used=11), dict(same, handles={1: 4, 2: 6}), dict(same, handles={1: 4}), dict(same, disk=7)):
            with self.subTest(now=now), self.assertRaisesRegex(ValueError, "after round 2"):
                self.run_load(same, now)

    def test_a_rise_after_a_fall_is_seen(self):
        with self.assertRaisesRegex(ValueError, "after round 3: 25 more pages"):
            self.run_load(*(dict(used=used, handles={1: 4}) for used in (100, 50, 75)))


class Apps(unittest.TestCase):
    END = b"WINDOW:EXIT_SLOT:7\r\nWINDOW:EXIT_PID:8\r\nWINDOW:EXIT_CODE:0\r\nWINDOW:EXIT_STEP:0\r\n"
    SAVE = b"SAVE:ACK:COUNT:1\r\nSAVE:ACK:OBJECT:0\r\nSAVE:ACK:LENGTH:7\r\n"

    def acks(self, log, closed, saves=0):
        return endurance.cold.product_acks(endurance.without_closed(log, closed, saves))

    def test_only_the_compositor_may_name_a_step(self):
        named = self.END.replace(b"STEP:0", b"STEP:4294967302")
        self.assertEqual(self.acks(named.replace(b"SLOT:7", b"SLOT:0004"), 1), [])
        for bad in (named, named.replace(b"SLOT:7", b"SLOT:14"),
                    named.replace(b"SLOT:7", b"SLOT:4").replace(b"CODE:0", b"CODE:1")):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                self.acks(bad, 1)

    def test_files_that_opened_again_counts_from_one(self):
        log = self.SAVE + self.END + self.SAVE
        self.assertEqual(self.acks(log, 1, 1), [dict(count=1, object=0, length=7)])
        with self.assertRaisesRegex(ValueError, "Skipped"):
            self.acks(log, 1)

    def test_an_app_ends_only_when_it_was_closed(self):
        self.assertEqual(self.acks(self.END + self.SAVE, 1), [dict(count=1, object=0, length=7)])
        self.assertEqual(self.acks(self.SAVE + self.END[:30], 1), [dict(count=1, object=0, length=7)])
        for log, closed in ((self.END, 0), (self.END * 2, 1), (self.END.replace(b"CODE:0", b"CODE:3"), 1),
                               (self.END + b"WINDOW:FAULT_SLOT:7\r\n", 1)):
            with self.subTest(log=log, closed=closed), self.assertRaises(ValueError):
                self.acks(log, closed)


class Log(unittest.TestCase):
    """The log of two hours, without a machine."""
    BOOT, SAMPLE = b"KERNEL:ENTRY\r\n", b"RES:1000:45405:20131:0:1:2:16\r\n"

    def setUp(self):
        self.log = self.BOOT
        self.session = endurance.Session.__new__(endurance.Session)
        self.session.raw = lambda: self.log
        self.session.machine = types.SimpleNamespace(kernel=self.session.recent)
        self.session.start = self.session.checked = len(self.BOOT)
        self.session.closed = self.session.earlier = 0

    def one_round(self, more=b""):
        self.log += Apps.SAVE + self.SAMPLE * 9000 + more + b"WINDOW:SCREEN:1\r\n" * 2000
        self.assertEqual(len(self.session.acks()), 1)
        self.log += Apps.END * 5
        self.session.closed, self.session.earlier = 5, 1

    def test_the_readers_get_the_start_and_the_last_round(self):
        for _ in range(20):
            self.one_round()
            self.session.forget()
            self.assertEqual(self.session.machine.kernel(), self.BOOT)
        self.assertGreater(len(self.log), 16 * endurance.cold.preview.SERIAL_LIMIT)

    def test_a_round_is_checked_before_it_is_left_out(self):
        for bad in (b"WINDOW:FAULT_SLOT:7\r\n", Apps.END):
            with self.subTest(bad=bad):
                self.setUp()
                self.one_round()
                self.log += bad
                with self.assertRaises(ValueError):
                    self.session.forget()


class Starts(unittest.TestCase):
    def cuts(self, number: int, starts: int) -> list[bool]:
        """Which starts end with a power cut, without a machine."""
        with tempfile.TemporaryDirectory() as folder, mock.patch.multiple(
                endurance, load=mock.DEFAULT, Session=mock.DEFAULT, cold_start=mock.DEFAULT, check_disk=mock.DEFAULT,
                space=mock.DEFAULT), \
                mock.patch.object(endurance.layouts, "started") as started, \
                mock.patch.object(endurance.installer.run_tpm, "backend"):
            endurance.cold_start.return_value = True
            endurance.check_disk.return_value = False
            directory = Path(folder)
            (directory / "tpm-state").mkdir()
            report = dict(rounds=[dict(save_s=0.5)], starts=[])
            endurance.run(directory, dict(versions=["baryonx"], data=[0, 0]), number, 0, starts, 1, report, {}, "qemu")
            self.devices = started.call_args.kwargs["devices"]
            return [entry["cut_after"] is not None for entry in report["starts"]]

    def test_only_even_runs_lose_power_and_never_at_their_last_stop(self):
        self.assertEqual(self.cuts(1, 10), [False] * 10)
        self.assertEqual(self.cuts(2, 10), [True, False] * 5)
        self.assertEqual(self.cuts(2, 3), [True, False, False])

    def test_every_device_has_a_slot_of_its_own(self):
        self.cuts(1, 1)
        slots = re.findall(r"addr=(0x[0-9a-f]+)", " ".join(self.devices))
        self.assertIn("0x7", slots)  # The kernel looks for the network card only here.
        slots += ["0x2", "0x6"]  # The screen and the random numbers of `layouts.started`.
        self.assertEqual(len(slots), len(set(slots)), slots)


if __name__ == "__main__":
    unittest.main()
