"""Recheck source and Cargo evidence for candidates without named image symbols."""

from __future__ import annotations

import json
import os
import subprocess
import sys
from pathlib import Path

VERIFICATION = Path(__file__).parents[1]
sys.path.insert(0, str(VERIFICATION / "j-image-2026-12-03"))
from recheck_image import check  # noqa: E402

LEGAL = VERIFICATION.parent / "legal"
OUTPUT = LEGAL / "j20-no-symbol-candidates.json"
ROOTS = (
    ("kernel", "kernel/Cargo.toml", "x86_64-unknown-none", "native-system-materiaal"),
    ("loader", "boot/loader/Cargo.toml", "x86_64-unknown-uefi", "framebuffer"),
    ("keyring-service", "sdk/examples/keyring/Cargo.toml", "x86_64-unknown-none", "native"),
    ("materiaal-app", "sdk/examples/materiaal/Cargo.toml", "x86_64-unknown-none", "native"),
)
SOURCE_REFERENCES = {
    "elf-loader-core": ("boot/loader/src/main_default.rs", "elf_loader_core::parse(bytes)"),
    "nieuw-os-catalog-client": ("sdk/examples/materiaal/src/main.rs", "use nieuw_os_catalog_client::NativeTransport;"),
    "r-efi": ("boot/loader/src/main_default.rs", "use r_efi::{"),
}


def command(root: Path, args: list[str], env: dict | None = None) -> str:
    result = subprocess.run(args, cwd=root, env=env, text=True, capture_output=True, check=True)
    return result.stdout.strip()


def line_for(root: Path, relative: str, literal: str) -> int:
    lines = (root / relative).read_text().splitlines()
    matches = [number for number, line in enumerate(lines, 1) if literal in line]
    if len(matches) != 1:
        raise ValueError(f"expected one source reference in {relative}: {literal}")
    return matches[0]


def closure(root: Path, cargo: Path, rustc: Path, role: str, manifest: str,
            target: str, feature: str) -> tuple[set[str], dict[str, list[str]]]:
    env = os.environ.copy()
    env["RUSTC"] = str(rustc)
    metadata = json.loads(command(root, [
        str(cargo), "metadata", "--offline", "--locked", "--format-version", "1",
        "--filter-platform", target, "--features", feature, "--manifest-path", manifest,
    ], env))
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    by_id = {package["id"]: package["name"] for package in metadata["packages"]}
    pending = [metadata["resolve"]["root"]]
    seen = set()
    while pending:
        item = pending.pop()
        if item in seen:
            continue
        seen.add(item)
        for dependency in nodes[item]["deps"]:
            if any(kind["kind"] is None for kind in dependency["dep_kinds"]):
                pending.append(dependency["pkg"])
    parents: dict[str, set[str]] = {}
    for package_id in seen:
        for dependency in nodes[package_id]["deps"]:
            if dependency["pkg"] in seen and any(
                kind["kind"] is None for kind in dependency["dep_kinds"]
            ):
                parents.setdefault(by_id[dependency["pkg"]], set()).add(by_id[package_id])
    root_features = set(nodes[metadata["resolve"]["root"]]["features"])
    return root_features, {name: sorted(values) for name, values in parents.items()}


