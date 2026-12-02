#!/usr/bin/env python3
"""Replace the personal workspace name in stack130-historical-central.json.

Run once from the repository root on the files of the base commit:
    SANITISE_WORKSPACE=... python3 -I docs/verification/stack130-sanitise_workspace.py <base-commit>

The workspace name comes from the environment only and is never written,
printed or logged. The function `rename` (R) replaces that literal with the
functional role name `project-owner-workspace` and changes no other byte. The
binder chain inside the flat group is then updated: the `sha256` and `bytes`
fields of `historical_central_archive` in `stack130-validation.json`, and the
two matching lines of `stack130-SHA256SUMS` (coreutils `sha256sum`). The script
writes `stack130-PROVENANCE-WORKSPACE.md` and `stack130-provenance-workspace.json`
and refuses to run when either exists. Project-owner decision: #667
issuecomment-7352792950, item 3; ADR-SANITISATION-PROCEDURE-20261202
(in-place exception).
"""
import hashlib
import json
import os
import subprocess
import sys
from pathlib import Path

VER = "docs/verification"
TARGET = f"{VER}/stack130-historical-central.json"
VALIDATION = f"{VER}/stack130-validation.json"
MANIFEST = f"{VER}/stack130-SHA256SUMS"
PROV_JSON = f"{VER}/stack130-provenance-workspace.json"
PROV_MD = f"{VER}/stack130-PROVENANCE-WORKSPACE.md"
TOOL = f"{VER}/stack130-sanitise_workspace.py"
ROLE = "project-owner-workspace"
EXPECTED = 4
DECISION = "https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7352792950"


def rename(data: bytes, workspace: str) -> tuple[bytes, int]:
    """R: literal workspace name -> functional role name; deterministic and idempotent."""
    old = workspace.encode("utf-8")
    return data.replace(old, ROLE.encode()), data.count(old)


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def blob_id(data: bytes) -> str:
    return hashlib.sha1(b"blob %d\0" % len(data) + data).hexdigest()


def coreutils_sha256(data: bytes) -> str:
    value = subprocess.run(["sha256sum"], input=data, check=True, capture_output=True).stdout.split()[0].decode()
    assert value == sha256(data)
    return value


def git(*args: str) -> bytes:
    return subprocess.run(["git", *args], check=True, capture_output=True).stdout


def replace_once(data: bytes, old: bytes, new: bytes) -> bytes:
    assert data.count(old) == 1, old
    return data.replace(old, new)


def affected_overlays(report: dict) -> list[str]:
    return [f"{commit}:{name}" for commit, overlay in report["overlays"].items()
            for name, entry in overlay.items() if ROLE in entry["unified_diff"]]


def record(entry_path: str, old: bytes, new: bytes) -> dict:
    return {"path": entry_path, "original_sha256": sha256(old), "original_git_blob": blob_id(old),
            "sanitised_sha256": sha256(new), "sanitised_git_blob": blob_id(new)}


