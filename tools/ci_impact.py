#!/usr/bin/env python3
"""CI impact selector for BaryonOS (phase 3: merge-hold recomputes and enforces the plan).

The selector maps the cumulative diff of a change onto the CI executions
registered in `.github/ci-impact.toml` and writes a deterministic plan. It
never runs tests and never narrows on doubt: every runtime error, missing
history, unknown path or central input yields `mode = "full"` with a
`fallback` code and exit status 0. Only usage errors exit 2.

The file is deliberately self-contained (standard library only, no imports
from `tools/`) so CI can run the trusted copy taken from the base commit
(`.github/actions/select-ci`, `.github/workflows/merge-hold.yml`). `coverage` additionally
needs PyYAML and reports drift between the catalogue and the checked-in workflows;
`coverage --strict` fails on drift and is asserted by host-quality from phase 3.
See docs/CI-CONTRACT.md.
"""

from __future__ import annotations

import argparse
import bisect
import contextlib
import functools
import glob as globmod
import hashlib
import itertools
import json
import os
import posixpath
import re
import subprocess
import sys
import tempfile
import tomllib

PLAN_SCHEMA = "baryonos.ci-impact.plan"
COVERAGE_SCHEMA = "baryonos.ci-impact.coverage"
SCHEMA_VERSION = 1
CATALOGUE_PATH = ".github/ci-impact.toml"
SELECTOR_PATH = "tools/ci_impact.py"

CLASSES = ("core", "rwa", "advisory", "manual", "operational", "publication")
SELECTABLE = ("core", "rwa")
EVENTS = ("pull_request", "merge_group", "push", "schedule", "workflow_dispatch")
FILTERED_EVENTS = ("pull_request", "push", "merge_group")
GRANULARITIES = ("variant", "job", "workflow")
POLICY_MODES = ("shadow", "enforce", "select", "full")
EVENT_POLICIES = ("select", "full", "manual")
ESCAPE_WHEN = ("always", "root")
ROOT_ONLY_DIRS = ("tests/", "benches/", "examples/", "src/bin/")
# Tool configuration cargo, rustfmt and clippy read from any ancestor directory.
REQUIRED_ALWAYS_FULL = (
    "rustfmt.toml", "**/rustfmt.toml", ".rustfmt.toml", "**/.rustfmt.toml",
    "clippy.toml", "**/clippy.toml", ".clippy.toml", "**/.clippy.toml",
    "rust-toolchain*", "**/rust-toolchain*", ".cargo/**", "**/.cargo/**")
# Ids reach Markdown summaries and check lookups; keep them to inert characters.
WORKFLOW_PATH_RE = re.compile(r"\.github/workflows/[A-Za-z0-9_][A-Za-z0-9_-]*\.ya?ml")
JOB_ID_RE = re.compile(r"[A-Za-z_][A-Za-z0-9_-]*")
VARIANT_ID_RE = re.compile(r"[A-Za-z0-9_.*-]+")
EVENT_FULL_CODES = {"merge_group": "merge-group", "push": "push-main", "schedule": "schedule"}
# Of those, merge_group alone may narrow, under policy.events.merge_group = "select" and with
# merge-hold's trusted base (ADR-CI-MERGE-GROUP-SELECT-20261126); "manual" is never allowed.
MERGE_GROUP_POLICIES = ("select", "full")
METADATA = "@metadata"
# policy.inert plus policy.core_only: only on a pull_request trigger whose workflow keeps a
# @metadata push trigger as the main backstop (#494, phase 5 C2).
NONNATIVE = "@nonnative"
ZERO_SHA = "0" * 40
SHA_RE = re.compile(r"[0-9a-f]{40}")
CITATION_RE = re.compile(r"[^:\s]+(:[1-9][0-9]*(-[1-9][0-9]*)?)?")  # a line number is allowed and ignored
ACTIVATION_RE = re.compile(r"automatic|dispatch|schedule|workflow-run|label:[^\s]+|push-branch:[^\s]+")
DEP_TABLES = ("dependencies", "dev-dependencies", "build-dependencies")
ROOT_ONLY_TARGETS = ("bin", "test", "example", "bench")

MAX_CHANGED = 5000
MAX_LISTED_PATHS = 1000
MAX_DETAIL = 20
MAX_REASONS = 3
MAX_MANIFESTS = 500
FILTER_FILE_LIMIT = 300
DEEPEN_STEPS = (64, 256, 1024, 4096)
GIT_TIMEOUT = 120

TOP_KEYS = {"schema_version", "revision", "policy", "input_sets", "crate_escape", "workflow"}
POLICY_KEYS = {"mode", "always_full", "inert", "core_only", "unrelated", "events", "budgets"}
BUDGET_KEYS = ("pull_request_wait_minutes", "merge_group_wait_minutes")
MAX_WAIT_MINUTES = 80  # below the 90-minute merge-hold job timeout
WORKFLOW_KEYS = {"path", "owner", "granularity", "events", "obligation", "trigger", "job"}
TRIGGER_KEYS = {"types", "branches", "paths", "paths_ignore", "unrelated"}
JOB_KEYS = {"id", "name", "class", "activation", "condition", "needs", "timeout_minutes",
            "max_parallel", "cargo", "input_sets", "inputs", "evidence", "ruleset_required", "variant"}
VARIANT_KEYS = {"id", "check_name", "matrix", "dynamic", "cargo", "input_sets", "inputs", "evidence"}
ESCAPE_KEYS = {"crate", "when", "inputs", "evidence"}


class Full(Exception):
    """A reason that forces mode=full; `detail` lists at most MAX_DETAIL items."""

    def __init__(self, code, detail=()):
        super().__init__(code)
        self.code = code
        self.detail = list(detail)[:MAX_DETAIL]


# ---------------------------------------------------------------- globs

@functools.lru_cache(maxsize=None)
def _glob_regex(pattern):
    regex, i = "", 0
    while i < len(pattern):
        if pattern.startswith("**/", i) and (i == 0 or pattern[i - 1] == "/"):
            regex += "(?:.*/)?"  # zero or more whole directories, as in GitHub's '**/README.md'
            i += 3
        elif pattern.startswith("**", i):
            regex += ".*"
            i += 2
        elif pattern[i] == "*":
            regex += "[^/]*"
            i += 1
        else:
            regex += re.escape(pattern[i])
            i += 1
    # DOTALL: a control character in a path must not escape a '**' match.
    return re.compile(regex, re.DOTALL)


def github_path_filter_matches(pattern, path):
    """Match GitHub path-filter globs: '*' stays within a segment, '**' spans."""
    return _glob_regex(pattern).fullmatch(path) is not None


def trigger_globs(value, policy):
    """Expand a recorded path filter: @metadata is policy.inert, @nonnative adds policy.core_only."""
    if value == METADATA:
        return list(policy.get("inert", []))
    if value == NONNATIVE:
        return list(policy.get("inert", [])) + list(policy.get("core_only", []))
    return value


def unrelated_globs(spec, policy):
    """Paths of parts this workflow does not build: its pull_request filter skips them too, and the
    merge queue does not (ADR-CI-PR-SELECTION-20261223)."""
    sets = policy.get("unrelated", {})
    return [pattern for name in spec.get("unrelated", []) for pattern in sets.get(name, [])]


def nonnative_overlaps(policy):
    """core_only and always_full patterns of which one names a path the other matches.

    Matching each pattern as a literal path catches containment either way; a partial
    overlap, a directory with `**/Cargo.lock`, is left to the tracked-path test."""
    full, core = policy.get("always_full", []), policy.get("core_only", [])
    if not (_list_of_str(full) and _list_of_str(core)):
        return []
    return sorted({f"{c} ~ {a}" for c in core for a in full
                   if github_path_filter_matches(c, a) or github_path_filter_matches(a, c)})


def first_match(patterns, path):
    for pattern in patterns:
        if github_path_filter_matches(pattern, path):
            return pattern
    return None


def pull_request_filter_blocked(catalogue, changed, policy):
    """The workflows whose own pull_request path filter certainly keeps them from starting for
    this diff (merge_group select plans, ADR-CI-MERGE-GROUP-SELECT-20261126). Its `unrelated` sets
    do not count here: the queue still runs what only a pull request may skip.

    Any doubt leaves a workflow out, so merge-hold still awaits and judges it: no pull_request
    trigger, no path filter, a negated pattern, or no or too many changed paths.
    """
    if not changed or len(changed) > FILTER_FILE_LIMIT:
        return []
    blocked = []
    for workflow in catalogue.get("workflow", []):
        spec = workflow.get("trigger", {}).get("pull_request")
        if "pull_request" not in workflow.get("events", []) or not isinstance(spec, dict):
            continue
        if "paths" in spec and "paths_ignore" not in spec:
            patterns = list(spec["paths"])
            starts = any(first_match(patterns, path) for path in changed)
        elif "paths_ignore" in spec and "paths" not in spec:
            patterns = list(trigger_globs(spec["paths_ignore"], policy))
            starts = not all(first_match(patterns, path) for path in changed)
        else:
            continue
        if not any(str(pattern).startswith("!") for pattern in patterns) and not starts:
            blocked.append(workflow["path"])
    return sorted(blocked)


def glob_problem(pattern):
    if not isinstance(pattern, str) or not pattern:
        return "empty or non-string glob"
    if pattern.startswith(("/", "!")) or "\\" in pattern:
        return "leading '/', '!' or a backslash"
    if any(part in ("..", ".") for part in pattern.split("/")):
        return "'.' or '..' segment"
    if any(char in pattern for char in "?[]+"):
        # GitHub gives these meaning; the matcher here models only '*' and '**'.
        return "unsupported glob syntax ('?', '[', ']' or '+')"
    return None


# ---------------------------------------------------------------- git

def _git_env():
    env = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
    env.update(GIT_TERMINAL_PROMPT="0", LC_ALL="C")
    return env


def git(repo, *args, timeout=GIT_TIMEOUT):
    """Run git; return (returncode, stdout bytes). Never raises on a git failure."""
    try:
        result = subprocess.run(["git", "-C", repo, *args], capture_output=True,
                                env=_git_env(), timeout=timeout, check=False)
    except subprocess.TimeoutExpired:
        return 124, b""
    return result.returncode, result.stdout


def git_blob(repo, sha, path):
    """Blob bytes, or None when `path` is absent at `sha`. A git error is never absence."""
    code, out = git(repo, "cat-file", "blob", f"{sha}:{path}")
    if code == 0:
        return out
    code, listing = git(repo, "ls-tree", "-z", "--full-tree", sha, "--", path)
    if code == 0 and not listing:
        return None
    raise Full("git-read-failed", [f"{sha}:{path}"])


def has_commit(repo, sha):
    return git(repo, "cat-file", "-e", f"{sha}^{{commit}}")[0] == 0


def is_ancestor(repo, older, newer):
    return git(repo, "merge-base", "--is-ancestor", older, newer)[0] == 0


def fetch(repo, *args):
    return git(repo, "fetch", "--no-tags", "--no-recurse-submodules", "--quiet",
               "origin", *args)[0] == 0


def blob_id(data):
    """Git blob id of bytes, without calling git."""
    return hashlib.sha1(b"blob %d\0" % len(data) + data).hexdigest()


# ---------------------------------------------------------------- job conditions

UNKNOWN = object()  # a value the evaluator cannot know for this event
CONDITION_TOKEN_RE = re.compile(
    r"\s*(?:(?P<op>&&|\|\||==|!=|!|\(|\))|'(?P<str>[^']*)'|(?P<name>[A-Za-z_][A-Za-z0-9_.-]*))")
SELECT_OUTPUT = "needs.select.outputs."
# PR B of ADR-CI-MERGE-GROUP-SELECT-20261126: the merge-group gate of a workflow and its wiring.
GATE_JOB = "merge-group-gate"
GATE_CONDITION = "${{ github.event_name == 'merge_group' || github.event_name == 'push' }}"
GATE_RUNS = ("!cancelled() && (needs.merge-group-gate.result != 'success' "
             "|| needs.merge-group-gate.outputs.run != 'false')")


def _condition_tokens(text):
    tokens, index, text = [], 0, text.strip()
    while index < len(text):
        match = CONDITION_TOKEN_RE.match(text, index)
        if match is None or match.end() == index:
            return None
        index = match.end()
        if match.group("op"):
            tokens.append(("op", match.group("op")))
        elif match.group("str") is not None:
            tokens.append(("str", match.group("str")))
        elif match.group("name"):
            tokens.append(("name", match.group("name")))
    return tokens


def _truth(value):
    if value is UNKNOWN:
        return UNKNOWN
    if value is None:
        return False
    return bool(value)


