#!/usr/bin/env python3
"""Generate a CycloneDX 1.5 SBOM from the repository's own records (R03, R-owned item 1).

Scope: the crates.io packages of every git-tracked Cargo.lock and every vendored
(patched) crate under a `vendor/` directory. Path packages are first-party and are
only counted. A lockfile inside a vendored crate is that upstream's own lock, not
one any project build resolves, so it is skipped.

shortcut: a lockfile lists a superset of what an image links (dev and unused
optional dependencies included); restrict to the per-image link set with
`cargo tree` when the SBOM is bound to a release build (R03 item 3).
Licences come only from records in this repository: Cargo.lock carries none for
registry crates, so those are marked unrecorded, never guessed (R03 item 2).
Tools, firmware, fonts and models are not covered yet (R03 item 2).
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

from common import ROOT, sha256  # noqa: E402

CRATES_IO = "registry+https://github.com/rust-lang/crates.io-index"
HEX64 = re.compile(r"[0-9a-f]{64}")


class SbomError(ValueError):
    """A record the SBOM cannot represent faithfully; never emit a partial SBOM."""


def tracked(root: Path, pathspec: str) -> list[str]:
    out = subprocess.run(["git", "-C", str(root), "ls-files", "-z", "--", pathspec],
                         check=True, capture_output=True).stdout.decode()
    return sorted(path for path in out.split("\0") if path)


def in_vendor(path: str) -> bool:
    return "vendor" in Path(path).parts[:-1]


def lock_packages(root: Path, lock: str) -> list[dict]:
    data = tomllib.loads((root / lock).read_text(encoding="utf-8"))
    if data.get("version") != 4:
        raise SbomError(f"{lock}: lockfile version {data.get('version')!r}, expected 4")
    return data.get("package", [])


def crates(root: Path, locks: list[str]) -> tuple[list[dict], int]:
    """One component per (name, version); the checksum must agree across lockfiles."""
    seen: dict[tuple[str, str], dict] = {}
    first_party: set[tuple[str, str]] = set()
    for lock in locks:
        for pkg in lock_packages(root, lock):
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
    return components, len(first_party)


def vendored(root: Path) -> list[dict]:
    components = []
    for manifest in tracked(root, "*Cargo.toml"):
        directory = Path(manifest).parent
        if directory.parent.name != "vendor":
            continue
        package = tomllib.loads((root / manifest).read_text(encoding="utf-8")).get("package", {})
        name, version, licence = package.get("name"), package.get("version"), package.get("license")
        if not all(isinstance(value, str) and value for value in (name, version, licence)):
            raise SbomError(f"{manifest}: vendored crate needs package name, version and license")
        # Directory digest: SHA-256 over "<path> <file sha256>" lines of the tracked files, sorted.
        lines = "".join(f"{path} {sha256(root / path)}\n" for path in tracked(root, f"{directory}/"))
        components.append({
            "type": "library",
            "bom-ref": f"vendored:{directory.as_posix()}",
            "name": name,
            "version": version,
            "purl": f"pkg:cargo/{name}@{version}",
            "licenses": [{"expression": licence}],
            "hashes": [{"alg": "SHA-256", "content": hashlib.sha256(lines.encode()).hexdigest()}],
            "pedigree": {"patches": [{"type": "unofficial"}]},
            "properties": [{"name": "baryon:licence-record", "value": manifest},
                           {"name": "baryon:source-dir", "value": directory.as_posix()}],
        })
    return components


def build(root: Path = ROOT, source_commit: str | None = None) -> dict:
    locks = [lock for lock in tracked(root, "*Cargo.lock") if not in_vendor(lock)]
    if not locks:
        raise SbomError("no tracked Cargo.lock")
    registry, first_party = crates(root, locks)
    commit = source_commit or subprocess.run(["git", "-C", str(root), "rev-parse", "HEAD"],
                                             check=True, capture_output=True, text=True).stdout.strip()
    return {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "version": 1,
        "metadata": {
            "component": {"type": "operating-system", "bom-ref": "baryonos", "name": "BaryonOS",
                          "version": commit},
            "properties": [
                {"name": "baryon:scope", "value": "repository lockfile superset; not an image link set"},
                {"name": "baryon:lockfiles", "value": str(len(locks))},
                {"name": "baryon:first-party-crates", "value": str(first_party)},
                {"name": "baryon:not-covered", "value": "tools, firmware, fonts, models"},
            ],
        },
        "components": registry + vendored(root),
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--output", type=Path, help="write the SBOM here instead of stdout")
    parser.add_argument("--source-commit", help="commit to record (default: HEAD)")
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
