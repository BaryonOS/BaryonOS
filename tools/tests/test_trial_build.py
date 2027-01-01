import os
import tempfile
import tomllib
import unittest
import unittest.mock
from pathlib import Path

from common import ROOT
from build import MEASURE_FEATURE, SIGNED_DESKTOP_LOADER, build, trial_computer, trial_name


class TrialName(unittest.TestCase):
    """The name of the one computer of a trial installation (issue #2398)."""

    def name(self, content, loader=SIGNED_DESKTOP_LOADER, directory=None):
        with tempfile.TemporaryDirectory(dir=directory) as d:
            path = Path(d) / "name"
            path.write_bytes(content)
            with unittest.mock.patch.dict(os.environ, BARYON_TRIAL_EK_NAME=str(path)):
                return trial_name(loader)

    def test_only_a_name_outside_the_repository_makes_a_trial(self):
        good = b"\0\x0c" + bytes(range(48))
        rsa = b"\0\x0b" + bytes(range(32)) + bytes(16)
        curve = rsa[:34] + b"\1" + bytes(15)
        for name in (good, rsa, curve):
            self.assertIsNotNone(self.name(name))
        for bad in (b"", good[:-1], good + b"\0", b"\0\x0b" + good[2:], rsa[:34] + b"\2" + bytes(15),
                    rsa[:-1] + b"\1", b"\0\x0d" + good[2:]):
            with self.assertRaises(ValueError) as caught:
                self.name(bad)
            self.assertNotIn(tempfile.gettempdir(), str(caught.exception))
        with self.assertRaises(ValueError):
            self.name(good, loader=None)
        with self.assertRaises(ValueError):
            self.name(good, directory=ROOT / "tools")

    def test_a_missing_name_stops_and_no_setting_is_no_trial(self):
        for setting in (dict(BARYON_TRIAL_EK_NAME="/nonexistent/name"), dict(BARYON_TRIAL_EK_NAME=""),
                        dict(OLD_TRIAL_EK_NAME="/nonexistent/name"),
                        dict(BARYON_TRIAL_NAME="/nonexistent/name"), dict(BARYON_TRIAL_EK="")):
            with unittest.mock.patch.dict(os.environ, setting), self.assertRaises(ValueError):
                trial_name(SIGNED_DESKTOP_LOADER)
        with unittest.mock.patch.dict(os.environ):
            os.environ.pop("BARYON_TRIAL_EK_NAME", None)
            self.assertIsNone(trial_name(SIGNED_DESKTOP_LOADER))

    def test_the_devices_belong_only_to_a_trial_and_no_message_has_them(self):
        good = b"60:1b36000c/00:1b360010/58:1b36000d/0000000000080000"
        name = Path("/name")

        def devices(content, trial=name, directory=None):
            with tempfile.TemporaryDirectory(dir=directory) as d:
                path = Path(d) / "devices"
                path.write_bytes(content)
                with unittest.mock.patch.dict(os.environ, BARYON_TRIAL_COMPUTER=str(path)):
                    return trial_computer(trial)

        self.assertIsNotNone(devices(good))
        self.assertIsNotNone(devices(b"--:--------" + good[11:]))
        for bad in (b"", good + b"\n", good[:-1], good[:35], good.upper(), good[:11] + b"/--:--------" + good[23:]):
            with self.assertRaises(ValueError) as caught:
                devices(bad)
            for private in (tempfile.gettempdir(), "1b36"):
                self.assertNotIn(private, str(caught.exception))
        for more in (dict(trial=None), dict(directory=ROOT / "tools")):
            with self.assertRaises(ValueError):
                devices(good, **more)
        for missing in ("", "/nonexistent/devices"):
            with unittest.mock.patch.dict(os.environ, BARYON_TRIAL_COMPUTER=missing), self.assertRaises(ValueError):
                trial_computer(name)
        with unittest.mock.patch.dict(os.environ):
            os.environ.pop("BARYON_TRIAL_COMPUTER", None)
            self.assertIsNone(trial_computer(name))

    def test_no_other_profile_brings_the_kernel_for_one_computer(self):
        features = tomllib.loads((ROOT / "kernel/Cargo.toml").read_text())["features"]
        self.assertEqual(features["trial-computer"], ["trial-installation"])
        for name in ("trial-computer", "trial-installation"):
            self.assertEqual([one for one, brings in features.items() if name in brings],
                             ["trial-computer"] if name == "trial-installation" else [])

    def test_the_measurement_of_a_tpm_is_built_for_one_computer_and_alone(self):
        with tempfile.TemporaryDirectory() as outside, unittest.mock.patch.dict(os.environ):
            os.environ.pop("BARYON_TRIAL_EK_NAME", None)
            with self.assertRaisesRegex(ValueError, "one computer"):
                build(kernel_feature=MEASURE_FEATURE)
            path = Path(outside) / "name"
            path.write_bytes(b"\0\x0c" + bytes(range(48)))
            os.environ["BARYON_TRIAL_EK_NAME"] = str(path)
            self.assertEqual(trial_name(None, MEASURE_FEATURE), path.resolve())
            with self.assertRaisesRegex(ValueError, "belongs only"):
                build(kernel_feature=f"{MEASURE_FEATURE},milestone-m2")
            with self.assertRaises(ValueError):
                trial_name(None, "native-hw-inventory")


if __name__ == "__main__":
    unittest.main()
