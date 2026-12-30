#!/usr/bin/env python3
"""Refuse a CI artifact upload when the files to upload hold home paths, user names or private keys.

Runs on exactly the paths an upload step will send (files, directories or upload globs, with `!`
exclusions). Text and binary content are both searched with the home-path, user-path and key-material
rule tables and ignore/allowlist logic of tools/privacy_diff_scan.py (reused, not copied), the optional
local denylist, a DER private-key check and a key-file name check. ZIP members are searched by name and content.

Findings print `path: rule` and never the matched value. Fail closed: a finding, a file over the size
cap, an unreadable file or any unexpected error exits 1. The CI runner's own home (`--runner-home`,
for example /home/runner) is not private. MAC addresses, IP addresses and serials are REPORT-ONLY
(owner decision on #948): they print a `::warning::path: rule` line without the value and never fail
the scan, so legitimate network and hardware evidence and its regression tests are not blocked. The
built-in QEMU and documentation values in `_ignored` below are not reported at all.
"""

import argparse
import glob
import io
import ipaddress
import os
import re
import sys
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import privacy_diff_scan as diff_scan  # noqa: E402

# 128 MiB per file or ZIP member, read whole; larger files are refused (fail closed), never skipped.
MAX_FILE_BYTES = 128 * 1024 * 1024
# Detection only until specialist B finalises these pattern classes; every other rule fails closed.
REPORT_ONLY = {"mac-address", "private-ip", "serial-field"}
# Built-in allowlist for evidence, narrower than the diff scan's: QEMU's slirp network, loopback and the
# documentation ranges (RFC 5737, RFC 3849). Anything else that parses as an address fails.
ALLOWED_NETWORKS = [ipaddress.ip_network(net) for net in (
    "10.0.2.0/24", "127.0.0.0/8", "::1/128", "192.0.2.0/24", "198.51.100.0/24", "203.0.113.0/24", "2001:db8::/32")]
QEMU_OUI = bytes.fromhex("525400")
# The fixed locally administered MAC that tools/run_*.py give QEMU's virtio-net device.
QEMU_FIXTURE_MACS = {"020000000007"}
# Known synthetic serials in committed evidence, beyond the diff scan's placeholder/test/qemu values.
FIXTURE_SERIALS: set[str] = set()


def _ignored(rule: str, value: str) -> bool:
    if rule == "mac-address":
        digits = re.sub("[^0-9a-f]", "", value.lower())
        return bytes.fromhex(digits)[:3] == QEMU_OUI or digits in QEMU_FIXTURE_MACS
    if rule == "private-ip":
        try:
            address = ipaddress.ip_address(value if ":" in value else ".".join(str(int(o)) for o in value.split(".")))
        except ValueError:
            return True  # versions and other dotted numbers are not addresses
        if any(address in network for network in ALLOWED_NETWORKS):
            return True
        # QEMU's default IPv6 link-local address: fe80::/64 with the EUI-64 of a 52:54:00 MAC.
        packed = address.packed
        return (address in ipaddress.ip_network("fe80::/64") and packed[8:11] == bytes.fromhex("505400")
                and packed[11:13] == b"\xff\xfe")
    if rule == "serial-field":
        return diff_scan._ignored(rule, value) or value in FIXTURE_SERIALS
    return diff_scan._ignored(rule, value)
KEY_FILE_NAME = re.compile(r"(?i)\.(?:der|pem|key|p8|pk8|p12|pfx|seed)$|^\.env")
# DER private keys at the start of a file: PKCS#8 (version 0/1, then an AlgorithmIdentifier), PKCS#1 RSA
# (version 0, then the modulus INTEGER) and SEC1 EC (version 1, then the private-key OCTET STRING).
DER_LENGTH = rb"(?:[\x00-\x7f]|\x81[\x80-\xff]|\x82[\x01-\xff][\x00-\xff]|\x83[\x01-\xff][\x00-\xff]{2})"
DER_PRIVATE_KEY = re.compile(
    rb"\A\x30" + DER_LENGTH + rb"\x02\x01(?:[\x00\x01]\x30|\x00\x02" + DER_LENGTH + rb"|\x01\x04[\x20-\x42])",
    re.DOTALL)
