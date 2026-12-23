"""The disk layout of an installed system: write one in a regular file, and check one.

Three partitions in this order: firmware volume, update store, data volume. The
runner uses `check` on the target after an installer run. `write` makes the same
disk without an installer, for the first start from the target alone and as the
fixture of the check.

Not checked here: the files on the firmware volume and the signatures in the
store. A start from the disk proves both.
"""
from __future__ import annotations
from pathlib import Path
import struct
import uuid
import zlib

import hw_inventory_image as esp
import volume_disk
from update_disk import SECTOR, STORE_SECTORS

# Issue #1623. The type of the data volume is the permission to format it.
STORE_TYPE = uuid.UUID("631a289b-50fb-4104-9a79-1d4ccc867fd9")
MEDIUM_STORE_TYPE = uuid.UUID("508d6e8c-a345-42a9-b9eb-a61f90317d6f")
DATA_TYPE = uuid.UUID("15348463-c8c8-4571-8db1-66969b99edfd")
MIB = 1024 * 1024 // SECTOR
FIRMWARE = 64 * MIB
STORE = -(-STORE_SECTORS // MIB) * MIB
TABLE = 32  # sectors of 128 entries
HEADER = "<8sIIIIQQQQ16sQIII"
NIL = bytes(16)


def _read(file, first: int, count: int = 1) -> bytes:
    file.seek(first * SECTOR)
    data = file.read(count * SECTOR)
    if len(data) != count * SECTOR:
        raise ValueError(f"sector {first} is outside the disk")
    return data


def _table(file, at: int, other: int, entries_at: int, total: int) -> tuple[bytes, bytes, int, int]:
    """One copy of the table: disk GUID, entries, first and last usable sector."""
    raw = _read(file, at)
    magic, revision, size, crc, zero, mine, alternate, first, last, disk, table, count, width, entries_crc = \
        struct.unpack_from(HEADER, raw)
    entries = _read(file, entries_at, TABLE)
    if (magic, revision, size, zero, mine, alternate, table, count, width) != \
            (b"EFI PART", 0x10000, 92, 0, at, other, entries_at, 128, 128):
        raise ValueError(f"the table header at sector {at} is wrong")
    if crc != zlib.crc32(raw[:16] + bytes(4) + raw[20:92]) or entries_crc != zlib.crc32(entries):
        raise ValueError(f"the table at sector {at} has a wrong checksum")
    if any(raw[92:]) or disk == NIL or first < 2 + TABLE or last > total - 2 - TABLE:
        raise ValueError(f"the table header at sector {at} is wrong")
    return disk, entries, first, last


def check(path: Path, store: bytes) -> dict:
    """The disk has exactly the installed layout, the expected store and an unused data volume."""
    total, rest = divmod(path.stat().st_size, SECTOR)
    if rest:
        raise ValueError("the disk is no whole number of sectors")
    with path.open("rb") as file:
        boot = _read(file, 0)
        kind, start, length = boot[450], *struct.unpack_from("<II", boot, 454)
        if boot[510:] != b"\x55\xaa" or any(boot[462:510]) or \
                (kind, start, length) != (0xEE, 1, min(total - 1, 0xFFFFFFFF)):
            raise ValueError("no protective boot record")
        primary = _table(file, 1, total - 1, 2, total)
        if _table(file, total - 1, 1, total - 1 - TABLE, total) != primary:
            raise ValueError("the two tables differ")
        _, entries, usable, last_usable = primary
        parts = [struct.unpack_from("<16s16sQQQ", entries, at) for at in range(0, len(entries), 128)]
        types = [uuid.UUID(bytes_le=part[0]) for part in parts]
        if types[:3] != [esp.ESP_TYPE, STORE_TYPE, DATA_TYPE] or any(entries[3 * 128:]):
            raise ValueError("the partitions are not firmware, store and data")
        if NIL in (names := [part[1] for part in parts[:3]]) or len(set(names)) != 3:
            raise ValueError("a partition has no name of its own")
        end = usable - 1
        for _, _, first, last, _ in parts[:3]:
            if first <= end or first % MIB or not first <= last <= last_usable:
                raise ValueError("the partitions overlap, are out of order or lie outside the disk")
            end = last
        firmware, held, data = ((first, last - first + 1) for _, _, first, last, _ in parts[:3])
        if (firmware[1], held[1]) != (FIRMWARE, STORE) or last_usable - end >= MIB:
            raise ValueError("a partition has the wrong size")
        volume = _read(file, firmware[0])
        if volume[82:90] != b"FAT32   " or volume[510:] != b"\x55\xaa":
            raise ValueError("no FAT32 firmware volume")
        if _read(file, held[0], STORE_SECTORS) != store:
            raise ValueError("the store is not the one of the medium")
        # The first four sectors stay zero in a used volume, so they prove nothing. The volume service
        # opens what it finds behind them: without a cleared area an old volume returns.
        if any(_read(file, data[0], 4 + volume_disk.VOLUME_SECTORS_V5)):
            raise ValueError("the data volume is in use")
    return dict(firmware=firmware, store=held, data=data)


def write(path: Path, store: bytes, image: bytes, size: int, medium: bool = False) -> None:
    """A new regular file. `image` is a disk of `hw_inventory_image`; its firmware volume is copied.
    An installation medium has its own type of store and no data volume."""
    total = size // SECTOR
    last_usable = total - 2 - TABLE
    first = esp.PART_START
    starts = (first, first + FIRMWARE, first + FIRMWARE + STORE)
    ends = (starts[1] - 1, starts[2] - 1, (last_usable + 1) // MIB * MIB - 1)
    entries = b"".join(
        struct.pack("<16s16sQQQ72s", kind.bytes_le, uuid.uuid4().bytes_le, start, end, 0, name.encode("utf-16-le"))
        for kind, start, end, name in zip((esp.ESP_TYPE, MEDIUM_STORE_TYPE) if medium else (esp.ESP_TYPE, STORE_TYPE, DATA_TYPE), starts, ends,
                                          ("Firmware", "Update store", "Data")))
    entries = entries.ljust(TABLE * SECTOR, b"\0")
    disk = uuid.uuid4().bytes_le

    def header(at: int, other: int, table: int) -> bytes:
        fields = [b"EFI PART", 0x10000, 92, 0, 0, at, other, 2 + TABLE, last_usable, disk, table, 128, 128,
                  zlib.crc32(entries)]
        fields[3] = zlib.crc32(struct.pack(HEADER, *fields))
        return struct.pack(HEADER, *fields)

    boot = bytes(446) + struct.pack("<B3sB3sII", 0, b"\x00\x02\x00", 0xEE, b"\xff" * 3, 1, min(total - 1, 0xFFFFFFFF))
    with path.open("xb") as file:
        file.truncate(total * SECTOR)
        for at, data in ((starts[0], image[first * SECTOR:(esp.PART_END + 1) * SECTOR]), (starts[1], store),
                         (total - 1 - TABLE, entries), (total - 1, header(total - 1, 1, total - 1 - TABLE)),
                         (2, entries), (1, header(1, total - 1, 2)), (0, boot.ljust(510, b"\0") + b"\x55\xaa")):
            file.seek(at * SECTOR)
            file.write(data)
