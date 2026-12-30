#!/usr/bin/env python3
"""Build only the isolated Materiaal executable; never boots or grants caps."""
from __future__ import annotations
import json
from pathlib import Path
import subprocess
import sys

EXAMPLE = Path(__file__).resolve().parent
ROOT = EXAMPLE.parents[2]
sys.path.insert(0, str(ROOT / "tools"))
from common import environment as toolchain_environment
from build_materiaal import native_workspace
from build_users import path_remaps


def main() -> int:
    features = "native"
    if "--test-save-conflict" in sys.argv:
        features += ",test-save-conflict"
    if "--window-probe" in sys.argv:
        features += ",window-probe"
    if "--try-session" in sys.argv:
        features += ",try-session"
    environment = toolchain_environment()
    with native_workspace(EXAMPLE, environment, features) as root:
        return build(root, environment, features)


def build(root: Path, environment: dict, features: str) -> int:
    example = root / "sdk/examples/materiaal"
    # LTO needs the code model of the prebuilt core library. Both models are valid here:
    # linker.ld keeps every address below 2 GiB.
    flags = ["-C", "code-model=kernel", "-C", "relocation-model=static",
             "-C", "no-redzone=yes", "-C", "linker=rust-lld",
             "-C", f"link-arg=-T{example / 'linker.ld'}", "-C", "link-arg=--no-pie",
             "-C", "link-arg=--build-id=none", "-C", "link-arg=-zmax-page-size=0x1000",
             # One copy of equal functions. No code here compares function addresses.
             "-C", "link-arg=--icf=all",
             "-C", "target-feature=-sse,-sse2,-sse3,-ssse3,-sse4.1,-sse4.2,-avx,-avx2",
             *path_remaps(environment), f"--remap-path-prefix={root}=/baryon-os"]
    if features != "native":
        # Room for the test code; the product keeps its limit.
        flags += ["-C", "link-arg=--defsym=test_code=0x1000"]
    environment["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
    environment.setdefault("CARGO_TARGET_DIR", str(ROOT / "build/sdk-materiaal"))
    # Share repeated machine sequences in the final Files binary. The pinned
    # compiler and linker still enforce the same 192 KiB executable limit in the product.
    # A call often costs more than the few instructions that it calls: 8 is the
    # measured best of 0 to 25 for the inline limit.
    # Share register usage across calls in the final LTO unit to reduce spills, place
    # the remaining spills for size, keep conditional moves, and join equal ends of blocks
    # from two instructions on (#2258: 682 bytes together).
    command = ["cargo", "+1.100.0", "rustc", "--offline", "--locked", "--release",
               "--manifest-path", str(example / "Cargo.toml"), "--features", features,
               "--bin", "materiaal-app", "--target", "x86_64-unknown-none",
               "--", "-C", ("llvm-args=-enable-machine-outliner=always -inline-threshold=8 -enable-ipra "
                            "-split-spill-mode=size -x86-cmov-converter=false -tail-merge-size=2")]
    print(json.dumps({"command": command, "target_dir": environment["CARGO_TARGET_DIR"]}), flush=True)
    return subprocess.run(command, cwd=ROOT, env=environment, check=False).returncode

if __name__ == "__main__":
    sys.exit(main())
