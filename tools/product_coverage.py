#!/usr/bin/env python3
"""Report which accepted criteria today's CI gates exercise on the product image.

The declared table docs/release/product-coverage.toml maps every accepted
criterion of docs/progress.json to the CI job that re-exercises it, the build
profile that job boots and the QEMU machine shape its runner uses. This tool
only relates those declared values to the product profile and to VM-FR:

- profile: "product" (exact kernel/loader feature), "product-superset" (the
  kernel feature's Cargo closure contains the product feature and the loader is
  equal: the product plus test hooks or extra apps), "other" or "unmapped";
- machine: per-field equality with VM-FR (machine, cpu, smp, memory).

It accepts nothing and changes no score. tools/tests/test_product_coverage.py
pins each row against the workflow and runner text so the table cannot drift.
"""
from __future__ import annotations

import argparse
import json
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
TABLE = ROOT / "docs/release/product-coverage.toml"
PROGRESS = ROOT / "docs/progress.json"
KERNEL = ROOT / "kernel/Cargo.toml"
MACHINE_FIELDS = ("machine", "cpu", "smp", "memory_mib")
ROW_FIELDS = ("scope", "workflow", "job", "check", "runner", "kernel_feature", "loader_feature", "manifest_checked",
              *MACHINE_FIELDS)


def load(path: Path = TABLE) -> dict:
    with path.open("rb") as handle:
        return tomllib.load(handle)


def accepted_criteria(path: Path = PROGRESS) -> list[str]:
    data = json.loads(path.read_text(encoding="utf-8"))
    return [gate["id"] for track in data["tracks"] for gate in track["gates"]
            if gate["status"] == "accepted"]


def kernel_features(path: Path = KERNEL) -> dict:
    with path.open("rb") as handle:
        return tomllib.load(handle)["features"]


def feature_closure(feature: str, features: dict) -> set[str]:
    seen = {feature}
    stack = [feature]
    while stack:
        for item in features.get(stack.pop(), []):
            if item in features and item not in seen:
                seen.add(item)
                stack.append(item)
    return seen


def profile_relation(row: dict, product: dict, features: dict) -> str:
    if "unmapped" in row:
        return "unmapped"
    kernel, loader = row["kernel_feature"], row["loader_feature"]
    if (kernel, loader) == (product["kernel_feature"], product["loader_feature"]):
        return "product"
    # Comma-joined profiles build several features into one kernel.
    closure = set().union(*(feature_closure(part, features) for part in kernel.split(",")))
    if product["kernel_feature"] in closure and loader == product["loader_feature"]:
        return "product-superset"
    return "other"


def machine_relation(row: dict, vm_fr: dict) -> dict[str, bool] | None:
    if "unmapped" in row:
        return None
    return {field: row[field] == vm_fr[field] for field in MACHINE_FIELDS}


def problems(table: dict, accepted: list[str], features: dict) -> list[str]:
    """Structural errors only; criteria off the product image are findings, not problems."""
    found = []
    rows = table.get("row", [])
    for row in rows:
        name = row.get("criterion", "?")
        if "unmapped" in row:
            if not str(row["unmapped"]).strip():
                found.append(f"{name}: unmapped needs a reason")
            continue
        found += [f"{name}: missing {key}" for key in ROW_FIELDS if key not in row]
        found += [f"{name}: unknown kernel feature {part}"
                  for part in str(row.get("kernel_feature", "")).split(",") if part not in features]
    names = [row.get("criterion") for row in rows]
    covered = set(names)
    found += [f"{criterion}: duplicate row" for criterion in sorted(covered, key=str) if names.count(criterion) > 1]
    found += [f"{criterion}: no row" for criterion in accepted if criterion not in covered]
    found += [f"{criterion}: row for a criterion that is not accepted"
              for criterion in sorted(covered - set(accepted), key=str)]
    return found


def report(table: dict, features: dict) -> list[dict]:
    product, vm_fr = table["product"], table["vm_fr"]
    result = []
    for row in table.get("row", []):
        machine = machine_relation(row, vm_fr)
        result.append({
            "criterion": row["criterion"],
            "check": row.get("check"),
            "profile": profile_relation(row, product, features),
            "scope": row.get("scope"),
            "manifest_checked": row.get("manifest_checked"),
            "kernel_feature": row.get("kernel_feature"),
            "loader_feature": row.get("loader_feature"),
            "vm_fr": machine,
            "vm_fr_all": None if machine is None else all(machine.values()),
            "note": row.get("unmapped") or row.get("note", ""),
        })
    return result


def markdown(rows: list[dict], table: dict) -> str:
    product, vm_fr = table["product"], table["vm_fr"]
    lines = [
        f"Product profile `{product['kernel_feature']}` / `{product['loader_feature']}`; "
        f"VM-FR {vm_fr['machine']}, {vm_fr['cpu']}, {vm_fr['smp']} vCPU, {vm_fr['memory_mib']} MiB.",
        "",
        "| Criterion | Check | Scope | Profile | Kernel / loader feature | Manifest checked | VM-FR fields differing | Note |",
        "|---|---|---|---|---|---|---|---|",
    ]
    for row in rows:
        differing = "" if row["vm_fr"] is None else (
            ", ".join(field for field, same in row["vm_fr"].items() if not same) or "none")
        built = "" if row["kernel_feature"] is None else f"`{row['kernel_feature']}` / `{row['loader_feature']}`"
        checked = {True: "yes", False: "no", None: ""}[row["manifest_checked"]]
        lines.append(f"| {row['criterion']} | {row['check'] or ''} | {row['scope'] or ''} | {row['profile']} | {built} | "
                     f"{checked} | {differing} | {row['note']} |")
    counts: dict[str, int] = {}
    for row in rows:
        counts[row["profile"]] = counts.get(row["profile"], 0) + 1
    on_vm_fr = sum(1 for row in rows if row["vm_fr_all"])
    lines += ["", "Profiles: " + ", ".join(f"{key} {value}" for key, value in sorted(counts.items()))
              + f". Rows on the full VM-FR machine shape: {on_vm_fr} of {len(rows)}."]
    return "\n".join(lines) + "\n"


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--json", action="store_true", help="print the relations as JSON")
    args = parser.parse_args(argv)
    table, features = load(), kernel_features()
    errors = problems(table, accepted_criteria(), features)
    if errors:
        print("\n".join("product-coverage: " + error for error in errors), file=sys.stderr)
        return 1
    rows = report(table, features)
    sys.stdout.write(json.dumps(rows, indent=2) + "\n" if args.json else markdown(rows, table))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
