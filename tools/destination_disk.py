#!/usr/bin/env python3
"""Independent host oracle for the S09 destination layout (spec 2.6, R3).

A separate Python reading of docs/implementation/S09-DESTINATION-SERVICE.md
sections 2.6 and 2.7: catalog copy validation, the mount rule (mounted,
blank candidate, corrupt, failed mount) and the sealed entry extents. It
shares no code with services/destination and treats every image byte as
untrusted data: reads are bounded by the layout, counts are checked before
use and nothing in an image is executed or imported.

The functions under "Test-only encoder" build crafted copies and images for
host tests and disposable QEMU fixtures (N4, N14, N30); they are not a
product format writer.
"""
from __future__ import annotations

import json
from pathlib import Path
import struct
import unicodedata

from volume_disk import fnv

SECTOR = 512
COPY = 2048
COPY_SECTORS = 4
AREA_SECTORS = 16
AREA = AREA_SECTORS * SECTOR
DATA_START = 16
MAGIC = b"NOSDST\x00\x01"
VERSION = 1
MAX_ENTRIES = 16
RECORD = 80
RECORDS_AT = 64
RECORDS_END = RECORDS_AT + MAX_ENTRIES * RECORD
SUM_AT = 2040
ID = 16
LABEL = 32
MIN_ARCHIVE = 80
MAX_ARCHIVE = 525_328
SLOTS = ("A", "B")
# Bidirectional overrides and isolates (spec 2.3): U+202A-U+202E, U+2066-U+2069.
BIDI = frozenset(range(0x202A, 0x202F)) | frozenset(range(0x2066, 0x206A))


class Invalid(ValueError):
    """A catalog copy that breaks the named rule of spec 2.6."""

    def __init__(self, rule: str):
        super().__init__(rule)
        self.rule = rule


def _zero(data: bytes) -> bool:
    return not any(data)


