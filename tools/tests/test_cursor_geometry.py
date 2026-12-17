"""The generated cursor geometry matches its canonical source (ADR-CURSOR-ROLES-20261217)."""

import subprocess
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
GENERATOR = ROOT / "ui/design/cursor/generate_cursor.py"


class CursorGeometryDrift(unittest.TestCase):
    def test_generated_rust_is_current(self):
        result = subprocess.run(
            [sys.executable, "-B", "-I", str(GENERATOR), "--check"],
            cwd=ROOT, capture_output=True, text=True, timeout=60,
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)


if __name__ == "__main__":
    unittest.main()
