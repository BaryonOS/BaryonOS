#!/usr/bin/env python3
"""Keep merge-hold bound to the latest gate attempts of its pull request head.

Issue #494, item B9. On `pull_request` merge-hold decides at once
(`policy.budgets.pull_request_wait_minutes = 0` in .github/ci-impact.toml) and
fails with "Pending" while gates still run, so it no longer holds a runner while
it waits. `.github/workflows/merge-hold-recheck.yml` runs this script from the
default branch whenever a catalogue workflow with a `pull_request` trigger
completes. It also runs when a watched gate re-run enters `in_progress`: GitHub
does not emit `workflow_run.requested` for re-runs, so that activity invalidates
an older passing or still-active merge-hold before the gate can finish. Every
gate workflow owns an automatic `core` or `rwa` job in the catalogue; the other listed
workflows are completion triggers only, because a run of those can still leave
merge-hold at Pending (docs/CI-CONTRACT.md lists the cases, such as a run that
changed while it was read or a job the base catalogue does not know).

For a completed `pull_request` run from this repository it re-runs the newest
merge-hold run of each listed pull request whose current head is still the run's
head. Simultaneous events can leave a higher-numbered required check cancelled
even after a later attempt of the lower run. Once gates close, retry that
untouched cancellation instead, unless passing evidence needs invalidation.
Older `success`, `neutral` or `skipped` evidence is invalidated immediately
after a watched gate re-run, even if another gate remains open. A blocking hold
is re-run only when no gate workflow is still open for that head
(each open one normally starts another re-check when it completes; open runs of
other workflows do not hold merge-hold, so the re-check does not wait for them).
In both cases:

- the trigger must establish the applicable conclusion and boundary, and
- the hold's latest attempt started before the triggering run finished (or at
  the same timestamp for stale passing evidence); a later attempt already saw that result.

A merge-hold run that is still open but started before the triggering run
finished may have read the gate state too early: the re-check reads the run
listing again, at most WAIT_POLLS times POLL_SECONDS apart, and then applies the
same rules. For an `in_progress` watched gate attempt greater than one, an older
active hold is cancelled and followed to an exact terminal state; a passing
race is re-run. Force-cancel is a bounded fallback. The pull request head is
read again just before every cancel, force-cancel and re-run request.

It never synthesizes or passes a check itself: the re-run merge-hold decides
again on the same head and push-time merge commit, with live run, job, label
and comment data, and fails closed as before. An unexpected identity, state or
API answer exits non-zero and is never accepted as safe.
"""

import argparse
import json
import os
import re
import sys
import time
import tomllib
from collections import Counter
from datetime import datetime, timedelta, timezone
from urllib import error, request
from urllib.parse import quote

API = "https://api.github.com"
GATE_WORKFLOW = ".github/workflows/merge-hold.yml"
CATALOGUE = ".github/ci-impact.toml"
SELECTABLE = ("core", "rwa")
SHA = re.compile(r"[0-9a-f]{40}")
MAX_PAGES = 50
# GitHub treats success, neutral and skipped as passing required checks. All
# three therefore need a whole-workflow re-run when their evidence is stale.
PASSING_CONCLUSIONS = {"success", "neutral", "skipped"}
BLOCKING_CONCLUSIONS = {
    "action_required", "cancelled", "failure", "stale", "startup_failure", "timed_out",
}
FAILED_RERUN = {"failure": "rerun-failed-jobs", "timed_out": "rerun-failed-jobs",
                "action_required": "rerun", "cancelled": "rerun", "stale": "rerun",
                "startup_failure": "rerun"}
RERUN = {**FAILED_RERUN, **dict.fromkeys(PASSING_CONCLUSIONS, "rerun")}
# A duplicate lifecycle event may race the same POST. Accept its conflict only
# after the exact run proves that another attempt exists.
RERUN_CONFIRM_POLLS = 6
RERUN_CONFIRM_SECONDS = 5
RERUN_POST_LIMIT = 2
CANCEL_CONFIRM_POLLS = 6
FORCE_CANCEL_CONFIRM_POLLS = 12
KNOWN_RUN_STATUS = {"queued", "in_progress", "completed", "waiting", "pending", "requested"}
ACTIVE_RUN_STATUS = KNOWN_RUN_STATUS - {"completed"}
# Wait for a merge-hold that may have reported too early: at most 2 minutes for all
# pull requests together, far below the job's 5-minute timeout (tests/test_ci_workflows.py).
WAIT_POLLS = 8
POLL_SECONDS = 15
READ_RETRY_DELAYS = (2, 5)
QUEUE_REF = re.compile(r"gh-readonly-queue/main/pr-([1-9][0-9]*)-[0-9a-f]{40}")
QUEUE_ACTIVE = {"queued", "in_progress"}
QUEUE_MAX_PAGES = 10  # GitHub caps filtered Actions listings at 1,000 results.
QUEUE_READ_LIMIT = 160
QUEUE_CANCEL_LIMIT = 20
# A status-filtered total_count can briefly count one run its own page omits.
QUEUE_LISTING_READS, QUEUE_REREAD_SECONDS = 3, 3
QUEUE_SECONDS = 120  # Leave room for an in-flight read/retry and checkout in the 5-minute job.
# Actions has no job priority: queued, never-started pull_request runs are deferred
# (cancelled) while a merge-group job waits for a runner, and re-run afterwards.
PRIORITY_WAIT = timedelta(minutes=5)
RESUME_AFTER = timedelta(minutes=30)  # anti-starvation: resume even while the queue waits
MARKER_PREFIX = "merge-queue-deferred-"  # actions/cache keys saved on main by the cleanup workflow
MARKER_KEY = re.compile(r"merge-queue-deferred-([1-9][0-9]{0,19}(?:-[1-9][0-9]{0,19}){0,19})")
MARKER_PAGES = 2
RESUMABLE_JOB_CONCLUSIONS = {"cancelled", "skipped", "success", "neutral"}


class QueueBudgetExhausted(Exception):
    """The read, time or mutation budget of one cleanup pass is spent."""


def gate_workflows(catalogue):
    """Paths of the workflows that own an automatic core or rwa job, merge-hold excluded.

    merge-hold-recheck.yml lists their names plus those of the other catalogue
    workflows with a pull_request trigger (tests/test_ci_workflows.py).
    """
    return {workflow["path"] for workflow in catalogue["workflow"]
            if workflow["path"] != GATE_WORKFLOW
            and any(job["class"] in SELECTABLE and job["activation"] == "automatic"
                    for job in workflow["job"])}


