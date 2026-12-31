"""Every moment at which the power can fail during an installation, from one run.

QEMU's `blklogwrites` records each write and flush in the order in which the disk
got them. A real disk may lose any write that no flush followed. So an
interrupted disk is either complete or has no partition table, when

1. everything outside the table is flushed before the first write to the table,
2. nothing outside the table follows it, and
3. a flush ends the run.

Not checked here: the bytes, which `install_disk.check` reads after the run.
"""
from __future__ import annotations
from pathlib import Path
import struct
from typing import Iterator

from install_disk import TABLE

SECTOR = 512
MAGIC = 0x6A736677736872
FLUSH, DISCARD = 1, 4


def drive(name: str, fail: int | str | None = None) -> str:
    """The options of a raw disk `<name>.img` that records its writes in `<name>.log`; both files exist.

    `fail` is a sector that can never be written, or "flush": then each flush fails."""
    # Only read the log after QEMU closes it. Updating its header on every
    # guest write serializes the whole installation on host storage.
    options = ["driver=blklogwrites", "file.driver=file", f"file.filename={name}.img", "log.driver=file",
               f"log.filename={name}.log"]
    if fail is not None:
        kind = ["iotype=flush"] if fail == "flush" else ["iotype=write", f"sector={int(fail)}"]
        # Above the log, which then holds no refused write. Without `report` QEMU can stop the machine.
        options = ["werror=report", "driver=blkdebug",
                   *(f"inject-error.0.{option}" for option in ("event=none", "errno=5", *kind)),
                   *(f"image.{option}" for option in options)]
    return ",".join([f"if=none,id={name},cache=writeback", *options])


def _in_table(sector: int, total: int) -> bool:
    return sector < 2 + TABLE or sector >= total - 1 - TABLE


def entries(file) -> Iterator[tuple[int, int, int, bytes]]:
    """Each step of the log: first sector, length, flags and data."""
    size_on_disk = file.seek(0, 2)
    if size_on_disk < SECTOR or size_on_disk % SECTOR:
        raise ValueError("incomplete write log sector")
    file.seek(0)
    magic, version, count, size = struct.unpack("<QQQI", file.read(28))
    if (magic, version, size) != (MAGIC, 1, SECTOR):
        raise ValueError("this is no write log")
    at = SECTOR
    for _ in range(count):
        if at >= size_on_disk:
            raise ValueError("missing write log entry")
        file.seek(at)
        first, length, flags, _ = struct.unpack("<4Q", file.read(32))
        # QEMU keeps the data of a write behind its entry; a discard has none.
        file.seek(at + SECTOR)
        payload = 0 if flags & DISCARD else length * SECTOR
        if at + SECTOR + payload > size_on_disk:
            raise ValueError("incomplete write log data")
        data = file.read(payload)
        at += SECTOR + len(data)
        yield first, length, flags, data
    if at != size_on_disk:
        raise ValueError("write log contains uncounted entries")


def cut(log: Path, disk: Path, total: int, table_writes: int) -> None:
    """A new disk that lost its power: halfway the content, or right after so many writes to the table.

    The disk was empty before. Everything that came before the cut is on it."""
    with log.open("rb") as file, disk.open("xb") as out:
        out.truncate(total * SECTOR)
        half = sum(bool(length) and not _in_table(first, total) for first, length, *_ in entries(file)) // 2
        file.seek(0)
        for first, length, flags, data in entries(file):
            if flags & DISCARD:
                raise ValueError("a discard leaves unknown bytes")
            out.seek(first * SECTOR)
            out.write(data)
            if length and _in_table(first, total):
                table_writes -= any(data)
                if table_writes == 0 and any(data):
                    return
            elif length and table_writes == 0:
                half -= 1
                if half == 0:
                    return
    raise ValueError("the run ended before the cut")


def check(log: Path, total: int, fail: int | str | None = None) -> dict:
    """`total` is the size of the disk in sectors, `fail` what the disk refused, as for `drive`."""
    content = table = flushes = 0
    pending = False  # a write that no flush followed
    with log.open("rb") as file:
        for first, length, flags, data in entries(file):
            if flags & FLUSH:
                flushes += 1
                pending = False
            if not length:
                continue
            end = first + length
            if end > total:
                raise ValueError(f"a write at sector {first} goes past the disk")
            if first < 2 + TABLE < end or first < total - 1 - TABLE < end:
                raise ValueError(f"one write at sector {first} covers the partition table and more")
            if not _in_table(first, total):
                if table:
                    raise ValueError(f"sector {first} is written after the partition table")
                content += 1
            elif flags & DISCARD or any(data):  # zeros first only remove what an earlier attempt left
                if pending and not table:
                    raise ValueError("the partition table is written before the rest is flushed")
                table += 1
            pending = True
    if fail is not None:
        # The log also holds a flush that failed for the writer, so only the table can tell.
        if table and (fail == "flush" or not _in_table(int(fail), total)):
            raise ValueError("the partition table is written although the disk refused something before it")
    elif pending or not table:
        raise ValueError("the run ends without a partition table that is flushed")
    return dict(content_writes=content, table_writes=table, flushes=flushes)