def condition_value(condition, event, selection=True):
    """Evaluate a job `if` for one event: True, False or None when it cannot be decided.

    shortcut: a deliberately small subset, not a GitHub expression interpreter.
    Supported: `github.event_name` compared with a string literal (case-insensitive,
    as GitHub compares strings), `inputs.<name>` as a truth value (null outside
    workflow_dispatch), `needs.select.outputs.<key>` compared with a literal (the
    phase-4 selection output: 'true' exactly when the plan selects the job; the
    `selection` argument supplies that answer), `!`, `&&`, `||` and parentheses,
    optionally wrapped in `${{ }}`. Status functions, other contexts and function
    calls give None, so a caller must never rely on them. job_runs first reduces the
    merge-group gate wiring (gate_wiring) to the job's own condition.
    """
    if not isinstance(condition, str):
        return True if condition is None else None
    text = condition.strip()
    if not text:
        return True
    if text.startswith("${{") and text.endswith("}}"):
        text = text[3:-2]
    if "${{" in text:
        return None
    tokens = _condition_tokens(text)
    if not tokens:
        return None
    position = [0]

    def peek():
        return tokens[position[0]] if position[0] < len(tokens) else (None, None)

    def take():
        token = peek()
        position[0] += 1
        return token

    def atom():
        kind, value = take()
        if kind == "op" and value == "(":
            result = disjunction()
            if take() != ("op", ")"):
                raise ValueError("unbalanced")
            return result
        if kind == "op" and value == "!":
            truth = _truth(atom())
            return UNKNOWN if truth is UNKNOWN else not truth
        if kind == "str":
            return value
        if kind == "name":
            if peek() == ("op", "("):
                raise ValueError("function call")
            if value == "github.event_name":
                return event
            if value.startswith("inputs."):
                return UNKNOWN if event == "workflow_dispatch" else None
            if value.startswith(SELECT_OUTPUT):
                return UNKNOWN if selection is None else ("true" if selection else "false")
            if value in ("true", "false"):
                return value == "true"
        raise ValueError("unsupported operand")

    def comparison():
        left = atom()
        kind, value = peek()
        if kind == "op" and value in ("==", "!="):
            take()
            right = atom()
            if left is UNKNOWN or right is UNKNOWN:
                return UNKNOWN
            if not (isinstance(left, str) and isinstance(right, str)):
                raise ValueError("only string comparisons are modelled")
            equal = left.casefold() == right.casefold()
            return equal if value == "==" else not equal
        return left

    def conjunction():
        result = _truth(comparison())
        while peek() == ("op", "&&"):
            take()
            right = _truth(comparison())
            if result is False or right is False:
                result = False
            elif result is UNKNOWN or right is UNKNOWN:
                result = UNKNOWN
        return result

    def disjunction():
        result = conjunction()
        while peek() == ("op", "||"):
            take()
            right = conjunction()
            if result is True or right is True:
                result = True
            elif result is UNKNOWN or right is UNKNOWN:
                result = UNKNOWN
        return result

    try:
        result = disjunction()
    except (ValueError, IndexError):
        return None
    if position[0] != len(tokens):
        return None
    return None if result is UNKNOWN else bool(result)


def gate_wiring(job):
    """(own condition, needs) that model a job wired below the merge-group gate, or None.

    Exactly two forms, each optionally followed by ` && (<own condition>)` inside `${{ }}`.
    A gated root needs the gate alone and has GATE_RUNS: it runs unless the gate succeeded
    and output run=false. The gate does that on merge_group only for a workflow merge-hold
    leaves out (merge_hold.merge_group_skip), and on a push only for jobs the queue passed on
    the same commit (main_repeat.proof), so the plan models it by its own condition, with no
    prerequisite. A job below a gated root has `!cancelled()` followed by
    `needs.<id>.result == 'success'` for each of its needs in order, because a skipped or
    failed gate would otherwise skip it through the implicit success() of its whole
    dependency chain; it is modelled by its own condition over its needs.
    """
    condition, needs = job.get("condition"), job.get("needs", [])
    if not (isinstance(condition, str) and condition.startswith("${{ ") and condition.endswith(" }}")
            and _list_of_str(needs) and needs):
        return None
    if needs == [GATE_JOB]:
        prefix, walk = GATE_RUNS, []
    elif GATE_JOB in needs:
        return None
    else:
        prefix = " && ".join(["!cancelled()"] + [f"needs.{need}.result == 'success'" for need in needs])
        walk = list(needs)
    text = condition[len("${{ "):-len(" }}")]
    if text == prefix:
        return None, walk
    if text.startswith(prefix + " && (") and text.endswith(")"):
        return "${{ " + text[len(prefix + " && ("):-1] + " }}", walk
    return None


def job_runs(jobs_by_id, job_id, event, selection=True, seen=()):
    """Will GitHub start this job on `event`? True, False or None (undecidable).

    A job runs when its condition holds and every `needs` prerequisite runs.
    An undecidable own condition (for example a status function such as
    `always()`, which runs a job even after a skipped prerequisite) is None
    before any prerequisite is looked at, so validate() rejects it for a gate.
    The merge-group gate wiring is modelled by gate_wiring.
    """
    job = jobs_by_id.get(job_id)
    if job is None or job_id in seen:
        return None
    wiring = gate_wiring(job)
    condition, needs = wiring if wiring else (job.get("condition"), job.get("needs", []))
    value = condition_value(condition, event, selection)
    if value is None:
        return None
    if value is False:
        return False
    for need in needs:
        upstream = job_runs(jobs_by_id, need, event, selection, seen + (job_id,))
        if upstream is False:
            return False
        if upstream is None:
            value = None
    return value


def branch_matches(patterns, ref):
    """GitHub branch filter: '*' stays within a segment, '**' spans segments."""
    name = ref[len("refs/heads/"):] if ref.startswith("refs/heads/") else ref
    return any(github_path_filter_matches(pattern, name) for pattern in patterns)


# ---------------------------------------------------------------- catalogue

def load_catalogue_text(text):
    return tomllib.loads(text)


def _list_of_str(value):
    return isinstance(value, list) and all(isinstance(item, str) for item in value)


def stem(path):
    return posixpath.splitext(posixpath.basename(path))[0]


def default_check_name(job, combination=None):
    """Rendered check-run name for a job, optionally one matrix combination."""
    name = job.get("name")
    if combination is None:
        return name if name is not None else job["id"]
    if name is not None and "${{ matrix." in name:
        return re.sub(r"\$\{\{ matrix\.(\w+) \}\}", lambda m: str(combination[m.group(1)]), name)
    values = ", ".join(_scalar_text(value) for value in combination.values())
    return f"{name if name is not None else job['id']} ({values})"


def _scalar_text(value):
    if isinstance(value, bool):
        return "true" if value else "false"
    return str(value)


def executions(catalogue):
    """Yield one record per registered execution (job or job variant)."""
    out = []
    for workflow in catalogue.get("workflow", []):
        for job in workflow.get("job", []):
            variants = job.get("variant") or [None]
            for variant in variants:
                xid = f"{stem(workflow['path'])}#{job['id']}"
                if variant is not None:
                    xid += f"/{variant['id']}"
                    check_name = variant.get("check_name", "")
                else:
                    check_name = default_check_name(job)
                out.append({"id": xid, "workflow": workflow, "job": job, "variant": variant,
                            "check_name": check_name, "class": job.get("class")})
    return out


