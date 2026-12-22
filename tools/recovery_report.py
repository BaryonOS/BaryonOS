#!/usr/bin/env python3
"""Evaluate one recovery-time series: one frozen plan, one hardware class (#530).

The runner writes only facts. This tool decides what counts as recovered, so the
implementer and the runner do not judge their own result. It never says that a
release criterion passed: the targets are provisional until the owner binds them.

PLAN is one JSON object, fixed before the first run:
  format "recovery-plan", version 1
  synthetic          true for generated test data; copied into the report
  source_commit      40 hex digits
  kernel_sha256      64 hex digits, the injection kernel
  image_check_sha256 digest of the passing recovery_image_check.py result; null only
                     when synthetic
  hardware_class     "vm-emulation", "vm-kvm" or "physical"
  hardware_label     public profile name, no serial number or host name
  seed               integer that selects the injection moments
  foreign_load_max   highest share of the pinned cores used by other work
  cases              list of objects:
    case, component, injection, load   identifiers
    runs             planned number of runs
    expected         "recovered"  the component returns without a system restart
                     "restarted"  the system restarts by itself
                     "limited"    the system ends in the limited state
                     "undisturbed"  no fault injected; any detection is a false one
    limit_s          target in seconds; null for "limited" and "undisturbed"
    storage_check    true if confirmed saves are compared after each run

RUNS is JSON Lines. The first line binds it to the plan:
  {"format": "recovery-runs", "version": 1, "plan_sha256": "..."}
Each other line is one run, also when it failed or the runner had to stop it:
  case, run          run counts from 1 to the planned number
  outcome            "recovered", "restarted", "limited", "undisturbed" or "stopped"
  times              object with the points T0 to T5 that were seen, as integer
                     nanoseconds of the host's monotonic clock; leave out the rest
  cause              identifier of a known cause, or null
  lost_confirmed     confirmed saves missing or changed afterwards; null if unchecked
  tasks_ok, tasks_total   other user tasks that completed, and that were tried
  foreign_load       share from 0 to 1
  log_sha256         digest of the raw log, which stays local
Identifiers are lower case letters, digits, "-", "_" and ".", at most 64.

The points are defined in docs/TEST-STRATEGY.md, "Service recovery". The limit
applies to T4 - T0, and for "restarted" to T2 - T0. In the report "failed" as a
time means that this rank falls on a failed run: a failed run is slower than every
measured time and is never left out. A null percentile means too few runs for it.
"""
from __future__ import annotations

import argparse
import functools
import json
import math
from pathlib import Path
import re

from common import save_json, sha256_bytes
from run_fr_r02_cold import nearest_rank

HARDWARE_CLASSES = ("vm-emulation", "vm-kvm", "physical")
POINTS = ("T0", "T1", "T2", "T3", "T4", "T5")
PHASES = {"detection_s": ("T0", "T1"), "revocation_s": ("T1", "T2"), "replacement_s": ("T2", "T3"),
          "service_s": ("T3", "T4"), "stable_s": ("T4", "T5"), "total_s": ("T0", "T4")}
TIMED = ("recovered", "restarted")
EXPECTED = (*TIMED, "limited", "undisturbed")
PLAN_KEYS = {"format", "version", "synthetic", "source_commit", "kernel_sha256", "image_check_sha256",
             "hardware_class", "hardware_label", "seed", "foreign_load_max", "cases"}
CASE_KEYS = {"case", "component", "injection", "load", "runs", "expected", "limit_s", "storage_check"}
RUN_KEYS = {"case", "run", "outcome", "times", "cause", "lost_confirmed", "tasks_ok", "tasks_total",
            "foreign_load", "log_sha256"}
MIN_RUNS = {50: 1, 95: 100, 99: 1000}
TIMEOUT_FACTOR = 10


def need(condition: object, message: str) -> None:
    if not condition:
        raise ValueError(message)


def is_id(value: object) -> bool:
    return isinstance(value, str) and re.fullmatch(r"[a-z0-9][a-z0-9._-]{0,63}", value) is not None


