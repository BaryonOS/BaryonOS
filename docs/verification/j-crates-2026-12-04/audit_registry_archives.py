"""Bind reachable registry packages to lock checksums and upstream archives."""

from __future__ import annotations

import hashlib
import json
import subprocess
import sys
import tarfile
import tomllib
from pathlib import Path


LICENSE_PREFIXES = ("LICENSE", "LICENCE", "COPYING", "NOTICE")


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def collect(source_root: Path, cache_root: Path, candidates: dict) -> dict:
    head = subprocess.run(
        ["git", "rev-parse", "HEAD"], cwd=source_root, text=True,
        capture_output=True, check=True,
    ).stdout.strip()
    if head != candidates["source_commit"]:
        raise ValueError("source checkout does not match candidate graph commit")
    locks = {}
    for path in sorted({path for p in candidates["packages"] for path in p["evidence_locks"]}):
        lock_data = (source_root / path).read_bytes()
        locks[path] = {
            "sha256": sha256(lock_data),
            "packages": tomllib.loads(lock_data.decode())["package"],
        }
    entries = []
    for package in candidates["packages"]:
        if package["kind"] != "registry":
            continue
        name, version = package["name"], package["version"]
        checksums = set()
        for path in package["evidence_locks"]:
            matches = [
                p for p in locks[path]["packages"]
                if p["name"] == name and p["version"] == version
                and p.get("source") == package["source"]
            ]
            if len(matches) != 1 or "checksum" not in matches[0]:
                raise ValueError(f"missing unique lock checksum for {name} {version} in {path}")
            checksums.add(matches[0]["checksum"])
        if len(checksums) != 1:
            raise ValueError(f"inconsistent lock checksums for {name} {version}")
        expected = checksums.pop()
        archive_name = f"{name}-{version}.crate"
        archives = sorted(cache_root.glob(f"*/{archive_name}"))
        matching = [archive for archive in archives if sha256(archive.read_bytes()) == expected]
        if len(matching) != 1:
            raise ValueError(f"expected one archive with lock checksum for {name} {version}; found {len(matching)}")
        archive = matching[0]
        license_files = []
        with tarfile.open(archive, "r:gz") as tar:
            for member in tar.getmembers():
                parts = Path(member.name).parts
                if not member.isfile() or len(parts) != 2 or not parts[1].upper().startswith(LICENSE_PREFIXES):
                    continue
                file = tar.extractfile(member)
                if file is None:
                    raise ValueError(f"unreadable licence member for {name} {version}")
                content = file.read()
                license_files.append({
                    "archive_member": member.name,
                    "sha256": sha256(content),
                    "bytes": len(content),
                })
        entries.append({
            "name": name,
            "version": version,
            "source": package["source"],
            "declared_license": package["license_declared"],
            "upstream_archive_url": f"https://crates.io/api/v1/crates/{name}/{version}/download",
            "archive_sha256": expected,
            "lockfiles": package["evidence_locks"],
            "reachable_from": package["reachable_from"],
            "license_text_members": sorted(license_files, key=lambda item: item["archive_member"]),
            "disposition": "archive verified; image inclusion and licence choice unresolved",
        })
    return {
        "schema": "baryonos.j10-registry-crates.v1",
        "source_commit": head,
        "profile": candidates["profile"],
        "lockfile_sha256": {path: locks[path]["sha256"] for path in sorted(locks)},
        "packages": entries,
        "totals": {
            "registry_packages": len(entries),
            "license_text_members": sum(len(p["license_text_members"]) for p in entries),
            "packages_without_root_license_member": sum(not p["license_text_members"] for p in entries),
        },
        "evidence_limit": "Lock-matched upstream archives do not prove linked code, licence selection, or distribution of the original texts.",
    }


if __name__ == "__main__":
    if len(sys.argv) != 5:
        print("usage: audit_registry_archives.py SOURCE_CHECKOUT CARGO_CACHE CANDIDATES_JSON OUTPUT_JSON", file=sys.stderr)
        raise SystemExit(2)
    try:
        result = collect(
            Path(sys.argv[1]), Path(sys.argv[2]), json.loads(Path(sys.argv[3]).read_text())
        )
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError, tarfile.TarError) as error:
        print(f"registry audit failed: {error}", file=sys.stderr)
        raise SystemExit(1) from error
    Path(sys.argv[4]).write_text(json.dumps(result, indent=2) + "\n")
    print(json.dumps(result["totals"], sort_keys=True))
