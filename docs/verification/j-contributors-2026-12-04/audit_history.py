"""Summarise Git history without publishing author names or addresses."""

from __future__ import annotations

import collections
import json
import subprocess
import sys
from pathlib import Path


ROOT = Path(__file__).resolve().parents[2]
INPUT = ROOT / "legal/j10-project-license-scope.json"
OUTPUT = ROOT / "legal/j10-contributor-history.json"


def git(checkout: Path, *args: str) -> str:
    result = subprocess.run(
        ["git", "-C", str(checkout), *args],
        capture_output=True,
        text=True,
        check=True,
    )
    return result.stdout.strip()


def build(checkout: Path) -> dict:
    candidates = json.loads(INPUT.read_text())
    source = candidates["source_commit"]
    if git(checkout, "rev-parse", "HEAD") != source:
        raise ValueError("source checkout is not the selected commit")
    if git(checkout, "status", "--porcelain", "--untracked-files=no"):
        raise ValueError("source checkout has tracked changes")
    paths = sorted({path for package in candidates["packages"]
                    for path in package["registered_files"] + package["unregistered_files"]})
    if len(paths) != 302:
        raise ValueError("candidate source file count changed")

    source_head_identity = git(checkout, "show", "-s", "--format=%ae", source)
    raw = git(checkout, "log", source, "--format=COMMIT%x09%H%x09%ae", "--name-only", "--", *paths)
    commits_by_identity: dict[str, set[str]] = collections.defaultdict(set)
    paths_by_identity: dict[str, set[str]] = collections.defaultdict(set)
    seen_paths: set[str] = set()
    current: tuple[str, str] | None = None
    path_set = set(paths)
    for line in raw.splitlines():
        if line.startswith("COMMIT\t"):
            _, commit, identity = line.split("\t", 2)
            current = (commit, identity)
        elif line in path_set and current is not None:
            commit, identity = current
            commits_by_identity[identity].add(commit)
            paths_by_identity[identity].add(line)
            seen_paths.add(line)
    if seen_paths != path_set:
        raise ValueError("some candidate files have no recorded history")

    others = sorted((identity for identity in commits_by_identity if identity != source_head_identity),
                    key=lambda identity: min(commits_by_identity[identity]))
    labels = {source_head_identity: "source-head-identity"}
    labels.update({identity: f"history-identity-{number}" for number, identity in enumerate(others, 1)})
    other_touched = sorted(set().union(*(paths_by_identity[identity] for identity in others))) if others else []

    blame_lines: dict[str, collections.Counter[str]] = {}
    for path in other_touched:
        raw_blame = git(checkout, "blame", "--line-porcelain", source, "--", path)
        counts: collections.Counter[str] = collections.Counter()
        for line in raw_blame.splitlines():
            if line.startswith("author-mail "):
                identity = line.removeprefix("author-mail ").strip("<>")
                counts[labels.get(identity, "unmapped-history-identity")] += 1
        if not counts:
            raise ValueError(f"no blame lines for {path}")
        blame_lines[path] = counts

    identity_records = []
    for identity in [source_head_identity, *others]:
        if identity not in commits_by_identity:
            continue
        identity_records.append({
            "label": labels[identity],
            "representative_commit": min(commits_by_identity[identity]),
            "history_commit_count": len(commits_by_identity[identity]),
            "candidate_paths_touched": len(paths_by_identity[identity]),
            "current_lines_in_other_touched_paths": sum(
                counts.get(labels[identity], 0) for counts in blame_lines.values()),
        })
    other_current = sorted(path for path, counts in blame_lines.items()
                           if any(label != "source-head-identity" and count > 0
                                  for label, count in counts.items()))
    return {
        "schema": "baryonos.j10-contributor-history.v1",
        "source_commit": source,
        "profile": candidates["profile"],
        "basis": "302 candidate paths in j10-project-license-scope.json at the selected source commit",
        "candidate_paths": len(paths),
        "history_identity_count": len(commits_by_identity),
        "identities": identity_records,
        "paths_with_history_from_other_identities": other_touched,
        "paths_with_current_lines_from_other_identities": other_current,
        "current_line_counts_by_path": {path: dict(sorted(counts.items())) for path, counts in blame_lines.items()},
        "disposition": "Git history and blame do not establish contributor consent, assignment, originality or licence authority. Obtain source/rights evidence for the listed paths; replace material whose provenance cannot be shown.",
        "evidence_limit": "Candidate Cargo reachability can overcount the image. Non-head Git identities may be bots or authorised contributors; source-head identity also does not prove legal ownership. Renames, copied material and AI-assisted origin require separate evidence.",
    }


def main() -> int:
    if len(sys.argv) != 3 or sys.argv[2] not in {"--write", "--check"}:
        print("usage: audit_history.py SOURCE_CHECKOUT --write|--check", file=sys.stderr)
        return 2
    try:
        record = build(Path(sys.argv[1]))
        if sys.argv[2] == "--write":
            OUTPUT.write_text(json.dumps(record, indent=2) + "\n")
        elif json.loads(OUTPUT.read_text()) != record:
            raise ValueError("committed contributor record differs from selected source history")
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError) as error:
        print(f"contributor-history audit failed: {error}", file=sys.stderr)
        return 1
    print(f"candidate paths: {record['candidate_paths']}; history identities: {record['history_identity_count']}; other-history paths: {len(record['paths_with_history_from_other_identities'])}; other-current paths: {len(record['paths_with_current_lines_from_other_identities'])}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
