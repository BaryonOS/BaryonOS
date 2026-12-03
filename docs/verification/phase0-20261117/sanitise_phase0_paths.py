#!/usr/bin/env python3
"""Removal-only sanitisation of local account paths in eight phase0 records.

Run once from the repository root on the unsanitised files of the base commit:
    SANITISE_ACCOUNT=... python3 -I docs/verification/phase0-20261117/sanitise_phase0_paths.py <base-commit>

The account value comes from the environment only and is never written,
printed or logged. The function `sanitise` (R) replaces the literal Linux home
root of that account with `<home>/` and changes no other byte. The script writes
`PROVENANCE.md` and `provenance.json` at the root of each of the eight groups
and refuses to run when any of them exists. A self-check runs before any write.
See ADR-SANITISATION-PROCEDURE-20261202 (in-place exception).
"""
import hashlib
import json
import os
import subprocess
import sys
from pathlib import Path

VER = "docs/verification"
# Path -> exact expected replacement count.
FILES = {
    f"{VER}/phase0-20261117/README.md": 1,
    f"{VER}/phase0-english-guides-20261117/verification.json": 3,
    f"{VER}/phase0-module-guides-english-20261117/verification.json": 2,
    f"{VER}/phase0-product-guides-english-20261117/verification.json": 2,
    f"{VER}/phase0-release-guide-english-20261117/verification.json": 2,
    f"{VER}/phase0-research-index-english-20261117/verification.json": 2,
    f"{VER}/phase0-research-summaries-english-20261117/verification.json": 2,
    f"{VER}/phase0-smp-guide-english-20261117/verification.json": 2,
}
# Dated historical records outside the groups (lesson 4); never re-hashed.
README_RECORDS = {  # record -> top-level field that pins it to a commit
    f"{VER}/issue274-archive-entrypoints-20261118/coverage.json": "source_parent_commit",
    f"{VER}/issue274-combined-language-20261118/collector.json": "source_head",
    f"{VER}/issue274-combined-language-20261118/coverage.json": "source_parent_commit",
    f"{VER}/issue274-hardened-integrity-20261118/output/coverage.json": "source_commit",
    f"{VER}/issue274-language-coverage-20261118/coverage.json": "source_parent_commit",
}
RECEIPT_RECORDS = [
    f"{VER}/phase0-english-integration-20261117/manifest.json",
    f"{VER}/phase0-pr346-main-20261117/integration.json",
    f"{VER}/phase0-pr346-cloud-20261118/integration.json",
]
DECISION = "https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293"


def sanitise(data: bytes, account: str) -> tuple[bytes, int]:
    """R: literal `/home/<account>/` -> `<home>/`; deterministic and idempotent."""
    old = b"/home/" + account.encode("utf-8") + b"/"
    return data.replace(old, b"<home>/"), data.count(old)


def blob_id(data: bytes) -> str:
    return hashlib.sha1(b"blob %d\0" % len(data) + data).hexdigest()


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def git(*args: str) -> bytes:
    return subprocess.run(["git", *args], check=True, capture_output=True).stdout


def entries(obj, path):
    """Yield every dict in a JSON tree whose `path` field equals `path`."""
    if isinstance(obj, dict):
        if obj.get("path") == path:
            yield obj
        for value in obj.values():
            yield from entries(value, path)
    elif isinstance(obj, list):
        for value in obj:
            yield from entries(value, path)


def outside_records(path: str, old: bytes) -> list[dict]:
    """Find and check the dated records that cite the original bytes."""
    found = []
    if path.endswith("README.md"):
        for rec, field in README_RECORDS.items():
            data = json.loads(Path(rec).read_bytes())
            assert [e.get("blob") for e in entries(data, path)] == [blob_id(old)], rec
            found.append({"record": rec, "value": "git_blob", "pinned_commit": data[field]})
    else:
        for rec in RECEIPT_RECORDS:
            data = json.loads(Path(rec).read_bytes())
            hits = list(entries(data, path))
            assert len(hits) == 1, rec
            hit = hits[0]
            assert sha256(old) in (hit.get("sha256"), hit.get("original_sha256")), rec
            found.append({"record": rec, "value": "sha256", "pinned_commit": hit["source_head"]})
    # No other tracked file may record the old hash or blob (condition (b)).
    for needle in (sha256(old), blob_id(old)):
        hits = subprocess.run(["git", "grep", "-il", needle], capture_output=True, text=True).stdout.split()
        assert set(hits) <= {r["record"] for r in found}, path
    return found