def validate(catalogue):
    """Structural validation only: no filesystem or git access. Returns problems."""
    problems = []
    add = problems.append
    if not isinstance(catalogue, dict):
        return ["catalogue is not a table"]
    for key in sorted(set(catalogue) - TOP_KEYS):
        add(f"unknown top-level key: {key}")
    if catalogue.get("schema_version") != SCHEMA_VERSION:
        add(f"schema_version must be {SCHEMA_VERSION}")
    if not isinstance(catalogue.get("revision"), int) or isinstance(catalogue.get("revision"), bool):
        add("revision must be an integer")

    def globs(where, value, required=False):
        if value is None:
            if required:
                add(f"{where}: missing glob list")
            return
        if not isinstance(value, list):
            add(f"{where}: must be a list")
            return
        for pattern in value:
            problem = glob_problem(pattern)
            if problem:
                add(f"{where}: {pattern!r}: {problem}")

    policy = catalogue.get("policy")
    if not isinstance(policy, dict):
        add("policy table missing")
        policy = {}
    for key in sorted(set(policy) - POLICY_KEYS):
        add(f"policy: unknown key: {key}")
    if policy.get("mode") not in POLICY_MODES:
        add(f"policy.mode must be one of {', '.join(POLICY_MODES)}")
    for key in ("always_full", "inert", "core_only"):
        globs(f"policy.{key}", policy.get(key), required=True)
    unrelated = policy.get("unrelated", {})
    if not isinstance(unrelated, dict):
        add("policy.unrelated must be a table")
        unrelated = {}
    for name in sorted(unrelated):
        globs(f"policy.unrelated.{name}", unrelated[name], required=True)
        for overlap in nonnative_overlaps({**policy, "core_only": unrelated[name]}):
            add(f"policy.unrelated.{name} overlaps always_full: {overlap}")
    if isinstance(policy.get("always_full"), list):
        for pattern in REQUIRED_ALWAYS_FULL:
            if pattern not in policy["always_full"]:
                add(f"policy.always_full must include {pattern!r}")
    events = policy.get("events")
    if not isinstance(events, dict):
        add("policy.events table missing")
        events = {}
    for event in EVENTS:
        if event == "merge_group":
            if events.get(event) not in MERGE_GROUP_POLICIES:
                add(f"policy.events.{event} must be 'select' or 'full'")
        elif event in EVENT_FULL_CODES:
            if events.get(event) != "full":
                add(f"policy.events.{event} must be 'full'")
        elif event == "workflow_dispatch":
            if events.get(event) not in ("full", "manual"):
                add(f"policy.events.{event} must be 'full' or 'manual'")
        elif events.get(event) not in EVENT_POLICIES:
            add(f"policy.events.{event} must be one of {', '.join(EVENT_POLICIES)}")
    for event in sorted(set(events) - set(EVENTS)):
        add(f"policy.events: unknown event {event}")
    budgets = policy.get("budgets")
    if not isinstance(budgets, dict):
        add("policy.budgets table missing")
        budgets = {}
    for key in sorted(set(budgets) - set(BUDGET_KEYS)):
        add(f"policy.budgets: unknown key: {key}")
    for key in BUDGET_KEYS:
        value = budgets.get(key)
        if not isinstance(value, int) or isinstance(value, bool) or not 0 <= value <= MAX_WAIT_MINUTES:
            add(f"policy.budgets.{key} must be an integer from 0 to {MAX_WAIT_MINUTES}")

    input_sets = catalogue.get("input_sets", {})
    if not isinstance(input_sets, dict):
        add("input_sets must be a table")
        input_sets = {}
    for name, value in input_sets.items():
        globs(f"input_sets.{name}", value, required=True)

    escapes = catalogue.get("crate_escape", [])
    if not isinstance(escapes, list):
        add("crate_escape must be an array of tables")
        escapes = []
    for index, escape in enumerate(escapes):
        where = f"crate_escape[{index}]"
        if not isinstance(escape, dict):
            add(f"{where}: not a table")
            continue
        for key in sorted(set(escape) - ESCAPE_KEYS):
            add(f"{where}: unknown key: {key}")
        if glob_problem(escape.get("crate")) or "*" in str(escape.get("crate")):
            add(f"{where}: crate must be a plain repository directory")
        if escape.get("when") not in ESCAPE_WHEN:
            add(f"{where}: when must be 'always' or 'root'")
        globs(f"{where}.inputs", escape.get("inputs"), required=True)
        if not escape.get("inputs"):
            add(f"{where}: inputs must not be empty")
        if not _list_of_str(escape.get("evidence", [])):
            add(f"{where}: evidence must be a list of strings")

    workflows = catalogue.get("workflow")
    if not isinstance(workflows, list) or not workflows:
        add("at least one [[workflow]] is required")
        workflows = []
    seen_paths, seen_ids, seen_checks = set(), set(), {}
    uses_nonnative = False
    for windex, workflow in enumerate(workflows):
        if not isinstance(workflow, dict):
            add(f"workflow[{windex}]: not a table")
            continue
        path = workflow.get("path")
        where = f"workflow {path!r}"
        for key in sorted(set(workflow) - WORKFLOW_KEYS):
            add(f"{where}: unknown key: {key}")
        if not isinstance(path, str) or not WORKFLOW_PATH_RE.fullmatch(path):
            add(f"{where}: path must be .github/workflows/<id>.yml, id of [A-Za-z0-9_-]")
            continue
        if path in seen_paths:
            add(f"{where}: registered twice")
        seen_paths.add(path)
        if not isinstance(workflow.get("owner"), str) or not workflow.get("owner"):
            add(f"{where}: owner required")
        if workflow.get("granularity") not in GRANULARITIES:
            add(f"{where}: granularity must be one of {', '.join(GRANULARITIES)}")
        wf_events = workflow.get("events")
        if not _list_of_str(wf_events) or not wf_events or len(set(wf_events)) != len(wf_events):
            add(f"{where}: events must be a non-empty list of unique strings")
            wf_events = []
        obligation = workflow.get("obligation", [])
        if not isinstance(obligation, list) or not all(_citation_ok(c) for c in obligation):
            add(f"{where}: obligation must be a list of {{ cite = 'file', anchor = '<text on one line of it>' }}")
            obligation = []
        trigger = workflow.get("trigger", {})
        if not isinstance(trigger, dict):
            add(f"{where}: trigger must be a table")
            trigger = {}
        for event, spec in trigger.items():
            if event not in FILTERED_EVENTS:
                add(f"{where}: trigger.{event}: only {', '.join(FILTERED_EVENTS)} are recorded")
                continue
            if event not in wf_events:
                add(f"{where}: trigger.{event} without that event")
            if not isinstance(spec, dict):
                add(f"{where}: trigger.{event} must be a table")
                continue
            for key in sorted(set(spec) - TRIGGER_KEYS):
                add(f"{where}: trigger.{event}: unknown key: {key}")
            for key in ("types", "branches"):
                if key in spec and not _list_of_str(spec[key]):
                    add(f"{where}: trigger.{event}.{key} must be a list of strings")
            for pattern in spec.get("branches", []) if _list_of_str(spec.get("branches", [])) else []:
                if not pattern or pattern.startswith("!") or any(c in pattern for c in "?[]+"):
                    add(f"{where}: trigger.{event}.branches: {pattern!r}: unsupported branch pattern")
            if "paths" in spec:
                globs(f"{where}: trigger.{event}.paths", spec["paths"])
            if "paths_ignore" in spec and spec["paths_ignore"] not in (METADATA, NONNATIVE):
                globs(f"{where}: trigger.{event}.paths_ignore", spec["paths_ignore"])
            if spec.get("paths_ignore") == NONNATIVE:
                uses_nonnative = True
                push = trigger.get("push")
                # The push run on main is the post-merge backstop for a misclassified core_only path.
                if event != "pull_request" or "push" not in wf_events or not isinstance(push, dict) \
                        or push.get("paths_ignore") != METADATA \
                        or ("branches" in push and "main" not in (push["branches"] or [])):
                    add(f"{where}: trigger.{event}: {NONNATIVE} only on pull_request, with a push "
                        f"trigger on main filtered by {METADATA}")
            if "unrelated" in spec:
                known = policy.get("unrelated") if isinstance(policy.get("unrelated"), dict) else {}
                if event != "pull_request" or "merge_group" not in wf_events \
                        or spec.get("paths_ignore") not in (METADATA, NONNATIVE):
                    add(f"{where}: trigger.{event}: unrelated only on pull_request with {METADATA} or "
                        f"{NONNATIVE}, in a workflow that also runs on merge_group")
                if not _list_of_str(spec["unrelated"]) or set(spec["unrelated"]) - set(known):
                    add(f"{where}: trigger.{event}.unrelated must list sets of policy.unrelated")
            if "paths" in spec and "paths_ignore" in spec:
                add(f"{where}: trigger.{event} has both paths and paths_ignore")
        jobs = workflow.get("job")
        if not isinstance(jobs, list) or not jobs:
            add(f"{where}: at least one [[workflow.job]] is required")
            continue
        # Only string ids are compared; any other type is reported per job below.
        job_ids = [job["id"] for job in jobs if isinstance(job, dict) and isinstance(job.get("id"), str)]
        if len(set(job_ids)) != len(job_ids):
            add(f"{where}: duplicate job ids")
        graph = {}
        for job in jobs:
            if not isinstance(job, dict):
                add(f"{where}: job is not a table")
                continue
            jwhere = f"{stem(path)}#{job.get('id')}"
            for key in sorted(set(job) - JOB_KEYS):
                add(f"{jwhere}: unknown key: {key}")
            if not isinstance(job.get("id"), str) or not JOB_ID_RE.fullmatch(job["id"]):
                add(f"{where}: invalid job id {job.get('id')!r}")
                continue
            klass, activation = job.get("class"), job.get("activation")
            if klass not in CLASSES:
                add(f"{jwhere}: class must be one of {', '.join(CLASSES)}")
            if not isinstance(activation, str) or not ACTIVATION_RE.fullmatch(activation):
                add(f"{jwhere}: invalid activation {activation!r}")
            if klass in SELECTABLE and activation != "automatic":
                add(f"{jwhere}: {klass} jobs must be automatic")
            if klass == "manual" and activation == "automatic":
                add(f"{jwhere}: a manual job cannot be automatic")
            if klass == "core" and "condition" in job:
                add(f"{jwhere}: a core job must not have a condition")
            if klass == "rwa" and not obligation:
                add(f"{jwhere}: rwa requires a workflow obligation citation")
            for key in ("name", "condition"):
                if key in job and not isinstance(job[key], str):
                    add(f"{jwhere}: {key} must be a string")
            # Phase 4: a select output gates only its own job, in exactly one form; the
            # evaluator answers every select key alike and cannot model anything else.
            if isinstance(job.get("condition"), str) and SELECT_OUTPUT in job["condition"]:
                if job["condition"] != f"${{{{ needs.select.outputs.run-{job['id']} == 'true' }}}}":
                    add(f"{jwhere}: select-condition must be "
                        f"${{{{ needs.select.outputs.run-{job['id']} == 'true' }}}}")
                if "select" not in (job.get("needs") or []):
                    add(f"{jwhere}: select-condition needs the select job")
            for key in ("timeout_minutes", "max_parallel"):
                if key in job and not isinstance(job[key], (int, str)):
                    add(f"{jwhere}: {key} must be an integer or an expression string")
            if "ruleset_required" in job and not isinstance(job["ruleset_required"], bool):
                add(f"{jwhere}: ruleset_required must be a boolean")
            needs = job.get("needs", [])
            if not _list_of_str(needs):
                add(f"{jwhere}: needs must be a list of strings")
                needs = []
            for need in needs:
                if need == "merge-hold":
                    add(f"{jwhere}: no job may need merge-hold")
                elif need not in job_ids:
                    add(f"{jwhere}: needs unknown job {need}")
            graph[job["id"]] = needs
            _validate_inputs(add, jwhere, job, input_sets)
            if not _list_of_str(job.get("evidence", [])):
                add(f"{jwhere}: evidence must be a list of strings")
            variants = job.get("variant")
            if variants is not None:
                if not isinstance(variants, list) or not variants:
                    add(f"{jwhere}: variant must be a non-empty array of tables")
                    variants = []
                ids = [variant["id"] for variant in variants
                       if isinstance(variant, dict) and isinstance(variant.get("id"), str)]
                if len(set(ids)) != len(ids):
                    add(f"{jwhere}: duplicate variant ids")
                for variant in variants:
                    if not isinstance(variant, dict):
                        add(f"{jwhere}: variant is not a table")
                        continue
                    vwhere = f"{jwhere}/{variant.get('id')}"
                    for key in sorted(set(variant) - VARIANT_KEYS):
                        add(f"{vwhere}: unknown key: {key}")
                    if not isinstance(variant.get("id"), str) or not VARIANT_ID_RE.fullmatch(variant["id"]):
                        add(f"{jwhere}: invalid variant id {variant.get('id')!r}")
                    if not isinstance(variant.get("check_name"), str) or not variant.get("check_name"):
                        add(f"{vwhere}: check_name required")
                    if variant.get("dynamic", False) is not (variant.get("id") == "*"):
                        add(f"{vwhere}: id '*' if and only if dynamic = true")
                    if variant.get("dynamic") and klass in SELECTABLE and isinstance(variant.get("check_name"), str) \
                            and not re.sub(r"\$\{\{.*?\}\}", "", variant["check_name"]).strip():
                        # merge-hold matches a runtime matrix by its template; a bare template matches every job.
                        add(f"{vwhere}: a dynamic check_name of a {klass} job needs literal text")
                    matrix = variant.get("matrix", {})
                    # A runtime matrix may be one whole expression, e.g. ${{ fromJSON(...) }}.
                    if not isinstance(matrix, dict) and not (
                            variant.get("dynamic") is True and isinstance(matrix, str)):
                        add(f"{vwhere}: matrix must be a table (an expression string only when dynamic = true)")
                    _validate_inputs(add, vwhere, variant, input_sets)
                    if not _list_of_str(variant.get("evidence", [])):
                        add(f"{vwhere}: evidence must be a list of strings")
            if klass == "rwa" and not _has_inputs(job) and not (
                    variants and all(_has_inputs(v) for v in variants if isinstance(v, dict))):
                add(f"{jwhere}: rwa requires inputs (cargo, inputs or input_sets)")
        cycles = _cycle_members(graph)
        for cycle_job in cycles:
            add(f"{stem(path)}#{cycle_job}: needs cycle")
        # A selected gate must have a decidable start condition on every automatic event,
        # or merge-hold could not tell a legitimate skip from a missing gate.
        by_id = {job["id"]: job for job in jobs
                 if isinstance(job, dict) and isinstance(job.get("id"), str) and job["id"] in graph}
        pull_spec = trigger.get("pull_request")
        nonnative = isinstance(pull_spec, dict) and pull_spec.get("paths_ignore") == NONNATIVE
        for job_id, job in by_id.items():
            if cycles or job.get("class") not in SELECTABLE:
                continue
            for event in AUTOMATIC_EVENTS:
                if event in wf_events and job_runs(by_id, job_id, event) is None:
                    add(f"{stem(path)}#{job_id}: condition-undecidable on {event}: "
                        f"{job.get('condition')!r} or a needs prerequisite")
            # A gate that @nonnative may skip on pull_request must run on push: that is its backstop.
            if nonnative and job_runs(by_id, job_id, "pull_request") is not False \
                    and job_runs(by_id, job_id, "push") is not True:
                add(f"{stem(path)}#{job_id}: {NONNATIVE} needs every gate that runs on pull_request "
                    "to run on push to main too (the backstop)")
        # A selected gate whose prerequisite is never selected would be skipped by GitHub.
        classes = {job["id"]: job.get("class") for job in jobs
                   if isinstance(job, dict) and isinstance(job.get("id"), str) and job["id"] in graph}
        for job_id, klass in classes.items():
            if klass not in SELECTABLE:
                continue
            seen, stack = set(), list(graph[job_id])
            while stack:
                need = stack.pop()
                if need in seen or need not in graph:
                    continue
                seen.add(need)
                if need == GATE_JOB:
                    continue  # the gate never blocks the jobs below it (gate_problems checks the wiring)
                stack += graph[need]
                if classes[need] not in SELECTABLE:
                    add(f"{stem(path)}#{job_id}: needs {need}, which is never selected ({classes[need]})")
        if not cycles:
            problems += gate_problems(stem(path), by_id)
    if uses_nonnative:
        for overlap in nonnative_overlaps(policy):
            add(f"policy.core_only overlaps always_full, which {NONNATIVE} would hide: {overlap}")
    if not problems:
        for execution in executions(catalogue):
            if execution["id"] in seen_ids:
                add(f"duplicate execution id {execution['id']}")
            seen_ids.add(execution["id"])
            other = seen_checks.get(execution["check_name"])
            if other:
                add(f"check name {execution['check_name']!r} used by {other} and {execution['id']}")
            seen_checks[execution["check_name"]] = execution["id"]
    return problems


def gate_problems(name, by_id):
    """The merge-group gate rules of one workflow (PR B, ADR-CI-MERGE-GROUP-SELECT-20261126).

    The gate is operational, automatic, needs nothing and runs on merge_group and push. Every job
    below it carries one of the gate_wiring forms, so no prerequisite's skip or failure is ever
    ignored and the plan models it exactly. No core or ruleset-required job may be below it: a
    job skipped by its `if` passes branch protection, so gating a required check would fail open.
    """
    problems = []
    below, stack = set(), [GATE_JOB]
    while stack:
        parent = stack.pop()
        for job_id, job in by_id.items():
            if parent in (job.get("needs") or []) and job_id not in below:
                below.add(job_id)
                stack.append(job_id)
    gate = by_id.get(GATE_JOB)
    if gate is not None and (gate.get("class") != "operational" or gate.get("activation") != "automatic"
                             or gate.get("condition") != GATE_CONDITION or gate.get("needs")
                             or "variant" in gate):
        problems.append(f"{name}#{GATE_JOB}: the gate must be operational and automatic, without needs or "
                        f"variants, with condition {GATE_CONDITION}")
    for job_id in sorted(below):
        job = by_id[job_id]
        if job.get("class") == "core" or job.get("ruleset_required"):
            problems.append(f"{name}#{job_id}: a core or ruleset-required job must not depend on {GATE_JOB}")
        if gate_wiring(job) is None:
            problems.append(f"{name}#{job_id}: below {GATE_JOB} a job needs the gate alone with condition "
                            f"${{{{ {GATE_RUNS} }}}}, or names the success of each of its needs after "
                            "!cancelled(), optionally && (<own condition>)")
    for job_id, job in sorted(by_id.items()):
        if job_id not in below and job_id != GATE_JOB and GATE_JOB in str(job.get("condition") or ""):
            problems.append(f"{name}#{job_id}: names {GATE_JOB} without depending on it")
    return problems


MIN_ANCHOR = 8  # a short anchor would match almost any line


def _citation_ok(citation):
    return isinstance(citation, dict) and set(citation) == {"cite", "anchor"} \
        and isinstance(citation["cite"], str) and CITATION_RE.fullmatch(citation["cite"]) is not None \
        and isinstance(citation["anchor"], str) \
        and len(citation["anchor"].strip()) >= MIN_ANCHOR


def _has_inputs(table):
    return bool(table.get("cargo") or table.get("inputs") or table.get("input_sets"))


def _validate_inputs(add, where, table, input_sets):
    for key in ("cargo", "inputs", "input_sets"):
        if key in table and not _list_of_str(table[key]):
            add(f"{where}: {key} must be a list of strings")
            return
    for manifest in table.get("cargo", []):
        if glob_problem(manifest) or "*" in manifest or not manifest.endswith("Cargo.toml"):
            add(f"{where}: cargo root {manifest!r} must be a plain Cargo.toml path")
    for pattern in table.get("inputs", []):
        problem = glob_problem(pattern)
        if problem:
            add(f"{where}: inputs {pattern!r}: {problem}")
    for name in table.get("input_sets", []):
        if name not in input_sets:
            add(f"{where}: unknown input set {name}")


def _cycle_members(graph):
    state, members = {}, set()

    def visit(node, stack):
        state[node] = 1
        for need in graph.get(node, []):
            if state.get(need) == 1:
                members.update(stack[stack.index(need):] if need in stack else [need])
            elif need in graph and state.get(need) is None:
                visit(need, stack + [need])
        state[node] = 2

    for node in graph:
        if state.get(node) is None:
            visit(node, [node])
    return sorted(members)


# ---------------------------------------------------------------- cargo closure