UTF16_RUN = re.compile(rb"(?:[\x20-\x7e]\x00){4,}")


def _texts(data: bytes) -> list[str]:
    """Searchable text of a blob: NUL-separated strings (like `strings`) plus UTF-16LE runs."""
    if b"\x00" not in data:
        return [data.decode("utf-8", errors="replace")]
    utf16 = "\n".join(run.decode("utf-16-le") for run in UTF16_RUN.findall(data))
    return [data.replace(b"\x00", b"\n").decode("utf-8", errors="replace"), utf16]


def _matching_rules(label: str, text: str, entries: list[dict], names: tuple[str, ...]) -> set[str]:
    # The diff scan's own rule tables and reviewed allowlist, with the evidence ignore list above.
    found = set()
    for rule in names:
        patterns = diff_scan.RULES[rule]
        for match in (m for pattern in patterns for m in pattern.finditer(text)):
            value = match.group(1) if match.groups() else match.group(0)
            if not _ignored(rule, value) and not diff_scan._allowed(entries, rule, label, value):
                found.add(rule)
                break
    return found


class Scanner:
    def __init__(self, entries, denylist, runner_home, max_bytes):
        self.entries, self.denylist, self.max_bytes = entries, denylist, max_bytes
        # The runner's home is rewritten to the generic one the diff scan already ignores.
        self.runner_home = runner_home.rstrip("/") if runner_home and runner_home.strip("/") else ""
        self.findings: list[tuple[str, str]] = []
        self.files = self.bytes = 0

    def _text_rules(self, label: str, text: str) -> set[str]:
        if self.runner_home:
            text = text.replace(self.runner_home, "/home/runner")
        names = tuple(diff_scan.RULES)
        # Bound the number of characters copied to workers. The CI boot image is 64 MiB.
        if (sys.platform == "linux" and 2 * 1024 * 1024 <= len(text) <= 64 * 1024 * 1024
                and (getattr(os, "process_cpu_count", os.cpu_count)() or 1) >= 4):
            from concurrent.futures import ProcessPoolExecutor

            # Divide rules, never the text. A match can span arbitrary whitespace or binary padding.
            with ProcessPoolExecutor(max_workers=3) as pool:
                tasks = [pool.submit(_matching_rules, label, text, self.entries, names[i::4])
                         for i in range(3)]
                found = _matching_rules(label, text, self.entries, names[3::4])
                for task in tasks:
                    found.update(task.result())
        else:
            found = _matching_rules(label, text, self.entries, names)
        if self.denylist:
            lowered = text.lower()
            if any(literal in lowered for literal in self.denylist):
                found.add("local-denylist")
        return found

    def blob(self, label: str, data: bytes) -> None:
        self.files += 1
        self.bytes += len(data)
        rules = set(self._text_rules(label, label))
        if KEY_FILE_NAME.search(label.rsplit("/", 1)[-1]):
            rules.add("key-file-name")
        if DER_PRIVATE_KEY.match(data):
            rules.add("der-private-key")
        for text in _texts(data):
            rules |= self._text_rules(label, text)
        self.findings.extend((label, rule) for rule in sorted(rules))
        if label.lower().endswith(".zip") or data[:4] == b"PK\x03\x04":
            self._zip(label, data)

    def _zip(self, label: str, data: bytes) -> None:
        try:
            with zipfile.ZipFile(io.BytesIO(data)) as archive:
                for info in archive.infolist():
                    if info.is_dir():
                        continue
                    member = f"{label}!/{info.filename}"
                    with archive.open(info) as handle:  # read bounded: a header size may lie
                        content = handle.read(self.max_bytes + 1)
                    if len(content) > self.max_bytes:
                        self.findings.append((member, "size-cap-exceeded"))
                    else:
                        self.blob(member, content)  # shortcut: nested archives are searched as bytes only
        except zipfile.BadZipFile:
            if label.lower().endswith(".zip"):
                self.findings.append((label, "unreadable-archive"))

    def file(self, path: Path, label: str) -> None:
        try:
            if path.stat().st_size > self.max_bytes:
                self.findings.append((label, "size-cap-exceeded"))
                return
            data = path.read_bytes()
        except OSError:
            self.findings.append((label, "unreadable"))
            return
        self.blob(label, data)


