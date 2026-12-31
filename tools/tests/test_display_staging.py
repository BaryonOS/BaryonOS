"""Compile actual private staging code with explicit host-only adapters."""
from pathlib import Path
import os
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]


class DisplayStagingTests(unittest.TestCase):
    def test_production_module(self):
        env = os.environ.copy()
        env["BARYON_DISPLAY_STAGING"] = str(ROOT / "kernel/src/m2/m3/display/staging.rs")
        env["BARYON_DISPLAY_WIRE"] = str(ROOT / "sdk/display-client/src/wire.rs")
        with tempfile.TemporaryDirectory(prefix="baryon-display-staging-") as temporary:
            binary = Path(temporary) / "display-staging-tests"
            source = Path(temporary) / "display_staging.rs"
            source.write_text((ROOT / "tools/tests/display_staging.rs").read_text().replace(
                "BARYON_DISPLAY_WIRE_PATH", env["BARYON_DISPLAY_WIRE"]))
            built = subprocess.run(
                ["rustc", "+1.101.0", "--edition=2021", "--test",
                 str(source), "-o", str(binary)],
                env=env, text=True, capture_output=True, timeout=60, check=False,
            )
            self.assertEqual(built.returncode, 0, built.stdout + built.stderr)
            tested = subprocess.run(
                [str(binary)], text=True, capture_output=True, timeout=60, check=False,
            )
            self.assertEqual(tested.returncode, 0, tested.stdout + tested.stderr)
            print(tested.stdout, end="")


if __name__ == "__main__":
    unittest.main()
