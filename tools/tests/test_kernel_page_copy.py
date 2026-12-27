"""#1209: check the kernel's actual byte and page output on guarded host RAM."""

import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]


class KernelPageCopyTests(unittest.TestCase):
    def test_write_plan(self):
        if not shutil.which("rustc") or not shutil.which("cargo"):
            self.skipTest("existing Rust toolchain unavailable")
        with tempfile.TemporaryDirectory(prefix="kernel-page-copy-") as name:
            out = Path(name)
            env = dict(os.environ, RUSTUP_AUTO_INSTALL="0", OUT_DIR=name, CARGO_PROFILE_DEV_PANIC="unwind",
                       CARGO_BUILD_BUILD_DIR=str(out / "build"))

            def run(*command):
                result = subprocess.run(command, cwd=ROOT, env=env, text=True,
                                        capture_output=True, timeout=60)
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                return result.stdout

            # Compile just the production function with a host scratch mapping.
            source = (ROOT / "kernel/src/m2/m3/m4.rs").read_text(encoding="utf-8")
            start = source.index("pub(super) fn write_plan(")
            end = source.index("\n}", start) + 2
            (out / "write_plan.rs").write_text(source[start:end], encoding="utf-8")
            run("cargo", "+1.100.0", "build", "--locked", "--offline", "--lib",
                "-p", "kernel-core", "--target-dir", out / "target")
            library = out / "target/debug/libkernel_core.rlib"
            binary = out / ("copy.exe" if os.name == "nt" else "copy")
            run("rustc", "+1.100.0", "--edition=2021", "--test", "-O",
                "--extern", f"kernel_core={library}", Path(__file__).with_name("kernel_page_copy.rs"),
                "-o", binary)
            self.assertIn("6 passed", run(binary))
