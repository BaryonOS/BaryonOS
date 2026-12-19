#!/usr/bin/env python3
"""Build the ring-3 TLS principal skeleton with its explicitly pinned app compiler."""
from __future__ import annotations
import json
import os
from pathlib import Path
import subprocess
import sys

EXAMPLE = Path(__file__).resolve().parent
ROOT = EXAMPLE.parents[2]
sys.path.insert(0, str(ROOT / "tools"))
from common import environment as toolchain_environment, sha256
from build_users import path_remaps

TOOLCHAIN = "1.100.0"
# The B1 backends need exactly one value each (services/net-tls/build.rs).
# CARGO_ENCODED_RUSTFLAGS replaces services/net-tls/.cargo/config.toml.
B1_CFGS = ['curve25519_dalek_backend="serial"', 'sha2_backend="soft"',
           'aes_backend="soft"', 'polyval_backend="soft"']


FIXTURES = EXAMPLE / "fixtures"
# Byte patterns that only TEST material contains: the fixture TAG, the time
# signature context (verifier) and every public TEST key or certificate.
TEST_MARKERS = (b"BTLS1FX1", b"BARYON-OS TEST-ONLY TLS1 TIME FIXTURE")


def test_material(image: bytes) -> list[str]:
    found = [marker.decode() for marker in TEST_MARKERS if marker in image]
    if not FIXTURES.is_dir():
        raise ValueError("Missing TLS1 TEST fixtures")
    fixtures = sorted(path for path in FIXTURES.iterdir() if path.name.startswith("TEST-tls1-"))
    if not fixtures:
        raise ValueError("Missing TLS1 TEST fixtures")
    for path in fixtures:
        if path.is_symlink() or not path.is_file():
            raise ValueError("Expected a regular TLS1 TEST fixture")
        material = path.read_bytes()
        if not material:
            raise ValueError("Empty TLS1 TEST fixture")
        if material in image:
            found.append(path.name)
    return found


# TEST-only profiles (K and B decisions on #1017); never a product image.
PROFILES = {"product": "native", "tls1-fixture": "native,test-tls1-fixture",
            "tls1-wrong-name": "native,test-tls1-wrong-name",
            "tls1-wrong-pin": "native,test-tls1-wrong-pin",
            "tls1-bad-time-signature": "native,test-tls1-bad-time-signature",
            "tls1-no-time": "native,test-tls1-no-time"}


def target_dir(profile: str, env: dict[str, str]) -> Path:
    if profile not in PROFILES:
        raise ValueError("Unknown TLS principal profile")
    if env.get("CARGO_TARGET_DIR"):
        return (ROOT / env["CARGO_TARGET_DIR"] / f"tls-principal-{profile}").resolve()
    suffix = "" if profile == "product" else f"-{profile}"
    return (ROOT / f"build/sdk-tls-principal-rust1100{suffix}").resolve()


def main() -> int:
    profile = sys.argv[1] if len(sys.argv) > 1 else "product"
    if len(sys.argv) > 2 or profile not in PROFILES:
        raise ValueError("usage: build.py [" + "|".join(PROFILES) + "]")
    features = PROFILES[profile]
    env = toolchain_environment()
    # common.environment intentionally keeps the kernel's 1.90 linker first.
    # Use the matching app linker explicitly, without changing the shell/default.
    version = subprocess.run(["rustc", f"+{TOOLCHAIN}", "-vV"], cwd=ROOT, env=env,
                             text=True, capture_output=True, check=True, timeout=15)
    if not version.stdout.startswith(f"rustc {TOOLCHAIN} "):
        raise ValueError("Unexpected TLS principal compiler")
    host = next(line.removeprefix("host: ") for line in version.stdout.splitlines()
                if line.startswith("host: "))
    sysroot = subprocess.run(["rustc", f"+{TOOLCHAIN}", "--print", "sysroot"], cwd=ROOT,
                             env=env, text=True, capture_output=True, check=True, timeout=15)
    linker = Path(sysroot.stdout.strip()) / "lib/rustlib" / host / "bin/rust-lld"
    if os.name == "nt":
        linker = linker.with_suffix(".exe")
    if not linker.is_file():
        raise ValueError("Matching pinned TLS principal linker is missing")
    flags = ["-C", "code-model=small", "-C", "relocation-model=static",
             "-C", "no-redzone=yes", "-C", f"linker={linker}",
             "-C", f"link-arg=-T{EXAMPLE / 'linker.ld'}", "-C", "link-arg=--no-pie",
             "-C", "link-arg=--build-id=none", "-C", "link-arg=-zmax-page-size=0x1000",
             *(arg for cfg in B1_CFGS for arg in ("--cfg", cfg)),
             *path_remaps(env)]
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
    env["CARGO_TARGET_DIR"] = str(target_dir(profile, env))
    command = ["cargo", f"+{TOOLCHAIN}", "build", "--offline", "--locked", "--release",
               "--manifest-path", str(EXAMPLE / "Cargo.toml"), "--features", features,
               "--bin", "tls-principal", "--target", "x86_64-unknown-none"]
    print(json.dumps({"command": command, "target_dir": env["CARGO_TARGET_DIR"],
                      "app_toolchain": TOOLCHAIN, "linker": str(linker)}), flush=True)
    result = subprocess.run(command, cwd=ROOT, env=env, check=False)
    if result.returncode:
        return result.returncode
    extra = {}
    if profile != "product":
        consumer = command[:command.index("--bin") + 1] + ["tls1-consumer", *command[-2:]]
        result = subprocess.run(consumer, cwd=ROOT, env=env, check=False)
        if result.returncode:
            return result.returncode
        extra["NOS_TLS1_CONSUMER_ELF"] = str(Path(env["CARGO_TARGET_DIR"]).resolve()
                                             / "x86_64-unknown-none/release/tls1-consumer")
    from build_users import inspect_user
    binary = Path(env["CARGO_TARGET_DIR"]).resolve() / "x86_64-unknown-none/release/tls-principal"
    found = test_material(binary.read_bytes())
    if profile == "product" and found:
        # B a2/(2): a product image must hold no TEST fixture, key, CA or verifier.
        print(json.dumps({"passed": False, "test_material_in_product": found}), flush=True)
        return 1
    print(json.dumps({"passed": True, "extra_env": {"NOS_TLS_PRINCIPAL_ELF": str(binary), **extra},
                      "tls_principal": {"sha256": sha256(binary), "elf": inspect_user(binary),
                                       "profile": profile, "test_material": found}}),
          flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
