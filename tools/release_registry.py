#!/usr/bin/env python3
"""Append-only release version registry (owner decision on #1269, option A).

check   The registry at the head is valid, and the trusted base's registry bytes are an
        exact prefix of it, and everything appended is canonical [[release]] tables: no entry
        is deleted, changed or reordered. Versions strictly
        increase across the whole file, so a duplicate or lower version, including two
        concurrent releases that both took the next number, fails on the merge-queue commit.
verify  A (version, artifact digest) pair is in the registry both at a full commit SHA that
        is an ancestor of the trusted ref (a full refs/ name, default
        refs/remotes/origin/main) and at that ref's tip, so an intermediate pull request
        commit or a graft cannot satisfy it. Signing and publication must
        pass this after the entry has merged; it never reads the working tree, and an
        unmerged commit, a shadowing tag or a git replace object cannot satisfy it.

Not enforced yet: no production signing or publication step exists (only TEST keys).
"""
from __future__ import annotations

import argparse
import re
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
REGISTRY = "docs/release/versions.toml"
MAX_VERSION = 2**32  # the range tools/build.py accepts for --image-version
DIGEST = re.compile(r"[0-9a-f]{64}")
COMMIT = re.compile(r"[0-9a-f]{40}")
GIT = ["git", "--no-replace-objects"]


def canonical(version: int, digest: str) -> str:
    """The only text an append may add per release."""
    return f'\n[[release]]\nversion = {version}\nartifact_sha256 = "{digest}"\n'


class RegistryError(ValueError):
    pass


def entries(text: str) -> list[tuple[int, str]]:
    """Parse and validate one registry document; return its (version, digest) rows."""
    try:
        data = tomllib.loads(text)
    except tomllib.TOMLDecodeError as error:
        raise RegistryError(f"registry is not valid TOML: {error}") from None
    if set(data) - {"schema_version", "release"} or type(data.get("schema_version")) is not int \
            or data["schema_version"] != 1:
        raise RegistryError("registry must hold schema_version = 1 and [[release]] tables only")
    rows = []
    for index, row in enumerate(data.get("release", [])):
        if not isinstance(row, dict) or set(row) != {"version", "artifact_sha256"}:
            raise RegistryError(f"release {index} must have exactly version and artifact_sha256")
        version, digest = row["version"], row["artifact_sha256"]
        if type(version) is not int or not 1 <= version <= MAX_VERSION:
            raise RegistryError(f"release {index}: version must be an integer in 1..{MAX_VERSION}")
        if not isinstance(digest, str) or not DIGEST.fullmatch(digest):
            raise RegistryError(f"release {index}: artifact_sha256 must be 64 lowercase hex digits")
        if rows and version <= rows[-1][0]:
            raise RegistryError(f"release {index}: version {version} does not exceed {rows[-1][0]}")
        if any(digest == seen for _, seen in rows):
            raise RegistryError(f"release {index}: artifact {digest[:12]} is already registered")
        rows.append((version, digest))
    return rows


def check(head: str | None, base: str | None) -> list[tuple[int, str]]:
    """Validate the head registry against the trusted base registry (None: absent there)."""
    if head is None:
        if base is not None:
            raise RegistryError(f"{REGISTRY} exists at the base and is deleted at the head")
        return []
    rows = entries(head)
    if base is None:
        # A new registry starts empty; every release is then a checked canonical append.
        if rows or "release" in tomllib.loads(head):
            raise RegistryError(f"a new {REGISTRY} must not hold releases")
    else:
        base_rows = entries(base)  # a broken trusted base must not be extended
        if not head.startswith(base):
            raise RegistryError(f"{REGISTRY} changes bytes that exist at the base; it is append-only")
        # Canonical appends only: otherwise text after a base without a final newline
        # (for example "00") would change the meaning of the base's last line.
        added = "".join(canonical(version, digest) for version, digest in rows[len(base_rows):])
        if rows[:len(base_rows)] != base_rows or head[len(base):] != added:
            raise RegistryError(f"{REGISTRY} appends must be canonical [[release]] tables")
    return rows


def verify(text: str, version: int, digest: str) -> None:
    if (version, digest) not in entries(text):
        raise RegistryError(f"version {version} with artifact {digest[:12]} is not registered")


