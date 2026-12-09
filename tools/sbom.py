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
The licence texts kept under QUANTUM_DIR must match QUANTUM_RECORD file for file (git
blob ids, read from the archive whose SHA-256 equals the lockfile checksum,
`--record-quantum`); the build checks that offline and refuses any drift.
Build tools enter as the exact versions the repository pins (rust-toolchain.toml, CI
python-/node-version and cargo +toolchain pins, hash-pinned requirements files);
the installed binaries are not hashed. Every tracked font file must match the SHA-256
in FONT_RECORD and carry the OFL notice beside it. Firmware and models are bundle
scope (`--bundle`).
Every input is read from the git tree of the recorded commit, never from the
working tree, so the recorded version binds the hashed content.

`--bundle ZIP` instead describes one Windows QEMU test bundle (R03 item 3): every
entry, hashed from the ZIP, must match its manifest.json record exactly, and every
file must carry a role in BUNDLE_ROLES. An unclassified file (model weights, say)
fails closed, so the closed, classified file list is what shows the bundle ships
no model. Firmware takes its package version from the manifest and names its
licence notice; no SPDX licence is asserted for it before J's review.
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
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from common import ROOT  # noqa: E402

CRATES_IO = "registry+https://github.com/rust-lang/crates.io-index"
HEX64 = re.compile(r"[0-9a-f]{64}")
LICENCE_RECORD = "docs/legal/registry-crate-licences.json"
LICENCE_SCHEMA = "baryonos.registry-crate-licences.v1"
QUANTUM_DIR = "experiments/quantum/third-party/"
QUANTUM_RECORD = "docs/legal/quantum-third-party.json"
QUANTUM_SCHEMA = "baryonos.quantum-third-party.v1"
# Font atlases ui/graphics embeds, each with the provenance record its generator writes.
FONT_ATLASES = {
    "ui/graphics/assets/open-sans-atlas.rle": "ui/graphics/assets/font-provenance.json",
    "ui/graphics/assets/inter-atlas.rle": "ui/graphics/assets/inter-atlas-provenance.json",
}
# Every file tools/package_windows_qemu.py may put in a bundle, by role.
FIRMWARE = {  # file -> (package, manifest firmware version key, licence notice)
    "OVMF_CODE.fd": ("ovmf", "ovmf_package_version", "licenses/OVMF-COPYRIGHT"),
    "OVMF_VARS.template.fd": ("ovmf", "ovmf_package_version", "licenses/OVMF-COPYRIGHT"),
    "bios-256k.bin": ("seabios", "seabios_package_version", "licenses/SeaBIOS-COPYRIGHT"),
    "VGA.rom": ("seabios", "seabios_package_version", "licenses/SeaBIOS-COPYRIGHT"),
}
BUNDLE_ROLES = {
    **{name: "firmware" for name in FIRMWARE},
    "esp/kernel.elf": "first-party build", "esp/EFI/BOOT/BOOTX64.EFI": "first-party build",
    "Start-NieuwOS.ps1": "first-party launcher", "Acceleration.ps1": "first-party launcher",
    "README.md": "first-party documentation", "volume.empty.img": "generated empty volume",
}
BUNDLE_NOTICE_DIR = "licenses/"
# Design and documentation fonts: every tracked font file must match a SHA-256 in this record.
FONT_RECORD = "ui/design/fonts/FONTS.md"
FONT_SUFFIXES = {".ttf", ".otf", ".ttc", ".woff", ".woff2"}
OFL_11 = re.compile(rb"licensed under the SIL Open Font License, Version 1\.1")
# Exact tool pins in CI: python-/node-version keys and the cargo/rustup toolchain forms.
TOOL_PIN = re.compile(r"^\s*(python|node)-version:\s*['\"]?([^'\"\s#]+)", re.M)
RUST_PIN = re.compile(r"(?:cargo\s+\+|--toolchain\s+|toolchain\s+install\s+|toolchain\s*=\s*['\"])(\d+\.\d+\.\d+)")
EXACT = re.compile(r"\d+\.\d+\.\d+")
REQUIREMENT = re.compile(r"([A-Za-z0-9][A-Za-z0-9._-]*)==([^\s;]+)")
MAX_MANIFEST_BYTES = 4 * 1024 * 1024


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


