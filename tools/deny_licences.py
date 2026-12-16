#!/usr/bin/env python3
"""Run the cargo-deny licence gate on the Rust workspaces a change touches.

A workspace is checked when its Cargo.lock or a Cargo.toml inside it changed.
A change to deny.toml or to this tool checks every gated workspace. Vendored and third-party trees keep their own notices
(THIRD-PARTY.md) and are not gated, nor is a lockfile without a sibling Cargo.toml.
"""
from __future__ import annotations

import argparse
import subprocess
import sys
from pathlib import PurePosixPath

CONFIG = "deny.toml"
GATE_INPUTS = {CONFIG, "tools/deny_licences.py"}


def excluded(path: PurePosixPath) -> bool:
    """Vendored and third-party trees keep their own notices and are not gated."""
    return "vendor" in path.parts or "third-party" in path.parts


def gated_roots(tracked: list[str]) -> list[str]:
    """Workspace directories whose Cargo.lock is gated, from `git ls-files` output."""
    files = set(tracked)
    roots = []
    for path in tracked:
        p = PurePosixPath(path)
        if p.name != "Cargo.lock" or excluded(p):
            continue
        root = str(p.parent)
        if str(PurePosixPath(root, "Cargo.toml")) in files:
            roots.append(root)
    return sorted(roots)


def owner(path: PurePosixPath, roots: list[str]) -> str | None:
    """The nearest gated root at or above path's directory."""
    for parent in (path.parent, *path.parent.parents):
        if str(parent) in roots:
            return str(parent)
    return None


def selected(changed: list[str], roots: list[str]) -> list[str]:
    """The gated roots this change must check: a changed Cargo.lock or Cargo.toml selects its workspace."""
    if GATE_INPUTS.intersection(changed):
        return roots
    hits = {owner(PurePosixPath(p), roots) for p in changed
            if PurePosixPath(p).name in ("Cargo.lock", "Cargo.toml") and not excluded(PurePosixPath(p))}
    return [root for root in roots if root in hits]


def git_lines(*args: str) -> list[str]:
    return subprocess.run(["git", *args], check=True, capture_output=True, text=True).stdout.splitlines()


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base", required=True, help="commit the change is compared against")
    parser.add_argument("--head", default="HEAD")
    args = parser.parse_args()
    roots = selected(git_lines("diff", "--name-only", args.base, args.head), gated_roots(git_lines("ls-files")))
    if not roots:
        print("deny-licences: no gated Cargo.lock or licence policy changed")
        return 0
    failed = []
    for root in roots:
        command = ["cargo", "deny", "--locked", "--config", CONFIG,
                   "--manifest-path", str(PurePosixPath(root, "Cargo.toml")),
                   "--workspace", "--all-features", "check", "licenses"]
        print(f"::group::cargo deny licences: {root}", flush=True)
        status = subprocess.run(command).returncode
        print("::endgroup::", flush=True)
        if status:
            failed.append(root)
    for root in failed:
        print(f"::error title=Licence gate::{root}: a licence outside deny.toml's approved set; "
              "a new licence needs review by Specialist J (see deny.toml)")
    print(f"deny-licences: {len(roots) - len(failed)}/{len(roots)} workspaces passed")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
