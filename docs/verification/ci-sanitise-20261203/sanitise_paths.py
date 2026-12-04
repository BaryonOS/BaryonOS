#!/usr/bin/env python3
"""Removal-only sanitisation of local account paths in this evidence group.

Project-owner decision of 2 December 2026 on protected files and historical evidence
(#667 issuecomment-7342729293). The account name and the GitHub user name are read
from environment variables so that this script never contains the removed values:

    SANITISE_ACCOUNT=<local account> SANITISE_GH_USER=<github user> \
        python3 -I sanitise_paths.py <base-commit>

Rules (placeholders only; no other byte changes):
  * Linux home directory of the account            -> <home>
  * Windows profile directory of the account        -> <home>
  * GitHub user name inside a local path segment    -> <user>
    (GitHub URLs keep it: owner category C decision, public evidence links)
  * Local account name as a branch-name prefix      -> <user>
  * R'' X1-X3 (#667 issuecomment-7375806165): WSL home forms -> <home>, backslash-path user -> <user>
Gzip files are sanitised on their decompressed content and recompressed
deterministically (mtime 0, no file name). Afterwards every SHA-256 value in this
group that equals an earlier hash (original or intermediate) of a changed file, or of
a changed gzip file's decompressed content, is replaced by its final hash, repeated
until nothing changes; a self-check then fails the run, before any write, unless every
binder entry holds the final hash and no earlier hash remains. PROVENANCE.md and
provenance.json record every file and every binder entry.
Run it once on the unsanitised group of <base-commit>: it refuses to run when
provenance.json already exists, so a rerun cannot erase the record.
"""
import gzip
import hashlib
import json
import os
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
SKIP = {"PROVENANCE.md", "provenance.json", "sanitise_paths.py"}


def sha(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def decode(p: Path, raw: bytes) -> bytes:
    return gzip.decompress(raw) if p.suffix == ".gz" else raw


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
    rules = [
        (re.compile(rb"/home/" + re.escape(account.encode()) + rb"(?![A-Za-z0-9_-])"), b"<home>"),
        (re.compile(rb"[Cc]:(?:\\\\|\\|/)+Users(?:\\\\|\\|/)+" + re.escape(account.encode())
                    + rb"(?![A-Za-z0-9_-])"), b"<home>"),
        (re.compile(rb"(?<!github\.com/)(?<!repos/)" + re.escape(gh_user.encode())
                    + rb"(?=-[A-Za-z0-9-]+/)"), b"<user>"),
        (re.compile(rb"(?<![A-Za-z0-9_./-])" + re.escape(account.encode()) + rb"(?=/[A-Za-z0-9])"), b"<user>"),
        (re.compile(rb"\\+home\\+" + re.escape(account.encode()) + rb"(?![A-Za-z0-9_-])"), b"<home>"),
        (re.compile(rb"/mnt/[A-Za-z]/Users/" + re.escape(account.encode()) + rb"(?![A-Za-z0-9_-])"), b"<home>"),
        (re.compile(re.escape(gh_user.encode()) + rb"(?=-[A-Za-z0-9-]+\\)"), b"<user>"),
    ]
    files = sorted(p for p in HERE.rglob("*")
                   if p.is_file() and p.name not in SKIP and "__pycache__" not in p.parts)
    raw = {p: p.read_bytes() for p in files}
    original = {p: decode(p, raw[p]) for p in files}  # content as read: decompressed for gzip
    current = dict(original)
    for p in files:
        data = current[p]
        for rx, rep in rules:
            data = rx.sub(rep, data)
        current[p] = data

    def encoded(p: Path) -> bytes:
        if current[p] == original[p]:
            return raw[p]
        return gzip.compress(current[p], compresslevel=9, mtime=0) if p.suffix == ".gz" else current[p]

    path_changed = sorted(p for p in files if current[p] != original[p])
    old_hash = {p: sha(raw[p]) for p in files}
    old_content_hash = {p: sha(original[p]) for p in files if p.suffix == ".gz"}

    def now(p: Path, kind: str) -> str:
        return sha(encoded(p)) if kind == "file" else sha(current[p])

    # Every hash a file has had; a file can change in several rounds, so earlier values
    # (original and intermediate) are all remapped to the newest.
    history = {(p, "file"): [old_hash[p]] for p in files}
    history.update({(p, "decompressed content"): [h] for p, h in old_content_hash.items()})
    entries = {}  # (binder, bound file, kind) -> entry; old_sha256 is the value in the original binder
    for _ in range(10):
        mapping = {}  # earlier hash -> (newest hash, bound file, hash kind)
        for (p, kind), seen in history.items():
            new = now(p, kind)
            if seen[-1] != new:
                seen.append(new)
            mapping.update({old: (new, p, kind) for old in seen[:-1]})
        progress = False
        for p in files:
            data = current[p]
            for old, (new, target, kind) in mapping.items():
                count = data.count(old.encode())
                if count:
                    data = data.replace(old.encode(), new.encode())
                    entry = entries.setdefault((p, target, kind), {
                        "binder": str(p.relative_to(HERE)), "binds": str(target.relative_to(HERE)),
                        "hash_of": kind, "entries": count, "old_sha256": old})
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
    # and no earlier hash of a changed file is left anywhere in the group.
    wrong = [e for e in binder_log if e["new_sha256"] != now(HERE / e["binds"], e["hash_of"])]
    earlier = {h for seen in history.values() for h in seen[:-1]}
    stale = [p for p in files if any(h.encode() in current[p] for h in earlier)]
    if wrong or stale:
        print(f"self-check failed: {len(wrong)} binder entries, {len(stale)} files with an earlier hash",
              file=sys.stderr)
        return 1
    changed = sorted(p for p in files if current[p] != original[p])
    for p in changed:
        p.write_bytes(encoded(p))
    record = {
        "decision": "https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293",
        "base_commit": base,
        "kind": "sanitised copy, not the original",
        "changed_bytes": "local account paths replaced by <home> and <user>; dependent SHA-256 values re-hashed",
        "files": [{"path": str(p.relative_to(HERE)), "original_sha256": old_hash[p],
                   "sanitised_sha256": sha(encoded(p)),
                   **({"original_content_sha256": old_content_hash[p], "sanitised_content_sha256": sha(current[p])}
                      if p in old_content_hash else {}),
                   "reason": "paths" if p in path_changed else "re-hashed binder"} for p in changed],
        "binder_entries": binder_log,
    }
    (HERE / "provenance.json").write_text(json.dumps(record, indent=2) + "\n", encoding="utf-8")
    print(f"{len(path_changed)} files with paths, {len(changed)} files changed, {len(binder_log)} binder updates")
    return 0


if __name__ == "__main__":
    sys.exit(main())