def crate_archive(cache: Path, name: str, version: str, digest: str) -> tarfile.TarFile:
    """The .crate archive from `cache`, only if its SHA-256 is the lockfile checksum."""
    try:
        data = (cache / f"{name}-{version}.crate").read_bytes()
    except OSError:
        raise SbomError(f"{name} {version}: no archive in the crate cache") from None
    if hashlib.sha256(data).hexdigest() != digest:
        raise SbomError(f"{name} {version}: archive SHA-256 differs from the lockfile")
    return tarfile.open(fileobj=io.BytesIO(data))


def record_licences(cache: Path, root: Path = ROOT, source_commit: str | None = None) -> dict:
    """The declared licence of every registry crate, from its hash-verified archive in `cache`."""
    tree = Tree(root, source_commit or "HEAD")
    registry, _ = crates(tree, lockfiles(tree), {})
    entries = []
    for component in registry:
        name, version, digest = component["name"], component["version"], component["hashes"][0]["content"]
        try:
            with crate_archive(cache, name, version, digest) as archive:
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


def git_blob(data: bytes) -> str:
    return hashlib.sha1(b"blob %d\0" % len(data) + data).hexdigest()


def quantum_trees(tree: Tree, registry: list[dict]) -> dict[str, tuple[dict, dict[str, str]]]:
    """Each QUANTUM_DIR/<name>-<version>/ tree: its registry component and file -> git blob id."""
    components = {f"{c['name']}-{c['version']}": c for c in registry}
    trees: dict[str, tuple[dict, dict[str, str]]] = {}
    for path in tree.files:
        if not path.startswith(QUANTUM_DIR):
            continue
        directory, _, rest = path[len(QUANTUM_DIR):].partition("/")
        if directory not in components or not rest:
            raise SbomError(f"{path}: not inside a <name>-<version>/ tree of a locked registry crate")
        trees.setdefault(directory, (components[directory], {}))[1][rest] = git_blob(tree.read(path))
    return trees


def record_quantum(cache: Path, root: Path = ROOT, source_commit: str | None = None) -> dict:
    """QUANTUM_RECORD: every licence-text file must be byte-identical to the same path in the archive."""
    tree = Tree(root, source_commit or "HEAD")
    registry, _ = crates(tree, lockfiles(tree), {})
    entries = []
    for directory, (component, files) in sorted(quantum_trees(tree, registry).items()):
        name, version, digest = component["name"], component["version"], component["hashes"][0]["content"]
        try:
            with crate_archive(cache, name, version, digest) as archive:
                for path, blob in files.items():
                    member = archive.extractfile(f"{directory}/{path}")
                    if member is None or git_blob(member.read()) != blob:
                        raise SbomError(f"{QUANTUM_DIR}{directory}/{path}: differs from the registry archive")
        except (KeyError, tarfile.TarError):
            raise SbomError(f"{QUANTUM_DIR}{directory}: a tracked file is not in the registry archive") from None
        entries.append({"name": name, "version": version, "sha256": digest, "files": dict(sorted(files.items()))})
    return {
        "schema": QUANTUM_SCHEMA,
        "method": "git blob id of every tracked file under experiments/quantum/third-party/<name>-<version>/, "
                  "each equal to the same path in the .crate archive whose SHA-256 equals the Cargo.lock "
                  "checksum; generated by tools/sbom.py --record-quantum",
        "evidence_limit": "Byte identity with the registry release only; which licence applies to the "
                          "redistributed binaries is not assessed; not a legal assessment.",
        "crates": entries,
    }


