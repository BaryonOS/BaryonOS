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
import hashlib
import re
import stat
import struct
import uuid
import zlib

import hw_inventory_image as esp
import volume_disk
from update_disk import INBOX_MANIFEST, SECTOR, STORE_SECTORS

# Issue #1623. The type of the data volume is the permission to format it.
STORE_TYPE = uuid.UUID("631a289b-50fb-4104-9a79-1d4ccc867fd9")
# A store of this type without a data volume starts the installer.
MEDIUM_STORE_TYPE = uuid.UUID("508d6e8c-a345-42a9-b9eb-a61f90317d6f")
DATA_TYPE = uuid.UUID("15348463-c8c8-4571-8db1-66969b99edfd")
MIB = 1024 * 1024 // SECTOR
FIRMWARE = 64 * MIB
STORE = -(-STORE_SECTORS // MIB) * MIB
TABLE = 32  # sectors of 128 entries
HEADER = "<8sIIIIQQQQ16sQIII"
NIL = bytes(16)
TOKEN_MAGIC = b"BARYON-INSTALL-1"  # `install_plan::TOKEN_MAGIC`
LICENCE = Path(__file__).resolve().parents[1] / "crates/install-plan/licence/public-preview.txt"


# A test disk. Holds the update store, which needs 385 MiB. The files are sparse.
SIZE = 640 * 1024 * 1024
# A discard erases data on a real disk but is no write to QEMU; a refused attempt is one too.
COUNTERS = [f"{outcome}{kind}_operations" for kind in ("wr", "unmap") for outcome in ("", "failed_", "invalid_")]


def digest(path: Path) -> str:
    """The bytes of a private regular file: no link, no device."""
    info = path.lstat()
    if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1:
        raise ValueError(f"{path.name} is not a private regular file")
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def _read(file, first: int, count: int = 1) -> bytes:
    file.seek(first * SECTOR)
    data = file.read(count * SECTOR)
    if len(data) != count * SECTOR:
        raise ValueError(f"sector {first} is outside the disk")
    return data


def licence_record() -> bytes:
    """The mark, the version and the SHA-256 of the licence text of this source."""
    text = LICENCE.read_bytes()
    version = re.search(rb"^Version \[([^\]]{1,16})\]", text, re.M)
    return b"BARYON-LICENCE-1" + version[1].ljust(16, b"\0") + hashlib.sha256(text).digest()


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


def _gpt(file, total: int) -> tuple[bytes, bytes, int, int]:
    boot = _read(file, 0)
    kind, start, length = boot[450], *struct.unpack_from("<II", boot, 454)
    if boot[510:] != b"\x55\xaa" or any(boot[462:510]) or \
            (kind, start, length) != (0xEE, 1, min(total - 1, 0xFFFFFFFF)):
        raise ValueError("no protective boot record")
    primary = _table(file, 1, total - 1, 2, total)
    if _table(file, total - 1, 1, total - 1 - TABLE, total) != primary:
        raise ValueError("the two tables differ")
    return primary


def check_medium(path: Path, size: int) -> None:
    """Check a disposable installation image against its intended byte capacity."""
    total, rest = divmod(size, SECTOR)
    if rest or total < 2 + 2 * TABLE or path.stat().st_size != size:
        raise ValueError("the medium does not match the requested capacity")
    with path.open("rb") as file:
        disk_id, entries, first, last = _gpt(file, total)
    start = esp.PART_START
    if first != 2 + TABLE or last != total - 2 - TABLE or any(entries[256:]):
        raise ValueError("unexpected installation medium layout")
    identifiers = {NIL, disk_id}
    for offset, kind, count, label in (
        (0, esp.ESP_TYPE, FIRMWARE, "Firmware"),
        (128, MEDIUM_STORE_TYPE, STORE, "Update store"),
    ):
        type_id, part_id, begin, end, attributes, name = struct.unpack_from("<16s16sQQQ72s", entries, offset)
        if (type_id != kind.bytes_le or part_id in identifiers or begin != start or end != start + count - 1
                or end > last or attributes != 0 or name != label.encode("utf-16-le").ljust(72, b"\0")):
            raise ValueError("unexpected installation medium partition")
        identifiers.add(part_id)
        start += count
    with path.open("rb") as file:
        esp.check_loaders(_read(file, esp.PART_START, FIRMWARE))


def check(path: Path, store: bytes) -> dict:
    """The disk has exactly the installed layout, the expected store and an unused data volume.
    `token` says whether it still holds the token of its installation."""
    total, rest = divmod(path.stat().st_size, SECTOR)
    if rest:
        raise ValueError("the disk is no whole number of sectors")
    with path.open("rb") as file:
        _, entries, usable, last_usable = _gpt(file, total)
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
        if any(_read(file, 2 + TABLE, esp.PART_START - 2 - TABLE)):
            raise ValueError("the space before the firmware volume is in use")
        firmware, held, data = ((first, last - first + 1) for _, _, first, last, _ in parts[:3])
        if (firmware[1], held[1]) != (FIRMWARE, STORE) or last_usable - end >= MIB:
            raise ValueError("a partition has the wrong size")
        volume = _read(file, firmware[0])
        if volume[82:90] != b"FAT32   " or volume[510:] != b"\x55\xaa":
            raise ValueError("no FAT32 firmware volume")
        esp.check_loaders(_read(file, *firmware))
        # The installer writes its token where the medium has the release.
        found = bytearray(_read(file, held[0], STORE_SECTORS))
        at = INBOX_MANIFEST * SECTOR
        sector = bytes(found[at:at + SECTOR])
        token = sector.startswith(TOKEN_MAGIC) and any(sector[16:48]) and not any(sector[48:])
        if token:
            found[at:at + SECTOR] = bytes(SECTOR)
        if found != store:
            raise ValueError("the store is not the one of the medium")
        rest = _read(file, held[0] + STORE_SECTORS, STORE - STORE_SECTORS)
        if rest != licence_record().ljust(len(rest), b"\0"):
            raise ValueError("the space behind the store does not hold the accepted licence alone")
        # The first four sectors stay zero in a used volume, so they prove nothing. The volume service
        # opens what it finds behind them: without a cleared area an old volume returns.
        if any(_read(file, data[0], 4 + volume_disk.VOLUME_SECTORS_V5)):
            raise ValueError("the data volume is in use")
    return dict(firmware=firmware, store=held, data=data, token=token)


def write(path: Path, store: bytes, image: bytes, size: int, medium: bool = False) -> None:
    """A new regular file: an installed disk, or the medium that installs one. `image` is a disk of
    `hw_inventory_image`; its firmware volume is copied."""
    total, rest = divmod(size, SECTOR)
    last_usable = total - 2 - TABLE
    first = esp.PART_START
    starts = (first, first + FIRMWARE, first + FIRMWARE + STORE)
    ends = (starts[1] - 1, starts[2] - 1, (last_usable + 1) // MIB * MIB - 1)
    required = starts[2] if medium else starts[2] + MIB
    if rest or last_usable + 1 < required:
        raise ValueError("invalid capacity for the partition layout")
    entries = b"".join(
        struct.pack("<16s16sQQQ72s", kind.bytes_le, uuid.uuid4().bytes_le, start, end, 0, name.encode("utf-16-le"))
        for kind, start, end, name in zip(
            (esp.ESP_TYPE, MEDIUM_STORE_TYPE) if medium else (esp.ESP_TYPE, STORE_TYPE, DATA_TYPE), starts, ends,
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
        if not medium:
            file.seek((starts[1] + STORE_SECTORS) * SECTOR)
            file.write(licence_record())
    if medium:
        check_medium(path, size)
