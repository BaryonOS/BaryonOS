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
Gzip files are sanitised on their decompressed content and recompressed
deterministically (mtime 0, no file name). Afterwards every SHA-256 value in this
group that equals the original hash of a changed file, or of a changed gzip file's
decompressed content, is replaced by the sanitised hash, repeated until nothing
changes. PROVENANCE.md and provenance.json record every file and every binder entry.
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
    binder_log = []
    for _ in range(10):
        mapping = {}  # old hash -> (new hash, bound file, hash kind)
        for p in files:
            if current[p] != original[p]:
                mapping[old_hash[p]] = (sha(encoded(p)), p, "file")
                if p in old_content_hash:
                    mapping[old_content_hash[p]] = (sha(current[p]), p, "decompressed content")
        progress = False
        for p in files:
            data = current[p]
            for old, (new, target, kind) in mapping.items():
                count = data.count(old.encode())
                if count:
                    data = data.replace(old.encode(), new.encode())
                    binder_log.append({"binder": str(p.relative_to(HERE)), "binds": str(target.relative_to(HERE)),
                                       "hash_of": kind, "entries": count, "old_sha256": old, "new_sha256": new})
            if data != current[p]:
                current[p] = data
                progress = True
        if not progress:
            break
    else:
        print("re-hash did not converge", file=sys.stderr)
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