def client(token):
    """Return get(path) and post(path, method="POST"); retry only transient read failures.

    GET has at most three attempts. POST is sent once: rerun and cancellation
    requests have their own confirmation rules and must not be blindly repeated.
    The final failure, every 4xx answer and malformed JSON still raise.
    """
    def send(path, method):
        req = request.Request(API + path, method=method,
                              data=b"{}" if method == "POST" else None,
                              headers={"Authorization": "Bearer " + token,
                                       "Accept": "application/vnd.github+json",
                                       "Content-Type": "application/json",
                                       "X-GitHub-Api-Version": "2022-11-28",
                                       "User-Agent": "baryon-merge-hold-recheck"})
        delays = (*READ_RETRY_DELAYS, None) if method == "GET" else (None,)
        for delay in delays:
            try:
                with request.urlopen(req, timeout=20) as response:
                    body = response.read()
                # A re-run answers 201 with an empty body.
                return json.loads(body) if body.strip() else {}
            except error.HTTPError as exc:  # HTTPError is also an OSError.
                if not 500 <= exc.code < 600 or delay is None:
                    raise
                exc.close()
            except OSError:
                if delay is None:
                    raise
            time.sleep(delay)
    return (lambda path: send(path, "GET")), (lambda path, method="POST": send(path, method))


def when(text):
    """An API timestamp as a datetime; a missing one raises."""
    if not isinstance(text, str) or not text:
        raise ValueError("a run has no timestamp")
    return datetime.fromisoformat(text)


def run_order(run):
    """Newest first by the start of the latest attempt, then id, as merge_hold.run_order."""
    return (when(run.get("run_started_at") or run.get("created_at")), run["id"])


def head_runs(get, repo, sha):
    """Every pull_request workflow run of this head, read across all pages."""
    runs, page = {}, 1
    while True:
        answer = get(f"/repos/{repo}/actions/runs?head_sha={sha}&event=pull_request&per_page=100&page={page}")
        batch, total = answer["workflow_runs"], answer["total_count"]
        if not isinstance(batch, list) or not isinstance(total, int):
            raise TypeError("unexpected run listing")
        runs.update((run["id"], run) for run in batch)
        if len(batch) < 100:
            break
        page += 1
        if page > MAX_PAGES:
            raise ValueError("too many pages of runs")
    if len(runs) < total:
        raise ValueError(f"listed {len(runs)} of {total} runs; the listing changed while paging")
    return list(runs.values())


def newest_hold(runs, number):
    """The newest merge-hold run of one pull request, or None."""
    holds = [run for run in runs if run.get("path") == GATE_WORKFLOW
             and any(item.get("number") == number for item in run.get("pull_requests") or [])]
    return max(holds, key=run_order) if holds else None


def cancelled_sibling(runs, latest, number):
    """A later-numbered required check can remain cancelled despite a newer attempt."""
    created = latest.get("created_at")
    sequence = latest.get("run_number")
    if not created or type(sequence) is not int or sequence < 1 or latest.get("event") != "pull_request":
        return None
    first = when(created)
    higher = (run for run in runs if run.get("path") == GATE_WORKFLOW
              and run.get("event") == "pull_request" and run.get("head_sha") == latest["head_sha"]
              and (run.get("head_repository") or {}).get("full_name") == latest["head_repository"]["full_name"]
              and any(item.get("number") == number for item in run.get("pull_requests") or [])
              and type(run.get("run_number")) is int and run["run_number"] > sequence)
    last = max(higher, key=lambda run: run["run_number"], default=None)
    if not last or not last.get("created_at"):
        return None
    # GitHub records creation to the second. A consecutive pair can straddle
    # that boundary, with the lower run already retried after the higher one.
    adjacent = (last["run_number"] == sequence + 1 and latest.get("run_attempt", 0) > 1
                and when(last["created_at"]) - first == timedelta(seconds=1))
    if ((last["created_at"] == created or adjacent) and last["id"] > latest["id"]
            and last.get("status") == "completed" and last.get("conclusion") == "cancelled"
            and last.get("run_attempt") == 1):
        return last
    return None


def hold_state(run, repo, number, sha, expected_id=None):
    """Validate the identity and decision state of one exact merge-hold run."""
    run_id = run.get("id")
    if (type(run_id) is not int or run_id < 1
            or (expected_id is not None and run_id != expected_id)):
        raise ValueError("the merge-hold run has a malformed or unexpected id")
    if (run.get("path") != GATE_WORKFLOW or run.get("head_sha") != sha
            or (run.get("head_repository") or {}).get("full_name") != repo
            or not any(type(item) is dict and item.get("number") == number
                       for item in run.get("pull_requests") or [])):
        raise ValueError("the merge-hold run is not bound to this pull request head")
    attempt, status = run.get("run_attempt"), run.get("status")
    if type(attempt) is not int or attempt < 1:
        raise ValueError("the merge-hold run has a malformed attempt number")
    if status not in KNOWN_RUN_STATUS:
        raise ValueError("the merge-hold run has an unexpected status")
    started = when(run.get("run_started_at"))
    conclusion = run.get("conclusion")
    if status == "completed":
        if conclusion not in PASSING_CONCLUSIONS | BLOCKING_CONCLUSIONS:
            raise ValueError("the merge-hold run has an unexpected conclusion")
    elif conclusion is not None:
        raise ValueError("the active merge-hold run already has a conclusion")
    return attempt, status, started, conclusion


def rerun(get, post, repo, run, boundary, number, sha, sleep=time.sleep):
    """Re-run one hold; a racing attempt must start after the gate boundary."""
    candidate = run
    for request_number in range(RERUN_POST_LIMIT):
        previous, status, _, conclusion = hold_state(candidate, repo, number, sha)
        if status != "completed":
            raise ValueError("an active merge-hold run cannot be re-run")
        endpoint = RERUN[conclusion]
        head = get(f"/repos/{repo}/pulls/{number}")["head"]["sha"]
        if head != sha:
            return (f"its head moved to {head} before the re-run; "
                    "the runs of that head decide.")
        try:
            post(f"/repos/{repo}/actions/runs/{candidate['id']}/{endpoint}")
        except error.HTTPError as exc:
            with exc:
                body = exc.read().decode("utf-8", "replace").lower()
            racing = exc.code == 409 or (exc.code == 403 and "already running" in body)
            if not racing:
                raise
            replacement = None
            for poll in range(RERUN_CONFIRM_POLLS):
                current = get(f"/repos/{repo}/actions/runs/{candidate['id']}")
                attempt, current_status, started, _ = hold_state(
                    current, repo, number, sha, candidate["id"])
                if attempt > previous:
                    if started > boundary:
                        return (f"merge-hold run {candidate['id']} already has attempt "
                                f"{attempt} after the gate boundary")
                    if current_status == "completed":
                        replacement = current
                        break
                if poll + 1 < RERUN_CONFIRM_POLLS:
                    sleep(RERUN_CONFIRM_SECONDS)
            if replacement is None:
                raise
            if request_number + 1 >= RERUN_POST_LIMIT:
                raise
            candidate = replacement
            continue
        return (f"re-ran merge-hold run {candidate['id']} "
                f"({candidate['conclusion']}, {endpoint})")
    raise RuntimeError("unreachable rerun loop")


