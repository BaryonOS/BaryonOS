#!/usr/bin/env python3
"""Removal-only sanitisation of eight PR139-PR142 receipts with internal hash bindings.

Each receipt embeds logs, scripts or checkpoint text next to a SHA-256 of that
text. Those recorded hashes stay unchanged as the dated record of the original
content, so a sanitised copy is made instead of an in-place edit. Run once
from the repository root:
    SANITISE_ACCOUNTS=... python3 -I docs/verification/receipts-sanitised-20261202/sanitise_receipts.py <base-commit>

SANITISE_ACCOUNTS is a comma-separated list of local account names. The values
come from the environment only and are never written or printed. Each source is
read from <base-commit>:docs/verification/<name>. R, applied to the raw text:
  1. In the two receipts that record a WSL environment, the whole string value
     of a "PATH" key that contains /mnt/c/ becomes <redacted-PATH-value>.
  2. Profile roots (/home/<a>, /mnt/c/Users/<a>, <drive>:\\Users\\<a> at any
     escaping depth) become <home>; the following separator is kept.
  3. -home-<a>- slugs become -<user>- and ProgramData/<a> becomes
     ProgramData/<user>.
  4. In pr142-stack-integration.json, the project owner's first name used as a
     person in Dutch prose becomes the formal role text.
The public GitHub handle is not touched. The script refuses to run when any
output exists and checks before writing: same JSON shape, only string leaves
differ, every 64-hex leaf unchanged, the exact replacement count per file and
class, and no account token left.
"""
import hashlib
import json
import os
import re
import subprocess
import sys
from pathlib import Path

OUT = Path(__file__).resolve().parent
SRC = "docs/verification/"
PATH_FILES = {"pr140-review-evidence.json", "pr141-d115-integration.json"}
PROSE_FILE = "pr142-stack-integration.json"
# Expected replacements per file: (PATH, home, user, role).
EXPECTED = {
    "pr139-artifact-contract-receipt.json": (0, 2, 0, 0),
    "pr139-review-receipts.json": (0, 13, 0, 0),
    "pr140-review-evidence.json": (1, 3, 0, 0),
    "pr141-372-cargo-rerun.json": (0, 5, 0, 0),
    "pr141-browser-review.json": (0, 6, 0, 0),
    "pr141-d115-integration.json": (1, 5, 0, 0),
    "pr142-478-contract-receipt.json": (0, 7, 0, 0),
    "pr142-stack-integration.json": (0, 6, 0, 2),
}
PATH_VALUE = re.compile(r'("PATH"\s*:\s*")((?:[^"\\]|\\.)*)(")')


def leaves(obj, path=""):
    if isinstance(obj, dict):
        for key, value in obj.items():
            yield from leaves(value, f"{path}/{key}")
    elif isinstance(obj, list):
        for i, value in enumerate(obj):
            yield from leaves(value, f"{path}[{i}]")
    else:
        yield path, obj


def shape(obj):
    if isinstance(obj, dict):
        return {k: shape(v) for k, v in obj.items()}
    if isinstance(obj, list):
        return [shape(v) for v in obj]
    return type(obj).__name__


def redact(name: str, text: str, accounts: list) -> tuple:
    counts = {"PATH": 0, "home": 0, "user": 0, "role": 0}
    if name in PATH_FILES:
        def path_sub(m):
            if "/mnt/c/" not in m.group(2):
                return m.group(0)
            counts["PATH"] += 1
            return m.group(1) + "<redacted-PATH-value>" + m.group(3)
        text = PATH_VALUE.sub(path_sub, text)
    for acct in accounts:
        a = re.escape(acct)
        end = r"(?![A-Za-z0-9_.-])"
        for pattern in (r"/mnt/c/Users/" + a + end, r"/home/" + a + end, r"[A-Za-z]:(\\+)Users\1" + a + end):
            text, n = re.subn(pattern, "<home>", text, flags=re.I)
            counts["home"] += n
        text, n = re.subn(r"-home-" + a + r"-", "-<user>-", text, flags=re.I)
        counts["user"] += n
        text, n = re.subn(r"ProgramData/" + a + end, "ProgramData/<user>", text, flags=re.I)
        counts["user"] += n
        if name == PROSE_FILE:
            first = acct[:1].upper() + acct[1:]
            text, n = re.subn(r"(?<![A-Za-z0-9])" + re.escape(first) + r" heeft", "De projecteigenaar heeft", text)
            counts["role"] += n
            text, n = re.subn(r"door " + re.escape(first) + r"(?![A-Za-z0-9])", "door de projecteigenaar", text)
            counts["role"] += n
    return text, counts