def repo_join(directory, relative, manifest):
    joined = posixpath.normpath(posixpath.join(directory, relative)) if directory else \
        posixpath.normpath(relative)
    if posixpath.isabs(joined) or joined == ".." or joined.startswith("../") or joined == ".":
        raise Full("cargo-path-escapes-repo", [manifest])
    return joined


def _manifest(data, manifest):
    try:
        return tomllib.loads(data.decode("utf-8"))
    except (UnicodeDecodeError, tomllib.TOMLDecodeError):
        raise Full("cargo-unreadable", [manifest]) from None


def _patches(data, manifest):
    doc = _manifest(data, manifest)
    return "patch" in doc or "replace" in doc


def cargo_closure(roots, read, escapes):
    """Return (globs, crate dirs) for root manifests; `read(path)` gives bytes or None."""
    globs, dirs, seen, ancestors = set(), set(), set(), set()
    root_dirs = {posixpath.dirname(root) for root in roots}

    def add_ancestors(ancestor):
        # cargo reads every ancestor manifest: a workspace root, or inherited
        # [workspace.package] / [workspace.lints] fields of a dependency crate
        while ancestor:
            ancestor = posixpath.dirname(ancestor)
            manifest = posixpath.join(ancestor, "Cargo.toml")
            globs.add(manifest)
            if manifest not in ancestors:
                ancestors.add(manifest)
                data = read(manifest)
                if data is not None and _patches(data, manifest):
                    # a workspace root's [patch] or [replace] applies to every member
                    raise Full("cargo-patch-unresolved", [manifest])

    for ancestor in root_dirs:
        add_ancestors(ancestor)
    queue = list(roots)
    while queue:
        manifest = queue.pop(0)
        if manifest in seen:
            continue
        seen.add(manifest)
        if len(seen) > MAX_MANIFESTS:
            raise Full("closure-too-large", [manifest])
        data = read(manifest)
        if data is None:
            continue
        doc = _manifest(data, manifest)
        if "patch" in doc or "replace" in doc:
            # shortcut: patched sources are not resolved; no tracked manifest uses them today.
            raise Full("cargo-patch-unresolved", [manifest])
        if "project" in doc:
            # shortcut: Cargo's legacy [project] alias of [package] is not modelled; no tracked manifest uses it.
            raise Full("cargo-legacy-project-table", [manifest])
        package = doc.get("package")
        if isinstance(package, dict) and "workspace" in package:
            # shortcut: the explicit root may lie outside the ancestor walk; no tracked manifest sets it today.
            raise Full("cargo-explicit-workspace", [manifest])
        directory = posixpath.dirname(manifest)
        dirs.add(directory)
        add_ancestors(directory)
        globs.add(f"{directory}/**" if directory else "**")
        tables = [doc] + [table for table in (doc.get("target") or {}).values()
                          if isinstance(table, dict)]
        for table in tables:
            for name in DEP_TABLES:
                deps = table.get(name)
                if not isinstance(deps, dict):
                    continue
                for spec in deps.values():
                    if not isinstance(spec, dict):
                        continue
                    if spec.get("workspace") is True:
                        # shortcut: inherited paths are not resolved; no closure uses them today.
                        raise Full("cargo-workspace-inheritance", [manifest])
                    if isinstance(spec.get("path"), str):
                        dep = repo_join(directory, spec["path"], manifest)
                        globs.add(f"{dep}/**")  # declared, even where its manifest is absent
                        queue.append(f"{dep}/Cargo.toml")
        targets = []
        lib = doc.get("lib")
        if isinstance(lib, dict) and isinstance(lib.get("path"), str):
            targets.append(lib["path"])
        build = (doc.get("package") or {}).get("build")
        if isinstance(build, str):
            targets.append(build)
        if directory in root_dirs:
            for kind in ROOT_ONLY_TARGETS:
                for entry in doc.get(kind) or []:
                    if isinstance(entry, dict) and isinstance(entry.get("path"), str):
                        targets.append(entry["path"])
        for target in targets:
            path = repo_join(directory, target, manifest)
            if not path.startswith(f"{directory}/"):
                globs.add(path)
                # Its `mod` files resolve relative to it, outside this crate: cover the directory.
                # At the repository root only its sibling sources: '**' would be every path.
                target_directory = posixpath.dirname(path)  # never rebind the crate's `directory`
                globs.add(f"{target_directory}/**" if target_directory else "*.rs")
        for escape in escapes:
            if escape["crate"] == directory and (escape["when"] == "always" or directory in root_dirs):
                globs.update(escape["inputs"])
    return globs, dirs


def execution_roots(execution):
    job, variant = execution["job"], execution["variant"] or {}
    return list(job.get("cargo", [])) + list(variant.get("cargo", []))


def execution_static_globs(execution, catalogue):
    job, variant = execution["job"], execution["variant"] or {}
    result = set(job.get("inputs", [])) | set(variant.get("inputs", []))
    for name in list(job.get("input_sets", [])) + list(variant.get("input_sets", [])):
        result.update(catalogue.get("input_sets", {}).get(name, []))
    return result


def attach_globs(catalogue, execs, readers, require_roots=True):
    """Attach `globs` to every execution, union over all manifest readers.

    A cargo root absent at every reader raises Full: a typo must widen, never narrow.
    """
    escapes = catalogue.get("crate_escape", [])
    cache = {}
    for execution in execs:
        globs = execution_static_globs(execution, catalogue)
        roots = tuple(execution_roots(execution))
        if roots:
            if roots not in cache:
                combined, dirs = set(), set()
                for read in readers:
                    found, found_dirs = cargo_closure(roots, read, escapes)
                    combined |= found
                    dirs |= found_dirs
                missing = [root for root in roots if posixpath.dirname(root) not in dirs]
                if missing and require_roots:
                    raise Full("cargo-manifest-missing", missing)
                cache[roots] = (combined, dirs)
            globs |= cache[roots][0]
            execution["crate_dirs"] = sorted(cache[roots][1])
        execution["globs"] = sorted(globs)


def classify(paths, policy, execs):
    """Return (always_full hits, hits per execution id, unknown paths)."""
    by_glob = {}
    for execution in execs:
        for pattern in execution["globs"]:
            by_glob.setdefault(pattern, []).append(execution["id"])
    always, unknown, hits = [], [], {}
    for path in paths:
        central = first_match(policy["always_full"], path)
        if central:
            always.append((central, path))
            continue
        matched = False
        for pattern, ids in by_glob.items():
            if github_path_filter_matches(pattern, path):
                matched = True
                for xid in ids:
                    hits.setdefault(xid, []).append((pattern, path))
        if not matched and not first_match(policy["core_only"], path) \
                and not first_match(policy["inert"], path):
            unknown.append(path)
    return always, hits, unknown


# ---------------------------------------------------------------- plan

def changed_paths(repo, merge_base, head):
    code, raw = git(repo, "-c", "core.quotePath=false", "diff", "--no-ext-diff", "--no-textconv",
                    "--name-status", "-z", "--find-renames", merge_base, head)
    if code != 0:
        raise Full("diff-failed")
    fields = raw.split(b"\0")
    if fields and fields[-1] == b"":
        fields.pop()
    changed, index = set(), 0
    while index < len(fields):
        status = fields[index].decode("ascii", "replace")
        index += 1
        width = 2 if status[:1] in ("R", "C") else 1 if status in ("A", "M", "D", "T") else 0
        if width == 0:
            raise Full("unknown-diff-status", [status])
        if index + width > len(fields):
            raise Full("diff-parse")
        changed.update(os.fsdecode(field) for field in fields[index:index + width])
        index += width
    return sorted(changed)


def find_merge_base(repo, base, head, allow_fetch):
    for depth in (0,) + DEEPEN_STEPS:
        if depth and not (allow_fetch and fetch(repo, f"--deepen={depth}", base, head)):
            break
        code, out = git(repo, "merge-base", "--all", base, head)
        bases = out.decode("ascii", "replace").split()
        if code == 0 and len(bases) > 1:
            raise Full("ambiguous-merge-base", bases)  # criss-cross: no single diff is complete
        if code == 0 and len(bases) == 1 and SHA_RE.fullmatch(bases[0]) \
                and is_ancestor(repo, bases[0], base) and is_ancestor(repo, bases[0], head):
            if not is_shallow(repo):
                return bases[0]
            # A newer common ancestor can hide behind the shallow boundary: require full history.
            if allow_fetch and fetch(repo, "--unshallow") and not is_shallow(repo):
                return find_merge_base(repo, base, head, allow_fetch=False)
            raise Full("shallow-history", bases)
    raise Full("missing-history")


def is_shallow(repo):
    """Anything but a clear 'false' (including a git error) counts as shallow."""
    code, out = git(repo, "rev-parse", "--is-shallow-repository")
    return code != 0 or out.strip() != b"false"


def canonical(value):
    return json.dumps(value, sort_keys=True, ensure_ascii=True, separators=(",", ":"))


def paths_digest(paths):
    return "sha256:" + hashlib.sha256(b"\0".join(os.fsencode(p) for p in paths)).hexdigest()


