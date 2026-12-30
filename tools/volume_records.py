"""Independent v7 record check for the one-note cold restart test.

The caller verifies the root, active pages and partition bounds. Only ordinary
saves of document zero with one data block per version are supported here.
Its unsaved text may have been kept before the save; only a removed record,
without contents, may be left of that.
"""
from __future__ import annotations

import struct

import volume_disk as disk


HEAD = 24
TAIL = 4056
RECORD = 800
DOCUMENT = 128
VERSION = 224
KEPT = 32  # volume_core::KEPT.start: the unsaved text of document 0
ENTRY = 20
# After the sole data pointer the other 200 entries are empty, then padding.
MAP_TAIL = (b"\xff" * 4 + bytes(16)) * 200 + bytes(disk.CHUNK - 201 * ENTRY)


def _version(raw: bytes, expected: int, block) -> dict:
    revision, length, remaining, checksum, origin = struct.unpack_from("<5Q", raw)
    top, check = struct.unpack_from("<IQ", raw, 72)
    size, depth, flags = raw[92:95]
    name = raw[40:40 + size]
    if (revision != expected or not 0 < length <= disk.CHUNK or remaining != length
            or origin or depth != 1 or flags or size > disk.NAME or not disk.valid_name(name)
            or any(raw[40 + size:72]) or any(raw[84:92]) or any(raw[95:])):
        raise ValueError("invalid or unsupported v7 note version")

    mapping = block(top, check)
    number, check = struct.unpack_from("<IQ", mapping)
    if any(mapping[12:ENTRY]) or mapping[ENTRY:] != MAP_TAIL:
        raise ValueError("unexpected v7 note map entries or padding")
    data = block(number, check)
    if any(data[length:]) or disk.fnv(data[:length]) != checksum:
        raise ValueError("invalid v7 note bytes or padding")
    return dict(revision=revision, length=length, name=name.decode("utf-8"),
                content_revision=None, chunks=[number], content_hex=data[:length].hex())


def _blocks(read, allocated: set[int], seen: set[int], content: int, blocks: int, volume: bytes):
    seed = disk.fnv(volume)

    def block(number: int, checksum: int) -> bytes:
        if number >= blocks or number not in allocated or number in seen:
            raise ValueError("invalid, missing or repeated v7 note block")
        seen.add(number)
        data = read(content + number * disk.CHUNK_SECTORS, disk.CHUNK_SECTORS)
        if len(data) != disk.CHUNK or disk.fnv(data, seed) != checksum:
            raise ValueError("v7 note block short or checksum mismatch")
        return data
    return block


def documents(read, pages: list[bytes], allocated: set[int], content: int,
              blocks: int, clock: int, volume: bytes) -> dict[int, dict]:
    """Every used record, also a removed one, of a volume with ordinary small saves only."""
    if len(volume) != 16 or not any(volume) or content < 0 or blocks <= 0:
        raise ValueError("invalid v7 content range or volume identifier")
    seen: set[int] = set()
    block = _blocks(read, allocated, seen, content, blocks, volume)
    result = {}
    for number in range(len(pages) * 5):
        start = HEAD + number % 5 * RECORD
        raw = pages[number // 5][start:start + RECORD]
        if not any(raw):
            continue
        revision, request, created, modified = struct.unpack_from("<4Q", raw)
        present, history = raw[70], raw[74]
        if (not revision or not request or not 0 < created <= modified <= clock or revision > clock
                or present > 1 or history > disk.HISTORY or any(raw[32:70]) or any(raw[71:74])
                or any(raw[75:DOCUMENT])):
            raise ValueError(f"invalid or unsupported v7 record {number}")
        versions, newest = [], revision + 1
        for index in range(disk.HISTORY + 1):
            part = raw[DOCUMENT + index * VERSION:DOCUMENT + (index + 1) * VERSION]
            if index > history or index == 0 and not present:
                if any(part):
                    raise ValueError(f"unexpected version in v7 record {number}")
                continue
            own, = struct.unpack_from("<Q", part)
            if own >= newest:
                raise ValueError(f"version order of v7 record {number}")
            newest = own
            versions.append(_version(part, own, block))
        result[number] = dict(revision=revision, created=created, modified=modified,
                              present=bool(present), versions=versions)
    if seen != allocated:
        raise ValueError("unreferenced v7 blocks")
    return result


def records(read, pages: list[bytes], allocated: set[int], content: int,
            blocks: int, clock: int, volume: bytes) -> list[dict]:
    """Decode verified record pages. Both read and content use volume-relative sectors."""
    if len(volume) != 16 or not any(volume) or content < 0 or blocks <= 0:
        raise ValueError("invalid v7 content range or volume identifier")
    # Creation initializes seven pages for the first 32 document numbers.
    if len(pages) != 7 or any(len(page) != disk.CHUNK for page in pages):
        raise ValueError("unexpected v7 record page count or size")
    last, start = KEPT // 5, HEAD + KEPT % 5 * RECORD
    raw = pages[last][start:start + RECORD]
    if any(raw):
        revision, request, created, modified = struct.unpack_from("<4Q", raw)
        if any(raw[32:]) or not 0 < revision <= clock or not request or not 0 < created <= modified <= clock:
            raise ValueError("kept text left behind, or an invalid removed v7 record")
    rest = [*pages[1:last], pages[last][:start] + bytes(RECORD) + pages[last][start + RECORD:]]
    if any(pages[0][HEAD + RECORD:TAIL]) or any(any(page[HEAD:TAIL]) for page in rest):
        raise ValueError("unexpected additional v7 document")

    raw = pages[0][HEAD:HEAD + RECORD]
    revision, request, created, modified = struct.unpack_from("<4Q", raw)
    tags, kind, present, collection, installed, state, history, recovered = struct.unpack_from(
        "<IH6B", raw, 64)
    if (not 0 < revision <= clock or not request or not 0 < created <= modified <= clock
            or present != 1 or tags or kind or collection or installed or state or recovered
            or history != min(revision - 1, disk.HISTORY)
            or any(raw[32:64]) or any(raw[76:DOCUMENT])
            or any(raw[DOCUMENT + (history + 1) * VERSION:])):
        raise ValueError("invalid or unsupported v7 note record")

    seen = set()
    block = _blocks(read, allocated, seen, content, blocks, volume)

    versions = []
    for index in range(history + 1):
        start = DOCUMENT + index * VERSION
        versions.append(_version(raw[start:start + VERSION], revision - index, block))
    if seen != allocated:
        raise ValueError("unreferenced v7 blocks")

    objects = [dict(object=i, revision=0, request_id=0, created=0, modified=0,
                    present=False, collection=0, tags=0, kind=0, versions=[])
               for i in range(disk.PER_DOMAIN)]
    objects[0].update(revision=revision, request_id=request, created=created, modified=modified,
                      present=True, versions=versions)
    return objects
