#!/usr/bin/env python3
"""Removal-only sanitisation of the M1 boot-run record.

boot-runs.json records cold boots and failure trials run with the recorded
Windows development package (ADR-019) at an October 2026 base. A rerun on
another host or QEMU package would be different evidence, so it is not
regenerated. Run once from the repository root:
    SANITISE_ACCOUNT=... python3 -I docs/verification/boot-runs-sanitised-20261202/sanitise_boot_runs.py <base-commit>

The account value comes from the environment only and is never written. The
source is read from <base-commit>:docs/verification/boot-runs.json. The Windows
profile root becomes `<home>`; nothing else changes. It refuses to run when the
output exists, and checks the result before writing: exactly 16 replacements,
no account or profile root left, and per run only `command[0]` and the value
after `-L` differ from the original.
"""
import hashlib
import json
import os
import re
import subprocess
import sys
from pathlib import Path

SOURCE = "docs/verification/boot-runs.json"
OUTPUT = Path(__file__).resolve().parent / "boot-runs.json"
EXPECTED = 16


def changed_fields(old: list, new: list) -> list:
    if len(old) != len(new):
        return ["run count"]
    diffs = []
    for i, (a, b) in enumerate(zip(old, new)):
        if a.keys() != b.keys():
            diffs.append(f"{i}: keys")
            continue
        for key in a:
            if key == "command":
                ca, cb = a[key], b[key]
                allowed = {0} | {j + 1 for j, arg in enumerate(ca) if arg == "-L"}
                if len(ca) != len(cb):
                    diffs.append(f"{i}: command length")
                diffs += [f"{i}: command[{j}]" for j, (x, y) in enumerate(zip(ca, cb)) if x != y and j not in allowed]
                diffs += [f"{i}: command[{j}] unchanged" for j in allowed if j < len(ca) and ca[j] == cb[j]]
            elif a[key] != b[key]:
                diffs.append(f"{i}: {key}")
    return diffs


def main() -> int:
    account = os.environ.get("SANITISE_ACCOUNT", "")
    if len(sys.argv) != 2 or not account:
        print("usage: SANITISE_ACCOUNT=... sanitise_boot_runs.py <base-commit>", file=sys.stderr)
        return 2
    if OUTPUT.exists():
        print("refused: output exists", file=sys.stderr)
        return 2
    base = subprocess.run(["git", "rev-parse", sys.argv[1]], check=True, capture_output=True, text=True).stdout.strip()
    old = subprocess.run(["git", "show", f"{base}:{SOURCE}"], check=True, capture_output=True).stdout
    profile = r"[A-Za-z]:(\\{1,2})Users\1" + re.escape(account) + r"(?![A-Za-z0-9_.-])"
    text, count = re.subn(profile, "<home>", old.decode("utf-8"), flags=re.I)
    if count != EXPECTED:
        print(f"self-check failed: {count} replacements, expected {EXPECTED}", file=sys.stderr)
        return 1
    if account.lower() in text.lower() or re.search(r"[A-Za-z]:\\{1,2}Users\\", text, flags=re.I):
        print("self-check failed: account or profile root remains", file=sys.stderr)
        return 1
    diffs = changed_fields(json.loads(old), json.loads(text))
    if diffs:
        print(f"self-check failed: unexpected differences {diffs}", file=sys.stderr)
        return 1
    new = text.encode("utf-8")
    OUTPUT.write_bytes(new)
    print(f"base {base}")
    print(f"source sha256 {hashlib.sha256(old).hexdigest()} bytes {len(old)}")
    print(f"output sha256 {hashlib.sha256(new).hexdigest()} bytes {len(new)}")
    print(f"replacements home={count}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
