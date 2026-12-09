"""Collect source-bound Cargo package candidates for the selected image.

Run against the clean source checkout named by SOURCE_COMMIT. Cargo's normal
dependency closure is a candidate inventory; it does not prove linked bytes.
"""

from __future__ import annotations

import json
import subprocess
import sys
from pathlib import Path


SOURCE_COMMIT = "7c42143e63d06b5487a0a48542f97f59f6082bb0"
ROOTS = [
    ("kernel", "kernel/Cargo.toml", "x86_64-unknown-none", "native-system-materiaal"),
    ("loader", "boot/loader/Cargo.toml", "x86_64-unknown-uefi", "framebuffer"),
    ("desktop-init", "sdk/examples/desktop-init/Cargo.toml", "x86_64-unknown-none", "native"),
    ("keyring-service", "sdk/examples/keyring/Cargo.toml", "x86_64-unknown-none", "native"),
    ("volume-service", "sdk/examples/volume-docs/Cargo.toml", "x86_64-unknown-none", "native"),
    ("materiaal-app", "sdk/examples/materiaal/Cargo.toml", "x86_64-unknown-none", "native"),
    ("native-compositor", "sdk/examples/compositor/Cargo.toml", "x86_64-unknown-none", "native"),
    ("input-source-and-policy", "sdk/examples/input-service/Cargo.toml", "x86_64-unknown-none", "native"),
]


def run(root: Path, args: list[str]) -> str:
    result = subprocess.run(args, cwd=root, text=True, capture_output=True, check=False)
    if result.returncode:
        raise RuntimeError(f"command failed ({result.returncode}): {args[0]} {args[1]}")
    return result.stdout.strip()


def collect(root: Path) -> dict:
    assert run(root, ["git", "rev-parse", "HEAD"]) == SOURCE_COMMIT
    packages: dict[tuple[str, str, str], dict] = {}
    closures = []
    for role, manifest, target, feature in ROOTS:
        raw = run(
            root,
            [
                "cargo", "metadata", "--offline", "--locked", "--format-version", "1",
                "--filter-platform", target, "--features", feature,
                "--manifest-path", manifest,
            ],
        )
        metadata = json.loads(raw)
        by_id = {p["id"]: p for p in metadata["packages"]}
        nodes = {n["id"]: n for n in metadata["resolve"]["nodes"]}
        pending = [metadata["resolve"]["root"]]
        seen = set()
        while pending:
            package_id = pending.pop()
            if package_id in seen:
                continue
            seen.add(package_id)
            for dep in nodes[package_id]["deps"]:
                if any(kind["kind"] is None for kind in dep["dep_kinds"]):
                    pending.append(dep["pkg"])
        lock_path = Path(metadata["workspace_root"]) / "Cargo.lock"
        lock = str(lock_path.relative_to(root))
        closures.append({"role": role, "manifest": manifest, "target": target,
                         "feature": feature, "lock": lock, "reachable_packages": len(seen)})
        for package_id in seen:
            p = by_id[package_id]
            source = p["source"] or "local"
            key = (p["name"], p["version"], source)
            manifest_path = str(Path(p["manifest_path"]).relative_to(root)) if source == "local" else None
            kind = "vendored" if manifest_path and "/vendor/" in manifest_path else (
                "project-source" if manifest_path else "registry")
            item = packages.setdefault(key, {
                "name": p["name"], "version": p["version"], "kind": kind,
                "source": source, "repository": p["repository"],
                "license_declared": p["license"], "manifest": manifest_path,
                "evidence_locks": [], "reachable_from": [],
                "image_classification": "unresolved",
                "local_modifications": "not yet checked against upstream" if kind == "vendored" else (
                    "not applicable: project source at source commit" if kind == "project-source" else
                    "not yet checked against registry archive"),
            })
            if role not in item["reachable_from"]:
                item["reachable_from"].append(role)
            if lock not in item["evidence_locks"]:
                item["evidence_locks"].append(lock)
    items = sorted(packages.values(), key=lambda p: (p["kind"], p["name"], p["version"]))
    for item in items:
        item["reachable_from"].sort()
        item["evidence_locks"].sort()
    return {
        "schema": "baryonos.j10-cargo-candidates.v1",
        "source_commit": SOURCE_COMMIT,
        "profile": "native-system-materiaal",
        "evidence_limit": "Feature-resolved normal Cargo dependency reachability is not proof of linked code; classify against the seven exact embedded ELFs before J-20 acceptance.",
        "closures": closures,
        "packages": items,
    }


if __name__ == "__main__":
    if len(sys.argv) != 3:
        print("usage: collect_candidates.py SOURCE_CHECKOUT OUTPUT_JSON", file=sys.stderr)
        raise SystemExit(2)
    source_root, output = Path(sys.argv[1]).resolve(), Path(sys.argv[2])
    try:
        result = collect(source_root)
    except (AssertionError, RuntimeError, ValueError, KeyError) as error:
        print(f"candidate collection failed: {error}", file=sys.stderr)
        raise SystemExit(1) from error
    output.write_text(json.dumps(result, indent=2) + "\n")
    print(f"closures={len(result['closures'])} packages={len(result['packages'])}")
