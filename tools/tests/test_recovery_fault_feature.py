"""The fault injection of window_faults.rs can never be part of a product image."""
from pathlib import Path
import sys
import tomllib
import unittest

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))
import build
from common import ROOT

FEATURE = build.WINDOW_RECOVERY_FEATURE
GATE = f'#[cfg(feature = "{FEATURE}")]'
SOURCE = ROOT / "kernel/src"


class RecoveryFaultFeature(unittest.TestCase):
    def test_no_feature_or_default_enables_it(self):
        features = tomllib.loads((ROOT / "kernel/Cargo.toml").read_text(encoding="utf-8"))["features"]
        self.assertEqual(features[FEATURE], ["native-window-session-net"])
        self.assertEqual([name for name, enabled in features.items() if FEATURE in enabled], [])
        self.assertNotIn(FEATURE, build.PRODUCT_DISPLAY_FEATURES)

    def test_every_use_is_behind_the_feature(self):
        lines = (SOURCE / "m2/m3/window_session.rs").read_text(encoding="utf-8").splitlines()
        uses = [i for i, line in enumerate(lines) if "window_faults" in line or line.strip().startswith("faults::")]
        self.assertEqual(len(uses), 2)
        for i in uses:
            self.assertEqual(lines[i - 1].strip(), GATE)
        lines = (SOURCE / "m2/m3/keyring.rs").read_text(encoding="utf-8").splitlines()
        self.assertEqual(lines[next(i for i, line in enumerate(lines) if "fn entropy_pending" in line) - 1], GATE)

    def test_only_that_module_injects(self):
        for text in (b"RECOVERY:T0:", b"window_faults.rs", b"opt/baryonos/fault"):
            found = {p.name for p in SOURCE.rglob("*.rs") if text in p.read_bytes()}
            self.assertEqual(found, {"window_session.rs"} if text == b"window_faults.rs" else {"window_faults.rs"})


if __name__ == "__main__":
    unittest.main()