def quantum_identity(tree: Tree, registry: list[dict]) -> None:
    """Bind each licence-text tree to its registry component, offline, against QUANTUM_RECORD."""
    trees = quantum_trees(tree, registry)
    if not trees:
        return
    if QUANTUM_RECORD not in tree.files:
        raise SbomError(f"{QUANTUM_DIR}: no {QUANTUM_RECORD}")
    data = json.loads(tree.read(QUANTUM_RECORD))
    if data.get("schema") != QUANTUM_SCHEMA:
        raise SbomError(f"{QUANTUM_RECORD}: schema {data.get('schema')!r}, expected {QUANTUM_SCHEMA}")
    records = {f"{e['name']}-{e['version']}": e for e in data.get("crates", [])}
    for directory, (component, files) in sorted(trees.items()):
        record = records.get(directory)
        if record is None:
            raise SbomError(f"{QUANTUM_RECORD}: no record for {directory}")
        if record["sha256"] != component["hashes"][0]["content"]:
            raise SbomError(f"{QUANTUM_RECORD}: {directory}: SHA-256 differs from the lockfile")
        if record["files"] != files:
            raise SbomError(f"{QUANTUM_DIR}{directory}: tracked files differ from {QUANTUM_RECORD}")
        component["properties"] += [{"name": "baryon:licence-texts", "value": f"{QUANTUM_DIR}{directory}"},
                                    {"name": "baryon:licence-texts-identity", "value": QUANTUM_RECORD}]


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


def design_fonts(tree: Tree) -> list[dict]:
    """Every tracked font file, bound by SHA-256 to FONT_RECORD and to the OFL 1.1 notice beside it."""
    fonts = [path for path in tree.files if Path(path).suffix.lower() in FONT_SUFFIXES and not in_vendor(path)]
    if not fonts:
        return []
    if FONT_RECORD not in tree.files:
        raise SbomError(f"{len(fonts)} tracked font files but no {FONT_RECORD}")
    # Table rows name files in backticks and carry one backticked SHA-256: file name -> digest.
    record = {}
    for row in tree.read(FONT_RECORD).decode("utf-8").splitlines():
        cells = row.split("|")
        digest = re.search(r"`([0-9a-f]{64})`", row)
        if row.startswith("|") and len(cells) > 2 and digest:
            record.update(dict.fromkeys(re.findall(r"`([^`]+)`", cells[1]), digest.group(1)))
    components = []
    for path in fonts:
        name, directory = Path(path).name, Path(path).parent
        digest = hashlib.sha256(tree.read(path)).hexdigest()
        if record.get(name) != digest:
            raise SbomError(f"{path}: SHA-256 {digest} is not the one {FONT_RECORD} records for {name}")
        # shortcut: only OFL 1.1 notices are recognised; extend when a font under another licence lands.
        notice = (directory / f"OFL-{name.split('[')[0].rsplit('.', 1)[0]}.txt").as_posix()
        if notice not in tree.files or not OFL_11.search(tree.read(notice)):
            raise SbomError(f"{path}: no OFL 1.1 notice {notice}")
        notice_sha = hashlib.sha256(tree.read(notice)).hexdigest()
        matches = record.get(Path(notice).name) == notice_sha
        if not matches and directory == Path(FONT_RECORD).parent:
            raise SbomError(f"{notice}: SHA-256 {notice_sha} differs from {FONT_RECORD}")
        components.append({
            "type": "file", "bom-ref": f"file:{path}", "name": name,
            "licenses": [{"expression": "OFL-1.1"}],
            "hashes": [{"alg": "SHA-256", "content": digest}],
            "properties": [{"name": "baryon:licence-record", "value": FONT_RECORD},
                           {"name": "baryon:licence-notice", "value": notice},
                           {"name": "baryon:licence-notice-sha256", "value": notice_sha},
                           {"name": "baryon:notice-matches-record", "value": "yes" if matches else "no"}],
        })
    return components


