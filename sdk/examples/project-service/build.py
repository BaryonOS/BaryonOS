#!/usr/bin/env python3
"""Build the native BYUF project service or its TEST client; never boots or grants capabilities."""
from __future__ import annotations
import argparse
import json
from pathlib import Path
import subprocess
import sys

EXAMPLE = Path(__file__).resolve().parent
ROOT = EXAMPLE.parents[2]
sys.path.insert(0, str(ROOT / "tools"))
from common import environment
from build_users import path_remaps


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("build", "clippy"), nargs="?", default="build")
    parser.add_argument("--bin", choices=("project-service", "project-probe"), default="project-service")
    args = parser.parse_args()
    action = args.action
    env = environment()
    # Explicit target flags prevent inheriting the parent kernel linker script.
    flags = ["-C", "code-model=small", "-C", "relocation-model=static",
             "-C", "no-redzone=yes", "-C", "linker=rust-lld",
             "-C", f"link-arg=-T{EXAMPLE / 'linker.ld'}", "-C", "link-arg=--no-pie",
             "-C", "link-arg=--build-id=none", "-C", "link-arg=-zmax-page-size=0x1000",
             # Portable cipher backends: ring 3 has no SSE/AVX state.
             "--cfg", 'chacha20_backend="soft"', "--cfg", 'poly1305_backend="soft"',
             "--cfg", 'sha2_backend="soft"']
    flags += path_remaps(env)
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
    env.setdefault("CARGO_TARGET_DIR", str(ROOT / "build/sdk-project-service"))
    command = ["cargo", "+1.100.0", action, "--offline", "--locked", "--release",
               "--manifest-path", str(EXAMPLE / "Cargo.toml"),
               "--features", "native",
               "--bin", args.bin, "--target", "x86_64-unknown-none"]
    if action == "clippy":
        command += ["--", "-D", "warnings"]
    print(json.dumps({"command": command, "target_dir": env["CARGO_TARGET_DIR"],
                      "scope": "native target ELF only, not a running service"}), flush=True)
    return subprocess.run(command, cwd=ROOT, env=env, check=False).returncode


if __name__ == "__main__":
    sys.exit(main())
