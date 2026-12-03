#!/usr/bin/env python3
"""Build the S09 R5 dest-service and dest-dialog; this never boots or grants capabilities.

The only accepted argument is the Cargo feature list `tools/build.py` derives
through `dest_service_features` (B's G1): `--features destination-native/test-dest-id`.
"""
from __future__ import annotations
import json
from pathlib import Path
import subprocess
import sys

EXAMPLE = Path(__file__).resolve().parent
ROOT = EXAMPLE.parents[2]
sys.path.insert(0, str(ROOT / "tools"))
from common import environment as toolchain_environment

ACCEPTED = ["--features", "destination-native/test-dest-id"]


def main() -> int:
    # The dialog exists only with test-dest-id (B's D3), so no other build exists.
    if sys.argv[1:] != ACCEPTED:
        print("usage: build.py --features destination-native/test-dest-id", file=sys.stderr)
        return 2
    environment = toolchain_environment()
    # Same layout and explicit target flags as the volume-docs binaries.
    flags = ["-C", "code-model=small", "-C", "relocation-model=static",
             "-C", "no-redzone=yes", "-C", "linker=rust-lld",
             "-C", f"link-arg=-T{ROOT / 'sdk/examples/volume-docs/linker.ld'}", "-C", "link-arg=--no-pie",
             "-C", "link-arg=--build-id=none", "-C", "link-arg=-zmax-page-size=0x1000"]
    environment["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
    environment.setdefault("CARGO_TARGET_DIR", str(ROOT / "build/sdk-destination"))
    environment.setdefault("CARGO_PROFILE_RELEASE_OPT_LEVEL", "s")
    command = ["cargo", "build", "--offline", "--locked", "--release",
               "--manifest-path", str(ROOT / "sdk/Cargo.toml"),
               "-p", "nieuw-os-destination-example",
               "--features", "native," + ACCEPTED[1],
               "--bins", "--target", "x86_64-unknown-none"]
    print(json.dumps({"command": command, "target_dir": environment["CARGO_TARGET_DIR"]}), flush=True)
    return subprocess.run(command, cwd=ROOT, env=environment, check=False).returncode


if __name__ == "__main__":
    sys.exit(main())
