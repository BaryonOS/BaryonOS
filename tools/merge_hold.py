#!/usr/bin/env python3
"""Required `merge-hold` check: block merging while out-of-band acceptance is pending.

A pull request labelled `acceptance-pending` passes only when a trusted
participant (author association OWNER, MEMBER or COLLABORATOR) has commented
the exact line `acceptance-released: <head commit SHA>`. Labels and comments
are read live through the REST API, so event ordering and re-runs cannot
replay a stale decision. A new push changes the head SHA and re-arms the hold
automatically. Any API or input error fails closed. See ADR-MERGE-HOLD-20261113.

On a `merge_group` event the check decides as late as it can. It first waits
until the other required checks (`host-quality`, `qemu-smoke`) have completed on
the group commit and, under an enforcing plan, until no applicable gate run of
that commit is open or missing, then walks the queue entries ahead from the nearest outward:
each must have left the queue or completed `host-quality`, `qemu-smoke` and
`merge-hold` on its own commit. The walk ends at the first entry whose
`merge-hold` concluded `success`; that run waited the same way, so every entry
ahead of it had finished. A `merge-hold` that ended otherwise proves nothing
about the entries ahead of it, so those are checked too. The queue merges in
order, so this group can merge only after those entries; labels and comments
are therefore read close to this group's merge, not when its own checks end.
When only skipped or missing gates fail and `main` has landed an entry ahead since the plan was
made, the plan is made once more from that newer `main` (moved_base_plan). Each such
plan can add SELECTOR_TIMEOUT to the time counted above; the job limit then fails closed.
A hold added after that final read, until GitHub merges the group, is not seen
(ADR-MERGE-HOLD-20261113). The 80-minute budget is counted from before the
plan: the plan, the group's own checks and gate runs and the whole chain ahead
(each position adding up to one poll) share it, less a 3-minute reserve kept for
the decision after the wait (see merge_group_hold).
A group whose commit has left the queue (ejected or rebuilt) can never merge.
Two consecutive well-formed reads, one poll apart, that lack it end the
wait with a failure. While a core check is pending, each such read must
also show a retired ref and a built replacement for the same pull request. Under an enforcing plan
a gate of the queue commit that has already failed ends the wait too: a newest
gate run that completed without success, or a completed check run with a
blocking conclusion (any conclusion but success for an expected gate), makes
one full gate report, and a Failed line in it fails the group with that report.
It then evaluates
every pull request whose changes the merge-queue commit contains: the queue
entry whose commit is the group head plus
every entry ahead of it that has not merged yet (a merged one is already on
`main`). Each must pass the same decision for its own head
SHA. A released hold additionally requires the tree of that pull request's own
queue entry commit (the commit `main` moves to when it merges) to equal the
released head tree, so acceptance never carries over to a tree it did not run on.

Applicable gates (phase 3 of issue #494, docs/CI-CONTRACT.md "Enforcement").
On `pull_request` the check also recomputes the CI impact plan with the copy
of `tools/ci_impact.py` that sits next to this file; merge-hold.yml extracts
both files from the base commit, so a pull request cannot change how its own
gates are chosen or judged. Every selected `core` or `rwa` gate whose workflow
GitHub starts for the change must have concluded `success` in the newest
`pull_request` run of its workflow for the pull request head, with matching
repository, head repository, branch, event and workflow path. Missing,
running, failed, cancelled, timed-out or skipped results block; a failed
`core` or `rwa` job that the plan did not expect blocks too. "Not applicable"
(filtered, other branch, condition false) is reported, never counted as a pass.
With a positive `policy.budgets.pull_request_wait_minutes` it waits for running
gates, polling with one run listing per minute, and decides once none is open or
the budget ends; with 0 (the catalogue value since #494 B9) it decides at once
and holds no runner while gates run. Gates still pending at the decision are
listed and fail the check. merge-hold-recheck.yml (tools/merge_hold_recheck.py)
re-runs this job once every gate run of the head has finished; a manual re-run
remains the fallback.
`policy.mode = "shadow"` in the base catalogue reports gates without blocking on
them.
A head that does not contain the base tip fails, because its gate runs did not
test the tree that would merge, unless the head is positively not a descendant
(git exits 1), the policy enforces and GitHub lists an active `merge_queue` rule
for the target branch (rules/branches, read live and only in this case); then a
notice reports it and the merge_group run judges the merged tree. Any read error
or malformed answer keeps the failure.

On `merge_group` (D1 option B step 2, ADR-CI-GATE-ENFORCEMENT-20261124) every
applicable gate is judged on the queue commit itself. BASE_SHA (the commit the
two base files came from) must be the trusted base T, the merge base of the
queue commit and protected main (MAIN_REF), TESTED_SHA (the checkout)
`merge_group.head_sha`, all well-formed; T must be an ancestor of
`merge_group.base_sha`, which can be the unlanded queue commit of the entry
ahead, and that base an ancestor of the queue commit. The plan is recomputed
from T with `--event=merge_group` and bound to that event, T, the queue commit
and `main` before any wait, so a plan error fails at once. Under the catalogue's
`merge_group = "select"` it narrows from the diff T..queue commit, which covers
every entry ahead (ADR-CI-MERGE-GROUP-SELECT-20261126); a workflow whose core
or rwa gates are excluded as no-input-match, none selected, and whose own
pull_request path filter would not have started it is then neither awaited nor
judged (one without any core or rwa gate, or with any doubt, still is). After the wait
one full gate report on the queue commit decides with the `pull_request` rules (newest run and latest
attempt, blocking conclusions, unexpected failed gates, hidden inputs, shadow
policy); any pending or failed line fails the group and the queue removes it.
A run counts only with event `merge_group`, head SHA the queue commit, head
branch the queue ref without `refs/heads/`, and repository and head repository
this repository; its `pull_requests` list is not used. GitHub's
`head_branch` and `head_repository` of a `merge_group` run are bound fail-closed
but have not been observed live yet: the first queue trial must capture one real
run payload. Every member still needs its hold decision, a released hold an
entry tree equal to the released head tree, and a successful `pull_request`
merge-hold on its own head (defense in depth). An unheld member may land a tree
other than its head's only when the queue-commit report was enforced and clean
(no Pending or Failed line); under `shadow`, or with any Pending or Failed line,
its entry tree must equal its head tree as before step 2. For this group's own
entry that report judges the landing tree itself, the queue commit. A member
ahead of this group lands tree(E) of its own entry E, which this report does not
judge; such a lifted member ahead therefore also needs the newest merge-hold run
on E to have concluded success (entry_hold_passed: event `merge_group`, head SHA
E, a queue branch of that pull request, this repository), because that run
judged the gates on E; its listing, its jobs, a re-read of it and E's check runs
must all agree, or the member fails. The ruleset's "Only merge non-failing pull
requests" setting, which the merge-queue rule must enable, keeps E from merging
without it. Under `shadow` the group neither waits for gate runs nor blocks on
them, as before step 2.
"""

import json
import os
import re
import subprocess
import sys
import tempfile
import time
import tomllib
from datetime import datetime
from urllib import error, parse, request

LABEL = "acceptance-pending"
RELEASE_PREFIX = "acceptance-released: "
TRUSTED = {"OWNER", "MEMBER", "COLLABORATOR"}
SHA = re.compile(r"[0-9a-f]{40}")
MAX_PAGES = 50
MAX_UNLISTED_RUNS = 32
MAX_DISCOVERY_READS = 64
# Check runs of one commit (#494). Only Actions runs count (app_id filter): a queue commit gets
# the jobs of every merge_group workflow, 77 on a comparable main push (25 Nov 2026) and at
# most 158 with every matrix expanded. A commit that becomes main's head adds its push runs
# (at most 157) and workflow_run "recheck" runs. Five pages keep that headroom and bound one
# read at 5 requests, not 50, against the 1,000 requests/hour GITHUB_TOKEN limit. Past the
# cap the read fails closed.
CHECK_RUN_MAX_PAGES = 5
API = "https://api.github.com"
# Required checks merge-hold waits for on merge_group (ci.yml job names, run by
# GitHub Actions, app id 15368). The wait budget stays below the job timeout.
WAIT_CHECKS = ("host-quality", "qemu-smoke")
# An entry ahead has finished once these ran on its own commit; "merge-hold" is
# this check (merge-hold.yml job name); a successful run waited for the entries ahead.
AHEAD_CHECKS = WAIT_CHECKS + ("merge-hold",)
ACTIONS_APP_ID = 15368
POLL_SECONDS = 60
# Near the end of a merge_group wait: with at most TAIL_RUNS gate workflows open, a poll (about
# three REST requests) every 15 s shortens each merge and stays far below 1,000 requests/hour.
TAIL_RUNS, TAIL_POLL_SECONDS = 2, 15
# A predecessor may finish just after this group. Spend at most one minute
# polling its final hold more often (three extra polls at current intervals).
# This budget is shared by all predecessors and never replenished on retries.
AHEAD_FAST_POLLS = POLL_SECONDS // TAIL_POLL_SECONDS
GATE_OPEN = "gate run still open or not started: "
# Seconds before the 2nd and 3rd attempt of one API request (#936: one dropped
# connection after a 24-minute wait cost a queue slot). Worst case per request:
# 3 x 20 s timeout + 7 s; a run that still overruns hits the job timeout and fails closed.
RETRY_DELAYS = (2, 5)
WAIT_SECONDS = 80 * 60
# Kept back from the merge_group budget for the work after the wait (merge_group_hold); at
# least one poll interval, because the wait may end one sleep past its deadline.
DECISION_RESERVE_SECONDS = 3 * POLL_SECONDS
# shortcut: the pr-<N>-<sha> suffix is observed GitHub practice, not documented;
# an unexpected ref fails closed and stalls the queue instead of merging.
QUEUE_REF = re.compile(r"refs/heads/gh-readonly-queue/main/pr-([1-9][0-9]*)-[0-9a-f]{40}")
QUEUE_QUERY = """query($owner: String!, $name: String!, $number: Int!, $review: Boolean!) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) @include(if: $review) {
      number headRefOid
      reviewThreads(last: 100) { nodes { isResolved } }
    }
    mergeQueue(branch: "main") {
      entries(first: 100) {
        pageInfo { hasNextPage }
        nodes {
          position
          headCommit { oid }
          pullRequest {
            number state baseRefName headRefOid
          }
        }
      }
    }
  }
}"""


GATE_WORKFLOW = ".github/workflows/merge-hold.yml"
CATALOGUE = ".github/ci-impact.toml"
# Protected main as merge-hold.yml fetched it just before this script; never fetched again here.
MAIN_REF = "refs/remotes/origin/main"
SELECTABLE = ("core", "rwa")
# Fallbacks whose listing can be incomplete or that do not describe this pull request.
UNUSABLE_FALLBACKS = ("unknown-event", "invalid-sha", "fetch-failed", "merge-ref-mismatch",
                      "bootstrap-no-base-catalogue", "invalid-trusted-catalogue", "no-trusted-base")
