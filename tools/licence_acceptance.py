#!/usr/bin/env python3
"""Check the prepared device-licence acceptance catalogue, docs/release/licence-acceptance.toml.

Preparation only: this checks that the catalogue is complete and keeps the owner's T-1b
parameters (100 degraded boots, 30 calendar days). It runs nothing against a licence
service and proves no licence behaviour.
"""
import sys
import tomllib
from pathlib import Path

CATALOGUE = Path(__file__).resolve().parents[1] / "docs/release/licence-acceptance.toml"
IDS = [f"LIC-{n}" for n in range(17, 35)]
PARAMETERS = {"max_degraded_boots": 100, "max_degraded_days": 30}
OUTCOMES = {"VALID", "TEMPORARILY_UNVERIFIABLE", "INVALID", "RECOVERY", "SEPARATED",
            "FLOOR_HOLDS", "LIMIT_RECORDED"}


def problems(data):
    found = []
    if data.get("parameters") != PARAMETERS:
        found.append(f"parameters must be {PARAMETERS} (owner decision T-1b)")
    ids = [c.get("id") for c in data.get("case", [])]
    if ids != IDS:
        found.append(f"cases must be {IDS[0]}..{IDS[-1]} in order, once each")
    for case in data.get("case", []):
        if case.get("outcome") not in OUTCOMES:
            found.append(f"{case.get('id')}: unknown outcome {case.get('outcome')!r}")
        if not case.get("fault"):
            found.append(f"{case.get('id')}: no fault")
    for name, rows in (data.get("conditions") or {}).items():
        if not rows or any(r not in IDS for r in rows):
            found.append(f"condition {name}: must name existing rows")
    if not data.get("conditions"):
        found.append("no owner conditions")
    return found


def main():
    found = problems(tomllib.loads(CATALOGUE.read_text(encoding="utf-8")))
    for line in found:
        print(f"licence acceptance catalogue: {line}", file=sys.stderr)
    if not found:
        print(f"licence acceptance catalogue: {len(IDS)} cases, T-1b parameters kept "
              "(preparation, not evidence)")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main())
