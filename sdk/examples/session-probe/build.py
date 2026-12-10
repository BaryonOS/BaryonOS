#!/usr/bin/env python3
"""Build/inspect one CPL3 probe ELF; never set up tools or boot QEMU."""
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


def main() -> int:
    env = toolchain_environment()
    version = subprocess.run(
        ["rustc", f"+{TOOLCHAIN}", "-vV"], cwd=ROOT, env=env,
        text=True, capture_output=True, check=True, timeout=15,
    )
    if not version.stdout.startswith(f"rustc {TOOLCHAIN} "):
        raise ValueError("Unexpected session probe compiler")
    host = next(line.removeprefix("host: ") for line in version.stdout.splitlines()
                if line.startswith("host: "))
    sysroot = subprocess.run(
        ["rustc", f"+{TOOLCHAIN}", "--print", "sysroot"], cwd=ROOT, env=env,
        text=True, capture_output=True, check=True, timeout=15,
    )
    linker = Path(sysroot.stdout.strip()) / "lib/rustlib" / host / "bin/rust-lld"
    if os.name == "nt":
        linker = linker.with_suffix(".exe")
    if not linker.is_file():
        raise ValueError("Matching pinned app linker is missing")
    flags = [
        "-C", "code-model=small", "-C", "relocation-model=static",
        "-C", "no-redzone=yes", "-C", f"linker={linker}",
        "-C", f"link-arg=-T{EXAMPLE.parent / 'materiaal/linker.ld'}",
        "-C", "link-arg=--no-pie", "-C", "link-arg=--build-id=none",
        "-C", "link-arg=-zmax-page-size=0x1000",
        "-C", "target-feature=-sse,-sse2,-sse3,-ssse3,-sse4.1,-sse4.2,-avx,-avx2",
        *path_remaps(env),
    ]
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
    # Integrators supply an isolated per-app target; preserve that selection.
    target = Path(env.get("CARGO_TARGET_DIR", str(ROOT / "target/session-probe-host")))
    target = (ROOT / target).resolve()
    env["CARGO_TARGET_DIR"] = str(target)
    command = [
        "cargo", f"+{TOOLCHAIN}", "build", "--offline", "--locked", "--release",
        "--manifest-path", str(EXAMPLE / "Cargo.toml"), "--features", "native",
        "--bin", "session-probe", "--target", "x86_64-unknown-none",
    ]
    print(json.dumps({"command": command, "target_dir": str(target)}), flush=True)
    result = subprocess.run(command, cwd=ROOT, env=env, check=False)
    if result.returncode:
        return result.returncode
    from build_users import inspect_user
    binary = target / "x86_64-unknown-none/release/session-probe"
    print(json.dumps({
        "passed": True, "native_runtime_performed": False,
        # One ELF serves all four fixture roles (tools/build.py sets both).
        "extra_env": {"NOS_SDK_APP_ELF": str(binary), "NOS_SDK_SERVICE_ELF": str(binary)},
        "session_probe": {"sha256": sha256(binary), "elf": inspect_user(binary)},
    }), flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