# A gate that ended like this did not pass; "skipped" also blocks an expected gate.
BLOCKING_CONCLUSIONS = ("failure", "cancelled", "timed_out", "startup_failure", "action_required", "stale")
SELECTOR_TIMEOUT = 600
MAX_WAIT_SECONDS = 80 * 60
# As tools/ci_impact.py FILTER_FILE_LIMIT: GitHub evaluates a path filter on the first 300 files only.
FILTER_FILE_LIMIT = 300
NEVER_STARTS = "so GitHub may never start it"
PLAN_ID = re.compile(r"sha256:[0-9a-f]{64}")
EXPRESSION = re.compile(r"\$\{\{.*?\}\}")
# The Rust scan of a queue commit (job `CodeQL Advanced (rust)`): the name under which codeql.yml asks merge_group_skip.
RUST_SCAN = ".github/workflows/codeql.yml#rust"
# The scan may be left out only when every changed path is one of these: text and evidence of a named type,
# host tests and the runners that start a finished image. Everything else runs it, wherever it is stored.
RUST_SCAN_UNAFFECTED = re.compile(
    r"docs/(.+\.(css|csv|gz|html|jpg|json|log|md|patch|pdf|png|py|sha256|svg|tsv|txt|webp|xml)|(.+/)?SHA256SUMS)"
    r"|[^/]+\.md|(tests|tools/tests|userspace/tests)/.+\.(md|py)|tools/(run|test)_[^/]+\.py"
    r"|tools/windows-qemu/.+\.(md|ps1)")
# Cargo configuration, vendored code and build scripts run the scan also below docs/ or tests/, and so do the
# runners that a build script imports, directly or through another tool.
RUST_SCAN_INPUT = re.compile(
    r"(.*/)?(\.cargo|vendor|build\.py)(/.*)?|tools/run_(ai_artifact|display_probe|fpu|graphics|memory|net_link"
    r"|net_system|sleep|system|usb_hid|virtio_snd|volume)\.py")


def decide(labels, comments, head_sha):
    """Return (passed, message) for one pull request head."""
    if not SHA.fullmatch(head_sha or ""):
        return False, "Head SHA is missing or malformed; failing closed."
    if LABEL not in labels:
        return True, "No acceptance hold is set."
    release = RELEASE_PREFIX + head_sha
    for comment in comments:
        if comment.get("author_association") not in TRUSTED:
            continue
        lines = (comment.get("body") or "").replace("\r", "").split("\n")
        if any(line.strip() == release for line in lines):
            return True, f"Acceptance released for {head_sha}."
    return False, (
        f"The '{LABEL}' label is set and no trusted '{release}' comment exists. "
        "Post it only after the required acceptance has passed on this head commit."
    )


def call(token, url, payload=None):
    """One authenticated API request (GET, or POST of a read-only GraphQL query).

    A dropped connection, a timeout or a 5xx answer is retried after each delay in
    RETRY_DELAYS; the last failure is raised, so the caller still fails closed.
    A 4xx answer and a malformed body are raised at once.
    """
    req = request.Request(
        url,
        data=None if payload is None else json.dumps(payload).encode(),
        headers={
            "Authorization": "Bearer " + token,
            "Accept": "application/vnd.github+json",
            "X-GitHub-Api-Version": "2022-11-28",
            "User-Agent": "baryon-merge-hold",
        },
    )
    for delay in (*RETRY_DELAYS, None):
        try:
            with request.urlopen(req, timeout=20) as response:
                return json.load(response)
        except error.HTTPError as exc:  # before OSError: HTTPError is one
            if exc.code < 500 or delay is None:
                raise
            exc.close()  # release the 5xx response before retrying
        except OSError:  # RemoteDisconnected, reset, refused, timeout
            if delay is None:
                raise
        time.sleep(delay)


def fetch_all(token, url):
    """Read every page of a REST list endpoint; raise on any failure."""
    items, page = [], 1
    while True:
        batch = call(token, f"{url}?per_page=100&page={page}")
        if not isinstance(batch, list):
            raise TypeError("Unexpected API response")
        items.extend(batch)
        if len(batch) < 100:
            return items
        page += 1
        if page > MAX_PAGES:
            raise ValueError("Too many pages")


def pull_request_hold(token, repo, number, head_sha):
    """Read one pull request live; return (passed, message, labels)."""
    base = f"{API}/repos/{repo}/issues/{number}"
    labels = [item["name"] for item in fetch_all(token, base + "/labels")]
    comments = fetch_all(token, base + "/comments") if LABEL in labels else []
    passed, message = decide(labels, comments, head_sha)
    return passed, message, labels


def merge_queue_required(token, repo, ref):
    """True only when GitHub lists an active merge_queue rule for branch ref; any doubt is False.

    GET rules/branches returns only rules of active rulesets (not "evaluate" or "disabled") and
    needs only the Metadata read permission that the merge-hold job token carries.
    """
    try:
        rules = fetch_all(token, f"{API}/repos/{repo}/rules/branches/{parse.quote(ref, safe='')}")
    except Exception as error:  # noqa: BLE001 - any failure keeps containment binding
        print(f"::warning::merge-hold could not read the branch rules of {ref} ({error}); "
              "base-tip containment stays binding", file=sys.stderr)
        return False
    if not all(isinstance(rule, dict) and isinstance(rule.get("type"), str) for rule in rules):
        return False
    return any(rule["type"] == "merge_queue" for rule in rules)


def commit_oid(node):
    """The entry's commit SHA, or None while it has no commit (nullable in GraphQL)."""
    return (node.get("headCommit") or {}).get("oid")


def queue_nodes(token, repo, number, *, review=False):
    """Read every entry of the main merge queue live; raise on any doubt."""
    owner, name = repo.split("/")
    variables = {"owner": owner, "name": name, "number": number, "review": review}
    answer = call(token, API + "/graphql", {"query": QUEUE_QUERY, "variables": variables})
    if answer.get("errors"):
        raise ValueError(f"GraphQL errors: {answer['errors']}")
    repository = answer["data"]["repository"]
    entries = repository["mergeQueue"]["entries"]
    if entries["pageInfo"]["hasNextPage"]:
        raise ValueError("merge queue has more entries than one page")
    return entries["nodes"], repository["pullRequest"] if review else None


class LeftQueue(ValueError):
    """This group's commit is no longer in the merge queue, so the group can never merge."""

    def __init__(self, message, *, replacement=""):
        super().__init__(message)
        self.replacement = replacement  # Empty for absence from the full queue listing.


class OpenConversations(ValueError):
    """A review conversation opened on this group's own pull request while its checks ran."""


class GateFailed(Exception):
    """A gate of the queue commit has already failed; report is the full gate report that shows it."""

    def __init__(self, report):
        super().__init__("an applicable gate failed on the merge queue commit")
        self.report = report


def left_queue(nodes, head_sha, number):
    """True only if this well-formed queue read positively shows the group has left it.

    The list is not empty, no entry has head_sha, every entry names its pull
    request by an integer number, and the group's pull request is absent
    (ejected or merged) or has another built commit (rebuilt). An entry of that
    pull request without a commit may still be this group, so it is not proof of
    absence; unbuilt entries of other pull requests do not matter. An empty list
    may be a lagging listing, so it is not proof either.
    """
    if not nodes or any(commit_oid(node) == head_sha for node in nodes):
        return False
    pulls = [node.get("pullRequest") for node in nodes]
    if not all(isinstance(pull, dict) and isinstance(pull.get("number"), int) for pull in pulls):
        return False
    return all(SHA.fullmatch(commit_oid(node) or "")
               for node, pull in zip(nodes, pulls) if pull["number"] == number)


def validate_positions(entries):
    positions = [m["position"] for m in entries]
    if (any(type(pos) is not int or pos < 1 for pos in positions)
            or len(set(positions)) != len(positions)):
        raise ValueError("ambiguous queue positions")


def own_position(nodes, head_sha, number):
    """Position of the single entry whose commit is head_sha (other entries may be unbuilt)."""
    if left_queue(nodes, head_sha, number):
        raise LeftQueue(f"merge group commit {head_sha} is no longer in the merge queue "
                        "(ejected or rebuilt), so this group can never merge")
    own = [node for node in nodes if commit_oid(node) == head_sha]
    if len(own) != 1:
        raise ValueError(f"no single queue entry has commit {head_sha}")
    validate_positions(nodes)
    return own[0], own[0]["position"]


def group_members(token, repo, head_ref, head_sha, *, review=False):
    """Return the open queue entries whose changes the group commit contains.

    An entry ahead whose pull request has already MERGED into main is skipped:
    it is on main, so no decision here can hold it back, and failing on it
    would only eject this group when GitHub merges the entry ahead just as its
    merge-hold succeeds. Every unmerged entry is still evaluated.
    """
    match = QUEUE_REF.fullmatch(head_ref)
    if not match or not SHA.fullmatch(head_sha):
        raise ValueError(f"unexpected merge group ref {head_ref!r} or SHA {head_sha!r}")
    number = int(match.group(1))
    nodes, reviewed = queue_nodes(token, repo, number, review=review)
    own, position = own_position(nodes, head_sha, number)
    if (own.get("pullRequest") or {}).get("number") != number:
        raise ValueError(f"no single queue entry matches {head_ref} at {head_sha}")
    if review and (reviewed["number"] != number or reviewed["headRefOid"] != own["pullRequest"]["headRefOid"]):
        raise ValueError("review does not match the queue entry")
    members = []
    for node in nodes:
        if node["position"] > position:
            continue
        pull = node.get("pullRequest")
        if not pull:
            raise ValueError(f"queue entry at position {node['position']} has no pull request")
        if pull["baseRefName"] != "main":
            raise ValueError(f"queued pull request #{pull['number']} is not an open PR to main")
        if pull["state"] == "MERGED" and node is not own:
            continue
        if pull["state"] != "OPEN":
            raise ValueError(f"queued pull request #{pull['number']} is not an open PR to main")
        if not SHA.fullmatch(commit_oid(node) or ""):
            raise ValueError(f"queue entry for #{pull['number']} has no commit")
        members.append(node)
    return members, reviewed


def tree(token, repo, sha):
    """Read an identified tree; malformed values cannot prove equal content."""
    tree_sha = call(token, f"{API}/repos/{repo}/git/commits/{sha}")["tree"]["sha"]
    if not isinstance(tree_sha, str) or not SHA.fullmatch(tree_sha):
        raise ValueError(f"commit {sha} has a missing or malformed tree SHA")
    return tree_sha


