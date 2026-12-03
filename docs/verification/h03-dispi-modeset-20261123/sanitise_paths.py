#!/usr/bin/env python3
"""Removal-only sanitisation of local account paths in this evidence group.

Project-owner decision of 2 December 2026 on protected files and historical evidence
(#667 issuecomment-7342729293), applying the pattern of
docs/verification/gui-idle-20261102/sanitise_paths.py (#699) to the listed files only.
The account name and the GitHub user name are read from environment variables so that
this script never contains the removed values:

    SANITISE_ACCOUNT=<local account> SANITISE_GH_USER=<github user> \
        python3 -I sanitise_paths.py <base-commit>

Rules (placeholders only; no other byte changes), applied to TARGETS only:
  * Linux home directory of the account            -> <home>
  * Windows profile directory of the account        -> <home>
    (drive-letter form, and the WSL mount form /mnt/<drive>/Users/<account>)
  * GitHub user name inside a local path segment    -> <user>
    (GitHub URLs keep it: owner category C decision, public evidence links)
Afterwards every SHA-256 value in this group that equals an earlier hash (original or
intermediate) of a changed file is replaced by its final hash, repeated until nothing
changes; a self-check then fails the run, before any write, unless every binder entry
holds the final hash, no earlier hash remains and only TARGETS and BINDERS changed.
PROVENANCE.md and provenance.json record every file and every binder entry.
Run it once on the unsanitised group of <base-commit>: it refuses to run when
provenance.json already exists, so a rerun cannot erase the record.
"""
import hashlib
import json
import os
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
SKIP = {"PROVENANCE.md", "provenance.json", "sanitise_paths.py"}
TARGETS = [
    "checks/build-default.log",
    "checks/build-dispi.log",
    "checks/build-display-probe.log",
    "checks/build-graphics-g0.log",
    "checks/host-test_qsim_harness.log",
    "checks/run-dispi-negative.log",
    "checks/run-dispi-positive.log",
    "checks/run-display-probe.log",
    "checks/run-graphics-g0.log",
    "checks/smoke.log",
    "negative/result.json",
    "positive/qmp-trace.json",
    "positive/result.json",
]
BINDERS = [
    "SHA256SUMS",
    "positive/result.json",
]


def sha(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def main() -> int:
    account = os.environ.get("SANITISE_ACCOUNT", "")
    gh_user = os.environ.get("SANITISE_GH_USER", "")
    if not account or not gh_user or len(sys.argv) != 2:
        print("set SANITISE_ACCOUNT and SANITISE_GH_USER; pass the base commit", file=sys.stderr)
        return 2
    base = sys.argv[1]
    if (HERE / "provenance.json").exists():
        print("provenance.json exists: run only once, on the unsanitised group of the base commit",
              file=sys.stderr)
        return 2
    acct = re.escape(account.encode())
    rules = [
        (re.compile(rb"/home/" + acct + rb"(?![A-Za-z0-9_-])"), b"<home>"),
        (re.compile(rb"[Cc]:(?:\\\\|\\|/)+Users(?:\\\\|\\|/)+" + acct + rb"(?![A-Za-z0-9_-])"), b"<home>"),
        (re.compile(rb"/mnt/[A-Za-z]/Users/" + acct + rb"(?![A-Za-z0-9_-])"), b"<home>"),
        (re.compile(rb"(?<!github\.com/)(?<!repos/)" + re.escape(gh_user.encode())
                    + rb"(?=-[A-Za-z0-9-]+/)"), b"<user>"),
    ]
    files = sorted(p for p in HERE.rglob("*")
                   if p.is_file() and p.name not in SKIP and "__pycache__" not in p.parts)
    targets = {HERE / t for t in TARGETS}
    allowed = targets | {HERE / b for b in BINDERS}
    if not targets <= set(files):
        print("a target file is missing", file=sys.stderr)
        return 2
    original = {p: p.read_bytes() for p in files}
    current = dict(original)
    for p in targets:
        data = current[p]
        for rx, rep in rules:
            data = rx.sub(rep, data)
        current[p] = data

    path_changed = sorted(p for p in files if current[p] != original[p])
    old_hash = {p: sha(original[p]) for p in files}

    # Every hash a file has had; a file can change in several rounds, so earlier values
    # (original and intermediate) are all remapped to the newest.
    history = {p: [old_hash[p]] for p in files}
    entries = {}  # (binder, bound file) -> entry; old_sha256 is the value in the original binder
    for _ in range(10):
        mapping = {}  # earlier hash -> (newest hash, bound file)
        for p, seen in history.items():
            new = sha(current[p])
            if seen[-1] != new:
                seen.append(new)
            mapping.update({old: (new, p) for old in seen[:-1]})
        progress = False
        for p in files:
            data = current[p]
            for old, (new, target) in mapping.items():
                count = data.count(old.encode())
                if count:
                    data = data.replace(old.encode(), new.encode())
                    entry = entries.setdefault((p, target), {
                        "binder": str(p.relative_to(HERE)), "binds": str(target.relative_to(HERE)),
                        "hash_of": "file", "entries": count, "old_sha256": old})
                    entry["new_sha256"] = new
            if data != current[p]:
                current[p] = data
                progress = True
        if not progress:
            break
    else:
        print("re-hash did not converge", file=sys.stderr)
        return 1
    binder_log = list(entries.values())
    # Self-check before any write: each binder entry holds the final hash of its target,
    # no earlier hash of a changed file is left anywhere in the group, and nothing outside
    # TARGETS and BINDERS changed.
    wrong = [e for e in binder_log if e["new_sha256"] != sha(current[HERE / e["binds"]])]
    earlier = {h for seen in history.values() for h in seen[:-1]}
    stale = [p for p in files if any(h.encode() in current[p] for h in earlier)]
    changed = sorted(p for p in files if current[p] != original[p])
    outside = [p for p in changed if p not in allowed]
    if wrong or stale or outside:
        print(f"self-check failed: {len(wrong)} binder entries, {len(stale)} files with an earlier hash,"
              f" {len(outside)} files outside the allowed set", file=sys.stderr)
        return 1
    for p in changed:
        p.write_bytes(current[p])
    record = {
        "decision": "https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293",
        "pattern": "docs/verification/gui-idle-20261102/sanitise_paths.py (#699)",
        "base_commit": base,
        "kind": "sanitised copy, not the original",
        "changed_bytes": "local account paths replaced by <home> and <user>; dependent SHA-256 values re-hashed",
        "files": [{"path": str(p.relative_to(HERE)), "original_sha256": old_hash[p],
                   "sanitised_sha256": sha(current[p]),
                   "reason": "paths" if p in path_changed else "re-hashed binder"} for p in changed],
        "binder_entries": binder_log,
    }
    (HERE / "provenance.json").write_text(json.dumps(record, indent=2) + "\n", encoding="utf-8")
    print(f"{len(path_changed)} files with paths, {len(changed)} files changed, {len(binder_log)} binder updates")
    return 0


if __name__ == "__main__":
    sys.exit(main())