def is_hex(value: object, digits: int) -> bool:
    return isinstance(value, str) and re.fullmatch(rf"[0-9a-f]{{{digits}}}", value) is not None


def is_count(value: object, least: int = 0) -> bool:
    return type(value) is int and value >= least


def is_number(value: object) -> bool:
    return type(value) in (int, float) and math.isfinite(value)


def binomial_cdf(k: int, n: int, p: float) -> float:
    """P(X <= k); in logarithms, because the coefficients overflow a float above n = 1029."""
    if k < 0:
        return 0.0
    if k >= n or p <= 0:
        return 1.0
    if p >= 1:
        return 0.0
    return min(1.0, math.fsum(math.exp(math.lgamma(n + 1) - math.lgamma(i + 1) - math.lgamma(n - i + 1)
                                       + i * math.log(p) + (n - i) * math.log1p(-p)) for i in range(k + 1)))


def success_interval(ok: int, n: int) -> list[float]:
    """Exact (Clopper-Pearson) two-sided 95% interval."""
    def solve(k: int, target: float) -> float:
        low, high = 0.0, 1.0
        for _ in range(60):
            middle = (low + high) / 2
            low, high = (middle, high) if binomial_cdf(k, n, middle) > target else (low, middle)
        return (low + high) / 2
    return [0.0 if ok == 0 else solve(ok - 1, 0.975), 1.0 if ok == n else solve(ok, 0.025)]


@functools.cache
def upper_rank(n: int, percent: int) -> int | None:
    """Lowest rank that is a 95% upper confidence limit for the percentile, for any distribution."""
    return next((k for k in range(1, n + 1) if binomial_cdf(k - 1, n, percent / 100) >= 0.95), None)


def seconds(value: float) -> float | str:
    return "failed" if math.isinf(value) else round(value, 6)


def distribution(values: list[float]) -> dict:
    """`values` holds one entry per run, infinite for a failed run."""
    ordered, good = sorted(values), [v for v in values if math.isfinite(v)]
    result: dict = {"mean_of_successful": round(math.fsum(good) / len(good), 6) if good else None,
                    "max": seconds(ordered[-1])}
    for percent, least in MIN_RUNS.items():
        enough = len(ordered) >= least
        result[f"p{percent}"] = seconds(nearest_rank(ordered, percent)) if enough else None
        rank = upper_rank(len(ordered), percent) if enough else None
        result[f"p{percent}_upper95"] = seconds(ordered[rank - 1]) if rank else None
    return result


def load_plan(raw: bytes) -> dict:
    plan = json.loads(raw)
    need(isinstance(plan, dict) and set(plan) == PLAN_KEYS, "plan: wrong fields")
    need(plan["format"] == "recovery-plan" and type(plan["version"]) is int and plan["version"] == 1,
         "plan: unknown format or version")
    need(type(plan["synthetic"]) is bool and type(plan["seed"]) is int, "plan: synthetic or seed")
    need(is_hex(plan["source_commit"], 40) and is_hex(plan["kernel_sha256"], 64), "plan: commit or kernel digest")
    need(is_hex(plan["image_check_sha256"], 64) or (plan["synthetic"] and plan["image_check_sha256"] is None),
         "plan: a real series needs an image check")
    need(plan["hardware_class"] in HARDWARE_CLASSES and is_id(plan["hardware_label"]),
         "plan: hardware")
    need(is_number(plan["foreign_load_max"]) and 0 <= plan["foreign_load_max"] <= 1, "plan: foreign_load_max")
    need(isinstance(plan["cases"], list) and plan["cases"], "plan: no cases")
    for case in plan["cases"]:
        need(isinstance(case, dict) and set(case) == CASE_KEYS, "plan: wrong case fields")
        need(all(is_id(case[k]) for k in ("case", "component", "injection", "load")), "plan: case identifier")
        need(is_count(case["runs"], 1) and case["expected"] in EXPECTED and type(case["storage_check"]) is bool,
             f"plan: case {case['case']}")
        timed = case["expected"] in TIMED
        need(is_number(case["limit_s"]) and case["limit_s"] > 0 if timed else case["limit_s"] is None,
             f"plan: limit of {case['case']}")
    names = [case["case"] for case in plan["cases"]]
    need(len(names) == len(set(names)), "plan: duplicate case")
    return plan


