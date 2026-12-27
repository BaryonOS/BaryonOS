"""Run the actual x86-64 kernel and SDK intrinsics against guard pages on Linux hosts."""
from pathlib import Path
import platform
import shutil
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]

@unittest.skipUnless(platform.system() == 'Linux' and platform.machine() == 'x86_64',
                     'guard-page/assembly harness requires Linux x86-64')
class KernelMemoryBoundaryTests(unittest.TestCase):
    def test_actual_intrinsics_optimized_guard_page_harness(self):
        self.check_intrinsics([], 7)

    def test_native_sdk_intrinsics(self):
        self.check_intrinsics(['--cfg', 'sdk_memory'], 6)

    def check_intrinsics(self, flags, expected):
        rustc = shutil.which('rustc')
        if rustc is None:
            self.skipTest('existing Rust toolchain unavailable')
        with tempfile.TemporaryDirectory(prefix='nieuw-os-memory-') as directory:
            binary = Path(directory) / 'boundaries'
            built = subprocess.run([rustc, '+1.100.0', '--edition', '2021', '--test', *flags,
                '-C', 'opt-level=3', str(ROOT / 'tools/tests/native_memory_boundaries.rs'),
                '-o', str(binary)], cwd=ROOT, text=True, capture_output=True, timeout=60)
            self.assertEqual(built.returncode, 0, built.stdout + built.stderr)
            ran = subprocess.run([str(binary), '--test-threads=1'], cwd=ROOT,
                text=True, capture_output=True, timeout=60)
            self.assertEqual(ran.returncode, 0, ran.stdout + ran.stderr)
            self.assertIn(f'{expected} passed', ran.stdout)

if __name__ == '__main__':
    unittest.main()