class Planner:
    def __init__(self, repo, event, base, head, tested, catalogue_path, selector_bytes, allow_fetch,
                 base_ref=""):
        self.repo, self.event = repo, event
        self.base_ref = base_ref or ""
        self.base, self.head, self.tested = base or "", head or "", tested or head or ""
        self.catalogue_path, self.allow_fetch = catalogue_path, allow_fetch
        self.selector_blob = blob_id(selector_bytes) if selector_bytes is not None else None
        self.base_selector_blob = None
        self.catalogue, self.catalogue_blob, self.catalogue_source = None, None, None
        self.merge_base, self.changed = None, None
        self.reasons = []  # [(code, detail)], first one is the fallback
        self.hits, self.manual, self.classified = {}, False, False
        self.policy_mode = None
        self.filter_uncertain = False
        self.blobs = {}  # (sha, path) -> manifest bytes or None, owned by this planner

    def full(self, code, detail=()):
        self.reasons.append((code, list(detail)[:MAX_DETAIL]))

    def run(self):
        try:
            self._run()
        except Full as reason:
            self.full(reason.code, reason.detail)
        except Exception as error:  # the plan must widen, never fail
            self.full(f"selector-error:{type(error).__name__}")
        return self.finish()

    def _load_catalogue(self, sha, trusted):
        data = git_blob(self.repo, sha, self.catalogue_path)
        if data is None:
            return False
        self.catalogue_blob = blob_id(data)
        self.catalogue_source = sha
        try:
            catalogue = load_catalogue_text(data.decode("utf-8"))
        except (UnicodeDecodeError, tomllib.TOMLDecodeError):
            raise Full("invalid-trusted-catalogue" if trusted else "invalid-head-catalogue",
                       ["toml"]) from None
        problems = validate(catalogue)
        if problems:
            raise Full("invalid-trusted-catalogue" if trusted else "invalid-head-catalogue", problems)
        self.catalogue = catalogue
        return True

    def _run(self):
        if self.event not in EVENTS:
            raise Full("unknown-event", [self.event])
        for label, sha in (("head", self.head), ("tested", self.tested)):
            if not SHA_RE.fullmatch(sha):
                raise Full("invalid-sha", [label])
        if self.event in ("workflow_dispatch", "schedule") and not self.base:
            self._bootstrap_listing()  # no trusted catalogue exists without a base
            raise Full("no-trusted-base")
        if self.event == "push" and (not SHA_RE.fullmatch(self.base) or self.base == ZERO_SHA):
            self._bootstrap_listing()
            raise Full("push-unknown-before")
        if not SHA_RE.fullmatch(self.base):
            raise Full("invalid-sha", ["base"])
        for sha in dict.fromkeys((self.base, self.head, self.tested)):
            if not has_commit(self.repo, sha) and not (
                    self.allow_fetch and fetch(self.repo, "--depth=1", sha) and has_commit(self.repo, sha)):
                raise Full("fetch-failed", [sha])
        if self.event == "push" and not is_ancestor(self.repo, self.base, self.head):
            self._bootstrap_listing()
            raise Full("push-unknown-before")
        if self.event == "pull_request" and self.tested != self.head:
            # The stored commit object, not rev-list, which hides parents behind shallow grafts.
            code, out = git(self.repo, "cat-file", "commit", self.tested)
            header = out.decode("ascii", "replace").split("\n\n", 1)[0].split("\n")
            parents = [line.split()[1] for line in header if line.startswith("parent ")]
            if code != 0 or parents != [self.base, self.head]:
                raise Full("merge-ref-mismatch")
        base_selector = git_blob(self.repo, self.base, SELECTOR_PATH)
        if base_selector is not None:
            self.base_selector_blob = blob_id(base_selector)
        if base_selector is None or not self._load_catalogue(self.base, trusted=True):
            self._bootstrap_listing()
            raise Full("bootstrap-no-base-catalogue")
        policy = self.catalogue["policy"]
        self.policy_mode = policy["mode"]
        if policy["mode"] == "full":
            self.full("policy-rollback")
        event_policy = policy["events"][self.event]
        # push and schedule are never narrowed, whatever the catalogue says; merge_group only under "select".
        forced = self.event in EVENT_FULL_CODES and not (
            self.event == "merge_group" and event_policy == "select")
        if event_policy == "full" or forced:
            self.full(EVENT_FULL_CODES.get(self.event, "event-policy-full"), [self.event])
        elif event_policy == "manual":
            self.manual = True
            return
        self.merge_base = find_merge_base(self.repo, self.base, self.head, self.allow_fetch)
        changed = changed_paths(self.repo, self.merge_base, self.head)
        self.changed = changed
        if len(changed) > MAX_CHANGED:
            raise Full("diff-too-large", [str(len(changed))])
        shas = list(dict.fromkeys((self.merge_base, self.base, self.head)))
        readers = [functools.partial(self._read_at, sha) for sha in shas]
        self.execs = executions(self.catalogue)
        attach_globs(self.catalogue, self.execs, readers)
        always, self.hits, unknown = classify(changed, policy, self.execs)
        self.classified = True
        if always:
            self.full("always-full", [f"{pattern}: {path}" for pattern, path in always])
        if unknown:
            self.full("unknown-path", unknown)

    def _read_at(self, sha, path):
        if (sha, path) not in self.blobs:
            self.blobs[sha, path] = git_blob(self.repo, sha, path)
        return self.blobs[sha, path]

    def _bootstrap_listing(self):
        """Best effort: list executions from the head catalogue for a full plan."""
        try:
            if SHA_RE.fullmatch(self.head) and has_commit(self.repo, self.head):
                self._load_catalogue(self.head, trusted=False)
        except Full:
            self.catalogue = None

    def applicable(self, execution):
        """Does GitHub start this workflow for the event and target branch?

        For pull_request and merge_group the branch filter applies to the base
        branch (`--base-ref`); without one the filter is unknown and the workflow
        counts as applicable, which can only widen a listing. A push is to `main`
        unless `--base-ref` names the pushed branch.
        """
        workflow = execution["workflow"]
        if self.event not in workflow["events"]:
            return False
        branches = workflow.get("trigger", {}).get(self.event, {}).get("branches")
        if branches is None:
            return True
        if self.event == "push":
            return branch_matches(branches, self.base_ref or "main")
        if self.event in ("pull_request", "merge_group") and self.base_ref:
            return branch_matches(branches, self.base_ref)
        return True

    def exclusion(self, execution):
        if execution["class"] not in SELECTABLE:
            return execution["class"]
        if execution["job"]["activation"] != "automatic":
            return "not-automatic"
        if not self.applicable(execution):
            return "event-not-applicable"
        jobs = {job["id"]: job for job in execution["workflow"]["job"]}
        if job_runs(jobs, execution["job"]["id"], self.event) is False:
            return "condition-false"
        return None

    def select(self, execs):
        eligible = {x["id"]: x for x in execs if self.exclusion(x) is None}
        selected = {xid for xid in self.hits if xid in eligible}
        selected |= {xid for xid, x in eligible.items() if x["class"] == "core"}
        while True:
            before = set(selected)
            for xid in list(selected):
                execution = eligible[xid]
                workflow, job = execution["workflow"], execution["job"]
                granularity = workflow["granularity"]
                needs = set(job.get("needs", []))
                for other in eligible.values():
                    if other["workflow"] is not workflow:
                        continue
                    if granularity == "workflow" or other["job"]["id"] in needs or (
                            granularity == "job" and other["job"] is job):
                        selected.add(other["id"])
            if selected == before:
                return selected

    def finish(self):
        catalogue = self.catalogue
        execs = getattr(self, "execs", None) or (executions(catalogue) if catalogue else [])
        if self.manual and not self.reasons:
            mode, selected = "manual", set()
        elif self.reasons:
            mode = "full"
            selected = {x["id"] for x in execs if self.exclusion(x) is None}
        else:
            mode = "select"
            selected = self.select(execs)
        changed = self.changed or []
        policy = (catalogue or {}).get("policy", {})
        selected_rows, excluded_rows = [], []
        for execution in sorted(execs, key=lambda x: x["id"]):
            row = {"id": execution["id"], "workflow": execution["workflow"]["path"],
                   "job": execution["job"]["id"],
                   "variant": (execution["variant"] or {}).get("id"),
                   "check_name": execution["check_name"], "class": execution["class"]}
            if execution["id"] in selected:
                hits = self.hits.get(execution["id"], [])
                row["reasons"] = [list(hit) for hit in hits[:MAX_REASONS]]
                row["reason_count"] = len(hits)
                row["blocked_by_filter"] = self.blocked(execution, changed, policy)
                # A filter may hide only metadata: merge-hold fails a blocked row that hides
                # a registered input (#494, phase 5 C1). Metadata stays a documented limit.
                # A fallback before classification leaves no hits: then every changed
                # non-metadata path counts as a possibly hidden input, so the row fails closed.
                hidden = hits if self.classified else [(None, path) for path in changed]
                if self.classified:  # a part the workflow does not build is no hidden input
                    skip = unrelated_globs(execution["workflow"].get("trigger", {}).get(self.event, {}), policy)
                    hidden = [hit for hit in hidden if not first_match(skip, hit[1])]
                row["filter_hidden_inputs"] = sorted(
                    {path for _, path in hidden if not first_match(policy.get("inert", []), path)}
                ) if row["blocked_by_filter"] is True else []
                selected_rows.append(row)
            else:
                reason = "manual-event" if mode == "manual" else self.exclusion(execution) or "no-input-match"
                excluded_rows.append({key: row[key] for key in ("id", "class", "workflow", "job", "check_name")}
                                     | {"reason": reason})
        fallback = None
        if mode == "full":
            code, detail = self.reasons[0]
            reasons = []
            for reason_code, details in self.reasons:
                if reason_code == "unknown-path":
                    reasons += [f"unknown-path:{path}" for path in details]
                else:
                    reasons.append(reason_code)
            fallback = {"code": code, "detail": detail, "reasons": reasons[:MAX_DETAIL]}
        shas = {"base": self.base, "merge_base": self.merge_base, "head": self.head, "tested": self.tested}
        catalogue_info = {"path": self.catalogue_path, "source_sha": self.catalogue_source,
                          "blob": self.catalogue_blob,
                          "revision": (catalogue or {}).get("revision")}
        selector_info = {"blob": self.selector_blob, "base_blob": self.base_selector_blob,
                         "trusted": self.selector_blob is not None
                         and self.selector_blob == self.base_selector_blob}
        changes = {"count": len(changed), "digest": paths_digest(changed),
                   "paths": changed[:MAX_LISTED_PATHS]}
        plan = {"schema": PLAN_SCHEMA, "schema_version": SCHEMA_VERSION,
                "catalogue": catalogue_info, "selector": selector_info,
                "event": self.event, "ref": self.base_ref,
                "policy_mode": self.policy_mode, "mode": mode,
                "budgets": dict(policy.get("budgets", {})) if self.catalogue_source == self.base else {},
                "fallback": fallback, "shas": shas, "changes": changes,
                "filter_eval_uncertain": self.filter_uncertain,
                "pull_request_filter_blocked": pull_request_filter_blocked(catalogue, changed, policy)
                if catalogue and self.event == "merge_group" and mode == "select" else [],
                "selected": selected_rows, "excluded": excluded_rows}
        plan["plan_id"] = plan_digest(plan)
        return plan

    def blocked(self, execution, changed, policy):
        """Would this workflow's own path filter keep it from starting? (shadow information)"""
        spec = execution["workflow"].get("trigger", {}).get(self.event, {})
        if "paths" not in spec and "paths_ignore" not in spec:
            return False
        if not changed or len(changed) > FILTER_FILE_LIMIT:
            self.filter_uncertain = True
            return None  # unknown: GitHub's filter result is not defined for this diff
        if "paths" in spec:
            return not any(first_match(spec["paths"], path) for path in changed)
        ignore = trigger_globs(spec["paths_ignore"], policy) + unrelated_globs(spec, policy)
        return all(first_match(ignore, path) for path in changed)


def plan_digest(plan):
    """Stable identity of a planner result, including the spelling of its target ref."""
    identity = {"schema_version": plan["schema_version"], "catalogue_blob": plan["catalogue"]["blob"],
                "catalogue_revision": plan["catalogue"]["revision"], "selector_blob": plan["selector"]["blob"],
                "event": plan["event"], "ref": plan["ref"], "mode": plan["mode"],
                "fallback": plan["fallback"] and plan["fallback"]["code"], "shas": plan["shas"],
                "changes_digest": plan["changes"]["digest"], "selected": sorted(row["id"] for row in plan["selected"])}
    return "sha256:" + hashlib.sha256(canonical(identity).encode("ascii")).hexdigest()


def make_plan(repo, event, base, head, tested=None, catalogue_path=CATALOGUE_PATH,
              selector_bytes=None, allow_fetch=True, base_ref=""):
    """Build a plan; never raises for runtime problems (they become mode=full)."""
    return Planner(repo, event, base, head, tested, catalogue_path, selector_bytes, allow_fetch,
                   base_ref).run()


def minimal_full_plan(event, code, base="", head="", tested=""):
    """A full plan with every v1 field, for when no planner result can be used."""
    plan = {"schema": PLAN_SCHEMA, "schema_version": SCHEMA_VERSION,
            "catalogue": {"path": CATALOGUE_PATH, "source_sha": None, "blob": None, "revision": None},
            "selector": {"blob": None, "base_blob": None, "trusted": False},
            "event": event, "ref": "", "policy_mode": None, "mode": "full", "budgets": {},
            "fallback": {"code": code, "detail": [], "reasons": [code]},
            "shas": {"base": base or "", "merge_base": None, "head": head or "", "tested": tested or head or ""},
            "changes": {"count": 0, "digest": paths_digest([]), "paths": []},
            "filter_eval_uncertain": True, "pull_request_filter_blocked": [], "selected": [], "excluded": []}
    plan["plan_id"] = "sha256:" + hashlib.sha256(canonical(plan).encode("ascii")).hexdigest()
    return plan


def md_cell(value):
    """Escape a value for a Markdown table cell: no links, HTML, code spans or extra cells."""
    text = str(value).replace("&", "&amp;")
    for char, entity in (("|", "&#124;"), ("<", "&lt;"), (">", "&gt;"), ("[", "&#91;"),
                         ("]", "&#93;"), ("`", "&#96;")):
        text = text.replace(char, entity)
    return " ".join(text.split())


def summary_markdown(plan):
    fallback = (plan.get("fallback") or {}).get("code")
    lines = ["## CI impact plan (shadow; does not change which jobs run)", "",
             f"- mode: `{plan['mode']}`" + (f" (fallback `{json.dumps(fallback)}`)" if fallback else ""),
             f"- plan_id: `{plan['plan_id']}`",
             f"- changed paths: {plan.get('changes', {}).get('count', 0)}"]
    counts = {}
    for row in plan.get("selected", []):
        counts[row["class"]] = counts.get(row["class"], 0) + 1
    lines.append("- selected per class: " + (", ".join(f"{k} {v}" for k, v in sorted(counts.items())) or "none"))
    blocked = [row["id"] for row in plan.get("selected", []) if row.get("blocked_by_filter")]
    unknown = [row["id"] for row in plan.get("selected", []) if row.get("blocked_by_filter") is None]
    lines.append(f"- selected but blocked by a workflow path filter: {len(blocked)}")
    if unknown:
        lines.append(f"- path-filter result unknown (more than {FILTER_FILE_LIMIT} or zero changed files): {len(unknown)}")
    lines += ["", "| execution | class | selected | blocked by filter |", "|---|---|---|---|"]
    for row in plan.get("selected", []):
        if row["class"] == "rwa":
            state = "unknown" if row.get("blocked_by_filter") is None else row["blocked_by_filter"]
            lines.append(f"| {md_cell(row['id'])} | rwa | yes | {md_cell(state)} |")
    for row in plan.get("excluded", []):
        if row["class"] == "rwa":
            lines.append(f"| {md_cell(row['id'])} | rwa | no ({md_cell(row['reason'])}) | |")
    return "\n".join(lines) + "\n"


# ---------------------------------------------------------------- coverage

def _norm(value):
    if isinstance(value, bool):
        return "true" if value else "false"
    if isinstance(value, (int, float)):
        return str(value)
    if isinstance(value, list):
        return [_norm(item) for item in value]
    if isinstance(value, dict):
        return {str(key): _norm(item) for key, item in value.items()}
    return value


SELECT_MATRIX_RE = re.compile(r"\$\{\{ fromJSON\(needs\.select\.outputs\.matrix-(?P<job>[A-Za-z0-9_-]+)\) \}\}")


def yaml_matrix(job):
    """Return ('static', [combinations]), ('catalogue', job id), ('dynamic', matrix) or ('unsupported', matrix).

    'catalogue' is the phase-4 selected matrix: the workflow takes its combinations
    from the `select` job, which renders the catalogue's static variants.
    """
    matrix = (job.get("strategy") or {}).get("matrix") if isinstance(job.get("strategy"), dict) else None
    if matrix is None:
        return "none", None
    if isinstance(matrix, str) and SELECT_MATRIX_RE.fullmatch(matrix):
        return "catalogue", SELECT_MATRIX_RE.fullmatch(matrix).group("job")
    if not isinstance(matrix, dict):
        return "dynamic", matrix
    if any(isinstance(value, str) for value in matrix.values()):
        return "dynamic", matrix
    if set(matrix) == {"include"}:
        return "static", [dict(entry) for entry in matrix["include"]]
    if "include" in matrix or "exclude" in matrix:
        return "unsupported", matrix
    keys = list(matrix)
    return "static", [dict(zip(keys, values)) for values in itertools.product(*(matrix[k] for k in keys))]


def _render(text, combination):
    if combination is None:
        return text
    return re.sub(r"\$\{\{ matrix\.(\w+) \}\}", lambda m: str(combination.get(m.group(1), m.group(0))), text)


def yaml_evidence(job, combination):
    names = []
    for step in job.get("steps") or []:
        if isinstance(step, dict) and step.get("uses") == "./.github/actions/preserve-evidence":
            name = (step.get("with") or {}).get("name")
            if isinstance(name, str):
                names.append(_render(name, combination))
    return sorted(set(names))


