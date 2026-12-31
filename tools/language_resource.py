#!/usr/bin/env python3
"""Write the words of the languages and pack them with the letter sets.

    python3 -B tools/language_resource.py OUT

`ui/graphics/src/language.rs` describes the format and reads it. A text that is missing
or stale, or critical and not verified, is written in English; see ui/locales/README.md.
"""
from pathlib import Path
import struct
import sys

import check_ui_text as text

MAX_PARTS = 64
PLACES = text.LOCALES / "places.tsv"


def checksum(data: bytes) -> int:
    """FNV-1a; the caller leaves the four bytes of the checksum at zero."""
    value = 0x811C9DC5
    for byte in data:
        value = (value ^ byte) * 0x01000193 & 0xFFFFFFFF
    return value


def sealed(data: bytes, at: int) -> bytes:
    return data[:at] + struct.pack("<I", checksum(data)) + data[at + 4:]


def label(name: str) -> bytes:
    if not (name.isascii() and name.isalpha() and name.islower() and len(name) <= 12):
        raise ValueError(f"{name!r}: a name has 1 to 12 lower-case ASCII letters")
    return name.encode()


def words(tag: str, letters: str, messages: dict[str, str]) -> bytes:
    """The texts of one language in the order of `messages`, drawn with the set `letters`."""
    texts = [text.encode() for text in messages.values()]
    if not all(texts):
        raise ValueError(f"{tag}: a text is empty")
    ends, end = [], 0
    for text in texts:
        ends.append(end := end + len(text))
    body = struct.pack("<12s", label(letters)) + struct.pack(f"<{len(ends)}I", *ends) + b"".join(texts)
    names = checksum("".join(f"{key}\n" for key in messages).encode())
    head = struct.pack("<4sHHIII12sI", b"BNLW", 1, 0, names, len(texts), 36 + len(body), label(tag), 0)
    return sealed(head + body, 32)


def resource(parts: dict[str, bytes]) -> bytes:
    if len(parts) > MAX_PARTS:
        raise ValueError(f"at most {MAX_PARTS} parts")
    start = 16 + 20 * len(parts)
    entries, content = b"", b"".join(parts.values())
    for name, part in parts.items():
        entries += struct.pack("<12sII", label(name), start, len(part))
        start += len(part)
    return sealed(struct.pack("<4sHHII", b"BNLR", 1, len(parts), start, 0) + entries, 12) + content

def shown(source: dict, entry: dict | None) -> str:
    """The translation, or the English text where the translation may not be shown."""
    if (entry and entry["source"] == text.digest(source["text"])
            and not (source.get("critical") and entry["status"] == "machine-translated")):
        return entry["text"]
    return source["text"]

def repository() -> bytes:
    """All languages of ui/locales in the field order of labels.rs, and the letter sets they use."""
    labels = text.LABELS.read_text(encoding="utf-8")
    errors, _, _ = text.check(labels, text.ATLAS.read_text(encoding="utf-8"), text.LOCALES)
    if errors:
        raise ValueError("; ".join(errors))
    english = text.read(text.LOCALES / "en.json", {"en"})
    parts = {}
    for path in sorted(text.LOCALES.glob("*.json")):
        if path.stem == text.SOURCE:
            continue
        translated = text.read(path, text.TAGS)
        messages = {}
        for key in text.catalogue(labels)[0]:
            if key == "language_tag":
                messages[key] = path.stem
                continue
            messages[key] = shown(english[key], translated.get(key))
        parts[path.stem] = words(path.stem, text.LETTER_SETS.get(path.stem, "latin"), messages)
    # Cyrillic comes last, across the 2 MiB where the second page table of the kernel starts: the
    # desktop trial reads both tables when it chooses Bulgarian.
    letters = {name: (text.LETTERS / f"letters-{name}.bnls").read_bytes()
               for name in sorted({"latin", *text.LETTER_SETS.values()}, reverse=True)}
    return resource(parts | places() | letters)

def places() -> dict[str, bytes]:
    """The names of places and countries: one part per language, and one with local names."""
    head, *rows = (line.split("\t") for line in PLACES.read_text(encoding="utf-8").splitlines())
    return {f"places{tag}": words(f"places{tag}", text.LETTER_SETS.get(tag, "latin"), {row[0]: row[at] for row in rows})
            for at, tag in enumerate(head) if at}

if __name__ == "__main__":
    Path(sys.argv[1]).write_bytes(repository())