def completed_runs(token, repo, sha):
    """The completed check runs on sha by name (absent or running counts as not done).

    Every page is read, up to CHECK_RUN_MAX_PAGES: a queue commit runs every gate workflow.
    A run that shifts between pages while paging only counts as not done, so the wait never
    ends early; more pages than the cap raise, and the wait fails closed at its deadline.
    """
    url = (f"{API}/repos/{repo}/commits/{sha}/check-runs"
           f"?app_id={ACTIONS_APP_ID}&filter=latest&per_page=100")
    done, page = {}, 1
    while True:
        batch = call(token, f"{url}&page={page}")["check_runs"]
        done.update({run["name"]: run for run in batch if run["status"] == "completed"})
        if len(batch) < 100:
            return done
        page += 1
        if page > CHECK_RUN_MAX_PAGES:
            raise ValueError("Too many pages")


def end_on_failed_gate(token, repo, sha, plan, queue_branch, checks, newest, judged):
    """Raise GateFailed when the full gate report of the queue commit already has a Failed line.

    A full report costs about two requests per counted run, so it is made only when this
    poll shows a failure not judged before: a newest gate run that completed without
    success, or a completed check run of the commit (checks, by name) with a blocking
    conclusion or, for an expected gate, any conclusion but success. Only the report
    decides, so its Failed lines are those the final report gives; a trigger it does not
    count (an advisory job, a superseded run) is not judged again. judged collects the
    triggers already judged, and only after a report was read.
    """
    expected = expected_gates(plan)
    triggers = {("run", run["id"], run.get("run_attempt")) for run in newest.values()
                if run.get("status") == "completed" and run.get("conclusion") != "success"}
    triggers |= {("check", check.get("id"), name) for name, check in checks.items()
                 if check.get("conclusion") in BLOCKING_CONCLUSIONS
                 or (check.get("conclusion") != "success" and any(job_matches(row, check) for row in expected))}
    if triggers <= judged:
        return
    report = gate_report(token, repo, None, sha, plan, queue_branch=queue_branch)
    judged |= triggers
    if report[2]:
        raise GateFailed(report)


REPLACEMENT_QUERY = """query($owner: String!, $name: String!, $number: Int!, $ref: String!) {
  repository(owner: $owner, name: $name) {
    ref(qualifiedName: $ref) { id }
    pullRequest(number: $number) {
      number state baseRefName
      reviewThreads(last: 100) { nodes { isResolved } }
      mergeQueueEntry { headCommit { oid } }
    }
  }
}"""


def check_replacement(token, repo, sha, number, queue_branch):
    """During core checks, end a group that cannot merge: it was replaced, or its own pull request
    has an open review conversation. The decision after the wait applies the same conversation rule,
    so ending here only frees the runners and the groups behind sooner. It never authorizes a merge.
    """
    owner, name = repo.split("/")
    variables = {"owner": owner, "name": name, "number": number, "ref": "refs/heads/" + queue_branch}
    answer = call(token, API + "/graphql", {"query": REPLACEMENT_QUERY, "variables": variables})
    if answer.get("errors"):
        return
    repository = answer["data"]["repository"]
    pull = repository["pullRequest"]
    if (repository["ref"] is None and pull and pull["number"] == number
            and pull["state"] == "OPEN" and pull["baseRefName"] == "main"):
        replacement = commit_oid(pull["mergeQueueEntry"] or {})
        if SHA.fullmatch(replacement or "") and replacement != sha:
            raise LeftQueue(f"merge group commit {sha} is no longer in the merge queue (rebuilt)",
                            replacement=replacement)
    # Only while this commit is the queue entry: a replaced group says nothing about its successor.
    if pull and commit_oid(pull["mergeQueueEntry"] or {}) == sha:
        check_conversations(pull, number)


def check_conversations(pull, number):
    """Raise while the group's own pull request has an open review conversation.

    Anything unreadable is left to the decision after the wait, which fails closed on it.
    """
    try:
        waiting = pull["number"] == number and sum(
            thread["isResolved"] is False for thread in pull["reviewThreads"]["nodes"])
    except (KeyError, TypeError):
        return
    if waiting:
        raise OpenConversations(f"#{number}: {waiting} review conversation(s) not resolved. Answer and "
                                "resolve them, then queue this pull request again.")


def still_running(token, repo, sha, number, plan, queue_branch, judged):
    """What this group still waits for: its own checks and gate runs, then the entries ahead.

    While core checks are pending a compact query detects retired refs whose
    pull request already has a replacement. It cannot authorize a merge.
    Once host-quality and qemu-smoke have completed, every poll reads the queue
    first, so a group that has left it raises LeftQueue also while its gate runs
    are open. Both queries also show an open review conversation of this
    group's own pull request (OpenConversations). Under an enforcing plan every gated workflow run of this group's own
    commit must then be closed and every expected gate must have a run (the
    merge_group binding of run_matches) before the walk, and a gate that has
    already failed raises GateFailed (end_on_failed_gate); under `shadow` the gates
    do not block, so they are neither awaited nor judged early.
    Entries ahead are walked from the nearest outward. The walk stops at the
    first entry whose `merge-hold` concluded `success`: only a successful run
    went through this same wait, so every entry ahead of it had finished. A
    `merge-hold` that ended otherwise (failed early, cancelled, runner lost)
    proves nothing about the entries ahead of it, so the walk continues. Each
    poll makes one REST request per check-run page of this commit and of each entry
    walked, one GraphQL query and, under an enforcing plan, one run listing of this
    commit; usually that is one page each. A full gate report is added only for a
    failure not judged before (end_on_failed_gate). "The rate limit for
    GITHUB_TOKEN is 1,000 requests per hour per repository"
    (https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api);
    beyond it reads fail, are retried and, at the deadline, fail closed.
    """
    done = completed_runs(token, repo, sha)
    pending = [f"{name} on {sha}" for name in WAIT_CHECKS if name not in done]
    if pending:
        # Only a full report can reject early. Never advance on its success.
        if plan.get("policy_mode") != "shadow":
            blocking = {name: check for name, check in done.items()
                        if check.get("conclusion") in BLOCKING_CONCLUSIONS}
            if blocking:
                end_on_failed_gate(token, repo, sha, plan, queue_branch, blocking, {}, judged)
        check_replacement(token, repo, sha, number, queue_branch)
        return pending
    nodes, reviewed = queue_nodes(token, repo, number, review=True)
    _, position = own_position(nodes, sha, number)
    enforce = plan.get("policy_mode") != "shadow"
    if enforce:
        newest = newest_gate_runs(token, repo, None, sha, plan, queue_branch)
        end_on_failed_gate(token, repo, sha, plan, queue_branch, done, newest, judged)
    check_conversations(reviewed, number)  # After the gates: a failed one is reported first.
    if enforce and (waiting := open_gates(newest, plan)):
        return [f"{GATE_OPEN}{workflow} on {sha}" for workflow in sorted(waiting)]
    ahead = [node for node in nodes if node["position"] < position]
    for node in sorted(ahead, key=lambda node: node["position"], reverse=True):
        oid = commit_oid(node)
        if not SHA.fullmatch(oid or ""):
            return [f"queue entry at position {node['position']} has no commit yet"]
        done = completed_runs(token, repo, oid)
        pending = [f"{name} on {oid}" for name in AHEAD_CHECKS if name not in done]
        if pending:
            # Only a lone "merge-hold on ..." at the front spends the short
            # poll budget. A later predecessor can itself be waiting in line.
            if node["position"] > 1:
                return [f"position {node['position']}: {check}" for check in pending]
            return pending
        if done["merge-hold"].get("conclusion") == "success":
            return []
    return []


def wait_for_checks(token, repo, sha, number, plan, queue_branch, budget=WAIT_SECONDS):
    """Block until this group's checks, its gate runs and the entries ahead have finished; raise at the deadline.

    Return None, or the full gate report (passed, pending, failed) of the queue
    commit when an already failed gate ended the wait early; that report then
    decides, and its Failed lines fail the group.
    Only the timing depends on this: the decision afterwards reads the queue,
    labels and comments live and fails closed. API errors and unbuilt entries
    are retried, because waiting longer never weakens the hold. An entry ahead
    that leaves the queue (merged or removed) no longer counts. Two consecutive
    polls whose well-formed reads both show that this group itself has left the
    queue fail at once; any other poll in between resets that count, because a
    single read may lag behind the queue. So do two consecutive polls that see an
    open review conversation on this group's own pull request. The deadline is checked after each poll,
    so a budget of 0 or less still makes one poll: anything still open then fails
    closed without a sleep.
    """
    deadline = time.monotonic() + budget
    previous_absence, previous_open, judged = None, False, set()
    ahead_left = AHEAD_FAST_POLLS
    while True:
        try:
            pending = still_running(token, repo, sha, number, plan, queue_branch, judged)
            previous_absence, previous_open = None, False
        except GateFailed as failed:
            return failed.report
        except LeftQueue as left:
            # A core job can restart. Never combine unlike observations.
            if previous_absence == left.replacement:
                raise
            previous_absence, previous_open = left.replacement, False
            pending = ["merge group commit not listed in the queue once; reading again"]
        except OpenConversations as talk:
            if previous_open:
                raise
            previous_absence, previous_open = None, True
            pending = [f"{talk} Reading again."]
        except (KeyError, IndexError, ValueError, TypeError, AttributeError, OSError) as exc:
            previous_absence, previous_open = None, False
            pending = [f"queue or check-run read failed: {exc}"]
        if not pending:
            return None
        if time.monotonic() >= deadline:
            raise ValueError(f"required checks did not complete in time: {pending}")
        tail = len(pending) <= TAIL_RUNS and pending[0].startswith(GATE_OPEN)
        if ahead_left and len(pending) == 1 and pending[0].startswith("merge-hold on "):
            ahead_left -= 1
            tail = True
        time.sleep(TAIL_POLL_SECONDS if tail else POLL_SECONDS)


def git(*args):
    """Run git in the checkout; return (returncode, stripped stdout)."""
    result = subprocess.run(["git", *args], capture_output=True, text=True, timeout=120, check=False)
    return result.returncode, result.stdout.strip()


def recompute_plan(base, head, tested, ref, repo_dir=".", event="pull_request"):
    """Run the selector next to this file (the base copy in CI) for event and return its plan."""
    selector = os.path.join(os.path.dirname(os.path.abspath(__file__)), "ci_impact.py")
    if not os.path.isfile(selector):
        raise ValueError("no tools/ci_impact.py next to merge_hold.py; the applicable gates are unknown")
    with tempfile.TemporaryDirectory() as tmp:
        out = os.path.join(tmp, "plan.json")
        result = subprocess.run(
            [sys.executable, "-B", "-I", selector, "plan", f"--event={event}", f"--base-sha={base}",
             f"--head-sha={head}", f"--tested-sha={tested}", f"--base-ref={ref}", f"--repo={repo_dir}",
             f"--out={out}"],
            capture_output=True, text=True, timeout=SELECTOR_TIMEOUT, check=False)
        if result.returncode != 0:
            raise ValueError(f"the selector exited {result.returncode}: {result.stderr.strip()[-400:]}")
        with open(out, encoding="ascii") as handle:
            return json.load(handle)


