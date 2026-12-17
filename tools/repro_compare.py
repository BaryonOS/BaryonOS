#!/usr/bin/env python3
"""Compare tools/repro_check.py reports from separate hosts for one source commit.

Each input is the JSON line that repro_check.py prints, produced on its own host
(for CI: separate GitHub-hosted runners with different OS images). The comparison
passes only if every report passed its own two-build check, names the expected
clean commit and the same source fingerprint, and every build on every host has
the same kernel, loader and ESP payload digests.

Like repro_check.py, this covers the ESP payload manifest, not a FAT disk image,
and the hosted runners share one checkout path. It is not release-image or
path-independent reproduction.
"""
from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

ARTIFACTS = ("kernel", "loader", "image_payload")


def compare(reports: dict[str, dict], expected_commit: str) -> dict:
    errors: list[str] = []
    digests: dict[str, dict[str, str]] = {}
    fingerprints = set()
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
            if set(sha) != set(ARTIFACTS):
                errors.append(f"{host}: build {index} artifact set {sorted(map(str, sha))}")
            for name in ARTIFACTS:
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
        "image_kind": "canonical ESP payload manifest, not a FAT disk image",
    }


def load(path: str):
    """A missing, empty or invalid report becomes None, so the comparison fails with a written result."""
    try:
        return json.loads(Path(path).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--expected-commit", required=True)
    parser.add_argument("reports", nargs="+", metavar="HOST=REPORT.json")
    args = parser.parse_args(argv)
    reports = {}
    for item in args.reports:
        host, separator, path = item.partition("=")
        if not separator or not host or host in reports:
            parser.error(f"expected a unique HOST=PATH, got {item!r}")
        reports[host] = load(path)
    result = compare(reports, args.expected_commit)
    json.dump(result, sys.stdout, indent=2, sort_keys=True)
    print()
    return 0 if result["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
