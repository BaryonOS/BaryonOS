"""Keep the H03 capless bootstrap unreachable from ordinary build profiles."""
from __future__ import annotations

import importlib.util
from pathlib import Path
import sys
import tomllib
import unittest

ROOT = Path(__file__).resolve().parents[2]
FEATURE = "test-h03-audio-bootstrap"
sys.path.insert(0, str(ROOT / "tools"))


class H03BootstrapIsolationTests(unittest.TestCase):
    def test_only_the_h03_test_profile_selects_capless_bootstrap(self) -> None:
        features = tomllib.loads((ROOT / "kernel/Cargo.toml").read_text())["features"]
        self.assertEqual(features[FEATURE], ["native-sdk-app"])

        def reaches_h03(name: str, seen: set[str]) -> bool:
            if name == FEATURE:
                return True
            if name in seen:
                return False
            seen.add(name)
            return any(reaches_h03(dep, seen) for dep in features.get(name, ()) if dep in features)

        for name in features:
            if name != FEATURE:
                self.assertFalse(reaches_h03(name, set()), name)

        spec = importlib.util.spec_from_file_location("h03_build_profiles", ROOT / "tools/build.py")
        assert spec is not None and spec.loader is not None
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        self.assertIn(FEATURE, module.KERNEL_FEATURES)
        self.assertEqual(module.KERNEL_FEATURES.count(FEATURE), 1)
        for profile in module.KERNEL_FEATURES:
            if profile != FEATURE:
                self.assertFalse(reaches_h03(profile, set()), profile)

        kernel = ROOT / "kernel/src"
        callers = [path.relative_to(ROOT).as_posix() for path in kernel.rglob("*.rs")
                   if ".create_capless_endpoint(" in path.read_text()]
        self.assertEqual(callers, ["kernel/src/m2/m3/h03_audio.rs"])


if __name__ == "__main__":
    unittest.main()
