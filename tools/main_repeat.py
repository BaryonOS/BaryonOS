#!/usr/bin/env python3
"""Leave out tests on `main` that the merge queue just passed on the same commit.

ADR-CI-MAIN-REPEATS-20261223. `proof` answers for one workflow of a push to `main`;
the merge-group gate asks it, and any doubt runs every job. `round` restarts what was
left out on one commit of `main` (nightly, and before a release), waits, and writes a
failure to one issue.
"""

import argparse
import base64
import json
import os
import pathlib
import re
import sys
import time
from urllib import parse, request

from merge_hold_recheck import client, run_jobs

SHA = re.compile(r"[0-9a-f]{40}")
GATE_SUFFIX = " merge-group gate"
WINDOW = ".github/workflows/native-window-session.yml"
WORKFLOWS = pathlib.Path(__file__).resolve().parents[1] / ".github/workflows"
ROUND = "main-round.yml"
TITLE = "Full test round on main failed"
POLL_SECONDS = 60
ROUND_SECONDS = 300 * 60
MAX_COMMITS = 100


def commit_runs(get, repo, sha, event):
    """Every run of one commit and event; an incomplete listing raises."""
    runs, page = [], 1
    while True:
        answer = get(f"/repos/{repo}/actions/runs?head_sha={sha}&event={event}&per_page=100&page={page}")
        runs += answer["workflow_runs"]
        if len(answer["workflow_runs"]) < 100:
            break
        page += 1
    if len(runs) != answer["total_count"] or any(run["head_sha"] != sha or run["event"] != event for run in runs):
        raise ValueError(f"incomplete or unexpected {event} run listing")
    return runs


def window_checks(get, repo, sha):
    """Include every matrix leg from the catalogue of the commit under test."""
    import ci_impact

    if not SHA.fullmatch(sha):
        raise ValueError("invalid window commit")
    if sha == os.environ.get("GITHUB_SHA", sha):
        text = (WORKFLOWS.parent.parent / ci_impact.CATALOGUE_PATH).read_text(encoding="utf-8")
    else:
        # A manual release round can target an older commit than the checkout.
        data = get(f"/repos/{repo}/contents/{ci_impact.CATALOGUE_PATH}?ref={sha}")
        if data["encoding"] != "base64":
            raise ValueError("unexpected catalogue encoding")
        text = base64.b64decode("".join(data["content"].split()), validate=True).decode("utf-8")
    rows = ci_impact.executions(ci_impact.load_catalogue_text(text))
    return sorted(row["check_name"] for row in rows if row["workflow"]["path"] == WINDOW)


def tested_jobs(get, repo, run):
    """The conclusions of the jobs of a run's latest attempt, without the gate itself."""
    jobs, complete = run_jobs(get, repo, run["id"])
    if not complete:
        raise ValueError("incomplete job listing")
    results = [job["conclusion"] for job in jobs if not job["name"].endswith(GATE_SUFFIX)]
    if run["path"].split("@")[0] == WINDOW and run["conclusion"] == "success":
        if not results or not all(job["conclusion"] in ("success", "skipped") for job in jobs):
            raise ValueError(f"inconsistent window job results for run {run['id']}")
        # A skipped matrix can have a single unexpanded name. It is never proof.
        if "skipped" not in results:
            if (not all(job["conclusion"] == "success" for job in jobs)
                    or sorted(job["name"] for job in jobs) != window_checks(get, repo, run["head_sha"])):
                raise ValueError(f"incomplete window job set for run {run['id']}")
    return results


def proof(get, repo, sha, workflow):
    """The queue run that passed `workflow` on `sha`, or None.

    Its jobs start on the same conditions on both events (pinned in test_main_repeat.py), so a
    conditional job it skipped would be skipped on main too. Every window job is automatic
    on both events, so even one skipped window job leaves the proof incomplete.
    """
    runs = [run for run in commit_runs(get, repo, sha, "merge_group") if run["path"].split("@")[0] == workflow]
    if not runs:
        return None
    run = max(runs, key=lambda item: item["id"])
    if (run["status"], run["conclusion"]) != ("completed", "success"):
        return None
    jobs = tested_jobs(get, repo, run)
    if workflow == WINDOW and "skipped" in jobs:
        return None
    return run if "success" in jobs and set(jobs) <= {"success", "skipped"} else None


