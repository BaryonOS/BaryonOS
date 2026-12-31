import sys
from pathlib import Path
from unittest import TestCase, main, mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import build
import run_signed_desktop as rsd


class SignedDesktop(TestCase):
    def test_the_desktop_verdict_needs_the_exact_loader_decision(self):
        for name, (_, lines) in rsd.CASES.items():
            serial = "".join(f"{line}\n" for line in lines).encode() + rsd.SIGNED + b"desktop\n"
            other = rsd.CASES["recovery" if name == "release" else "release"][1]
            with self.subTest(name), mock.patch.object(rsd.net, "evaluate_product", return_value=(True, None)) as desktop:
                self.assertEqual(rsd.verdict(serial, lines), (True, None))
                self.assertEqual(desktop.call_args.args, ("no-nic", b"desktop\n"))
                self.assertFalse(rsd.verdict(serial, other)[0])
                self.assertFalse(rsd.verdict(serial.replace(lines[-1].encode() + b"\n", b""), lines)[0])

    def test_a_loader_without_a_signed_image_never_passes(self):
        lines = rsd.CASES["release"][1]
        self.assertFalse(rsd.verdict("".join(f"{line}\n" for line in lines).encode() + b"desktop\n", lines)[0])

    def test_a_trial_needs_exactly_its_own_kernel_lines(self):
        for _, lines, trial, runs in rsd.TRIAL:
            head = "".join(f"{line}\n" for line in lines).encode() + rsd.SIGNED
            said = b"".join(b"UPDATE:TRIAL:%s\n" % line for line in trial)
            kernel = said + b"TPMCRB:CLEAR\n"
            with self.subTest(trial), mock.patch.object(rsd.net, "evaluate_product", return_value=(True, None)):
                self.assertEqual(rsd.verdict(head + kernel, lines, trial, "swtpm-crb", runs), (True, None))
                for wrong in (kernel + b"UPDATE:TRIAL:CONFIRMED\n", b"" if trial else b"UPDATE:TRIAL:UNHEALTHY\n"):
                    self.assertFalse(rsd.verdict(head + wrong, lines, trial, "swtpm-crb", runs)[0])
                if trial and not runs:  # a reset without TPM2_Shutdown after the verdict
                    for wrong in (said, b"TPMCRB:CLEAR\n" + said, said + b"TPMCRB:CLEAR_REFUSED\n"):
                        self.assertFalse(rsd.verdict(head + wrong, lines, trial, "swtpm-crb", runs)[0])

    def test_a_failure_with_a_tpm_needs_a_verified_tpm_at_every_start(self):
        lines, sessions, _ = rsd.FAILURE_CASES["failure-tpm"]
        said = [b"SESSION:%s\n" % line for line in rsd.FAILURES + sessions]
        # Only the first start makes the second copy.
        decisions = [[rsd.rpb.EMPTY_B, rsd.rpb.COPIED_B, *rsd.rpb.FLOOR_1], *[rsd.rpb.FLOOR_1] * 3, lines]
        ends = [said[0] + said[1], said[2] + said[3], said[4] + said[5], said[6], said[7]]

        def serial(classed=None, refused=b"WATCHDOG:TABLE_REJECTED\n"):
            return b"".join(b"BOOT:TPM:FAULT\n" * (start == classed) + "".join(f"{line}\n" for line in decision).encode()
                            + rsd.SIGNED + b"BOOT:EBS_OK\n" + refused + end
                            for start, (decision, end) in enumerate(zip(decisions, ends)))
        with mock.patch.object(rsd.net, "evaluate_product", return_value=(True, None)) as desktop:
            self.assertEqual(rsd.failure_verdict("failure-tpm", serial(), "swtpm-crb"), (True, None))
            self.assertEqual(desktop.call_args.kwargs["tpm_option"], "swtpm-crb")
            for start in range(5):
                self.assertFalse(rsd.failure_verdict("failure-tpm", serial(start), "swtpm-crb")[0], start)
            for wrong in (b"", b"WATCHDOG:TABLE_FOUND\n", b"WATCHDOG:TABLE_FOUND\nWATCHDOG:TABLE\n"):
                self.assertFalse(rsd.failure_verdict("failure-tpm", serial(refused=wrong), "swtpm-crb")[0], wrong)

    def test_only_a_product_desktop_takes_the_signed_loader(self):
        for kernel in (None, "native-window-session", "framebuffer"):
            with self.subTest(kernel), self.assertRaises(ValueError), \
                    mock.patch.object(build, "ensure_lockfile"), mock.patch.object(build, "source_hash", return_value="a"):
                build.build(build.SIGNED_DESKTOP_LOADER, kernel)

    def test_a_display_fault_waits_until_the_new_compositor_took_over(self):
        faults = rsd.DisplayFaults(Path("."), 0, connect=lambda *_: (mock.Mock(), None))
        shown = b"WINDOW:SETTINGS:SHOWN:%d\n" % rsd.net.RELINK_SHOWN
        restart, recovered = b"WINDOW:RESTART_GENERATION:0002\n", b"WINDOW:RECOVERIES:0001\n"
        for serial, sent in ((b"", 0), (shown, 1), (shown + restart, 1), (shown + restart + shown, 1),
                             (shown + restart + shown + recovered, 2), (shown + restart + shown + recovered, 2)):
            faults(serial, None)
            self.assertEqual(len(faults.actions), sent)

    def test_the_display_case_needs_all_restarts_and_the_reason(self):
        fault, restart = b"WINDOW:FAULT_SLOT:0004\n", b"WINDOW:RESTART_GENERATION:2\n"
        first = b"SESSION:RESTARTS=0:TOTAL=0:PREVIOUS=NONE\n" + (fault + restart) * 3 + fault + b"SESSION:RESTART\n"
        second = b"SESSION:RESTARTS=1:TOTAL=1:PREVIOUS=FAILED:CODE=INIT_EXIT:SECONDS=7\n"
        serial = rsd.SIGNED + first + rsd.SIGNED + second
        with mock.patch.object(rsd.net, "evaluate_product", return_value=(True, None)):
            self.assertTrue(rsd.display_verdict(serial)[0])
            for wrong in (serial.replace(fault, b"", 1), serial.replace(restart, b"", 1), serial.replace(b"INIT_EXIT", b""),
                          serial + rsd.SIGNED, serial.replace(b"SESSION:RESTART\n", b"")):
                self.assertFalse(rsd.display_verdict(wrong)[0])


if __name__ == "__main__":
    main()