def main() -> int:
    workspace = os.environ.get("SANITISE_WORKSPACE", "")
    if len(sys.argv) != 2 or not workspace:
        print("usage: SANITISE_WORKSPACE=... stack130-sanitise_workspace.py <base-commit>", file=sys.stderr)
        return 2
    if Path(PROV_JSON).exists() or Path(PROV_MD).exists():
        print("refused: provenance record exists", file=sys.stderr)
        return 2
    base = git("rev-parse", sys.argv[1]).decode().strip()
    olds = {p: Path(p).read_bytes() for p in (TARGET, VALIDATION, MANIFEST)}
    for path, data in olds.items():
        assert data == git("show", f"{base}:{path}"), path

    # Self-check before any write.
    target, count = rename(olds[TARGET], workspace)
    assert count == EXPECTED, count
    assert workspace.encode() not in target and rename(target, workspace) == (target, 0)
    assert olds[TARGET].count(b"\n") == target.count(b"\n")
    report = json.loads(target)
    overlays = affected_overlays(report)
    assert len(overlays) == EXPECTED, overlays

    old_t, new_t = olds[TARGET], target
    validation = replace_once(olds[VALIDATION], f'"sha256": "{sha256(old_t)}"'.encode(),
                              f'"sha256": "{sha256(new_t)}"'.encode())
    validation = replace_once(validation, f'"bytes": {len(old_t)}'.encode(), f'"bytes": {len(new_t)}'.encode())
    archive = json.loads(validation)["historical_central_archive"]
    assert archive == {"path": TARGET, "sha256": sha256(new_t), "bytes": len(new_t)}

    manifest = olds[MANIFEST]
    for path, old, new in ((TARGET, old_t, new_t), (VALIDATION, olds[VALIDATION], validation)):
        manifest = replace_once(manifest, f"{sha256(old)}  {path}\n".encode(),
                                f"{coreutils_sha256(new)}  {path}\n".encode())
    news = {TARGET: new_t, VALIDATION: validation, MANIFEST: manifest}
    for line in manifest.decode().splitlines():
        digest, path = line.split("  ", 1)
        assert digest == sha256(news.get(path) or Path(path).read_bytes()), path
    # No tracked file outside the chain records an old value of the target.
    for needle in (sha256(old_t)[:12], blob_id(old_t)[:12]):
        hits = set(subprocess.run(["git", "grep", "-l", needle], capture_output=True, text=True).stdout.split())
        assert hits <= {VALIDATION, MANIFEST}, hits

    prov = {
        "kind": "sanitised-copy",
        "statement": "sanitised copy, not the original",
        "decision": DECISION,
        "procedure": "ADR-SANITISATION-PROCEDURE-20261202, in-place exception",
        "base_commit": base,
        "tool": TOOL,
        "redaction_function": f"rename (R): literal personal workspace name -> {ROLE}",
        "replacements": {ROLE: count},
        "files": [record(p, olds[p], news[p]) for p in (TARGET, VALIDATION, MANIFEST)],
        "overlays_no_longer_reproducing_historical_bytes": overlays,
        "not_changed": "public GitHub handle, permitted repository URLs and all other overlay text",
        "signed": False,
    }
    for path, data in news.items():
        Path(path).write_bytes(data)
    Path(PROV_JSON).write_text(json.dumps(prov, indent=2) + "\n")
    rows = "\n".join(f"| `{Path(f['path']).name}` | `{f['original_sha256']}`<br>`{f['original_git_blob']}` "
                     f"| `{f['sanitised_sha256']}`<br>`{f['sanitised_git_blob']}` |" for f in prov["files"])
    listed = "\n".join(f"- `{o}`" for o in overlays)
    Path(PROV_MD).write_text(f"""# PROVENANCE — workspace name in `stack130-historical-central.json`

**Sanitised copy, not the original.** On 2 December 2026 the personal workspace
name in `stack130-historical-central.json` was replaced in place by the functional
role name `{ROLE}` ({count} replacement(s)) under the project-owner decision
{DECISION} (item 3) and ADR-SANITISATION-PROCEDURE-20261202 (in-place exception).
The public GitHub handle and the permitted repository URLs are unchanged. The
original bytes remain in the repository history at base commit `{base}`.

## Binder chain inside the group

`stack130-validation.json` records the archive's `sha256` and `bytes`
(`historical_central_archive`); both were updated. `stack130-SHA256SUMS` lists
both files; their two lines were recomputed with coreutils `sha256sum`, order and
format unchanged. Verify from the repository root:
`sha256sum -c {MANIFEST}`.

| File | Original SHA-256 / git blob | Sanitised SHA-256 / git blob |
|---|---|---|
{rows}

## Effect on reproduction

Every overlay applies to its baseline commit and reproduced the recorded
`historical_sha256` before this change. The overlays below contained the
workspace name in a removed line; they no longer reproduce the historical bytes.
Those bytes stay recoverable from the repository history (base commit above).
All other overlays are unchanged.

{listed}

Tool: `{TOOL}` (function `rename`, R), run once with the workspace name supplied
privately through `SANITISE_WORKSPACE`; the value appears nowhere in the repository.
`stack130-provenance-workspace.json` is the machine-readable form. **Not signed.**
""")
    return 0


if __name__ == "__main__":
    sys.exit(main())
