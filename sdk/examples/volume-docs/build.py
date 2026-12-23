#!/usr/bin/env python3
"""Build the native M6e volume service and app; this never boots or grants capabilities."""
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

def main() -> int:
    environment = toolchain_environment()
    # Archive and L2 change volume-app. R5 restricts the service ingress instead.
    portals = {"--archive-portal": "native,archive-portal", "--l2-portal": "native,l2-portal",
               "--r5-portal": "native,r5-portal", "--document-probe": "document-probe"}
    if sys.argv[1:] != [] and (len(sys.argv) != 2 or sys.argv[1] not in portals):
        print("usage: build.py [--archive-portal | --l2-portal | --r5-portal | --document-probe]", file=sys.stderr)
        return 2
    features = portals[sys.argv[1]] if sys.argv[1:] else "native"
    # Explicit target flags prevent inheriting the parent kernel linker script.
    flags = ["-C", "code-model=small", "-C", "relocation-model=static",
             "-C", "no-redzone=yes", "-C", "linker=rust-lld",
             "-C", f"link-arg=-T{EXAMPLE / 'linker.ld'}", "-C", "link-arg=--no-pie",
             "-C", "link-arg=--build-id=none", "-C", "link-arg=-zmax-page-size=0x1000"]
    flags += path_remaps(environment)
    environment["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
    environment.setdefault("CARGO_TARGET_DIR", str(ROOT / "build/sdk-volume-docs"))
    # opt-level "s": with the S09 L2 operations (volume-core default feature
    # l2-install) linked in, opt-level 3 text exceeds the 64 KiB app text bound.
    environment.setdefault("CARGO_PROFILE_RELEASE_OPT_LEVEL", "s")
    command = ["cargo", "build", "--offline", "--locked", "--release",
               "--manifest-path", str(ROOT / "sdk/Cargo.toml"),
               "-p", "nieuw-os-volume-docs-example", "--features", features,
               "--bins", "--target", "x86_64-unknown-none"]
    print(json.dumps({"command": command, "target_dir": environment["CARGO_TARGET_DIR"]}), flush=True)
    return subprocess.run(command, cwd=ROOT, env=environment, check=False).returncode

if __name__ == "__main__":
    sys.exit(main())
