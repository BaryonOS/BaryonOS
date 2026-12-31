#!/usr/bin/env python3
"""Generate sdk/settings-core/src/zone_table.rs from a release of the IANA Time Zone Database.

Download ``tzdata<version>.tar.gz`` and its signature from
https://data.iana.org/time-zones/releases/ and check the signature before use.
The time zone compiler ``zic`` of the build computer reads the sources; the system
itself reads only the table. The table starts at ``SINCE``: earlier times get the rule
that holds then.

For a new release: set ``VERSION``, ``DIGEST`` and ``SINCE``, and run with ``--write``.
The number of a place is stored in settings, so a place keeps its number for good: the
existing table gives the order, and new places go at the end.

Usage: ``python3 -B tools/gen_time_zones.py tzdata2026f.tar.gz --check`` (default) or
``--write``. ``--reference`` prints clock times from Python's own reader of the same
files, for the ignored test in sdk/settings-core/tests/zones.rs.

No workflow runs that test, because it needs the downloaded release. Run it by hand: it
must pass before a new table lands, and the pull request says that it did. More places than
``LAST_PLACE_V10`` in sdk/settings-core/src/lib.rs need a new settings schema.
"""

from __future__ import annotations

import argparse
import hashlib
import re
import struct
import subprocess
import sys
import tarfile
import tempfile
from datetime import datetime, timedelta, timezone
from pathlib import Path
from zoneinfo import ZoneInfo

OUTPUT = Path(__file__).resolve().parents[1] / "sdk/settings-core/src/zone_table.rs"
VERSION = "2026f"
DIGEST = "01b4a91cec5167ed48c11e8ab78f2048cead78ce94b0cafcad0ae8c5a3044d3d"
SINCE = int(datetime(2026, 10, 28, tzinfo=timezone.utc).timestamp())
SOURCES = "africa antarctica asia australasia europe northamerica southamerica etcetera backward".split()
# Settings stored these five before the table existed.
FIRST = ("Etc/UTC", "Atlantic/Azores", "Europe/Lisbon", "Europe/Berlin", "Europe/Athens")
# zone.tab lists the first place of these countries for another reason than its size.
MAIN = {"AU": "Australia/Sydney", "BR": "America/Sao_Paulo", "CA": "America/Toronto", "RU": "Europe/Moscow",
        "UA": "Europe/Kyiv", "UZ": "Asia/Tashkent"}
FOOTER = re.compile(r"(<[^>]+>|[A-Za-z]+)([-+\d:]+)(?:(<[^>]+>|[A-Za-z]+)([-+\d:]+)?,(.+),(.+))?")


def seconds(text: str) -> int:
    sign = -1 if text[0] == "-" else 1
    return sign * sum(int(part) * unit for part, unit in zip(text.lstrip("+-").split(":"), (3600, 60, 1)))


def minutes(value: int) -> int:
    if value % 60:
        raise SystemExit(f"an offset of {value} seconds needs a finer table")
    return value // 60


def change(text: str) -> str:
    day, _, time = text.partition("/")
    month, week, weekday = map(int, day.removeprefix("M").split("."))
    return f"Change {{ month: {month}, week: {week}, weekday: {weekday}, second: {seconds(time or '2')} }}"


def rule(data: bytes) -> str:
    """The Rust value for one TZif file (RFC 9636): dated changes, then the footer for good."""
    def header(at: int):
        if data[at:at + 4] != b"TZif":
            raise SystemExit("no TZif file")
        return struct.unpack_from(">6I", data, at + 20)
    utc, std, leap, times, types, chars = header(0)
    at = 44 + times * 5 + types * 6 + chars + leap * 8 + std + utc
    utc, std, leap, times, types, chars = header(at)
    at += 44
    moments = struct.unpack_from(f">{times}q", data, at)
    kinds = data[at + times * 8:at + times * 9]
    offsets = [struct.unpack_from(">i", data, at + times * 9 + kind * 6)[0] for kind in range(types)]
    past = [kind for moment, kind in zip(moments, kinds) if moment <= SINCE]
    offset = minutes(offsets[past[-1] if past else 0])
    until = []
    for moment, kind in zip(moments, kinds):
        if moment > SINCE:
            until.append((moment, offset))
            offset = minutes(offsets[kind])
    match = FOOTER.fullmatch(data.rstrip(b"\n").rsplit(b"\n", 1)[1].decode())
    if not match:
        raise SystemExit("unknown form of the last rule")
    standard = -seconds(match[2])
    summer = "None"
    if match[3]:
        other = -seconds(match[4]) if match[4] else standard + 3600
        summer = f"Some(Summer {{ offset: {minutes(other)}, start: {change(match[5])}, end: {change(match[6])} }})"
    elif all(before == minutes(standard) for _, before in until):
        until = []  # only the abbreviation changes
    dated = ", ".join(f"({moment}, {before})" for moment, before in until)
    return f"Rule {{ until: &[{dated}], offset: {minutes(standard)}, summer: {summer} }}"


