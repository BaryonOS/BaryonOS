"""Run the actual x86-64 kernel and SDK intrinsics against guard pages on Linux hosts."""
from pathlib import Path
import os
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

    def test_actual_write_plan_bounds_and_page_chunks(self):
        rustc = shutil.which('rustc')
        if rustc is None:
            self.skipTest('existing Rust toolchain unavailable')
        source = (ROOT / 'kernel/src/m2/m3/m4.rs').read_text()
        start = source.index('pub(super) fn write_plan')
        end = source.index('{', start) + 1
        depth = 1
        while depth:
            depth += (source[end] == '{') - (source[end] == '}')
            end += 1
        logs = ROOT / 'build/readbatch-copy/host'
        logs.mkdir(parents=True, exist_ok=True)
        extracted = logs / 'actual-write-plan.rs'
        extracted.write_text(source[start:end])
        environment = dict(os.environ, BARYON_WRITE_PLAN_SOURCE=str(extracted))
        with tempfile.TemporaryDirectory(prefix='baryon-user-copy-') as directory:
            binary = Path(directory) / 'user-copy'
            commands = [
                [rustc, '+1.101.0', '--edition', '2021', '--test', '-C', 'opt-level=3',
                 str(ROOT / 'tools/tests/user_copy_boundaries.rs'), '-o', str(binary)],
                [str(binary), '--test-threads=1'],
            ]
            for name, command in zip(('compile', 'run'), commands):
                result = subprocess.run(command, cwd=ROOT, env=environment,
                                        text=True, capture_output=True, timeout=60)
                log = logs / f'{name}.log'
                log.write_text(result.stdout + result.stderr)
                self.assertEqual(result.returncode, 0, f'see {log}')
            self.assertIn('2 passed', result.stdout)

    def check_intrinsics(self, flags, expected):
        rustc = shutil.which('rustc')
        if rustc is None:
            self.skipTest('existing Rust toolchain unavailable')
        with tempfile.TemporaryDirectory(prefix='nieuw-os-memory-') as directory:
            binary = Path(directory) / 'boundaries'
            built = subprocess.run([rustc, '+1.101.0', '--edition', '2021', '--test', *flags,
                '-C', 'opt-level=3', str(ROOT / 'tools/tests/native_memory_boundaries.rs'),
                '-o', str(binary)], cwd=ROOT, text=True, capture_output=True, timeout=60)
            self.assertEqual(built.returncode, 0, built.stdout + built.stderr)
            ran = subprocess.run([str(binary), '--test-threads=1'], cwd=ROOT,
                text=True, capture_output=True, timeout=60)
            self.assertEqual(ran.returncode, 0, ran.stdout + ran.stderr)
            self.assertIn(f'{expected} passed', ran.stdout)

if __name__ == '__main__':
    unittest.main()
