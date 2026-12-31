"""Keep native interface text, its translations, the glyph atlas and the letter sets consistent.

ui/locales/en.json is the source of the interface text:

    {"format": 1, "locale": "en", "name": "English",
     "messages": {"<key>": {"text": "...", "context": "...", "critical": true, "max": 24}}}

`context`, `critical` and `max` are optional. Every other language has
ui/locales/<code>.json:

    {"format": 1, "locale": "de", "name": "Deutsch",
     "messages": {"<key>": {"text": "...", "source": "<hash>", "status": "..."}}}

`source` is the first eight hexadecimal digits of the SHA-256 of the English
text that was translated. When the English changes, the translation is stale.

ui/graphics/src/labels.rs compiles English and Dutch in. `--write` rewrites its
catalogue lines from en.json and nl.json; a Dutch text that is missing or stale
is written as English. It writes nothing while there is any other error, and it
never removes a line: to remove a message, delete it from en.json and labels.rs.
Without `--write` the check fails when the file differs.

Fails on: malformed files, a character without a glyph (the renderer would draw
the replacement mark), a current translation that
breaks how the code joins or splits the text, and a labels.rs that is out of
date. Missing, stale, obsolete and long translations are reported only, so a
change to the English text never blocks unrelated work. `--long` lists the long
ones.

English and Dutch are drawn from the default atlas, every other language from its
letter set in ui/graphics/assets. English fills the gaps of every language, so it
must also fit every letter set; Dutch must also fit the Latin one, which can draw it.

This check reads files. It does not show that a language is built into an
image, selectable, or legible on a screen, and it says nothing about quality.
"""
from __future__ import annotations

import hashlib
import json
import re
import struct
import sys
import unicodedata
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
LABELS = ROOT / "ui/graphics/src/labels.rs"
ATLAS = ROOT / "ui/graphics/src/atlas.rs"
LOCALES = ROOT / "ui/locales"
LETTERS = ROOT / "ui/graphics/assets"
SOURCE = "en"
# The official languages of the European Union, less the source language.
TAGS = frozenset("bg cs da de el es et fi fr ga hr hu it lt lv mt nl pl pt ro sk sl sv".split())
# The letter set that draws a language; "latin" when it is not listed.
LETTER_SETS = {"bg": "cyrillic", "el": "greek"}
# `ai-verified` text was assessed by a language model that did not write it; see ui/locales/README.md.
# These hold only for a text whose hash is in "<status>.txt", so an edited text loses them.
PINNED = ("ai-verified", "human-reviewed")
STATUSES = frozenset(("machine-translated", *PINNED))
# shortcut: no escape sequences, because the catalogue has none; extend the
# patterns and render() when the first quote or backslash is needed.
ENTRY = re.compile(r'\s*([a-z][a-z0-9_]*): "([^"\\]*)", "([^"\\]*)";')
CHARS = re.compile(r"pub static CHARS: \[u32; GLYPH_COUNT\] = \[([\d,\s]*)\];")
# Design rule: allow 35 % expansion over English (docs/design/NAMING-AND-IA.md).
EXPANSION = 1.35
# The shell picks the nth word of these messages, so every language needs as many.
WORD_LISTS = {"short_weekdays": 7, "long_weekdays": 7, "short_months": 12, "long_months": 12}


def digest(text: str) -> str:
    return hashlib.sha256(text.encode()).hexdigest()[:8]


def verified_digest(tag: str, key: str, message: dict, text: str) -> str:
    # A message that becomes critical later needs the stricter procedure, so its pins lapse.
    return digest(json.dumps([tag, key, message["text"], message.get("critical", False), text], ensure_ascii=False))


def catalogue(source: str) -> tuple[dict[str, tuple[str, str]], list[str]]:
    """Return {key: (English, Dutch)} as labels.rs has them, and unreadable lines."""
    found: dict[str, tuple[str, str]] = {}
    errors: list[str] = []
    inside = False
    for number, line in enumerate(source.splitlines(), 1):
        if line == "catalog! {":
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
    if not found:
        errors.append("labels.rs: cannot find the catalogue")
    return found, errors


