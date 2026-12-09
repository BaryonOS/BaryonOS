#!/usr/bin/env python3
"""Generate a CycloneDX 1.5 SBOM from the repository's own records (R03, R-owned item 1).

Scope: the crates.io packages of every git-tracked Cargo.lock and every vendored
(patched) crate under a `vendor/` directory. Path packages are first-party and are
only counted. A lockfile inside a vendored crate is that upstream's own lock, not
one any project build resolves, so it is skipped.

shortcut: a lockfile lists a superset of what an image links (dev and unused
optional dependencies included); restrict to the per-image link set with
`cargo tree` when the SBOM is bound to a release build (R03 item 3).
Licences come only from records in this repository. Cargo.lock carries none, so a
registry crate's licence comes from LICENCE_RECORD: the licence its own Cargo.toml
declares, read from the archive whose SHA-256 equals the lockfile checksum
(`--record-licences`). A crate missing from that record is marked unrecorded, never
guessed; a record whose SHA-256 differs from the lockfile is refused.
Tools, firmware, fonts and models are not covered yet (R03 item 2).
Every input is read from the git tree of the recorded commit, never from the
working tree, so the recorded version binds the hashed content.
"""
from __future__ import annotations

import argparse
import hashlib
import io
import json
import re
import subprocess
import sys
import tarfile
import tomllib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from common import ROOT  # noqa: E402

CRATES_IO = "registry+https://github.com/rust-lang/crates.io-index"
HEX64 = re.compile(r"[0-9a-f]{64}")
LICENCE_RECORD = "docs/legal/registry-crate-licences.json"
LICENCE_SCHEMA = "baryonos.registry-crate-licences.v1"
# Font atlases ui/graphics embeds, each with the provenance record its generator writes.
FONT_ATLASES = {
    "ui/graphics/assets/open-sans-atlas.rle": "ui/graphics/assets/font-provenance.json",
    "ui/graphics/assets/inter-atlas.rle": "ui/graphics/assets/inter-atlas-provenance.json",
}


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
    return "vendor" in Path(path).parts[:-1]


def lock_packages(tree: Tree, lock: str) -> list[dict]:
    data = tomllib.loads(tree.read(lock).decode("utf-8"))
    if data.get("version") != 4:
        raise SbomError(f"{lock}: lockfile version {data.get('version')!r}, expected 4")
    return data.get("package", [])


def lockfiles(tree: Tree) -> list[str]:
    locks = [lock for lock in tree.named("Cargo.lock") if not in_vendor(lock)]
    if not locks:
        raise SbomError("no tracked Cargo.lock")
    return locks


def licence_records(tree: Tree) -> dict[tuple[str, str], dict]:
    if LICENCE_RECORD not in tree.files:
        return {}
    data = json.loads(tree.read(LICENCE_RECORD))
    if data.get("schema") != LICENCE_SCHEMA:
        raise SbomError(f"{LICENCE_RECORD}: schema {data.get('schema')!r}, expected {LICENCE_SCHEMA}")
    return {(c["name"], c["version"]): c for c in data["crates"]}


def crates(tree: Tree, locks: list[str],
           licences: dict[tuple[str, str], dict]) -> tuple[list[dict], set[tuple[str, str]]]:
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
    components = []
    for (name, version), entry in sorted(seen.items()):
        record = licences.get((name, version))
        if record and record["sha256"] != entry["checksum"]:
            raise SbomError(f"{LICENCE_RECORD}: {name} {version}: SHA-256 differs from the lockfile")
        component = {
            "type": "library",
            "bom-ref": f"pkg:cargo/{name}@{version}",
            "name": name,
            "version": version,
            "purl": f"pkg:cargo/{name}@{version}",
            "hashes": [{"alg": "SHA-256", "content": entry["checksum"]}],
            "properties": [{"name": "baryon:licence-record", "value": LICENCE_RECORD if record else "unrecorded"}]
            + [{"name": "baryon:lockfile", "value": lock} for lock in entry["locks"]],
        }
        if record:
            component["licenses"] = [{"expression": record["license"]}]
        components.append(component)
    return components, first_party


def record_licences(cache: Path, root: Path = ROOT, source_commit: str | None = None) -> dict:
    """The declared licence of every registry crate, from its hash-verified archive in `cache`."""
    tree = Tree(root, source_commit or "HEAD")
    registry, _ = crates(tree, lockfiles(tree), {})
    entries = []
    for component in registry:
        name, version, digest = component["name"], component["version"], component["hashes"][0]["content"]
        try:
            data = (cache / f"{name}-{version}.crate").read_bytes()
        except OSError:
            raise SbomError(f"{name} {version}: no archive in the crate cache") from None
        if hashlib.sha256(data).hexdigest() != digest:
            raise SbomError(f"{name} {version}: archive SHA-256 differs from the lockfile")
        try:
            with tarfile.open(fileobj=io.BytesIO(data)) as archive:
                manifest = archive.extractfile(f"{name}-{version}/Cargo.toml").read().decode("utf-8")
        except (KeyError, AttributeError, tarfile.TarError):
            raise SbomError(f"{name} {version}: archive has no {name}-{version}/Cargo.toml") from None
        declared = tomllib.loads(manifest).get("package", {}).get("license")
        if not isinstance(declared, str) or not declared:
            raise SbomError(f"{name} {version}: no license field (license-file needs a manual record)")
        if "/" in declared and re.search(r"[()]|\bAND\b|\bWITH\b", declared):
            raise SbomError(f"{name} {version}: ambiguous legacy licence {declared!r}")
        entries.append({"name": name, "version": version, "sha256": digest, "license_declared": declared,
                        # crates.io reads the deprecated "/" separator as OR; CycloneDX needs SPDX.
                        "license": re.sub(r"\s*/\s*", " OR ", declared)})
    return {
        "schema": LICENCE_SCHEMA,
        "method": "license field of the crate's own Cargo.toml, read from the .crate archive whose "
                  "SHA-256 equals the Cargo.lock checksum; generated by tools/sbom.py --record-licences",
        "evidence_limit": "Declared licence only: licence texts, NOTICE files and bundled third-party "
                          "code inside a crate are not reviewed; not a legal assessment.",
        "crates": entries,
    }


