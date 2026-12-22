"""Keep native interface text, its translations and the glyph atlas consistent.

ui/locales/en.json is the source of the interface text:

    {"locale": "en", "name": "English",
     "messages": {"<key>": {"text": "...", "context": "...", "critical": true, "max": 24}}}

`context`, `critical` and `max` are optional. Every other language has
ui/locales/<code>.json:

    {"locale": "de", "name": "Deutsch",
     "messages": {"<key>": {"text": "...", "source": "<hash>", "status": "..."}}}

`source` is the first eight hexadecimal digits of the SHA-256 of the English
text that was translated. When the English changes, the translation is stale.

ui/graphics/src/labels.rs compiles English and Dutch in. `--write` rewrites its
catalogue lines from en.json and nl.json; a Dutch text that is missing or stale
is written as English. Without `--write` the check fails when the file differs.

Fails on: malformed files, a character without a glyph in the default atlas
(the renderer would draw the replacement mark), a current translation that
breaks how the code joins or splits the text, and a labels.rs that is out of
date. Missing, stale, obsolete and long translations are reported only, so a
change to the English text never blocks unrelated work. `--long` lists the long
ones.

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
SOURCE = "en"
# The official languages of the European Union, less the source language.
TAGS = frozenset("bg cs da de el es et fi fr ga hr hu it lt lv mt nl pl pt ro sk sl sv".split())
# `imported` marks the Dutch text that predates these files; no review of it is recorded.
STATUSES = frozenset(
    "imported machine-translated linguistically-reviewed independently-reviewed".split()
)
# shortcut: no escape sequences, because the catalogue has none; extend the
# patterns and render() when the first quote or backslash is needed.
ENTRY = re.compile(r'\s*([a-z][a-z0-9_]*): "([^"\\]*)", "([^"\\]*)";')
POWER = re.compile(r'(pub fn power\(&self\)[^{]*\{\s*match self\.language_tag \{\s*"nl" => ")'
                   r'([^"\\]*)(",\s*_ => ")([^"\\]*)(",)')
CHARS = re.compile(r"pub static CHARS: \[u32; GLYPH_COUNT\] = \[([\d,\s]*)\];")
# Design rule: allow 35 % expansion over English (docs/design/NAMING-AND-IA.md).
EXPANSION = 1.35
# The shell picks the nth word of these messages, so every language needs as many.
WORD_LISTS = frozenset("short_weekdays long_weekdays short_months long_months".split())


def digest(text: str) -> str:
    return hashlib.sha256(text.encode()).hexdigest()[:8]


def catalogue(source: str) -> tuple[dict[str, tuple[str, str]], list[str]]:
    """Return {key: (English, Dutch)} as labels.rs has them, and unreadable lines."""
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
        found["power"] = (power[4], power[2])
    else:
        errors.append("labels.rs: cannot read power()")
    return found, errors


def render(labels: str, english: dict[str, str], dutch: dict[str, str]) -> str:
    """Return labels.rs with its catalogue lines taken from the two languages."""
    present = catalogue(labels)[0]

    def line(indent: str, key: str) -> str:
        return f'{indent}{key}: "{english[key]}", "{dutch.get(key, english[key])}";'

    lines, block = [], ""
    for raw in labels.splitlines():
        opened = re.fullmatch(r"(catalog|keyboard_labels)! \{", raw)
        entry = ENTRY.fullmatch(raw) if block else None
        if opened:
            block = opened[1]
        elif block and raw == "}":
            if block == "catalog":
                lines += [line("    ", key) for key in english if key not in present]
            block = ""
        elif entry and entry[1] != "language_tag":  # the tag selects a table; it is not a message
            if entry[1] not in english:
                continue
            raw = line(raw[:len(raw) - len(raw.lstrip())], entry[1])
        lines.append(raw)
    text = "\n".join(lines) + ("\n" if labels.endswith("\n") else "")
    if "power" in english:
        text = POWER.sub(lambda found: found[1] + dutch.get("power", english["power"]) + found[3]
                         + english["power"] + found[5], text)
    return text


def atlas(source: str) -> frozenset[str]:
    found = CHARS.search(source)
    return frozenset(chr(int(code)) for code in found[1].replace(",", " ").split()) if found else frozenset()


def missing_glyphs(text: str, glyphs: frozenset[str]) -> str:
    return "".join(sorted(set(text) - glyphs))


def unique(pairs):
    keys = [key for key, _ in pairs]
    if len(keys) != len(set(keys)):
        raise ValueError("duplicate key")
    return dict(pairs)


def read(path: Path, tags) -> dict:
    data = json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=unique)
    if data["locale"] != path.stem or data["locale"] not in tags or not isinstance(data["name"], str) or not data["name"]:
        raise ValueError("locale must match the file name and be a supported language")
    if not isinstance(data["messages"], dict):
        raise ValueError("messages must be an object")
    return data["messages"]


def text_errors(text: str, glyphs: frozenset[str]) -> list[str]:
    errors = [] if unicodedata.normalize("NFC", text) == text else ["not in Unicode NFC"]
    absent = missing_glyphs(text, glyphs)
    return errors + ([f"no glyph for {absent!r}"] if absent else [])


def source_errors(path: Path, glyphs: frozenset[str]) -> tuple[dict[str, dict], list[str]]:
    """Return ({key: valid source entry}, errors) for the source file."""
    try:
        messages = read(path, {SOURCE})
    except (OSError, ValueError, KeyError, TypeError) as error:
        return {}, [f"{path.name}: {error!r}"]
    english, errors = {}, []
    for key, entry in messages.items():
        where = f"{path.name}: {key}"
        if (not re.fullmatch(r"[a-z][a-z0-9_]*", key) or key == "language_tag" or not isinstance(entry, dict)
                or not isinstance(entry.get("text"), str) or not entry["text"]
                or set(entry) - {"text", "context", "critical", "max"}
                or not isinstance(entry.get("context", "x"), str) or not entry.get("context", "x")
                or entry.get("critical", True) is not True
                or type(entry.get("max", 1)) is not int or entry.get("max", 1) < 1):
            errors.append(f"{where}: needs a lower-case key, text, and at most a context, critical: true and max")
            continue
        english[key] = entry
        errors += [f"{where}: {error}" for error in text_errors(entry["text"], glyphs)]
        if re.search(r'["\\]', entry["text"]):
            errors.append(f"{where}: labels.rs cannot hold a quote or backslash yet")
        if len(entry["text"]) > entry.get("max", len(entry["text"])):
            errors.append(f"{where}: longer than max")
    return english, errors


def translation_errors(path: Path, english: dict[str, dict], glyphs: frozenset[str]):
    """Return (errors, {key: current entry}, stale, obsolete, long) for one translation file."""
    try:
        messages = read(path, TAGS)
    except (OSError, ValueError, KeyError, TypeError) as error:
        return [f"{path.name}: {error!r}"], {}, 0, 0, []
    errors, current, stale, obsolete, long = [], {}, 0, 0, []
    for key, entry in messages.items():
        where = f"{path.name}: {key}"
        if key not in english:  # the English message was removed; the entry can go later
            obsolete += 1
            continue
        if (not isinstance(entry, dict) or set(entry) != {"text", "source", "status"}
                or not isinstance(entry["text"], str) or not entry["text"]
                or not re.fullmatch(r"[0-9a-f]{8}", str(entry["source"]))
                or entry["status"] not in STATUSES
                or (entry["status"] == "imported" and path.stem != "nl")):
            errors.append(f"{where}: needs text, an eight-digit source hash and a known status")
            continue
        text, source = entry["text"], english[key]["text"]
        if entry["source"] != digest(source):
            stale += 1
            continue
        current[key] = entry
        errors += [f"{where}: {error}" for error in text_errors(text, glyphs)]
        # Code joins some messages with a value, so the spaces at the ends count.
        if (text[:len(text) - len(text.lstrip())] != source[:len(source) - len(source.lstrip())]
                or text[len(text.rstrip()):] != source[len(source.rstrip()):]):
            errors.append(f"{where}: spaces at the ends differ from English")
        if key in WORD_LISTS and len(text.split(" ")) != len(source.split(" ")):
            errors.append(f"{where}: needs {len(source.split(' '))} words separated by one space")
        if len(text) > english[key].get("max", len(text)):
            errors.append(f"{where}: longer than max")
        if path.stem == "nl" and re.search(r'["\\]', text):
            errors.append(f"{where}: labels.rs cannot hold a quote or backslash yet")
        if len(text) > max(len(source) * EXPANSION, len(source) + 3):
            long.append(key)
    return errors, current, stale, obsolete, long


def check(labels: str, atlas_source: str, locales: Path) -> tuple[list[str], list[str], str]:
    """Return (errors, report lines, the labels.rs the sources generate)."""
    glyphs = atlas(atlas_source)
    errors = [] if glyphs else ["atlas.rs: cannot read CHARS"]
    errors += catalogue(labels)[1]
    english, found = source_errors(locales / f"{SOURCE}.json", glyphs)
    errors += found
    critical = {key for key, entry in english.items() if entry.get("critical")}
    report = [f"{SOURCE}: {len(english)} messages, {len(critical)} critical"]
    dutch: dict[str, str] = {}
    for path in sorted(locales.glob("*.json")):
        if path.stem == SOURCE:
            continue
        found, current, stale, obsolete, long = translation_errors(path, english, glyphs)
        errors += found
        if path.stem == "nl":
            dutch = {key: entry["text"] for key, entry in current.items()}
        reviewed = sum(current[key]["status"] == "independently-reviewed" for key in critical & set(current))
        report.append(f"{path.stem}: {len(current)}/{len(english)} current, {stale} stale, "
                      f"{len(english) - len(current) - stale} missing, {obsolete} obsolete, "
                      f"{len(long)} over the expansion allowance; "
                      f"critical independently reviewed {reviewed}/{len(critical)}")
        report += [f"  long: {key}" for key in long]
    texts = {key: entry["text"] for key, entry in english.items()}
    generated = render(labels, texts, dutch) if texts else labels
    if generated != labels:
        errors.append("labels.rs differs from ui/locales; run python3 -B tools/check_ui_text.py --write")
    return errors, report, generated


def main() -> int:
    labels = LABELS.read_text(encoding="utf-8")
    errors, report, generated = check(labels, ATLAS.read_text(encoding="utf-8"), LOCALES)
    if "--write" in sys.argv and generated != labels:
        LABELS.write_text(generated, encoding="utf-8")
        errors, report, _ = check(generated, ATLAS.read_text(encoding="utf-8"), LOCALES)
    print("\n".join(line for line in report if "--long" in sys.argv or not line.startswith("  ")))
    for error in errors:
        print(f"error: {error}", file=sys.stderr)
    return 1 if errors else 0


if __name__ == "__main__":
    raise SystemExit(main())
