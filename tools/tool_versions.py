#!/usr/bin/env python3
"""Compare the tool versions that Dependabot does not see with the newest stable releases.

Prints a Markdown table. Exit 0: all current or held with a reason. Exit 1: something is behind.
Any other exit: a pin or a release list could not be read, so nothing is claimed.
"""

import datetime
import json
import os
import re
import sys
import time
import urllib.error
import urllib.request

BARYON, AUTOFERENCE = "BaryonOS/BaryonOS", "BaryonOS/Autoference"
CI = ".github/workflows/ci.yml"
FIRMWARE = "tools/ci/emulators/firmware.sha256"
EMULATORS = "tools/ci/emulators/qemu-11.2.0.env"
VERIFY = ".github/workflows/verify.yml"
# Tool, repository, file, pattern of the pinned version, where the newest stable version is listed.
PINS = (
    ("Rust", BARYON, "rust-toolchain.toml", r'channel = "([\d.]+)"', "rust"),
    ("Node.js LTS", BARYON, CI, r"node-version: ([\d.]+)", "node"),
    ("Python", BARYON, ".github/actions/setup-python/action.yml", r"download/([\d.]+)-", "tags:python/cpython"),
    ("cargo-llvm-cov", BARYON, CI, r"CARGO_LLVM_COV_VERSION: '([\d.]+)'", "tags:taiki-e/cargo-llvm-cov"),
    ("cargo-nextest", BARYON, CI, r"CARGO_NEXTEST_VERSION: '([\d.]+)'", "tags:nextest-rs/nextest#cargo-nextest-"),
    ("cargo-deny", BARYON, CI, r"CARGO_DENY_VERSION: ([\d.]+)", "tags:EmbarkStudios/cargo-deny"),
    ("actionlint", BARYON, CI, r"ACTIONLINT_VERSION: '([\d.]+)'", "tags:rhysd/actionlint"),
    ("gitleaks", BARYON, ".github/workflows/private-publication-audit.yml", r"download/v([\d.]+)/", "tags:gitleaks/gitleaks"),
    ("QEMU", BARYON, EMULATORS, r"QEMU=([\d.]+)", "tags:qemu/qemu"),
    ("swtpm", BARYON, EMULATORS, r"SWTPM=([\d.]+)", "tags:stefanberger/swtpm"),
    ("libtpms", BARYON, EMULATORS, r"LIBTPMS=([\d.]+)", "tags:stefanberger/libtpms"),
    ("SeaBIOS", BARYON, FIRMWARE, r"seabios_([\d.]+)-", "tags:coreboot/seabios"),
    ("UEFI firmware (edk2)", BARYON, FIRMWARE, r"edk2-stable(\d+)", "tags:tianocore/edk2"),
    ("Time zones (IANA)", BARYON, "tools/gen_time_zones.py", r'VERSION = "(\d{4}[a-z])"', "tz"),
    ("Keyboard layouts (xkeyboard-config)", BARYON, "tools/gen_keyboard_layouts.py", r'VERSION = "([\d.]+)"', "xkb"),
    ("Rust", AUTOFERENCE, ".github/workflows/essential-checkout-trial.yml", r"RUSTUP_TOOLCHAIN: '([\d.]+)'", "rust"),
    ("OSV-Scanner", AUTOFERENCE, VERIFY, r"osv-scanner/releases/download/v([\d.]+)/", "tags:google/osv-scanner"),
    ("pip", AUTOFERENCE, VERIFY, r"'pip==([\d.]+) ", "tags:pypa/pip"),
)
# (tool, repository): why it stays behind, and the day on which that is judged again.
HELD: dict[tuple[str, str], tuple[str, str]] = {}


def number(version: str) -> tuple[int, ...]:
    """1.90 and 1.90.0 are the same version; the letter of 2026f counts as a number."""
    parts = [int(part) if part.isdigit() else ord(part) for part in re.findall(r"\d+|[a-z]", version)]
    return tuple(parts + [0] * (4 - len(parts)))


def newest(names: list[str]) -> str:
    """The highest stable version among tag names; release candidates and other tags do not count."""
    stable = [match[1] or match[2] for name in names if (match := re.fullmatch(r"(?:v|rel-)?(\d+(?:\.\d+){1,3})|edk2-stable(\d{6})", name))]
    if not stable:
        raise ValueError("no stable version in the release list")
    return max(stable, key=number)


def fetch(url: str) -> str:
    headers = {"User-Agent": "tool-versions"}
    if url.startswith("https://api.github.com/") and (token := os.environ.get("GITHUB_TOKEN")):
        headers["Authorization"] = f"Bearer {token}"
    for wait in (5, 30, None):  # the check runs once a week: one busy server must not cost that week
        try:
            with urllib.request.urlopen(urllib.request.Request(url, headers=headers), timeout=30) as reply:
                return reply.read().decode()
        except OSError as error:
            refused = isinstance(error, urllib.error.HTTPError) and error.code < 500 and error.code != 429
            if wait is None or refused:
                raise
            time.sleep(wait)


def latest(source: str) -> str:
    if source == "rust":
        text = fetch("https://static.rust-lang.org/dist/channel-rust-stable.toml")
        return re.search(r'^\[pkg\.rust\]\nversion = "([\d.]+) ', text, re.M)[1]
    if source == "node":
        return newest([row["version"] for row in json.loads(fetch("https://nodejs.org/dist/index.json")) if row["lts"]])
    if source == "tz":
        version = fetch("https://data.iana.org/time-zones/tzdb/version").strip()
        if not re.fullmatch(r"20\d\d[a-z]", version):
            raise ValueError("no time zone version in the answer")
        return version
    if source == "xkb":  # the archives with a signature, not the tags
        page = fetch("https://www.x.org/releases/individual/data/xkeyboard-config/")
        return newest(re.findall(r'"xkeyboard-config-([\d.]+)\.tar\.xz"', page))
    repository, _, prefix = source.removeprefix("tags:").partition("#")
    refs = json.loads(fetch(f"https://api.github.com/repos/{repository}/git/matching-refs/tags/{prefix}"))
    tag = f"refs/tags/{prefix}"
    return newest([ref["ref"].removeprefix(tag) for ref in refs if ref["ref"].startswith(tag)])


def pinned(repository: str, path: str, pattern: str) -> str:
    """The lowest pinned version in the file, so one forgotten place still counts as behind."""
    found = re.findall(pattern, fetch(f"https://raw.githubusercontent.com/{repository}/main/{path}"))
    if not found:
        raise ValueError(f"no version matches {pattern} in {repository} {path}")
    return min(found, key=number)


def state(have: str, want: str, held: tuple[str, str] | None, today: str) -> str:
    if number(have) > number(want):
        raise ValueError(f"pin {have} is newer than the newest release found, {want}; its tag names may have changed")
    if number(have) == number(want):
        return "current"
    if held and today < held[1]:
        return f"held until {held[1]}: {held[0]}"
    return "**behind**"


def main() -> int:
    today = datetime.date.today().isoformat()
    print("| Tool | Repository | Pinned | Newest stable | State |\n|---|---|---|---|---|")
    behind = False
    for tool, repository, path, pattern, source in PINS:
        have, want = pinned(repository, path, pattern), latest(source)
        result = state(have, want, HELD.get((tool, repository)), today)
        behind |= result == "**behind**"
        print(f"| {tool} | {repository.split('/')[1]} | {have} | {want} | {result} |")
    return int(behind)


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Exception as error:  # an unreadable list must not look like exit 1, "behind"
        print(f"tool versions not checked: {error}", file=sys.stderr)
        sys.exit(2)