def load_runs(raw: bytes, plan: dict, plan_sha256: str) -> dict[str, list[dict]]:
    lines = [json.loads(line) for line in raw.splitlines() if line.strip()]
    need(lines and lines[0] == {"format": "recovery-runs", "version": 1, "plan_sha256": plan_sha256},
         "runs: the first line does not match this plan")
    planned = {case["case"]: case["runs"] for case in plan["cases"]}
    runs: dict[str, dict[int, dict]] = {name: {} for name in planned}
    for run in lines[1:]:
        need(isinstance(run, dict) and set(run) == RUN_KEYS, "runs: wrong fields")
        need(isinstance(run["case"], str) and run["case"] in planned, "runs: unknown case")
        where = f"runs: {run['case']} run {run['run']}"
        need(is_count(run["run"], 1) and run["run"] <= planned[run["case"]], f"{where}: not planned")
        need(run["run"] not in runs[run["case"]], f"{where}: recorded twice")
        need(run["outcome"] in (*EXPECTED, "stopped"), f"{where}: outcome")
        times = run["times"]
        need(isinstance(times, dict) and set(times) <= set(POINTS) and all(is_count(v) and v < 2**63 for v in times.values()),
             f"{where}: times")
        seen = [times[p] for p in POINTS if p in times]
        need(seen == sorted(seen), f"{where}: times out of order")
        need(run["cause"] is None or is_id(run["cause"]), f"{where}: cause")
        need(run["lost_confirmed"] is None or is_count(run["lost_confirmed"]), f"{where}: lost_confirmed")
        need(is_count(run["tasks_ok"]) and is_count(run["tasks_total"]) and run["tasks_ok"] <= run["tasks_total"],
             f"{where}: tasks")
        need(is_number(run["foreign_load"]) and 0 <= run["foreign_load"] <= 1, f"{where}: foreign_load")
        need(is_hex(run["log_sha256"], 64), f"{where}: log digest")
        runs[run["case"]][run["run"]] = run
    for name, count in planned.items():
        need(len(runs[name]) == count, f"runs: {name} has {len(runs[name])} of {count} planned runs")
    return {name: [by_number[i] for i in sorted(by_number)] for name, by_number in runs.items()}


def check_image(plan: dict, raw: bytes | None) -> None:
    """Bind a real series to a passing comparison of the injection image with the product image."""
    if plan["image_check_sha256"] is None:
        return
    need(raw is not None and sha256_bytes(raw) == plan["image_check_sha256"], "image check: missing or another file")
    result = json.loads(raw)
    need(result["format"] == "recovery-image-check" and result["passed"] is True, "image check: not passed")
    need(all(result[key] == plan[key] for key in ("kernel_sha256", "hardware_class", "hardware_label")),
         "image check: of another kernel or hardware")


def limited_time(case: dict, times: dict) -> float:
    """The time that the limit applies to; the caller has checked that the points exist."""
    return (times["T2" if case["expected"] == "restarted" else "T4"] - times["T0"]) / 1e9


def failure(case: dict, run: dict) -> str | None:
    """Why this run does not count as successful, from the facts and not from the runner's opinion."""
    times = run["times"]
    if run["lost_confirmed"]:
        return "lost-confirmed-save"
    if case["storage_check"] and run["lost_confirmed"] is None:
        return "storage-not-checked"
    if run["outcome"] != case["expected"]:
        return f"outcome-{run['outcome']}"
    if case["expected"] == "undisturbed":
        return "false-detection" if set(times) & {"T1", "T2", "T3"} else None
    required = POINTS[:5] if case["expected"] in TIMED else POINTS[:2]
    if missing := [p for p in required if p not in times]:
        return f"missing-{missing[0].lower()}"
    if case["expected"] in TIMED and limited_time(case, times) > TIMEOUT_FACTOR * case["limit_s"]:
        return "timeout"
    return None


