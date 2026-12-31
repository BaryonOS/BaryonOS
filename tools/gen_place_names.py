#!/usr/bin/env python3
"""Generate ui/locales/places.tsv: places and countries in every product language.

The names come from the Unicode CLDR (Unicode-3.0, see ui/locales/). Download the two
packages in ``PACKAGES`` from https://registry.npmjs.org/ and put them in one directory.
A row is a place or country of ``zones::NAMES``, in that order. CLDR gives no name where
the English one is right; the row then holds the English name. The last column has the
name that people use at the place itself, for search only.

Usage: ``python3 -B tools/gen_place_names.py DIRECTORY --check`` (default) or ``--write``.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import sys
import tarfile
import unicodedata
from pathlib import Path

import check_ui_text as text

ROOT = Path(__file__).resolve().parents[1]
OUTPUT = ROOT / "ui/locales/places.tsv"
TABLE = ROOT / "sdk/settings-core/src/zone_table.rs"
PACKAGES = {
    "cldr-dates-full-49.1.0.tgz": "932dede2fac716d900a5fb9ac3ebb281b6b778e43243f84ddf54b04312e6f632",
    "cldr-localenames-full-49.1.0.tgz": "a85e5b37181880b8e980dcc8544d6279fb3b80eac36d49ae37e5fd310e80e63d",
}
# The language of a product at the main places of a country, where it is not the country's own code.
SPOKEN = {"AT": "de", "BE": "nl", "BG": "bg", "CH": "de", "CY": "el", "CZ": "cs", "DE": "de", "DK": "da",
          "EE": "et", "ES": "es", "FI": "fi", "FR": "fr", "GR": "el", "HR": "hr", "HU": "hu", "IT": "it",
          "LI": "de", "LT": "lt", "LU": "fr", "LV": "lv", "MC": "fr", "MT": "mt", "NL": "nl", "PL": "pl",
          "PT": "pt", "RO": "ro", "SE": "sv", "SI": "sl", "SK": "sk", "SM": "it", "VA": "it"}


def table() -> tuple[list[str], list[str], list[int]]:
    source = TABLE.read_text(encoding="utf-8")
    places = re.findall(r'^    "([^"]+)",$', source, re.M)
    codes = re.findall(r'^    \("([A-Z]{2})", \d+\),$', source, re.M)
    country = re.search(r"COUNTRY_OF: [^=]+= \[([^]]+)\]", source)[1]
    return places, codes, [int(number) for number in re.findall(r"\d+", country)]


def load(directory: Path, tag: str) -> tuple[dict, dict]:
    """The zones and the countries of one language."""
    # CLDR calls the Portuguese of Portugal pt-PT.
    folder = {"pt": "pt-PT"}.get(tag, tag)
    parts = []
    for package, name in zip(PACKAGES, ("timeZoneNames", "territories")):
        with tarfile.open(directory / package) as archive:
            parts.append(json.load(archive.extractfile(f"package/main/{folder}/{name}.json"))["main"][folder])
    return parts[0]["dates"]["timeZoneNames"]["zone"], parts[1]["localeDisplayNames"]["territories"]


def drawn(name: str, letters: frozenset[str]) -> str:
    """The name without the marks that the letter set does not have, as in Agri for Ağrı, and
    without soft hyphens."""
    name = name.replace("\u00ad", "")
    return "".join(c if c in letters else {"ı": "i"}.get(c, unicodedata.normalize("NFD", c)[0]) for c in name)


def city(zones: dict, place: str) -> str | None:
    for part in place.split("/"):
        zones = zones.get(part, {})
    return zones.get("exemplarCity")


def generate(directory: Path) -> str:
    places, codes, country = table()
    columns, cities = {}, {}
    for tag in sorted({text.SOURCE, *text.TAGS}):
        zones, territories = load(directory, tag)
        cities[tag] = [city(zones, place) for place in places]
        columns[tag] = cities[tag] + [territories.get(code) for code in codes]
    english = [name or place.rsplit("/", 1)[1].replace("_", " ")
               for name, place in zip(columns[text.SOURCE], places + codes)]
    for tag, names in columns.items():
        letters = text.letters(text.LETTER_SETS.get(tag, "latin"))
        columns[tag] = [drawn(name or fallback, letters) for name, fallback in zip(names, english)]
        missing = set("".join(columns[tag])) - letters
        if missing:
            raise SystemExit(f"{tag}: no letters for {''.join(sorted(missing))}")
    spoken = [SPOKEN.get(codes[number]) if number < len(codes) else None for number in country]
    columns["local"] = [cities[tag][at] or english[at] if tag else english[at] for at, tag in enumerate(spoken)]
    columns["local"] += english[len(places):]
    rows = [["name", *columns], *zip(places + codes, *columns.values())]
    if any("\t" in cell or not cell.strip() for row in rows for cell in row):
        raise SystemExit("a name is empty or holds a tab")
    return "".join("\t".join(row) + "\n" for row in rows)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("directory", type=Path)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--write", action="store_true")
    args = parser.parse_args()
    for name, digest in PACKAGES.items():
        if hashlib.sha256((args.directory / name).read_bytes()).hexdigest() != digest:
            raise SystemExit(f"{name} is not the expected package")
    names = generate(args.directory)
    if args.write:
        OUTPUT.write_text(names, encoding="utf-8")
    elif not OUTPUT.exists() or OUTPUT.read_text(encoding="utf-8") != names:
        print(f"{OUTPUT.name} differs from the packages; run with --write", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
