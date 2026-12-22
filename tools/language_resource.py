#!/usr/bin/env python3
"""Write the words of the languages and pack them with the letter sets.

`ui/graphics/src/language.rs` describes the format and reads it.
"""
import struct

MAX_PARTS = 64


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