def _as_list(value):
    if value is None:
        return []
    return [value] if isinstance(value, str) else list(value)


AUTOMATIC_EVENTS = ("pull_request", "push", "merge_group")


def activation_problem(activation, on_events, condition):
    """Is the recorded activation consistent with the workflow's `on:` keys? (report only)"""
    automatic = [event for event in AUTOMATIC_EVENTS if event in on_events]
    if activation == "automatic":
        return None if automatic else "no pull_request, push or merge_group trigger"
    if activation.startswith("label:"):
        return None if "pull_request" in on_events else "label activation without pull_request"
    if activation.startswith("push-branch:"):
        return None if "push" in on_events else "push-branch activation without push"
    if activation == "workflow-run":
        return None if "workflow_run" in on_events else "workflow-run activation without workflow_run"
    event = "schedule" if activation == "schedule" else "workflow_dispatch"
    if event not in on_events:
        return f"{activation} activation without {event}"
    # shortcut: only an explicit event_name equality counts as gating; others are reported.
    if automatic and f"github.event_name == '{event}'" not in (condition or ""):
        return f"{activation} activation, but the job also runs on {', '.join(automatic)}"
    return None


def workflow_problems(workflows, catalogue):
    """Compare parsed workflow mappings {path: BaseLoader doc} with the catalogue."""
    problems = []
    add = problems.append
    registered = {wf["path"]: wf for wf in catalogue.get("workflow", [])}
    policy = catalogue.get("policy", {})
    for path in sorted(set(workflows) - set(registered)):
        add(f"workflow-unregistered: {path}")
    for path in sorted(set(registered) - set(workflows)):
        add(f"workflow-removed: {path}")
    for path in sorted(set(workflows) & set(registered)):
        doc, entry = workflows[path], registered[path]
        on = doc.get("on", {}) if isinstance(doc, dict) else {}
        on = {key: {} for key in _as_list(on)} if not isinstance(on, dict) else on
        if sorted(on) != sorted(entry.get("events", [])):
            add(f"events-mismatch: {path}: catalogue={sorted(entry.get('events', []))} workflow={sorted(on)}")
        for event in FILTERED_EVENTS:
            spec = on.get(event) if isinstance(on.get(event), dict) else {}
            actual = {"types": spec.get("types"), "branches": spec.get("branches"),
                      "paths": spec.get("paths"), "paths_ignore": spec.get("paths-ignore")}
            recorded = dict(entry.get("trigger", {}).get(event, {}))
            if recorded.get("paths_ignore") in (METADATA, NONNATIVE):
                recorded["paths_ignore"] = trigger_globs(recorded["paths_ignore"], policy) \
                    + unrelated_globs(recorded, policy)
            for key in ("types", "branches", "paths", "paths_ignore"):
                if _norm(actual[key]) != _norm(recorded.get(key)):
                    add(f"trigger-mismatch: {path}: {event}.{key}: catalogue={recorded.get(key)!r} "
                        f"workflow={actual[key]!r}")
        jobs = doc.get("jobs") or {}
        recorded_jobs = {job["id"]: job for job in entry.get("job", [])}
        for job_id in sorted(set(jobs) - set(recorded_jobs)):
            add(f"job-unregistered: {path}#{job_id}")
        for job_id in sorted(set(recorded_jobs) - set(jobs)):
            add(f"job-removed: {path}#{job_id}")
        for job_id in sorted(set(jobs) & set(recorded_jobs)):
            job, record = jobs[job_id], recorded_jobs[job_id]
            where = f"{path}#{job_id}"
            strategy = job.get("strategy") if isinstance(job.get("strategy"), dict) else {}
            pairs = (("name", job.get("name"), record.get("name")),
                     ("condition", job.get("if"), record.get("condition")),
                     ("needs", _as_list(job.get("needs")), record.get("needs", [])),
                     ("timeout_minutes", job.get("timeout-minutes"), record.get("timeout_minutes")),
                     ("max_parallel", strategy.get("max-parallel"), record.get("max_parallel")))
            for field, actual, wanted in pairs:
                if _norm(actual) != _norm(wanted):
                    add(f"field-mismatch: {where}: {field}: catalogue={wanted!r} workflow={actual!r}")
            mismatch = activation_problem(record.get("activation", ""), list(on), job.get("if"))
            if mismatch:
                add(f"activation-mismatch: {where}: {record.get('activation')}: {mismatch}")
            kind, matrix = yaml_matrix(job)
            variants = record.get("variant") or []
            record_named = {"id": job_id, "name": job.get("name")}
            if kind == "none":
                if variants:
                    add(f"variant-removed: {where}: the job has no matrix")
                actual_ev = yaml_evidence(job, None)
                if actual_ev != sorted(set(record.get("evidence", []))):
                    add(f"evidence-mismatch: {where}: catalogue={sorted(record.get('evidence', []))} "
                        f"workflow={actual_ev}")
                continue
            if kind == "unsupported":
                add(f"matrix-unsupported: {where}")
                continue
            if kind == "catalogue":
                # The catalogue is the only source of these combinations (phase 4).
                if matrix != job_id:
                    add(f"matrix-mismatch: {where}: selects the matrix of {matrix}")
                if "select" not in (record.get("needs") or []):
                    add(f"select-wiring: {where}: a selected matrix needs the select job")
                if record.get("condition") != f"${{{{ needs.select.outputs.run-{job_id} == 'true' }}}}":
                    add(f"select-wiring: {where}: condition must be the run-{job_id} output")
                if not variants or any(v.get("dynamic") for v in variants):
                    add(f"variant-unregistered: {where}: a selected matrix needs static variants")
                for variant in variants:
                    actual_ev = yaml_evidence(job, variant.get("matrix") or {})
                    wanted_ev = sorted(set(record.get("evidence", [])) | set(variant.get("evidence", [])))
                    if actual_ev != wanted_ev:
                        add(f"evidence-mismatch: {where}: {variant.get('check_name')}: "
                            f"catalogue={wanted_ev} workflow={actual_ev}")
                    if default_check_name(record_named, variant.get("matrix") or {}) != variant.get("check_name"):
                        add(f"matrix-mismatch: {where}: {variant.get('check_name')}: rendered name differs")
                continue
            if kind == "dynamic":
                dynamic = [v for v in variants if v.get("dynamic")]
                if not dynamic:
                    add(f"variant-unregistered: {where}: dynamic matrix needs a dynamic variant")
                actual_ev = yaml_evidence(job, None)  # unexpanded name templates
                for variant in dynamic:
                    if _norm(variant.get("matrix")) != _norm(matrix):
                        add(f"matrix-mismatch: {where}/*")
                    wanted_ev = sorted(set(record.get("evidence", [])) | set(variant.get("evidence", [])))
                    if actual_ev != wanted_ev:
                        add(f"evidence-mismatch: {where}/*: catalogue={wanted_ev} workflow={actual_ev}")
                continue
            actual_variants = {}
            for combination in matrix:
                check = default_check_name(record_named, combination)
                actual_variants[check] = combination
            recorded_variants = {v.get("check_name"): v for v in variants}
            for check in sorted(set(actual_variants) - set(recorded_variants)):
                add(f"variant-unregistered: {where}: {check}")
            for check in sorted(set(recorded_variants) - set(actual_variants)):
                add(f"variant-removed: {where}: {check}")
            for check in sorted(set(actual_variants) & set(recorded_variants)):
                combination, variant = actual_variants[check], recorded_variants[check]
                if _norm(variant.get("matrix")) != _norm(combination):
                    add(f"matrix-mismatch: {where}: {check}")
                actual_ev = yaml_evidence(job, combination)
                wanted_ev = sorted(set(record.get("evidence", [])) | set(variant.get("evidence", [])))
                if actual_ev != wanted_ev:
                    add(f"evidence-mismatch: {where}: {check}: catalogue={wanted_ev} workflow={actual_ev}")
    return problems


ESCAPE_RE = re.compile(
    r'#\[path\s*=\s*"(?P<attr>[^"]+)"\s*\]'
    r'|include(?:_str|_bytes)?!\s*\(\s*(?:"(?P<lit>[^"]*)"\s*\)|(?P<expr>[^)]*))')
FIRST_LITERAL_RE = re.compile(r'"([^"]*)"')


# No closing parenthesis: ESCAPE_RE's `expr` group stops at the first ')'.
MANIFEST_DIR_RE = re.compile(r'env!\s*\(\s*"CARGO_MANIFEST_DIR"')
OTHER_ENV_RE = re.compile(r'env!\s*\(\s*"(?P<var>[^"]+)"')
RUNTIME_WINDOW_LINES = 3  # a join literal may sit a few lines from its env!
OUTPUT_PREFIXES = ("build/", "target/")  # ignored build output is never an input


def _root_only(crate, source, root_targets):
    """Is `source` compiled only when `crate` itself is the gate's root (tests, bins, ...)?"""
    if source in root_targets:
        return True
    relative = source[len(crate) + 1:] if source.startswith(f"{crate}/") else None
    return relative is not None and (relative == "src/main.rs" or relative.startswith(ROOT_ONLY_DIRS))


def _manifest_dir_target(crate, literal):
    """Resolve a string literal joined to CARGO_MANIFEST_DIR; None if it stays inside."""
    text = re.sub(r"^(\{[^}]*\})+", "", literal)  # format!("{}/../x", env!(..)) placeholders
    if ".." not in text.split("/"):
        return None
    target = posixpath.normpath(posixpath.join(crate, text.lstrip("/")))
    if target == crate or target.startswith(f"{crate}/"):
        return None
    return target


def scan_escapes(repo, crate_dirs, tracked, root_targets=frozenset(), external=None):
    """Find source escapes of closure crates: (crate, target or None, origin, root_only).

    Compile-time escapes are literal or widened `include*!` and `#[path]`
    targets. Runtime escapes are string literals with a `..` segment in a
    statement that joins `env!("CARGO_MANIFEST_DIR")`, also inside `concat!`.
    `include*!` of another environment variable has no known target (None);
    `OUT_DIR` is build output. Only tracked `.rs` files are read, so build
    output such as `target/` cannot report an escape. `root_only` is true when
    the origin is compiled only for the crate as a gate root (tests, benches,
    examples, binaries) or was reached from such a file. `external` maps a crate
    to the directories of its declared targets outside the crate; their tracked
    sources are scanned for that crate as root-only.
    shortcut: a heuristic, not a Rust parser. Paths computed in other ways (a
    variable, a path built over several statements) stay a known limit, and
    #[path] inside an inline `mod {}` block is not modelled.
    """
    found = []
    sources = {path for path in tracked if path.endswith(".rs")}
    for crate in sorted(crate_dirs):
        queue = [(path, _root_only(crate, path, root_targets))
                 for path in sorted(sources) if path.startswith(f"{crate}/")]
        for directory in (external or {}).get(crate, []):
            queue += [(path, True) for path in sorted(sources)
                      if _within(path, directory) and not path.startswith(f"{crate}/")]
        seen = set()
        while queue:
            source, root_only = queue.pop(0)
            if (source, root_only) in seen:
                continue
            seen.add((source, root_only))
            try:
                with open(os.path.join(repo, source), encoding="utf-8", errors="replace") as handle:
                    text = handle.read()
            except OSError:
                continue
            for match in ESCAPE_RE.finditer(text):
                line = text.count("\n", 0, match.start()) + 1
                literal = match.group("attr") or match.group("lit")
                if literal is None:
                    expr = match.group("expr") or ""
                    if MANIFEST_DIR_RE.search(expr):
                        continue  # resolved below as a CARGO_MANIFEST_DIR join
                    other = OTHER_ENV_RE.search(expr)
                    if other and other.group("var") == "OUT_DIR":
                        continue
                    first = FIRST_LITERAL_RE.search(expr)
                    if other or first is None:
                        found.append((crate, None, f"{source}:{line}", root_only))
                        continue
                    target = posixpath.dirname(posixpath.normpath(
                        posixpath.join(posixpath.dirname(source), first.group(1) + "x"))) + "/**"
                else:
                    target = posixpath.normpath(posixpath.join(posixpath.dirname(source), literal))
                if target.startswith(f"{crate}/"):
                    if not root_only and target in sources:
                        # A library file can pull in e.g. tests/helper.rs: it is then library source too.
                        queue.append((target, False))
                    continue
                if root_only and any(_within(target, directory)
                                     for directory in (external or {}).get(crate, [])):
                    # Root gates already take the external target's directory as an input;
                    # a library-scope visit must still be reported (dependent gates do not).
                    continue
                found.append((crate, target, f"{source}:{line}", root_only))
                if target in sources:
                    queue.append((target, root_only))
            for target, line in _runtime_escapes(crate, text):
                found.append((crate, target, f"{source}:{line}", root_only))
                if target in sources:  # include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../x.rs")) is source
                    queue.append((target, root_only))
    return sorted(set(found), key=lambda item: (item[0], item[2], item[1] or ""))