def gate(env, get=None):
    """'false' only with proof for a first attempt on main, and the reason."""
    if env["GITHUB_EVENT_NAME"] != "push" or env["GITHUB_REF"] != "refs/heads/main":
        return "true", "not a push to main, so every job runs"
    if env["GITHUB_RUN_ATTEMPT"] != "1":
        return "true", "this run was restarted, so every job runs"
    try:
        run = proof(get or client(env["GH_TOKEN"])[0], env["GITHUB_REPOSITORY"], env["GITHUB_SHA"], env["WORKFLOW"])
    except Exception as error:  # any doubt runs every job
        detail = json.dumps(f"{type(error).__name__}: {error}", ensure_ascii=True).replace("%", "%25")
        return "true", f"{detail}; every job runs"
    if run is None:
        return "true", "the merge queue has no complete pass of this workflow on this commit, so every job runs"
    return "false", f"merge queue run {run['id']} passed these jobs on this commit; the next full round repeats them"


def replaced(get, repo, run):
    """Was this run cancelled before it had a result, as a newer landing does to a waiting ci.yml run?"""
    return run["conclusion"] == "cancelled" and set(tested_jobs(get, repo, run)) <= {"cancelled", "skipped", "success"}

def left_out(get, repo, run):
    """Did a successful push omit work that the full round must run?"""
    if run["conclusion"] != "success":
        return False
    jobs = tested_jobs(get, repo, run)
    if run["path"].split("@")[0] == WINDOW:
        return "skipped" in jobs
    return bool(jobs) and set(jobs) == {"skipped"}


def gated_workflows(directory=WORKFLOWS):
    """The workflows that may leave jobs out on main: the gate job and a push trigger."""
    texts = {path.name: path.read_text(encoding="utf-8") for path in directory.glob("*.yml")}
    return {name for name, text in texts.items() if "\n  merge-group-gate:\n" in text and "\n  push:\n" in text}


def newest_commit(get, repo):
    """The newest main commit that is more than metadata; all gated workflows share that push filter."""
    name = min(gated_workflows())
    runs = get(f"/repos/{repo}/actions/workflows/{name}/runs?branch=main&event=push&per_page=1")["workflow_runs"]
    return runs[0]["head_sha"]


def full_round(get, post, repo, sha, expected, sleep=time.sleep, clock=time.monotonic):
    """Restart what was left out or replaced on `sha` and return the runs that did not pass.

    A round without a run of every `expected` workflow stops: it would pass without testing.
    """
    deadline = clock() + ROUND_SECONDS
    attempts = None  # run id -> attempt that must have finished; None until the restarts are sent
    sleep(POLL_SECONDS)  # GitHub creates the runs of a fresh landing one by one
    while True:
        try:
            runs = commit_runs(get, repo, sha, "push")
        except (OSError, ValueError):  # one bad answer must not end a round of hours
            if clock() >= deadline:
                raise
            sleep(POLL_SECONDS)
            continue
        missing = expected - {run["path"].split("@")[0].split("/")[-1] for run in runs}
        if missing:
            raise ValueError(f"no push run on main for {', '.join(sorted(missing))}; "
                             "choose a commit that changes more than metadata")
        waiting = [run for run in runs if run["status"] != "completed"
                   or run["run_attempt"] < (attempts or {}).get(run["id"], 1)]
        if not waiting and attempts is None:
            attempts = {}
            for run in runs:
                if left_out(get, repo, run) or replaced(get, repo, run):
                    post(f"/repos/{repo}/actions/runs/{run['id']}/rerun")
                    attempts[run["id"]] = run["run_attempt"] + 1
                    print(f"restarted {run['name']}: {run['html_url']}", flush=True)
            waiting = list(attempts)
        if not waiting:
            return [run for run in runs if run["conclusion"] != "success" or left_out(get, repo, run)]
        if clock() >= deadline:
            return [run for run in runs if run["status"] != "completed" or run["conclusion"] != "success"
                    or run["run_attempt"] < (attempts or {}).get(run["id"], 1)]
        sleep(POLL_SECONDS)


