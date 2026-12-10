"""Audit explicit MPL registration for image-reachable project Cargo packages.

This is a file-scope inventory, not a licence or contributor-rights opinion.
Run only against the exact source commit recorded by the candidate graph.
"""

from __future__ import annotations

import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path


SOFTWARE_SUFFIXES = {".rs", ".s", ".S", ".ld", ".lds", ".toml"}


def git_output(root: Path, *args: str) -> str:
    result = subprocess.run(
        ["git", *args], cwd=root, text=True, capture_output=True, check=False
    )
    if result.returncode:
        raise RuntimeError(f"git {args[0]} failed with exit {result.returncode}")
    return result.stdout.strip()


def collect(source_root: Path, candidates: dict) -> dict:
    source_commit = candidates["source_commit"]
    if git_output(source_root, "rev-parse", "HEAD") != source_commit:
        raise ValueError("source checkout does not match candidate graph commit")
    register_path = source_root / "MPL-2.0-FILES.txt"
    license_path = source_root / "LICENSE"
    register_bytes = register_path.read_bytes()
    register = {
        line.strip()
        for line in register_bytes.decode().splitlines()
        if line.strip() and not line.startswith("#")
    }
    tracked = set(git_output(source_root, "ls-files").splitlines())
    results = []
    for package in candidates["packages"]:
        if package["kind"] != "project-source":
            continue
        manifest = package["manifest"]
        if not manifest or manifest not in tracked:
            raise ValueError(f"missing tracked manifest for {package['name']}")
        directory = Path(manifest).parent
        prefix = "" if directory == Path(".") else f"{directory}/"
        files = sorted(
            path for path in tracked
            if path.startswith(prefix)
            and Path(path).suffix in SOFTWARE_SUFFIXES
            and (path == manifest or "/src/" in f"/{path}" or Path(path).name == "build.rs"
                 or Path(path).suffix in {".ld", ".lds", ".s", ".S"})
        )
        # A package root can contain another package; assign each file to the
        # nearest Cargo.toml directory to avoid counting nested crates twice.
        files = [
            path for path in files
            if not any(
                other != manifest and path.startswith(f"{Path(other).parent}/")
                and len(Path(other).parent.parts) > len(directory.parts)
                for other in tracked if Path(other).name == "Cargo.toml"
            )
        ]
        covered = [path for path in files if path in register]
        uncovered = [path for path in files if path not in register]
        direct_notices = {}
        for path in uncovered:
            head = "\n".join((source_root / path).read_text(errors="replace").splitlines()[:24])
            match = re.search(r"SPDX-License-Identifier:\s*([^\s*]+)", head)
            if match:
                direct_notices[path] = match.group(1)
        results.append({
            "name": package["name"],
            "version": package["version"],
            "manifest": manifest,
            "reachable_from": package["reachable_from"],
            "registered_files": covered,
            "unregistered_files": uncovered,
            "unregistered_file_spdx_notices": direct_notices,
            "disposition": "unresolved: file-level licence or owner decision required" if uncovered
                           else "registered MPL-2.0 scope; contributor rights not checked",
        })
    return {
        "schema": "baryonos.j10-project-license-scope.v1",
        "source_commit": source_commit,
        "profile": candidates["profile"],
        "basis": "LICENSING.md and explicit MPL-2.0-FILES.txt at source_commit",
        "register_sha256": hashlib.sha256(register_bytes).hexdigest(),
        "license_text_sha256": hashlib.sha256(license_path.read_bytes()).hexdigest(),
        "packages": results,
        "totals": {
            "project_packages": len(results),
            "registered_files": sum(len(p["registered_files"]) for p in results),
            "unregistered_files": sum(len(p["unregistered_files"]) for p in results),
            "unregistered_files_with_spdx_notice": sum(len(p["unregistered_file_spdx_notices"]) for p in results),
            "packages_with_unregistered_files": sum(bool(p["unregistered_files"]) for p in results),
        },
        "evidence_limit": "Registration is not proof of contributor rights, linked code, or complete include/build-script provenance.",
    }


if __name__ == "__main__":
    if len(sys.argv) != 4:
        print("usage: audit_project_scope.py SOURCE_CHECKOUT CANDIDATES_JSON OUTPUT_JSON", file=sys.stderr)
        raise SystemExit(2)
    try:
        data = collect(Path(sys.argv[1]), json.loads(Path(sys.argv[2]).read_text()))
    except (OSError, ValueError, KeyError, RuntimeError) as error:
        print(f"scope audit failed: {error}", file=sys.stderr)
        raise SystemExit(1) from error
    Path(sys.argv[3]).write_text(json.dumps(data, indent=2) + "\n")
    print(json.dumps(data["totals"], sort_keys=True))
