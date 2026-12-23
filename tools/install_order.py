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

from install_disk import TABLE

SECTOR = 512
MAGIC = 0x6A736677736872
FLUSH, DISCARD = 1, 4


def drive(name: str) -> str:
    """The options of a raw disk `<name>.img` that records its writes in `<name>.log`; both files exist."""
    return (f"if=none,id={name},cache=writeback,driver=blklogwrites,file.driver=file,file.filename={name}.img,"
            f"log.driver=file,log.filename={name}.log,log-super-update-interval=1")


def check(log: Path, total: int) -> dict:
    """`total` is the size of the disk in sectors."""
    content = table = flushes = 0
    pending = False  # a write that no flush followed
    with log.open("rb") as file:
        magic, version, count, size = struct.unpack("<QQQI", file.read(28))
        if (magic, version, size) != (MAGIC, 1, SECTOR):
            raise ValueError("this is no write log")
        at = SECTOR
        for _ in range(count):
            file.seek(at)
            first, length, flags, _ = struct.unpack("<4Q", file.read(32))
            # QEMU keeps the data of a write behind its entry; a discard has none.
            at += SECTOR * (1 if flags & DISCARD else 1 + length)
            if flags & FLUSH:
                flushes += 1
                pending = False
            if not length:
                continue
            end = first + length
            if end > total:
                raise ValueError(f"a write at sector {first} goes past the disk")
            if first >= 2 + TABLE and end <= total - 1 - TABLE:
                if table:
                    raise ValueError(f"sector {first} is written after the partition table")
                content += 1
            else:
                if first < 2 + TABLE < end or first < total - 1 - TABLE < end:
                    raise ValueError(f"one write at sector {first} covers the partition table and more")
                if pending and not table:
                    raise ValueError("the partition table is written before the rest is flushed")
                table += 1
            pending = True
    if pending or not table:
        raise ValueError("the run ends without a partition table that is flushed")
    return dict(content_writes=content, table_writes=table, flushes=flushes)