def check_plan(plan, base, head, tested, ref, event="pull_request"):
    """Raise unless the plan is a trusted, complete plan for exactly this event, base, head and tested commit."""
    shas = plan.get("shas") or {}
    if (plan.get("event"), plan.get("ref"), shas.get("base"), shas.get("head"), shas.get("tested")) != (
            event, ref, base, head, tested):
        raise ValueError(f"the recomputed plan does not describe this {event} base, head and tested commit")
    catalogue = plan.get("catalogue") or {}
    if not (plan.get("selector") or {}).get("trusted") or catalogue.get("source_sha") != base \
            or not catalogue.get("blob"):
        raise ValueError("the plan was not computed by the base selector from the base catalogue")
    code = (plan.get("fallback") or {}).get("code") or ""
    if code in UNUSABLE_FALLBACKS or code.startswith(("selector-error:", "output-error:")):
        raise ValueError(f"the plan fell back with {code}, so its gate listing may be incomplete")
    if plan.get("mode") not in ("select", "full") or not PLAN_ID.fullmatch(plan.get("plan_id") or ""):
        raise ValueError("the plan has no usable mode or plan_id")
    if not any(row.get("class") == "core" for row in plan.get("selected", [])):
        raise ValueError("the plan selects no core gate")


def expected_gates(plan):
    """Selected core and rwa gates that GitHub starts for this change (merge-hold itself excluded)."""
    return [row for row in plan["selected"]
            if row["class"] in SELECTABLE and row["workflow"] != GATE_WORKFLOW
            and row.get("blocked_by_filter") is not True]


def hidden_input_rows(plan):
    """Selected core and rwa gates whose own path filter hides a registered, non-metadata input."""
    return [row for row in plan["selected"]
            if row["class"] in SELECTABLE and row["workflow"] != GATE_WORKFLOW
            and row.get("blocked_by_filter") is True and row.get("filter_hidden_inputs")]


def unknown_filter_note(plan):
    """Why a gate with an unknown path-filter result may never start; it stays expected (K10)."""
    count = (plan.get("changes") or {}).get("count", 0)
    code = (plan.get("fallback") or {}).get("code")
    if count > FILTER_FILE_LIMIT:
        cause = (f"undefined above {FILTER_FILE_LIMIT} changed files (this change has {count}; "
                 f"GitHub evaluates only the first {FILTER_FILE_LIMIT})")
        remedy = "a smaller pull request or a new head"
    elif code:
        cause = f"unknown: the changed-file list is incomplete (fallback {code})"
        remedy = "a re-run with a usable diff or a new head"
    else:
        cause = "unknown for a change without changed files"
        remedy = "a new head"
    return (f"its path-filter result is {cause}, {NEVER_STARTS}. It stays expected (fail-closed, "
            f"docs/CI-CONTRACT.md K10); if GitHub skipped it, only {remedy} clears it")


def hidden_listing(paths, limit=5):
    # Paths come from the pull request: ASCII-escape them so no control character reaches the log,
    # and escape % because the runner decodes %0A in ::error:: data (the step summary shows %25).
    shown = ", ".join(json.dumps(path, ensure_ascii=True).replace("%", "%25") for path in paths[:limit])
    return shown + (f" and {len(paths) - limit} more" if len(paths) > limit else "")


def fetch_listing(token, url, key, *, discovery=False):
    """Every item of a paginated Actions listing ({total_count, <key>: [...]}), by id."""
    items, page, total = {}, 1, None
    while True:
        answer = call(token, f"{url}&per_page=100&page={page}")
        batch = answer[key]
        if not isinstance(batch, list) or not isinstance(answer["total_count"], int):
            raise TypeError("Unexpected API response")
        if discovery and (type(answer["total_count"]) is not int or answer["total_count"] < 0
                          or (total is not None and total != answer["total_count"])):
            raise ValueError("invalid or changing Actions discovery count")
        total = answer["total_count"]
        for item in batch:
            if discovery and (type(item["id"]) is not int or item["id"] <= 0 or item["id"] in items):
                raise ValueError("invalid or duplicate Actions discovery ID")
            items[item["id"]] = item
        if len(batch) < 100:
            break
        page += 1
        if page > MAX_PAGES:
            raise ValueError("Too many pages")
    if len(items) < total or (discovery and len(items) != total):
        raise ValueError(f"listed {len(items)} of {total} items; the listing changed while paging")
    return list(items.values())


def run_matches(run, repo, pull, head_sha, queue_branch=None):
    """Provenance of a workflow run: this repository and this pull request head or merge-queue commit.

    Without queue_branch: the pull_request event, and the run must list this pull
    request (number and base branch) among its pull requests. GitHub fills that
    list for same-repository heads; a fork run has an empty list, cannot be bound
    to a base, and therefore never counts (fail closed: push the fork's commits
    to a repository branch, docs/CI-CONTRACT.md).
    With queue_branch (the queue ref without "refs/heads/"): the merge_group
    event on head_sha, that branch, and this repository as repository and head
    repository. Its pull request list is not used: it is not observed on merge_group.
    """
    if queue_branch is not None:
        return (run.get("event") == "merge_group" and run.get("head_sha") == head_sha
                and run.get("head_branch") == queue_branch
                and (run.get("repository") or {}).get("full_name") == repo
                and (run.get("head_repository") or {}).get("full_name") == repo)
    head = pull["head"]
    head_repo = (head.get("repo") or {}).get("full_name")
    pulls = run.get("pull_requests") or []
    return (run.get("event") == "pull_request" and run.get("head_sha") == head_sha
            and run.get("head_branch") == head["ref"]
            and (run.get("repository") or {}).get("full_name") == repo
            and (run.get("head_repository") or {}).get("full_name") == head_repo
            and lists_pull(pulls, pull.get("number"), pull["base"]["ref"]))


def lists_pull(pulls, number, base_ref):
    """Does a run's pull request list name this pull request and base? An empty list never does."""
    return any(item.get("number") == number and (item.get("base") or {}).get("ref") == base_ref
               for item in pulls)


def run_order(run):
    """Newest first by the start of the latest attempt, then id: a later re-run of an older run counts.

    Without a start time the creation time is used; without both the run cannot be ordered.
    """
    started = run.get("run_started_at") or run.get("created_at")
    if not isinstance(started, str) or not started:
        raise ValueError(f"run {run.get('id')} has no start or creation time")
    return (started, run["id"])


def read_state(run):
    """What two reads of one run must share for the jobs read between them to belong to it."""
    return run.get("id"), run.get("run_attempt"), run.get("status"), run.get("conclusion"), run.get("head_sha")


def job_matches(row, job):
    # Runtime matrix: the check name is a template (excluded rows carry no variant field).
    if row.get("variant") == "*" or EXPRESSION.search(row.get("check_name") or ""):
        pattern = "".join(".+" if EXPRESSION.fullmatch(part) else re.escape(part)
                          for part in re.split(r"(\$\{\{.*?\}\})", row["check_name"]))
        return re.fullmatch(pattern, job.get("name") or "") is not None
    return job.get("name") == row["check_name"]


def unselected_workflows(plan):
    """Workflows a merge_group select plan neither awaits nor judges: a core or rwa gate of theirs is
    excluded as no-input-match and none is selected.

    They still start on the queue commit until their jobs are skipped there, but the plan found
    none of their inputs in the diff from the trusted base, and their own pull_request path filter
    would not have started them (`pull_request_filter_blocked`, evaluated by the selector of T), so
    they are not applicable, exactly as on pull_request, where a workflow its path filter starts is
    awaited and judged even without a selected gate (ADR-CI-MERGE-GROUP-SELECT-20261126). A
    workflow with a selected gate is judged whole (its siblings and unregistered jobs as before),
    and so is one without any core or rwa gate (advisory or trigger-only). Every other plan
    (pull_request, full) judges every counted workflow.
    """
    if plan.get("event") != "merge_group" or plan.get("mode") != "select":
        return set()
    selected = {row["workflow"] for row in plan["selected"] if row.get("class") in SELECTABLE}
    # Established twice: no catalogue input matched, and its own pull_request path filter would not
    # have started it. A plan without that list (or a workflow missing from it) is judged.
    blocked = set(plan.get("pull_request_filter_blocked") or [])
    return ({row["workflow"] for row in plan["excluded"]
             if row.get("class") in SELECTABLE and row.get("reason") == "no-input-match"} - selected) & blocked


def counted_workflows(plan):
    """The workflows whose runs on the head gate_report reads (merge-hold itself never counts)."""
    rows = plan["selected"] + plan["excluded"]
    return sorted({row["workflow"] for row in rows if row.get("workflow")} - {GATE_WORKFLOW}
                  - unselected_workflows(plan))


def gated_workflows(plan):
    """Workflows with a gate GitHub may start: a running run of one must finish, because jobs
    waiting on `needs` or a runtime matrix may not be listed yet."""
    return {row["workflow"] for row in plan["selected"] + plan["excluded"]
            if row.get("class") in SELECTABLE
            and row.get("reason") not in ("event-not-applicable", "condition-false")} - unselected_workflows(plan)


def runs_open(token, repo, pull, head_sha, plan, queue_branch=None):
    """True while a gated workflow still runs for this head or an expected one has no run yet.

    One run listing (usually one page) per poll instead of a full gate_report, so a
    positive wait budget stays far below the GITHUB_TOKEN rate limit. Only the wait
    uses it; the decision is always a full gate_report. A failed read counts as open:
    the wait goes on and the next full report decides, so a transient API error
    neither ends the wait nor fails the job. queue_branch binds runs as in run_matches.
    """
    try:
        newest = newest_gate_runs(token, repo, pull, head_sha, plan, queue_branch)
    except (OSError, ValueError, TypeError) as error:
        # A run without a start or creation time also lands here: the wait goes on and the
        # next full report (at the latest at the deadline) fails closed on it.
        print(f"::warning::merge-hold wait poll failed ({error}); still waiting", file=sys.stderr)
        return True
    return bool(open_gates(newest, plan))


def newest_gate_runs(token, repo, pull, head_sha, plan, queue_branch=None):
    """The newest matching run of each gated workflow for this head, by path (one run listing); raise on doubt."""
    workflows = gated_workflows(plan) - {GATE_WORKFLOW}
    event = "pull_request" if queue_branch is None else "merge_group"
    url = f"{API}/repos/{repo}/actions/runs?head_sha={head_sha}&event={event}"
    runs = [run for run in fetch_listing(token, url, "workflow_runs")
            if run.get("path") in workflows and run_matches(run, repo, pull, head_sha, queue_branch)]
    newest = {}
    for run in runs:  # the newest run decides, as in gate_report; a superseded open run does not count
        order = run_order(run)  # every counted run must be orderable, the first one too
        if run["path"] not in newest or order > run_order(newest[run["path"]]):
            newest[run["path"]] = run
    return newest