def cancel_stale_hold(get, post, repo, run, boundary, number, sha, sleep=time.sleep):
    """Cancel an older active hold; only an exact terminal state is evidence."""
    previous, status, started, _ = hold_state(run, repo, number, sha)
    if status not in ACTIVE_RUN_STATUS:
        raise ValueError("only an active merge-hold run can be cancelled")
    starts = {previous: started}
    head = get(f"/repos/{repo}/pulls/{number}")["head"]["sha"]
    if head != sha:
        return (f"its head moved to {head} before the cancellation; "
                "the runs of that head decide.")
    try:
        post(f"/repos/{repo}/actions/runs/{run['id']}/cancel")
    except error.HTTPError as exc:
        # A completion can win this race. A conflict is never proof by itself;
        # the exact-run reads below must establish a non-green or newer state.
        with exc:
            exc.read()
        if exc.code != 409:
            raise

    def confirmed(current, phase):
        attempt, current_status, current_started, conclusion = hold_state(
            current, repo, number, sha, run["id"])
        if attempt < previous:
            raise ValueError("the cancelled merge-hold run moved to an older attempt")
        known_start = starts.setdefault(attempt, current_started)
        if current_started != known_start:
            raise ValueError("the merge-hold attempt changed its start timestamp")
        if attempt > previous and current_started > boundary:
            return (f"merge-hold run {run['id']} already has attempt {attempt} "
                    "after the gate boundary")
        if current_status != "completed":
            return None
        if conclusion in PASSING_CONCLUSIONS:
            return rerun(get, post, repo, current, boundary, number, sha, sleep)
        return (f"merge-hold run {run['id']} ended {conclusion} after {phase}; "
                "no passing verdict remains")

    for poll in range(CANCEL_CONFIRM_POLLS):
        current = get(f"/repos/{repo}/actions/runs/{run['id']}")
        if result := confirmed(current, "cancellation"):
            return result
        if poll + 1 < CANCEL_CONFIRM_POLLS:
            sleep(RERUN_CONFIRM_SECONDS)

    head = get(f"/repos/{repo}/pulls/{number}")["head"]["sha"]
    if head != sha:
        return (f"its head moved to {head} before force-cancellation; "
                "the runs of that head decide.")
    try:
        post(f"/repos/{repo}/actions/runs/{run['id']}/force-cancel")
    except error.HTTPError as exc:
        with exc:
            exc.read()
        if exc.code != 409:
            raise
    for poll in range(FORCE_CANCEL_CONFIRM_POLLS):
        current = get(f"/repos/{repo}/actions/runs/{run['id']}")
        if result := confirmed(current, "force-cancellation"):
            return result
        if poll + 1 < FORCE_CANCEL_CONFIRM_POLLS:
            sleep(RERUN_CONFIRM_SECONDS)
    raise TimeoutError("the force-cancelled merge-hold run did not reach a verifiable state")


def stale_passing(run, trigger, watched, not_after):
    """Whether passing evidence is no newer than this gate re-run boundary."""
    return (trigger["run_attempt"] > 1
            and trigger["path"] in watched
            and run.get("status") == "completed"
            and run.get("conclusion") in PASSING_CONCLUSIONS
            and run_order(run)[0] <= not_after)


def open_gates(runs, trigger, watched, repo):
    """Gate runs of this head, other than the triggering attempt, that have not completed."""
    # The listing may still show the finished triggering attempt as open; a re-run keeps the
    # run id with a new attempt, which must still count. Workflow names come from the pull
    # request branch: JSON-escape them so no log line starts with a workflow command.
    finished = (trigger["id"], trigger.get("run_attempt"))
    return sorted(f"{json.dumps(run.get('name'))} (run {run['id']}, {run.get('status')})" for run in runs
                  if run.get("path") in watched and (run["id"], run.get("run_attempt")) != finished
                  and (run.get("head_repository") or {}).get("full_name") == repo
                  and run.get("status") != "completed")