def evaluate_case(case: dict, runs: list[dict], foreign_load_max: float) -> dict:
    result = {key: case[key] for key in ("case", "component", "injection", "load", "expected", "limit_s", "runs")}
    lost = sum(run["lost_confirmed"] or 0 for run in runs)
    result["lost_confirmed"] = lost
    reasons = [failure(case, run) for run in runs]
    exceptions = [{"run": run["run"], "reason": reason, "cause": run["cause"], "log_sha256": run["log_sha256"]}
                  for run, reason in zip(runs, reasons) if reason]
    if max(run["foreign_load"] for run in runs) > foreign_load_max:
        # A lost save is still a real defect; only the times and shares of this case are unusable.
        return result | {"status": "lost-confirmed-save" if lost else "invalid-foreign-load", "exceptions": exceptions}
    good = reasons.count(None)
    tried = sum(run["tasks_total"] for run in runs)
    result |= {"successful": good, "success_share": round(good / len(runs), 6),
               "success_interval95": [round(v, 6) for v in success_interval(good, len(runs))],
               "other_tasks_share": round(sum(run["tasks_ok"] for run in runs) / tried, 6) if tried else None}
    if case["expected"] not in TIMED:
        status = "as-expected" if good == len(runs) else "has-failures"
        return result | {"status": "lost-confirmed-save" if lost else status, "exceptions": exceptions}
    judged = [math.inf if reason else limited_time(case, run["times"]) for run, reason in zip(runs, reasons)]
    result["limited_time_s"] = distribution(judged)
    result["phases"] = {
        name: distribution([(run["times"][end] - run["times"][start]) / 1e9
                            if reason is None and end in run["times"] else math.inf
                            for run, reason in zip(runs, reasons)])
        for name, (start, end) in PHASES.items()}
    exceptions += [{"run": run["run"], "reason": "above-limit", "cause": run["cause"], "log_sha256": run["log_sha256"]}
                   for run, value in zip(runs, judged) if case["limit_s"] < value < math.inf]
    if lost:
        status = "lost-confirmed-save"
    elif len(runs) < MIN_RUNS[95]:
        status = "too-few-runs"
    else:
        status = "p95-within-target" if nearest_rank(judged, 95) <= case["limit_s"] else "p95-above-target"
    return result | {"status": status, "exceptions": sorted(exceptions, key=lambda e: e["run"])}


def evaluate(plan_raw: bytes, runs_raw: bytes, image_check: bytes | None = None) -> dict:
    plan, plan_sha256 = load_plan(plan_raw), sha256_bytes(plan_raw)
    check_image(plan, image_check)
    runs = load_runs(runs_raw, plan, plan_sha256)
    cases = [evaluate_case(case, runs[case["case"]], plan["foreign_load_max"]) for case in plan["cases"]]
    components: dict[str, dict] = {}
    for case in cases:
        entry = components.setdefault(case["component"], {"lost_confirmed": 0, "cases": {}})
        entry["lost_confirmed"] += case["lost_confirmed"]
        entry["cases"][case["case"]] = case["status"]
    return {"format": "recovery-report", "version": 1, "plan_sha256": plan_sha256, "runs_sha256": sha256_bytes(runs_raw),
            **{key: plan[key] for key in ("synthetic", "source_commit", "kernel_sha256", "image_check_sha256",
                                          "hardware_class", "hardware_label")},
            "targets": "provisional", "components": components, "cases": cases}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("plan", type=Path)
    parser.add_argument("runs", type=Path)
    parser.add_argument("--image-check", type=Path, help="result of recovery_image_check.py")
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    report = evaluate(args.plan.read_bytes(), args.runs.read_bytes(),
                      args.image_check.read_bytes() if args.image_check else None)
    save_json(args.output, report)
    print(f"{report['hardware_class']} {report['hardware_label']}{' SYNTHETIC' if report['synthetic'] else ''}")
    for case in report["cases"]:
        times = case.get("limited_time_s", {})
        print(f"{case['component']}/{case['case']}: {case['status']}, {case.get('successful', '-')}/{case['runs']} ok, "
              f"p95 {times.get('p95')} p99 {times.get('p99')} max {times.get('max')} limit {case['limit_s']}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