def open_gates(newest, plan):
    """The workflows whose newest gate run is open, or whose expected gate has no run."""
    return ({workflow for workflow, run in newest.items() if run.get("status") != "completed"}
            | {row["workflow"] for row in expected_gates(plan)} - newest.keys())


def discover_unlisted_runs(token, repo, head_sha, listed):
    """Use Actions checks only to locate run IDs. Never follow a check URL or trust its verdict."""
    url = f"{API}/repos/{repo}/commits/{head_sha}/check-runs?app_id={ACTIONS_APP_ID}&filter=all"
    pattern = re.compile(rf"https://github\.com/{re.escape(repo)}/actions/runs/([1-9][0-9]*)/job/([1-9][0-9]*)")
    suites = {}
    for check in fetch_listing(token, url, "check_runs", discovery=True):
        match = pattern.fullmatch(check.get("details_url") or "")
        suite = (check.get("check_suite") or {}).get("id")
        if (not match or (check.get("app") or {}).get("id") != ACTIONS_APP_ID
                or check.get("head_sha") != head_sha or check.get("id") != int(match[2])
                or type(suite) is not int or suite <= 0):
            raise ValueError("unbound Actions check during workflow discovery")
        run_id = int(match[1])
        if suites.setdefault(run_id, suite) != suite:
            raise ValueError("inconsistent Actions check suites for one run")
    indexed = {run["id"]: run for run in listed}
    if len(suites.keys() - indexed.keys()) > MAX_UNLISTED_RUNS:
        raise ValueError("too many unlisted Actions runs to verify")
    for run_id, suite in sorted(suites.items()):
        run = indexed.get(run_id)
        if run is None:
            run = call(token, f"{API}/repos/{repo}/actions/runs/{run_id}")
        if (run.get("id") != run_id or run.get("head_sha") != head_sha
                or type(run.get("check_suite_id")) is not int or run["check_suite_id"] != suite):
            raise ValueError("Actions run does not match its check suite")
        if run_id not in indexed:
            yield run


def incomplete_pr_identity(run, pull):
    """Only a potentially applicable run needs the full pull request binding."""
    def named(value):
        return isinstance(value, str) and bool(value.strip())

    if not named(run.get("path")) or not named(run.get("event")):
        return True
    if run["event"] != "pull_request":
        return False
    source = (run.get("head_repository") or {}).get("full_name")
    # A fork can share the SHA and have no PR list. It cannot supply this head's evidence.
    expected = (pull["head"].get("repo") or {}).get("full_name")
    if named(source) and named(expected) and source != expected:
        return False
    pulls = run.get("pull_requests")
    return not (type(run.get("check_suite_id")) is int and run["check_suite_id"] > 0
                and named(run.get("head_branch")) and named(run.get("head_sha"))
                and named((run.get("repository") or {}).get("full_name")) and named(source)
                and isinstance(pulls, list) and pulls
                and all(type(pr.get("number")) is int and pr["number"] > 0
                        and named((pr.get("base") or {}).get("ref")) for pr in pulls))


def same_pr_binding(listed, current, repo, pull, head_sha):
    """A new attempt may change the result, never the workflow or its provenance."""
    if current.get("created_at") != listed.get("created_at"):
        return False
    if (listed.get("run_attempt") == current.get("run_attempt")
            and listed.get("run_started_at") != current.get("run_started_at")):
        return False
    return (current.get("path") == listed["path"]
            and current.get("check_suite_id") == listed.get("check_suite_id")
            and not incomplete_pr_identity(current, pull)
            and run_matches(current, repo, pull, head_sha))


def valid_pr_state(run):
    """A missing attempt or result cannot establish an applicable run's outcome."""
    attempt = run.get("run_attempt")
    if type(attempt) is not int or attempt < 1:
        return False
    created = run.get("created_at")
    start = run.get("run_started_at")
    for stamp in (created,) if start is None else (created, start):
        if not isinstance(stamp, str) or not re.fullmatch(
                r"[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z", stamp):
            return False
        try:
            datetime.fromisoformat(stamp)
        except ValueError:
            return False
    if start is not None and start < created:
        return False
    status, conclusion = run.get("status"), run.get("conclusion")
    if status == "completed":
        return conclusion in (*BLOCKING_CONCLUSIONS, "success", "skipped", "neutral")
    return status in ("requested", "waiting", "pending", "queued", "in_progress") and conclusion is None


def competing_order(run):
    """Creation time cannot establish the order of competing reruns."""
    if not valid_pr_state(run) or (run["run_attempt"] > 1 and not run.get("run_started_at")):
        raise ValueError("invalid competing Actions attempt or start time")
    return run_order(run)


def refresh_competitor(token, repo, pull, head_sha, run):
    """The index may predate a rerun of an otherwise superseded workflow."""
    current = call(token, f"{API}/repos/{repo}/actions/runs/{run['id']}")
    before, after = competing_order(run), competing_order(current)
    old, attempt = run["run_attempt"], current["run_attempt"]
    if (current.get("id") != run["id"] or not same_pr_binding(run, current, repo, pull, head_sha)
            or after < before or attempt < old
            or (old == attempt and run.get("status") == "completed"
                and (after != before or read_state(current) != read_state(run)))):
        raise ValueError("inconsistent Actions run during workflow ordering")
    return current