def numbers(name: str, values: list[int]) -> list[str]:
    lines = (f"    {', '.join(map(str, values[at:at + 20]))}," for at in range(0, len(values), 20))
    return [f"pub(super) static {name}: [u8; {len(values)}] = [", *lines, "];"]


def generate(source: Path, zones: Path) -> str:
    rows = [line.split("\t") for line in (source / "zone.tab").read_text().splitlines() if not line.startswith("#")]
    listed = sorted(row[2] for row in rows)
    main = {row[0]: row[2] for row in reversed(rows)} | MAIN
    codes = sorted(main)
    country = {row[2]: codes.index(row[0]) for row in rows}
    kept = re.findall(r'^    "([^"]+)",$', OUTPUT.read_text(), re.M) if OUTPUT.exists() else list(FIRST)
    names = kept + [name for name in listed if name not in kept]
    values = [rule((zones / name).read_bytes()) for name in names]
    rules = sorted(set(values))
    return "\n".join([
        f"//! Generated by tools/gen_time_zones.py from the IANA Time Zone Database {VERSION}",
        "//! (public domain). Do not edit.",
        "use super::{Change, Rule, Summer};",
        "",
        "/// The number that settings store is the position here plus one, so the order",
        "/// never changes and nothing is removed.",
        f"pub(super) const PLACES: [&str; {len(names)}] = [",
        *(f'    "{name}",' for name in names),
        "];",
        "",
        "/// The position of the rule of each place. Apart, so that a program that shows no",
        "/// names does not hold them.",
        *numbers("RULE_OF", [rules.index(value) for value in values]),
        "",
        "/// The country of each place, by its position in `COUNTRIES`; 255 is none.",
        *numbers("COUNTRY_OF", [country.get(name, 255) for name in names]),
        "",
        "/// ISO 3166 codes, with the number of the place that comes first for the country.",
        f"pub(super) const COUNTRIES: [(&str, u16); {len(codes)}] = [",
        *(f'    ("{code}", {names.index(main[code]) + 1}),' for code in codes),
        "];",
        "",
        f"pub(super) static RULES: [Rule; {len(rules)}] = [",
        *(f"    {value}," for value in rules),
        "];",
        "",
    ])


def reference(zones: Path) -> None:
    """Place, moment and seconds from UTC: around every change until 2100, by zoneinfo."""
    names = re.findall(r'^    "([^"]+)",$', OUTPUT.read_text(), re.M)
    start = datetime.fromtimestamp(SINCE, timezone.utc)
    for number, name in enumerate(names, 1):
        with (zones / name).open("rb") as file:
            zone = ZoneInfo.from_file(file)
        def offset(moment: datetime) -> int:
            return int(moment.astimezone(zone).utcoffset().total_seconds())
        day, before = start, offset(start)
        print(number, int(day.timestamp()), before)
        while day.year < 2100:
            after = offset(day + timedelta(days=1))
            if after != before:
                low, high = 0, 86400
                while high - low > 1:
                    middle = (low + high) // 2
                    low, high = (middle, high) if offset(day + timedelta(seconds=middle)) == before else (low, middle)
                print(number, int(day.timestamp()) + low, before)
                print(number, int(day.timestamp()) + high, after)
            day, before = day + timedelta(days=1), after


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("archive", type=Path)
    mode = parser.add_mutually_exclusive_group()
    for name in ("--check", "--write", "--reference"):
        mode.add_argument(name, action="store_true")
    args = parser.parse_args()
    if hashlib.sha256(args.archive.read_bytes()).hexdigest() != DIGEST:
        raise SystemExit(f"{args.archive} is not tzdata {VERSION}")
    with tempfile.TemporaryDirectory() as directory:
        source, zones = Path(directory, "source"), Path(directory, "zones")
        with tarfile.open(args.archive) as archive:
            archive.extractall(source, filter="data")
        subprocess.run(["zic", "-b", "slim", "-d", zones, *(source / name for name in SOURCES)], check=True)
        if args.reference:
            reference(zones)
            return 0
        text = generate(source, zones)
    if args.write:
        OUTPUT.write_text(text)
    elif not OUTPUT.exists() or OUTPUT.read_text() != text:
        print(f"{OUTPUT.name} differs from tzdata {VERSION}; run with --write", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