def recheck(event, repo, watched, get, post, sleep=time.sleep):
    """Re-run stale merge-hold runs for one watched activity; return report lines."""
    trigger = event["workflow_run"]
    if (trigger.get("event") != "pull_request"
            or (trigger.get("repository") or {}).get("full_name") != repo
            or (trigger.get("head_repository") or {}).get("full_name") != repo):
        return ["Not a pull_request run from this repository; nothing to re-check."]
    action = event.get("action")
    if action not in {"completed", "in_progress"}:
        raise ValueError(f"unexpected workflow_run activity {action!r}")
    attempt, path = trigger.get("run_attempt"), trigger.get("path")
    if type(attempt) is not int or attempt < 1:
        raise ValueError("the triggering run has a malformed attempt number")
    if not isinstance(path, str) or not path:
        raise ValueError("the triggering run has no workflow path")
    if not watched:
        raise ValueError("the catalogue names no gate workflow")
    if action == "in_progress" and (attempt == 1 or path not in watched):
        return ["Not a watched gate re-run attempt; nothing to re-check."]
    sha = trigger["head_sha"]
    if not isinstance(sha, str) or not SHA.fullmatch(sha):
        raise ValueError("the triggering run has a missing or malformed head SHA")
    trigger_started = when(trigger["run_started_at"])
    finished = when(trigger["updated_at"]) if action == "completed" else None
    numbers = [pull.get("number") for pull in trigger.get("pull_requests") or []]
    if not all(type(number) is int and number > 0 for number in numbers):
        raise ValueError("the triggering run lists a malformed pull request number")
    # Workflow names come from the pull request branch: JSON-escape them so no line of the
    # log starts with a workflow command or carries a control character.
    activity = "finished" if action == "completed" else f"started attempt {attempt}"
    lines = [f"Run {trigger['id']} ({json.dumps(trigger.get('name'))}) {activity} for {sha}."]
    current = []
    for number in numbers:
        head = get(f"/repos/{repo}/pulls/{number}")["head"]["sha"]
        if head == sha:
            current.append(number)
        else:
            lines.append(f"#{number}: its head moved to {head}; the runs of that head decide.")
    if not current:
        return lines + ["No listed pull request is still at this head; nothing to re-check."]
    runs = head_runs(get, repo, sha)
    if action == "in_progress":
        for number in current:
            newest = newest_hold(runs, number)
            if not newest:
                lines.append(f"#{number}: no merge-hold run yet; it decides when it runs.")
                continue
            where = f"#{number}: merge-hold run {newest['id']} attempt {newest.get('run_attempt')}"
            _, status, _, conclusion = hold_state(newest, repo, number, sha)
            if status in ACTIVE_RUN_STATUS:
                if run_order(newest)[0] <= trigger_started:
                    lines.append(f"#{number}: "
                                 + cancel_stale_hold(get, post, repo, newest, trigger_started,
                                                     number, sha, sleep))
                else:
                    lines.append(f"{where} is {status} and started after this gate re-run "
                                 "started; it decides itself.")
                continue
            if not stale_passing(newest, trigger, watched, trigger_started):
                if (conclusion in PASSING_CONCLUSIONS
                        and run_order(newest)[0] > trigger_started):
                    lines.append(f"{where} started after this gate re-run started; "
                                 "its verdict already covers it.")
                else:
                    lines.append(f"{where} is not older passing evidence; nothing to re-run.")
                continue
            lines.append(f"#{number}: "
                         + rerun(get, post, repo, newest, trigger_started,
                                 number, sha, sleep))
        return lines
    # The triggering run has finished even if the listing still lags behind.
    still_open = open_gates(runs, trigger, watched, repo)
    if still_open and not (attempt > 1 and path in watched):
        return lines + ["Gate runs still open; their completion re-checks again: " + ", ".join(still_open)]
    polls = WAIT_POLLS  # one budget for all listed pull requests
    for number in current:
        newest = newest_hold(runs, number)
        # An open merge-hold that started before this run finished may have reported Pending
        # just before it: wait for its verdict, then apply the rules below to the fresh listing.
        while (newest and newest.get("status") != "completed"
               and run_order(newest)[0] < finished and polls):
            sleep(POLL_SECONDS)
            polls -= 1
            runs = head_runs(get, repo, sha)
            newest = newest_hold(runs, number)
        if not newest:
            lines.append(f"#{number}: no merge-hold run yet; it decides when it runs.")
            continue
        where = f"#{number}: merge-hold run {newest['id']} attempt {newest.get('run_attempt')}"
        _, _, _, conclusion = hold_state(newest, repo, number, sha)
        stale = stale_passing(newest, trigger, watched, finished)
        if newest.get("status") != "completed" and run_order(newest)[0] >= finished:
            lines.append(f"{where} is {newest.get('status')} and started after this run finished; "
                         "it decides itself.")
            continue
        elif newest.get("status") != "completed":
            lines.append(f"{where} is still {newest.get('status')} after a wait of up to "
                         f"{WAIT_POLLS * POLL_SECONDS} seconds; it decides itself. If it ends "
                         "with only Pending lines, re-run it once the gates have finished "
                         f"(gh run rerun {newest['id']} --failed).")
            continue
        if (not stale and (conclusion in PASSING_CONCLUSIONS or run_order(newest)[0] < finished)
                and (sibling := cancelled_sibling(runs, newest, number))
                and run_order(sibling)[0] < finished
                and not open_gates(runs, trigger, watched, repo)):
            lines.append(f"#{number}: " + rerun(get, post, repo, sibling, finished, number, sha, sleep))
            continue
        if not stale and conclusion not in FAILED_RERUN:
            if (attempt > 1 and path in watched
                    and conclusion in PASSING_CONCLUSIONS
                    and run_order(newest)[0] > finished):
                lines.append(f"{where} started after this gate re-run finished; "
                             "its verdict already covers it.")
            else:
                lines.append(f"{where} concluded {conclusion}; nothing to re-run.")
            continue
        if not stale and run_order(newest)[0] >= finished:
            lines.append(f"{where} started after this run finished; its verdict already covers it.")
            continue
        if not stale and (reopened := open_gates(runs, trigger, watched, repo)):
            # A gate can start a new attempt during the wait; its completion re-checks again.
            lines.append(f"#{number}: gate runs open again after the wait; their completion "
                         "re-checks again: " + ", ".join(reopened))
            continue
        lines.append(f"#{number}: "
                     + rerun(get, post, repo, newest, finished, number, sha, sleep))
    return lines


def queue_identity(run, repo):
    """Return the identity of a same-repository main merge-group run, or None."""
    branch = run.get("head_branch")
    match = QUEUE_REF.fullmatch(branch) if isinstance(branch, str) else None
    if (run.get("event") != "merge_group" or not match
            or run.get("repository", {}).get("full_name") != repo
            or run.get("head_repository", {}).get("full_name") != repo):
        return None
    if (type(run.get("id")) is not int or run["id"] < 1
            or type(run.get("run_attempt")) is not int or run["run_attempt"] < 1
            or not isinstance(run.get("head_sha"), str)
            or not SHA.fullmatch(run["head_sha"])):
        raise ValueError("a queue run has a malformed identity")
    when(run.get("created_at"))
    return (branch, run["head_sha"], int(match[1]))


def listed_runs(get, repo, query, gaps=None):
    """One validated run listing. Still short after re-reads: note it in `gaps`, or raise without one."""
    for attempt in range(QUEUE_LISTING_READS):
        runs, total = one_listing(get, repo, query)
        if len(runs) >= total:
            return runs
        if attempt + 1 < QUEUE_LISTING_READS:
            time.sleep(QUEUE_REREAD_SECONDS)
    if gaps is None:
        raise ValueError("run listing changed or was truncated while paging")
    gaps.append(query)
    return runs


def one_listing(get, repo, query):
    runs, total = {}, 0
    for page in range(1, QUEUE_MAX_PAGES + 1):
        answer = get(f"/repos/{repo}/actions/runs?{query}&per_page=100&page={page}")
        batch, count = answer["workflow_runs"], answer["total_count"]
        if (not isinstance(batch, list) or type(count) is not int or count < 0
                or count > QUEUE_MAX_PAGES * 100 or len(batch) > 100):
            raise ValueError("unexpected or truncated run listing")
        total = max(total, count)
        for run in batch:
            if type(run.get("id")) is not int or run["id"] < 1:
                raise ValueError("a listed run has a malformed id")
            runs[run["id"]] = run
        if len(batch) < 100:
            break
    return runs, total


def active_queue_runs(get, repo, gaps=None):
    """Snapshot both active listings before any cancellation; `gaps` as in listed_runs."""
    result = {}
    for status in sorted(QUEUE_ACTIVE):
        result.update(listed_runs(get, repo, f"event=merge_group&status={status}", gaps))
    # Validate the whole snapshot before mutating; foreign events/refs are never candidates.
    return [run for run in result.values()
            if queue_identity(run, repo) and run.get("status") in QUEUE_ACTIVE]


