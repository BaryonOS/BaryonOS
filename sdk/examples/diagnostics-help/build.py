#!/usr/bin/env python3
"""Build only the isolated FR-A10 diagnostics and help executable; never boots or grants caps."""
from __future__ import annotations
import argparse
import json
from pathlib import Path
import subprocess
import sys

EXAMPLE = Path(__file__).resolve().parent
ROOT = EXAMPLE.parents[2]
sys.path.insert(0, str(ROOT / "tools"))
from common import environment as toolchain_environment, sha256
from build_materiaal import native_workspace
from build_users import inspect_user, path_remaps


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("build", "clippy"), nargs="?", default="build")
    action = parser.parse_args().action
    environment = toolchain_environment()
    overridden = [name for name in ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS") if name in environment]
    flags = ["-C", "code-model=small", "-C", "relocation-model=static",
             "-C", "no-redzone=yes", "-C", "linker=rust-lld",
             "-C", "link-arg=--no-pie",
             "-C", "link-arg=--build-id=none", "-C", "link-arg=-zmax-page-size=0x1000",
             "-C", "target-feature=-sse,-sse2,-sse3,-ssse3,-sse4.1,-sse4.2,-avx,-avx2"]
    # Keep the application linker script out of dependency fingerprints.
    script = ["-C", f"link-arg=-T{EXAMPLE / 'linker.ld'}"]
    if action == "build":
        action = "rustc"

    features = "native"
    with native_workspace(EXAMPLE, environment, features) as root:
        flags += [*path_remaps(environment), f"--remap-path-prefix={root}=/baryon-os"]
        environment["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
        environment.setdefault("CARGO_TARGET_DIR", str(ROOT / "build/sdk-diagnostics-help"))
        command = ["cargo", "+1.101.0", action, "--offline", "--locked", "--release",
                   "--manifest-path", str(root / EXAMPLE.relative_to(ROOT) / "Cargo.toml"), "--features", features,
                   "--bin", "diagnostics-help-app", "--target", "x86_64-unknown-none"]
        command += ["--", *script]
        if action == "clippy":
            command += ["-D", "warnings"]
        # Report names only: caller flags may contain private paths or values.
        # The pinned native ABI/scalar flags above deliberately remain authoritative.
        print(json.dumps({"command": command, "target_dir": environment["CARGO_TARGET_DIR"],
                          "overridden_rustflag_variables": overridden}), flush=True)
        result = subprocess.run(command, cwd=ROOT, env=environment, check=False)
    if result.returncode or action == "clippy":
        return result.returncode
    target = Path(environment["CARGO_TARGET_DIR"])
    binary = (target if target.is_absolute() else ROOT / target) / "x86_64-unknown-none/release/diagnostics-help-app"
    print(json.dumps({"native_runtime_performed": False,
                      "diagnostics_help_app": {"sha256": sha256(binary), "elf": inspect_user(binary)}}), flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