def render(labels: str, english: dict[str, str], dutch: dict[str, str]) -> str:
    """Return labels.rs with its catalogue lines taken from the two languages.

    `english` must hold every key of labels.rs.
    """
    present = catalogue(labels)[0]

    def line(indent: str, key: str) -> str:
        return f'{indent}{key}: "{english[key]}", "{dutch.get(key, english[key])}";'

    lines, inside = [], False
    for raw in labels.splitlines():
        entry = ENTRY.fullmatch(raw) if inside else None
        if raw == "catalog! {":
            inside = True
        elif inside and raw == "}":
            lines += [line("    ", key) for key in english if key not in present]
            inside = False
        elif entry and entry[1] != "language_tag":  # the tag selects a table; it is not a message
            raw = line(raw[:len(raw) - len(raw.lstrip())], entry[1])
        lines.append(raw)
    return "\n".join(lines) + ("\n" if labels.endswith("\n") else "")


def atlas(source: str) -> frozenset[str]:
    """Return the characters the default atlas draws, without the replacement mark."""
    found = CHARS.search(source)
    codes = found[1].replace(",", " ").split() if found else []
    return frozenset(chr(int(code)) for code in codes) - {"\ufffd"}


def letters(name: str) -> frozenset[str]:
    """Return the characters of one letter set; ui/graphics/src/letters.rs describes the file."""
    data = (LETTERS / f"letters-{name}.bnls").read_bytes()
    count, = struct.unpack_from("<I", data, 12)
    return frozenset(map(chr, struct.unpack_from(f"<{count}I", data, 36))) - {"\ufffd"}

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
    if set(data) != {"format", "locale", "name", "messages"} or not isinstance(data["messages"], dict):
        raise ValueError("needs exactly format, locale, name and an object of messages")
    if type(data["format"]) is not int or data["format"] != 1:
        raise ValueError("format must be 1")
    return data["messages"]


def text_errors(key: str, text: str, glyphs: frozenset[str], limit: int | None, compiled: bool) -> list[str]:
    """Return what is wrong with one text; `compiled` text goes into labels.rs."""
    errors = [] if unicodedata.normalize("NFC", text) == text else ["not in Unicode NFC"]
    if absent := missing_glyphs(text, glyphs):
        errors.append(f"no glyph for {absent!r}")
    words = text.split(" ")
    if key in WORD_LISTS and (len(words) != WORD_LISTS[key] or "" in words):
        errors.append(f"needs {WORD_LISTS[key]} words separated by one space")
    if limit is not None and len(text) > limit:
        errors.append("longer than max")
    if compiled and re.search(r'["\\]', text):
        errors.append("labels.rs cannot hold a quote or backslash yet")
    return errors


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
                or not isinstance(entry.get("text"), str) or not entry["text"].strip()
                or set(entry) - {"text", "context", "critical", "max"}
                or not isinstance(entry.get("context", "x"), str) or not entry.get("context", "x")
                or entry.get("critical", True) is not True
                or type(entry.get("max", 1)) is not int or entry.get("max", 1) < 1):
            errors.append(f"{where}: needs a lower-case key, text, and at most a context, critical: true and max")
            continue
        english[key] = entry
        errors += [f"{where}: {error}" for error in
                   text_errors(key, entry["text"], glyphs, entry.get("max"), compiled=True)]
    return english, errors


