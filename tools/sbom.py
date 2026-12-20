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
import json
import subprocess
import sys
import tomllib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from common import ROOT  # noqa: E402
from sbom_sources import (  # noqa: E402
    MPL_CUT_OFF, PROJECT_LICENCE, SbomError, Tree, crates, in_vendor, vendored,
)

MPL_REGISTER = "MPL-2.0-FILES.txt"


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
