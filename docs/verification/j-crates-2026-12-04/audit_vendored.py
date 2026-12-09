"""Compare image-reachable vendored crates with verified upstream archives."""

from __future__ import annotations

import hashlib
import json
import subprocess
import sys
import tarfile
from pathlib import Path


# crates.io API /api/v1/crates/<name>/<version>, retrieved 2026-12-04 UTC.
UPSTREAM_SHA256 = {
    ("hkdf", "0.13.0"): "4aaa26c720c68b866f2c96ef5c1264b3e6f473fe5d4ce61cd44bbe913e553018",
    ("hmac", "0.13.0"): "6303bc9732ae41b04cb554b844a762b4115a61bfaa81e3e83050991eeb56863f",
}


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def collect(source_root: Path, cache_root: Path, candidates: dict) -> dict:
    head = subprocess.run(
        ["git", "rev-parse", "HEAD"], cwd=source_root,
        text=True, capture_output=True, check=True,
    ).stdout.strip()
    if head != candidates["source_commit"]:
        raise ValueError("source checkout does not match candidate graph commit")
    records = []
    for package in candidates["packages"]:
        if package["kind"] != "vendored":
            continue
        name, version = package["name"], package["version"]
        expected = UPSTREAM_SHA256[(name, version)]
        matches = [
            path for path in cache_root.glob(f"*/{name}-{version}.crate")
            if sha256(path.read_bytes()) == expected
        ]
        if len(matches) != 1:
            raise ValueError(f"missing unique crates.io checksum match for {name} {version}")
        vendor_root = str(Path(package["manifest"]).parent)
        tracked = subprocess.run(
            ["git", "ls-files", "-z", "--", vendor_root], cwd=source_root,
            capture_output=True, check=True,
        ).stdout.decode().rstrip("\0").split("\0")
        local = {
            path.removeprefix(vendor_root + "/"): (source_root / path).read_bytes()
            for path in tracked if path.startswith(vendor_root + "/")
        }
        upstream = {}
        with tarfile.open(matches[0], "r:gz") as tar:
            for member in tar.getmembers():
                parts = Path(member.name).parts
                if not member.isfile() or len(parts) < 2 or parts[0] != f"{name}-{version}":
                    continue
                file = tar.extractfile(member)
                if file is None:
                    raise ValueError(f"unreadable archive member for {name} {version}")
                upstream["/".join(parts[1:])] = file.read()
        shared = sorted(local.keys() & upstream.keys())
        modified = [
            {"file": path, "upstream_sha256": sha256(upstream[path]),
             "local_sha256": sha256(local[path])}
            for path in shared if local[path] != upstream[path]
        ]
        upstream_meta = json.loads(upstream[".cargo_vcs_info.json"])
        records.append({
            "name": name,
            "version": version,
            "declared_license": package["license_declared"],
            "vendor_root": vendor_root,
            "upstream_archive_url": f"https://crates.io/api/v1/crates/{name}/{version}/download",
            "upstream_metadata_url": f"https://crates.io/api/v1/crates/{name}/{version}",
            "upstream_archive_sha256": expected,
            "upstream_vcs": upstream_meta,
            "identical_shared_files": len(shared) - len(modified),
            "modified_shared_files": modified,
            "local_only_files": sorted(local.keys() - upstream.keys()),
            "upstream_only_files": sorted(upstream.keys() - local.keys()),
            "license_texts_identical": all(
                local.get(path) == upstream.get(path)
                for path in ("LICENSE-APACHE", "LICENSE-MIT")
            ),
        })
    return {
        "schema": "baryonos.j10-vendored-crates.v1",
        "source_commit": head,
        "profile": candidates["profile"],
        "upstream_metadata_retrieved_utc_date": "2026-12-04",
        "packages": records,
        "evidence_limit": "Byte comparison does not establish linked retention, legal fork rights, or inclusion of upstream texts in the image package.",
    }


if __name__ == "__main__":
    if len(sys.argv) != 5:
        print("usage: audit_vendored.py SOURCE_CHECKOUT CARGO_CACHE CANDIDATES_JSON OUTPUT_JSON", file=sys.stderr)
        raise SystemExit(2)
    try:
        result = collect(
            Path(sys.argv[1]), Path(sys.argv[2]), json.loads(Path(sys.argv[3]).read_text())
        )
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError, tarfile.TarError) as error:
        print(f"vendor audit failed: {error}", file=sys.stderr)
        raise SystemExit(1) from error
    Path(sys.argv[4]).write_text(json.dumps(result, indent=2) + "\n")
    print(f"vendored={len(result['packages'])}")