def landings(get, repo, sha):
    """The commits up to `sha` since the last round that passed started, newest first."""
    green = get(f"/repos/{repo}/actions/workflows/{ROUND}/runs?branch=main&status=success&per_page=1")["workflow_runs"]
    if not green:
        return None, get(f"/repos/{repo}/commits?sha={sha}&per_page={MAX_COMMITS}")
    since = green[0]["created_at"]
    return since, get(f"/repos/{repo}/commits?sha={sha}&since={since}&per_page={MAX_COMMITS}")


def report(sha, failed, since, commits, round_url, problem=None):
    """Commit subjects are quoted as code, so they can neither notify nor link."""
    lines = [f"The [full round]({round_url}) on {sha} did not pass.", "", "Not passed:", ""]
    if problem:
        lines.append(f"- the round itself stopped: `{problem.replace('`', chr(39))}`")
    lines += [f"- [{run['name']}]({run['html_url']}), attempt {run['run_attempt']}: "
              f"{run['conclusion'] or run['status']}" for run in failed]
    lines += ["", f"Landings since the last round that passed ({since}):" if since
              else "No earlier round passed. The latest landings:", ""]
    for item in commits:
        subject = item["commit"]["message"].split("\n")[0].replace("`", "'")[:120]
        lines.append(f"- {item['sha']} `{subject}`")
    if len(commits) == MAX_COMMITS:
        lines.append(f"- older landings are not listed (limit {MAX_COMMITS})")
    return "\n".join(lines)


def publish(get, repo, token, body):
    """Comment on the open report, or open one."""
    query = parse.urlencode({"state": "open", "creator": "github-actions[bot]", "per_page": 100})
    number = next((item["number"] for item in get(f"/repos/{repo}/issues?{query}") if item["title"] == TITLE), None)
    path, data = ((f"/issues/{number}/comments", {"body": body}) if number
                  else ("/issues", {"title": TITLE, "body": body, "labels": ["bug"]}))
    call = request.Request(f"https://api.github.com/repos/{repo}{path}", method="POST",
                           data=json.dumps(data).encode(),
                           headers={"Authorization": "Bearer " + token, "Accept": "application/vnd.github+json",
                                    "Content-Type": "application/json", "User-Agent": "baryon-main-round"})
    with request.urlopen(call, timeout=20) as response:
        return json.load(response)["html_url"]


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=("gate", "round"))
    command, env = parser.parse_args(argv).command, os.environ
    if command == "gate":
        run, reason = gate(env)
        print(f"::notice::merge-group gate: {reason}.")
        with open(env["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
            output.write(f"run={run}\n")
        return 0
    get, post = client(env["GH_TOKEN"])
    repo, sha = env["GITHUB_REPOSITORY"], env.get("ROUND_SHA")
    if sha and not SHA.fullmatch(sha):
        parser.error("ROUND_SHA must be a full commit SHA")
    failed, problem = [], None
    try:
        sha = sha or newest_commit(get, repo)
        print(f"full round on {sha}; API budget: {get('/rate_limit')['resources']['core']}", flush=True)
        failed = full_round(get, post, repo, sha, gated_workflows())
    except Exception as error:  # a round that breaks is reported, never silent
        problem = f"{type(error).__name__}: {error}"[:300]
    if not failed and not problem:
        print("every test passed on this commit")
        return 0
    try:
        since, commits = landings(get, repo, sha or "main")
    except Exception as error:  # the report matters more than its list
        since, commits = None, []
        problem = f"{problem or 'the list of landings is missing'}; {type(error).__name__}: {error}"[:300]
    body = report(sha or "the newest commit", failed, since, commits,
                  f"https://github.com/{repo}/actions/runs/{env['GITHUB_RUN_ID']}", problem)
    print(body)
    print("::error::full round failed, reported in " + publish(get, repo, env["GH_TOKEN"], body))
    return 1


if __name__ == "__main__":
    sys.exit(main())
