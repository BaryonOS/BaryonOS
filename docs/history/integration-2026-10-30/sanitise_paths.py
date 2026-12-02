#!/usr/bin/env python3
"""Removal-only sanitisation of local account paths in this archive.

Run once from the repository root on the unsanitised archive:
    SANITISE_ACCOUNT=... python3 -I docs/history/integration-2026-10-30/sanitise_paths.py <base-commit>

The account value comes from the environment only and is never written. The
script replaces the Linux home root and the Windows profile root of that
account with `<home>`, records each sanitised file as a `current_overrides`
entry in `sources.json` (leaving `source_git_blob` and `expected_bytes` as the
dated record of the source), and writes `provenance.json`. It refuses to run
when `provenance.json` exists, so a rerun cannot replace the record. A
self-check runs before any write. See ADR-SANITISATION-PROCEDURE-20261202.
"""
import hashlib
import json
import os
import re
import subprocess
import sys
from pathlib import Path

GROUP = Path("docs/history/integration-2026-10-30")
REASON = "sanitised copy, not the original (ADR-SANITISATION-PROCEDURE-20261202)"
OWN_FILES = {"sources.json", "provenance.json", "PROVENANCE.md", "sanitise_paths.py"}


def blob_id(data: bytes) -> str:
    return hashlib.sha1(b"blob %d\0" % len(data) + data).hexdigest()


def main() -> int:
    account = os.environ.get("SANITISE_ACCOUNT", "")
    if len(sys.argv) != 2 or not account:
        print("usage: SANITISE_ACCOUNT=... sanitise_paths.py <base-commit>", file=sys.stderr)
        return 2
    base = subprocess.run(["git", "rev-parse", sys.argv[1]], check=True,
                          capture_output=True, text=True).stdout.strip()
    if (GROUP / "provenance.json").exists():
        print("refused: provenance.json exists", file=sys.stderr)
        return 2
    acc = re.escape(account)
    # Linux home root; Windows profile root with single or JSON-escaped backslashes.
    rules = [re.compile(r"/home/" + acc + r"(?![A-Za-z0-9_.-])"),
             re.compile(r"[A-Za-z]:(\\{1,2})Users\1" + acc + r"(?![A-Za-z0-9_.-])", re.I)]

    changed = {}
    for path in sorted(GROUP.rglob("*")):
        if not path.is_file() or (path.parent == GROUP and path.name in OWN_FILES):
            continue
        old = path.read_bytes()
        text = old.decode("utf-8")
        count = 0
        for rule in rules:
            text, n = rule.subn("<home>", text)
            count += n
        if count:
            changed[path] = (old, text.encode("utf-8"), count)
    if not changed:
        # A mistyped account must not write an empty record that blocks a rerun.
        print("refused: no account path matched; nothing written", file=sys.stderr)
        return 2

    sources_path = GROUP / "sources.json"
    sources_old = sources_path.read_bytes()
    sources = json.loads(sources_old)
    existing_overrides = list(sources["current_overrides"])
    archive_paths = {f["archive_path"] for f in sources["files"]}
    overrides, records = [], []
    for path, (old, new, count) in changed.items():
        rel = path.as_posix()
        overrides.append({
            "path": rel,
            "reason": REASON,
            "sanitised_sha256": hashlib.sha256(new).hexdigest(),
            "sanitised_git_blob": blob_id(new),
            "sanitised_bytes": len(new),
        })
        records.append({
            "path": rel,
            "bound_by_sources_json": rel in archive_paths,
            "replacements": count,
            "original_sha256": hashlib.sha256(old).hexdigest(),
            "original_git_blob": blob_id(old),
            "sanitised_sha256": hashlib.sha256(new).hexdigest(),
            "sanitised_git_blob": blob_id(new),
        })
    sources["current_overrides"].extend(overrides)
    sources_new = (json.dumps(sources, indent=2, ensure_ascii=False) + "\n").encode("utf-8")

    # Self-check before any write: existing entries unchanged, overrides match
    # the final bytes, no account path left, line counts and JSON validity kept.
    reloaded = json.loads(sources_new)
    assert reloaded["current_overrides"][:len(existing_overrides)] == existing_overrides
    assert reloaded["files"] == json.loads(sources_old)["files"]
    for path, (old, new, _) in changed.items():
        assert old.count(b"\n") == new.count(b"\n"), path
        assert not any(rule.search(new.decode("utf-8")) for rule in rules), path
        if path.suffix == ".json":
            json.loads(new)
    for entry in overrides:
        data = changed[Path(entry["path"])][1]
        assert entry["sanitised_sha256"] == hashlib.sha256(data).hexdigest()
        assert entry["sanitised_git_blob"] == blob_id(data)
        assert entry["sanitised_bytes"] == len(data)

    for path, (_, new, _) in changed.items():
        path.write_bytes(new)
    sources_path.write_bytes(sources_new)
    provenance = {
        "kind": "sanitised-copy",
        "statement": "sanitised copy, not the original",
        "decision": "https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293",
        "procedure": "ADR-SANITISATION-PROCEDURE-20261202, in-place exception",
        "group": GROUP.as_posix(),
        "base_commit": base,
        "tool": (GROUP / "sanitise_paths.py").as_posix(),
        "placeholder_classes": ["<home>"],
        "binder": {
            "path": sources_path.as_posix(),
            "original_sha256": hashlib.sha256(sources_old).hexdigest(),
            "original_git_blob": blob_id(sources_old),
            "sanitised_sha256": hashlib.sha256(sources_new).hexdigest(),
            "sanitised_git_blob": blob_id(sources_new),
            "change": "current_overrides entries appended; files[] and existing overrides byte-identical",
        },
        "files": records,
    }
    (GROUP / "provenance.json").write_text(json.dumps(provenance, indent=2) + "\n", encoding="utf-8")
    print(f"files={len(changed)} replacements={sum(c for _, _, c in changed.values())} overrides={len(overrides)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