def queue_ref_sha(get, repo, branch):
    """Only an actual 404 means absent. Every other API/identity failure raises."""
    try:
        value = get(f"/repos/{repo}/git/ref/heads/{quote(branch, safe='/')}")
    except error.HTTPError as exc:
        if exc.code != 404:
            raise
        exc.close()
        return None
    obj = value.get("object", {})
    if (value.get("ref") != "refs/heads/" + branch or obj.get("type") != "commit"
            or not isinstance(obj.get("sha"), str) or not SHA.fullmatch(obj["sha"])):
        raise ValueError("a queue ref has an unexpected identity")
    return obj["sha"]


def queue_pull_open(get, repo, number):
    pull = get(f"/repos/{repo}/pulls/{number}")
    if (pull.get("number") != number or pull.get("state") not in {"open", "closed"}
            or pull.get("base", {}).get("ref") != "main"
            or pull.get("base", {}).get("repo", {}).get("full_name") != repo):
        raise ValueError("a queue pull request has an unexpected identity")
    return pull["state"] == "open"


def replacement_queue_run(get, repo, old, identity):
    """One current replacement ref and a newer CI run must witness supersession."""
    branch, sha, number = identity
    values = get(f"/repos/{repo}/git/matching-refs/heads/gh-readonly-queue/main/pr-{number}-")
    if not isinstance(values, list):
        raise ValueError("unexpected matching-ref response")
    replacements = []
    for value in values:
        ref = value.get("ref", "")
        name = ref.removeprefix("refs/heads/")
        match = QUEUE_REF.fullmatch(name)
        obj = value.get("object", {})
        if (not ref.startswith("refs/heads/") or not match or int(match[1]) != number
                or obj.get("type") != "commit" or not isinstance(obj.get("sha"), str)
                or not SHA.fullmatch(obj["sha"])):
            raise ValueError("an unexpected ref was returned for a queue entry")
        if name != branch and obj["sha"] != sha:
            replacements.append((name, obj["sha"]))
    if len(replacements) != 1:
        return None
    name, replacement_sha = replacements[0]
    if queue_ref_sha(get, repo, name) != replacement_sha:
        return None
    answer = get(f"/repos/{repo}/actions/workflows/ci.yml/runs?branch={quote(name, safe='')}"
                 "&event=merge_group&per_page=100&page=1")
    runs = answer["workflow_runs"]
    if not isinstance(runs, list):
        raise ValueError("unexpected replacement CI listing")
    # One positive witness is sufficient; absence in the newest page skips cleanup.
    for run in runs:
        if (queue_identity(run, repo) == (name, replacement_sha, number)
                and run.get("path") == ".github/workflows/ci.yml"
                and when(run["created_at"]) > when(old["created_at"])):
            return (name, replacement_sha)
    return None


def run_jobs(get, repo, run_id):
    """The jobs of one run's latest attempt and whether the first page lists all of them."""
    answer = get(f"/repos/{repo}/actions/runs/{run_id}/jobs?per_page=100&page=1")
    jobs, total = answer["jobs"], answer["total_count"]
    if (not isinstance(jobs, list) or type(total) is not int or len(jobs) > total
            or not all(isinstance(job, dict) for job in jobs)):
        raise ValueError("unexpected job listing")
    return jobs, len(jobs) == total


def never_started(job):
    """No runner was ever assigned and no step ran."""
    return not job.get("runner_id") and not job.get("runner_name") and not job.get("steps")


def queue_wait(get, repo, runs, now):
    """Longest wait of a queued, never-started merge-group job; stops above the threshold."""
    longest = timedelta(0)
    for run in sorted(runs, key=lambda run: (when(run["created_at"]), run["id"])):
        if now - when(run["created_at"]) <= PRIORITY_WAIT:
            break  # oldest first: no later run can hold a job that waited longer
        for job in run_jobs(get, repo, run["id"])[0]:
            if job.get("status") == "queued" and never_started(job):
                longest = max(longest, now - when(job.get("created_at")))
        if longest > PRIORITY_WAIT:
            break
    return longest


def pull_run_identity(run, repo):
    """(path, head SHA, pull numbers) of a same-repository first-attempt pull_request run."""
    pulls = run.get("pull_requests") or []
    numbers = tuple(pull.get("number") if isinstance(pull, dict) else None for pull in pulls)
    if (run.get("event") != "pull_request" or run.get("run_attempt") != 1
            or (run.get("repository") or {}).get("full_name") != repo
            or (run.get("head_repository") or {}).get("full_name") != repo
            or not numbers or not all(type(number) is int and number > 0 for number in numbers)
            or not isinstance(run.get("path"), str) or not run["path"]
            or not isinstance(run.get("head_sha"), str) or not SHA.fullmatch(run["head_sha"])):
        return None
    return run["path"], run["head_sha"], numbers


def deferral_markers(get, repo):
    """The deferral records the cleanup workflow saved on main, oldest first.

    GitHub keeps no cancel reason, so only these records make a cancelled run resumable:
    a run cancelled by hand or by a superseding push is never re-run. Keys hold run ids only.
    """
    markers, total = [], 0
    for page in range(1, MARKER_PAGES + 1):
        answer = get(f"/repos/{repo}/actions/caches?key={MARKER_PREFIX}&ref=refs%2Fheads%2Fmain"
                     f"&sort=created_at&direction=desc&per_page=100&page={page}")
        batch, total = answer["actions_caches"], answer["total_count"]
        if not isinstance(batch, list) or type(total) is not int or len(batch) > 100:
            raise ValueError("unexpected cache listing")
        for entry in batch:
            match = MARKER_KEY.fullmatch(str(entry.get("key")))
            if match and entry.get("ref") == "refs/heads/main" and type(entry.get("id")) is int:
                markers.append((when(entry.get("created_at")), entry["id"],
                                [int(run_id) for run_id in match[1].split("-")]))
        if len(batch) < 100:
            break
    return sorted(markers), total


