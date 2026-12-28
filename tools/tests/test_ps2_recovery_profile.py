"""Behavioral profile selection checks; no compiler or QEMU execution."""
import os
from pathlib import Path
import sys
import subprocess
import tomllib
import unittest.mock

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))
import build
import build_materiaal

PROFILE = "test-window-session-ps2-late"


class Selected(Exception):
    pass


class Ps2RecoveryProfileTests(unittest.TestCase):
    def selection(self, profile):
        with unittest.mock.patch.dict(os.environ, {}, clear=True), \
                unittest.mock.patch.object(build, "ensure_lockfile"), \
                unittest.mock.patch.object(build, "source_hash", return_value="source"), \
                unittest.mock.patch.object(subprocess, "run", side_effect=AssertionError("unexpected subprocess")), \
                unittest.mock.patch.object(build_materiaal, "build_users", side_effect=Selected) as users:
            with self.assertRaises(Selected):
                build.build(kernel_feature=profile)
            return users.call_args.kwargs

    def test_selects_same_window_users_as_xhci_fixture(self):
        self.assertIn(PROFILE, build.WINDOW_FEATURES)
        self.assertEqual(self.selection(PROFILE), self.selection("session-xhci-hid"))
        self.assertTrue(self.selection(PROFILE)["fault_injection"])
        normal = self.selection("native-window-session")
        self.assertFalse(normal["fault_injection"])
        self.assertTrue(normal["window_session"])
        self.assertFalse(normal["probe"])

    def test_alias_is_opt_in_and_absent_from_product_defaults(self):
        config = tomllib.loads((TOOLS.parent / "kernel/Cargo.toml").read_text())
        features = config["features"]
        self.assertEqual(features[PROFILE], ["session-xhci-hid"])
        def closure(name, seen):
            if name in seen:
                return
            seen.add(name)
            for dependency in features.get(name, []):
                closure(dependency, seen)
        for root in ("default", "native-window-session", "native-window-session-net", "native-window-session-product"):
            seen = set()
            closure(root, seen)
            self.assertNotIn(PROFILE, seen)


if __name__ == "__main__":
    unittest.main()