def build_tools(tree: Tree) -> list[dict]:
    """Exact tool versions the repository pins, and its hash-pinned Python packages."""
    pins: dict[tuple[str, str], set[str]] = {}
    for path in tree.named("rust-toolchain.toml"):
        channel = tomllib.loads(tree.read(path).decode("utf-8")).get("toolchain", {}).get("channel")
        if not (isinstance(channel, str) and EXACT.fullmatch(channel)):
            raise SbomError(f"{path}: toolchain channel {channel!r} is not an exact version")
        pins.setdefault(("rust", channel), set()).add(path)
    for path in tree.files:
        if not (path.startswith(".github/") and path.endswith((".yml", ".yaml"))):
            continue
        text = tree.read(path).decode("utf-8")
        found = [m.groups() for m in TOOL_PIN.finditer(text)] + [("rust", v) for v in RUST_PIN.findall(text)]
        for tool, version in found:
            if not EXACT.fullmatch(version):
                raise SbomError(f"{path}: {tool} pin {version!r} is not an exact version")
            pins.setdefault((tool, version), set()).add(path)
    components = [{"type": "application", "bom-ref": f"tool:{tool}@{version}", "name": tool, "version": version,
                   "properties": [{"name": "baryon:pinned-in", "value": ", ".join(sorted(files))}]}
                  for (tool, version), files in sorted(pins.items())]
    packages: dict[tuple[str, str], dict] = {}
    for path in tree.files:
        if in_vendor(path) or not re.fullmatch(r"requirements[^/]*\.txt", Path(path).name):
            continue
        for line in tree.read(path).decode("utf-8").replace("\\\n", " ").splitlines():
            line = line.split(" #")[0].strip()
            if not line or line.startswith("#"):
                continue
            pin, hashes = REQUIREMENT.match(line), re.findall(r"--hash=sha256:([0-9a-f]{64})", line)
            if not pin or not hashes:
                raise SbomError(f"{path}: {line!r} is not an exact, hash-pinned requirement")
            name, version = re.sub(r"[-_.]+", "-", pin.group(1)).lower(), pin.group(2)
            entry = packages.setdefault((name, version), {
                "type": "library", "bom-ref": f"pkg:pypi/{name}@{version}", "name": name, "version": version,
                "purl": f"pkg:pypi/{name}@{version}", "hashes": [], "properties": []})
            entry["hashes"] = [{"alg": "SHA-256", "content": h}
                               for h in sorted({h["content"] for h in entry["hashes"]} | set(hashes))]
            entry["properties"].append({"name": "baryon:pinned-in", "value": path})
    for path in tree.named("package.json"):
        declared = json.loads(tree.read(path))
        if any(declared.get(key) for key in ("dependencies", "devDependencies",
                                             "optionalDependencies", "peerDependencies")):
            raise SbomError(f"{path}: declares Node packages, which need a lockfile record first")
    # Requirements files carry no licence record, so none is asserted (as for unrecorded crates).
    return components + [packages[key] for key in sorted(packages)]


def build(root: Path = ROOT, source_commit: str | None = None) -> dict:
    tree = Tree(root, source_commit or "HEAD")
    locks = lockfiles(tree)
    registry, first_party = crates(tree, locks, licence_records(tree))
    quantum_identity(tree, registry)
    patched = vendored(tree)
    atlases = font_atlases(tree)
    fonts = design_fonts(tree)
    tools = build_tools(tree)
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
                {"name": "baryon:tool-scope", "value": "exact versions pinned in repository records; "
                 "installed tool binaries are not hashed; no tracked package.json declares Node packages"},
                {"name": "baryon:not-covered", "value": "run-time firmware and model weights, which the "
                 "repository does not track (bundle scope, R03 item 3); system packages CI installs "
                 "through apt (QEMU, OVMF, dnsmasq); licences of the pinned Python packages; "
                 "non-Cargo third-party source (vendor/upstream/ archives)"},
            ],
        },
        "components": registry + patched + atlases + fonts + tools,
    }