def prioritise_pull_runs(get, post, repo, queue_runs, now, apply, limit, stats, lines,
                         resume_only=False, record=None, gaps=()):
    """Defer not-yet-started pull_request runs while merge-group jobs wait; resume them later.

    Stateless apart from the deferral records: every decision is re-read from GitHub. Resume
    runs first, so the anti-starvation bound outranks new deferrals. `queue_runs()` is called
    only when needed; `limit` is what is left of the shared mutation budget (cancellations
    and re-runs; planned dry-run mutations count too). `record(run_id)` is called after each
    applied deferral. A cancelled run is never treated as passing: it is re-run, never green.
    """
    markers, total = deferral_markers(get, repo)
    if total > len(markers) and total > 100 * MARKER_PAGES:
        lines.append(f"::warning::{total} deferral records exist; this pass reads the newest "
                     f"{100 * MARKER_PAGES}, older ones wait for a later pass.")
    if resume_only and not markers:
        return
    candidates = queue_runs()
    if gaps:
        # A partial listing can prove pressure, never spare capacity. Check the
        # exact live ref before counting waits. Missing rows cannot justify an
        # early restart; the age limit still applies to recorded deferrals.
        lines.append("The run listing stayed incomplete. Only verified waits and overdue resumes count.")
        waiting = False  # process overdue records before any extra ref reads
    else:
        stats["wait"] = queue_wait(get, repo, candidates, now)
        waiting = stats["wait"] > PRIORITY_WAIT
    pulls, heads, resumed = {}, {}, set()

    def at_head(number, sha, fresh=False):
        if fresh or number not in pulls:
            pull = get(f"/repos/{repo}/pulls/{number}")
            if (pull.get("number") != number or pull.get("state") not in {"open", "closed"}
                    or (pull.get("base") or {}).get("repo", {}).get("full_name") != repo
                    or not isinstance((pull.get("head") or {}).get("sha"), str)):
                raise ValueError("a pull request has an unexpected identity")
            pulls[number] = (pull["state"], pull["head"]["sha"])
        return pulls[number] == ("open", sha)

    def mutate(endpoint, kind, where):
        if stats["deferred"] + stats["resumed"] >= limit:
            raise QueueBudgetExhausted
        stats[kind] += 1
        verb = "cancellation (defer)" if kind == "deferred" else "re-run (resume)"
        if not apply:
            lines.append(f"{where}: would request {verb} (dry run).")
            return
        post(endpoint)  # never retry a mutating POST
        lines.append(f"{where}: {verb} requested.")

    def settled(reason):
        stats["skipped"][reason] += 1
        return True

    def resume(run_id):
        """True once a recorded deferral needs no further pass."""
        run_path = f"/repos/{repo}/actions/runs/{run_id}"
        try:
            run = get(run_path)
        except error.HTTPError as exc:
            if exc.code != 404:
                raise
            exc.close()
            return settled("deferred run deleted")
        identity = pull_run_identity(run, repo)
        if run.get("id") == run_id and identity is not None and run.get("status") in ACTIVE_RUN_STATUS:
            # A job that started just before the cancel can take minutes to stop: keep the record.
            stats["skipped"]["cancellation not finished"] += 1
            return False
        if (run.get("id") != run_id or identity is None
                or (run.get("status"), run.get("conclusion")) != ("completed", "cancelled")):
            return settled("deferred run re-run or no longer cancelled")
        path, sha, numbers = identity
        if not any(at_head(number, sha) for number in numbers):
            return settled("deferred run superseded or pull request closed")
        age = now - when(run["updated_at"])
        stats["max_age"] = max(stats["max_age"], age)
        if (waiting or gaps) and age <= RESUME_AFTER:
            stats["skipped"]["held while merge-group jobs wait" if waiting else "queue listing incomplete"] += 1
            return False
        if (path, sha) in resumed:
            return settled("workflow already resumed for this head")
        jobs, complete = run_jobs(get, repo, run_id)
        # A job can start between the defer check and the cancel POST (the API has no
        # precondition); that is still this automation's cancellation and is resumed. A job
        # that failed before the cancellation took effect is a real result: never retried.
        if not complete or not jobs or any(job.get("conclusion") not in RESUMABLE_JOB_CONCLUSIONS
                                           for job in jobs):
            return settled("deferred run has a failed or unlisted job")
        if sha not in heads:
            heads[sha] = head_runs(get, repo, sha)
        # Any other non-cancelled run of this workflow for the head (including a failure)
        # already decides; never add a second run for the same workflow and head.
        if any(other.get("path") == path and other.get("id") != run_id
               and (other.get("status"), other.get("conclusion")) != ("completed", "cancelled")
               for other in heads[sha]):
            return settled("another run of the workflow decides this head")
        if stats["deferred"] + stats["resumed"] >= limit:
            raise QueueBudgetExhausted
        fresh = get(run_path)
        if (fresh.get("id") != run_id or pull_run_identity(fresh, repo) != identity
                or fresh.get("status") != "completed" or fresh.get("conclusion") != "cancelled"
                or fresh.get("updated_at") != run["updated_at"]
                or not any(at_head(number, sha, fresh=True) for number in numbers)):
            stats["skipped"]["changed before resume"] += 1
            return False
        mutate(run_path + "/rerun", "resumed",
               f"#{numbers[0]}: run {run_id} ({json.dumps(run.get('name'))})")
        resumed.add((path, sha))
        return True

    for _, cache_id, run_ids in markers:
        done = [resume(run_id) for run_id in run_ids]  # every id: one held run blocks no other
        if all(done) and apply:
            # Housekeeping of this automation's own record, not a run mutation.
            post(f"/repos/{repo}/actions/caches/{cache_id}", "DELETE")

    if resume_only:
        return
    if gaps:
        live = {}

        def confirmed(run):
            branch, sha, _ = queue_identity(run, repo)
            if branch not in live:
                live[branch] = queue_ref_sha(get, repo, branch)
            return live[branch] == sha

        candidates = [run for run in candidates if confirmed(run)]
        wait = queue_wait(get, repo, candidates, now)
        stats["wait"] = wait
        waiting = wait > PRIORITY_WAIT
    if not waiting:
        return
    queued = listed_runs(get, repo, "event=pull_request&status=queued")
    for run in sorted(queued.values(), key=lambda run: (when(run["created_at"]), run["id"])):
        identity = pull_run_identity(run, repo)
        if identity is None or run.get("status") != "queued":
            stats["skipped"]["not a queued first-attempt same-repository pull_request run"] += 1
            continue
        path, sha, numbers = identity
        # These small decisions release other runs. Deferral would trigger
        # additional merge-hold re-checks instead of freeing a build slot.
        if path in {".github/workflows/pr-metadata.yml", ".github/workflows/merge-hold.yml"}:
            stats["skipped"]["PR decision"] += 1
            continue
        if stats["deferred"] + stats["resumed"] >= limit:
            raise QueueBudgetExhausted
        # Recheck everything immediately before the cancellation.
        run_path = f"/repos/{repo}/actions/runs/{run['id']}"
        fresh = get(run_path)
        if (fresh.get("id") != run["id"] or pull_run_identity(fresh, repo) != identity
                or fresh.get("status") != "queued"):
            stats["skipped"]["changed or started before defer"] += 1
            continue
        jobs, complete = run_jobs(get, repo, run["id"])
        if not complete or not jobs or not all(
                job.get("status") == "queued" and never_started(job) for job in jobs):
            stats["skipped"]["a job has started"] += 1
            continue
        if not all(at_head(number, sha, fresh=True) for number in numbers):
            stats["skipped"]["head moved or pull request closed"] += 1
            continue
        try:
            mutate(run_path + "/cancel", "deferred",
                   f"#{numbers[0]}: run {run['id']} ({json.dumps(run.get('name'))})")
        except OSError as exc:  # HTTPError included
            # A timeout, reset or 5xx may hide an applied cancellation: record it anyway (a
            # record of a run that was not cancelled settles once it ends). A 4xx was refused.
            if apply and record and not (isinstance(exc, error.HTTPError) and exc.code < 500):
                record(run["id"])
            raise
        if apply and record:
            record(run["id"])


