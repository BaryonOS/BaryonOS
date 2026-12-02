#!/usr/bin/env python3
"""Removal-only sanitisation of local account paths in the flat stack130 group.

Run once from the repository root on the unsanitised files of the base commit:
    SANITISE_ACCOUNT=... python3 -I docs/verification/stack130-sanitise_paths.py <base-commit>

The account value comes from the environment only and is never written,
printed or logged. The function `sanitise` (R) replaces the literal Linux home
root of that account with `<home>/` and changes no other byte. The two changed
lines of the live manifest `stack130-SHA256SUMS` are recomputed with coreutils
`sha256sum` (cross-checked against hashlib); its format and order stay as they
were. The script writes `stack130-PROVENANCE.md` and `stack130-provenance.json`
at the flat-group root and refuses to run when either exists. A self-check
runs before any write. See ADR-SANITISATION-PROCEDURE-20261202 (in-place
exception).
"""
import hashlib
import json
import os
import subprocess
import sys
from pathlib import Path

VER = "docs/verification"
MANIFEST = f"{VER}/stack130-SHA256SUMS"
# Path -> exact expected replacement count.
FILES = {
    f"{VER}/stack130-validation.json": 8,
    f"{VER}/stack130-integration.json": 1,
}
PROV_JSON = f"{VER}/stack130-provenance.json"
PROV_MD = f"{VER}/stack130-PROVENANCE.md"
TOOL = f"{VER}/stack130-sanitise_paths.py"
DECISION = "https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7342729293"


def sanitise(data: bytes, account: str) -> tuple[bytes, int]:
    """R: literal `/home/<account>/` -> `<home>/`; deterministic and idempotent."""
    old = b"/home/" + account.encode("utf-8") + b"/"
    return data.replace(old, b"<home>/"), data.count(old)


def blob_id(data: bytes) -> str:
    return hashlib.sha1(b"blob %d\0" % len(data) + data).hexdigest()


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def coreutils_sha256(data: bytes) -> str:
    out = subprocess.run(["sha256sum"], input=data, check=True, capture_output=True).stdout
    value = out.split()[0].decode()
    assert value == sha256(data)
    return value


def git(*args: str) -> bytes:
    return subprocess.run(["git", *args], check=True, capture_output=True).stdout


def manifest_entries(data: bytes) -> list[tuple[str, str]]:
    return [tuple(line.split("  ", 1)) for line in data.decode().splitlines()]


def outside_hits(needle: str) -> set[str]:
    out = subprocess.run(["git", "grep", "-il", needle], capture_output=True, text=True).stdout
    return set(out.split())


def markdown(prov: dict) -> str:
    rows = "\n".join(
        f"| `{Path(f['path']).name}` | {f['replacements']['<home>/']} | `{f['original_sha256']}`<br>`{f['original_git_blob']}` "
        f"| `{f['sanitised_sha256']}`<br>`{f['sanitised_git_blob']}` |"
        for f in prov["files"]
    )
    b = prov["binders_inside_group"][0]
    return f"""# PROVENANCE — sanitised copy in the flat `stack130` group

**Sanitised copy, not the original.** On 2 December 2026 `stack130-validation.json`
and `stack130-integration.json` were sanitised in place under the project-owner
decision on protected files and historical evidence ({DECISION}) and
ADR-SANITISATION-PROCEDURE-20261202 (in-place exception). The live manifest
`stack130-SHA256SUMS` was re-hashed for those two entries. This record covers
these three files only. The original bytes remain in the repository history at
base commit `{prov['base_commit']}`.

## What changed

- Removal-only: the Linux home root of the local account became `<home>/`
  ({sum(f['replacements']['<home>/'] for f in prov['files'])} replacement(s)). No other byte changed; line counts are unchanged and
  the JSON stays valid.
- Tool: `{prov['tool']}` (function `sanitise`, R), run once with the account
  supplied privately through `SANITISE_ACCOUNT`; the value appears nowhere in the
  repository. `stack130-provenance.json` is the machine-readable form of this record.

| File | Replacements | Original SHA-256 / git blob | Sanitised SHA-256 / git blob |
|---|---|---|---|
{rows}

## Binder inside the group

`stack130-SHA256SUMS` lists five files with repository-root-relative paths. Only
the two lines above changed, recomputed with coreutils `sha256sum`; order and
format are unchanged. Nothing records the manifest's own hash, so the fixpoint
is reached in one pass. Verify from the repository root:
`sha256sum -c {MANIFEST}`.

| | SHA-256 | git blob |
|---|---|---|
| Original manifest | `{b['original_sha256']}` | `{b['original_git_blob']}` |
| Re-hashed manifest | `{b['sanitised_sha256']}` | `{b['sanitised_git_blob']}` |

## Classification

- **Records outside the group** that cite an original value (search of the tree
  for the full SHA-256, its 12-character prefix and the git blob ID of each of
  the three files): none. The group holds no compressed members.
- **Readers:** no file under `tools/`, `tests/` or `.github/` reads the group.
- **Criteria:** no criterion in `docs/progress.json` cites the group. **Not signed.**
- **Location.** The group has no directory, so this record sits at the flat-group
  root as `stack130-PROVENANCE.md` and `stack130-provenance.json` (location subject
  to B's ruling). The copy route to a new `stack130-sanitised-20261202/` directory
  was not chosen: conditions (a)–(c) of the in-place exception hold, and moving
  the group would break the fixed repository-root-relative paths in the manifest
  and the path citations of `stack130-historical-central.json` by
  `stack130-authorized-delta-check.py` and other records.
- Verify an original at the base commit:
  `git show {prov['base_commit']}:<path> | sha256sum`
  (or `git rev-parse {prov['base_commit']}:<path>` for the blob).
"""