def gate_report(token, repo, pull, head_sha, plan, queue_branch=None):
    """Return (passed, pending, failed) lines for the applicable gates of this head or queue commit.

    queue_branch binds the runs to a merge-queue commit instead of pull, as in run_matches.
    """
    expected = expected_gates(plan)
    rows = plan["selected"] + plan["excluded"]
    gated = gated_workflows(plan)
    workflows = counted_workflows(plan)
    event = "pull_request" if queue_branch is None else "merge_group"
    url = f"{API}/repos/{repo}/actions/runs?head_sha={head_sha}&event={event}"
    listed = fetch_listing(token, url, "workflow_runs", discovery=queue_branch is None)
    if queue_branch is None:
        # Even a complete set of workflow paths can omit a newer failed run (#1080).
        additional = list(discover_unlisted_runs(token, repo, head_sha, listed))
        listed.extend(additional)
    candidates = {}
    passed, pending = [], []
    for run in listed:
        path = run.get("path")
        if path not in workflows:
            if queue_branch is None and (not isinstance(path, str) or not path.strip()):
                pending.append(f"run {run['id']} lacks a workflow path")
            continue
        if queue_branch is None and incomplete_pr_identity(run, pull):
            pending.append(f"run {run['id']} lacks pull request provenance")
            continue
        if run_matches(run, repo, pull, head_sha, queue_branch):
            candidates.setdefault(path, []).append(run)
    newest = {}
    if queue_branch is None:
        # A double dispatch can need almost all direct reads for ordering alone.
        refreshes = sum(len(runs) for runs in candidates.values() if len(runs) > 1)
        if len(additional) + refreshes > MAX_DISCOVERY_READS:
            raise ValueError("too many competing Actions runs to order")
    for path, runs in candidates.items():
        if queue_branch is None and len(runs) > 1:
            runs = [refresh_competitor(token, repo, pull, head_sha, run) for run in runs]
        # The newest run decides: an older success never masks a newer run.
        newest[path] = max(runs, key=run_order)
    # Fail closed: a path filter may hide only metadata, never a registered input.
    failed = [f"{row['check_name']}: its path filter hides registered input(s) "
              f"{hidden_listing(row['filter_hidden_inputs'])}, so the gate did not run"
              for row in hidden_input_rows(plan)]
    for workflow in workflows:
        wanted = [row for row in expected if row["workflow"] == workflow]
        run = newest.get(workflow)
        if run is None:
            pending += [f"{row['check_name']}: no {workflow} run for {head_sha} yet"
                        + (f"; {unknown_filter_note(plan)}" if row.get("blocked_by_filter", False) is None else "")
                        for row in wanted]
            continue
        initial = run
        where = f"run {run['id']} attempt {run.get('run_attempt')}"
        running = run.get("status") != "completed"
        # Every run's jobs are read, also a successful one without an expected gate: a job
        # with job-level continue-on-error can fail inside a run that concludes success.
        # A running run is listed too: a gate GitHub started must finish even when
        # the plan did not select it, or its later failure would go unseen.
        jobs = [job for job in fetch_listing(
            token, f"{API}/repos/{repo}/actions/runs/{run['id']}/jobs?filter=latest", "jobs")
            if job.get("run_id") == run["id"]]
        # A re-run between the two reads would pair this run state with another attempt's jobs.
        again = call(token, f"{API}/repos/{repo}/actions/runs/{run['id']}")
        # A changed winner must compete again in a fresh report, even if its own jobs passed.
        if (queue_branch is None and len(candidates[workflow]) > 1
                and (competing_order(again) != competing_order(run) or again["run_attempt"] != run["run_attempt"])):
            pending.append(f"{workflow}: {where} changed while competing runs were ordered")
            continue
        if (queue_branch is None and read_state(again) == read_state(run)
                and not same_pr_binding(run, again, repo, pull, head_sha)):
            pending.append(f"{workflow}: {where} changed its workflow binding while read")
            continue
        if read_state(again) != read_state(run):
            # The run moved on (a skipped run that completed, a new attempt). Rather than leave it
            # pending for a later merge-hold run, read its jobs once more and judge that newer state
            # only if the run held it across that read, under the requested id, and is no older than
            # the listing. A run that keeps changing or lags behind the listing stays pending.
            earlier = jobs
            jobs = [job for job in fetch_listing(
                token, f"{API}/repos/{repo}/actions/runs/{run['id']}/jobs?filter=latest", "jobs")
                if job.get("run_id") == run["id"]]
            settled = call(token, f"{API}/repos/{repo}/actions/runs/{run['id']}")
            attempt, listed = settled.get("run_attempt"), run.get("run_attempt")
            if (queue_branch is None and len(candidates[workflow]) > 1
                    and competing_order(settled) != competing_order(run)):
                pending.append(f"{workflow}: {where} changed start time while settling")
                continue
            if (read_state(settled) != read_state(again) or settled.get("id") != run["id"]
                    or settled.get("head_sha") != run.get("head_sha")
                    or not (type(attempt) is int and type(listed) is int and attempt >= listed)):
                pending.append(f"{workflow}: {where} changed while it was read (now attempt "
                               f"{again.get('run_attempt')}, {again.get('status')}); re-run merge-hold")
                continue
            # A completed attempt never runs again or changes its conclusion, and a running one gains
            # a conclusion only when it completes: a same-attempt re-read that says otherwise
            # contradicts the listing, and judging it could skip the conclusion cross-check.
            if attempt == listed and (
                    (run.get("status") == "completed" and settled.get("status") != "completed")
                    or (run.get("status") == "completed" and settled.get("conclusion") != run.get("conclusion"))
                    or (settled.get("status") != "completed" and settled.get("conclusion") != run.get("conclusion"))):
                pending.append(f"{workflow}: {where} was listed {run.get('status')} ({run.get('conclusion')}) "
                               f"but re-read as {settled.get('status')} ({settled.get('conclusion')}) in the "
                               "same attempt; re-run merge-hold")
                continue
            # Both reads around the replacement jobs must keep the original PR binding.
            if queue_branch is None and not all(same_pr_binding(run, item, repo, pull, head_sha)
                                                for item in (again, settled)):
                pending.append(f"{workflow}: run {run['id']} attempt {attempt} no longer matches "
                               f"{head_sha} when read again; re-run merge-hold")
                continue
            # Judge the settled record as a whole, never fields of the stale listing.
            run = settled
            where = f"run {run['id']} attempt {run.get('run_attempt')}"
            # The settled record replaces the listed one, so it must keep the listing's binding
            # (run_matches: pull request, or merge_group queue commit); otherwise it never counts.
            # Deliberately unconditional, on pull_request and merge_group alike, and on top of the
            # id and attempt checks above: stricter than either alone, it can only turn a count
            # into a Pending line (fail-closed).
            if not run_matches(run, repo, pull, head_sha, queue_branch):
                pending.append(f"{workflow}: {where} no longer matches {head_sha} when read again; "
                               "re-run merge-hold")
                continue
            running = run.get("status") != "completed"
            # A job the first read listed for the judged attempt, or without an integer attempt (a
            # failed unregistered or continue-on-error job too), must still be listed by the second
            # read, and a completed one with the same status, conclusion and name (a renamed failed
            # gate could otherwise pass as another check). A job that completes between the reads is
            # the normal settle. Jobs of an older attempt are not compared.
            kept = {job["id"]: job for job in jobs}
            ours = [job for job in earlier
                    if type(job.get("run_attempt")) is not int or job["run_attempt"] == attempt]
            dropped = [job for job in ours if job["id"] not in kept]
            changed = [job for job in ours if job["id"] in kept and job.get("status") == "completed"
                       and (kept[job["id"]].get("status"), kept[job["id"]].get("conclusion"),
                            kept[job["id"]].get("name")) != ("completed", job.get("conclusion"), job.get("name"))]
            # Jobs of a newer attempt in the first read: the run went back to an older record.
            newer = sorted({job["run_attempt"] for job in earlier
                            if type(job.get("run_attempt")) is int and job["run_attempt"] > attempt})
            if newer:
                pending.append(f"{workflow}: {where} first listed jobs of a newer attempt "
                               f"({', '.join(map(str, newer))}) than the one it settled on; re-run merge-hold")
            if dropped:
                pending.append(f"{workflow}: {where} dropped job(s) "
                               f"{', '.join(str(job.get('name')) for job in dropped)} between two reads; "
                               "re-run merge-hold")
            if changed:
                pending.append(f"{workflow}: {where} changed the completed record of job(s) "
                               f"{', '.join(str(job.get('name')) for job in changed)} between two reads; "
                               "re-run merge-hold")
            if newer or dropped or changed:
                continue
        # Bind the jobs to the judged attempt: `filter=latest` can lag behind the run record or
        # run ahead of it. A partial "re-run failed jobs" passes when GitHub lists the carried-over
        # jobs with the new run_attempt, as it did in three sampled runs on 26 November 2026
        # (45644765624, 45649628788, 45629883279; observed, not documented); a carried-over job
        # under its old attempt stays pending here. A bool or float is no attempt.
        if type(run.get("run_attempt")) is not int or any(
                type(job.get("run_attempt")) is not int or job["run_attempt"] != run["run_attempt"]
                for job in jobs):
            pending.append(f"{workflow}: {where} listed jobs of another attempt; re-run merge-hold")
            continue
        if queue_branch is None and not all(valid_pr_state(item) for item in (initial, again, run)):
            pending.append(f"{workflow}: {where} has incomplete or inconsistent attempt evidence")
            continue
        # A blocking run conclusion needs a listed job that explains it, in any class (an advisory
        # failure does): `filter=latest` can omit the failed job, so the listed ones say too little.
        conclusion = run.get("conclusion")
        if not running and conclusion in BLOCKING_CONCLUSIONS and not any(
                job.get("conclusion") in BLOCKING_CONCLUSIONS for job in jobs):
            if jobs:
                pending.append(f"{workflow}: {where} concluded {conclusion} but lists no such job; "
                               "re-run merge-hold; if it persists, re-run that workflow run")
            else:
                # Failed, not Pending: a run without any job (startup_failure, or cancelled before a
                # job started) ran no gate, re-running merge-hold cannot change that, and the loop below
                # already fails such a run that has an expected gate ("missing from"). This applies to
                # every counted workflow, trigger-only and advisory-only too: an unregistered or omitted
                # failed job of such a run would otherwise pass. Two other causes reach this line: a
                # jobs listing that lags behind a run with jobs (a merge-hold re-run clears it), and a
                # run cancelled by concurrency without any job that wins run_order's same-second tie by
                # its higher id (materiaal-probe, 1 in its last 300 pull_request runs on 26 November
                # 2026); a re-run of that workflow run or the next pull request event clears that one,
                # a merge-hold re-run does not.
                failed.append(f"{workflow}: {where} concluded {conclusion}, but GitHub listed no job for it; "
                              "re-run merge-hold if the jobs listing lagged, or re-run that workflow run (or "
                              "push a new head) if it ended before any job started")
        if running and workflow in gated:
            pending.append(f"{workflow}: {where} is still {run.get('status')}; its gates must finish, "
                           "including jobs GitHub has not created yet")
        claimed = set()
        for row in wanted:
            found = [job for job in jobs if job_matches(row, job)]
            claimed.update(job["id"] for job in found)
            if not found and running:
                pending.append(f"{row['check_name']}: not started yet in {where}, which is {run.get('status')}")
            elif not found:
                failed.append(f"{row['check_name']}: missing from {where} ({workflow})")
            elif any(job.get("status") != "completed" for job in found):
                pending.append(f"{row['check_name']}: still running in {where}")
            elif all(job.get("conclusion") == "success" for job in found) and (
                    len(found) == 1 or (row.get("variant") == "*" and not running)):
                passed.append(f"{row['check_name']}: success in {where}")
            elif row.get("variant") == "*" and running and all(job.get("conclusion") == "success" for job in found):
                # A runtime matrix may still create variants: neither a pass nor a failure yet.
                pending.append(f"{row['check_name']}: {len(found)} variant(s) succeeded so far in {where}, "
                               f"which is {run.get('status')}")
            else:
                outcome = ", ".join(sorted({str(job.get("conclusion")) for job in found}))
                failed.append(f"{row['check_name']}: {outcome} in {where} ({workflow})")
        for job in jobs:
            # A rendered runtime-matrix name inherits its template row's class.
            klass = next((row["class"] for row in rows if row.get("workflow") == workflow
                          and row.get("check_name") and job_matches(row, job)), "unregistered")
            if job["id"] in claimed or klass not in SELECTABLE + ("unregistered",):
                continue
            if job.get("status") != "completed":
                pending.append(f"{job.get('name')}: {job.get('status')} in {where} ({workflow}); "
                               "not expected by the plan, but a started gate must finish")
            elif job.get("conclusion") in BLOCKING_CONCLUSIONS:
                failed.append(f"{job.get('name')}: {job.get('conclusion')} in {where} ({workflow}); "
                              "not expected by the plan, but a failed gate is never ignored")
    return passed, pending, failed


def pull_request_gates(token, repo, number, head_sha):
    """Return (passed, lines) for the applicable gates of one pull request head."""
    pull = call(token, f"{API}/repos/{repo}/pulls/{number}")
    if pull["head"]["sha"] != head_sha:
        raise ValueError(f"the pull request head moved to {pull['head']['sha']}; its own run decides")
    base, tested, ref = os.environ["BASE_SHA"], os.environ["TESTED_SHA"], pull["base"]["ref"]
    for label, sha in (("base", base), ("tested", tested)):
        if not SHA.fullmatch(sha):
            raise ValueError(f"{label} SHA is missing or malformed")
    plan = recompute_plan(base, head_sha, tested, ref)
    check_plan(plan, base, head_sha, tested, ref)
    enforce = plan.get("policy_mode") != "shadow"
    lines = [f"Plan {plan['plan_id']}: mode {plan['mode']}"
             + (f", fallback {plan['fallback']['code']}" if plan.get("fallback") else "")
             + f", base {base}, head {head_sha}, merge commit {tested}, target {ref}."]
    contained = git("merge-base", "--is-ancestor", base, head_sha)[0]
    if contained != 0:
        # Advisory only when the head is positively not a descendant (exit 1, not a git error), the
        # policy enforces and the target lands through a merge queue: its merge_group run judges the
        # merged tree and refuses a queue commit without its base (merge_group_plan).
        if contained != 1 or not enforce or not merge_queue_required(token, repo, ref):
            return False, lines + [
                f"::error::The head {head_sha} does not contain the base tip {base}, so the gate runs did not "
                "test the tree that would merge. Update the branch; the new head is checked again."]
        lines.append(f"::notice::The head {head_sha} does not contain the base tip {base}, so the gate runs "
                     f"did not test the tree that would merge. {ref} lands only through its merge queue, whose "
                     "merge_group run re-tests the merged tree, so this is advisory here.")
    budget = min(int((plan.get("budgets") or {}).get("pull_request_wait_minutes", 0)) * 60, MAX_WAIT_SECONDS)
    deadline = time.monotonic() + budget
    fresh = False  # the last report was made after the runs were seen closed
    while True:
        passed, pending, failed = gate_report(token, repo, pull, head_sha, plan)
        if failed or not pending or time.monotonic() >= deadline:
            break
        if not runs_open(token, repo, pull, head_sha, plan):
            # A gate may have finished during the report: decide once more. Pending again
            # with nothing left running (a run that kept changing while it was read) cannot
            # resolve by waiting, so decide now.
            if fresh:
                break
            fresh = True
            continue
        while time.monotonic() < deadline:
            time.sleep(POLL_SECONDS)
            if not runs_open(token, repo, pull, head_sha, plan):
                break
        # A new attempt may start and finish during the next report: allow one refresh again.
        fresh = False
    prefix, report, tail = gate_lines(plan, passed, pending, failed)
    lines += report
    if pending and not failed:
        run = os.environ.get("GITHUB_RUN_ID", "<run id>")
        lines.append(f"{prefix}For a pull request from this repository the merge-hold re-check "
                     "(merge-hold-recheck.yml) usually re-runs this job when the pending gates "
                     "finish; a failure with only Pending lines needs no fix. If it is not re-run, "
                     "re-run it once the gates have finished "
                     f"(gh run rerun {run} --failed).")
        if any(NEVER_STARTS in line for line in pending):
            lines.append(f"{prefix}Exception: a gate with an unknown path-filter result may never start, "
                         "so waiting for it does not help; its Pending line names the remedy.")
        if any("if it persists" in line for line in pending):
            lines.append(f"{prefix}Exception: a Pending line that says \"if it persists\" may need a re-run of "
                         "that workflow run when a merge-hold re-run does not clear it.")
    lines += tail
    return (not failed and not pending) or not enforce, lines