def _runtime_escapes(crate, text):
    """(target, env! line) for '..' literals joined to CARGO_MANIFEST_DIR in one statement.

    Each literal belongs to the nearest `env!("CARGO_MANIFEST_DIR")` within
    RUNTIME_WINDOW_LINES lines with no ';' between them.
    """
    starts = [0] + [index + 1 for index, char in enumerate(text) if char == "\n"]

    def line_of(offset):
        return bisect.bisect_right(starts, offset)

    nearest = {}
    for match in MANIFEST_DIR_RE.finditer(text):
        line = line_of(match.start())
        low = starts[max(0, line - 1 - RUNTIME_WINDOW_LINES)]
        high = starts[line + RUNTIME_WINDOW_LINES] if line + RUNTIME_WINDOW_LINES < len(starts) else len(text)
        for literal in FIRST_LITERAL_RE.finditer(text, low, high):
            if literal.start() == match.start() + match.group(0).index('"'):
                continue  # the "CARGO_MANIFEST_DIR" argument itself
            first, last = sorted((match.start(), literal.start()))
            if ";" in text[first:last]:
                continue
            target = _manifest_dir_target(crate, literal.group(1))
            if target is None or target.startswith(OUTPUT_PREFIXES) or target.startswith("../"):
                continue
            distance = abs(line_of(literal.start()) - line)
            if literal.start() not in nearest or distance < nearest[literal.start()][0]:
                nearest[literal.start()] = (distance, target, line)
    return sorted({(target, line) for _distance, target, line in nearest.values()})


def root_target_paths(read, crate_dirs):
    """Repository paths of bin, test, example and bench targets declared in crate manifests."""
    paths = set()
    for crate in crate_dirs:
        data = read(posixpath.join(crate, "Cargo.toml"))
        if data is None:
            continue
        try:
            doc = tomllib.loads(data.decode("utf-8"))
        except (UnicodeDecodeError, tomllib.TOMLDecodeError):
            continue
        for kind in ROOT_ONLY_TARGETS:
            for entry in doc.get(kind) or []:
                if isinstance(entry, dict) and isinstance(entry.get("path"), str):
                    paths.add(posixpath.normpath(posixpath.join(crate, entry["path"])))
    return frozenset(paths)


def _within(path, directory):
    """Is `path` covered by an external target directory's input? The root ('') covers its `*.rs` files only."""
    if directory == "":
        return "/" not in path and path.endswith(".rs")
    return path.startswith(f"{directory}/")


def external_root_targets(read, crate_dirs):
    """{crate: [directory]} of declared bin, test, example and bench targets outside the crate.

    Such a target and the `mod` files beside it are compiled for the declaring crate
    only, so their escapes belong to that crate, root-only.
    """
    result = {}
    for crate in crate_dirs:
        data = read(posixpath.join(crate, "Cargo.toml"))
        if data is None:
            continue
        try:
            doc = tomllib.loads(data.decode("utf-8"))
        except (UnicodeDecodeError, tomllib.TOMLDecodeError):
            continue
        for kind in ROOT_ONLY_TARGETS:
            for entry in doc.get(kind) or []:
                if isinstance(entry, dict) and isinstance(entry.get("path"), str):
                    path = posixpath.normpath(posixpath.join(crate, entry["path"]))
                    if not path.startswith(f"{crate}/") and not path.startswith("../"):
                        result.setdefault(crate, set()).add(posixpath.dirname(path))
    return {crate: sorted(dirs) for crate, dirs in result.items()}


def escape_problem(escapes, crate, target, origin, root_only, descendants=()):
    """None when a registration covers the escape in the right scope; else a report.

    A file target must match an input glob itself. A directory target (with
    tracked `descendants`) is covered when every tracked path below it matches.
    An enumerated list of today's files therefore covers the directory; a file
    added later is uncovered again, and `coverage --strict` in the required
    host-quality check reports it on that pull request. A directory without
    tracked files is treated as a file target.
    """
    # Evidence alone registers only an unresolvable target: a known target must be in the inputs,
    # or an include that changed its target on the same line would keep an outdated registration.
    matching = [escape for escape in escapes if escape["crate"] == crate and (
        (target is None and origin in escape.get("evidence", []))
        or (target is not None and (
            all(first_match(escape["inputs"], path) for path in descendants) if descendants
            else first_match(escape["inputs"], target))))]
    if not matching:
        return f"escape-unregistered: {crate} -> {target} ({origin})"
    if not root_only and all(escape["when"] == "root" for escape in matching):
        # A dependent gate compiles this file too, but `root` attaches it only to the crate's own gate.
        return f"escape-scope-mismatch: {crate} -> {target} ({origin}): library source needs when = \"always\""
    return None


def citation_problem(repo, citation):
    """None when the anchor text is on a line of the cited file; otherwise a report string."""
    file, anchor = citation["cite"].partition(":")[0], citation["anchor"]
    try:
        with open(os.path.join(repo, file), "rb") as handle:
            text = handle.read().decode("utf-8", "replace").split("\n")
    except OSError:
        return f"citation-missing: {file}"
    return None if any(anchor in line for line in text) else f"citation-anchor-missing: {file}"


CITATION_PROBLEMS = ("citation-anchor-missing:", "citation-missing:")


def coverage(repo, catalogue_file):
    report = {"schema": COVERAGE_SCHEMA, "schema_version": SCHEMA_VERSION}
    try:
        import yaml  # noqa: PLC0415 - optional; only coverage needs it
    except ImportError:
        return report | {"status": "coverage-unavailable", "problems": ["PyYAML is not importable"]}
    with open(os.path.join(repo, catalogue_file), "rb") as handle:
        catalogue = tomllib.load(handle)
    problems = [f"catalogue-invalid: {p}" for p in validate(catalogue)]
    if problems:
        return report | {"status": "drift", "problems": problems}
    class DuplicateKey(yaml.YAMLError):
        pass

    class StrictLoader(yaml.BaseLoader):
        """BaseLoader that rejects a repeated mapping key instead of keeping the last value."""

        def construct_mapping(self, node, deep=False):
            seen = set()
            for key_node, _ in node.value:
                key = self.construct_object(key_node, deep=deep)
                if not isinstance(key, str):
                    continue  # BaseLoader itself rejects an unhashable key
                if key in seen:
                    raise DuplicateKey(f"duplicate key {key!r} at line {key_node.start_mark.line + 1}")
                seen.add(key)
            return super().construct_mapping(node, deep=deep)

    workflows = {}
    for pattern in ("*.yml", "*.yaml"):
        for file in sorted(globmod.glob(os.path.join(repo, ".github", "workflows", pattern))):
            relative = ".github/workflows/" + os.path.basename(file)
            with open(file, encoding="utf-8") as handle:
                text = handle.read()
            try:
                workflows[relative] = yaml.load(text, Loader=StrictLoader)  # noqa: S506
            except DuplicateKey as error:
                problems.append(f"workflow-duplicate-key: {relative}: {error}")
                # Still compare the last-wins parse, so the other checks keep reporting.
                workflows[relative] = yaml.load(text, Loader=yaml.BaseLoader)  # noqa: S506
    problems += workflow_problems(workflows, catalogue)
    for workflow in catalogue["workflow"]:
        for citation in workflow.get("obligation", []):
            problem = citation_problem(repo, citation)
            if problem:
                kind, _, detail = problem.partition(": ")
                problems.append(f"{kind}: {workflow['path']}: {detail}")

    def read_disk(path):
        try:
            with open(os.path.join(repo, path), "rb") as handle:
                return handle.read()
        except OSError:
            return None

    execs = executions(catalogue)
    for execution in execs:
        for root in execution_roots(execution):
            if read_disk(root) is None:
                problems.append(f"cargo-root-missing: {execution['id']}: {root}")
    try:
        attach_globs(catalogue, execs, [read_disk], require_roots=False)  # reported above
    except Full as reason:
        problems.append(f"closure-failed: {reason.code}: {reason.detail}")
        return report | {"status": "drift", "problems": problems}
    crate_dirs = set()
    for execution in execs:
        crate_dirs.update(execution.get("crate_dirs", []))
    code, out = git(repo, "ls-files", "-s", "-z")
    if code != 0:
        problems.append("git-ls-files-failed")
        out = b""
    tracked, symlinks = [], []
    for entry in out.split(b"\0"):
        if entry:
            meta, _, path = entry.partition(b"\t")
            tracked.append(os.fsdecode(path))
            if meta.startswith(b"120000 "):
                symlinks.append(tracked[-1])
    tracked = sorted(set(tracked))  # one entry per path, also during a merge conflict
    escapes = catalogue.get("crate_escape", [])
    root_targets = root_target_paths(read_disk, crate_dirs)
    external = external_root_targets(read_disk, crate_dirs)
    for crate, target, origin, root_only in scan_escapes(repo, crate_dirs, tracked, root_targets, external):
        below = [path for path in tracked if target and path.startswith(target + "/")]
        problem = escape_problem(escapes, crate, target, origin, root_only, descendants=below)
        if problem:
            problems.append(problem)
    all_globs = sorted({pattern for execution in execs for pattern in execution["globs"]})
    for path in symlinks:
        # A symlink can pull content from outside the inputs without changing in the diff.
        if first_match(all_globs, path):
            problems.append(f"symlink-input: {path}")
    always, _hits, unknown = classify(tracked, catalogue["policy"], execs)
    # Obligation citations document why a gate exists; they never change a plan,
    # so their drift (lines move whenever an ADR is added on top) does not fail --strict.
    blocking = sorted({p for p in problems if not p.startswith(CITATION_PROBLEMS)})
    report |= {"status": "drift" if problems or unknown else "clean",
               "strict_status": "drift" if blocking or unknown else "clean",
               "problems": sorted(set(problems)),
               "counts": {"workflows": len(workflows), "jobs": sum(len(w["job"]) for w in catalogue["workflow"]),
                          "executions": len(execs), "tracked_paths": len(tracked),
                          "always_full_paths": len(always), "unclassified_paths": len(unknown)},
               "unclassified": unknown[:100]}
    return report


# ---------------------------------------------------------------- CLI

def build_parser():
    parser = argparse.ArgumentParser(prog="ci_impact.py", description=__doc__.split("\n")[0])
    sub = parser.add_subparsers(dest="command", required=True)
    check = sub.add_parser("validate", help="structurally validate a catalogue file")
    check.add_argument("catalogue")
    plan = sub.add_parser("plan", help="write a deterministic selection plan (never fails)")
    plan.add_argument("--event", required=True)
    plan.add_argument("--base-sha", default="", help="PR base tip, merge-group base or push 'before'")
    plan.add_argument("--head-sha", required=True)
    plan.add_argument("--tested-sha", default="", help="commit under test (PR merge ref); default head")
    plan.add_argument("--base-ref", default="",
                      help="target branch of a pull_request or merge_group, or the pushed branch")
    plan.add_argument("--repo", default=".")
    plan.add_argument("--catalogue", default=CATALOGUE_PATH, help="repository-relative catalogue path")
    plan.add_argument("--out", default="-", help="plan JSON file, '-' for stdout")
    plan.add_argument("--summary", default="", help="append a Markdown summary to this file")
    plan.add_argument("--no-fetch", action="store_true", help="never run git fetch")
    jobs = sub.add_parser("jobs", help="GitHub outputs for one workflow's select job (phase 4)")
    jobs.add_argument("--plan", required=True, help="plan JSON from the trusted base selector")
    jobs.add_argument("--workflow", required=True, help=".github/workflows/<id>.yml")
    jobs.add_argument("--tested-sha", required=True, help="github.sha of the calling run")
    jobs.add_argument("--catalogue", default=CATALOGUE_PATH, help="the checkout's catalogue (matrix data)")
    jobs.add_argument("--mode", default="", help="select-ci's mode output; only 'select' may narrow")
    jobs.add_argument("--base-ref", default="", help="target branch the plan must describe")
    jobs.add_argument("--repo", default=".")
    built = sub.add_parser("built", help="fail when this job compiled a part its workflow may skip")
    built.add_argument("--catalogue", default=CATALOGUE_PATH)
    built.add_argument("--workflow-ref", required=True, help="github.workflow_ref of the calling run")
    built.add_argument("--require", action="store_true", help="also fail when no dependency file exists")
    built.add_argument("roots", nargs="+", help="directories that hold cargo output")
    report = sub.add_parser("coverage", help="report catalogue drift as JSON (exit 0 unless --strict)")
    report.add_argument("--repo", default=".")
    report.add_argument("--catalogue", default=CATALOGUE_PATH)
    report.add_argument("--strict", action="store_true",
                        help="exit 1 unless the status is clean (host-quality gate)")
    return parser


