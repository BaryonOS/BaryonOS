#!/usr/bin/env python3
"""Removal-only sanitisation of the Q01V contract-audit record.

contract-audit.json is a hand-written audit record, not generator output, so
it cannot be regenerated. Run once from the repository root:
    SANITISE_ACCOUNT=... python3 -I docs/verification/m2-m4/quantum-regenerated-20261202/sanitise_contract_audit.py <base-commit>

The account value comes from the environment only and is never written. The
source is read from <base-commit>:docs/verification/m2-m4/quantum/contract-audit.json.
A Windows profile path that leads to the checkout becomes `<checkout>`; any
other profile root becomes `<home>`. Nothing else changes. It refuses to run
when the output exists, and checks the result before writing.
"""
import hashlib
import os
import re
import subprocess
import sys
from pathlib import Path

SOURCE = "docs/verification/m2-m4/quantum/contract-audit.json"
OUTPUT = Path(__file__).resolve().parent / "contract-audit.json"


def main() -> int:
    account = os.environ.get("SANITISE_ACCOUNT", "")
    if len(sys.argv) != 2 or not account:
        print("usage: SANITISE_ACCOUNT=... sanitise_contract_audit.py <base-commit>", file=sys.stderr)
        return 2
    if OUTPUT.exists():
        print("refused: output exists", file=sys.stderr)
        return 2
    base = subprocess.run(["git", "rev-parse", sys.argv[1]], check=True, capture_output=True, text=True).stdout.strip()
    old = subprocess.run(["git", "show", f"{base}:{SOURCE}"], check=True, capture_output=True).stdout
    profile = r"[A-Za-z]:(\\{1,2})Users\1" + re.escape(account) + r"(?![A-Za-z0-9_.-])"
    text = old.decode("utf-8")
    # Profile path up to the checkout's experiments directory -> <checkout>.
    text, checkout = re.subn(profile + r"(?:\1[^\"\\]+)*?\1(?=experiments\1)", r"<checkout>\1", text, flags=re.I)
    text, home = re.subn(profile, "<home>", text, flags=re.I)
    if account.lower() in text.lower() or re.search(r"[A-Za-z]:\\{1,2}Users\\", text):
        print("self-check failed: account or profile root remains", file=sys.stderr)
        return 1
    new = text.encode("utf-8")
    OUTPUT.write_bytes(new)
    print(f"base {base}")
    print(f"source sha256 {hashlib.sha256(old).hexdigest()}")
    print(f"output sha256 {hashlib.sha256(new).hexdigest()}")
    print(f"replacements checkout={checkout} home={home}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
