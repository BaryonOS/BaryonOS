#!/usr/bin/env python3
"""Build the native example; this never boots or grants capabilities."""
from __future__ import annotations
import json
from pathlib import Path
import subprocess
import sys

EXAMPLE = Path(__file__).resolve().parent
ROOT = EXAMPLE.parents[2]
sys.path.insert(0, str(ROOT / "tools"))
from common import environment as toolchain_environment
from build_users import path_remaps

def command(argv: list[str]) -> list[str]:
    """The cargo command. `--fixture-profile` (the `native-task-grant` broker
    only) adds the unscoped FIXTURE paths; volume profiles never pass it."""
    if argv not in ([], ["--fixture-profile"]):
        raise SystemExit("usage: build.py [--fixture-profile]")
    features = "native,fixture-profile" if argv else "native"
    return ["cargo", "build", "--offline", "--locked", "--release",
            "--manifest-path", str(ROOT / "sdk/Cargo.toml"),
            "-p", "nieuw-os-task-grant-broker-example", "--features", features,
            "--bins", "--target", "x86_64-unknown-none"]

def main() -> int:
    run = command(sys.argv[1:])
    environment = toolchain_environment()
    # Explicit target flags prevent inheriting the parent kernel linker script.
    flags = ["-C", "code-model=small", "-C", "relocation-model=static",
             "-C", "no-redzone=yes", "-C", "linker=rust-lld",
             "-C", f"link-arg=-T{EXAMPLE / 'linker.ld'}", "-C", "link-arg=--no-pie",
             "-C", "link-arg=--build-id=none", "-C", "link-arg=-zmax-page-size=0x1000"]
    flags += path_remaps(environment)
    environment["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
    environment.setdefault("CARGO_TARGET_DIR", str(ROOT / "build/sdk-task-grant-broker"))
    print(json.dumps({"command": run, "target_dir": environment["CARGO_TARGET_DIR"]}), flush=True)
    return subprocess.run(run, cwd=ROOT, env=environment, check=False).returncode

if __name__ == "__main__":
    sys.exit(main())