def _sectors_of(length: int) -> int:
    return -(-length // SECTOR)


def valid_label(label: bytes) -> bool:
    """Spec 2.3 label rule, applied at mount under O14 (2.6): valid UTF-8 of
    1-32 bytes, not "." or "..", and no control character (Unicode category
    Cc), "/", "\\", or bidirectional override or isolate."""
    if not 1 <= len(label) <= LABEL:
        return False
    try:
        text = label.decode("utf-8", errors="strict")
    except UnicodeDecodeError:
        return False
    return text not in (".", "..") and not any(
        unicodedata.category(ch) == "Cc" or ch in "/\\" or ord(ch) in BIDI for ch in text)


def decode_record(raw: bytes) -> dict:
    entry, first, length, trailer, sealed = struct.unpack_from("<5Q", raw, 0)
    label_length = raw[40]
    if entry < 1:
        raise Invalid("entry id 0")  # 2.3: entry ID 0 is invalid (revision 3 list)
    if not _zero(raw[41:48]):
        raise Invalid("record padding")
    if label_length == 0:
        raise Invalid("label length")  # 2.3: labels are 1-32 bytes
    if label_length > LABEL or not _zero(raw[48 + label_length:RECORD]):
        raise Invalid("label padding")
    if not valid_label(raw[48:48 + label_length]):
        raise Invalid("label content")  # O14: the CREATE rule of 2.3 also at mount
    if not MIN_ARCHIVE <= length <= MAX_ARCHIVE:
        raise Invalid("entry length")
    if sealed < 2:
        # FORMAT commits sequence 1 with no record, so no record is sealed below 2.
        raise Invalid("sealing sequence")
    return {"id": entry, "first": first, "length": length, "sectors": _sectors_of(length),
            "end": first + _sectors_of(length), "trailer": trailer, "sealed_sequence": sealed,
            "label": raw[48:48 + label_length].hex()}


def decode_copy(raw: bytes, sectors: int) -> dict:
    """Decode one 2048-byte copy for a scope of `sectors`; raise Invalid(rule)."""
    if len(raw) != COPY:
        raise Invalid("copy size")
    if raw[:8] != MAGIC:
        raise Invalid("magic")
    if struct.unpack_from("<H", raw, 8)[0] != VERSION:
        raise Invalid("version")
    if fnv(raw[:SUM_AT]) != struct.unpack_from("<Q", raw, SUM_AT)[0]:
        raise Invalid("checksum")
    count = raw[10]
    if count > MAX_ENTRIES:
        raise Invalid("count")
    if not _zero(raw[11:16]):
        raise Invalid("header padding")
    sequence, next_entry, next_free, formatted = struct.unpack_from("<4Q", raw, 32)
    if sequence == 0:
        raise Invalid("sequence")
    if not _zero(raw[RECORDS_AT + count * RECORD:SUM_AT]):
        raise Invalid("unused records")
    records = [decode_record(raw[RECORDS_AT + i * RECORD:RECORDS_AT + (i + 1) * RECORD])
               for i in range(count)]
    end = DATA_START
    previous = None
    for record in records:
        if record["sealed_sequence"] > sequence:
            raise Invalid("sealing sequence above copy")
        if previous is not None and not (record["id"] > previous["id"]
                                         and record["first"] > previous["first"]):
            raise Invalid("ascending")
        if previous is not None and record["sealed_sequence"] <= previous["sealed_sequence"]:
            raise Invalid("sealing sequence ascending")
        if record["first"] != end:
            raise Invalid("contiguous")
        end = record["end"]
        previous = record
    if next_free != end:
        raise Invalid("next_free")
    if not DATA_START <= next_free <= formatted:
        raise Invalid("next_free bounds")
    if formatted != sectors:
        raise Invalid("formatted count")
    if next_entry < 1:
        raise Invalid("next entry")
    if any(record["id"] >= next_entry for record in records):
        raise Invalid("entry id")
    return {"destination_id": raw[16:32].hex(), "sequence": sequence, "next_entry_id": next_entry,
            "next_free": next_free, "formatted_sectors": formatted, "entries": records}


def check_copy(raw: bytes, sectors: int) -> tuple[dict | None, str | None]:
    try:
        return decode_copy(raw, sectors), None
    except Invalid as error:
        return None, error.rule


def extends(high: dict, low: dict) -> bool:
    """Spec 2.6: the higher-sequence copy extends the lower one."""
    count = len(low["entries"])
    return (high["destination_id"] == low["destination_id"]
            and high["formatted_sectors"] == low["formatted_sectors"]
            and high["entries"][:count] == low["entries"]
            and high["next_free"] >= low["next_free"]
            and high["next_entry_id"] >= low["next_entry_id"])


def mount(area: bytes, sectors: int, unreadable: frozenset | set = frozenset()) -> dict:
    """Apply the mount rule to sectors 0-15 (`area`) of a scope of `sectors`.

    A sector in `unreadable`, or one missing because `area` is short, is a read
    error: the failed-mount state, never an invalid copy and never zero.
    """
    result = {"state": "failed", "slot": None, "catalog": None, "copies": [], "reason": None}
    missing = sorted(s for s in range(AREA_SECTORS) if s in unreadable or (s + 1) * SECTOR > len(area))
    if missing:
        result["reason"] = f"read error in sectors {missing}"
        return result
    raws = [bytes(area[slot * COPY:(slot + 1) * COPY]) for slot in range(2)]
    copies = [check_copy(raw, sectors) for raw in raws]
    result["copies"] = [{"slot": SLOTS[i], "valid": c is not None, "reason": why,
                         "sequence": c["sequence"] if c else None} for i, (c, why) in enumerate(copies)]
    # S09-CATALOG-V2 I1 (owner V2): the destination magic with a version above
    # this one in either slot refuses the mount, whatever its checksum, so a
    # v1 writer never selects its twin and overwrites a future-version copy.
    if any(raw[:len(MAGIC)] == MAGIC and struct.unpack_from("<H", raw, 8)[0] > VERSION for raw in raws):
        return dict(result, state="corrupt", reason="future-version copy")
    valid = [i for i, (c, _) in enumerate(copies) if c is not None]
    if len(valid) == 1:
        chosen = valid[0]
    elif len(valid) == 2:
        a, b = copies[0][0], copies[1][0]
        if raws[0] == raws[1]:
            chosen = 0
        elif a["sequence"] == b["sequence"]:
            return dict(result, state="corrupt", reason="equal sequences, different bytes")
        else:
            chosen = 0 if a["sequence"] > b["sequence"] else 1
            if not extends(copies[chosen][0], copies[1 - chosen][0]):
                return dict(result, state="corrupt", reason="higher copy does not extend the lower")
    elif _zero(area[:AREA]):
        return dict(result, state="blank", reason="no valid copy, sectors 0-15 zero")
    else:
        return dict(result, state="corrupt", reason="no valid copy")
    return dict(result, state="mounted", slot=SLOTS[chosen], catalog=copies[chosen][0])


# Catalog v2 (docs/implementation/S09-CATALOG-V2.md 3.2, 3.3, 4.1, 5.1-5.3).
# A second reading of that text, separate from services/destination. The v1
# `decode_copy` and `mount` above stay the v1 service view (I1 included).

VERSION_2 = 2
META_AT = RECORDS_END  # 1344: 16 metadata entries of 24 bytes (5.1)
META = 24
OWNERS_AT = META_AT + MAX_ENTRIES * META  # 1728: 16 owner IDs of 16 bytes
TAIL_AT = OWNERS_AT + MAX_ENTRIES * ID  # 1984..2040 zero
NO_OWNER = "00" * ID


def decode_copy_v2(raw: bytes, sectors: int) -> dict:
    """Decode one 2048-byte v2 copy (5.1, 5.2) for a scope of `sectors`;
    raise Invalid(rule). Entries carry the v1 record fields plus "time",
    "verified", "source", "deleting" and "owner" (hex)."""
    if len(raw) != COPY:
        raise Invalid("copy size")
    if raw[:8] != MAGIC:
        raise Invalid("magic")
    if struct.unpack_from("<H", raw, 8)[0] != VERSION_2:
        raise Invalid("version")
    if fnv(raw[:SUM_AT]) != struct.unpack_from("<Q", raw, SUM_AT)[0]:
        raise Invalid("checksum")
    count = raw[10]
    if count > MAX_ENTRIES:
        raise Invalid("count")
    if not _zero(raw[11:16]):
        raise Invalid("header padding")
    sequence, next_entry, next_free, formatted = struct.unpack_from("<4Q", raw, 32)
    if sequence == 0:
        raise Invalid("sequence")
    if not _zero(raw[RECORDS_AT + count * RECORD:RECORDS_END]):
        raise Invalid("unused records")
    if not _zero(raw[META_AT + count * META:OWNERS_AT]):
        raise Invalid("unused metadata")
    if not _zero(raw[OWNERS_AT + count * ID:TAIL_AT]):
        raise Invalid("unused owners")
    if not _zero(raw[TAIL_AT:SUM_AT]):
        raise Invalid("tail")
    if formatted != sectors:
        raise Invalid("formatted count")
    records = [decode_record(raw[RECORDS_AT + i * RECORD:RECORDS_AT + (i + 1) * RECORD])
               for i in range(count)]
    previous = None
    for record in records:
        if record["sealed_sequence"] > sequence:
            raise Invalid("sealing sequence above copy")
        if previous is not None and record["id"] <= previous["id"]:
            raise Invalid("ascending")  # 5.2: ascending entry ID only, no first-sector order
        if previous is not None and record["sealed_sequence"] <= previous["sealed_sequence"]:
            raise Invalid("sealing sequence ascending")
        if not (DATA_START <= record["first"] and record["end"] <= formatted):
            raise Invalid("extent bounds")
        previous = record
    by_first = sorted(records, key=lambda r: r["first"])
    if any(low["end"] > high["first"] for low, high in zip(by_first, by_first[1:])):
        raise Invalid("overlap")
    if next_free != max((r["end"] for r in records), default=DATA_START):
        raise Invalid("next_free")
    if not DATA_START <= next_free <= formatted:
        raise Invalid("next_free bounds")
    if next_entry < 1:
        raise Invalid("next entry")
    if any(record["id"] >= next_entry for record in records):
        raise Invalid("entry id")
    for index, record in enumerate(records):
        at = META_AT + index * META
        time, verified = struct.unpack_from("<qQ", raw, at)
        source, state = raw[at + 16], raw[at + 17]
        if time < 0:
            raise Invalid("time")
        if source > 2:
            raise Invalid("source")
        if (source == 0) != (time == 0):
            raise Invalid("time source")  # 4.1: source 0 if and only if time 0
        if state > 1:
            raise Invalid("state")
        if verified != 0 and not record["sealed_sequence"] <= verified <= sequence:
            raise Invalid("verified")
        if not _zero(raw[at + 18:at + META]):
            raise Invalid("metadata padding")
        record.update(time=time, verified=verified, source=source, deleting=state == 1,
                      owner=raw[OWNERS_AT + index * ID:OWNERS_AT + (index + 1) * ID].hex())
    if sum(record["deleting"] for record in records) > 1:
        raise Invalid("deleting count")
    return {"destination_id": raw[16:32].hex(), "sequence": sequence, "next_entry_id": next_entry,
            "next_free": next_free, "formatted_sectors": formatted, "entries": records,
            "version": VERSION_2}


def normalise(catalog: dict) -> dict:
    """3.2: a valid v1 copy seen as v2 (version 2, every metadata entry zero)."""
    return dict(catalog, version=VERSION_2, entries=[
        dict(e, time=0, verified=0, source=0, deleting=False, owner=NO_OWNER) for e in catalog["entries"]])


def check_copy_v2(raw: bytes, sectors: int) -> tuple[dict | None, str | None]:
    """5.3: read a copy as v2, else as v1 (the version field selects which)."""
    try:
        if len(raw) >= 10 and struct.unpack_from("<H", raw, 8)[0] == VERSION_2:
            return decode_copy_v2(raw, sectors), None
        return dict(decode_copy(raw, sectors), version=VERSION), None
    except Invalid as error:
        return None, error.rule


_HEADER = ("destination_id", "next_entry_id", "next_free", "formatted_sectors")


def _header(catalog: dict, *skip: str) -> tuple:
    return tuple(catalog[k] for k in _HEADER if k not in skip)


def _differs_only(low: dict, high: dict, key: str) -> bool:
    return {k: v for k, v in low.items() if k != key} == {k: v for k, v in high.items() if k != key}


def transition(low: dict, high: dict) -> str | None:
    """Name the one 5.3 transition between two v2 copies (high at low's
    sequence + 1, both in v2 form), or None. UPGRADE is the caller's."""
    lo, hi = low["entries"], high["entries"]
    if _header(low) == _header(high) and lo == hi:
        return "SYNC"
    if (len(hi) == len(lo) + 1 and hi[:-1] == lo and _header(low, "next_entry_id", "next_free")
            == _header(high, "next_entry_id", "next_free")):
        new = hi[-1]
        # The new entry takes the catalog counter (S09-DESTINATION-SERVICE 2.3,
        # I7), so it is the largest ID ever issued, not only the largest listed.
        if (new["id"] == low["next_entry_id"] and high["next_entry_id"] == low["next_entry_id"] + 1
                and new["sealed_sequence"] == high["sequence"] and new["verified"] == 0
                and not new["deleting"] and high["next_free"] == max(low["next_free"], new["end"])):
            return "SEAL"
        return None
    if len(hi) == len(lo) and _header(low) == _header(high):
        changed = [i for i, (a, b) in enumerate(zip(lo, hi)) if a != b]
        if len(changed) != 1:
            return None
        a, b = lo[changed[0]], hi[changed[0]]
        if not a["deleting"] and b["deleting"] and _differs_only(a, b, "deleting"):
            return "MARK"
        if not a["deleting"] and b["verified"] == high["sequence"] and _differs_only(a, b, "verified"):
            return "RECORD"
        return None
    if len(hi) == len(lo) - 1 and _header(low, "next_free") == _header(high, "next_free"):
        marked = [i for i, e in enumerate(lo) if e["deleting"]]
        if (len(marked) == 1 and hi == lo[:marked[0]] + lo[marked[0] + 1:]
                and high["next_free"] == max((e["end"] for e in hi), default=DATA_START)):
            return "REMOVE"
    return None


def pair_rule_v2(first: dict, second: dict) -> tuple[int | None, str]:
    """5.3 for two valid copies that differ: index (0/1) of the copy to use,
    or None for Corrupt, with a reason. Both v1: the v1 rule of 2.6."""
    if first["sequence"] == second["sequence"]:
        return None, "equal sequences, different bytes"
    h = 0 if first["sequence"] > second["sequence"] else 1
    high, low = (first, second) if h == 0 else (second, first)
    if high["version"] == VERSION and low["version"] == VERSION:
        return (h, "v1 extends") if extends(high, low) else (None, "higher copy does not extend the lower")
    if high["sequence"] != low["sequence"] + 1:
        return None, "higher copy not one commit ahead"
    if high["version"] == VERSION:
        return None, "v1 copy above a v2 copy"
    if low["version"] == VERSION:
        n = normalise(low)
        if _header(n) == _header(high) and n["entries"] == high["entries"]:
            return h, "UPGRADE"
        return None, "v1 to v2 is not an UPGRADE"
    name = transition(low, high)
    return (h, name) if name else (None, "no single v2 transition")


def mount_v2(area: bytes, sectors: int, unreadable: frozenset | set = frozenset()) -> dict:
    """The v2 service mount rule (5.3) on sectors 0-15 (`area`); otherwise as
    `mount`. The mounted catalog carries "version" (1 or 2); a v1 catalog
    is returned as read, not normalised."""
    result = {"state": "failed", "slot": None, "catalog": None, "copies": [], "reason": None}
    missing = sorted(s for s in range(AREA_SECTORS) if s in unreadable or (s + 1) * SECTOR > len(area))
    if missing:
        result["reason"] = f"read error in sectors {missing}"
        return result
    raws = [bytes(area[slot * COPY:(slot + 1) * COPY]) for slot in range(2)]
    # I1 at v2: a destination magic with a version above 2 refuses the mount,
    # whatever its checksum.
    if any(raw[:len(MAGIC)] == MAGIC and struct.unpack_from("<H", raw, 8)[0] > VERSION_2 for raw in raws):
        return dict(result, state="corrupt", reason="future-version copy")
    copies = [check_copy_v2(raw, sectors) for raw in raws]
    result["copies"] = [{"slot": SLOTS[i], "valid": c is not None, "reason": why,
                         "sequence": c["sequence"] if c else None,
                         "version": c["version"] if c else None} for i, (c, why) in enumerate(copies)]
    valid = [i for i, (c, _) in enumerate(copies) if c is not None]
    if len(valid) == 1:
        chosen = valid[0]
    elif len(valid) == 2:
        if raws[0] == raws[1]:
            chosen = 0
        else:
            chosen, why = pair_rule_v2(copies[0][0], copies[1][0])
            if chosen is None:
                return dict(result, state="corrupt", reason=why)
    elif _zero(area[:AREA]):
        return dict(result, state="blank", reason="no valid copy, sectors 0-15 zero")
    else:
        return dict(result, state="corrupt", reason="no valid copy")
    return dict(result, state="mounted", slot=SLOTS[chosen], catalog=copies[chosen][0])


def read_extent(handle, record: dict, first: int = 0) -> bytes:
    """Read the sectors of one validated record (length <= MAX_ARCHIVE)."""
    handle.seek((first + record["first"]) * SECTOR)
    return handle.read(record["sectors"] * SECTOR)


def analyse(path: Path, sectors: int | None = None, first: int = 0) -> dict:
    """Mount the scope [first, first + sectors) of `path` and check each sealed extent."""
    if sectors is None:
        sectors = path.stat().st_size // SECTOR - first
    with path.open("rb") as handle:
        handle.seek(first * SECTOR)
        result = mount(handle.read(AREA), sectors)
        result.update(scope_first=first, scope_sectors=sectors)
        if result["state"] != "mounted":
            return result
        for record in result["catalog"]["entries"]:
            data = read_extent(handle, record, first)
            readable = record["end"] <= sectors and len(data) == record["sectors"] * SECTOR
            record["readable"] = readable
            record["trailer_ok"] = readable and struct.unpack_from(
                "<Q", data, record["length"] - 8)[0] == record["trailer"]
            record["padding_zero"] = readable and _zero(data[record["length"]:])
    return result


def extent_bytes(path: Path, record: dict, first: int = 0) -> bytes:
    """Entry bytes of a record returned by `analyse` (length bytes)."""
    with path.open("rb") as handle:
        return read_extent(handle, record, first)[:record["length"]]


# Test-only encoder: crafted copies and images for host tests and disposable
# QEMU fixtures. Not a product writer; the oracle's parser above is the judge.

def seal_copy(raw: bytearray) -> bytearray:
    """Recompute the FNV-64 of a (possibly crafted) copy in place."""
    struct.pack_into("<Q", raw, SUM_AT, fnv(bytes(raw[:SUM_AT])))
    return raw


def encode_record(record: dict, index: int = 0) -> bytes:
    """Encode one record; without "sealed_sequence" the record at `index` is
    sealed at index + 2, as consecutive SEALs after FORMAT (sequence 1) seal
    them, so a copy of sequence >= count + 1 is valid under spec 2.6."""
    label = bytes.fromhex(record.get("label", ""))
    if len(label) > LABEL:
        # A longer label would grow the record and shift every later field.
        raise ValueError("label over 32 bytes: patch byte 40 of a sealed copy instead")
    raw = bytearray(RECORD)
    struct.pack_into("<5QB", raw, 0, record["id"], record["first"], record["length"],
                     record.get("trailer", 0), record.get("sealed_sequence", index + 2), len(label))
    raw[48:48 + len(label)] = label
    return bytes(raw)


def encode_copy(destination_id: bytes, sequence: int, next_entry_id: int, next_free: int,
                formatted: int, records: list[dict] = ()) -> bytearray:
    raw = bytearray(COPY)
    raw[:8] = MAGIC
    struct.pack_into("<HB", raw, 8, VERSION, len(records))
    raw[16:32] = destination_id
    struct.pack_into("<4Q", raw, 32, sequence, next_entry_id, next_free, formatted)
    for index, record in enumerate(records):
        raw[RECORDS_AT + index * RECORD:RECORDS_AT + (index + 1) * RECORD] = encode_record(record, index)
    if len(raw) != COPY:
        raise ValueError(f"encoded copy is {len(raw)} bytes, not {COPY}: too many records")
    return seal_copy(raw)


def encode_meta(meta: dict) -> bytes:
    """One 24-byte v2 metadata entry from "time", "verified", "source" and
    "state" (default 0 each); padding zero."""
    raw = bytearray(META)
    struct.pack_into("<qQBB", raw, 0, meta.get("time", 0), meta.get("verified", 0),
                     meta.get("source", 0), meta.get("state", 0))
    return bytes(raw)


def encode_copy_v2(destination_id: bytes, sequence: int, next_entry_id: int, next_free: int,
                   formatted: int, records: list[dict] = (), metas: list[dict] = (),
                   owners: list[bytes] = ()) -> bytearray:
    """A v2 copy (5.1): the v1 layout with version 2 plus the metadata and
    owner tables; a missing metadata or owner entry is zero."""
    raw = encode_copy(destination_id, sequence, next_entry_id, next_free, formatted, records)
    struct.pack_into("<H", raw, 8, VERSION_2)
    for index, meta in enumerate(metas):
        raw[META_AT + index * META:META_AT + (index + 1) * META] = encode_meta(meta)
    for index, owner in enumerate(owners):
        if len(owner) != ID:
            raise ValueError("owner ID is 16 bytes")
        raw[OWNERS_AT + index * ID:OWNERS_AT + (index + 1) * ID] = owner
    return seal_copy(raw)


def build_image(sectors: int, copy_a: bytes, copy_b: bytes, extents: dict[int, bytes] = None) -> bytearray:
    image = bytearray(sectors * SECTOR)
    image[:COPY] = copy_a
    image[COPY:2 * COPY] = copy_b
    for first, data in (extents or {}).items():
        image[first * SECTOR:first * SECTOR + len(data)] = data
    return image


if __name__ == "__main__":
    import argparse
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("--first", type=int, default=0, help="first image sector of the granted scope")
    parser.add_argument("--sectors", type=int, help="granted scope sector count (default: to the image end)")
    args = parser.parse_args()
    if args.first < 0:
        parser.error("--first must not be negative")
    print(json.dumps(analyse(args.image, args.sectors, args.first), indent=2))
