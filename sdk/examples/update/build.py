#!/usr/bin/env python3
"""Build the native B03 update service; this never boots, signs or grants capabilities."""
from __future__ import annotations
import argparse
import json
from pathlib import Path
import subprocess
import sys

EXAMPLE = Path(__file__).resolve().parent
ROOT = EXAMPLE.parents[2]
sys.path.insert(0, str(ROOT / "tools"))
from common import environment as toolchain_environment
from build_users import path_remaps

def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--policy-envelope-probe", action="store_true",
                        help="run the read-only public TEST-vector authentication probe")
    args = parser.parse_args()
    environment = toolchain_environment()
    # Explicit target flags prevent inheriting the parent kernel linker script.
    # Portable curve25519 and SHA-512 backends avoid SIMD dispatch: the ring-3
    # profile has CR0.EM=1 and no SSE/AVX state.
    flags = ["-C", "code-model=small", "-C", "relocation-model=static",
             "-C", "no-redzone=yes", "-C", "linker=rust-lld",
             "-C", f"link-arg=-T{EXAMPLE / 'linker.ld'}", "-C", "link-arg=--no-pie",
             "-C", "link-arg=--build-id=none", "-C", "link-arg=-zmax-page-size=0x1000",
             "--cfg", 'curve25519_dalek_backend="serial"',
             "--cfg", 'sha2_backend="soft"']
    flags += path_remaps(environment)
    environment["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
    environment.setdefault("CARGO_TARGET_DIR", str(ROOT / "build/sdk-update"))
    features = "native,test-signing-anchors"
    if args.policy_envelope_probe:
        features += ",test-policy-envelope-probe"
    command = ["cargo", "build", "--offline", "--locked", "--release",
               "--manifest-path", str(ROOT / "sdk/Cargo.toml"),
               "-p", "nieuw-os-update-example", "--features", features,
               "--bins", "--target", "x86_64-unknown-none"]
    print(json.dumps({"command": command, "target_dir": environment["CARGO_TARGET_DIR"]}), flush=True)
    return subprocess.run(command, cwd=ROOT, env=environment, check=False).returncode

if __name__ == "__main__":
    sys.exit(main())
