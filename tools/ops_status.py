#!/usr/bin/env python3
"""Read pull request status from the shared watcher snapshot instead of the GitHub API.

Issue #494, operations layer step 1 (central status processing). The PR guard's
read-only watcher already fetches every open pull request with one paginated
GraphQL query on the monitor App token and writes the result atomically to a
JSON snapshot. Specialist sessions that run `gh pr view` or `gh pr checks` for
routine status spend the personal login's REST and GraphQL quota on the same
facts. This reader answers those questions from the snapshot and makes no
network request.

It fails closed: an unset, unreadable or malformed snapshot, a snapshot older
than --max-age, a pull request missing from it, or a head other than --head
gives a non-zero exit, never a status that looks current. A mutation (push,
enqueue, merge, rerun) still needs its own exact-head live check; this reader
only replaces routine status reads.

Usage:
  NOS_OPS_STATUS=<snapshot.json> ops_status.py pr 1032 [1064 ...] [--head SHA] [--json]
  NOS_OPS_STATUS=<snapshot.json> ops_status.py queue [--json]

Exit codes: 0 ok, 2 snapshot unavailable or invalid, 3 stale, 4 pull request
not in the snapshot (closed, merged or not yet observed), 5 head mismatch,
64 command-line usage error.
"""
import argparse
import datetime
import json
import os
import re
import sys

ENV = "NOS_OPS_STATUS"
DEFAULT_MAX_AGE = 600  # the watcher backs off to 240 s when quiet, plus a 25 s debounce and the query


FIELDS = ("head", "draft", "mss", "rollup", "pending", "failing", "open_threads", "queued", "qpos")
MERGE_STATES = ("DIRTY", "UNKNOWN", "BLOCKED", "BEHIND", "DRAFT", "UNSTABLE", "HAS_HOOKS", "CLEAN")
QUEUE_STATES = (None, "QUEUED", "AWAITING_CHECKS", "MERGEABLE", "UNMERGEABLE", "LOCKED")
ROLLUPS = (None, "EXPECTED", "ERROR", "FAILURE", "PENDING", "SUCCESS")
SHA = re.compile(r"[a-fA-F0-9]{7,40}")


class Fail(Exception):
    def __init__(self, code, msg):
        super().__init__(msg)
        self.code = code


def status(record):
    """Project only watcher status fields, never incidental snapshot metadata."""
    p = {field: record[field] for field in FIELDS}
    if not SHA.fullmatch(p["head"]) or not isinstance(p["draft"], bool):
        raise ValueError
    if p["mss"] not in MERGE_STATES or p["rollup"] not in ROLLUPS or p["queued"] not in QUEUE_STATES:
        raise ValueError
    for counter in (p["pending"], p["open_threads"]):
        if type(counter) is not int or counter < 0:
            raise ValueError
    pos = p["qpos"]
    if pos is not None and (p["queued"] is None or type(pos) is not int or pos < 1):
        raise ValueError
    if not isinstance(p["failing"], list) or not all(
        isinstance(name, str) and name and name.isprintable() for name in p["failing"]
    ):
        raise ValueError
    p["head"] = p["head"].lower()
    return p


def unique_object(pairs):
    # A later key must never silently replace a queue entry or an entire PR map.
    obj = dict(pairs)
    if len(obj) != len(pairs):
        raise ValueError
    return obj


def load(path, max_age, now=None):
    if not path:
        raise Fail(2, f"{ENV} is not set; do one live check instead")
    try:
        with open(path) as f:
            snap = json.load(f, object_pairs_hook=unique_object)
        observed = datetime.datetime.strptime(snap["observed"], "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=datetime.timezone.utc)
        if not isinstance(snap["prs"], dict) or not SHA.fullmatch(snap["main"]):
            raise ValueError
        for n, record in snap["prs"].items():
            if not re.fullmatch(r"[1-9][0-9]*", n):
                raise ValueError
            snap["prs"][n] = status(record)
    except (OSError, ValueError, KeyError, TypeError, RecursionError):
        raise Fail(2, "snapshot unreadable or invalid") from None
    now = now or datetime.datetime.now(datetime.timezone.utc)
    exact = (now - observed).total_seconds()
    age = int(exact)
    if exact > max_age or exact < -60:  # a future timestamp is as untrustworthy as an old one
        raise Fail(3, f"snapshot stale: observed {snap['observed']} ({age}s old, limit {max_age}s); do one live check")
    snap["age"] = age
    return snap


def line(n, p):
    q = f" queued={p['queued']}@{p.get('qpos') if p.get('qpos') is not None else '?'}" if p.get("queued") else ""
    return (f"#{n} head {p['head'][:8]} draft={p['draft']} mss={p['mss']} rollup={p['rollup']} "
            f"pending={p['pending']} failing={','.join(p['failing']) or 'none'} threads={p['open_threads']}{q}")


def run(argv, env=os.environ, out=sys.stdout, now=None):
    # The options are accepted before and after the subcommand; SUPPRESS keeps a subparser from resetting them.
    common = argparse.ArgumentParser(add_help=False)
    common.add_argument("--max-age", type=int, default=argparse.SUPPRESS)
    common.add_argument("--json", action="store_true", default=argparse.SUPPRESS)
    ap = argparse.ArgumentParser(prog="ops_status.py", parents=[common])
    sub = ap.add_subparsers(dest="cmd", required=True)
    pr = sub.add_parser("pr", parents=[common])
    pr.add_argument("numbers", nargs="+", type=int)
    pr.add_argument("--head", help="expected head SHA (prefix of at least 7 characters)")
    sub.add_parser("queue", parents=[common])
    try:
        a = ap.parse_args(argv)
    except SystemExit as e:  # argparse uses 2, which here means an unavailable snapshot
        return 64 if e.code == 2 else e.code
    # Not set_defaults: the parent's action objects are shared, so a default there would reset the earlier value.
    a.max_age, a.json, a.head = getattr(a, "max_age", DEFAULT_MAX_AGE), getattr(a, "json", False), getattr(a, "head", None)
    try:
        if a.head is not None and (len(a.numbers) != 1 or not SHA.fullmatch(a.head)):
            raise Fail(64, "--head needs one pull request and a 7-40 digit hexadecimal SHA prefix")
        snap = load(env.get(ENV), a.max_age, now)
        prs = snap["prs"]
        if a.cmd == "queue":
            rows = sorted(((n, p) for n, p in prs.items() if p.get("queued")), key=lambda x: (x[1].get("qpos") is None, x[1].get("qpos") or 0))
        else:
            missing = [str(n) for n in a.numbers if str(n) not in prs]
            if missing:
                raise Fail(4, f"not in snapshot: #{', #'.join(missing)} (closed, merged or not yet observed); do one live check")
            rows = [(str(n), prs[str(n)]) for n in a.numbers]
            if a.head is not None and not rows[0][1]["head"].startswith(a.head.lower()):
                raise Fail(5, f"head mismatch on #{rows[0][0]}: snapshot {rows[0][1]['head'][:12]}, expected {a.head[:12]}")
    except Fail as e:
        print(f"OPS_STATUS_FAIL {e}", file=sys.stderr)
        return e.code
    meta = {"observed": snap["observed"], "age_s": snap["age"], "main": snap["main"]}
    if a.json:
        json.dump({**meta, "prs": dict(rows)}, out, indent=1)
        out.write("\n")
    else:
        out.write(f"snapshot {snap['observed']} ({snap['age']}s old) main {snap['main'][:8]}\n")
        out.writelines(line(n, p) + "\n" for n, p in rows)
    return 0


if __name__ == "__main__":
    sys.exit(run(sys.argv[1:]))
