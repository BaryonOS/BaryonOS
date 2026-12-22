import sys
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import build
import run_signed_desktop as rsd


class SignedDesktop(unittest.TestCase):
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
            kernel = b"".join(b"UPDATE:TRIAL:%s\n" % line for line in trial)
            with self.subTest(trial), mock.patch.object(rsd.net, "evaluate_product", return_value=(True, None)):
                self.assertEqual(rsd.verdict(head + kernel, lines, trial, "swtpm-crb", runs), (True, None))
                for wrong in (kernel + b"UPDATE:TRIAL:CONFIRMED\n", b"" if trial else b"UPDATE:TRIAL:UNHEALTHY\n"):
                    self.assertFalse(rsd.verdict(head + wrong, lines, trial, "swtpm-crb", runs)[0])

    def test_only_a_product_desktop_takes_the_signed_loader(self):
        for kernel in (None, "native-window-session", "framebuffer"):
            with self.subTest(kernel), self.assertRaises(ValueError), \
                    mock.patch.object(build, "ensure_lockfile"), mock.patch.object(build, "source_hash", return_value="a"):
                build.build(build.SIGNED_DESKTOP_LOADER, kernel)


if __name__ == "__main__":
    unittest.main()
