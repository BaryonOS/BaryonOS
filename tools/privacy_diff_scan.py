#!/usr/bin/env python3
"""Preventive privacy scan of the lines a change adds (owner decision of 2 December 2026).

Generic patterns only. Findings name the file, line and rule, never the matched value,
so the scan output itself cannot republish private data. Personal host names or other
literals are checked only through an optional LOCAL denylist (PRIVACY_SCAN_DENYLIST,
a file outside the repository); no public workflow sets it.
"""

import argparse
import fnmatch
import ipaddress
import os
import re
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ALLOWLIST = ".github/privacy-allowlist.toml"
# Generic sandbox and runner homes, not personal accounts.
GENERIC_HOMES = {"agent", "claude", "runner"}
RULES = {
    "home-path": re.compile(r"(?<![\w.-])/home/([a-z_][a-z0-9_.-]*)"),
    "windows-user-path": re.compile(r"\b[A-Za-z]:(?:\\\\|\\|/)Users(?:\\\\|\\|/)([A-Za-z0-9][^\\/\s\"'<>%$]*)", re.IGNORECASE),
    "macos-user-path": re.compile(r"(?<![\w.-])/Users/([A-Za-z0-9][\w.-]*)"),
    "mac-address": re.compile(r"(?<![0-9A-Fa-f:-])((?:[0-9A-Fa-f]{2}[:-]){5}[0-9A-Fa-f]{2})(?![0-9A-Fa-f:-])"),
    "private-ip": re.compile(r"(?<![\d.])((?:10|127|169\.254|172\.(?:1[6-9]|2\d|3[01])|192\.168)(?:\.\d{1,3}){1,3})(?![\d.])"),
    "serial-field": re.compile(r"(?i)\b(?:serial(?:[_ -]?(?:number|no))?|product[_-]?uuid|system[_-]?uuid|board[_-]?serial|chassis[_-]?serial)\b[\"']?\s*[:=]\s*[\"']?([A-Za-z0-9][A-Za-z0-9-]{5,}+)(?!\s*\()"),
    "key-material": re.compile(r"-----BEGIN (?:[A-Z0-9]+ )*PRIVATE KEY-----|\bAGE-SECRET-KEY-1[0-9A-Z]{20,}"),
}
GENERIC_USERS = {"public", "default", "shared", "all users", "username", "user", "name", "me", "you", "example"}
PLACEHOLDER = re.compile(r"^(?:[xX0]+|0+|[xX]+|(?i:redacted|example|placeholder|none|null|unknown|test|dummy|n/?a))$")


def _ignored(rule: str, value: str) -> bool:
    """Built-in non-personal values; everything else needs a reviewed allowlist entry."""
    if rule == "home-path":
        return value in GENERIC_HOMES
    if rule in ("windows-user-path", "macos-user-path"):
        return value.lower() in GENERIC_USERS
    if rule == "mac-address":
        octets = re.split("[:-]", value.lower())
        # QEMU's OUI, locally administered addresses (bit 1 of the first octet) and all-zero/broadcast.
        local = int(octets[0], 16) & 0x02
        return octets[:3] == ["52", "54", "00"] or bool(local) or set(octets) <= {"00"} or set(octets) <= {"ff"}
    if rule == "private-ip":
        try:
            address = ipaddress.ip_address(value)
        except ValueError:
            return True  # partial dotted forms such as 10.0 are versions, not addresses
        # Loopback and QEMU's user-mode (slirp) virtual network.
        return address.is_loopback or address in ipaddress.ip_network("10.0.2.0/24")
    if rule == "serial-field":
        # Synthetic emulator serials (for example a QEMU test disk) are not hardware identities.
        return bool(PLACEHOLDER.match(value) or re.search(r"(?i)test|fixture|example|synthetic|qemu", value)
                    or value.startswith("NOS-"))
    return False