def gate_lines(plan, passed, pending, failed):
    """(prefix, summary with Failed and Pending lines, Passed and Not-a-pass lines); shadow only warns."""
    skipped = [f"{row['check_name']}: not applicable (path filter)" for row in plan["selected"]
               if row["class"] in SELECTABLE and row.get("blocked_by_filter") is True
               and not row.get("filter_hidden_inputs")]
    prefix = "::error::" if plan.get("policy_mode") != "shadow" else "::warning::(shadow, not blocking) "
    report = [f"{len(passed)} applicable gate(s) passed; {len(skipped)} filtered out; "
              f"{len(pending)} pending; {len(failed)} failed."]
    report += [prefix + "Failed: " + line for line in failed]
    report += [prefix + "Pending: " + line for line in pending]
    return prefix, report, ["Passed: " + line for line in passed] + ["Not a pass: " + line for line in skipped]


def base_wait_seconds(base_sha):
    """merge_group wait budget from the base catalogue; the fixed maximum when it is unreadable."""
    code, text = git("cat-file", "blob", f"{base_sha}:{CATALOGUE}")
    try:
        minutes = tomllib.loads(text)["policy"]["budgets"]["merge_group_wait_minutes"] if code == 0 else None
    except (tomllib.TOMLDecodeError, KeyError, TypeError):
        minutes = None
    if not isinstance(minutes, int) or isinstance(minutes, bool) or not 0 <= minutes * 60 <= MAX_WAIT_SECONDS:
        return WAIT_SECONDS
    return minutes * 60


def pull_request_gates_passed(token, repo, pr_head, number, base_ref="main"):
    """Only a successful newest linked run passes. None signals possible branch deletion."""
    url = f"{API}/repos/{repo}/actions/runs?head_sha={pr_head}&event=pull_request"
    runs = [run for run in fetch_listing(token, url, "workflow_runs")
            if run.get("path") == GATE_WORKFLOW and run.get("head_sha") == pr_head
            and run.get("event") == "pull_request"
            and (run.get("repository") or {}).get("full_name") == repo]
    linked = [run for run in runs if lists_pull(run.get("pull_requests") or [], number, base_ref)]
    if not runs:
        return False
    newest = max(linked or runs, key=run_order)
    if newest.get("status") != "completed" or newest.get("conclusion") != "success":
        return False
    if not linked and newest.get("pull_requests") == []:
        return None
    return bool(linked)


def predecessor_landed(token, repo, head_ref, head_sha, members, node):
    """Prove that the first entry merged during the decision and only it left the open prefix."""
    pull = node["pullRequest"]
    merged = call(token, f"{API}/repos/{repo}/pulls/{pull['number']}")
    if not (merged["number"] == pull["number"] and merged["merged"] is True
            and merged["base"]["ref"] == "main" and merged["base"]["repo"]["full_name"] == repo
            and merged["head"]["sha"] == pull["headRefOid"] and merged["merge_commit_sha"] == commit_oid(node)):
        return False
    current, _ = group_members(token, repo, head_ref, head_sha)

    def identities(entries):
        # Positions can shift after a merge. Their order, not the API list order, decides.
        validate_positions(entries)
        return [(m["pullRequest"], commit_oid(m))
                for m in sorted(entries, key=lambda m: m["position"])]

    return identities(current) == identities(members)[1:]


def entry_hold_passed(token, repo, entry_commit, number):
    """True when the newest merge_group merge-hold run on the queue entry commit of a member ahead succeeded.

    The run is found with one run listing, bound as the queue-commit runs are (run_matches):
    event merge_group, head SHA entry_commit, and this repository as repository and head
    repository. The entry's own queue ref is not in the queue read and its suffix is not
    documented, so the head branch must be a queue ref of this pull request; the head SHA
    ties the run to the entry. It is then read with gate_report's rigour, in the same order:
    its jobs (filter=latest), all bound to its attempt and all successful; a re-read by id
    with the same read_state, still bound and successful; and a fresh read of the entry's
    check runs, as the walk reads them, whose merge-hold must have concluded success. Any
    disagreement between these reads (a stale listing, a run that moved on, jobs of another
    attempt, a failed check run) returns False, so the member fails closed. Up to four
    requests, one page each; the check-run read takes more pages when the entry has more
    than 100 check runs.
    """
    url = f"{API}/repos/{repo}/actions/runs?head_sha={entry_commit}&event=merge_group"
    runs = [run for run in fetch_listing(token, url, "workflow_runs")
            if run.get("path") == GATE_WORKFLOW
            and (ref := QUEUE_REF.fullmatch(f"refs/heads/{run.get('head_branch')}")) is not None
            and int(ref.group(1)) == number
            and run_matches(run, repo, None, entry_commit, run["head_branch"])]
    if not runs:
        return False
    newest = max(runs, key=run_order)
    if newest.get("status") != "completed" or newest.get("conclusion") != "success":
        return False
    jobs = [job for job in fetch_listing(
        token, f"{API}/repos/{repo}/actions/runs/{newest['id']}/jobs?filter=latest", "jobs")
        if job.get("run_id") == newest["id"]]
    again = call(token, f"{API}/repos/{repo}/actions/runs/{newest['id']}")
    attempt = again.get("run_attempt")
    return (read_state(again) == read_state(newest)  # id, attempt, status, conclusion and head, as the settle step compares
            and again.get("conclusion") == "success" and again.get("path") == GATE_WORKFLOW
            and run_matches(again, repo, None, entry_commit, newest["head_branch"])
            and type(attempt) is int and bool(jobs)
            and all(type(job.get("run_attempt")) is int and job["run_attempt"] == attempt
                    and job.get("status") == "completed" and job.get("conclusion") == "success"
                    for job in jobs)
            and (completed_runs(token, repo, entry_commit).get("merge-hold") or {}).get("conclusion") == "success")


def merge_group_plan(base_sha, head_sha):
    """The checked plan of the queue commit, made before any wait; raise on any doubt.

    BASE_SHA is the trusted base T, the commit merge-hold.yml took this file and the selector
    from: the merge base of the queue commit and protected main. merge_group.base_sha can be the
    unlanded queue commit of the entry ahead, so it is never a source of tools or catalogue; the
    diff T..queue commit covers every entry ahead as well (ADR-CI-MERGE-GROUP-SELECT-20261126).
    """
    trusted, tested = os.environ["BASE_SHA"], os.environ["TESTED_SHA"]
    for label, sha in (("trusted base", trusted), ("tested", tested), ("merge group base", base_sha)):
        if not SHA.fullmatch(sha):
            raise ValueError(f"{label} SHA is missing or malformed")
    # The checkout is TESTED_SHA: it must be this group's queue commit.
    if tested != head_sha:
        raise ValueError(f"TESTED_SHA {tested} is not the queue commit {head_sha}")
    code, merge_base = git("merge-base", head_sha, MAIN_REF)
    if code != 0 or merge_base != trusted:
        raise ValueError(f"BASE_SHA {trusted} is not the merge base ({merge_base or 'none'}) of the queue "
                         f"commit {head_sha} and {MAIN_REF}, so the base files are not protected main's")
    if trusted != base_sha and git("merge-base", "--is-ancestor", trusted, base_sha)[0] != 0:
        raise ValueError(f"the trusted base {trusted} is not an ancestor of the merge group base {base_sha}")
    if git("merge-base", "--is-ancestor", base_sha, head_sha)[0] != 0:
        raise ValueError(f"the queue commit {head_sha} does not contain the base {base_sha}")
    plan = recompute_plan(trusted, head_sha, head_sha, "main", event="merge_group")
    check_plan(plan, trusted, head_sha, head_sha, "main", event="merge_group")
    # Only the diff T..queue commit covers the entries ahead (T is an ancestor of the queue commit).
    planned = (plan.get("shas") or {}).get("merge_base")
    if planned != trusted and (planned is not None or plan["mode"] == "select"):
        raise ValueError(f"the plan diffs from {planned}, not from the trusted base {trusted}")
    return plan


def moved_base_plan(base_sha, head_sha):
    """The checked plan from protected main as it is now, or None when main has not moved or in any doubt.

    main can land an entry ahead after this check took its base and before a merge-group gate took
    its own. The gate then skips what only that landed entry selected, which the older plan still
    expects. Skips are judged against the newest base; a check that started now would use the same.
    """
    old = os.environ["BASE_SHA"]
    try:
        if git("fetch", "--no-tags", "--quiet", "origin", f"+refs/heads/main:{MAIN_REF}")[0] != 0:
            return None
        code, base = git("merge-base", head_sha, MAIN_REF)
        if code != 0 or base == old:
            return None
        os.environ["BASE_SHA"] = base
        return merge_group_plan(base_sha, head_sha)
    except (KeyError, ValueError, TypeError, AttributeError, OSError, subprocess.SubprocessError) as exc:
        os.environ["BASE_SHA"] = old
        print(f"::warning::merge-hold keeps its plan from {old}: {exc}", file=sys.stderr)
        return None

def rust_scan(plan, trusted, head_sha):
    """(may the Rust scan of this queue commit be left out, the reason in one line).

    Judges the whole merge group: the diff T..queue commit holds every entry ahead as well. The pull
    request scan and the scan of main after the merge always run. Any doubt runs the scan.
    """
    if plan.get("mode") != "select":
        return False, f"Rust scan runs: the plan is {plan.get('mode')}, not a selection."
    try:
        code, listing = git("diff", "--no-ext-diff", "--no-textconv", "--no-renames", "--name-status", "-z",
                            trusted, head_sha)
    except (OSError, ValueError, subprocess.SubprocessError):
        code, listing = 1, ""
    fields = listing.rstrip("\0").split("\0")
    statuses, paths = fields[::2], fields[1::2]
    if code != 0 or len(statuses) != len(paths) or not paths or set(statuses) - {"A", "M", "D"}:
        return False, "Rust scan runs: the changed files of this merge group could not be listed."
    relevant = [path for path in paths
                if RUST_SCAN_INPUT.fullmatch(path) or not RUST_SCAN_UNAFFECTED.fullmatch(path)]
    if relevant:
        return False, (f"Rust scan runs: {len(relevant)} of {len(paths)} changed files can affect it: "
                       f"{hidden_listing(relevant)}.")
    return True, (f"Rust scan left out: none of the {len(paths)} changed files of this merge group can affect it "
                  f"({hidden_listing(paths)}). The pull request scan ran and main is scanned after the merge.")


