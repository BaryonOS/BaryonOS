#!/usr/bin/env python3
"""Compare tools/repro_check.py reports from separate hosts for one source commit.

Each input is the JSON line that repro_check.py prints, produced on its own host
(for CI: separate GitHub-hosted runners with different OS images). The comparison
passes only if every report passed its own two-build check, names the expected
clean commit and the same source fingerprint, and every build on every host has
the same kernel, loader and ESP payload digests.

Every native profile also requires the complete GPT/FAT32 boot disk.
The hosted runners share one checkout path. This does not test path independence.

With --package (records printed by tools/package_windows_qemu.py, two per host), it
also compares the product package: the archives of one host must be byte-identical, and
every listed payload entry except the host-supplied OVMF code, variables and notice
(RUNNER_INPUTS) must have the same digest on every host. The archive container and its
manifest.json embed those inputs, so they are compared within one host only. The kernel
and loader entries must be the reproduced builds.
"""
from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

ARTIFACTS = ("kernel", "loader", "image_payload")
# .github/actions/setup-qemu pins a different OVMF per runner image: recorded, not compared across hosts.
RUNNER_INPUTS = ("OVMF_CODE.fd", "OVMF_VARS.template.fd", "licenses/OVMF-COPYRIGHT")
PACKAGE_ARTIFACTS = {"kernel": "esp/kernel.elf", "loader": "esp/EFI/BOOT/BOOTX64.EFI", "boot_disk": "boot.img"}
DIGEST = re.compile(r"[0-9a-f]{64}")


def compare(reports: dict[str, dict], expected_commit: str) -> dict:
    errors: list[str] = []
    digests: dict[str, dict[str, str]] = {}
    fingerprints = set()
    profiles = [r.get("kernel_feature") for r in reports.values() if isinstance(r, dict)]
    product = any(profile is not None for profile in profiles)
    if product and not all(isinstance(p, str) and p and p == profiles[0] for p in profiles):
        errors.append("native build profiles differ or are missing")
    artifacts = ARTIFACTS + ("boot_disk",) if product else ARTIFACTS
    if len(reports) < 2:
        errors.append("need reports from at least two hosts")
    for host, report in sorted(reports.items()):
        if not isinstance(report, dict):
            errors.append(f"{host}: report missing or not a JSON object")
            fingerprints.add(None)
            continue
        source = report.get("build_source") or {}
        if report.get("passed") is not True:
            errors.append(f"{host}: same-host reproduction did not pass")
        if source.get("commit") != expected_commit:
            errors.append(f"{host}: built {source.get('commit')!r}, expected {expected_commit!r}")
        if source.get("status") != "":
            errors.append(f"{host}: checkout was not clean")
        fingerprints.add(report.get("source_sha256"))
        runs = report.get("runs") or []
        if len(runs) < 2:
            errors.append(f"{host}: fewer than two builds")
        for index, run in enumerate(runs):
            sha = (run.get("sha256") if isinstance(run, dict) else None) or {}
            if set(sha) != set(artifacts):
                errors.append(f"{host}: build {index} artifact set {sorted(map(str, sha))}")
            for name in artifacts:
                if not sha.get(name):
                    errors.append(f"{host}: build {index} has no {name} digest")
                digests.setdefault(name, {})[f"{host}/{index}"] = sha.get(name)
    if len(fingerprints) != 1 or None in fingerprints:
        errors.append(f"source fingerprints differ: {sorted(map(str, fingerprints))}")
    differences = {name: values for name, values in digests.items() if len(set(values.values())) != 1}
    if differences:
        errors.append("artifact digests differ across builds: " + ", ".join(sorted(differences)))
    return {
        "schema_version": 1,
        "passed": not errors,
        "expected_commit": expected_commit,
        "hosts": sorted(reports),
        "source_sha256": next(iter(fingerprints)) if len(fingerprints) == 1 else None,
        "sha256": {name: next(iter(set(values.values()))) for name, values in digests.items()
                   if name not in differences},
        "differences": differences,
        "errors": errors,
        "image_kind": ("canonical ESP payload manifest and GPT/FAT32 boot disk"
                       if product else "canonical ESP payload manifest, not a FAT disk image"),
    }


