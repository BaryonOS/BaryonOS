#!/usr/bin/env python3
"""Synthetic M6e volume images and an independent host disk oracle (format v2,
and table v3 with S09 L2 provenance when a caller passes `allow_v3=True`).

This is a separate Python implementation of the volume-core v2 on-disk rules
(table copies, sector seals with attempt digest, cross-copy choice, objects
with metadata and history, collections, chunk checksums and the app fixture
content). It never trusts guest output: the runner compares guest-reported
digests with the digests computed here from the raw image.

Table v3 (docs/implementation/S09-L2-PROVENANCE.md section 2) only adds
fields in bytes v2 requires to be zero. The default `allow_v3=False` is the
frozen v2 reader: it refuses a v3 copy as it always did, so a v2-only
reader stays testable beside the v3-capable decoders.

Table v4 (domain 2, issue 1198 part D) is read only with `allow_v4=True`, or
by `analyse` with `scope=VOLUME_SECTORS_V4` for a kernel grant of 676
sectors; the default 580-sector scope still refuses it.
"""
from __future__ import annotations
import hashlib
import json
import zlib
from pathlib import Path
import struct
import uuid

SECTOR = 512
IMAGE_SECTORS = 2048
FIRST = 4
OBJECTS = 16
PER_DOMAIN = 8
DOMAINS = 2
COLLECTIONS = 4
HISTORY = 2
TABLE_SECTORS = 2 + 2 * OBJECTS
DATA_START = 2 * TABLE_SECTORS
CHUNK_SECTORS = 8
CHUNK = 4096
CHUNKS = 64
VOLUME_SECTORS = DATA_START + CHUNKS * CHUNK_SECTORS
MAX_CHUNKS = 16
MAX_LENGTH = MAX_CHUNKS * CHUNK
QUOTA = 40
NAME = 32
HEAD = 64
VERSION_BYTES = 216
COLLECTION_BYTES = 56
CLOCKS = 40
TRAILER = 488
NO_CHUNK = 0xFFFF
MAGIC = b"NOSVOL02"
FORMAT_MARKER_MAGIC = b"NOSFMT02"
FORMAT_MARKER_VERSION = 1
FNV_OFFSET = 0xCBF29CE484222325
FNV_PRIME = 0x100000001B3
MASK = (1 << 64) - 1
# Table v3 provenance offsets.
HEADER_ORIGINS = 56          # header: one u64 per collection, domain * 4 + i - 1
HEADER_ORIGINS_END = HEADER_ORIGINS + 8 * DOMAINS * COLLECTIONS
INSTALLED = HEAD + VERSION_BYTES  # head 280: u8 installed (0..=3)
OBJECT_ORIGINS = 288         # head: origin_revision, origin_created, origin_modified, current origin
OBJECT_ORIGINS_END = 320
HISTORY_ORIGINS = HISTORY * VERSION_BYTES  # history 432: one u64 per history version
HISTORY_ORIGINS_END = HISTORY_ORIGINS + 8 * HISTORY
# Table v4 (services/volume/src/lib.rs, table.rs): domain 2 (objects 16..23,
# no collections, private chunks 64..71) in a per-slot extension that shares
# the copy's generation, attempt digest and sector checksums. The legacy
# constants above stay the v2/v3 geometry.
V4 = 4
SYSTEM_DOMAIN = 2
SYSTEM_CHUNKS = 8
ALL_CHUNKS = CHUNKS + SYSTEM_CHUNKS
ALL_OBJECTS = OBJECTS + PER_DOMAIN
SYSTEM_CLOCK = HEADER_ORIGINS_END  # header: u64 clock of domain 2
SYSTEM_CLOCK_END = SYSTEM_CLOCK + 8
EXTENSION_SECTORS = 2 * PER_DOMAIN
EXTENSION_START = DATA_START + ALL_CHUNKS * CHUNK_SECTORS
VOLUME_SECTORS_V4 = EXTENSION_START + 2 * EXTENSION_SECTORS
# Table v5: domain 3 (objects 24..31, protected projects, no collections,
# private chunks 76..475) in a second extension behind its chunks. Chunks
# 72..75 are the sectors of the v4 extension and belong to no pool.
V5 = 5
PROJECT_DOMAIN = 3
PROJECT_FIRST = 76
PROJECT_CHUNKS = 400
V5_CHUNKS = PROJECT_FIRST + PROJECT_CHUNKS
V5_OBJECTS = ALL_OBJECTS + PER_DOMAIN
PROJECT_CLOCK = SYSTEM_CLOCK_END  # header: u64 clock of domain 3
PROJECT_CLOCK_END = PROJECT_CLOCK + 8
PROJECT_EXTENSION_START = DATA_START + V5_CHUNKS * CHUNK_SECTORS
VOLUME_SECTORS_V5 = PROJECT_EXTENSION_START + 2 * EXTENSION_SECTORS
IMAGE_SECTORS_V5 = 4096


def image_sectors(scope: int) -> int:
    return IMAGE_SECTORS_V5 if scope == VOLUME_SECTORS_V5 else IMAGE_SECTORS


def geometry(fmt: int) -> tuple[int, int]:
    """Objects and chunks that the header of a `fmt` table names."""
    return {V4: (ALL_OBJECTS, ALL_CHUNKS), V5: (V5_OBJECTS, V5_CHUNKS)}.get(fmt, (OBJECTS, CHUNKS))


def copy_sectors(fmt: int) -> int:
    return TABLE_SECTORS + {V4: 1, V5: 2}.get(fmt, 0) * EXTENSION_SECTORS


def address(slot: int, index: int) -> int:
    """Volume sector of logical sector `index` of the copy in `slot`."""
    if index < TABLE_SECTORS:
        return slot * TABLE_SECTORS + index
    extra = index - TABLE_SECTORS
    if extra < EXTENSION_SECTORS:
        return EXTENSION_START + slot * EXTENSION_SECTORS + extra
    return PROJECT_EXTENSION_START + slot * EXTENSION_SECTORS + extra - EXTENSION_SECTORS


