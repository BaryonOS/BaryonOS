import sys
from pathlib import Path
from unittest import TestCase, main, mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import run_sign_in_update as rsu
import run_window_sign_in as rsi

LINES, TRIAL = ["BOOT:MODE:TRIAL"], ["ATTEMPT:1", "CONFIRMED"]


def judge(end, **changes):
    boot = dict(control_error=None, evidence=dict(done=True), settle_completed=True, alive=True, returncode=0)
    result = dict(loader=LINES, trial=TRIAL, actions=[dict(step="desktop")])
    desktop = changes.pop("desktop", b"")
    for name, value in changes.items():
        (result if name in result else boot)[name] = value
    rsu.judge(result, boot, desktop, LINES, TRIAL, end)
    return result


class SignInUpdate(TestCase):
    def test_erasure_failure_does_not_log_guest_bytes(self):
        prefix = rsi.ORDER + b"private-neighbour" * 2
        with mock.patch.object(rsi, "guest_memory", return_value=prefix + b"sample"):
            with self.assertRaises(RuntimeError) as failure:
                rsi.First.gone(mock.Mock(pid=1), "sample")
        message = str(failure.exception)
        self.assertIn(f"0 at {len(prefix):#x}", message)
        for data in (prefix[-24:], b"sample"):
            self.assertNotIn(data.decode(), message)
            self.assertNotIn(data.hex(), message)

    def refuses(self, end, **changes):
        with self.subTest(end, **changes), self.assertRaises(ValueError):
            judge(end, **changes)

    def test_each_end_needs_its_own_evidence(self):
        stopped = dict(settle_completed=False, alive=False)
        judge("runs")
        judge("cut", **stopped, returncode=-9)
        judge("resets", **stopped, evidence=dict(done=False))
        for wrong in (stopped, dict(settle_completed=False), dict(evidence=dict(done=False))):
            self.refuses("runs", **wrong)
        self.refuses("cut", evidence=dict(done=False))
        # Still running, ended by a fault of QEMU, or gone before the fault of the case.
        for wrong in ({}, stopped | dict(returncode=1), stopped | dict(actions=[])):
            self.refuses("resets", **wrong)

    def test_the_lines_of_the_loader_and_of_the_trial_are_exact(self):
        for end in ("runs", "cut"):
            self.refuses(end, loader=[])
            self.refuses(end, trial=TRIAL[:1])
            self.refuses(end, trial=["ATTEMPT:1", "UNHEALTHY"])
            self.refuses(end, control_error="QMP")

    def test_a_confirmation_needs_a_desktop_before_it(self):
        lines = ["ATTEMPT:1", rsu.WAITS, "CONFIRMED"]
        for order, passes in (([rsu.DESKTOP, rsu.CONFIRMED], True), ([rsu.CONFIRMED, rsu.DESKTOP], False)):
            result = dict(loader=LINES, trial=lines, actions=[])
            boot = dict(control_error=None, evidence=dict(done=True), settle_completed=True, alive=True, returncode=0)
            with self.subTest(passes=passes):
                if passes:
                    rsu.judge(result, boot, b"\n".join(order), LINES, lines, "runs")
                else:
                    self.assertRaises(ValueError, rsu.judge, result, boot, b"\n".join(order), LINES, lines, "runs")

    def test_a_release_that_nobody_can_sign_in_to_must_not_be_confirmed(self):
        for name in ("ended", "unreadable", "silent"):
            for confirmed in (False, True):
                computer = mock.Mock(volume=b"." + rsu.RECORDS + b"." + rsu.RECORDS)
                computer.boot.return_value = dict(confirmed=confirmed)
                with self.subTest(name, confirmed=confirmed):
                    if confirmed:
                        self.assertRaises(ValueError, rsu.CASES[name], computer)
                    else:
                        rsu.CASES[name](computer)
                    self.assertEqual(computer.boot.call_args.args[2], [f"ATTEMPT:{1:020}", "UNHEALTHY"])
                    self.assertIs(computer.boot.call_args.kwargs["runs"], False)
                    self.assertEqual(computer.volume.count(rsu.RECORDS), 0 if name == "unreadable" else 2)

    def test_a_release_without_a_page_or_a_keyboard_goes_back_after_three_starts(self):
        for name, verdict in (("no-page", "UNHEALTHY"), ("no-keyboard", rsu.WAITS)):
            for confirmed, floor in ((False, 1), (True, 1), (False, 3)):
                computer = mock.Mock(state=(b"", b""))
                computer.boot.return_value = dict(confirmed=confirmed, usb=["STARTED"], no_ps2=True)
                with self.subTest(name, confirmed=confirmed, floor=floor), \
                        mock.patch.object(rsu.rpb, "live_floor", return_value=floor):
                    if confirmed or floor == 3:
                        self.assertRaises(ValueError, rsu.CASES[name], computer)
                        continue
                    rsu.CASES[name](computer)
                    *trials, back = [call.args for call in computer.boot.call_args_list]
                    self.assertEqual([args[2] for args in trials], [rsu.attempt(number, verdict) for number in (1, 2, 3)])
                    self.assertEqual([call.kwargs.get("runs", True) for call in computer.boot.call_args_list],
                                     [name == "no-keyboard"] * 3 + [True])
                    self.assertEqual(back, (rsu.SignIn, [rsu.EXHAUSTED, *rsu.REFUSED]))

    def test_a_healthy_release_with_a_late_page_is_kept(self):
        for confirmed, floor in ((True, 3), (False, 3), (True, 1)):
            computer = mock.Mock(state=(b"", b""))
            computer.boot.return_value = dict(confirmed=confirmed)
            with self.subTest(confirmed=confirmed, floor=floor), \
                    mock.patch.object(rsu.rpb, "live_floor", return_value=floor):
                if not confirmed or floor == 1:
                    self.assertRaises(ValueError, rsu.CASES["late-page"], computer)
                    continue
                rsu.CASES["late-page"](computer)
                self.assertEqual(computer.boot.call_args_list[0].args[2], rsu.attempt(1, rsu.WAITS, "CONFIRMED"))

    def damaged_start(self, spoil=None, power=None):
        """`both_damaged` on a computer whose start changes one byte of `spoil`, or nothing.

        Not run here: the loader's choice of the recovery copy, the TPM's refusal of the password,
        the real disk writes and the real end of the start. `--case both-damaged` checks them in a
        virtual machine.
        """
        computer = mock.Mock(state=(bytes(4096), b"variables"), volume=bytes(4096))

        def boot(person, lines, **_):
            if lines is rsu.RECOVERS and spoil:
                changed = bytes(1025) + b"x" + bytes(3070)
                if spoil == "store":
                    computer.state = changed, computer.state[1]
                else:
                    computer.volume = changed
            return dict(power=[power or getattr(person, "ends", b"").decode()], tpm_failed_attempts=0)
        computer.boot.side_effect = boot
        with mock.patch.object(rsu.rpb, "place"), mock.patch.object(rsu.rpb.ru, "mutate"), \
                mock.patch.object(rsu.rpb, "live_floor", return_value=1):
            rsu.both_damaged(computer)
        return [call.args[0] for call in computer.boot.call_args_list]

    def test_a_start_of_the_recovery_copy_may_not_change_the_disk(self):
        self.assertEqual(self.damaged_start(), [rsu.Restarts, rsu.ShutsDown, rsu.SignIn])
        for spoil, name in (("store", "update store"), ("volume", "volume")):
            with self.subTest(spoil), self.assertRaisesRegex(ValueError, rf"the {name} changed in sectors \[2\]"):
                self.damaged_start(spoil)

    def test_the_start_must_end_as_the_person_asked(self):
        self.assertRaises(ValueError, self.damaged_start, power="POWER:RESET:WRITE")

    def test_changed_sectors_include_a_changed_length(self):
        self.assertEqual(rsu.changes(b"a" * 1024, b"a" * 1024), [])
        self.assertEqual(rsu.changes(b"a" * 1024, b"a" * 1025), [2])
        self.assertEqual(rsu.changes(b"a" * 1024, b"a" * 512), [1])
        self.assertEqual(rsu.changes(bytes(512 * 20), b"a" * 512 * 20), list(range(8)))

    def test_a_disk_without_account_records_cannot_show_unreadable_accounts(self):
        self.assertRaises(ValueError, rsu.without_accounts, b"empty")

    def test_the_first_boot_of_every_sign_in_case_names_its_volume(self):
        for case, boots in rsi.CASES.items():
            self.assertIsNotNone(getattr(boots[0], "volume", None), case)


if __name__ == "__main__":
    main()