def restart_unrecorded(repo, run_ids, get, post, sleep=time.sleep):
    """Restart deferred runs that no saved record names: nothing else would resume them."""
    for attempt in range(QUEUE_LISTING_READS):  # a record saved a moment ago may be listed late
        saved = {run_id for _, _, ids in deferral_markers(get, repo)[0] for run_id in ids}
        missing = [run_id for run_id in run_ids if run_id not in saved]
        if not missing:
            return
        if attempt + 1 < QUEUE_LISTING_READS:
            sleep(QUEUE_REREAD_SECONDS)
    paths = {run_id: f"/repos/{repo}/actions/runs/{run_id}" for run_id in missing}
    runs = {run_id: get(path) for run_id, path in paths.items()}
    for _ in range(QUEUE_LISTING_READS):  # a re-run needs a finished cancellation; one wait covers all runs
        unfinished = [run_id for run_id, run in runs.items() if run["status"] != "completed"]
        if not unfinished:
            break
        sleep(QUEUE_REREAD_SECONDS)
        runs.update((run_id, get(paths[run_id])) for run_id in unfinished)
    for run_id, run in runs.items():
        # A re-run for an older head would cancel the run of the current one.
        pulls = (get(f"/repos/{repo}/pulls/{pull['number']}") for pull in run["pull_requests"])
        current = any(pull["state"] == "open" and pull["head"]["sha"] == run["head_sha"] for pull in pulls)
        restart = current and (run["status"], run["conclusion"]) == ("completed", "cancelled")
        if restart:
            post(paths[run_id] + "/rerun")
        yield (f"::error::The deferral of run {run_id} was not recorded; "
               + ("restarted." if restart else "not restarted, check it by hand."))


def priority_summary(stats, apply):
    minutes = lambda value: f"{value.total_seconds() / 60:.1f} min"
    wait = "not measured" if stats["wait"] is None else minutes(stats["wait"])
    skipped = ", ".join(f"{reason} {count}" for reason, count in sorted(stats["skipped"].items()))
    return (f"Priority: observed merge-group job wait {wait} (defer above {minutes(PRIORITY_WAIT)}, "
            f"resume unconditionally after {minutes(RESUME_AFTER)}); "
            f"deferred {stats['deferred']}, resumed {stats['resumed']}"
            f"{'' if apply else ' (dry run, planned only)'}; "
            f"skipped {sum(stats['skipped'].values())}{': ' + skipped if skipped else ''}; "
            f"max defer age {minutes(stats['max_age'])}.")


