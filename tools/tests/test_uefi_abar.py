"""Run the product loader's private BAR5 helpers with a host firmware stub."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]


class UefiAbarTests(unittest.TestCase):
    def test_pool_ownership_and_bar_snapshot(self):
        cargo = shutil.which("cargo")
        if not cargo:
            self.skipTest("existing Rust toolchain unavailable")
        with tempfile.TemporaryDirectory(prefix="abar-") as directory:
            work = Path(directory)
            protocol = json.dumps(str(ROOT / "crates/boot-protocol"), ensure_ascii=False)
            (work / "Cargo.toml").write_text(f"""
[package]
name = "abar-host"
version = "0.1.0"
edition = "2021"
publish = false
[workspace]
[dependencies]
r-efi = {{ version = "=7.2.0", default-features = false }}
boot-protocol = {{ path = {protocol} }}
[[test]]
name = "pool"
path = "host.rs"
""", encoding="utf-8")
            # Compile the unchanged loader module with the tests in a child module.
            # The loader binary has test=false and its entry point requires UEFI.
            source = ROOT / "boot/loader/src/abar.rs"
            tests = Path(__file__).with_name("uefi_abar_pool.rs")
            (work / "abar.rs").write_text(
                source.read_text(encoding="utf-8") + "\nmod tests;\n", encoding="utf-8")
            (work / "abar").mkdir()
            shutil.copyfile(tests, work / "abar/tests.rs")
            (work / "host.rs").write_text("""
#![allow(dead_code)]
#![deny(unsafe_op_in_unsafe_fn)]
use r_efi::efi;
mod abar;
struct Firmware;
impl Firmware {
    fn services(&self) -> &efi::BootServices { unreachable!() }
    fn protocol<T>(&self, _: efi::Handle, _: efi::Guid) -> Result<*mut T, ()> { unreachable!() }
}
fn aligned<T>(p: *const T) -> bool { !p.is_null() && p.is_aligned() }
""", encoding="utf-8")
            env = dict(os.environ, RUSTUP_AUTO_INSTALL="0", CARGO_NET_OFFLINE="true",
                       CARGO_TARGET_DIR=str(work / "target"))
            for args in (["generate-lockfile"], ["test", "--locked", "--test", "pool"]):
                result = subprocess.run(
                    [cargo, "+1.101.0", *args, "--offline"], cwd=work, env=env,
                    stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=120)
                self.assertEqual(result.returncode, 0, result.stdout)
            self.assertIn("test result: ok. 2 passed", result.stdout)
