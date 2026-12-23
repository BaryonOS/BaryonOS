#!/usr/bin/env python3
"""Compile every portable library for AArch64 (`aarch64-unknown-none`).

A passing run shows that the libraries compile, not that they work on AArch64.
It is a build and not `cargo check`: only code generation refuses an x86 instruction
such as `cli` in inline assembly. Generic and `#[inline]` functions that no other
library calls generate no code here, so the run says nothing about their assembly.
Every library under ROOTS is included without registration. X86_ONLY names the
libraries that still contain x86 code; the list may only become shorter.
"""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
TOOLCHAIN = "+1.100.0"
TARGET = "aarch64-unknown-none"
ROOTS = ("crates", "drivers", "services", "sdk", "ui")
# x86 port access to the PCI configuration space.
X86_ONLY = frozenset({
    "crates/pci-core",
    "drivers/virtio-blk",
    "drivers/virtio-net",
    "drivers/virtio-rng",
    "drivers/xhci",
})
# The portable software backends that the x86_64 freestanding builds use too.
RUSTFLAGS = " ".join(f'--cfg {name}_backend="soft"' for name in ("chacha20", "poly1305", "sha2"))


def manifests(root=ROOT):
    """Return the tracked package manifests under ROOTS, without vendored sources."""
    listed = subprocess.run(["git", "ls-files", "-z", "--", *ROOTS], cwd=root, check=True,
                            capture_output=True, text=True).stdout.split("\0")
    return [path for path in listed if Path(path).name == "Cargo.toml" and "vendor" not in path]


def library(manifest, root=ROOT):
    """Return whether the package of this manifest has a library that is no procedural macro."""
    result = subprocess.run(["cargo", TOOLCHAIN, "metadata", "--no-deps", "--locked", "--format-version", "1",
                             "--manifest-path", manifest], cwd=root, check=True, stdout=subprocess.PIPE, text=True)
    path = str((Path(root) / manifest).resolve())
    return any("lib" in target["kind"] for package in json.loads(result.stdout)["packages"]
               if package["manifest_path"] == path for target in package["targets"])


def compiles(manifest, root=ROOT):
    """Compile one library; return the exit status and the compiler output."""
    env = dict(os.environ, CARGO_TARGET_AARCH64_UNKNOWN_NONE_RUSTFLAGS=RUSTFLAGS)
    env.pop("RUSTFLAGS", None)
    result = subprocess.run(["cargo", TOOLCHAIN, "build", "--quiet", "--locked", "--lib", "--target", TARGET,
                             "--manifest-path", manifest], cwd=root, env=env, text=True,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    return result.returncode, result.stdout


def problems(found, build):
    """Compile the found libraries and return one message for each broken expectation."""
    wrong = [f"{name}: listed in X86_ONLY but there is no such library" for name in sorted(X86_ONLY - set(found))]
    for name in found:
        status, output = build(f"{name}/Cargo.toml")
        if name in X86_ONLY and status == 0:
            wrong.append(f"{name}: compiles for {TARGET} now; remove it from X86_ONLY")
        elif name not in X86_ONLY and status != 0:
            wrong.append(f"{name}: does not compile for {TARGET}\n{output}")
    return wrong


def main():
    """Check all libraries and return a process exit status."""
    argparse.ArgumentParser(description=__doc__).parse_args()
    found = [str(Path(manifest).parent) for manifest in manifests() if library(manifest)]
    wrong = problems(found, compiles)
    for message in wrong:
        print(f"FAIL {message}", file=sys.stderr)
    print(f"{len(found)} libraries, {len(X86_ONLY)} known x86-only, {len(wrong)} problems")
    return 1 if wrong or not found else 0


if __name__ == "__main__":
    raise SystemExit(main())
