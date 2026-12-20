"""Resolve registry and patched Cargo components from a single Git tree."""
from __future__ import annotations

import hashlib
import re
import subprocess
import tomllib
from pathlib import Path

CRATES_IO = "registry+https://github.com/rust-lang/crates.io-index"
HEX64 = re.compile(r"[0-9a-f]{64}")
PROJECT_LICENCE = "LicenseRef-BaryonOS-Proprietary"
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
        try:
            return self.git("cat-file", "blob", f"{self.commit}:{path}")
        except subprocess.CalledProcessError:
            raise SbomError(f"{path}: cannot read tracked blob") from None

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