def queue_ref():
    """(queue commit, queue ref, its QUEUE_REF match) of this merge_group run; raise unless it targets main."""
    head_sha = os.environ["MERGE_GROUP_HEAD_SHA"]
    if os.environ["MERGE_GROUP_BASE_REF"] != "refs/heads/main":
        raise ValueError("merge group does not target main")
    head_ref = os.environ["MERGE_GROUP_HEAD_REF"]
    match = QUEUE_REF.fullmatch(head_ref)
    if not match or not SHA.fullmatch(head_sha):
        raise ValueError(f"unexpected merge group ref {head_ref!r} or SHA {head_sha!r}")
    return head_sha, head_ref, match


def merge_group_skip(workflow):
    """The merge-group gate (PR B of ADR-CI-MERGE-GROUP-SELECT-20261126): may `workflow` skip its jobs?

    True only when the checked plan that merge_group_hold makes for this queue commit, from the
    trusted base T and with the same inputs (queue_ref, merge_group_plan), leaves the workflow out
    (unselected_workflows): merge-hold then neither awaits nor judges it, so skipping its jobs
    hides no gate merge-hold expects. Any doubt raises; .github/actions/merge-group-gate then runs
    every job. merge-hold judges independently either way: a skipped gate it expects blocks.
    """
    head_sha, _, _ = queue_ref()
    plan = merge_group_plan(os.environ["MERGE_GROUP_BASE_SHA"], head_sha)
    if workflow == RUST_SCAN:
        skip, reason = rust_scan(plan, os.environ["BASE_SHA"], head_sha)
        print(f"::notice::{reason}")
        return skip
    return workflow != GATE_WORKFLOW and workflow in unselected_workflows(plan)


def merge_group_hold(token, repo):
    """Return (passed, lines) for the gates of the queue commit and every pull request in the group.

    Time budget. The clock starts here, before the plan. B is the trusted base catalogue's
    merge_group budget (0 to MAX_WAIT_SECONDS, 80 min), P the time up to the wait
    (the plan, up to three git checks of the trusted base and the catalogue read: at most
    SELECTOR_TIMEOUT plus four git calls of at most 120 s each, 18 min), R =
    DECISION_RESERVE_SECONDS (3 min). The wait
    gets B - P - R. It checks its deadline after each poll, so it ends at most one
    POLL_SECONDS sleep plus one poll past it, and makes one poll even when
    B - P - R <= 0. Up to that last poll this script, not the job, therefore takes at
    most max(B - R + POLL_SECONDS, P) <= max(78, 18) = 78 min, for every catalogue budget;
    the workflow steps before the script are outside this clock.

    Assumption, not a proof: the last poll, the decision after the wait and the
    workflow steps before this script together take at most about 12 minutes, the
    90-minute job timeout (merge-hold.yml timeout-minutes) less those 78 minutes.
    Counted one page each, the decision makes one run listing and two requests per
    counted run of the queue commit (its jobs and a re-read; four for a run that moved
    on and is read again), one GraphQL query for the members, and per member four
    (labels, two trees, its pull_request merge-hold) plus one for the comments of a
    labelled member, or four (entry_hold_passed) for a lifted member ahead; a labelled
    member is never lifted, and this group's own entry never is. For N counted runs and
    M members that is 2 + 2N + 4M requests with no member lifted, at most 4N + 8M - 1
    before reconciliation. A detached run at position one adds at most two reads
    (the merged pull request and the remaining queue).
    In an ordinary queue every member ahead but the first is lifted (its entry also
    carries the entries before it), which gives 2 + 2N + 8M - 8 for M >= 2. A poll
    makes three requests (this commit's check runs, the queue, its run listing) plus
    one per entry walked, and the last poll may itself make a full gate report,
    1 + 2N to 1 + 4N, when a new failure trigger appears that the report does not
    count (an advisory check-run failure, for example); the decision then makes its
    own. With the 24 gate workflows besides merge-hold that have a merge_group trigger
    (26 November 2026) and five members, the last poll (one entry walked) and the
    decision make about 86 requests in an ordinary queue and about 240 at worst, so
    the 12 minutes, less the steps before the script, need under about 8 s per request
    on average, under about 3 s at worst. A check-run read of a queue commit with
    more than 100 check runs takes more pages. Each blocking socket read in call()
    times out after 20 s, so a single request has no hard ceiling and the assumption
    can fail; the job timeout then stays the fail-closed backstop. In the usual case
    (quick polls, a decision within R) the script's total stays within
    max(B, P) + R, 83 min.
    """
    start = time.monotonic()
    head_sha, head_ref, match = queue_ref()
    base_sha, trusted = os.environ["MERGE_GROUP_BASE_SHA"], os.environ["BASE_SHA"]
    plan = merge_group_plan(base_sha, head_sha)
    budget = base_wait_seconds(trusted)
    branch = head_ref.removeprefix("refs/heads/")
    # Decide last: a pass reads the gates, labels, comments and conversations only after this group's
    # checks and gate runs and every entry ahead (which merge first) have finished.
    while True:
        early = wait_for_checks(token, repo, head_sha, int(match.group(1)), plan, branch,
                                budget - (time.monotonic() - start) - DECISION_RESERVE_SECONDS)
        # A gate that already failed ended the wait: that full report decides, as the final one would.
        passed_gates, pending, failed = early or gate_report(token, repo, None, head_sha, plan, queue_branch=branch)
        # Only skips can come from a newer base than this plan's; the base moves forward, so this ends.
        # GitHub lists a skipped matrix job once, under its template name: its variants are then missing.
        if not failed or not all(": skipped in run " in line or ": missing from run " in line for line in failed):
            break
        if (moved := moved_base_plan(base_sha, head_sha)) is None:
            break
        plan, trusted = moved, os.environ["BASE_SHA"]
    _, report, tail = gate_lines(plan, passed_gates, pending, failed)
    enforce, clean = plan.get("policy_mode") != "shadow", not failed and not pending
    ok = clean or not enforce
    members, reviewed = group_members(token, repo, head_ref, head_sha, review=True)
    # The rule's answer for this base; the scan job may have used a newer base and prints its own reason.
    lines = [f"Rule at base {trusted[:9]}, the job CodeQL Advanced (rust) shows what it did: "
             f"{rust_scan(plan, trusted, head_sha)[1]}"]
    for node in members:
        pull, entry_commit = node["pullRequest"], node["headCommit"]["oid"]
        number, pr_head = pull["number"], pull["headRefOid"]
        passed, message, labels = pull_request_hold(token, repo, number, pr_head)
        # GitHub's own rule on conversations is applied when a pull request enters the queue, not later.
        # Only this group's own pull request: one ahead was judged by its own merge-hold and lands anyway.
        # shortcut: the newest 100 conversations; read more pages when a pull request ever has more.
        if entry_commit == head_sha:
            threads = reviewed["reviewThreads"]["nodes"]
            if not isinstance(threads, list):
                raise ValueError("invalid review thread listing")
            waiting = sum(thread["isResolved"] is not True for thread in threads)
            if passed and waiting:
                passed, message = False, (f"{waiting} review conversation(s) not resolved. Answer and resolve them, "
                                          "then queue this pull request again.")
        # A released hold covers only the tree it ran on, so this PR's own queue
        # entry (the commit main becomes when it merges) must land that tree. An
        # unheld member may land another tree only when the enforced queue-commit
        # report above is clean. For this group's own entry that report judges the
        # landing tree itself. A member ahead lands tree(E) of its own entry E,
        # which this report does not judge, so E's own merge-hold must have passed
        # (it judged the gates on E), with every read of it agreeing (entry_hold_passed);
        # the ruleset's "Only merge non-failing pull
        # requests" setting (the merge-queue rule must enable it) keeps E from
        # merging without it.
        same_tree = tree(token, repo, entry_commit) == tree(token, repo, pr_head)
        if passed and LABEL in labels and not same_tree:
            passed, message = False, (
                f"Acceptance for {pr_head} covers its own tree, but its queue entry "
                f"{entry_commit} lands a different tree. Update the branch and re-release, "
                "or let the pull requests ahead merge first.")
        elif passed and not same_tree and not (enforce and clean):
            passed, message = False, (
                f"The applicable gates ran on {pr_head}, but its queue entry {entry_commit} lands a "
                "different tree, and the queue-commit gate report is not an enforced clean pass, so it does "
                "not cover that tree. Update the branch.")
        elif passed:
            verdict = pull_request_gates_passed(token, repo, pr_head, number)
            # A deleted branch can detach the run after the queue read. Never count that
            # run. Reconcile only an exact landing, as for MERGED in group_members.
            if (verdict is None and enforce and clean and entry_commit != head_sha and node["position"] == 1
                    and predecessor_landed(token, repo, head_ref, head_sha, members, node)):
                message = f"Already merged into main at {entry_commit}."
            elif not verdict:
                passed, message = False, (
                    f"No successful pull_request merge-hold verified the applicable gates on {pr_head}.")
        if passed and not same_tree and entry_commit != head_sha and not entry_hold_passed(
                token, repo, entry_commit, number):
            passed, message = False, (
                f"Its queue entry {entry_commit} lands a tree other than {pr_head}'s, which this group's "
                f"queue-commit gate report does not judge, and no successful merge_group merge-hold on "
                f"{entry_commit} covers it. Update the branch, or let the pull requests ahead merge first.")
        ok = ok and passed
        lines.append(f"#{number}: " + (message if passed else "::error::" + message))
    lines.append(f"Plan {plan['plan_id']}: mode {plan['mode']}"
                 + (f", fallback {plan['fallback']['code']}" if plan.get("fallback") else "")
                 + f", trusted base {trusted} (merge base with main), merge group base {base_sha}"
                 + f", queue commit {head_sha} ({branch}), target main.")
    unselected = sorted(unselected_workflows(plan) - {GATE_WORKFLOW})
    if unselected:
        lines.append(f"Not applicable, neither awaited nor judged (no selected gate): {', '.join(unselected)}.")
    return ok, lines + report + tail


def main():
    try:
        token = os.environ["GH_TOKEN"]
        repo = os.environ["REPO"]
        event = os.environ["EVENT_NAME"]
        if event == "pull_request":
            number = int(os.environ["PR_NUMBER"])
            passed, message, _ = pull_request_hold(token, repo, number, os.environ["HEAD_SHA"])
            lines = [message if passed else "::error::" + message]
            gates_passed, gate_lines = pull_request_gates(token, repo, number, os.environ["HEAD_SHA"])
            passed = passed and gates_passed
            lines += gate_lines
        elif event == "merge_group":
            passed, lines = merge_group_hold(token, repo)
        else:
            raise ValueError(f"unsupported event {event!r}")
    except OpenConversations as exc:
        print(f"::error::{exc}")
        return 1
    except (KeyError, IndexError, ValueError, TypeError, AttributeError, OSError,
            subprocess.SubprocessError, json.JSONDecodeError) as exc:
        print(f"::error::merge-hold could not decide ({exc}); failing closed.")
        return 1
    print("\n".join(lines))
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as handle:
            handle.write("## merge-hold\n\n" + "".join(f"- {line}\n" for line in lines))
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