def collect(source: Path, artifact: Path, cargo: Path, rustc: Path) -> dict:
    identity = json.loads((LEGAL / "j00-build-identity.json").read_text())
    source_commit = identity["source"]["source_commit"]["value"]
    if command(source, ["git", "rev-parse", "HEAD"]) != source_commit:
        raise ValueError("source checkout does not match selected image")
    command(source, ["git", "diff", "--quiet"])
    command(source, ["git", "diff", "--cached", "--quiet"])
    check(artifact)
    candidates = {item["name"]: item for item in
                  json.loads((LEGAL / "j10-cargo-candidates.json").read_text())["packages"]}
    no_symbols = [item for item in
                  json.loads((LEGAL / "j20-linked-symbols.json").read_text())["packages"]
                  if item["symbol_evidence"] == "none-observed"]
    if len(no_symbols) != 12:
        raise ValueError("no-symbol candidate count changed")

    features_by_role = {}
    parents_by_role = {}
    for role, manifest, target, feature in ROOTS:
        features_by_role[role], parents_by_role[role] = closure(
            source, cargo, rustc, role, manifest, target, feature,
        )
    kernel_features = features_by_role["kernel"]
    if not {"native-system-materiaal", "native-volume", "milestone-m6a"} <= kernel_features:
        raise ValueError("selected kernel feature path changed")
    if {"milestone-m6b", "native-smp-legacy"} & kernel_features:
        raise ValueError("alternate kernel module became active")
    m3 = (source / "kernel/src/m2/m3.rs").read_text()
    if '#[cfg(feature = "native-volume")]\n#[cfg_attr(feature = "native-system", allow(dead_code))]\n#[path = "m3/volume.rs"]\nmod m5;' not in m3:
        raise ValueError("volume module selection changed")
    if "block_protocol" in (source / "kernel/src/m2/m3/volume.rs").read_text():
        raise ValueError("active volume module gained a block-protocol reference")
    references = sorted(
        str(path.relative_to(source)) for path in (source / "kernel/src").rglob("*.rs")
        if "block_protocol" in path.read_text()
    )
    expected_references = [
        "kernel/src/m2/m3/m5.rs", "kernel/src/m2/m3/m6.rs",
        "kernel/src/m2_legacy/m3/m5.rs", "kernel/src/m2_legacy/m3/m6.rs",
    ]
    if references != expected_references:
        raise ValueError("block-protocol source references changed")
    if 'include!("main_default.rs")' not in (source / "boot/loader/src/main.rs").read_text():
        raise ValueError("loader source selection changed")
    package_files = json.loads((LEGAL / "j20-package-files.json").read_text())["entries"]
    loader_entry = next(item for item in package_files
                        if item["package_path"] == "esp/EFI/BOOT/BOOTX64.EFI")
    loader_rebuild = json.loads((LEGAL / "j20-rebuild-comparison.json").read_text())["top_level_binaries"]["loader"]
    if not loader_rebuild["identical"] or loader_rebuild["published_sha256"] != loader_entry["sha256"]:
        raise ValueError("exact loader build comparison does not match package map")
    loader_map = json.loads((LEGAL / "j20-loader-map.json").read_text())
    if (loader_map["source_commit"] != source_commit
            or loader_map["artifact_sha256"] != identity["artefact"]["github_artifact"]["digest"].removeprefix("sha256:")
            or loader_map["loader_sha256"] != loader_entry["sha256"]
            or not loader_map["loader_bytes_equal_published"]
            or len(loader_map["elf_loader_core_object_rows"]) != 2):
        raise ValueError("exact loader linker-map evidence differs")

    rows = []
    for match in sorted(no_symbols, key=lambda item: item["name"]):
        name = match["name"]
        candidate = candidates[name]
        parents = {role: parents_by_role[role].get(name, [])
                   for role in candidate["reachable_from"] if role in parents_by_role}
        disposition = "unresolved"
        basis = "Normal Cargo reachability and no named symbols do not establish linked bytes or exclusion."
        if name == "os-loader":
            disposition = "bundled"
            basis = "This is the selected loader binary root; the exact published BOOTX64.EFI is package-mapped, hash-checked and equals the source-bound independent loader rebuild."
        elif name == "block-protocol":
            disposition = "build-only"
            basis = "The selected kernel enables native-volume, selecting volume.rs; all four block_protocol imports are confined to inactive M5/M6 or legacy modules, and the exact kernel has no named block_protocol symbol."
        elif name == "elf-loader-core":
            disposition = "bundled"
            basis = "A source-bound linker-map rebuild retains two elf-loader-core object symbols and reproduces the exact published BOOTX64.EFI bytes."
        row = {
            "name": name, "version_candidate": candidate["version"],
            "kind": candidate["kind"], "normal_dependency_parents": parents,
            "image_classification": disposition, "basis": basis,
        }
        if name in SOURCE_REFERENCES:
            path, literal = SOURCE_REFERENCES[name]
            row["source_reference"] = {"path": path, "line": line_for(source, path, literal)}
        rows.append(row)
    if sum(row["image_classification"] == "unresolved" for row in rows) != 9:
        raise ValueError("unexpected classification total")
    return {
        "schema": "baryonos.j20-no-symbol-candidates.v1",
        "source_commit": source_commit,
        "artifact_sha256": identity["artefact"]["github_artifact"]["digest"].removeprefix("sha256:"),
        "loader_sha256": loader_entry["sha256"],
        "selected_kernel_features": sorted(kernel_features),
        "inactive_block_protocol_source_paths": references,
        "classifications": {"bundled": 2, "build-only": 1, "unresolved": 9},
        "candidates": rows,
        "evidence_limit": "The loader root, two retained elf-loader-core symbols in a byte-identical map-enabled rebuild, and a feature-excluded kernel dependency receive bounded classifications. Source imports and Cargo edges do not prove bytes for the nine remaining candidates, particularly type-only and inlined dependencies. The map is not the original CI map.",
    }


def main() -> int:
    if len(sys.argv) != 6 or sys.argv[5] not in {"--write", "--check"}:
        print("usage: audit.py SOURCE_CHECKOUT ARTIFACT_ZIP CARGO RUSTC --write|--check", file=sys.stderr)
        return 2
    try:
        record = collect(*(Path(arg).resolve() for arg in sys.argv[1:5]))
        content = json.dumps(record, indent=2) + "\n"
        if sys.argv[5] == "--write":
            OUTPUT.write_text(content)
        elif OUTPUT.read_text() != content:
            raise ValueError("no-symbol candidate record differs")
        print(f"candidates=12 bundled=2 build-only=1 unresolved=9")
        return 0
    except (AssertionError, KeyError, OSError, ValueError,
            subprocess.CalledProcessError) as error:
        print(f"no-symbol audit failed: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