def vendored(tree: Tree) -> list[dict]:
    components = []
    for manifest in tree.named("Cargo.toml"):
        directory = Path(manifest).parent
        if directory.parent.name != "vendor":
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


def font_atlases(tree: Tree) -> list[dict]:
    """Each atlas with the declared licence and hash of every source font its generator recorded."""
    components = []
    for atlas, record in FONT_ATLASES.items():
        if atlas not in tree.files or record not in tree.files:
            raise SbomError(f"{atlas}: atlas or provenance record {record} is not tracked")
        meta = json.loads(tree.read(record))
        digest = hashlib.sha256(tree.read(atlas)).hexdigest()
        if digest != meta.get("data_sha256"):
            raise SbomError(f"{atlas}: SHA-256 {digest} differs from {record}")
        # Open Sans records one source per weight; Inter records a single source at the top level.
        sources = meta.get("sources") or {"": meta}
        ancestors, verified = [], []
        for weight, source in sorted(sources.items()):
            version, sha, licence = source.get("version"), source.get("sha256"), source.get("license")
            if not (isinstance(version, str) and isinstance(licence, str) and licence
                    and isinstance(sha, str) and HEX64.fullmatch(sha)):
                raise SbomError(f"{record}: source {weight or meta.get('font')} needs version, sha256 and license")
            path = source.get("source")
            if path in tree.files:  # a host-provided font cannot be re-hashed from the tree
                if hashlib.sha256(tree.read(path)).hexdigest() != sha:
                    raise SbomError(f"{record}: {path} differs from its recorded SHA-256")
                verified.append(path)
            ancestors.append({"type": "file", "name": f"{meta.get('font')} {weight}".strip(), "version": version,
                              "hashes": [{"alg": "SHA-256", "content": sha}],
                              "licenses": [{"expression": licence}]})
        properties = [{"name": "baryon:licence-record", "value": record},
                      {"name": "baryon:source-verified-in-tree", "value": ", ".join(verified) or "none"}]
        if meta.get("cargo_feature"):
            properties.append({"name": "baryon:cargo-feature", "value": meta["cargo_feature"]})
        components.append({
            "type": "file",
            "bom-ref": f"file:{atlas}",
            "name": Path(atlas).name,
            # A rasterised atlas is a derivative of its source fonts and carries their declared licences.
            "licenses": [{"expression": " AND ".join(sorted({a["licenses"][0]["expression"] for a in ancestors}))}],
            "hashes": [{"alg": "SHA-256", "content": digest}],
            "pedigree": {"ancestors": ancestors},
            "properties": properties,
        })
    return components


def build(root: Path = ROOT, source_commit: str | None = None) -> dict:
    tree = Tree(root, source_commit or "HEAD")
    locks = lockfiles(tree)
    registry, first_party = crates(tree, locks, licence_records(tree))
    patched = vendored(tree)
    atlases = font_atlases(tree)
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
                {"name": "baryon:registry-licences-recorded",
                 "value": f"{sum('licenses' in c for c in registry)}/{len(registry)}"},
                {"name": "baryon:not-covered", "value": "build tools (Rust toolchain, Python and Node "
                 "packages); run-time firmware and model weights, which the repository does not track (bundle "
                 "scope, R03 item 3); design and documentation fonts (ui/design/fonts/, docs/pages/assets/); "
                 "non-Cargo third-party source (vendor/upstream/ archives); byte identity of the "
                 "experiments/quantum/third-party/ trees with the registry archives recorded for them"},
            ],
        },
        "components": registry + patched + atlases,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--output", type=Path, help="write the SBOM here instead of stdout")
    parser.add_argument("--source-commit", help="git revision to read every input from (default: HEAD)")
    parser.add_argument("--record-licences", type=Path, metavar="CRATE_CACHE",
                        help=f"write the {LICENCE_RECORD} record from this .crate cache instead of the SBOM")
    args = parser.parse_args(argv)
    try:
        data = (record_licences(args.record_licences, source_commit=args.source_commit)
                if args.record_licences else build(source_commit=args.source_commit))
        text = json.dumps(data, indent=2, sort_keys=True) + "\n"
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
