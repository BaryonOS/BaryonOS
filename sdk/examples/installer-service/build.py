#!/usr/bin/env python3
"""Build the installer process for ring 3. It shares the linker script of the volume service,
whose place it takes, and so also its bounds on code and data."""
from __future__ import annotations
from pathlib import Path
import sys

EXAMPLE = Path(__file__).resolve().parent
ROOT = EXAMPLE.parents[2]
sys.path.insert(0, str(ROOT / "tools"))
from common import environment as toolchain_environment
from build_materiaal import run_native
from build_users import path_remaps


def main() -> int:
    environment = toolchain_environment()
    flags = ["-C", "code-model=small", "-C", "relocation-model=static",
             "-C", "no-redzone=yes", "-C", "linker=rust-lld",
             "-C", f"link-arg=-T{EXAMPLE.parent / 'volume-docs/linker.ld'}", "-C", "link-arg=--no-pie",
             "-C", "link-arg=--build-id=none", "-C", "link-arg=-zmax-page-size=0x1000",
             *path_remaps(environment)]
    environment["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
    environment.setdefault("CARGO_TARGET_DIR", str(ROOT / "build/sdk-installer-service"))
    command = ["cargo", "build", "--offline", "--locked", "--release",
               "--manifest-path", str(EXAMPLE / "Cargo.toml"), "--features", "native",
               "--bins", "--target", "x86_64-unknown-none"]
    return run_native(EXAMPLE, command, environment).returncode


if __name__ == "__main__":
    sys.exit(main())
