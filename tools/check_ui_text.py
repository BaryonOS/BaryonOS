"""Check native interface text against the glyph atlas and its translations.

English and Dutch are read from ui/graphics/src/labels.rs, which stays the
source. Other languages live in ui/locales/<tag>.json:

    {"locale": "de", "name": "Deutsch",
     "messages": {"<key>": {"text": "...", "source": "<hash>", "status": "..."}}}

`source` is the first eight hexadecimal digits of the SHA-256 of the English
text that was translated. When the English changes, the translation is stale.

Fails on: catalogue lines this parser cannot read, a character without a glyph
in the default atlas (the renderer would draw the replacement mark), malformed
translation files, and a current translation that breaks how the code joins or
splits the text. Missing, stale and long translations are reported only, so new
English text never blocks unrelated work. `--long` lists the long ones.

This check reads files. It does not show that a language is built into an
image, selectable, or legible on a screen, and it says nothing about quality.
"""
from __future__ import annotations

import hashlib
import json
import re
import sys
import unicodedata
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
LABELS = ROOT / "ui/graphics/src/labels.rs"
ATLAS = ROOT / "ui/graphics/src/atlas.rs"
LOCALES = ROOT / "ui/locales"
# The official languages of the European Union, less the two in the catalogue.
TAGS = frozenset("bg cs da de el es et fi fr ga hr hu it lt lv mt pl pt ro sk sl sv".split())
STATUSES = frozenset(
    "machine-translated linguistically-reviewed independently-reviewed".split()
)
# shortcut: no escape sequences, because the catalogue has none; extend the
# pattern when the first backslash is needed.
ENTRY = re.compile(r'\s*([a-z][a-z0-9_]*): "([^"\\]*)", "([^"\\]*)";')
POWER = re.compile(r'pub fn power\(&self\)[^{]*\{\s*match self\.language_tag \{\s*'
                   r'"nl" => "([^"\\]*)",\s*_ => "([^"\\]*)",')
CHARS = re.compile(r"pub static CHARS: \[u32; GLYPH_COUNT\] = \[([\d,\s]*)\];")
# Design rule: allow 35 % expansion over English (docs/design/NAMING-AND-IA.md).
EXPANSION = 1.35
# The shell picks the nth word of these messages, so every language needs as many.
WORD_LISTS = frozenset("short_weekdays long_weekdays short_months long_months".split())


def digest(text: str) -> str:
    return hashlib.sha256(text.encode()).hexdigest()[:8]


def catalogue(source: str) -> tuple[dict[str, tuple[str, str]], list[str]]:
    """Return {key: (English, Dutch)} and the lines that could not be read."""
    found: dict[str, tuple[str, str]] = {}
    errors: list[str] = []
    inside = False
    for number, line in enumerate(source.splitlines(), 1):
        if re.fullmatch(r"(catalog|keyboard_labels)! \{", line):
            inside = True
        elif line == "}":
            inside = False
        elif inside and line.strip() and not line.lstrip().startswith("//"):
            entry = ENTRY.fullmatch(line)
            if not entry:
                errors.append(f"labels.rs:{number}: cannot read this catalogue line")
            elif entry[1] in found:
                errors.append(f"labels.rs:{number}: duplicate key {entry[1]}")
            else:
                found[entry[1]] = (entry[2], entry[3])
    power = POWER.search(source)
    if power:
        found["power"] = (power[2], power[1])
    else:
        errors.append("labels.rs: cannot read power()")
    return found, errors


def atlas(source: str) -> frozenset[str]:
    table = CHARS.search(source)
    return frozenset(chr(int(n)) for n in table[1].split(",") if n.strip()) if table else frozenset()


def missing_glyphs(text: str, glyphs: frozenset[str]) -> str:
    return "".join(sorted(set(text) - glyphs))


def unique(pairs):
    keys = [key for key, _ in pairs]
    if len(keys) != len(set(keys)):
        raise ValueError("duplicate key")
    return dict(pairs)


def translation_errors(path: Path, english: dict[str, str], glyphs: frozenset[str]):
    """Return (errors, current, stale, long) for one translation file."""
    try:
        data = json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=unique)
        tag, messages = data["locale"], data["messages"]
        if tag != path.stem or tag not in TAGS or not isinstance(data["name"], str):
            raise ValueError("locale must match the file name and be a supported tag")
        if not isinstance(messages, dict):
            raise ValueError("messages must be an object")
    except (OSError, ValueError, KeyError, TypeError) as error:
        return [f"{path.name}: {error!r}"], 0, 0, []
    errors, current, stale, long = [], 0, 0, []
    for key, entry in messages.items():
        where = f"{path.name}: {key}"
        if key not in english:
            errors.append(f"{where}: not in the catalogue")
            continue
        if (not isinstance(entry, dict) or set(entry) != {"text", "source", "status"}
                or not isinstance(entry["text"], str) or not entry["text"]
                or not re.fullmatch(r"[0-9a-f]{8}", str(entry["source"]))
                or entry["status"] not in STATUSES):
            errors.append(f"{where}: needs text, an eight-digit source hash and a known status")
            continue
        text = entry["text"]
        if entry["source"] != digest(english[key]):
            stale += 1
            continue
        current += 1
        if unicodedata.normalize("NFC", text) != text:
            errors.append(f"{where}: not in Unicode NFC")
        absent = missing_glyphs(text, glyphs)
        if absent:
            errors.append(f"{where}: no glyph for {absent!r}")
        source = english[key]
        # Code joins some messages with a value, so the spaces at the ends count.
        if (text[:len(text) - len(text.lstrip())] != source[:len(source) - len(source.lstrip())]
                or text[len(text.rstrip()):] != source[len(source.rstrip()):]):
            errors.append(f"{where}: spaces at the ends differ from English")
        if key in WORD_LISTS and len(text.split(" ")) != len(source.split(" ")):
            errors.append(f"{where}: needs {len(source.split(' '))} words separated by one space")
        if len(text) > max(len(english[key]) * EXPANSION, len(english[key]) + 3):
            long.append(key)
    return errors, current, stale, long


def check(labels: str, atlas_source: str, locales: Path) -> tuple[list[str], list[str]]:
    """Return (errors, report lines)."""
    entries, errors = catalogue(labels)
    glyphs = atlas(atlas_source)
    if not glyphs:
        errors.append("atlas.rs: cannot read CHARS")
    for key, texts in entries.items():
        for language, text in zip(("en", "nl"), texts):
            absent = missing_glyphs(text, glyphs)
            if absent:
                errors.append(f"labels.rs: {key} ({language}): no glyph for {absent!r}")
    # The language tag selects a table; it is not a message.
    english = {key: texts[0] for key, texts in entries.items() if key != "language_tag"}
    report = [f"en, nl: {len(english)} messages in the catalogue"]
    for path in sorted(locales.glob("*.json")) if locales.is_dir() else []:
        found, current, stale, long = translation_errors(path, english, glyphs)
        errors += found
        report.append(f"{path.stem}: {current}/{len(english)} current, {stale} stale, "
                      f"{len(english) - current - stale} missing, {len(long)} over the "
                      f"expansion allowance")
        report += [f"  long: {key}" for key in long]
    return errors, report


def main() -> int:
    errors, report = check(LABELS.read_text(encoding="utf-8"),
                           ATLAS.read_text(encoding="utf-8"), LOCALES)
    print("\n".join(line for line in report if "--long" in sys.argv or not line.startswith("  ")))
    for error in errors:
        print(f"error: {error}", file=sys.stderr)
    return 1 if errors else 0


if __name__ == "__main__":
    raise SystemExit(main())
