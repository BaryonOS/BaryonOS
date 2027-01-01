#!/usr/bin/env python3
"""Build only the isolated table-editor executable; never boots or grants caps."""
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
    parser.add_argument("--sample", action="store_true",
                        help="test profile only: start with the built-in table")
    parser.add_argument("--send-trees", action="store_true",
                        help="test only: gives the tree of its window to the compositor")
    parser.add_argument("--test-asking", action="store_true",
                        help="test only: asks for a document and forges every answer")
    parser.add_argument("--try-session", action="store_true", help="the desktop to try: nothing is kept")
    arguments = parser.parse_args()
    action = arguments.action
    environment = toolchain_environment()
    # This scalar native ABI is fixed; report ignored input names, never values.
    ignored_ambient = [name for name in ("CARGO_ENCODED_RUSTFLAGS", "RUSTFLAGS")
                       if name in environment]
    flags = ["-C", "code-model=small", "-C", "relocation-model=static",
             "-C", "no-redzone=yes", "-C", "linker=rust-lld",
             "-C", "link-arg=--no-pie",
             "-C", "link-arg=--build-id=none", "-C", "link-arg=-zmax-page-size=0x1000",
             "-C", "target-feature=-sse,-sse2,-sse3,-ssse3,-sse4.1,-sse4.2,-avx,-avx2"]
    # Keep the application linker script out of dependency fingerprints.
    script = ["-C", f"link-arg=-T{EXAMPLE / 'linker.ld'}"]
    if action == "build":
        action = "rustc"

    features = "native,sample" if arguments.sample else "native"
    if arguments.send_trees:
        features += ",send-trees"
    if arguments.test_asking:
        features += ",test-asking"
    if arguments.try_session:
        features += ",try-session"
    with native_workspace(EXAMPLE, environment, features) as root:
        flags += [*path_remaps(environment), f"--remap-path-prefix={root}=/baryon-os"]
        environment["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
        environment.setdefault("CARGO_TARGET_DIR", str(
            ROOT / ("build/sdk-table-editor-sample" if arguments.sample else "build/sdk-table-editor")))
        command = ["cargo", "+1.101.0", action, "--offline", "--locked", "--release",
                   "--manifest-path", str(root / EXAMPLE.relative_to(ROOT) / "Cargo.toml"), "--features", features,
                   "--bin", "table-editor-app", "--target", "x86_64-unknown-none"]
        command += ["--", *script]
        if action == "clippy":
            command += ["-D", "warnings"]
        print(json.dumps({"command": command, "target_dir": environment["CARGO_TARGET_DIR"],
                          "ignored_ambient_rustflags": ignored_ambient}), flush=True)
        result = subprocess.run(command, cwd=ROOT, env=environment, check=False)
    if result.returncode or action == "clippy":
        return result.returncode
    target = Path(environment["CARGO_TARGET_DIR"])
    binary = (target if target.is_absolute() else ROOT / target) / "x86_64-unknown-none/release/table-editor-app"
    print(json.dumps({"native_runtime_performed": False,
                      "table_editor_app": {"sha256": sha256(binary), "elf": inspect_user(binary)}}), flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
