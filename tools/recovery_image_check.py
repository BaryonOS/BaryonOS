#!/usr/bin/env python3
"""Check that a fault-injection image is the product image plus one test feature (#530).

Run this before a recovery-time series. `recovery_report.py` refuses a real series
without a passing result for the same kernel and hardware. Four things are checked:

  feature   the injection feature enables the product feature and nothing else, and
            the product feature does not reach any "test-" feature
  build     both manifests of tools/build.py are equal, except the kernel, the profile
            name and the processes named with --changed; loader and source are the same
  marker    the T0 marker is in the injection kernel and not in the product kernel
  behaviour without a fault, start time and message latency agree: p50 and p95 each
            differ by no more than the spread (p95 - p50) of the product image

STARTS is one JSON object per image, from starts without a fault:
  format "recovery-starts", version 1, kernel_sha256, hardware_class, hardware_label
  foreign_load   highest share seen of the pinned cores used by other work
  ready_s        start time of each start, in seconds
  latency_ms     message latency of each start, in milliseconds
Both lists need at least 100 values. A noisy product image makes the last check weak,
so the result always shows the spread and the differences.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import tomllib

from common import ROOT, save_json, sha256_bytes
from recovery_report import HARDWARE_CLASSES, MIN_RUNS, is_id, is_number, need
from run_fr_r02_cold import nearest_rank

MARKER = b"RECOVERY:T0:"
FOREIGN_LOAD_MAX = 0.1  # the FR-R02 budget
MAY_DIFFER = {"profile", "kernel_feature", "kernel"}
STARTS_KEYS = {"format", "version", "kernel_sha256", "hardware_class", "hardware_label", "foreign_load",
               "ready_s", "latency_ms"}


def closure(features: dict[str, list[str]], name: str) -> set[str]:
    found, todo = set(), [name]
    while todo:
        if (item := todo.pop()) not in found:
            found.add(item)
            todo += features.get(item, [])
    return found


def check_features(features: dict[str, list[str]], product: str, injection: str) -> None:
    need(product in features and not product.startswith("test-"), f"{product} is not a product feature")
    leaked = sorted(f for f in closure(features, product) if f.startswith("test-"))
    need(not leaked, f"product feature {product} reaches {leaked}")
    need(injection.startswith("test-") and features.get(injection) == [product],
         f"{injection} must be a test feature that enables only {product}")


def flatten(value: object, path: str = "") -> dict[str, object]:
    """Leaves by path; list entries with a name use it, so one changed process stays one path."""
    if isinstance(value, dict) and value:
        items = [(str(k), v) for k, v in value.items()]
    elif isinstance(value, list) and value:
        items = [(v["name"] if isinstance(v, dict) and "name" in v else str(i), v) for i, v in enumerate(value)]
        need(len({k for k, _ in items}) == len(items), f"manifest: repeated name in {path}")
    else:
        return {path: value}
    return {p: leaf for k, v in items for p, leaf in flatten(v, f"{path}/{k}").items()}


def check_build(product: dict, injection: dict, changed: list[str]) -> None:
    processes = {app["name"] for app in product["materiaal"]["apps"]}
    need(processes.issuperset(changed), f"not a process of the product: {sorted(set(changed) - processes)}")

    def rest(manifest: dict) -> dict[str, object]:
        return flatten({k: v for k, v in manifest.items() if k not in MAY_DIFFER})
    a, b = rest(product), rest(injection)
    paths = {p for p in a.keys() | b.keys() if p not in a or p not in b or a[p] != b[p]}
    unexpected = sorted(p for p in paths if not any(p.startswith(f"/materiaal/apps/{name}/") for name in changed))
    need(not unexpected, f"images differ outside the injection: {unexpected[:5]}")
    unused = sorted(name for name in changed if not any(p.startswith(f"/materiaal/apps/{name}/") for p in paths))
    need(not unused, f"named as changed but equal: {unused}")


def check_kernels(product: dict, injection: dict, product_kernel: bytes, injection_kernel: bytes) -> None:
    for name, manifest, kernel in (("product", product, product_kernel), ("injection", injection, injection_kernel)):
        need(manifest["kernel"]["sha256"] == sha256_bytes(kernel), f"{name} kernel does not match its manifest")
    need(MARKER not in product_kernel, "the product kernel contains the injection marker")
    need(MARKER in injection_kernel, "the injection kernel does not contain the injection marker")


def load_starts(raw: bytes, manifest: dict) -> dict:
    starts = json.loads(raw)
    need(isinstance(starts, dict) and set(starts) == STARTS_KEYS, "starts: wrong fields")
    need(starts["format"] == "recovery-starts" and starts["version"] == 1, "starts: unknown format or version")
    need(starts["kernel_sha256"] == manifest["kernel"]["sha256"], "starts: of another kernel")
    need(starts["hardware_class"] in HARDWARE_CLASSES and is_id(starts["hardware_label"]), "starts: hardware")
    need(is_number(starts["foreign_load"]) and 0 <= starts["foreign_load"] <= FOREIGN_LOAD_MAX,
         "starts: too much foreign load; repeat the series")
    for key in ("ready_s", "latency_ms"):
        need(isinstance(starts[key], list) and len(starts[key]) >= MIN_RUNS[95]
             and all(is_number(v) and v > 0 for v in starts[key]), f"starts: {key} needs {MIN_RUNS[95]} positive values")
    return starts


def compare(product: list[float], injection: list[float]) -> dict:
    p50, p95 = nearest_rank(product, 50), nearest_rank(product, 95)
    differences = {"p50": nearest_rank(injection, 50) - p50, "p95": nearest_rank(injection, 95) - p95}
    return {"product_p50": p50, "product_p95": p95, "spread": p95 - p50, "difference": differences,
            "agrees": all(abs(v) <= p95 - p50 for v in differences.values())}


def check(features: dict[str, list[str]], product: dict, injection: dict, product_kernel: bytes,
          injection_kernel: bytes, product_starts: bytes, injection_starts: bytes, changed: list[str]) -> dict:
    """Raise when the images differ in more than the injection; otherwise report the behaviour."""
    check_features(features, product["kernel_feature"], injection["kernel_feature"])
    check_build(product, injection, changed)
    check_kernels(product, injection, product_kernel, injection_kernel)
    a, b = load_starts(product_starts, product), load_starts(injection_starts, injection)
    need((a["hardware_class"], a["hardware_label"]) == (b["hardware_class"], b["hardware_label"]),
         "starts: the two images ran on different hardware")
    behaviour = {key: compare(a[key], b[key]) for key in ("ready_s", "latency_ms")}
    return {"format": "recovery-image-check", "version": 1, "passed": all(v["agrees"] for v in behaviour.values()),
            "product_feature": product["kernel_feature"], "injection_feature": injection["kernel_feature"],
            "product_kernel_sha256": product["kernel"]["sha256"], "kernel_sha256": injection["kernel"]["sha256"],
            "source_sha256": product["source_sha256"], "changed": sorted(changed),
            "hardware_class": a["hardware_class"], "hardware_label": a["hardware_label"],
            "product_starts_sha256": sha256_bytes(product_starts),
            "injection_starts_sha256": sha256_bytes(injection_starts), "behaviour": behaviour}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for image in ("product", "injection"):
        for part in ("manifest", "kernel", "starts"):
            parser.add_argument(f"--{image}-{part}", type=Path, required=True)
    parser.add_argument("--changed", action="append", default=[], help="process that carries the fault; repeatable")
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    features = tomllib.loads((ROOT / "kernel/Cargo.toml").read_text(encoding="utf-8"))["features"]
    result = check(features, json.loads(args.product_manifest.read_bytes()), json.loads(args.injection_manifest.read_bytes()),
                   args.product_kernel.read_bytes(), args.injection_kernel.read_bytes(),
                   args.product_starts.read_bytes(), args.injection_starts.read_bytes(), args.changed)
    save_json(args.output, result)
    print("image check:", "passed" if result["passed"] else "the injection changes the behaviour")
    return 0 if result["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