def main(argv=None):
    args = build_parser().parse_args(argv)
    if args.command == "validate":
        try:
            with open(args.catalogue, "rb") as handle:
                problems = validate(tomllib.load(handle))
        except (OSError, tomllib.TOMLDecodeError) as error:
            problems = [f"unreadable catalogue: {type(error).__name__}: {error}"]
        for problem in problems:
            print(f"ci-impact: invalid: {json.dumps(problem)}")
        if not problems:
            print("ci-impact: catalogue valid")
        return 1 if problems else 0
    if args.command == "jobs":
        try:
            with open(args.plan, encoding="ascii") as handle:
                plan = json.load(handle)
        except (OSError, ValueError) as error:
            # No usable plan (for example a failed planner step) never narrows: everything runs.
            print(f"ci-impact: jobs: no usable plan ({type(error).__name__}: {error}); "
                  "running every job and variant", file=sys.stderr)
            plan = {}
        try:
            with open(os.path.join(args.repo, args.catalogue), "rb") as handle:
                catalogue = tomllib.load(handle)
            outputs = select_outputs(plan, catalogue, args.workflow, args.tested_sha, args.mode, args.base_ref, repo=args.repo)
        except (OSError, ValueError, KeyError, TypeError, AttributeError, tomllib.TOMLDecodeError) as error:
            # The select job fails; GitHub then skips its dependents and merge-hold blocks.
            print(f"ci-impact: jobs: {type(error).__name__}: {error}", file=sys.stderr)
            return 1
        for key, value in outputs.items():
            print(f"{key}={value}")
        return 0
    if args.command == "built":
        workflow = args.workflow_ref.partition("@")[0].split("/", 2)[-1]
        with open(args.catalogue, "rb") as handle:
            found, count = skipped_part_files(tomllib.load(handle), workflow, args.roots)
        for path in found[:MAX_DETAIL]:
            print(f"ci-impact: {workflow} compiled {path}, which its pull request filter skips: remove it "
                  "from policy.unrelated or from this workflow", file=sys.stderr)
        print(f"ci-impact: skipped parts: {len(found)} compiled; dependency files: {count}")
        return 1 if found or (args.require and count == 0) else 0
    if args.command == "coverage":
        try:
            report = coverage(args.repo, args.catalogue)
        except Exception as error:  # a report, never a gate
            report = {"schema": COVERAGE_SCHEMA, "schema_version": SCHEMA_VERSION,
                      "status": "coverage-error", "problems": [f"{type(error).__name__}: {error}"]}
        print(json.dumps(report, indent=2, sort_keys=True, ensure_ascii=True))
        if args.strict and report.get("strict_status") != "clean":
            print(f"ci-impact: coverage status {report.get('status')!r}; the catalogue must match "
                  "the workflows and sources (docs/CI-CONTRACT.md)", file=sys.stderr)
            return 1
        if args.strict and report.get("status") != "clean":
            print("ci-impact: warning: obligation citations drifted; update their line numbers "
                  "(not blocking: citations never change a plan)", file=sys.stderr)
        return 0
    try:
        with open(os.path.abspath(__file__), "rb") as handle:
            selector_bytes = handle.read()
        plan = make_plan(args.repo, args.event, args.base_sha, args.head_sha, args.tested_sha,
                         args.catalogue, selector_bytes, allow_fetch=not args.no_fetch,
                         base_ref=args.base_ref)
    except Exception as error:
        plan = minimal_full_plan(args.event, f"selector-error:{type(error).__name__}",
                                 args.base_sha, args.head_sha, args.tested_sha)
    try:
        # The summary goes first: the plan is published only after every other output succeeded.
        if args.summary:
            with open(args.summary, "a", encoding="utf-8") as handle:
                handle.write(summary_markdown(plan))
        publish_plan(args.out, plan)
    except Exception as error:  # never leave a select plan behind a failed output
        print(f"ci-impact: output-error: {type(error).__name__}", file=sys.stderr)
        plan = minimal_full_plan(args.event, f"output-error:{type(error).__name__}",
                                 args.base_sha, args.head_sha, args.tested_sha)
        try:
            publish_plan(args.out, plan)
        except Exception:
            if args.out != "-":
                # A consumer must not read an earlier run's plan from --out.
                discard_stale_plan(args.out, plan)
            sys.stdout.write(plan_text(plan))
    print(f"ci-impact: mode={plan['mode']} plan_id={plan['plan_id']}", file=sys.stderr)
    return 0


def carry_leaf_checks(matrix, requested):
    """Keep running individual checks while the base plan still requires their names.

    Only the checkout supplies manifests, flags and toolchains. A plan can add
    actual executions, never remove a group or synthesize a passing result.
    """
    groups = {"ai-contracts", "power-devices", "document-tools", "media-tools"}
    aliases = {"model-store-contract": "ai-model-reader", "reference-forward": "ai-reference-forward"}
    present = {row["component"] for row in matrix}
    extra = []
    for row in matrix:
        if row["component"] not in groups:
            continue
        for manifest in row["manifest"].split():
            directory = posixpath.basename(posixpath.dirname(manifest))
            name = aliases.get(directory, directory)
            if name not in present and f"component-leaves#component-quality/{name}" in requested:
                extra.append(dict(row, component=name, manifest=manifest))
                present.add(name)
    return matrix + extra


QUEUE_LEAVES = frozenset(f"component-leaves#component-quality/{leaf}" for leaf in (
    "ai-contracts", "diagnostics-help", "download-portal", "image-viewer", "power-devices",
    "document-tools", "media-tools", "net-config", "net-fetch",
))


def queue_exclusions(repo, plan, tested_sha):
    """Only omit reviewed executions on agreement with a fresh plan from protected main's merge base."""
    if (not repo or os.environ.get("GITHUB_EVENT_NAME") != "merge_group"
            or os.environ.get("GITHUB_SHA") != tested_sha or not SHA_RE.fullmatch(tested_sha or "")
            or plan.get("event") != "merge_group" or plan.get("ref") != "refs/heads/main"):
        return set()
    try:
        if git(repo, "rev-parse", "HEAD") != (0, (tested_sha + "\n").encode("ascii")):
            return set()
        code, raw = git(repo, "merge-base", "--all", tested_sha, "refs/remotes/origin/main")
        base = raw.strip().decode("ascii")
        if code or not SHA_RE.fullmatch(base):
            return set()
        with open(__file__, "rb") as source:
            checked = make_plan(repo, "merge_group", base, tested_sha, tested_sha,
                                selector_bytes=source.read(), allow_fetch=False, base_ref="main")
    except (OSError, ValueError, subprocess.SubprocessError):
        return set()
    # select-ci passes the full ref, merge-hold the short name. The ref enters plan_id.
    if (checked.get("mode") != "select" or checked.get("policy_mode") != "select"
            or not checked["selector"]["trusted"] or checked["catalogue"]["source_sha"] != base
            or checked["shas"]["merge_base"] != base or checked.get("filter_eval_uncertain")):
        return set()
    checked["ref"] = plan["ref"]
    checked["plan_id"] = plan_digest(checked)
    if plan != checked:
        return set()
    return {row["id"] for row in checked["excluded"] if row["reason"] == "no-input-match"
            and (row["id"] == "app-management-quality#app-package-quality"
                 or row["id"] in QUEUE_LEAVES)}


def select_outputs(plan, catalogue, workflow_path, tested_sha, mode="", base_ref="", *, repo=None):
    """Outputs of a workflow's `select` job: run-<job> and, for variant jobs, matrix-<job>.

    Except for the explicit queue exclusions below, narrowing requires a trusted pull_request select-mode
    plan under policy mode `select`, made for this run's tested commit. Otherwise
    (full plans, rollback `policy.mode = "full"`, `enforce`, push, dispatch, an
    untrusted selector or a stale plan) every job and variant runs. An execution
    the base catalogue does not know yet (a new job or variant) always runs.
    The matrix data comes from this checkout's catalogue, validated by host-quality;
    merge-hold judges the result against its own base-side plan.

    `mode` is select-ci's mode output (forced to full when the base selector did
    not run) and `base_ref` the target branch; the plan must agree with both and
    come from the base catalogue. This rendering runs the checkout's own copy of
    this file, so it is a convenience, not a control: only merge-hold decides.
    """
    problems = validate(catalogue)
    if problems:
        raise ValueError(f"invalid catalogue: {problems[:3]}")
    workflow = next((wf for wf in catalogue["workflow"] if wf["path"] == workflow_path), None)
    if workflow is None:
        raise ValueError(f"{workflow_path} is not registered")
    if not isinstance(plan, dict):
        plan = {}
    shas = plan.get("shas") if isinstance(plan.get("shas"), dict) else {}
    source = plan.get("catalogue") if isinstance(plan.get("catalogue"), dict) else {}
    selector = plan.get("selector") if isinstance(plan.get("selector"), dict) else {}
    rows = [plan.get("selected"), plan.get("excluded")]
    well_formed = all(isinstance(group, list) and all(
        isinstance(row, dict) and isinstance(row.get("id"), str) for row in group) for group in rows)
    narrow = (well_formed and mode == "select" and plan.get("event") == "pull_request"
              and plan.get("mode") == "select" and plan.get("policy_mode") == "select"
              and selector.get("trusted") is True
              and bool(base_ref) and plan.get("ref") == base_ref
              and shas.get("tested") == tested_sha
              and SHA_RE.fullmatch(str(shas.get("base") or "")) is not None
              and source.get("source_sha") == shas.get("base"))
    selected = {row["id"] for row in plan.get("selected", [])} if narrow else set()
    known = selected | {row["id"] for row in plan.get("excluded", [])} if narrow else set()
    outputs = {"narrowed": "true" if narrow else "false", "plan-id": str(plan.get("plan_id"))}
    excluded = set()
    if (workflow_path in (".github/workflows/app-management-quality.yml", ".github/workflows/component-leaves.yml")
            and mode == "select" and base_ref == "refs/heads/main"):
        excluded = queue_exclusions(repo, plan, tested_sha)
    by_job = {}
    for execution in executions(catalogue):
        if execution["workflow"] is workflow:
            by_job.setdefault(execution["job"]["id"], []).append(execution)
    for job_id, execs in by_job.items():
        if job_id == "select":
            continue
        chosen = [x for x in execs if not narrow or x["id"] in selected or x["id"] not in known]
        if excluded:
            chosen = [x for x in chosen if x["id"] not in excluded]
            if len(chosen) < len(execs):
                outputs["narrowed"] = "true"
        outputs[f"run-{job_id}"] = "true" if chosen else "false"
        variants = [x["variant"] for x in (chosen or execs) if x["variant"] is not None]
        if variants:
            matrix = [v["matrix"] for v in variants]
            if workflow_path == ".github/workflows/component-leaves.yml" and job_id == "component-quality" and well_formed:
                matrix = carry_leaf_checks(matrix, {row["id"] for row in plan["selected"]})
            outputs[f"matrix-{job_id}"] = canonical({"include": matrix})
    return outputs


def crate_names(manifest):
    """The names under which cargo writes the output of one manifest."""
    with open(manifest, "rb") as handle:
        data = tomllib.load(handle)
    names = [data.get("package", {}).get("name"), data.get("lib", {}).get("name")]
    return {name.replace("-", "_") for name in names + [item.get("name") for item in data.get("bin", [])] if name}


def skipped_part_files(catalogue, workflow, roots, repo="."):
    """(what this job compiled of the parts its pull_request filter skips, number of dependency files).

    Cargo writes one `.d` file per target with every source file it read, so this follows each crate,
    include and build profile as they are now (ADR-CI-PR-SELECTION-20261223). Test builds name
    files relative to an unknown workspace: such a file is a skipped one when every tracked file with
    that ending is, and the crate name in the file name covers endings as common as `src/lib.rs`."""
    entry = next(entry for entry in catalogue["workflow"] if entry["path"] == workflow)
    skipped = unrelated_globs(entry.get("trigger", {}).get("pull_request", {}), catalogue["policy"])
    if not skipped:
        return [], None
    repo, inside, outside = os.path.realpath(repo), set(), set()
    code, listed = git(repo, "ls-files", "-z")
    if code:
        raise OSError("git ls-files failed")
    tracked = {}
    for path in listed.decode("utf-8", "surrogateescape").split("\0"):
        tracked.setdefault(os.path.basename(path), []).append(path)
    for manifest in tracked.get("Cargo.toml", []):
        part = first_match(skipped, manifest.removesuffix("Cargo.toml") + "src/lib.rs")
        (inside if part else outside).update(crate_names(os.path.join(repo, manifest)))

    @functools.lru_cache(None)
    def skipped_file(path):
        if os.path.isabs(path):
            path = os.path.relpath(path, repo)
            return path if first_match(skipped, path) else None
        ending = "/" + re.sub(r"^(\.\./)+", "", path)
        same = [name for name in tracked.get(os.path.basename(path), []) if ("/" + name).endswith(ending)]
        return same[0] if same and all(first_match(skipped, name) for name in same) else None

    found, count = {None}, 0
    for directory, _, names in (step for root in roots for step in os.walk(root)):
        for name in names:
            if not name.endswith(".d"):
                continue
            count += 1
            crate = re.sub(r"-[0-9a-f]{16}$", "", name[:-2]).replace("-", "_")
            found.update({crate, crate.removeprefix("lib")} & (inside - outside))
            with open(os.path.join(directory, name), encoding="utf-8", errors="surrogateescape") as handle:
                words = handle.read().replace("\\ ", "\0").split()
            for word in words:
                found.add(skipped_file(os.path.normpath(word.rstrip(":").replace("\0", " "))))
    return sorted(found - {None}), count


def discard_stale_plan(out, plan):
    """Remove `out`, else overwrite it in place with `plan`, else say on stderr that it remains."""
    try:
        os.unlink(out)
        return
    except FileNotFoundError:
        return
    except OSError:
        pass
    try:  # the file may be writable where its directory is not; never write through a symlink
        nofollow = getattr(os, "O_NOFOLLOW", None)
        if nofollow is None:  # without O_NOFOLLOW a symlink could be followed: report instead
            raise OSError("O_NOFOLLOW unavailable")
        with os.fdopen(os.open(out, os.O_WRONLY | os.O_TRUNC | nofollow), "w", encoding="utf-8") as handle:
            handle.write(plan_text(plan))
    except OSError:
        print(f"ci-impact: stale-plan-not-removed: {json.dumps(out)}", file=sys.stderr)


def plan_text(plan):
    return json.dumps(plan, indent=2, sort_keys=True, ensure_ascii=True) + "\n"


def publish_plan(out, plan):
    """Write the plan to stdout, or atomically to `out` (temporary file, then rename)."""
    text = plan_text(plan)
    if out == "-":
        sys.stdout.write(text)
        return
    directory = os.path.dirname(os.path.abspath(out))
    os.makedirs(directory, exist_ok=True)
    handle = tempfile.NamedTemporaryFile("w", encoding="ascii", dir=directory, prefix=".plan-", delete=False)
    try:
        with handle:
            handle.write(text)
        os.replace(handle.name, out)
    except BaseException:
        with contextlib.suppress(OSError):
            os.unlink(handle.name)
        raise


if __name__ == "__main__":
    sys.exit(main())
