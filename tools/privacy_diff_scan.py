#!/usr/bin/env python3
"""Preventive privacy scan of the lines a change adds (owner decision of 2 December 2026).

Generic patterns only. Findings name the file, line and rule, never the matched value,
so the scan output itself cannot republish private data. Personal host names or other
literals are checked only through an optional LOCAL denylist (PRIVACY_SCAN_DENYLIST,
a file outside the repository); no public workflow sets it.
"""

import argparse
import difflib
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
NAME = r"(\w[\w.-]*)"  # Unicode word characters: profile names may be non-ASCII
RULES = {
    "home-path": [
        # Any home segment followed by a name, also below a mount point or inside a repository path; a
        # relative one (tar listings, parent-relative paths) only in lower case, so key names in prose pass.
        re.compile(r"/+(?:home|HOME)/+" + NAME),
        re.compile(r"(?:^|(?<=[\s\"'=:(\[,;`]))/+home/+" + NAME, re.IGNORECASE),  # any case at a path root
        re.compile(r"(?<![\w.$/-])home/+" + NAME),
        re.compile(r"\\/home\\/" + NAME, re.IGNORECASE),            # JSON-escaped
        re.compile(r"%2Fhome%2F" + NAME, re.IGNORECASE),             # URL-encoded
    ],
    "windows-user-path": [
        re.compile(r"\b[A-Za-z]:(?:\\\\|\\|/)Users(?:\\\\|\\|/)([^\W_][^\\/\s\"'<>%$]*)", re.IGNORECASE),
        re.compile(r"(?<![\w.-])(?:/mnt)?/[A-Za-z]/Users/" + NAME, re.IGNORECASE),  # WSL and Git Bash
    ],
    "macos-user-path": [  # APFS is case-insensitive; a Users segment on another volume counts too
        re.compile(r"/Users/+" + NAME),
        re.compile(r"(?:^|(?<=[\s\"'=:(\[,;`]))/users/+" + NAME),          # lower case at a path root
        re.compile(r"\\/Users\\/" + NAME, re.IGNORECASE),           # JSON-escaped
        re.compile(r"%2FUsers%2F" + NAME, re.IGNORECASE),            # URL-encoded
    ],
    "mac-address": [
        # Not part of a longer hex run (IPv6), but a `mac:` prefix is fine.
        re.compile(r"(?<![0-9A-Fa-f])(?<![0-9A-Fa-f]{2}[:-])((?:[0-9A-Fa-f]{2}[:-]){5}[0-9A-Fa-f]{2})"
                   r"(?![0-9A-Fa-f])(?![:-][0-9A-Fa-f])"),
        re.compile(r"(?<![0-9A-Fa-f.])([0-9A-Fa-f]{4}\.[0-9A-Fa-f]{4}\.[0-9A-Fa-f]{4})(?![0-9A-Fa-f.])"),  # dotted
        re.compile(r"(?i)\bmac\s*[:=]\s*((?:[0-9a-f]{2}[:-]){5}[0-9a-f]{2})(?![0-9a-f])"),  # "ac" is hex
        # Bare 12 hex digits only with a MAC keyword (a bare run could be a short commit hash), and
        # systemd's MAC-derived interface names.
        re.compile(r"(?i)(?:mac|hw|ether|lladdr|hwaddr)[\w\"' ]{0,8}[:=]\s*[\"']?([0-9a-f]{12})(?![0-9a-f])"),
        re.compile(r"(?i)(?<![a-z0-9])(?:en|wl|ww|sl)x([0-9a-f]{12})(?![0-9a-f])"),
    ],
    "private-ip": [
        re.compile(r"(?<![\d.])(0*(?:10|127|100|169|172|192)(?:\.\d{1,3}){3})(?!\d|\.\d)"),
        re.compile(r"(?<![0-9A-Fa-f:])((?:f[cd][0-9A-Fa-f]{2}|fe[89abAB][0-9A-Fa-f]):[0-9A-Fa-f:]*:[0-9A-Fa-f]+)", re.IGNORECASE),
    ],
    "serial-field": [
        re.compile(
            r"(?i)(?<![A-Za-z0-9])(?:id_)?(?:serial(?:[_ -]?(?:number|no|short))?|product[_-]?uuid|system[_-]?uuid|"
            r"board[_-]?serial|chassis[_-]?serial)(?![A-Za-z0-9])[\"']?\s*[:=]\s*[\"']?"
            r"([A-Za-z0-9][\w.-]{5,}+)(?!\s*\()"),
        re.compile(r"\biSerial\s+\d+\s+([A-Za-z0-9][A-Za-z0-9-]{5,}+)"),  # lsusb -v
        re.compile(r"(?i)\b(?:ATTRS?|ENV)\{(?:serial|ID_SERIAL(?:_SHORT)?)\}\s*==\s*\"([A-Za-z0-9][\w.-]{5,}+)\""),  # udev
    ],
    "key-material": [re.compile(
        r"-----BEGIN (?:[A-Z0-9]+ )*PRIVATE KEY(?: BLOCK)?-----|\bAGE-SECRET-KEY-1[0-9A-Z]{20,}|"
        r"PuTTY-User-Key-File-\d|(?m:^\s*PrivateKey\s*=\s*[A-Za-z0-9+/]{42,43}=)")],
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
        digits = re.sub("[^0-9a-f]", "", value.lower())
        octets = [digits[i:i + 2] for i in range(0, 12, 2)]
        # QEMU's OUI, locally administered addresses (bit 1 of the first octet) and all-zero/broadcast.
        local = int(octets[0], 16) & 0x02
        return octets[:3] == ["52", "54", "00"] or bool(local) or set(octets) <= {"00"} or set(octets) <= {"ff"}
    if rule == "private-ip":
        try:
            if ":" in value:
                address = ipaddress.ip_address(value)
            else:
                address = ipaddress.ip_address(".".join(str(int(octet)) for octet in value.split(".")))
        except ValueError:
            return True  # versions and other dotted numbers are not addresses
        cgnat = ipaddress.ip_network(".".join(("100", "64", "0", "0")) + "/10")  # assembled: the scan reads itself
        if not (address.is_private or address.is_link_local or address in cgnat) or address.is_loopback:
            return True
        if address.version == 4 and str(address).startswith("192.0.2."):
            return True  # documentation range
        # Loopback and QEMU's user-mode (slirp) virtual network.
        return address.is_loopback or address in ipaddress.ip_network("10.0.2.0/24")
    if rule == "serial-field":
        # Synthetic emulator serials (for example a QEMU test disk) are not hardware identities.
        return bool(PLACEHOLDER.match(value) or re.search(r"(?i)test|fixture|example|synthetic|qemu", value)
                    or value.startswith("NOS-"))
    return False


def load_allowlist(root: Path, rev: str | None = None) -> list[dict]:
    """The reviewed allowlist; with rev, the copy in that commit (CI: the base, so a change cannot
    widen the allowlist and use the new entry in the same diff)."""
    if rev is None:
        path = root / ALLOWLIST
        if not path.is_file():
            return []
        text = path.read_text(encoding="utf-8")
    else:
        shown = subprocess.run(["git", "cat-file", "blob", f"{rev}:{ALLOWLIST}"], cwd=root, capture_output=True)
        if shown.returncode != 0:
            # Only "the base has no allowlist" means empty; any other git failure stops the scan.
            subprocess.run(["git", "rev-parse", "--verify", "--quiet", f"{rev}^{{commit}}"], cwd=root, check=True,
                           capture_output=True)
            return []
        text = shown.stdout.decode("utf-8")
    data = tomllib.loads(text)
    if set(data) - {"allow"}:
        raise ValueError(f"{ALLOWLIST}: only [[allow]] entries are permitted")
    entries = data.get("allow", [])
    for entry in entries:
        if set(entry) - {"rule", "paths", "cidr", "reason"} or not entry.get("reason") or not entry.get("paths"):
            raise ValueError(f"{ALLOWLIST}: every entry needs rule, paths and reason, and nothing else")
        if entry["rule"] not in RULES:
            raise ValueError(f"{ALLOWLIST}: unknown rule {entry['rule']}")
        paths = entry["paths"]
        if not isinstance(paths, list) or not all(isinstance(glob, str) and glob for glob in paths):
            raise ValueError(f"{ALLOWLIST}: paths must be a list of path globs")
        if any(glob.startswith(("*", "/")) or "**" in glob or "/" not in glob and "*" in glob
               or set("?[]") & set(glob) for glob in paths):
            raise ValueError(f"{ALLOWLIST}: paths must name a directory or file, not a repository-wide wildcard")
        if (entry["rule"] == "private-ip") != ("cidr" in entry):
            raise ValueError(f"{ALLOWLIST}: private-ip entries, and only they, name a cidr")
        if "cidr" in entry:
            network = ipaddress.ip_network(entry["cidr"])  # raises on an invalid network
            if network.prefixlen < (24 if network.version == 4 else 64):
                raise ValueError(f"{ALLOWLIST}: a cidr may cover at most a /24 (IPv4) or /64 (IPv6)")
    return entries


def _glob_match(path: str, glob: str) -> bool:
    """Segment-wise: `*` never crosses a `/`."""
    parts, globs = path.split("/"), glob.split("/")
    return len(parts) == len(globs) and all(fnmatch.fnmatchcase(p, g) for p, g in zip(parts, globs))


def _allowed(entries: list[dict], rule: str, path: str, value: str) -> bool:
    for entry in entries:
        if entry["rule"] != rule or not any(_glob_match(path, glob) for glob in entry["paths"]):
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
            if line.strip() and not line.strip().startswith("#")]


