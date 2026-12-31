import os
import tempfile
import unittest
import unittest.mock
from pathlib import Path

from common import ROOT
from build import SIGNED_DESKTOP_LOADER, trial_name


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


if __name__ == "__main__":
    unittest.main()