def markdown(group: str, prov: dict) -> str:
    f = prov["files"][0]
    rows = "\n".join(f"| `{r['record']}` | {r['value']} | `{r['pinned_commit']}` |" for r in f["outside_records"])
    return f"""# PROVENANCE — sanitised copy in `{group.rsplit('/', 1)[1]}`

**Sanitised copy, not the original.** On 2 December 2026 `{Path(f['path']).name}` in this
group was sanitised in place under the project-owner decision on protected files
and historical evidence ({DECISION}) and ADR-SANITISATION-PROCEDURE-20261202
(in-place exception). This record covers that file only. The original bytes
remain in the repository history at base commit `{prov['base_commit']}`.

## What changed

- Removal-only: the Linux home root of the local account became `<home>/`
  ({sum(f['replacements'].values())} replacement(s)). No other byte changed; line count is unchanged{' and the JSON stays valid' if f['path'].endswith('.json') else ''}.
- Tool: `{prov['tool']}` (function `sanitise`, R), run once with the account
  supplied privately through `SANITISE_ACCOUNT`; the value appears nowhere in the
  repository. `provenance.json` is the machine-readable form of this record.

| | SHA-256 | git blob |
|---|---|---|
| Original | `{f['original_sha256']}` | `{f['original_git_blob']}` |
| Sanitised | `{f['sanitised_sha256']}` | `{f['sanitised_git_blob']}` |

## Classification

- **Binders inside the group:** none.
- **Records outside the group** that cite the original {f['outside_records'][0]['value']}
  (search of the tree for the full SHA-256 and git blob ID): dated historical
  records under lesson 4 of the ADR. They keep the original value and are not
  re-hashed. No live manifest outside the group records an old value.

| Record | Value | Pinned commit |
|---|---|---|
{rows}

  Verify the original at the base commit:
  `git show {prov['base_commit']}:{f['path']} | sha256sum`
  (or `git rev-parse {prov['base_commit']}:{f['path']}` for the blob). The
  record's own pin gives the same bytes where that commit is available:
  `git show <pinned-commit>:{f['path']} | sha256sum`.
- **Criteria:** no criterion in `docs/progress.json` cites this group or the
  records above. **Not signed.**
"""


def main() -> int:
    account = os.environ.get("SANITISE_ACCOUNT", "")
    if len(sys.argv) != 2 or not account:
        print("usage: SANITISE_ACCOUNT=... sanitise_phase0_paths.py <base-commit>", file=sys.stderr)
        return 2
    base = git("rev-parse", sys.argv[1]).decode().strip()
    tool = f"{VER}/phase0-20261117/sanitise_phase0_paths.py"
    outputs = {}
    for path in FILES:
        group = path.rsplit("/", 1)[0]
        for name in ("provenance.json", "PROVENANCE.md"):
            if Path(group, name).exists():
                print("refused: provenance record exists", file=sys.stderr)
                return 2
    for path, expected in FILES.items():
        group = path.rsplit("/", 1)[0]
        old = Path(path).read_bytes()
        assert old == git("show", f"{base}:{path}"), path
        new, count = sanitise(old, account)
        # Self-check before any write.
        assert count == expected, path
        assert account.lower().encode() not in new.lower(), path
        assert old.count(b"\n") == new.count(b"\n"), path
        assert sanitise(new, account) == (new, 0), path
        if path.endswith(".json"):
            json.loads(new)
        prov = {
            "kind": "sanitised-copy",
            "statement": "sanitised copy, not the original",
            "decision": DECISION,
            "procedure": "ADR-SANITISATION-PROCEDURE-20261202, in-place exception",
            "group": group,
            "base_commit": base,
            "tool": tool,
            "redaction_function": "sanitise (R): literal Linux home root of the account -> <home>/",
            "placeholder_classes": ["<home>/"],
            "binders_inside_group": [],
            "files": [{
                "path": path,
                "replacements": {"<home>/": count},
                "original_sha256": sha256(old),
                "original_git_blob": blob_id(old),
                "sanitised_sha256": sha256(new),
                "sanitised_git_blob": blob_id(new),
                "outside_records": outside_records(path, old),
            }],
        }
        text = json.dumps(prov, indent=2) + "\n"
        md = markdown(group, prov)
        assert account.lower() not in (text + md).lower(), path
        outputs[path] = (new, text, md)
    for path, (new, text, md) in outputs.items():
        group = path.rsplit("/", 1)[0]
        Path(path).write_bytes(new)
        Path(group, "provenance.json").write_text(text, encoding="utf-8")
        Path(group, "PROVENANCE.md").write_text(md, encoding="utf-8")
    print(f"files={len(outputs)} replacements={sum(FILES.values())}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