def scan_line(path: str, text: str, entries: list[dict], denylist: list[str]) -> list[str]:
    found = []
    for rule, patterns in RULES.items():
        for match in (m for pattern in patterns for m in pattern.finditer(text)):
            value = match.group(1) if match.groups() else match.group(0)
            # The allowlist names its reviewed CIDRs on cidr lines only; its other lines are scanned in full.
            if rule == "private-ip" and path == ALLOWLIST and re.fullmatch(r"\s*cidr\s*=\s*\"[^\"#]*\"\s*", text):
                continue
            if not _ignored(rule, value) and not _allowed(entries, rule, path, value):
                found.append(rule)
                break
    lowered = text.lower()
    if any(literal in lowered for literal in denylist):
        found.append("local-denylist")
    return found


def _text(data: bytes) -> list[str]:
    """Lines of a blob; NUL bytes (binary, UTF-16) are dropped so ASCII values are still seen."""
    return data.replace(b"\x00", b"").decode("utf-8", errors="replace").splitlines()


def added_lines(base: str, head: str, root: Path = ROOT) -> list[tuple[str, int, str]]:
    """(path, line, text) for every line head adds relative to base, plus each changed path (line 0).

    Files are compared blob by blob, so diff text can never be mistaken for a header, and renames,
    attributes and text conversion play no part: a moved file counts as added in full and binary or
    UTF-16 content is searched byte-wise.
    """
    raw = subprocess.run(
        ["git", "diff", "--raw", "-z", "--no-abbrev", "--no-renames", "--diff-filter=AMT", base, head, "--"],
        cwd=root, check=True, capture_output=True).stdout.decode("utf-8", errors="replace").split("\0")
    lines = []
    # -z --raw: ":<old mode> <new mode> <old> <new> <status>" NUL "<path>" NUL; T is a type change
    # (file <-> symlink), whose new content is scanned in full like an added file.
    for meta, path in zip(raw[0::2], raw[1::2]):
        old_mode, new_mode, status = meta[1:].split(" ")[0], meta.split(" ")[1], meta.split(" ")[-1]
        lines.append((path, 0, path))
        if new_mode == "160000":
            continue  # a submodule gitlink has no blob here; its path is scanned above
        if status == "T":
            old_mode = "missing"
        new = _text(subprocess.run(["git", "cat-file", "blob", f"{head}:{path}"], cwd=root,
                                   check=True, capture_output=True).stdout)
        old_blob = subprocess.run(["git", "cat-file", "blob", f"{base}:{path}"], cwd=root, capture_output=True)
        old = _text(old_blob.stdout) if old_blob.returncode == 0 and old_mode not in ("missing", "160000") else []
        if not old:
            lines.extend((path, number, text) for number, text in enumerate(new, 1))
            continue
        matcher = difflib.SequenceMatcher(None, old, new, autojunk=False)
        for tag, _, _, j1, j2 in matcher.get_opcodes():
            if tag in ("insert", "replace"):
                lines.extend((path, number + 1, new[number]) for number in range(j1, j2))
    return lines


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--base", required=True, help="exact base commit (CI: the PR or merge-group base tip; locally: git merge-base origin/main HEAD)")
    parser.add_argument("--head", default="HEAD")
    args = parser.parse_args(argv)
    try:
        entries = load_allowlist(ROOT, args.base)
        load_allowlist(ROOT, args.head)  # a malformed proposed allowlist fails here, not after it lands
    except Exception:  # noqa: BLE001 - the error text may quote a value, so it is never printed
        print(f"privacy scan: {ALLOWLIST} is invalid at the base or head; check it locally with this script",
              file=sys.stderr)
        return 1
    denylist = load_denylist()
    findings = [(path, line, rule) for path, line, text in added_lines(args.base, args.head, ROOT)
                for rule in scan_line(path, text, entries, denylist)]
    for path, line, rule in findings:
        # Never print the value: the location and rule are enough to fix it. A path that itself holds a
        # value is withheld too, so the log does not republish it.
        shown = "<path withheld: it contains a finding>" if scan_line(path, path, entries, denylist) else path
        print(f"{shown}:{line}: {rule}")
    if findings:
        print(f"privacy scan: {len(findings)} finding(s) in added lines; remove the value or add a reviewed "
              f"entry with a reason to {ALLOWLIST} when it is not personal", file=sys.stderr)
        return 1
    print("privacy scan: no findings in added lines")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
