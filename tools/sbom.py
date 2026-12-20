#!/usr/bin/env python3
"""Generate a CycloneDX 1.5 SBOM from the repository's own records (R03, R-owned item 1).

Scope: the crates.io packages of every git-tracked Cargo.lock and every vendored
(patched) crate under a `vendor/` directory. Path packages are first-party: the current
version carries the project licence only (ADR-LICENSING-TRANSITION-20261216). When the
frozen MPL-2.0-FILES.txt register lists a file, still in the tree, whose nearest package
manifest is theirs, the property `baryonos:historical-mpl-2.0-grant` records the earlier
grant on versions up to the cut-off commit; it is never part of a licence expression
(J, 16 Dec: that would read as a new MPL grant on the current version). A lockfile
inside a vendored crate is that upstream's own lock, not one any project build
resolves, so it is skipped.

shortcut: a lockfile lists a superset of what an image links (dev and unused
optional dependencies included); restrict to the per-image link set with
`cargo tree` when the SBOM is bound to a release build (R03 item 3).
Licences come only from records in this repository: Cargo.lock carries none for
registry crates, so those are marked unrecorded, never guessed (R03 item 2).
Tools, firmware, fonts and models are not covered yet (R03 item 2).
Every input is read from the git tree of the recorded commit, never from the
working tree, so the recorded version binds the hashed content.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import re
import subprocess
import sys
import tomllib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from common import ROOT  # noqa: E402

CRATES_IO = "registry+https://github.com/rust-lang/crates.io-index"
HEX64 = re.compile(r"[0-9a-f]{64}")
PROJECT_LICENCE = "LicenseRef-BaryonOS-Proprietary"
MPL_REGISTER = "MPL-2.0-FILES.txt"
# First parent of the commit that added ADR-LICENSING-TRANSITION-20261216 (LICENSING.md).
MPL_CUT_OFF = "2c53478dc7b848691790038eb6771e018308fd38"


class SbomError(ValueError):
    """A record the SBOM cannot represent faithfully; never emit a partial SBOM."""


class Tree:
    """The files of one commit; content comes from git objects, not the working tree."""

    def __init__(self, root: Path, revision: str):
        self.root = root
        done = subprocess.run(["git", "-C", str(root), "rev-parse", "--verify", "--end-of-options",
                               f"{revision}^{{commit}}"], capture_output=True, text=True)
        if done.returncode:
            raise SbomError(f"unknown revision {revision!r}")
        self.commit = done.stdout.strip()
        out = self.git("ls-tree", "-r", "-z", "--name-only", self.commit).decode()
        self.files = sorted(path for path in out.split("\0") if path)

    def git(self, *args: str) -> bytes:
        return subprocess.run(["git", "-C", str(self.root), *args], check=True, capture_output=True).stdout

    def read(self, path: str) -> bytes:
        return self.git("cat-file", "blob", f"{self.commit}:{path}")

    def named(self, name: str) -> list[str]:
        return [path for path in self.files if Path(path).name == name]


def in_vendor(path: str) -> bool:
    parts = Path(path).parts[:-1]
    return "vendor" in parts or parts[:2] == ("services", "net-stack-vendor")


def lock_packages(tree: Tree, lock: str) -> list[dict]:
    data = tomllib.loads(tree.read(lock).decode("utf-8"))
    if data.get("version") != 4:
        raise SbomError(f"{lock}: lockfile version {data.get('version')!r}, expected 4")
    return data.get("package", [])


def crates(tree: Tree, locks: list[str]) -> tuple[list[dict], set[tuple[str, str]]]:
    """One component per (name, version); the checksum must agree across lockfiles."""
    seen: dict[tuple[str, str], dict] = {}
    first_party: set[tuple[str, str]] = set()
    for lock in locks:
        for pkg in lock_packages(tree, lock):
            key = (pkg["name"], pkg["version"])
            source = pkg.get("source")
            if source is None:
                first_party.add(key)
                continue
            if source != CRATES_IO:
                raise SbomError(f"{lock}: {key[0]} {key[1]}: unsupported source {source!r}")
            digest = pkg.get("checksum", "")
            if not HEX64.fullmatch(digest):
                raise SbomError(f"{lock}: {key[0]} {key[1]}: missing or malformed checksum")
            entry = seen.setdefault(key, {"checksum": digest, "locks": []})
            if entry["checksum"] != digest:
                raise SbomError(f"{lock}: {key[0]} {key[1]}: checksum differs from {entry['locks'][0]}")
            entry["locks"].append(lock)
    components = [{
        "type": "library",
        "bom-ref": f"pkg:cargo/{name}@{version}",
        "name": name,
        "version": version,
        "purl": f"pkg:cargo/{name}@{version}",
        "hashes": [{"alg": "SHA-256", "content": entry["checksum"]}],
        "properties": [{"name": "baryon:licence-record", "value": "unrecorded"}]
        + [{"name": "baryon:lockfile", "value": lock} for lock in entry["locks"]],
    } for (name, version), entry in sorted(seen.items())]
    return components, first_party


def vendored(tree: Tree) -> list[dict]:
    components = []
    for manifest in tree.named("Cargo.toml"):
        directory = Path(manifest).parent
        parent = directory.parent
        if parent.name != "vendor" and parent != Path("services/net-stack-vendor"):
            continue
        package = tomllib.loads(tree.read(manifest).decode("utf-8")).get("package", {})
        name, version, licence = package.get("name"), package.get("version"), package.get("license")
        if not all(isinstance(value, str) and value for value in (name, version, licence)):
            raise SbomError(f"{manifest}: vendored crate needs package name, version and license")
        # Directory digest: SHA-256 over "<path> <file sha256>" lines of the tracked files, sorted.
        prefix = f"{directory.as_posix()}/"
        lines = "".join(f"{path} {hashlib.sha256(tree.read(path)).hexdigest()}\n"
                        for path in tree.files if path.startswith(prefix))
        # The unmodified upstream release, from the archive kept beside the patched copy.
        upstream = (directory.parent / "upstream" / f"{name}-{version}.crate").as_posix()
        if upstream not in tree.files:
            raise SbomError(f"{manifest}: no upstream archive {upstream}")
        components.append({
            "type": "library",
            "bom-ref": f"vendored:{directory.as_posix()}",
            "name": name,
            "version": version,
            # No purl: the patched code must not match the upstream release or its advisories.
            "licenses": [{"expression": licence}],
            "hashes": [{"alg": "SHA-256", "content": hashlib.sha256(lines.encode()).hexdigest()}],
            "pedigree": {
                "ancestors": [{"type": "library", "name": name, "version": version,
                               "purl": f"pkg:cargo/{name}@{version}",
                               "hashes": [{"alg": "SHA-256",
                                           "content": hashlib.sha256(tree.read(upstream)).hexdigest()}]}],
                "patches": [{"type": "unofficial"}],
            },
            "properties": [{"name": "baryon:licence-record", "value": manifest},
                           {"name": "baryon:source-dir", "value": directory.as_posix()},
                           {"name": "baryon:upstream-archive", "value": upstream}],
        })
    return components


def manifest_version(tree: Tree, manifest: str, package: dict) -> str | None:
    """The package version, resolving `version.workspace = true` from the nearest workspace root."""
    version = package.get("version", "0.0.0")  # Cargo's default when the field is omitted
    if isinstance(version, dict) and version.get("workspace") is True:
        for parent in Path(manifest).parents:
            root = (parent / "Cargo.toml").as_posix()
            workspace = (tomllib.loads(tree.read(root).decode("utf-8")).get("workspace")
                         if root in tree.files else None)
            if workspace is not None:
                version = workspace.get("package", {}).get("version")
                break
    return version if isinstance(version, str) else None


def cut_off_register(tree: Tree) -> list[str]:
    """The MPL register as it stood at the cut-off commit; lines added later grant nothing (LICENSING.md)."""
    try:
        history = Tree(tree.root, MPL_CUT_OFF)
    except SbomError:
        raise SbomError(f"licensing cut-off commit {MPL_CUT_OFF} is not in this clone; fetch the full history") from None
    if subprocess.run(["git", "-C", str(tree.root), "merge-base", "--is-ancestor", tree.commit,
                       history.commit]).returncode == 0:
        raise SbomError(f"{tree.commit} is at or before the licensing cut-off; LICENSING.md defines its terms")
    if MPL_REGISTER not in history.files:
        return []
    # One path per line; a path may contain spaces.
    return [line.strip() for line in history.read(MPL_REGISTER).decode("utf-8").splitlines() if line.strip()]


def first_party_components(tree: Tree, keys: set[tuple[str, str]], register: list[str]) -> list[dict]:
    """First-party path crates: the project licence, plus the MPL register as history only."""
    owners: dict[str, tuple[str, str | None]] = {}  # package directory -> (name, version), vendored too
    for manifest in tree.named("Cargo.toml"):
        package = tomllib.loads(tree.read(manifest).decode("utf-8")).get("package", {})
        if isinstance(package.get("name"), str):
            owners[Path(manifest).parent.as_posix()] = (package["name"], manifest_version(tree, manifest, package))
    mpl: dict[str, list[str]] = {}  # package directory -> registered paths; same-named crates elsewhere stay unaffected
    for path in register:
        if path not in tree.files:  # removed or moved files keep their register line; they mark nothing
            continue
        # The deepest package root owns the file; a vendored crate's file never marks its first-party parent.
        owner = next((p.as_posix() for p in Path(path).parents if p.as_posix() in owners), None)
        if owner is not None:
            mpl.setdefault(owner, []).append(path)
    components = []
    for name, version in sorted(keys):
        dirs = [d for d, key in owners.items() if key == (name, version) and not in_vendor(f"{d}/Cargo.toml")]
        if not dirs:
            raise SbomError(f"first-party crate {name} {version}: no package manifest in the tree")
        properties = [{"name": "baryon:licence-record",
                       "value": f"ADR-LICENSING-TRANSITION-20261216; {MPL_REGISTER}"}]
        registered = sorted(p for d in dirs for p in mpl.get(d, []))
        if registered:
            properties.append({"name": "baryonos:historical-mpl-2.0-grant",
                               "value": f"cut-off {MPL_CUT_OFF}; " + "\n".join(registered)})
        components.append({
            "type": "library",
            "bom-ref": f"first-party:{name}@{version}",
            "name": name,
            "version": version,
            "licenses": [{"expression": PROJECT_LICENCE}],
            "properties": properties,
        })
    return components


def build(root: Path = ROOT, source_commit: str | None = None) -> dict:
    tree = Tree(root, source_commit or "HEAD")
    register = cut_off_register(tree)  # first: refuses pre-cut-off revisions and clones without the cut-off
    locks = [lock for lock in tree.named("Cargo.lock") if not in_vendor(lock)]
    if not locks:
        raise SbomError("no tracked Cargo.lock")
    registry, first_party = crates(tree, locks)
    patched = vendored(tree)
    first_party -= {(c["name"], c["version"]) for c in patched}
    return {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "version": 1,
        "metadata": {
            "component": {"type": "operating-system", "bom-ref": "baryonos", "name": "BaryonOS",
                          "version": tree.commit},
            "properties": [
                {"name": "baryon:scope", "value": "repository lockfile superset; not an image link set"},
                {"name": "baryon:lockfiles", "value": str(len(locks))},
                {"name": "baryon:first-party-crates", "value": str(len(first_party))},
                {"name": "baryon:not-covered", "value": "tools, firmware, fonts, models, non-Cargo third-party "
                 "source (e.g. experiments/quantum/third-party/, vendor/upstream/ archives)"},
            ],
        },
        "components": registry + patched + first_party_components(tree, first_party, register),
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--output", type=Path, help="write the SBOM here instead of stdout")
    parser.add_argument("--source-commit", help="git revision to read every input from (default: HEAD)")
    args = parser.parse_args(argv)
    try:
        text = json.dumps(build(source_commit=args.source_commit), indent=2, sort_keys=True) + "\n"
    except SbomError as error:
        print(f"sbom: {error}", file=sys.stderr)
        return 1
    if args.output:
        args.output.write_text(text, encoding="utf-8")
    else:
        sys.stdout.write(text)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