def main() -> int:
    account = os.environ.get("SANITISE_ACCOUNT", "")
    if len(sys.argv) != 2 or not account:
        print("usage: SANITISE_ACCOUNT=... stack130-sanitise_paths.py <base-commit>", file=sys.stderr)
        return 2
    if Path(PROV_JSON).exists() or Path(PROV_MD).exists():
        print("refused: provenance record exists", file=sys.stderr)
        return 2
    base = git("rev-parse", sys.argv[1]).decode().strip()
    old_manifest = Path(MANIFEST).read_bytes()
    assert old_manifest == git("show", f"{base}:{MANIFEST}")
    entries = manifest_entries(old_manifest)
    new_manifest = old_manifest
    files = []
    new_bytes = {}
    olds = {MANIFEST: old_manifest}
    for path, expected in FILES.items():
        old = Path(path).read_bytes()
        assert old == git("show", f"{base}:{path}"), path
        assert (sha256(old), path) in entries, path
        new, count = sanitise(old, account)
        # Self-check before any write.
        assert count == expected, path
        assert account.lower().encode() not in new.lower(), path
        assert old.count(b"\n") == new.count(b"\n"), path
        assert sanitise(new, account) == (new, 0), path
        json.loads(new)
        old_line = f"{sha256(old)}  {path}\n".encode()
        new_line = f"{coreutils_sha256(new)}  {path}\n".encode()
        assert new_manifest.count(old_line) == 1, path
        new_manifest = new_manifest.replace(old_line, new_line)
        olds[path] = old
        new_bytes[path] = new
        files.append({
            "path": path,
            "replacements": {"<home>/": count},
            "original_sha256": sha256(old),
            "original_git_blob": blob_id(old),
            "sanitised_sha256": sha256(new),
            "sanitised_git_blob": blob_id(new),
            "outside_records": [],
        })
    # Fixpoint (lesson 3): every manifest entry holds the hash of the final bytes.
    final = manifest_entries(new_manifest)
    assert [p for _, p in final] == [p for _, p in entries]
    assert sum(a != b for a, b in zip(entries, final)) == len(FILES)
    for digest, path in final:
        assert digest == sha256(new_bytes.get(path) or Path(path).read_bytes()), path
    for path, old in olds.items():
        assert sha256(old).encode() not in new_manifest or path == MANIFEST, path
    # Condition (b): no tracked file other than the manifest records an old value.
    for path, old in olds.items():
        for needle in (sha256(old), sha256(old)[:12], blob_id(old), blob_id(old)[:12]):
            assert outside_hits(needle) <= {MANIFEST}, path
    prov = {
        "kind": "sanitised-copy",
        "statement": "sanitised copy, not the original",
        "decision": DECISION,
        "procedure": "ADR-SANITISATION-PROCEDURE-20261202, in-place exception",
        "group": f"{VER}/stack130-* (flat group bound by {MANIFEST})",
        "base_commit": base,
        "tool": TOOL,
        "redaction_function": "sanitise (R): literal Linux home root of the account -> <home>/",
        "placeholder_classes": ["<home>/"],
        "binders_inside_group": [{
            "path": MANIFEST,
            "recompute": "coreutils sha256sum, two lines, format and order unchanged",
            "original_sha256": sha256(old_manifest),
            "original_git_blob": blob_id(old_manifest),
            "sanitised_sha256": sha256(new_manifest),
            "sanitised_git_blob": blob_id(new_manifest),
        }],
        "files": files,
        "outside_records": [],
        "criteria": [],
        "alternative_not_chosen": f"{VER}/stack130-sanitised-20261202/ (copy route)",
        "signed": False,
    }
    text = json.dumps(prov, indent=2) + "\n"
    md = markdown(prov)
    assert account.lower() not in (text + md).lower()
    for path, new in new_bytes.items():
        Path(path).write_bytes(new)
    Path(MANIFEST).write_bytes(new_manifest)
    Path(PROV_JSON).write_text(text, encoding="utf-8")
    Path(PROV_MD).write_text(md, encoding="utf-8")
    print(f"files={len(new_bytes)} replacements={sum(FILES.values())} manifest_lines=2")
    return 0


if __name__ == "__main__":
    sys.exit(main())