def _label(path: Path, base: Path | None) -> str:
    """Repository-relative where possible, so allowlist globs and readers see familiar paths."""
    for root in (Path.cwd(), base):
        if root is not None:
            try:
                return path.resolve().relative_to(root.resolve()).as_posix()
            except ValueError:
                pass
    return path.as_posix()


def targets(arguments: list[str]) -> list[tuple[Path, str]]:
    """Expand upload paths: files, directories (recursively, links followed once) and globs; `!` excludes."""
    selected: dict[str, tuple[Path, str]] = {}
    excluded: set[str] = set()
    for raw in (line.strip() for argument in arguments for line in argument.splitlines()):
        if not raw:
            continue
        negate = raw.startswith("!")
        pattern = raw[1:] if negate else raw
        matches = glob.glob(pattern, recursive=True) if glob.has_magic(pattern) else [pattern]
        for match in matches:
            path = Path(match)
            found = []
            if path.is_dir():
                seen = set()
                for directory, _, names in os.walk(path, followlinks=True):
                    real = os.path.realpath(directory)
                    if real in seen:
                        continue
                    seen.add(real)
                    found.extend((Path(directory) / name, path) for name in names)
            elif path.exists() or path.is_symlink():
                found.append((path, None))
            for item, base in found:
                key = os.path.abspath(item)
                if negate:
                    excluded.add(key)
                else:
                    selected.setdefault(key, (item, _label(item, base)))
    return [value for key, value in sorted(selected.items()) if key not in excluded]


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("paths", nargs="*", help="files, directories or upload globs (one per argument or line)")
    parser.add_argument("--allowlist", default=str(diff_scan.ROOT / diff_scan.ALLOWLIST))
    parser.add_argument("--runner-home", default="", help="the CI runner's own HOME, which is not private")
    parser.add_argument("--max-file-bytes", type=int, default=MAX_FILE_BYTES)
    args = parser.parse_args(argv)
    try:
        allowlist = Path(args.allowlist).resolve()
        if allowlist.as_posix().endswith("/" + diff_scan.ALLOWLIST):
            entries = diff_scan.load_allowlist(Path(allowlist.as_posix()[:-len(diff_scan.ALLOWLIST) - 1]))
        else:
            raise ValueError("the allowlist must be a checkout's " + diff_scan.ALLOWLIST)
        scanner = Scanner(entries, diff_scan.load_denylist(), args.runner_home, args.max_file_bytes)
        for path, label in targets(args.paths):
            scanner.file(path, label)
    except Exception as error:  # noqa: BLE001 - the text may quote a value, so only the type is printed
        print(f"privacy artifact scan: failed closed on an unexpected {type(error).__name__}", file=sys.stderr)
        return 1
    blocking = [(label, rule) for label, rule in scanner.findings if rule not in REPORT_ONLY]
    for label, rule in scanner.findings:
        shown = "<path withheld: it contains a finding>" if scanner._text_rules(label, label) else label
        print(f"::warning::{shown}: {rule} (report-only)" if rule in REPORT_ONLY else f"{shown}: {rule}")
    print(f"privacy artifact scan: {scanner.files} file(s), {scanner.bytes} byte(s), "
          f"{len(blocking)} blocking finding(s), {len(scanner.findings) - len(blocking)} report-only")
    if blocking:
        print("privacy artifact scan: upload refused; remove the value or file from the evidence "
              "(an over-cap or unreadable file also fails closed)", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
