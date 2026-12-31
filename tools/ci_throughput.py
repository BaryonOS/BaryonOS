#!/usr/bin/env python3
"""Measure merge-queue throughput and compare TCG with KVM gate runs (read-only).

Issue #494 and the project owner's decision of 2026-12-10 on merge-queue speed:
every optimisation (TPM flake fix, KVM shadow, queue concurrency) is judged
against a baseline of merges per hour, CI job-minutes per merged pull request,
queue failures and runner wait. KVM may become the primary route of a gate only
after equivalence with TCG on identical commits is shown. This tool computes
both from the GitHub REST API; it never writes to GitHub and decides nothing.

    python3 -B tools/ci_throughput.py queue --since 2026-12-09T21:00Z --until 2026-12-10T12:00Z
    python3 -B tools/ci_throughput.py kvm --since 2026-12-03T00:00Z

`queue` reads merged pull requests (with their merge-queue timeline events) and
the `merge_group` workflow runs of the window, plus the jobs of at most
`--max-job-runs` of those runs (zero skips job requests). Queue residence includes
checks and waiting for predecessors. Only complete alternating entry/removal
histories contribute to residence and time outside the queue after first entry.
The last interval ends at merge, including any gap after the final removal.
`kvm` pairs the latest attempt of a TCG job and
of its KVM counterpart on the same head commit; only pairs where both
finished (success or failure) are compared. Both print a compact JSON report.

Limits: the runs endpoint returns at most 1,000 runs per query, which the report
states as `runs_capped`; job-minutes are wall-clock minutes of the jobs read, not
billed minutes; a pair proves equal verdicts only for the commits measured.
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
import math
import subprocess
import sys
from collections import Counter, defaultdict
from typing import Callable, Iterable

REPO = "BaryonOS/BaryonOS"
RUNS_CAP = 1000
FINISHED = ("success", "failure")

# TCG job name -> KVM job name. The first pair is CI's required KVM twin in the same
# run; the others come from the manual KVM pilot on the same main commit.
DEFAULT_PAIRS = (
    ("native-window-session (native-scale2)", "native-window-session-kvm (native-scale2)"),
    ("native-system", "kvm-pilot-system"),
    ("m6e-native-volume", "kvm-pilot-volume"),
)
DEFAULT_KVM_WORKFLOWS = (
    "native-window-session.yml",
    "native-system.yml",
    "volume-acceptance.yml",
    "kvm-pilot.yml",
)

# Workflows that contain a KVM job; their jobs are always read.
KVM_WORKFLOWS = ("native-window-session.yml", "kvm-pilot.yml")

Fetch = Callable[[str], object]


def parse_time(value: str | None) -> dt.datetime | None:
    if not value:
        return None
    return dt.datetime.fromisoformat(value.replace("Z", "+00:00"))


def percentile(values: Iterable[float], q: float) -> float | None:
    """Nearest-rank percentile; None for no values."""
    ordered = sorted(values)
    if not ordered:
        return None
    rank = min(len(ordered), max(1, math.ceil(q * len(ordered))))
    return round(ordered[rank - 1], 1)


def minutes(start: str | None, end: str | None) -> float | None:
    a, b = parse_time(start), parse_time(end)
    if a is None or b is None or b < a:
        return None
    return (b - a).total_seconds() / 60


def summary(values: list[float]) -> dict:
    return {"n": len(values), "p50": percentile(values, 0.5),
            "p90": percentile(values, 0.9), "p95": percentile(values, 0.95)}


def gh_fetch(path: str) -> object:
    output = subprocess.run(["gh", "api", path], check=True, capture_output=True, text=True).stdout
    return json.loads(output)


def fetch_runs(fetch: Fetch, query: str) -> tuple[list[dict], bool]:
    runs: list[dict] = []
    for page in range(1, RUNS_CAP // 100 + 1):
        batch = fetch(f"repos/{REPO}/actions/{query}&per_page=100&page={page}")["workflow_runs"]
        runs += batch
        if len(batch) < 100:
            return runs, False
    return runs, True


def fetch_jobs(fetch: Fetch, run_id: int, all_attempts: bool = False) -> list[dict]:
    """Jobs of one run; all_attempts also returns jobs of earlier (re-run) attempts."""
    jobs: list[dict] = []
    scope = "&filter=all" if all_attempts else ""
    for page in range(1, 11):
        batch = fetch(f"repos/{REPO}/actions/runs/{run_id}/jobs?per_page=100{scope}&page={page}")["jobs"]
        jobs += batch
        if len(batch) < 100:
            return jobs
    print(f"ci_throughput: warning: job list of run {run_id} stopped at its page limit "
          f"({len(jobs)} jobs); minutes for this run are a lower bound", file=sys.stderr)
    return jobs


PR_PAGES = 10


def queue_residence(events: list[dict], merged: str) -> tuple[float, float] | None:
    """Return minutes in and out of the queue since first entry, without inferring missing transitions."""
    inside = outside = 0.0
    previous = None
    queued = False
    for event in events:
        entering = event["event"] == "added_to_merge_queue"
        at = event.get("created_at")
        if entering == queued or minutes(at, merged) is None:
            return None
        if previous is not None:
            elapsed = minutes(previous, at)
            if elapsed is None:
                return None
            if queued:
                inside += elapsed
            else:
                outside += elapsed
        previous, queued = at, entering
    # GitHub can record the final removal before the actual merge.
    final = minutes(previous, merged)
    if final is None:
        return None
    return (inside + final, outside) if queued else (inside, outside + final)


def fetch_merged_prs(fetch: Fetch, since: dt.datetime, until: dt.datetime) -> tuple[list[dict], bool]:
    """Merged pull requests of the window with their merge-queue entry times, and whether
    the page limit stopped the listing before it reached `since`."""
    merged, capped = [], True
    for page in range(1, PR_PAGES + 1):
        batch = fetch(f"repos/{REPO}/pulls?state=closed&sort=updated&direction=desc&per_page=100&page={page}")
        for pr in batch:
            at = parse_time(pr.get("merged_at"))
            if at is not None and since <= at < until:
                merged.append(pr)
        if len(batch) < 100 or parse_time(batch[-1]["updated_at"]) < since:
            capped = False
            break
    for pr in merged:
        events = []
        for page in range(1, 11):
            batch = fetch(f"repos/{REPO}/issues/{pr['number']}/timeline?per_page=100&page={page}")
            events.extend(e for e in batch if e.get("event") in ("added_to_merge_queue", "removed_from_merge_queue"))
            if len(batch) < 100:
                break
        else:
            pr["timeline_capped"] = True
            continue
        pr["queue_entries"] = [e.get("created_at") for e in events if e["event"] == "added_to_merge_queue"]
        pr["residence"] = queue_residence(events, pr["merged_at"])
    return merged, capped


def queue_report(prs: list[dict], runs: list[dict], jobs: dict[int, list[dict]],
                 since: dt.datetime, until: dt.datetime, runs_capped: bool) -> dict:
    merged_at = [parse_time(pr["merged_at"]) for pr in prs]
    residence = [pr["residence"] for pr in prs if pr.get("residence") is not None]
    created = [minutes(pr.get("created_at"), pr["merged_at"]) for pr in prs]
    before_queue = [minutes(pr.get("created_at"), pr["queue_entries"][0]) for pr in prs
                    if pr.get("queue_entries") and minutes(pr["queue_entries"][0], pr["merged_at"]) is not None]

    def queue_time(index):
        times = (minutes(pr["queue_entries"][index], pr["merged_at"]) for pr in prs if pr.get("queue_entries"))
        return summary([value for value in times if value is not None])

    hours = max((until - since).total_seconds() / 3600, 1e-9)
    busy_hours = {at.replace(minute=0, second=0, microsecond=0) for at in merged_at}

    groups: dict[str, Counter] = defaultdict(Counter)
    for run in runs:
        groups[run["head_sha"]][run.get("conclusion") or "open"] += 1
    failed_groups = sum(1 for c in groups.values() if c["failure"])

    durations, waits = [], []
    for run_jobs in jobs.values():
        for job in run_jobs:
            # GitHub can populate started_at while a job is still queued.
            if job.get("status", "completed") not in ("in_progress", "completed") or job.get("conclusion") == "skipped":
                continue
            if job.get("conclusion") == "cancelled" and not job.get("runner_id"):
                continue
            spent = minutes(job.get("started_at"), job.get("completed_at"))
            if spent is not None:
                durations.append(spent)
            wait = minutes(job.get("created_at"), job.get("started_at"))
            if wait is not None:
                waits.append(wait)
    sampled = len(jobs)
    per_run = sum(durations) / sampled if sampled else None
    return {
        "window": {"since": since.isoformat(), "until": until.isoformat()},
        "merged_prs": len(prs),
        "merges_per_hour": round(len(prs) / hours, 2),
        "merges_per_busy_hour": round(len(prs) / len(busy_hours), 2) if busy_hours else None,
        "requeued_prs": sum(1 for pr in prs if len(pr.get("queue_entries", [])) > 1),
        "timelines_capped": sum(1 for pr in prs if pr.get("timeline_capped")),
        "created_to_merge_min": summary([value for value in created if value is not None]),
        "created_to_first_entry_min": summary([value for value in before_queue if value is not None]),
        "in_queue_min": summary([inside for inside, _ in residence]),
        "outside_queue_after_first_entry_min": summary([outside for _, outside in residence]),
        "first_entry_to_merge_min": queue_time(0),
        "last_entry_to_merge_min": queue_time(-1),
        "merge_group_runs": len(runs),
        "runs_capped": runs_capped,
        "merge_groups": len(groups),
        "merge_groups_with_failure": failed_groups,
        "job_runs_sampled": sampled,
        "merge_group_job_minutes_per_merged_pr": (
            round(per_run * len(runs) / len(prs), 1) if per_run is not None and prs else None),
        "runner_wait_min": summary(waits),
        "job_duration_min": summary(durations),
    }


def latest_jobs_by_commit(runs: list[dict], jobs: dict[int, list[dict]]) -> dict[tuple[str, str], dict]:
    """(head_sha, job name) -> the job of the newest run attempt."""
    chosen: dict[tuple[str, str], tuple[tuple, dict]] = {}
    for run in runs:
        order = (run.get("run_started_at") or "", run.get("run_attempt") or 1)
        for job in jobs.get(run["id"], []):
            key = (run["head_sha"], job["name"])
            if key not in chosen or order > chosen[key][0]:
                chosen[key] = (order, job)
    return {key: job for key, (_, job) in chosen.items()}


def kvm_report(runs: list[dict], jobs: dict[int, list[dict]], pairs: Iterable[tuple[str, str]]) -> dict:
    latest = latest_jobs_by_commit(runs, jobs)
    report = {}
    for tcg_name, kvm_name in pairs:
        outcomes: Counter = Counter()
        tcg_min, kvm_min, tcg_wait, kvm_wait, disagree = [], [], [], [], []
        for (sha, name), tcg in latest.items():
            if name != tcg_name or (sha, kvm_name) not in latest:
                continue
            kvm = latest[(sha, kvm_name)]
            if tcg.get("conclusion") not in FINISHED or kvm.get("conclusion") not in FINISHED:
                outcomes["unfinished_or_cancelled"] += 1
                continue
            outcomes[f"tcg_{tcg['conclusion']}/kvm_{kvm['conclusion']}"] += 1
            if tcg["conclusion"] != kvm["conclusion"]:
                disagree.append(sha)
            for job, spent, wait in ((tcg, tcg_min, tcg_wait), (kvm, kvm_min, kvm_wait)):
                value = minutes(job.get("started_at"), job.get("completed_at"))
                if value is not None:
                    spent.append(value)
                value = minutes(job.get("created_at"), job.get("started_at"))
                if value is not None:
                    wait.append(value)
        report[f"{tcg_name} vs {kvm_name}"] = {
            "outcomes": dict(sorted(outcomes.items())),
            "disagreeing_commits": sorted(disagree),
            "tcg_duration_min": summary(tcg_min),
            "kvm_duration_min": summary(kvm_min),
            "tcg_runner_wait_min": summary(tcg_wait),
            "kvm_runner_wait_min": summary(kvm_wait),
        }
    return report


def window_query(since: dt.datetime, until: dt.datetime) -> str:
    fmt = "%Y-%m-%dT%H:%M:%SZ"
    return f"created={since.strftime(fmt)}..{until.strftime(fmt)}"


def utc(value: str) -> dt.datetime:
    parsed = parse_time(value)
    if parsed is None or parsed.tzinfo is None:
        raise argparse.ArgumentTypeError("use an ISO 8601 time with Z or an offset")
    return parsed.astimezone(dt.timezone.utc)


def main(argv: list[str] | None = None, fetch: Fetch = gh_fetch) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    sub = parser.add_subparsers(dest="command", required=True)
    queue = sub.add_parser("queue", help="merge-queue throughput baseline")
    kvm = sub.add_parser("kvm", help="TCG versus KVM jobs on identical commits")
    for command in (queue, kvm):
        command.add_argument("--since", type=utc, required=True)
        command.add_argument("--until", type=utc, default=dt.datetime.now(dt.timezone.utc))
    queue.add_argument("--max-job-runs", type=int, default=200,
                       help="merge_group runs whose jobs are read for minutes and runner wait (0 skips jobs)")
    kvm.add_argument("--pair", action="append", metavar="TCG_JOB=KVM_JOB",
                     help="job names to compare; repeatable (default: window scale 2, system, volume)")
    kvm.add_argument("--workflow", action="append", metavar="FILE",
                     help="workflow files to read (default: the three gates and kvm-pilot.yml)")
    kvm.add_argument("--kvm-workflow", action="append", metavar="FILE",
                     help="workflow files that hold the KVM jobs; their jobs are always read "
                          "(default: every --workflow given, else native-window-session.yml "
                          "and kvm-pilot.yml)")
    args = parser.parse_args(argv)
    if args.until <= args.since:
        parser.error("--until must be later than --since")
    span = window_query(args.since, args.until)

    if args.command == "queue":
        if args.max_job_runs < 0:
            parser.error("--max-job-runs must be non-negative")
        runs, capped = fetch_runs(fetch, f"runs?event=merge_group&{span}")
        step = max(1, -(-len(runs) // max(args.max_job_runs, 1)))
        # Cost accounting counts every attempt, re-runs included.
        sampled = runs[::step] if args.max_job_runs else []
        jobs = {run["id"]: fetch_jobs(fetch, run["id"], all_attempts=True) for run in sampled}
        prs, prs_capped = fetch_merged_prs(fetch, args.since, args.until)
        report = queue_report(prs, runs, jobs, args.since, args.until, capped)
        report["prs_capped"] = prs_capped
    else:
        pairs = []
        for item in args.pair or []:
            tcg_name, sep, kvm_name = item.partition("=")
            if not sep or not tcg_name or not kvm_name:
                parser.error(f"--pair needs TCG_JOB=KVM_JOB: {item}")
            pairs.append((tcg_name, kvm_name))
        runs, capped, jobs = [], False, {}
        for workflow in args.workflow or DEFAULT_KVM_WORKFLOWS:
            batch, hit = fetch_runs(fetch, f"workflows/{workflow}/runs?status=completed&{span}")
            runs += batch
            capped = capped or hit
        # Jobs of the KVM-bearing workflows first; other runs only on a commit that has a KVM job.
        kvm_names = {kvm_name for _, kvm_name in (pairs or DEFAULT_PAIRS)}
        # An explicit --workflow list is read in full unless --kvm-workflow narrows it.
        kvm_workflows = args.kvm_workflow or args.workflow or KVM_WORKFLOWS
        kvm_paths = {f".github/workflows/{name}" for name in kvm_workflows}
        kvm_commits = set()
        for run in runs:
            if run.get("path") in kvm_paths:
                jobs[run["id"]] = fetch_jobs(fetch, run["id"])
                if any(job["name"] in kvm_names for job in jobs[run["id"]]):
                    kvm_commits.add(run["head_sha"])
        for run in runs:
            if run["id"] not in jobs and run["head_sha"] in kvm_commits:
                jobs[run["id"]] = fetch_jobs(fetch, run["id"])
        report_jobs = len(jobs)
        report = {"runs_read": len(runs), "runs_capped": capped, "job_lists_read": report_jobs,
                  "pairs": kvm_report(runs, jobs, pairs or DEFAULT_PAIRS)}
        unmatched = sorted(name for name, pair in report["pairs"].items() if not pair["outcomes"])
        if unmatched:
            report["unmatched_pairs"] = unmatched
            print("ci_throughput: warning: no commit carries both jobs of: " + "; ".join(unmatched)
                  + " (check the job names, --workflow and --kvm-workflow)", file=sys.stderr)
    json.dump(report, sys.stdout, indent=2, sort_keys=True)
    print()
    return 0


if __name__ == "__main__":
    sys.exit(main())