def pool(domain: int) -> range:
    return {SYSTEM_DOMAIN: range(CHUNKS, ALL_CHUNKS),
            PROJECT_DOMAIN: range(PROJECT_FIRST, V5_CHUNKS)}.get(domain, range(CHUNKS))


def quota(domain: int) -> int:
    return {SYSTEM_DOMAIN: SYSTEM_CHUNKS, PROJECT_DOMAIN: PROJECT_CHUNKS}.get(domain, QUOTA)


def fnv(data: bytes, value: int = FNV_OFFSET) -> int:
    for byte in data:
        value = ((value ^ byte) * FNV_PRIME) & MASK
    return value


def canary(index: int) -> bytes:
    seed = hashlib.sha256(b"NOS-M6E-CANARY:" + index.to_bytes(4, "little")).digest()
    return (seed * (SECTOR // len(seed)))[:SECTOR]


def outside(index: int) -> bytes:
    """Expected content of a device sector outside the volume scope.

    Sectors 0 to FIRST - 1 are the device head that the volume service
    classifies before it may claim a device (#1209): on a fresh disposable
    disk they are zero, as on a new disk, so the head reads as blank. Every
    later outside sector holds its canary. A non-zero write to the head and
    any write to a canary sector are detected; an all-zero write to the head
    is indistinguishable from the blank head.
    """
    return bytes(SECTOR) if index < FIRST else canary(index)


def fixture_byte(obj: int, revision: int, offset: int) -> int:
    return (obj * 31 + revision * 7 + offset * 13 + offset // 251) & 0xFF


def fixture(obj: int, revision: int, length: int) -> bytes:
    # Advancing 4 * 251 offsets adds 13 * 1004 + 4 = 51 * 256 before the byte mask.
    period = 4 * 251
    block = bytes(fixture_byte(obj, revision, i) for i in range(min(length, period)))
    if length <= period:
        return block
    copies, tail = divmod(length, period)
    return block * copies + block[:tail]


def valid_name(name: bytes) -> bool:
    if not 0 < len(name) <= NAME:
        return False
    try:
        text = name.decode("utf-8")
    except UnicodeDecodeError:
        return False
    if text in (".", ".."):
        return False
    for ch in text:
        code = ord(ch)
        if code < 0x20 or 0x7F <= code < 0xA0 or ch in "/\\":
            return False
        if 0x202A <= code <= 0x202E or 0x2066 <= code <= 0x2069:
            return False
    return True


def format_marker() -> bytes:
    sector = bytearray(SECTOR)
    sector[:8] = FORMAT_MARKER_MAGIC
    struct.pack_into("<HHIII", sector, 8, FORMAT_MARKER_VERSION, 2, DATA_START, VOLUME_SECTORS, CHUNKS)
    struct.pack_into("<Q", sector, 504, fnv(sector[:504]))
    return bytes(sector)


def is_format_marker(sector: bytes) -> bool:
    return (len(sector) == SECTOR and sector[:8] == FORMAT_MARKER_MAGIC
            and struct.unpack_from("<HHIII", sector, 8)
            == (FORMAT_MARKER_VERSION, 2, DATA_START, VOLUME_SECTORS, CHUNKS)
            and not any(sector[24:504])
            and struct.unpack_from("<Q", sector, 504)[0] == fnv(sector[:504]))


def sector_sum(slot: int, index: int, sector: bytes) -> int:
    return fnv(sector[:504], fnv(bytes([slot, index])))


def classify(slot: int, index: int, sector: bytes):
    """(kind, generation, attempt digest) of one table sector."""
    if sector == bytes(SECTOR):
        return ("zero", 0, 0)
    generation, attempt = struct.unpack_from("<QQ", sector, TRAILER)
    if generation == 0 or struct.unpack_from("<Q", sector, 504)[0] != sector_sum(slot, index, sector):
        return ("invalid", 0, 0)
    return ("valid", generation, attempt)


def attempt_digest(sectors) -> int:
    """Digest over the payloads of every sector of one copy (one attempt)."""
    digest = FNV_OFFSET
    for sector in sectors:
        digest = fnv(sector[:TRAILER], digest)
    return digest


def empty_version():
    return {"revision": 0, "length": 0, "name": b"", "content_sum": 0, "chunks": [], "sums": []}


def decode_version(raw: bytes):
    revision, length, count, name_length = struct.unpack_from("<QIHB", raw, 0)
    content_sum = struct.unpack_from("<Q", raw, 16)[0]
    name = raw[24:56]
    chunks = list(struct.unpack_from("<16H", raw, 56))
    sums = list(struct.unpack_from("<16Q", raw, 88))
    if raw[15] or count > MAX_CHUNKS or name_length > NAME or any(name[name_length:]):
        raise ValueError("version header")
    if any(c != NO_CHUNK for c in chunks[count:]) or any(sums[count:]) or any(c >= V5_CHUNKS for c in chunks[:count]):
        raise ValueError("version chunks")
    version = {"revision": revision, "length": length, "name": name[:name_length],
               "content_sum": content_sum, "chunks": chunks[:count], "sums": sums[:count]}
    if revision == 0:
        if version != empty_version():
            raise ValueError("empty version not canonical")
    elif not valid_name(version["name"]) or length > MAX_LENGTH or count != -(-length // CHUNK):
        raise ValueError("version shape")
    return version


def excess(installed: int) -> int:
    """Rule R: an INSTALL of n versions may exceed the clock by n - 1."""
    return max(installed - 1, 0)


def decode_provenance(head: bytes, history: bytes):
    """v3 fields of one object: (installed, object origins, version origins)."""
    if any(head[INSTALLED + 1:OBJECT_ORIGINS]) or any(head[OBJECT_ORIGINS_END:TRAILER]) \
            or any(history[HISTORY_ORIGINS_END:TRAILER]):
        raise ValueError("v3 reserved bytes")
    installed = head[INSTALLED]
    origin = struct.unpack_from("<3Q", head, OBJECT_ORIGINS)
    versions = [struct.unpack_from("<Q", head, OBJECT_ORIGINS + 24)[0]] + \
        list(struct.unpack_from(f"<{HISTORY}Q", history, HISTORY_ORIGINS))
    return installed, origin, versions


def decode_object(head: bytes, history: bytes, generation: int, v3: bool = False):
    revision, request_id, created, modified, tags, kind, present, collection, depth = \
        struct.unpack_from("<QQQQIHBBB", head, 0)
    if v3:
        installed, origin, origins = decode_provenance(head, history)
    elif any(head[HEAD + VERSION_BYTES:TRAILER]) or any(history[HISTORY * VERSION_BYTES:TRAILER]):
        raise ValueError("object head padding")
    else:
        installed, origin, origins = 0, (0, 0, 0), [0] * (HISTORY + 1)
    if present not in (0, 1) or any(head[41:HEAD]):
        raise ValueError("object head padding")
    if depth > HISTORY or collection > COLLECTIONS or revision > generation + excess(installed) or modified > generation \
            or created > modified:
        raise ValueError("object head range")
    current = decode_version(head[HEAD:HEAD + VERSION_BYTES])
    versions = [decode_version(history[i * VERSION_BYTES:(i + 1) * VERSION_BYTES]) for i in range(HISTORY)]
    entry = {"revision": revision, "request_id": request_id, "created": created, "modified": modified,
             "tags": tags, "kind": kind, "present": bool(present), "collection": collection,
             "current": current, "history": versions[:depth]}
    if v3:
        check_provenance(entry, installed, origin, origins, current, versions)
        entry.update(installed=installed, origin=origin, origins=origins)
    if revision == 0:
        if request_id or created or modified or tags or kind or present or collection or depth \
                or current != empty_version() or any(v != empty_version() for v in versions):
            raise ValueError("untouched object not empty")
        return entry
    if not request_id or not created or not modified:
        raise ValueError("object identity")
    if present:
        if not current["revision"] or current["revision"] > revision:
            raise ValueError("current version")
        newer = current["revision"]
    else:
        if current != empty_version() or collection or tags or kind:
            raise ValueError("deleted object keeps metadata")
        if revision == MASK:  # table.rs checked_add: u64 revision + 1 fails closed
            raise ValueError("deleted object revision overflows")
        newer = revision + 1
    for index, version in enumerate(versions):
        if index < depth:
            if not version["revision"] or version["revision"] >= newer:
                raise ValueError("history order")
            newer = version["revision"]
        elif version != empty_version():
            raise ValueError("unused history slot")
    positions = {}
    for version in retained(entry):
        for position, chunk in enumerate(version["chunks"]):
            key = (position, version["sums"][position])
            if positions.setdefault(chunk, key) != key:
                raise ValueError("versions share a chunk inconsistently")
    return entry


def check_provenance(entry, installed, origin, origins, current, versions):
    """S09-L2-PROVENANCE 2.1 invariants 2-4 for one decoded v3 object."""
    if installed > HISTORY + 1:
        raise ValueError("installed above HISTORY + 1")
    if installed == 0 and (any(origin) or any(origins)):
        raise ValueError("origins without an install")
    if installed and entry["revision"] < installed:
        raise ValueError("revision below installed")
    origin_revision, origin_created, origin_modified = origin
    if (origin_revision == 0) != (origin_created == 0):
        raise ValueError("object origin revision and stamp disagree")
    if origin_revision and (origin_created > origin_modified or not installed):
        raise ValueError("object origin stamps")
    if not origin_revision and origin_modified:
        raise ValueError("origin modified without origin revision")
    for version, version_origin in zip([current] + versions, origins):
        if version_origin and version == empty_version():
            raise ValueError("origin on an empty version")
    nonzero = [o for o in origins if o]
    if len(set(nonzero)) != len(nonzero):
        raise ValueError("version origins repeat")
    if origin_revision and any(o > origin_revision for o in nonzero):
        raise ValueError("version origin above the object origin")


def retained(entry):
    return ([entry["current"]] if entry["present"] else []) + entry["history"]


def unique_chunks(entry) -> set:
    return {chunk for version in retained(entry) for chunk in version["chunks"]}


def decode_collection(raw: bytes, generation: int):
    revision, request_id, name_length, present = struct.unpack_from("<QQBB", raw, 0)
    name = raw[24:56]
    if any(raw[18:24]) or revision > generation or (revision == 0) != (request_id == 0) \
            or name_length > NAME or any(name[name_length:]) or present not in (0, 1):
        raise ValueError("collection")
    if present and (not revision or not valid_name(name[:name_length])):
        raise ValueError("collection name")
    if not present and name_length:
        raise ValueError("deleted collection keeps a name")
    return {"revision": revision, "request_id": request_id, "present": bool(present),
            "name": name[:name_length]}


def decode_table(slot: int, sectors: list[bytes], allow_v3: bool = False, allow_v4: bool = False,
                 allow_v5: bool = False, *, paged: bool = False):
    """Decode one copy. A v4 or v5 copy is its base sectors followed by its
    extensions (logical indices TABLE_SECTORS.., see `address`). Each allowed
    format implies the older ones: an older copy may precede an upgrade."""
    newest = V5 if allow_v5 else V4 if allow_v4 else 3 if allow_v3 else 2
    states = [classify(slot, i, s) for i, s in enumerate(sectors)]
    seals = {(g, a) for kind, g, a in states if kind == "valid"}
    if any(kind != "valid" for kind, _, _ in states) or len(seals) != 1:
        raise ValueError("table sectors not uniform")
    generation, attempt = seals.pop()
    if attempt_digest(sectors) != attempt:
        raise ValueError("table sectors from different write attempts")
    header = sectors[0]
    fields = struct.unpack_from("<8sHHHHQQHHBB", header, 0)
    clocks = list(struct.unpack_from(f"<{DOMAINS}Q", header, CLOCKS))
    fmt = fields[1]
    # v7 keeps the v5 fixed domains. Personal entries are in separate pages
    # and are checked by the partition reader after choosing the current root.
    if paged:
        if fmt != 7:
            raise ValueError("expected a v7 partition")
        layout, magic, origins_end = V5, b"BRYNVOL7", PROJECT_CLOCK_END + 36
    else:
        if not 2 <= fmt <= newest:
            raise ValueError("table header")
        layout, magic = fmt, MAGIC
        origins_end = {3: HEADER_ORIGINS_END, V4: SYSTEM_CLOCK_END, V5: PROJECT_CLOCK_END}.get(fmt, CLOCKS + 8 * DOMAINS)
    v3 = layout >= 3
    if (generation % 2 != slot or fields[0] != magic
            or fields[2:5] != geometry(layout) + (CHUNK_SECTORS,)
            or fields[5] != generation or fields[6] == 0 or fields[7:11] != (MAX_CHUNKS, QUOTA, HISTORY, COLLECTIONS)
            or any(header[38:CLOCKS]) or any(header[origins_end:TRAILER])):
        raise ValueError("table header")
    if len(sectors) != copy_sectors(layout):
        raise ValueError("table copy length does not match its format")
    clocks += struct.unpack_from(f"<{geometry(layout)[0] // PER_DOMAIN - DOMAINS}Q", header, SYSTEM_CLOCK)
    collection_origins = list(struct.unpack_from(f"<{DOMAINS * COLLECTIONS}Q", header, HEADER_ORIGINS)) \
        if v3 else [0] * (DOMAINS * COLLECTIONS)
    # One commit advances exactly one domain clock; object and collection
    # revisions and stamps never exceed their own domain's clock.
    if sum(clocks) != generation:
        raise ValueError("domain clocks do not add up to the generation")
    if any(sectors[1][DOMAINS * COLLECTIONS * COLLECTION_BYTES:TRAILER]):
        raise ValueError("collection sector padding")
    collections = [decode_collection(sectors[1][i * COLLECTION_BYTES:(i + 1) * COLLECTION_BYTES], generation)
                   for i in range(DOMAINS * COLLECTIONS)]
    for collection, origin in zip(collections, collection_origins):
        if origin and not (collection["revision"] and collection["present"]):
            raise ValueError("collection origin on an absent collection")
        if v3:
            collection["origin"] = origin
    entries = [empty_entry() if paged and o < PER_DOMAIN else
               decode_object(sectors[2 + 2 * o], sectors[3 + 2 * o], generation, v3)
               for o in range(geometry(layout)[0])]
    if any(e["revision"] > clocks[o // PER_DOMAIN] + excess(e.get("installed", 0))
           or e["modified"] > clocks[o // PER_DOMAIN]
           for o, e in enumerate(entries)) or \
            any(c["revision"] > clocks[i // COLLECTIONS] for i, c in enumerate(collections)):
        raise ValueError("revision or stamp beyond its domain clock")
    owner = {}
    for obj, entry in enumerate(entries):
        if entry["collection"] and obj // PER_DOMAIN >= DOMAINS:
            raise ValueError(f"domain {obj // PER_DOMAIN} has no collections")
        if any(c not in pool(obj // PER_DOMAIN) for c in unique_chunks(entry)):
            raise ValueError("chunk outside its domain's pool")
        if entry["collection"] and not collections[(obj // PER_DOMAIN) * COLLECTIONS + entry["collection"] - 1]["present"]:
            raise ValueError("object in a missing collection")
        for chunk in unique_chunks(entry):
            if owner.setdefault(chunk, obj) != obj:
                raise ValueError("chunk aliasing between objects")
    for domain in range(len(clocks)):
        if sum(len(unique_chunks(e)) for e in entries[domain * PER_DOMAIN:(domain + 1) * PER_DOMAIN]) > quota(domain):
            raise ValueError("quota exceeded on disk")
    reflected = any(e["revision"] and e["request_id"] == fields[6] for e in entries) or \
        any(c["revision"] and c["request_id"] == fields[6] for c in collections)
    if not reflected and not paged:
        raise ValueError("commit request not reflected")
    return {"generation": generation, "request_id": fields[6], "clocks": clocks, "entries": entries,
            "collections": collections, "format": fmt}


def compatible(states, g: int, uniform_invalid: bool) -> bool:
    if uniform_invalid:
        return False
    for kind, found, _ in states:
        if kind == "zero" and g != 1:
            return False
        if kind == "valid" and not (found + 1 == g or found == g + 1):
            return False
    return True


def empty_table():
    entries = [empty_entry() for _ in range(OBJECTS)]
    collections = [{"revision": 0, "request_id": 0, "present": False, "name": b""}
                   for _ in range(DOMAINS * COLLECTIONS)]
    return {"generation": 0, "request_id": 0, "clocks": [0] * DOMAINS, "entries": entries,
            "collections": collections, "format": 2}


def slot_states(volume: bytes, slot: int):
    sectors = [volume[(slot * TABLE_SECTORS + i) * SECTOR:(slot * TABLE_SECTORS + i + 1) * SECTOR]
               for i in range(TABLE_SECTORS)]
    return sectors, [classify(slot, i, s) for i, s in enumerate(sectors)]


def extension(volume: bytes, slot: int, sectors, states):
    """SlotScan::scan: a v4 or v5 copy is one write attempt over its base and its
    extensions. An extension sector of another (or no) attempt makes the copy
    torn, like a torn base sector: the header state becomes invalid, so the
    copy is never uniform and never decoded. Returns (sectors, states)."""
    fmt = struct.unpack_from("<H", sectors[0], 8)[0]
    if fmt not in (V4, V5) or states[0][0] != "valid" or any(s != states[0] for s in states):
        return sectors, states
    if len(volume) < (VOLUME_SECTORS_V5 if fmt == V5 else VOLUME_SECTORS_V4) * SECTOR:
        raise ValueError(f"v{fmt} table extension outside the volume scope")
    extra = [volume[address(slot, i) * SECTOR:(address(slot, i) + 1) * SECTOR]
             for i in range(TABLE_SECTORS, copy_sectors(fmt))]
    if any(classify(slot, TABLE_SECTORS + i, s) != states[0] for i, s in enumerate(extra)):
        return sectors, [("invalid", 0, 0)] + states[1:]
    return sectors + extra, states


def choose(volume: bytes, allow_v3: bool = False, allow_v4: bool = False, allow_v5: bool = False):
    scans = []
    for slot in range(2):
        sectors, states = slot_states(volume, slot)
        if allow_v4 or allow_v5:
            sectors, states = extension(volume, slot, sectors, states)
        try:
            table = decode_table(slot, sectors, allow_v3, allow_v4, allow_v5)
        except ValueError:
            table = None
        uniform = states[0][0] == "valid" and all(s == states[0] for s in states)
        marker_only = is_format_marker(sectors[0]) and all(kind == "zero" for kind, _, _ in states[1:])
        scans.append({"states": states, "table": table, "uniform_invalid": uniform and table is None,
                      "marker_only": marker_only})
    a, b = scans
    if a["table"] and b["table"]:
        newer, older = sorted((a["table"], b["table"]), key=lambda t: -t["generation"])
        if newer["generation"] != older["generation"] + 1:
            raise ValueError("two tables with unrelated generations")
        if newer["format"] < older["format"]:
            raise ValueError("table format downgraded")
        return newer
    for mine, other in ((a, b), (b, a)):
        if mine["table"] and not other["table"]:
            if not compatible(other["states"], mine["table"]["generation"], other["uniform_invalid"]):
                raise ValueError("other table copy unexplained")
            return mine["table"]
    first_attempt = not b["uniform_invalid"] and all(
        kind in ("zero", "invalid") or (kind == "valid" and g == 1) for kind, g, _ in b["states"])
    marker_only = a["marker_only"]
    if (all(kind == "zero" for kind, _, _ in a["states"]) or marker_only) and first_attempt:
        # Rust recover_with_state_scoped checks the tables and DATA_START up to
        # the kernel grant: 676 sectors exactly when v4 is allowed (#1198),
        # 3908 when v5 is.
        scope = VOLUME_SECTORS_V5 if allow_v5 else VOLUME_SECTORS_V4 if allow_v4 else VOLUME_SECTORS
        if marker_only or not any(volume[:scope * SECTOR]):
            return empty_table()
        raise ValueError("nonzero data in an unmarked volume")
    raise ValueError("no recoverable table")


def content(volume: bytes, version) -> bytes:
    data = bytearray()
    for index, chunk in enumerate(version["chunks"]):
        used = min(CHUNK, version["length"] - index * CHUNK)
        start = (DATA_START + chunk * CHUNK_SECTORS) * SECTOR
        raw = volume[start:start + -(-used // SECTOR) * SECTOR]
        if fnv(raw[:used]) != version["sums"][index] or any(raw[used:]):
            raise ValueError("chunk checksum or padding mismatch")
        data += raw[:used]
    if fnv(bytes(data)) != version["content_sum"]:
        raise ValueError("content checksum mismatch")
    return bytes(data)


def domain_digest(table, domain: int) -> int:
    """Same digest the guest app reports (objects, then collection masks)."""
    digest = FNV_OFFSET
    entries = table["entries"][domain * PER_DOMAIN:(domain + 1) * PER_DOMAIN]
    for index, e in enumerate(entries):
        if e["present"]:
            current = e["current"]
            digest = fnv(bytes([index, 1]), digest)
            digest = fnv(struct.pack("<QQQ", e["revision"], current["length"], current["content_sum"]), digest)
            digest = fnv(current["name"], digest)
            digest = fnv(bytes([e["collection"], len(e["history"])]), digest)
            digest = fnv(struct.pack("<IH", e["tags"], e["kind"]), digest)
        else:
            digest = fnv(bytes([index, 0]), digest)
            digest = fnv(struct.pack("<Q", e["revision"]), digest)
    for collection in range(1, COLLECTIONS + 1):
        mask = sum(1 << i for i, e in enumerate(entries) if e["present"] and e["collection"] == collection)
        digest = fnv(bytes([0xC0 | collection, mask]), digest)
    return digest


def decode_contents(volume: bytes, table: dict, opaque) -> list[dict]:
    objects = []
    for obj, entry in enumerate(table["entries"]):
        versions = []
        for version in retained(entry):
            data = content(volume, version)
            # Content is written at the object revision that created this
            # version, never later; an empty document matches its own revision.
            written = None if table["format"] == 7 else next((r for r in range(version["revision"], 0, -1)
                            if data == fixture(obj, r, version["length"])), None)
            if written is None and obj not in opaque:
                raise ValueError(f"object {obj} version {version['revision']} is not a written fixture")
            decoded = {"revision": version["revision"], "length": version["length"],
                       "name": version["name"].decode("utf-8"), "content_revision": written,
                       "chunks": version["chunks"]}
            if obj in opaque:
                decoded["content_hex"] = data.hex()
            versions.append(decoded)
        objects.append({"object": obj, "revision": entry["revision"], "present": entry["present"],
                        "collection": entry["collection"], "tags": entry["tags"], "kind": entry["kind"],
                        "created": entry["created"], "modified": entry["modified"],
                        "request_id": entry["request_id"], "versions": versions})
    return objects


def analyse(image: bytes, opaque=frozenset(), scope: int = VOLUME_SECTORS):
    """Decode the volume; every object version must be a written app fixture,
    except the objects listed in `opaque` (encrypted B02 records/snapshots),
    whose exact bytes are returned as `content_hex` for the caller's checks.

    `scope` is the kernel's `sector_count` grant of the run, never derived
    from the image: the format bytes are written by the guest whose
    confinement the canaries check. The default 580 keeps the frozen v2
    reader and canaries from FIRST + 580. Only a caller whose kernel grants
    VOLUME_SECTORS_V4 (676) passes it; it reads v2, v3 and v4 tables. With
    VOLUME_SECTORS_V5 (3908) v5 tables are read too, on a 2 MiB image."""
    if scope not in (VOLUME_SECTORS, VOLUME_SECTORS_V4, VOLUME_SECTORS_V5):
        raise ValueError("unsupported volume scope")
    if len(image) != image_sectors(scope) * SECTOR:
        raise ValueError("image size changed")
    changed = [i for i in range(image_sectors(scope))
               if not FIRST <= i < FIRST + scope and image[i * SECTOR:(i + 1) * SECTOR] != outside(i)]
    if changed:
        raise ValueError(f"sectors outside the granted scope changed: {changed[:8]}")
    volume = image[FIRST * SECTOR:(FIRST + scope) * SECTOR]
    table = choose(volume, allow_v4=scope != VOLUME_SECTORS, allow_v5=scope == VOLUME_SECTORS_V5)
    objects = decode_contents(volume, table, opaque)
    used = sum(len(unique_chunks(e)) for e in table["entries"])
    collections = [{"index": i % COLLECTIONS + 1, "domain": i // COLLECTIONS, "present": c["present"],
                    "revision": c["revision"], "name": c["name"].decode("utf-8")}
                   for i, c in enumerate(table["collections"])]
    # Generation per table sector of both copies (0 = zero, -1 = invalid),
    # so a runner can tell a torn table write from an untouched copy.
    scans = [slot_states(volume, slot) for slot in range(2)]
    if scope != VOLUME_SECTORS:  # a torn extension shows on the header
        scans = [extension(volume, slot, *scan) for slot, scan in enumerate(scans)]
    slots = [[g if kind == "valid" else (0 if kind == "zero" else -1)
              for kind, g, _ in states] for _, states in scans]
    slot_markers = [is_format_marker(sectors[0]) for sectors, _ in scans]
    return {"generation": table["generation"], "clocks": table["clocks"], "objects": objects,
            "collections": collections, "chunks_used": used, "slots": slots,
            "slot_markers": slot_markers,
            "digests": [domain_digest(table, d) for d in range(DOMAINS)]}


def encode_version(version) -> bytes:
    raw = bytearray(VERSION_BYTES)
    struct.pack_into("<QIHB", raw, 0, version["revision"], version["length"], len(version["chunks"]),
                     len(version["name"]))
    struct.pack_into("<Q", raw, 16, version["content_sum"])
    raw[24:24 + len(version["name"])] = version["name"]
    chunks = list(version["chunks"]) + [NO_CHUNK] * (MAX_CHUNKS - len(version["chunks"]))
    sums = list(version["sums"]) + [0] * (MAX_CHUNKS - len(version["sums"]))
    struct.pack_into("<16H", raw, 56, *chunks)
    struct.pack_into("<16Q", raw, 88, *sums)
    return bytes(raw)


def empty_entry():
    return {"revision": 0, "request_id": 0, "created": 0, "modified": 0, "tags": 0, "kind": 0,
            "present": False, "collection": 0, "current": empty_version(), "history": []}


def encode_table(generation: int, request_id: int, entries, collections=None, clocks=None,
                 fmt: int = 2) -> list[bytes]:
    """Test/fixture encoder (independent of the Rust encoder). Without explicit
    `clocks`, every commit is attributed to domain 0. With `fmt=3`, the
    optional provenance keys (`installed`, `origin`, `origins` per entry,
    `origin` per collection) are written in the v3 fields. `fmt=4` also
    takes 24 entries and three clocks and returns the 50 logical sectors of
    the copy (base, then extension; place them with `address`). `fmt=5` takes
    32 entries and four clocks and returns 66."""
    clocks = clocks or [generation] + [0] * (DOMAINS - 1)
    collections = collections or [{"revision": 0, "request_id": 0, "present": False, "name": b""}
                                  for _ in range(DOMAINS * COLLECTIONS)]
    slot = generation % 2
    header = bytearray(SECTOR)
    struct.pack_into("<8sHHHHQQHHBB", header, 0, MAGIC, fmt, *geometry(fmt), CHUNK_SECTORS,
                     generation, request_id, MAX_CHUNKS, QUOTA, HISTORY, COLLECTIONS)
    struct.pack_into(f"<{DOMAINS}Q", header, CLOCKS, *clocks[:DOMAINS])
    if fmt >= V4:
        struct.pack_into(f"<{fmt - 3}Q", header, SYSTEM_CLOCK, *clocks[SYSTEM_DOMAIN:])
    if fmt >= 3:
        struct.pack_into(f"<{DOMAINS * COLLECTIONS}Q", header, HEADER_ORIGINS,
                         *[c.get("origin", 0) for c in collections])
    sectors = [header]
    sector = bytearray(SECTOR)
    for index, c in enumerate(collections):
        struct.pack_into("<QQBB", sector, index * COLLECTION_BYTES, c["revision"], c["request_id"],
                         len(c["name"]), int(c["present"]))
        sector[index * COLLECTION_BYTES + 24:index * COLLECTION_BYTES + 24 + len(c["name"])] = c["name"]
    sectors.append(sector)
    for e in entries:
        head = bytearray(SECTOR)
        struct.pack_into("<QQQQIHBBB", head, 0, e["revision"], e["request_id"], e["created"], e["modified"],
                         e["tags"], e["kind"], int(e["present"]), e["collection"], len(e["history"]))
        head[HEAD:HEAD + VERSION_BYTES] = encode_version(e["current"])
        history = bytearray(SECTOR)
        for index in range(HISTORY):
            version = e["history"][index] if index < len(e["history"]) else empty_version()
            history[index * VERSION_BYTES:(index + 1) * VERSION_BYTES] = encode_version(version)
        if fmt >= 3:
            origins = list(e.get("origins", [0] * (HISTORY + 1)))
            head[INSTALLED] = e.get("installed", 0)
            struct.pack_into("<4Q", head, OBJECT_ORIGINS, *e.get("origin", (0, 0, 0)), origins[0])
            struct.pack_into(f"<{HISTORY}Q", history, HISTORY_ORIGINS, *origins[1:])
        sectors += [head, history]
    attempt = attempt_digest(sectors)
    for index, sector in enumerate(sectors):
        struct.pack_into("<QQ", sector, TRAILER, generation, attempt)
        struct.pack_into("<Q", sector, 504, sector_sum(slot, index, bytes(sector)))
    return [bytes(s) for s in sectors]


# Kernel features whose window session grants VOLUME_SECTORS_V4: every one that
# enables native-window-session-settings (kernel/Cargo.toml, #1198 part D).
SETTINGS_FEATURES = ("native-window-session-net", "native-window-session-product", "native-window-session-recovery",
                     "test-window-session-recovery", "native-window-session-qsim",
                     "native-window-session-try", "native-window-session-try-keyboard",
                     "test-window-session-net-resolve", "test-window-session-net-link",
                     "test-window-session-net-relink", "test-window-session-net-settings-fault",
                     "test-window-session-net-failure", "test-window-session-net-recovery",
                     "test-window-session-net-second-clock",
                     "test-window-session-documents",
                     "test-window-session-installer",
                     "test-window-session-projects", "test-window-session-projects-end",
                     "test-window-session-projects-files", "test-window-session-projects-files-end",
                     "test-window-session-projects-files-shell", "test-window-session-projects-files-closed",
                     "native-key-gates", "test-window-session-key-gates",
                     "test-window-session-sign-in")


def scope_for(kernel_feature: str) -> int:
    """The kernel's volume `sector_count` grant for a build's kernel feature."""
    return VOLUME_SECTORS_V4 if kernel_feature in SETTINGS_FEATURES else VOLUME_SECTORS


# #1209: signatures in device sectors 0 to 3, outside the volume scope, that
# the volume service must treat as a device in use (volume_core::foreign).
def gpt_header(current_lba: int = 1) -> bytes:
    """A checksummed GPT header for sector 1 (UEFI 2.10, section 5.3.2): 92 bytes,
    CRC32 over the header with its CRC field zero, 128 zero entries at LBA 2."""
    header = bytearray(92)
    header[0:8] = b"EFI PART"
    for at, size, value in ((8, 4, 0x0001_0000), (12, 4, 92), (24, 8, current_lba), (32, 8, IMAGE_SECTORS - 1),
                            (40, 8, 34), (48, 8, IMAGE_SECTORS - 34), (72, 8, 2), (80, 4, 128),
                            (84, 4, 128), (88, 4, zlib.crc32(bytes(128 * 128)))):
        header[at:at + size] = value.to_bytes(size, "little")
    header[56:72] = bytes(range(1, 17))
    header[16:20] = zlib.crc32(header).to_bytes(4, "little")
    return bytes(header)


# #1209 device fixtures: (device sector, offset, bytes). Most sit in the head
# (sectors 0 to 3); the `unclaimed` ones leave the head zero and put data in
# the volume scope's data area, which was never formatted by us.
FOREIGN_SIGNATURES = {
    # A protective MBR (one type 0xEE entry) and a valid GPT header.
    "gpt": ((0, 0x1BE + 4, b"\xee"), (0, 510, b"\x55\xaa"), (1, 0, gpt_header())),
    # Correct CRC, but MyLBA points elsewhere.
    "gpt-misplaced": ((0, 0x1BE + 4, b"\xee"), (0, 510, b"\x55\xaa"), (1, 0, gpt_header(2))),
    # The GPT signature without a valid header.
    "gpt-corrupt": ((0, 510, b"\x55\xaa"), (1, 0, b"EFI PART")),
    "mbr": ((0, 510, b"\x55\xaa"),),
    "ext": ((2, 0x38, b"\x53\xef"),),
    "luks": ((0, 0, b"LUKS\xba\xbe"),),
    "xfs": ((0, 0, b"XFSB"),),
    # LVM2 may place its label in any of sectors 0 to 3 (sector 1 by default);
    # sector 3 is the last one the probe reads.
    "lvm2-s0": ((0, 0, b"LABELONE"),),
    "lvm2": ((1, 0, b"LABELONE"),),
    "lvm2-s2": ((2, 0, b"LABELONE"),),
    "lvm2-s3": ((3, 0, b"LABELONE"),),
    # Non-zero data that no prober recognises.
    "unknown": ((2, 100, b"not a known signature"),),
    # A Btrfs primary superblock magic at 64 KiB (sector 128, offset 0x40).
    "unclaimed-btrfs": ((128, 0x40, b"_BHRfS_M"),),
    # Data in the scope at no known signature location.
    "unclaimed": ((300, 17, b"not ours"),),
    # Inside the table slots: an md v1.2 superblock at 4 KiB and a LUKS2
    # secondary header at 16 or 32 KiB, neither sealed by us.
    "unclaimed-md": ((8, 0, b"\xfc\x4e\x2b\xa9"),),
    "unclaimed-luks": ((32, 0, b"SKUL\xba\xbe"),),
    "unclaimed-luks-32k": ((64, 0, b"SKUL\xba\xbe"),),
    # A zero image whose head read fails: the runner injects EIO on sector 0.
    "unreadable": (),
}
# Fixtures served through QEMU blkdebug with a read error on this device sector.
READ_ERROR_SECTORS = {"unreadable": 0}

BLANK_HEAD = 2
# The head word the volume service reports for each fixture (`foreign::Content::code`):
# state in bits 0..8 (1 foreign, 2 blank, 3 unknown, 4 corrupt, 5 unreadable), format kind in bits 8..16.
HEAD_CODES = {"gpt": 1 | 1 << 8, "gpt-corrupt": 4 | 1 << 8, "gpt-misplaced": 4 | 1 << 8,
              "mbr": 1 | 2 << 8, "ext": 1 | 3 << 8,
              "luks": 1 | 4 << 8, "xfs": 1 | 5 << 8, "lvm2-s0": 1 | 6 << 8, "lvm2": 1 | 6 << 8,
              "lvm2-s2": 1 | 6 << 8, "lvm2-s3": 1 | 6 << 8,
              "unknown": 3, "unclaimed-btrfs": BLANK_HEAD, "unclaimed": BLANK_HEAD,
              "unclaimed-md": BLANK_HEAD, "unclaimed-luks": BLANK_HEAD, "unclaimed-luks-32k": BLANK_HEAD, "unreadable": 5}
# The scope word (`foreign::scope`) for fixtures whose head is blank.
SCOPE_CODES = {"unclaimed-btrfs": 1 | 7 << 8, "unclaimed": 3,
               "unclaimed-md": 1 | 15 << 8, "unclaimed-luks": 4 | 4 << 8,
               "unclaimed-luks-32k": 4 | 4 << 8}


def empty_image_bytes(scope: int = VOLUME_SECTORS) -> bytes:
    """Canonical disposable image: zero head and volume, canaries elsewhere."""
    return b"".join(
        bytes(SECTOR) if FIRST <= index < FIRST + scope else outside(index)
        for index in range(image_sectors(scope))
    )


# `seeded-read`: domain 0 content for a read-only mount (A03-T2c). Object,
# name and length; content is `fixture(obj, 1, length)`, domain 1 stays empty.
SEED_READ = ((0, b"seed-a.txt", CHUNK + 100), (1, b"seed-b.txt", 300))


def seed_read(image: bytearray) -> None:
    """Generation-1 table in slot 1 (slot 0 zero, as `corrupt`) listing the
    SEED_READ objects at revision 1, with their chunks written in order."""
    entries = [empty_entry() for _ in range(OBJECTS)]
    chunk = 0
    for obj, name, length in SEED_READ:
        data = fixture(obj, 1, length)
        chunks, sums = [], []
        for start in range(0, length, CHUNK):
            part = data[start:start + CHUNK]
            at = (FIRST + DATA_START + chunk * CHUNK_SECTORS) * SECTOR
            image[at:at + len(part)] = part
            chunks.append(chunk)
            sums.append(fnv(part))
            chunk += 1
        current = dict(empty_version(), revision=1, length=length, name=name,
                       content_sum=fnv(data), chunks=chunks, sums=sums)
        entries[obj] = dict(empty_entry(), revision=1, request_id=1, created=1, modified=1,
                            present=True, current=current)
    for index, sector in enumerate(encode_table(1, 1, entries)):
        start = (FIRST + TABLE_SECTORS + index) * SECTOR
        image[start:start + SECTOR] = sector


def create_image(path: Path, variant: str = "empty", scope: int = VOLUME_SECTORS) -> dict:
    """Create a fresh image (1 MiB, 2 MiB for the v5 scope): canaries outside the scope, zero volume.

    `corrupt` writes a fully sealed generation-1 table whose current version
    has a non-canonical name, which recovery must refuse before READY.
    `foreign` leaves the table area zero and places a Btrfs-like magic at the
    standard 64 KiB superblock offset; the fixture is not a valid Btrfs image.
    """
    if path.exists():
        raise FileExistsError(path)
    image = bytearray(empty_image_bytes(scope))
    if variant == "corrupt":
        entries = [empty_entry() for _ in range(OBJECTS)]
        current = dict(empty_version(), revision=1, name=b"bad/name", content_sum=FNV_OFFSET)
        entries[0] = dict(empty_entry(), revision=1, request_id=5, created=1, modified=1, present=True,
                          current=current)
        for index, sector in enumerate(encode_table(1, 5, entries)):
            start = (FIRST + TABLE_SECTORS + index) * SECTOR
            image[start:start + SECTOR] = sector
    elif variant == "foreign":
        start = FIRST * SECTOR + 64 * 1024 + 0x40
        image[start:start + 8] = b"_BHRfS_M"
    elif variant in FOREIGN_SIGNATURES:
        # #1209: a device already in use; the zero scope must stay unformatted.
        for sector, offset, magic in FOREIGN_SIGNATURES[variant]:
            image[sector * SECTOR + offset:sector * SECTOR + offset + len(magic)] = magic
    elif variant == "seeded-read":
        seed_read(image)
    elif variant != "empty":
        raise ValueError("unknown volume variant")
    path.write_bytes(bytes(image))
    info = {"identity": uuid.uuid4().hex, "variant": variant, "sha256": hashlib.sha256(image).hexdigest()}
    path.with_suffix(".json").write_text(json.dumps(info, indent=2) + "\n", encoding="utf-8")
    return info


if __name__ == "__main__":
    import argparse
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    args = parser.parse_args()
    print(json.dumps(analyse(args.image.read_bytes()), indent=2))