def cleanup_retired_groups(event, repo, get, post, apply=False, priority=False, now=None,
                           scheduled=False, record=None):
    """Cancel only active runs of absent groups with a live, newer replacement.

    Invoked by trusted default-branch workflow_run code. Never executes artifacts,
    changes check conclusions, or cancels an extant queue ref. Dry-run is the default.
    With `priority`, the same pass and budget then defer or resume pull_request runs
    (prioritise_pull_runs). A `scheduled` pass only resumes recorded deferrals.
    """
    trigger = event.get("workflow_run", {})
    if not re.fullmatch(r"[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+", repo):
        return ["Not a same-repository main queue CI activity; no cleanup."]
    # A scheduled pass has no trigger to validate: it only resumes this automation's records.
    if not scheduled and (event.get("repository", {}).get("full_name") != repo
            or event.get("action") not in {"requested", "completed"}
            or trigger.get("event") != "merge_group"
            or trigger.get("path") != ".github/workflows/ci.yml"
            or trigger.get("head_repository", {}).get("full_name") != repo
            or not isinstance(trigger.get("head_branch"), str)
            or not QUEUE_REF.fullmatch(trigger["head_branch"])):
        return ["Not a same-repository main queue CI activity; no cleanup."]
    BudgetExhausted = QueueBudgetExhausted
    reads, cancellations, cancelled = 0, 0, set()
    stats = {"wait": None, "deferred": 0, "resumed": 0, "skipped": Counter(),
             "max_age": timedelta(0)}
    priority_lines = []
    deadline = time.monotonic() + QUEUE_SECONDS
    raw_get = get

    def bounded_get(path):
        nonlocal reads
        if reads >= QUEUE_READ_LIMIT or time.monotonic() >= deadline:
            raise BudgetExhausted
        reads += 1
        return raw_get(path)

    get = bounded_get
    lines, gaps = [], []
    try:
        # The listing changes most while the queue rebuilds, when retired groups hold runners.
        # A missing row only hides a candidate: each cancellation below proves its own case.
        runs = [] if scheduled else active_queue_runs(get, repo, gaps)
        groups = {}
        for run in runs:
            # A deliberate rerun may be investigating old evidence; leave it alone.
            if run["run_attempt"] == 1:
                groups.setdefault(queue_identity(run, repo), []).append(run)

        # Spend the shared budget on running workflows across groups before
        # queued work. Keep API reads lazy even for a queued-only backlog.
        def running_count(identity):
            return sum(run["status"] == "in_progress" for run in groups[identity])

        # A window workflow can remain queued while most of its fourteen
        # jobs are running. Inspect it only when it competes with smaller work.
        window = ".github/workflows/native-window-session.yml"
        competing = any(run["status"] == "in_progress" and run.get("path") != window
                        for group in groups.values() for run in group)
        idle_windows = set()

        def retirement_rank(run):
            if run["status"] == "queued":
                if competing and run.get("path") == window and run["id"] not in idle_windows:
                    return 1
                return 4
            if run.get("path") == window:
                return 0
            # Ordering hint only. Each of these workflows held 4–7 runners in the
            # retired group of #2241. Listing their jobs would spend the read budget.
            if run.get("path") in (".github/workflows/net-tls-quality.yml", ".github/workflows/milestone-acceptance.yml",
                                   ".github/workflows/net-broker-quality.yml", ".github/workflows/signed-updates.yml"):
                return 2
            return 3

        order = sorted(groups, key=running_count, reverse=True)
        batches = ((rank, identity, [run for run in groups[identity] if retirement_rank(run) == rank])
                   for rank in range(5) for identity in order)
        replacements = {}
        for rank, identity, batch in batches:
            if not batch:
                continue
            branch, _, number = identity
            if identity not in replacements:
                # Prove retirement against the entire group, including queued siblings.
                replacements[identity] = None
                if queue_ref_sha(get, repo, branch) is not None:
                    continue
                latest = max(groups[identity], key=lambda run: when(run["created_at"]))
                replacement = replacement_queue_run(get, repo, latest, identity)
                if replacement is not None and queue_pull_open(get, repo, number):
                    replacements[identity] = replacement
            replacement = replacements[identity]
            if replacement is None:
                continue
            for old in batch:
                needed = 6 if rank == 1 else 5
                if cancellations >= QUEUE_CANCEL_LIMIT or reads + needed > QUEUE_READ_LIMIT:
                    raise BudgetExhausted
                if rank == 1:
                    # An ordering hint only, after group proof and before all
                    # per-run checks. Idle windows return in the queued batch.
                    jobs, _ = run_jobs(get, repo, old["id"])
                    if not any(job.get("status") == "in_progress" for job in jobs):
                        idle_windows.add(old["id"])
                        continue
                run_path = f"/repos/{repo}/actions/runs/{old['id']}"
                fresh = get(run_path)
                if (queue_identity(fresh, repo) != identity or fresh.get("id") != old["id"]
                        or fresh.get("run_attempt") != old["run_attempt"]
                        or fresh.get("created_at") != old["created_at"]
                        or fresh.get("status") not in QUEUE_ACTIVE):
                    continue
                # A disappeared or changed replacement, closed PR, or reappeared old ref
                # invalidates the plan. Re-read all boundaries immediately before the POST.
                if (queue_ref_sha(get, repo, replacement[0]) != replacement[1]
                        or not queue_pull_open(get, repo, number)
                        or queue_ref_sha(get, repo, branch) is not None):
                    continue
                where = f"#{number}: retired merge-group run {old['id']} attempt {old['run_attempt']}"
                if not apply:
                    lines.append(f"{where}: would request cancellation (dry run).")
                    continue
                cancellations += 1  # A refused POST also spends one attempt. Never retry.
                try:
                    post(run_path + "/cancel")
                except error.HTTPError as exc:
                    if exc.code != 409:
                        raise
                    conflict = True
                    try:
                        confirmed = get(run_path)
                    except BudgetExhausted as exhausted:
                        raise ValueError("HTTP 409 without time to confirm the run") from exhausted
                else:
                    conflict = False
                    lines.append(f"{where}: cancellation requested; terminal state not yet observed.")
                    confirmed = get(run_path)
                if (queue_identity(confirmed, repo) != identity or confirmed.get("id") != old["id"]
                        or confirmed.get("run_attempt") != old["run_attempt"]
                        or confirmed.get("created_at") != old["created_at"]):
                    raise ValueError("the cancellation target changed identity or attempt")
                conclusion = confirmed.get("conclusion")
                if conflict:
                    # A run can finish between the final reads and the request.
                    if (confirmed.get("status") != "completed"
                            or conclusion not in PASSING_CONCLUSIONS | BLOCKING_CONCLUSIONS):
                        raise ValueError("HTTP 409 without a confirmed terminal run")
                    lines.append(f"{where}: HTTP 409, already completed with {conclusion}.")
                elif confirmed.get("status") == "completed":
                    lines[-1] = f"{where}: terminal conclusion {json.dumps(conclusion)}."
                cancelled.add(old["id"])
        if gaps and not priority:
            lines.append("The run listing stayed incomplete. Missed runs wait for the next CI activity.")
        if priority:
            prioritise_pull_runs(get, post, repo,
                                 (lambda: active_queue_runs(get, repo, gaps)) if scheduled
                                 else (lambda: [run for run in runs if run["id"] not in cancelled]),
                                 now or datetime.now(timezone.utc), apply,
                                 QUEUE_CANCEL_LIMIT - cancellations, stats, priority_lines,
                                 resume_only=scheduled, record=record, gaps=gaps)
    except BudgetExhausted:
        lines.append("Cleanup budget reached; remaining candidates are deferred to the next CI activity.")
    except (ValueError, OSError):
        # A later refusal must not erase the record of earlier requests.
        lines.extend(priority_lines)
        if lines:
            print("\n".join(lines), flush=True)
        raise
    lines = lines or ["Scheduled resume check of recorded deferrals." if scheduled else
                      "No active run had both an absent ref and a verified newer replacement."]
    return lines + priority_lines + ([priority_summary(stats, apply)] if priority else [])


def main(argv=()):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cleanup-retired-groups", action="store_true")
    parser.add_argument("--apply", action="store_true", help="apply verified retired-group cancellations")
    parser.add_argument("--restart-unrecorded", action="store_true",
                        help="restart the runs in DEFERRED_FILE that have no saved deferral record")
    args = parser.parse_args(argv)
    if args.apply and not args.cleanup_retired_groups:
        parser.error("--apply requires --cleanup-retired-groups")
    try:
        with open(os.environ["GITHUB_EVENT_PATH"], encoding="utf-8") as handle:
            event = json.load(handle)
        get, post = client(os.environ["GH_TOKEN"])
        if args.restart_unrecorded:
            with open(os.environ["DEFERRED_FILE"], encoding="utf-8") as handle:
                run_ids = [int(line) for line in handle]
            unrecorded = 0
            for line in restart_unrecorded(os.environ["REPO"], run_ids, get, post):
                print(line, flush=True)  # per run: a later API error must not hide a restart
                unrecorded += 1
            return int(bool(unrecorded))
        if args.cleanup_retired_groups:
            deferred_file = os.environ.get("DEFERRED_FILE")

            def record(run_id):  # written at once: an error later in the pass must not lose it
                with open(deferred_file, "a", encoding="utf-8") as handle:
                    handle.write(f"{run_id}\n")
            lines = cleanup_retired_groups(event, os.environ["REPO"], get, post,
                                           apply=args.apply, priority=True,
                                           scheduled=os.environ.get("GITHUB_EVENT_NAME") == "schedule",
                                           record=record if deferred_file else None)
        else:
            with open(CATALOGUE, "rb") as handle:
                watched = gate_workflows(tomllib.load(handle))
            lines = recheck(event, os.environ["REPO"], watched, get, post)
    except (KeyError, IndexError, TypeError, ValueError, AttributeError, OSError,
            tomllib.TOMLDecodeError) as exc:
        print(f"::error::merge-hold re-check failed ({exc}); no state was accepted as safe.")
        return 1
    print("\n".join(lines))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
