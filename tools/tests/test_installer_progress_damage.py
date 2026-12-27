"""#1209: run the native compositor's installer damage decision on the host."""

import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

HERE = Path(__file__).resolve().parent
SESSION = HERE.parents[1] / 'sdk/examples/window-session'


class InstallerDamageTests(unittest.TestCase):
    def test_progress_and_controls(self):
        if not shutil.which('cargo') or not shutil.which('rustc'):
            self.skipTest('existing Rust toolchain unavailable')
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

            messages = run('cargo', '+1.100.0', 'build', '--locked', '--offline', '--lib',
                           '--target-dir', out / 'target', '--manifest-path', SESSION / 'Cargo.toml',
                           '--message-format=json-render-diagnostics')
            libs = {}
            for line in messages.splitlines():
                event = json.loads(line)
                for path in event.get('filenames', []):
                    if path.endswith('.rlib'):
                        libs[event['target']['name']] = Path(path)
            binary = out / ('damage.exe' if os.name == 'nt' else 'damage')
            run('rustc', '+1.100.0', '--edition=2021', '--test', HERE / 'installer_progress_damage.rs',
                *(f'-Ldependency={d}' for d in {lib.parent for lib in libs.values()}),
                '--extern', f"nieuw_os_graphics={libs['nieuw_os_graphics']}",
                '--extern', f"nieuw_os_window_session={libs['nieuw_os_window_session']}",
                '-o', binary)
            self.assertIn('1 passed', run(binary))
