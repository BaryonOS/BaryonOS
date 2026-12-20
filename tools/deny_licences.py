#!/usr/bin/env python3
"""Run a cargo-deny gate (licences or advisories) on the Rust workspaces a change touches.

A workspace is checked when its Cargo.lock or a Cargo.toml inside it changed.
A change to deny.toml or to this tool checks every gated workspace. Vendored and third-party trees keep their own notices
(THIRD-PARTY.md) and are not gated, nor is a lockfile without a sibling Cargo.toml.
"""
from __future__ import annotations

import argparse
import os
import subprocess
import sys
from pathlib import PurePosixPath

CONFIG = "deny.toml"
GATE_INPUTS = {CONFIG, "tools/deny_licences.py"}
# check name -> (annotation title, what a failure needs)
CHECKS = {
    "licenses": ("Licence gate", "A licence outside deny.toml's approved set needs review by Specialist J (see deny.toml)"),
    "advisories": ("Advisory gate", "A RustSec advisory or yanked crate needs a patched version or a reviewed, "
                   "time-bound ignore entry in deny.toml with the advisory ID and reason"),
}


def excluded(path: PurePosixPath) -> bool:
    """Vendored and third-party trees keep their own notices and are not gated."""
    return ("vendor" in path.parts
            or path.parts[:2] == ("services", "net-stack-vendor")
            or "third-party" in path.parts)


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


def removed_lockfiles(changed: list[str], tracked: list[str]) -> list[str]:
    """Gated lockfiles the change deletes while their workspace manifest stays: such a workspace cannot be checked."""
    files = set(tracked)
    return sorted(path for path in changed if PurePosixPath(path).name == "Cargo.lock"
                  and not excluded(PurePosixPath(path)) and path not in files
                  and str(PurePosixPath(path).parent / "Cargo.toml") in files)


def selected(changed: list[str], roots: list[str]) -> list[str]:
    """The gated roots this change must check: a changed Cargo.lock or Cargo.toml selects its workspace."""
    if GATE_INPUTS.intersection(changed):
        return roots
    hits = {owner(PurePosixPath(p), roots) for p in changed
            if PurePosixPath(p).name in ("Cargo.lock", "Cargo.toml") and not excluded(PurePosixPath(p))}
    return [root for root in roots if root in hits]


def git_lines(command: str, *args: str) -> list[str]:
    # -z keeps paths with special characters unquoted; surrogateescape keeps non-UTF-8 path bytes round-trippable.
    # It goes right after the subcommand, so it is never read as a path after a revision.
    output = subprocess.run(["git", command, "-z", *args], check=True, capture_output=True, text=True,
                            encoding="utf-8", errors="surrogateescape").stdout
    return [path for path in output.split("\0") if path]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base", required=True, help="commit the change is compared against")
    parser.add_argument("--head", default="HEAD")
    parser.add_argument("--check", choices=sorted(CHECKS), default="licenses")
    args = parser.parse_args()
    title, advice = CHECKS[args.check]
    # Every path below is repository-relative (ls-tree, --manifest-path, --config): run from the top level.
    os.chdir(subprocess.run(["git", "rev-parse", "--show-toplevel"], check=True, capture_output=True,
                            text=True).stdout.strip())
    # --no-renames lists a renamed lockfile under its old path too, so a lockfile moved away counts as removed.
    changed = git_lines("diff", "--name-only", "--no-renames", args.base, args.head)
    # The tracked files of the revision being diffed, not of whatever checkout runs the gate.
    tracked = git_lines("ls-tree", "-r", "--name-only", args.head)
    removed = removed_lockfiles(changed, tracked)
    for path in removed:
        print(f"::error title={title}::{path} was removed while its Cargo.toml remains; "
              "the workspace cannot be checked without a lockfile")
    if removed:
        return 1
    roots = selected(changed, gated_roots(tracked))
    if not roots:
        print(f"deny-{args.check}: no gated Cargo.lock or deny policy changed")
        return 0
    deny = ["cargo", "deny", "--locked", "--config", CONFIG]
    batch = args.check == "advisories" and len(roots) > 1
    if batch:
        # Never use a previous run's advisory database after a failed refresh.
        try:
            if subprocess.run([*deny, "fetch", "db"]).returncode:
                print(f"::error title={title}::Could not refresh the advisory database")
                return 1
        except OSError as error:
            print(f"cargo deny could not start: {error}", flush=True)
            return 1
    failed = []
    for root in roots:
        command = [*deny, "--manifest-path", str(PurePosixPath(root, "Cargo.toml")),
                   "--workspace", "--all-features"]
        print(f"::group::cargo deny {args.check}: {root}", flush=True)
        try:
            # Offline also affects crate resolution. Refresh each graph first so
            # every workspace still gets its own dependencies and yank checks.
            if batch and subprocess.run([*command, "fetch", "index"]).returncode:
                status = 1
            else:
                if batch:
                    command.append("--offline")
                status = subprocess.run([*command, "check", args.check]).returncode
        except OSError as error:
            print(f"cargo deny could not start: {error}", flush=True)
            status = 1
        print("::endgroup::", flush=True)
        if status:
            failed.append(root)
    for root in failed:
        print(f"::error title={title}::{root}: cargo deny failed; see its log group. {advice}")
    print(f"deny-{args.check}: {len(roots) - len(failed)}/{len(roots)} workspaces passed")
    return 1 if failed else 0


if __name__ == "__main__":
    # A workspace path that is not valid UTF-8 is printed escaped instead of crashing the gate.
    sys.stdout.reconfigure(errors="backslashreplace")
    sys.exit(main())