def bundle(path: Path) -> dict:
    """CycloneDX SBOM of one Windows QEMU test bundle; see the module docstring."""
    try:
        data = path.read_bytes()
        archive = zipfile.ZipFile(io.BytesIO(data))
    except (OSError, zipfile.BadZipFile) as error:
        raise SbomError(f"{path.name}: unreadable ZIP ({error})") from error
    entries: dict[str, zipfile.ZipInfo] = {}
    for info in archive.infolist():
        if info.is_dir() or info.filename in entries:
            raise SbomError(f"{path.name}: directory or duplicate entry {info.filename!r}")
        entries[info.filename] = info
    if "manifest.json" not in entries or entries["manifest.json"].file_size > MAX_MANIFEST_BYTES:
        raise SbomError(f"{path.name}: missing or oversized manifest.json")
    try:
        manifest = json.loads(archive.read("manifest.json"))
        files, firmware = dict(manifest["files"]), dict(manifest["firmware"])
        commit, source = manifest["source_commit"], manifest["source_sha256"]
    except (ValueError, KeyError, TypeError) as error:
        raise SbomError(f"{path.name}: malformed manifest.json") from error
    if not (isinstance(commit, str) and re.fullmatch(r"[0-9a-f]{40}", commit)
            and isinstance(source, str) and HEX64.fullmatch(source)):
        raise SbomError(f"{path.name}: manifest lacks a source commit or source SHA-256")
    names = set(entries) - {"manifest.json"}
    if set(files) != names:
        raise SbomError(f"{path.name}: ZIP entries and manifest files differ: {sorted(names ^ set(files))}")
    components = []
    for name in sorted(names):
        info, record = entries[name], files[name]
        role = "licence notice" if name.startswith(BUNDLE_NOTICE_DIR) else BUNDLE_ROLES.get(name)
        if role is None or (role == "licence notice" and info.file_size > 1024 * 1024):
            raise SbomError(f"{path.name}: unclassified file {name!r}; a model or other component needs a role first")
        if not isinstance(record, dict) or record.get("size_bytes") != info.file_size:
            raise SbomError(f"{path.name}: {name} size differs from its manifest record")
        digest = hashlib.sha256(archive.read(info)).hexdigest()
        if record.get("sha256") != digest:
            raise SbomError(f"{path.name}: {name} SHA-256 differs from its manifest record")
        component = {"type": "file", "bom-ref": f"bundle:{name}", "name": name,
                     "hashes": [{"alg": "SHA-256", "content": digest}],
                     "properties": [{"name": "baryon:role", "value": role}]}
        if name in FIRMWARE:
            package, key, notice = FIRMWARE[name]
            version = firmware.get(key)
            if not (isinstance(version, str) and version) or notice not in names:
                raise SbomError(f"{path.name}: {name} lacks its {key} or {notice}")
            component.update(type="firmware", group=package, version=version)
            component["properties"].append({"name": "baryon:licence-notice", "value": notice})
        components.append(component)
    return {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "version": 1,
        "metadata": {
            "component": {"type": "application", "bom-ref": "bundle", "name": path.name, "version": commit,
                          "hashes": [{"alg": "SHA-256", "content": hashlib.sha256(data).hexdigest()}]},
            "properties": [
                {"name": "baryon:scope", "value": "one Windows QEMU test bundle; closed, classified file list"},
                {"name": "baryon:source-sha256", "value": source},
                {"name": "baryon:kernel-feature", "value": str(manifest.get("kernel_feature", ""))},
                {"name": "baryon:models", "value": "none: no bundle file has a model role"},
                {"name": "baryon:not-covered", "value": "crates linked into esp/kernel.elf and BOOTX64.EFI "
                 "(repository SBOM, a lockfile superset); modules and licences inside the firmware images "
                 "(J review); the QEMU binary, which the bundle does not ship"},
            ],
        },
        "components": components,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--output", type=Path, help="write the SBOM here instead of stdout")
    parser.add_argument("--source-commit", help="git revision to read every input from (default: HEAD)")
    parser.add_argument("--record-licences", type=Path, metavar="CRATE_CACHE",
                        help=f"write the {LICENCE_RECORD} record from this .crate cache instead of the SBOM")
    parser.add_argument("--record-quantum", type=Path, metavar="CRATE_CACHE",
                        help=f"write the {QUANTUM_RECORD} record from this .crate cache instead of the SBOM")
    parser.add_argument("--bundle", type=Path, metavar="ZIP",
                        help="describe this Windows QEMU test bundle instead of the repository")
    args = parser.parse_args(argv)
    try:
        data = (record_licences(args.record_licences, source_commit=args.source_commit)
                if args.record_licences
                else record_quantum(args.record_quantum, source_commit=args.source_commit)
                if args.record_quantum else bundle(args.bundle) if args.bundle
                else build(source_commit=args.source_commit))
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
