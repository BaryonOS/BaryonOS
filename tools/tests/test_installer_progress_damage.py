"""#1209: run the native compositor's installer damage decision on the host."""

import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from unittest.mock import patch

HERE = Path(__file__).resolve().parent
SESSION = HERE.parents[1] / 'sdk/examples/window-session'


class InstallerDamageTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if not shutil.which('cargo') or not shutil.which('rustc'):
            raise unittest.SkipTest('existing Rust toolchain unavailable')
        env = dict(os.environ, RUSTUP_AUTO_INSTALL='0')
        for tool in ('cargo', 'rustc'):
            probe = subprocess.run(
                [tool, '+1.101.0', '--version'], env=env, text=True,
                capture_output=True, timeout=10)
            if probe.returncode:
                raise unittest.SkipTest('pinned Rust 1.101.0 toolchain unavailable')

    def test_progress_and_controls(self):
        with tempfile.TemporaryDirectory(prefix='installer-damage-') as name:
            out = Path(name)
            env = dict(os.environ, RUSTUP_AUTO_INSTALL='0', CARGO_PROFILE_DEV_PANIC='unwind',
                       CARGO_BUILD_BUILD_DIR=str(out / 'build'), OUT_DIR=name)

            def run(*command):
                result = subprocess.run(command, cwd=out, env=env, text=True,
                                        capture_output=True, timeout=120)
                self.assertEqual(result.returncode, 0, result.stderr + result.stdout)
                return result.stdout

            # main.rs is a no_main binary. Compile its actual frame logic against
            # the locked host library, including the same renderer and tile grid.
            src = (SESSION / 'src/main.rs').read_text(encoding='utf-8')
            start = src.index('#[derive(PartialEq)]\nstruct ProgressFrame')
            end = src.index('fn repaint(', start)
            (out / 'frame.rs').write_text(src[start:end], encoding='utf-8')
            start = src.index('if let Some(installer) = scene.shell.installer() {', end)
            end = src.index('\n        }', start) + len('\n        }')
            (out / 'update.rs').write_text(src[start:end], encoding='utf-8')

            messages = run('cargo', '+1.101.0', 'build', '--locked', '--offline', '--lib',
                           '--target-dir', out / 'target', '--manifest-path', SESSION / 'Cargo.toml',
                           '--message-format=json-render-diagnostics')
            libs = {}
            for line in messages.splitlines():
                event = json.loads(line)
                for path in event.get('filenames', []):
                    if path.endswith('.rlib'):
                        libs[event['target']['name']] = Path(path)
            binary = out / ('damage.exe' if os.name == 'nt' else 'damage')
            run('rustc', '+1.101.0', '--edition=2021', '--test', HERE / 'installer_progress_damage.rs',
                *(f'-Ldependency={d}' for d in {lib.parent for lib in libs.values()}),
                '--extern', f"nieuw_os_graphics={libs['nieuw_os_graphics']}",
                '--extern', f"nieuw_os_window_session={libs['nieuw_os_window_session']}",
                '-o', binary)
            self.assertIn('1 passed', run(binary))


class ToolchainAvailabilityTests(unittest.TestCase):
    def test_missing_pin_skips_before_building_without_auto_install(self):
        absent = subprocess.CompletedProcess([], 1, '', 'toolchain not installed')
        with patch.object(shutil, 'which', return_value='/existing/tool'), \
                patch.object(subprocess, 'run', return_value=absent) as run:
            with self.assertRaisesRegex(unittest.SkipTest, 'pinned Rust 1.101.0'):
                InstallerDamageTests.setUpClass()
        self.assertEqual(run.call_count, 1)
        self.assertEqual(run.call_args.args[0], ['cargo', '+1.101.0', '--version'])
        self.assertEqual(run.call_args.kwargs['env']['RUSTUP_AUTO_INSTALL'], '0')

    def test_both_pinned_tools_must_be_available(self):
        present = subprocess.CompletedProcess([], 0, 'version', '')
        with patch.object(shutil, 'which', return_value='/existing/tool'), \
                patch.object(subprocess, 'run', return_value=present) as run:
            InstallerDamageTests.setUpClass()
        self.assertEqual([call.args[0] for call in run.call_args_list], [
            ['cargo', '+1.101.0', '--version'], ['rustc', '+1.101.0', '--version']])
