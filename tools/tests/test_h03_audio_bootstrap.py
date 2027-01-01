"""Keep H03 TEST bootstrap isolated and capless construction in reviewed kernel paths."""
from __future__ import annotations

import importlib.util
from pathlib import Path
import sys
import tomllib
import unittest

ROOT = Path(__file__).resolve().parents[2]
FEATURE = "test-h03-audio-bootstrap"
IPC_FEATURE = "test-h03-audio-ipc"
FULL_FEATURE = "test-h03-audio-full"
RIGHT_FEATURE = "test-h03-audio-right"
PCM_FEATURE = "test-h03-audio-pcm"
HDA_FEATURE = "test-h03-audio-hda"
H03_FEATURES = {FEATURE, IPC_FEATURE, FULL_FEATURE, RIGHT_FEATURE, PCM_FEATURE, HDA_FEATURE}
sys.path.insert(0, str(ROOT / "tools"))


class H03BootstrapIsolationTests(unittest.TestCase):
    def test_only_the_h03_test_profile_selects_capless_bootstrap(self) -> None:
        features = tomllib.loads((ROOT / "kernel/Cargo.toml").read_text())["features"]
        self.assertEqual(features[FEATURE], ["native-sdk-app"])
        self.assertEqual(features[IPC_FEATURE], [FEATURE])
        self.assertEqual(features[FULL_FEATURE], [IPC_FEATURE])
        self.assertEqual(features[RIGHT_FEATURE], [IPC_FEATURE])
        self.assertEqual(features[HDA_FEATURE], [PCM_FEATURE, "native-hda"])

        def reaches_h03(name: str, seen: set[str]) -> bool:
            if name == FEATURE:
                return True
            if name in seen:
                return False
            seen.add(name)
            return any(reaches_h03(dep, seen) for dep in features.get(name, ()) if dep in features)

        # CE3: only the explicitly reviewed H03 TEST features reach the capless constructor.
        self.assertEqual({name for name in features if reaches_h03(name, set())}, H03_FEATURES)

        spec = importlib.util.spec_from_file_location("h03_build_profiles", ROOT / "tools/build.py")
        assert spec is not None and spec.loader is not None
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        for feature in H03_FEATURES:
            self.assertEqual(module.KERNEL_FEATURES.count(feature), 1)
        self.assertEqual({profile for profile in module.KERNEL_FEATURES
                          if reaches_h03(profile, set())}, H03_FEATURES)

        kernel = ROOT / "kernel/src"
        callers = [path.relative_to(ROOT).as_posix() for path in kernel.rglob("*.rs")
                   if ".create_capless_endpoint(" in path.read_text()]
        # PPR uses two separate runtime channels with principal/lifetime checks.
        self.assertEqual(sorted(callers), ["kernel/src/m2/m3/h03_audio.rs",
                                           "kernel/src/m2/m3/window_preferences.rs"])


if __name__ == "__main__":
    unittest.main()