def resolve(revision: str) -> str:
    """A full commit SHA, or an exact existing refs/ name; Git's short-name lookup is
    never used, so a tag or branch cannot stand in for the intended revision."""
    if not COMMIT.fullmatch(revision):
        if not revision.startswith("refs/"):
            raise RegistryError(f"{revision!r} must be a full commit SHA or a full refs/ name")
        found = subprocess.run([*GIT, "show-ref", "--verify", "--hash", "--", revision],
                               cwd=ROOT, capture_output=True, text=True)
        if found.returncode or not COMMIT.fullmatch(found.stdout.strip()):
            raise RegistryError(f"{revision} does not exist")
        revision = found.stdout.strip()
    peeled = subprocess.run([*GIT, "rev-parse", "--verify", "--quiet", f"{revision}^{{commit}}"],
                            cwd=ROOT, check=True, capture_output=True, text=True).stdout.strip()
    if not COMMIT.fullmatch(peeled):
        raise RegistryError(f"{revision} is not a commit")
    return peeled


def blob(revision: str) -> str | None:
    """The registry at a resolved commit; None only when the commit lacks the file."""
    entry = subprocess.run([*GIT, "ls-tree", "--full-tree", revision, "--", REGISTRY], cwd=ROOT,
                           check=True, capture_output=True, text=True).stdout.split()
    if not entry:
        return None
    if entry[0] != "100644" or entry[1] != "blob":  # a symlink's blob is its target text
        raise RegistryError(f"{REGISTRY} must be a regular file, not mode {entry[0]}")
    data = subprocess.run([*GIT, "cat-file", "blob", f"{revision}:{REGISTRY}"], cwd=ROOT,
                          check=True, capture_output=True).stdout
    return decode(data)


def decode(data: bytes) -> str:
    """Exact bytes as text: strict UTF-8, no newline translation."""
    try:
        return data.decode("utf-8")
    except UnicodeDecodeError:
        raise RegistryError(f"{REGISTRY} is not UTF-8") from None


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="command", required=True)
    check_cmd = sub.add_parser("check")
    check_cmd.add_argument("--base", required=True, help="trusted base revision")
    check_cmd.add_argument("--head", help="revision to check (default: the working tree)")
    verify_cmd = sub.add_parser("verify")
    verify_cmd.add_argument("--rev", required=True, help="full commit SHA to read the registry from")
    verify_cmd.add_argument("--trusted-ref", default="refs/remotes/origin/main",
                            help="full refs/ name; --rev must be its ancestor")
    verify_cmd.add_argument("--version", required=True)
    verify_cmd.add_argument("--sha256", required=True)
    args = parser.parse_args(argv)
    try:
        if args.command == "check":
            if args.head:
                head = blob(resolve(args.head))
            else:
                path = ROOT / REGISTRY
                if path.is_symlink() or (path.exists() and not path.is_file()):
                    raise RegistryError(f"{REGISTRY} must be a regular file")
                head = decode(path.read_bytes()) if path.exists() else None
            rows = check(head, blob(resolve(args.base)))
            print(f"release registry: {len(rows)} release(s), append-only against {args.base}")
        else:
            if not COMMIT.fullmatch(args.rev):
                raise RegistryError("--rev must be a full 40-hex commit SHA")
            if not args.trusted_ref.startswith("refs/"):
                raise RegistryError("--trusted-ref must be a full refs/ name")
            if not re.fullmatch(r"[1-9][0-9]*", args.version):
                raise RegistryError("--version must be ASCII digits without a leading zero")
            version = int(args.version)
            rev, tip = resolve(args.rev), resolve(args.trusted_ref)  # tip read once: no race
            merged = subprocess.run([*GIT, "merge-base", "--is-ancestor", rev, tip],
                                    cwd=ROOT, stderr=subprocess.DEVNULL)
            if merged.returncode:
                raise RegistryError(f"{args.rev} is not an ancestor of {args.trusted_ref}")
            for revision in (rev, tip):
                text = blob(revision)
                if text is None:
                    raise RegistryError(f"{revision} has no {REGISTRY}")
                verify(text, version, args.sha256)
            print(f"release registry: version {args.version} is registered for this artifact at {args.rev}")
    except (RegistryError, subprocess.CalledProcessError) as error:
        print(f"release registry: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