def bindings(data) -> list:
    """(hash leaf, content leaf) pairs: a 64-hex leaf that is the SHA-256 of a
    string leaf in the same file, preferring a sibling of the hash leaf."""
    items = [(p, v) for p, v in leaves(data) if isinstance(v, str)]
    found = []
    for path, value in items:
        if not re.fullmatch(r"[0-9a-f]{64}", value):
            continue
        parent = path.rsplit("/", 1)[0]
        hits = [p for p, text in items if p != path and hashlib.sha256(text.encode("utf-8")).hexdigest() == value]
        hits.sort(key=lambda p: p.rsplit("/", 1)[0] != parent)
        if hits:
            found.append((path, hits[0]))
    return found


def main() -> int:
    accounts = [a for a in os.environ.get("SANITISE_ACCOUNTS", "").split(",") if a]
    if len(sys.argv) != 2 or not accounts:
        print("usage: SANITISE_ACCOUNTS=... sanitise_receipts.py <base-commit>", file=sys.stderr)
        return 2
    if any((OUT / name).exists() for name in EXPECTED):
        print("refused: output exists", file=sys.stderr)
        return 2
    base = subprocess.run(["git", "rev-parse", sys.argv[1]], check=True, capture_output=True, text=True).stdout.strip()
    results = {}
    for name, expected in EXPECTED.items():
        old = subprocess.run(["git", "show", f"{base}:{SRC}{name}"], check=True, capture_output=True).stdout
        text, counts = redact(name, old.decode("utf-8"), accounts)
        got = (counts["PATH"], counts["home"], counts["user"], counts["role"])
        if got != expected:
            print(f"self-check failed: {name} counts {got}, expected {expected}", file=sys.stderr)
            return 1
        for acct in accounts:
            if re.search(r"(?<![A-Za-z0-9])" + re.escape(acct) + r"(?![A-Za-z0-9])", text, flags=re.I):
                print(f"self-check failed: {name} account token remains", file=sys.stderr)
                return 1
        a, b = json.loads(old), json.loads(text)
        if shape(a) != shape(b):
            print(f"self-check failed: {name} JSON shape differs", file=sys.stderr)
            return 1
        for (pa, va), (_, vb) in zip(leaves(a), leaves(b)):
            if va != vb and not isinstance(va, str):
                print(f"self-check failed: {name} non-string leaf {pa} differs", file=sys.stderr)
                return 1
            if isinstance(va, str) and re.fullmatch(r"[0-9a-f]{64}", va) and va != vb:
                print(f"self-check failed: {name} hash leaf {pa} differs", file=sys.stderr)
                return 1
        sanitised = dict(leaves(b))
        binds = bindings(a)
        stale = [h for h, c in binds if hashlib.sha256(sanitised[c].encode("utf-8")).hexdigest() != sanitised[h]]
        new = text.encode("utf-8")
        results[name] = (old, new, counts, binds, stale)
    for name, (old, new, counts, binds, stale) in results.items():
        (OUT / name).write_bytes(new)
        print(json.dumps({
            "file": name,
            "original_sha256": hashlib.sha256(old).hexdigest(), "original_bytes": len(old),
            "sanitised_sha256": hashlib.sha256(new).hexdigest(), "sanitised_bytes": len(new),
            "replacements": counts,
            "internal_bindings": [h for h, _ in binds],
            "bindings_left_as_original_content_hashes": stale,
        }))
    print(f"base {base}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
