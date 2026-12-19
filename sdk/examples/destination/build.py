#!/usr/bin/env python3
"""Build the S09 R5 dest-service and dest-dialog; this never boots or grants capabilities.

The only accepted Cargo feature lists come from `tools/build.py` (B's G1).
The facility-loss feature is restricted to the two negative kernel profiles,
the export feature to the dest-export profiles, each with its own stage feature.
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

BASE_FEATURES = "destination-native/test-dest-id"
LOSS_FEATURES = BASE_FEATURES + ",facility-loss-test"
EXPORT_FEATURES = BASE_FEATURES + ",export-test"
# One feature list per further dest-export stage (tail, badseal, second export, restore).
EXPORT_STAGE_FEATURES = tuple(EXPORT_FEATURES + f",export-{stage}" for stage in ("tail", "badseal", "second", "restore"))
ACCEPTED = (BASE_FEATURES, LOSS_FEATURES, EXPORT_FEATURES, *EXPORT_STAGE_FEATURES)


def main() -> int:
    # The dialog exists only with test-dest-id (B's D3), so no other build exists.
    if len(sys.argv) != 3 or sys.argv[1] != "--features" or sys.argv[2] not in ACCEPTED:
        print("usage: build.py --features <approved destination test feature list>", file=sys.stderr)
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
               "--features", "native," + sys.argv[2],
               "--bins", "--target", "x86_64-unknown-none"]
    print(json.dumps({"command": command, "target_dir": environment["CARGO_TARGET_DIR"]}), flush=True)
    return subprocess.run(command, cwd=ROOT, env=environment, check=False).returncode


if __name__ == "__main__":
    sys.exit(main())