def load_allowlist(root: Path) -> list[dict]:
    path = root / ALLOWLIST
    if not path.is_file():
        return []
    entries = tomllib.loads(path.read_text(encoding="utf-8")).get("allow", [])
    for entry in entries:
        if set(entry) - {"rule", "paths", "cidr", "reason"} or not entry.get("reason") or not entry.get("paths"):
            raise ValueError(f"{ALLOWLIST}: every entry needs rule, paths and reason, and nothing else")
        if entry["rule"] not in RULES:
            raise ValueError(f"{ALLOWLIST}: unknown rule {entry['rule']}")
        if entry["rule"] == "private-ip" and "cidr" not in entry:
            raise ValueError(f"{ALLOWLIST}: private-ip entries must name a cidr")
    return entries


def _allowed(entries: list[dict], rule: str, path: str, value: str) -> bool:
    for entry in entries:
        if entry["rule"] != rule or not any(fnmatch.fnmatchcase(path, glob) for glob in entry["paths"]):
            continue
        if "cidr" in entry:
            try:
                if ipaddress.ip_address(value) not in ipaddress.ip_network(entry["cidr"]):
                    continue
            except ValueError:
                continue
        return True
    return False


def load_denylist() -> list[str]:
    source = os.environ.get("PRIVACY_SCAN_DENYLIST")
    if not source:
        return []
    path = Path(source).resolve()
    if path.is_relative_to(ROOT):
        raise ValueError("the denylist must live outside the repository")
    return [line.strip().lower() for line in path.read_text(encoding="utf-8").splitlines()
            if line.strip() and not line.startswith("#")]


def scan_line(path: str, text: str, entries: list[dict], denylist: list[str]) -> list[str]:
    found = []
    for rule, pattern in RULES.items():
        for match in pattern.finditer(text):
            value = match.group(1) if match.groups() else match.group(0)
            # The allowlist names its reviewed CIDRs; its other rules still apply.
            if rule == "private-ip" and path == ALLOWLIST:
                continue
            if not _ignored(rule, value) and not _allowed(entries, rule, path, value):
                found.append(rule)
                break
    lowered = text.lower()
    if any(literal in lowered for literal in denylist):
        found.append("local-denylist")
    return found


def added_lines(base: str, head: str, root: Path = ROOT) -> list[tuple[str, int, str]]:
    """(path, line, text) for every line head adds relative to base.

    Renames are not detected: a moved file counts as added in full, so moving an unsanitised
    file elsewhere is scanned completely. Binary files are skipped.
    """
    diff = subprocess.run(
        ["git", "-c", "core.quotepath=off", "diff", "--no-color", "--no-ext-diff", "--unified=0",
         "--diff-filter=AM", "--no-renames", base, head, "--"],
        cwd=root, check=True, capture_output=True, text=True, errors="replace").stdout
    lines, path, number = [], None, 0
    for raw in diff.splitlines():
        if raw.startswith("+++ "):
            path = None if raw == "+++ /dev/null" else raw[6:] if raw.startswith("+++ b/") else raw[4:]
        elif raw.startswith("@@"):
            number = int(re.match(r"@@ -\S+ \+(\d+)", raw).group(1))
        elif raw.startswith("+") and path is not None:
            lines.append((path, number, raw[1:]))
            number += 1
    return lines


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--base", required=True, help="exact base commit (CI: the PR or merge-group base tip; locally: git merge-base origin/main HEAD)")
    parser.add_argument("--head", default="HEAD")
    args = parser.parse_args(argv)
    entries, denylist = load_allowlist(ROOT), load_denylist()
    findings = [(path, line, rule) for path, line, text in added_lines(args.base, args.head, ROOT)
                for rule in scan_line(path, text, entries, denylist)]
    for path, line, rule in findings:
        # Never print the value: the location and rule are enough to fix it.
        print(f"{path}:{line}: {rule}")
    if findings:
        print(f"privacy scan: {len(findings)} finding(s) in added lines; remove the value or add a reviewed "
              f"entry with a reason to {ALLOWLIST} when it is not personal", file=sys.stderr)
        return 1
    print("privacy scan: no findings in added lines")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