def digest(value) -> bool:
    return isinstance(value, str) and DIGEST.fullmatch(value) is not None


def compare_packages(packages: dict[str, list], expected_commit: str, built: dict[str, str]) -> dict:
    """Same host: identical archives. Across hosts: identical entries apart from RUNNER_INPUTS."""
    errors: list[str] = []
    archives: dict[str, str] = {}
    entries: dict[str, dict[str, str]] = {}
    inputs: dict[str, dict[str, str]] = {}
    if len(packages) < 2:
        errors.append("need packages from at least two hosts")
    # A digest that differed across builds is already an error of compare(); report it once, not per package.
    errors += [f"no reproduced {name} digest to check packages against" for name in PACKAGE_ARTIFACTS if not built.get(name)]
    for host, records in sorted(packages.items()):
        if len(records) < 2:
            errors.append(f"{host}: fewer than two packages")
        host_archives = set()
        for index, record in enumerate(records):
            key = f"{host}/{index}"
            files = record.get("files") if isinstance(record, dict) else None
            if (not isinstance(files, dict) or not digest(record.get("sha256"))
                    or not all(isinstance(entry, dict) and digest(entry.get("sha256")) for entry in files.values())):
                errors.append(f"{key}: package record missing or malformed")
                continue
            if record.get("source_commit") != expected_commit:
                errors.append(f"{key}: packaged {record.get('source_commit')!r}, expected {expected_commit!r}")
            missing = [name for name in (*RUNNER_INPUTS, *PACKAGE_ARTIFACTS.values(), "volume.empty.img") if name not in files]
            if missing:
                errors.append(f"{key}: package lacks {missing}")
            for name, entry in PACKAGE_ARTIFACTS.items():
                if built.get(name) and entry in files and files[entry]["sha256"] != built[name]:
                    errors.append(f"{key}: {entry} is not the reproduced {name}")
            archives[key] = record["sha256"]
            host_archives.add(record["sha256"])
            entries[key] = {name: entry["sha256"] for name, entry in files.items() if name not in RUNNER_INPUTS}
            inputs[key] = {name: files[name]["sha256"] for name in RUNNER_INPUTS if name in files}
        # Missing or malformed records already carry their own error; compare only the valid archives.
        if len(host_archives) > 1:
            errors.append(f"{host}: package archives differ between builds")
    if len({json.dumps(value, sort_keys=True) for value in entries.values()}) > 1:
        errors.append("package entries differ across builds")
    # Like archive_sha256 and runner_inputs, entries is keyed by host/build on success and failure alike.
    return {"passed": not errors, "archive_sha256": archives, "runner_inputs": inputs, "errors": errors,
            "entries": entries}


def load(path: str):
    """A missing, empty or invalid report becomes None, so the comparison fails with a written result."""
    try:
        return json.loads(Path(path).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--expected-commit", required=True)
    parser.add_argument("--package", action="append", default=[], metavar="HOST=PACKAGE.json",
                        help="package record of one build; give two per host")
    parser.add_argument("reports", nargs="+", metavar="HOST=REPORT.json")
    args = parser.parse_args(argv)
    reports = {}
    for item in args.reports:
        host, separator, path = item.partition("=")
        if not separator or not host or host in reports:
            parser.error(f"expected a unique HOST=PATH, got {item!r}")
        reports[host] = load(path)
    packages: dict[str, list] = {host: [] for host in reports}  # every reported host needs its packages
    for item in args.package:
        host, separator, path = item.partition("=")
        if not separator or host not in reports:
            parser.error(f"expected HOST=PATH for a reported host, got {item!r}")
        packages.setdefault(host, []).append(load(path))
    result = compare(reports, args.expected_commit)
    if args.package:
        result["package"] = compare_packages(packages, args.expected_commit, result["sha256"])
        result["errors"] += [f"package: {error}" for error in result["package"]["errors"]]
        result["passed"] = not result["errors"]
    json.dump(result, sys.stdout, indent=2, sort_keys=True)
    print()
    return 0 if result["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