def translation_errors(path: Path, english: dict[str, dict], glyphs: frozenset[str]):
    """Return (errors, {key: current entry}, stale, obsolete, long) for one translation file."""
    try:
        messages = read(path, TAGS)
    except (OSError, ValueError, KeyError, TypeError) as error:
        return [f"{path.name}: {error!r}"], {}, 0, 0, []
    errors, current, stale, obsolete, long = [], {}, 0, 0, []
    pins = {status: set(file.read_text(encoding="utf-8").split()) if file.is_file() else set()
            for status in PINNED for file in [path.with_name(f"{status}.txt")]}
    for key, entry in messages.items():
        where = f"{path.name}: {key}"
        if key not in english:  # the English message was removed; the entry can go later
            obsolete += 1
            continue
        if (not isinstance(entry, dict) or set(entry) != {"text", "source", "status"}
                or not isinstance(entry["text"], str) or not entry["text"].strip()
                or not re.fullmatch(r"[0-9a-f]{8}", str(entry["source"]))
                or str(entry["status"]) not in STATUSES):
            errors.append(f"{where}: needs text, an eight-digit source hash and a known status")
            continue
        text, source = entry["text"], english[key]["text"]
        if entry["source"] != digest(source):
            stale += 1
            continue
        current[key] = entry
        status = entry["status"]
        if status in pins and verified_digest(path.stem, key, english[key], text) not in pins[status]:
            errors.append(f"{where}: {status} is only for a text listed in {status}.txt")
        errors += [f"{where}: {error}" for error in
                   text_errors(key, text, glyphs, english[key].get("max"), compiled=path.stem == "nl")]
        # Code joins some messages with a value, so the spaces at the ends count.
        if (text[:len(text) - len(text.lstrip())] != source[:len(source) - len(source.lstrip())]
                or text[len(text.rstrip()):] != source[len(source.rstrip()):]):
            errors.append(f"{where}: spaces at the ends differ from English")
        # Code puts a value in the place of each name in braces.
        if sorted(re.findall(r"{\w*}|[{}]", text)) != sorted(re.findall(r"{\w*}|[{}]", source)):
            errors.append(f"{where}: names in braces differ from English")
        if len(text) > max(len(source) * EXPANSION, len(source) + 3):
            long.append(key)
    return errors, current, stale, obsolete, long


def check(labels: str, atlas_source: str, locales: Path) -> tuple[list[str], list[str], str]:
    """Return (errors, report lines, the labels.rs to write).

    The last one equals `labels` while there is an error other than a difference.
    """
    glyphs = atlas(atlas_source)
    sets = {name: letters(name) for name in {"latin", *LETTER_SETS.values()}}
    errors = [] if glyphs else ["atlas.rs: cannot read CHARS"]
    present, found = catalogue(labels)
    errors += found
    english, found = source_errors(locales / f"{SOURCE}.json", glyphs.intersection(*sets.values()))
    errors += found
    errors += [f"labels.rs: {key} is not in {SOURCE}.json; add it there or remove it here"
               for key in present if key not in english and key != "language_tag"]
    if not (locales / "nl.json").is_file():
        errors.append("nl.json: missing; labels.rs needs the Dutch text")
    critical = {key for key, entry in english.items() if entry.get("critical")}
    report = [f"{SOURCE}: {len(english)} messages, {len(critical)} critical"]
    dutch: dict[str, str] = {}
    for path in sorted(locales.glob("*.json")):
        if path.stem == SOURCE:
            continue
        found, current, stale, obsolete, long = translation_errors(
            path, english, glyphs & sets["latin"] if path.stem == "nl" else sets[LETTER_SETS.get(path.stem, "latin")])
        errors += found
        if path.stem == "nl":
            # A critical text without the stricter check stays English.
            dutch = {key: entry["text"] for key, entry in current.items()
                     if key not in critical or entry["status"] != "machine-translated"}
        checked = [current[key]["status"] for key in critical & set(current)]
        report.append(f"{path.stem}: {len(current)}/{len(english)} current, {stale} stale, "
                      f"{len(english) - len(current) - stale} missing, {obsolete} obsolete, "
                      f"{len(long)} over the expansion allowance; "
                      f"critical verified by a model {checked.count('ai-verified')}, "
                      f"reviewed by a person {checked.count('human-reviewed')} of {len(critical)}")
        report += [f"  long: {key}" for key in long]
    texts = {key: entry["text"] for key, entry in english.items()}
    generated = labels if errors else render(labels, texts, dutch)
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
