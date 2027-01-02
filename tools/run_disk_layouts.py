#!/usr/bin/env python3
"""The signed desktop from one partitioned disk, and beside disks that it must not take.

Each case starts the machine with its own new disk files. From a usable disk it saves a note, starts
again and saves it once more; only the volume may change, and only inside its data partition. Without
a usable disk Files opens no note: the same keys must give no acknowledgement and change no byte, and
a refused layout must give its own reason. The write counter is per drive: a write to the target disk
outside its volume that is undone is not seen. First run `tools/run_signed_desktop.py --case release`
on the same source."""
from __future__ import annotations

import argparse
import contextlib
import hashlib
import json
import re
import shutil
import struct
import subprocess
import sys
import time
import uuid
import zlib
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import hw_inventory_image as esp_image
import install_disk
import run_materiaal_cold as cold
import run_materiaal_preview as preview
import run_product_boot as rpb
import run_signed_desktop as desktop
import run_tpm
import tpm_seed
import volume_disk
from capture_graphics import encode_png
from common import environment, firmware, source_hash, tpm_args
from evidence_paths import report_error
from run import intel_iommu_args
from inventory_screen import stop_page
from install_disk import COUNTERS, DATA_TYPE, SECTOR, SIZE, TABLE, digest
from soak_check import check_commits, soak_check
from update_disk import HEADER_COPY

OTHER_TYPE = uuid.UUID("0fc63daf-8483-4772-8e79-3d69d8477de4")
SCOPE = volume_disk.scope_for(desktop.FEATURE)
VOLUME_SLOT = 5  # the PCI device that the kernel uses for its volume
NOT_CLOSED = re.compile(rb"WINDOW:APP_NOT_CLOSED:(\d+)\r?\n")
APP_SLOTS = {3: "Files", 7: "Calculator", 9: "Photos", 10: "Spreadsheets", 11: "Diagnostics"}
KERNEL_LINES = ("DISK:", "NVME:", "M1:FAIL", "BOOT:FAIL", "WINDOW:CASE", "WINDOW:FAIL", "INSTALLER:START", "POWER:S5:WRITE")


def not_closed(serial: bytes) -> str:
    """The apps that did not close in time, so that the system cancelled the shutdown."""
    slots = dict.fromkeys(map(int, NOT_CLOSED.findall(serial)))
    return " and ".join(APP_SLOTS.get(slot, f"the app in slot {slot}") for slot in slots)


def retable(path: Path, change) -> None:
    """Rewrite both copies of the table with valid checksums after `change(rows)`."""
    raw = bytearray(path.read_bytes())
    total = len(raw) // SECTOR
    entry = struct.Struct("<16s16sQQQ72s")
    rows = [list(entry.unpack_from(raw, 2 * SECTOR + at * entry.size)) for at in range(4)]
    change(rows)
    entries = b"".join(entry.pack(*row) for row in rows).ljust(TABLE * SECTOR, b"\0")
    for head, table in ((1, 2), (total - 1, total - 1 - TABLE)):
        raw[table * SECTOR:(table + TABLE) * SECTOR] = entries
        fields = list(struct.unpack_from(install_disk.HEADER, raw, head * SECTOR))
        fields[3], fields[13] = 0, zlib.crc32(entries)
        fields[3] = zlib.crc32(struct.pack(install_disk.HEADER, *fields))
        struct.pack_into(install_disk.HEADER, raw, head * SECTOR, *fields)
    path.write_bytes(raw)


def retype(index: int):
    def change(rows):
        rows[index][0] = OTHER_TYPE.bytes_le
    return change


def two_data(rows):
    """The data partition cut in half: two of the same type."""
    first, last = rows[2][2:4]
    middle = (first + last) // 2 // install_disk.MIB * install_disk.MIB
    rows[3] = [DATA_TYPE.bytes_le, uuid.uuid4().bytes_le, middle, last, 0, rows[2][5]]
    rows[2][3] = middle - 1


def data_over_store(rows):
    rows[2][2] = rows[1][3] + 1 - install_disk.MIB


def other_over_data(rows):
    rows[3] = [OTHER_TYPE.bytes_le, uuid.uuid4().bytes_le, rows[2][2], rows[2][2] + install_disk.MIB - 1, 0, rows[2][5]]


def among_others(path: Path) -> tuple[int, int]:
    installed()(path)
    return spread(path)["data"]


def spread(path: Path) -> dict[str, tuple[int, int]]:
    """An installed disk with our partitions in another order on the disk and in the table, each between partitions
    of other systems. One of those has the type of a firmware partition. No place of the installer is left."""
    mib = install_disk.MIB
    entry = struct.Struct("<16s16sQQQ72s")
    raw = path.read_bytes()
    firmware, store, data = (list(entry.unpack_from(raw, 2 * SECTOR + at * entry.size)) for at in range(3))
    total = len(raw) // SECTOR + 16 * mib
    with path.open("wb") as file:
        file.truncate(total * SECTOR)
        rows, at = [], 5 * mib
        for kind, own in ((esp_image.ESP_TYPE, store), (OTHER_TYPE, data), (OTHER_TYPE, firmware), (OTHER_TYPE, None)):
            other = hashlib.sha256(at.to_bytes(8, "little")).digest() * (mib * SECTOR // 32)
            rows.append([kind.bytes_le, uuid.uuid4().bytes_le, at, at + mib - 1, 0, "Other".encode("utf-16-le")])
            file.seek(at * SECTOR)
            file.write(other)
            at += mib
            if own:
                old, count = own[2], own[3] - own[2] + 1
                file.seek(at * SECTOR)
                file.write(raw[old * SECTOR:(old + count) * SECTOR])
                own[2:4] = at, at + count - 1
                at += count
        table = [rows[2], data, rows[0], firmware, rows[3], store, rows[1]]
        entries = b"".join(entry.pack(*row) for row in table).ljust(TABLE * SECTOR, b"\0")
        file.seek(0)
        file.write(raw[:SECTOR])
        file.seek(454 + 4)
        file.write(struct.pack("<I", total - 1))
        disk = struct.unpack_from(install_disk.HEADER, raw, SECTOR)[9]
        for head, other, place in ((1, total - 1, 2), (total - 1, 1, total - 1 - TABLE)):
            fields = [b"EFI PART", 0x10000, 92, 0, 0, head, other, 2 + TABLE, total - 2 - TABLE, disk, place, 128, 128,
                      zlib.crc32(entries)]
            fields[3] = zlib.crc32(struct.pack(install_disk.HEADER, *fields))
            file.seek(place * SECTOR)
            file.write(entries)
            file.seek(head * SECTOR)
            file.write(struct.pack(install_disk.HEADER, *fields))
    return {name: (row[2], row[3] - row[2] + 1) for name, row in (("firmware", firmware), ("store", store), ("data", data))}


def boot_image() -> bytes:
    return esp_image.installation_image(rpb.OUT / "esp-desktop")


def store_image() -> bytes:
    return (rpb.OUT / "desktop-release/store.img").read_bytes()


def installed(change=None):
    def make(path: Path) -> tuple[int, int]:
        install_disk.write(path, store_image(), boot_image(), SIZE)
        data = install_disk.check(path, store_image())["data"]
        if change:
            retable(path, change)
        return data
    return make


def cloned(path: Path) -> None:
    """The disk of the same case, sector for sector: the same names and the same size."""
    shutil.copyfile(path.with_name("disk.img"), path)


def large_sectors(path: Path) -> None:
    """The installed disk with a table that counts sectors of 4,096 bytes."""
    installed()(path)
    raw, size, each = bytearray(path.read_bytes()), 4096, 4096 // SECTOR
    total, table = len(raw) // size, TABLE * SECTOR // size
    entry = struct.Struct("<16s16sQQQ72s")
    rows = [list(entry.unpack_from(raw, 2 * SECTOR + at * entry.size)) for at in range(3)]
    for row in rows:
        # The first sector that a partition uses, and the sector that holds its end.
        row[2], row[3] = row[2] // each, row[3] // each
    entries = b"".join(entry.pack(*row) for row in rows).ljust(table * size, b"\0")
    disk = struct.unpack_from(install_disk.HEADER, raw, SECTOR)[9]
    raw[SECTOR:(2 + TABLE) * SECTOR] = bytes((1 + TABLE) * SECTOR)
    raw[-(1 + TABLE) * SECTOR:] = bytes((1 + TABLE) * SECTOR)
    struct.pack_into("<I", raw, 458, total - 1)
    for at, other, place in ((1, total - 1, 2), (total - 1, 1, total - 1 - table)):
        raw[place * size:(place + table) * size] = entries
        fields = [b"EFI PART", 0x10000, 92, 0, 0, at, other, 2 + table, total - 2 - table, disk, place, 128, 128,
                  zlib.crc32(entries)]
        fields[3] = zlib.crc32(struct.pack(install_disk.HEADER, *fields))
        struct.pack_into(install_disk.HEADER, raw, at * size, *fields)
    path.write_bytes(raw)


def without_firmware(path: Path) -> None:
    """A copy whose first partition is no file system: the firmware lists the disk and cannot start from it."""
    installed()(path)
    first = install_disk.check(path, store_image())["firmware"][0]
    with path.open("r+b") as file:
        file.seek(first * SECTOR)
        file.write(bytes(64 * SECTOR))


def store_damaged(path: Path) -> None:
    """The partition of the store is there, but both copies of its header are gone."""
    installed()(path)
    first = install_disk.check(path, store_image())["store"][0]
    with path.open("r+b") as file:
        for sector in (0, HEADER_COPY):
            file.seek((first + sector) * SECTOR)
            file.write(bytes(SECTOR))


def store_older(path: Path) -> None:
    """The store of the last version before this one, in the smaller partition that it had."""
    def smaller(rows) -> None:
        rows[1][3] = rows[1][2] + 97 * install_disk.MIB - 1
    installed(smaller)(path)
    first = 65 * install_disk.MIB
    with path.open("r+b") as file:
        file.seek(first * SECTOR)
        header = bytearray(file.read(SECTOR))
        header[:12] = b"BOSSLOT1" + (4).to_bytes(4, "little")
        file.seek(first * SECTOR)
        file.write(header)


def empty(path: Path) -> None:
    """Zeroes: a volume service that reached this disk would format it."""
    with path.open("xb") as file:
        file.truncate(SIZE)


def firmware_only(path: Path) -> None:
    path.write_bytes(boot_image())


def raw_store(path: Path) -> None:
    path.write_bytes(store_image())


def store_with_table(path: Path) -> None:
    """A raw store disk on which a partitioning tool wrote both copies of a table later."""
    raw = bytearray(store_image())
    total = (len(raw) // SECTOR + 16384) // install_disk.MIB * install_disk.MIB
    raw += bytes(total * SECTOR - len(raw))
    raw[446:512] = struct.pack("<B3sB3sII", 0, b"\0\x02\0", 0xEE, b"\xff" * 3, 1, total - 1) + bytes(48) + b"\x55\xaa"
    raw[2 * SECTOR:(2 + TABLE) * SECTOR] = bytes(TABLE * SECTOR)
    for at, other, table in ((1, total - 1, 2), (total - 1, 1, total - 1 - TABLE)):
        raw[at * SECTOR:(at + 1) * SECTOR] = struct.pack(
            install_disk.HEADER, b"EFI PART", 0x10000, 92, 0, 0, at, other, 2 + TABLE, total - 2 - TABLE,
            uuid.UUID(int=7).bytes_le, table, 128, 128, 0).ljust(SECTOR, b"\0")
    path.write_bytes(raw)

    def later(rows):
        rows[0] = [OTHER_TYPE.bytes_le, uuid.uuid4().bytes_le, install_disk.STORE, install_disk.STORE + 4095, 0,
                   "Later".encode("utf-16-le").ljust(72, b"\0")]
    retable(path, later)


def volume(path: Path) -> tuple[int, int]:
    volume_disk.create_image(path, scope=SCOPE)
    return 0, path.stat().st_size // SECTOR


# Each drive: name, PCI device on bus 0 or one of PLACES, place in the boot order, maker. Then the reason that the
# loader gives, the lines before the desktop, and the drive that a save may change.
PLACES = {"bridge": ("virtio-blk-pci", "bus=bridge"), "nvme": ("nvme", "addr=0x9"), "nvme-bridge": ("nvme", "bus=bridge"),
          "nvme-4096": ("nvme", "addr=0x9,logical_block_size=4096,physical_block_size=4096")}
# The loader stops for these reasons and starts no kernel.
OLDER = "store-older"
STOPS = ("NO_STORE", "OLD_STORE", "SECTOR_SIZE", "COPY", "OTHER_UNREAD")
DISK = ("disk", VOLUME_SLOT, 1, installed())
UNREADABLE = ("other", "nvme", None, cloned)
SPLIT = [("esp", 8, 0, firmware_only), ("store", 9, None, raw_store)]
CAPTURED, REJECTED, MISMATCH = "DISK:CAPTURED", "DISK:REJECTED", "DISK:REJECTED:MISMATCH"


# USB behind a PCI Express switch, and no PS/2 controller: every key of the case comes this way.
USB_SWITCH = [*intel_iommu_args(), "-device", "pcie-root-port,id=above,chassis=2,addr=0xa",
              "-device", "x3130-upstream,id=up,bus=above", "-device", "xio3130-downstream,id=down,bus=up,chassis=3",
              "-device", "qemu-xhci,id=xhci,bus=down", "-device", "usb-kbd,bus=xhci.0",
              "-D", "trace.txt", "-trace", "usb_xhci_run", "-trace", "usb_xhci_stop"]


HELD = "nvme-held"
SILENT = "nvme-silent"
SLOW = "nvme-slow"
SLOW_STOP = "slow-disk"
STUCK_STOP = "stuck-disk"
TRACED = ("serial_write", "pci_cfg_write", "pci_nvme_mmio_read", "pci_nvme_mmio_write", "pci_nvme_admin_cmd",
          "pci_nvme_io_cmd")


def physical() -> list[str]:
    """A processor that does not call itself virtual, and a record of everything that reaches the disk controller."""
    machine = desktop.net.machine_args("default")
    return ["-cpu", machine[machine.index("-cpu") + 1] + ",-hypervisor", "-D", "trace.txt",
            *(word for event in TRACED for word in ("-trace", event))]


HANDOFF = b"BOOT:EBS_OK\n"


def untouched(trace: str) -> None:
    """The firmware used the controller, until the loader ended its services. After that nobody did."""
    printed, seen = bytearray(), {"before": 0, "after": 0}
    for line in trace.splitlines():
        # QEMU 8 writes "write addr 0x00 val 0x41" and QEMU 11 "[0x00] <- 0x41".
        if byte := re.search(r"serial_write (?:write addr |\[)0x0+(?: val|\] <-) 0x([0-9a-f]+)", line):
            printed.append(int(byte[1], 16))
        elif "pci_nvme_" in line or re.search(r"pci_cfg_write nvme\b", line):
            seen["after" if HANDOFF in printed else "before"] += 1
    if HANDOFF not in printed or not seen["before"] or seen["after"]:
        raise ValueError(f"the controller was used on a machine that is held: {seen}")


def data_deleted(rows) -> None:
    rows[2] = [bytes(16), bytes(16), 0, 0, 0, bytes(72)]


def refused(change, reason: str):
    return [("disk", VOLUME_SLOT, 0, installed(change))], reason, [REJECTED], None


CASES = {
    "one": ([DISK], "", [CAPTURED], "disk"),
    # The loader records the buses of the root only with a disk like this, and the kernel follows no bridge without them.
    "usb-switch": ([DISK], "", [CAPTURED], "disk"),
    # After the save the disk needs longer than an app gets to stop. The shutdown waits for it (#2498).
    SLOW_STOP: ([DISK], "", [CAPTURED], "disk"),
    # Here it needs longer than the shutdown waits. A second request goes on without the app that is late.
    STUCK_STOP: ([DISK], "", [CAPTURED], "disk"),
    "other-first": ([("other", 3, 0, empty), DISK], "", [CAPTURED], "disk"),
    "other-last": ([DISK, ("other", 9, None, empty)], "", [CAPTURED], "disk"),
    "swapped-last": ([("other", VOLUME_SLOT, None, empty), ("disk", 9, 0, installed())], "", [MISMATCH], None),
    "swapped-first": ([("disk", 3, 1, installed()), ("other", VOLUME_SLOT, 0, empty)], "", [MISMATCH], None),
    # The loader takes the store of the disk that it was read from.
    "copy-first": ([("other", 3, 0, without_firmware), DISK], "", [CAPTURED], "disk"),
    "copy-boots": ([("other", 3, 0, installed()), DISK], "", [MISMATCH], None),
    "copy-last": ([DISK, ("other", 9, None, installed())], "", [CAPTURED], "disk"),
    "no-data": refused(retype(2), "DATA_COUNT"),
    # The space is still there: this is no installation medium.
    "data-deleted": refused(data_deleted, "DATA_COUNT"),
    "two-data": refused(two_data, "DATA_COUNT"),
    "store-type": refused(retype(1), "STORE_TYPE"),
    # The loader finds no store, so it starts no kernel.
    "data-over-store": ([("disk", VOLUME_SLOT, 0, installed(data_over_store))], "NO_STORE", ["BOOT:FAIL:NO_STORE"], None),
    "other-over-data": refused(other_over_data, "DATA_COUNT"),
    "bridge": ([("disk", "bridge", 0, installed())], "SLOT", [REJECTED], None),
    # An NVMe disk at any place, here on a machine without an IOMMU.
    "nvme": ([("disk", "nvme", 0, installed())], "", ["NVME:INSTALLED", CAPTURED], "disk"),
    "nvme-bridge": ([("disk", "nvme-bridge", 0, installed())], "", ["NVME:INSTALLED", CAPTURED], "disk"),
    # One request of the save waits 7 s, which a healthy disk may do.
    SLOW: ([("disk", "nvme", 0, installed())], "", ["NVME:INSTALLED", CAPTURED], "disk"),
    # Without the sign of a virtual machine the kernel leaves the controller alone (`untouched`).
    HELD: ([("disk", "nvme", 0, installed())], "", ["NVME:HELD:NOT_A_VIRTUAL_MACHINE", MISMATCH], None),
    # The disk stops answering after the loader. The kernel says so on the screen.
    SILENT: ([("disk", "nvme", 0, installed())], "", ["M1:FAIL:NVME_START_TIME"], None),
    # The parts of the store share sectors of 4,096 bytes, so nothing starts from them.
    "large-sectors": ([("disk", "nvme-4096", 0, large_sectors)], "SECTOR_SIZE", ["BOOT:FAIL:SECTOR_SIZE"], None),
    # Nothing tells two copies of one disk apart. The firmware does not start from the copy, so it may
    # not have connected it.
    "clone": ([DISK, ("other", 9, None, cloned)], "COPY", ["BOOT:FAIL:COPY"], None),
    "unreadable-peer": ([DISK, UNREADABLE], "OTHER_UNREAD", ["BOOT:FAIL:OTHER_UNREAD"], None),
    "copy-before-error": ([DISK, ("copy", 3, None, cloned), UNREADABLE], "COPY", ["BOOT:FAIL:COPY"], None),
    "copy-after-error": ([DISK, UNREADABLE, ("copy", 10, None, cloned)], "COPY", ["BOOT:FAIL:COPY"], None),
    # The tool also overwrote the first update slot, so the recovery image starts.
    "store-with-table": ([("volume", VOLUME_SLOT, None, volume), SPLIT[0], ("store", 9, None, store_with_table)],
                         "PARTITIONED", ["BOOT:FAIL:NO_VALID_SLOT", REJECTED], None),
    # The store of another disk never stands in for a damaged one on the start disk.
    "store-damaged": ([("disk", VOLUME_SLOT, 0, store_damaged), ("other", 9, None, installed())],
                      "NO_STORE", ["BOOT:FAIL:NO_STORE"], None),
    OLDER: ([("disk", VOLUME_SLOT, 0, store_older)], "OLD_STORE", ["BOOT:FAIL:OLD_STORE"], None),
    "among-others": ([("disk", VOLUME_SLOT, 0, among_others)], "", [CAPTURED], "disk"),
    "no-volume": (SPLIT, "", [], None),
    "separate": ([("volume", VOLUME_SLOT, None, volume), *SPLIT], "", [], "volume"),
}


def verdict(case: str, boot: dict, text: bytes) -> list[str]:
    """What is wrong with one boot. `boot` holds the lines, the acknowledged saves, the drives whose bytes
    changed and the drives that QEMU counted a write for."""
    _, reason, marks, target = CASES[case]
    stopped = reason in STOPS
    ends = [] if stopped or case in (HELD, SILENT) else ["WINDOW:CASE:PASS", "POWER:S5:WRITE"]
    # An NVMe disk hears that the power goes off, after the last process and before that happens.
    if ends and "NVME:INSTALLED" in marks:
        ends.insert(1, "NVME:STOPPED")
    writes = [target] if target else []
    expected = dict(
        refusals=[f"BOOT:DISK:REJECTED:{reason}"] if reason and not stopped else [], kernel=marks + ends,
        acks=[dict(count=1, object=0, length=len(text))] if target else [], changed=writes, written=writes,
        status="shutdown" if ends else None)
    if not reason:
        expected["loader"] = desktop.CASES["release"][1]
    return [f"{key}: {boot.get(key)}, expected {value}" for key, value in expected.items() if boot.get(key) != value]


def outside(path: Path, *excluded: tuple[int, int]) -> str:
    """Hash the disk except for ordered (first sector, sector count) ranges."""
    result = hashlib.sha256()
    with path.open("rb") as file:
        total, partial = divmod(file.seek(0, 2), SECTOR)
        if partial:
            raise ValueError("the disk has a partial sector")
        if any(count <= 0 for _, count in excluded):
            raise ValueError("invalid excluded disk range")
        cursor = 0
        for first, count in (*excluded, (total, 0)):
            if first < cursor or first + count > total:
                raise ValueError("invalid excluded disk range")
            while cursor < first:
                sectors = min(2048, first - cursor)
                result.update(install_disk._read(file, cursor, sectors))
                cursor += sectors
            cursor += count
    return result.hexdigest()


def partition_scope(data: tuple[int, int]) -> int:
    # The fixture creates a blank installed partition. Never let a header
    # written by the guest choose the bytes exempted from the outside hash.
    first, count = data
    return count - volume_disk.FIRST if first and count >= 64 * 2048 else SCOPE


def paged_note(file, data: tuple[int, int], previous: dict | None, text: bytes, torn: bool = False,
               cut: bool = False) -> dict:
    """Strict check of an installed note. A cut write may leave one torn root, until the next start writes it,
    and a part of the change in the unused place of a page, until that page changes again."""
    import volume_pages
    import volume_records

    v = volume_disk
    sectors = partition_scope(data)

    def read(first: int, count: int) -> bytes:
        if first < 0 or count <= 0 or first + count > sectors:
            raise ValueError("read outside the installed partition")
        return install_disk._read(file, data[0] + v.FIRST + first, count)

    # The private domains, their content and both extensions retain the v5 layout.
    fixed = read(0, v.VOLUME_SECTORS_V5)
    if any(fixed[v.TABLE_SECTORS * SECTOR:v.DATA_START * SECTOR]):
        raise ValueError("the former second table is not empty")
    copies = []
    for slot in range(2):
        base = 0 if slot == 0 else v.DATA_START + 512 * v.CHUNK_SECTORS
        raw = read(base, v.TABLE_SECTORS)
        table = [raw[i:i + SECTOR] for i in range(0, len(raw), SECTOR)]
        for index in range(v.TABLE_SECTORS, v.copy_sectors(v.V5)):
            at = v.address(slot, index) * SECTOR
            table.append(fixed[at:at + SECTOR])
        header = table[0][v.PROJECT_CLOCK_END:v.PROJECT_CLOCK_END + 36]
        try:
            copies.append((v.decode_table(slot, table, paged=True), header, table[2:18]))
        except ValueError:
            if not torn:
                raise
            torn = False  # Only one.
    *others, (current, header, root) = sorted(copies, key=lambda row: row[0]["generation"])
    for older, old_header, old_root in others:
        if (older["generation"] + 1 != current["generation"] or header[:24] != old_header[:24]
                or any(a > b for a, b in zip(older["clocks"], current["clocks"]))):
            raise ValueError("inconsistent partition roots")
        volume_pages.root_layout(sectors, older["generation"], old_header, old_root)
    cut_copies = previous.get("cut_copies", {}) if previous else {}
    pages, allocated, content, blocks = volume_pages.pages(
        read, sectors, current["generation"], header, root, power_cut=cut, cut_copies=cut_copies)
    objects = v.decode_contents(fixed, current, range(v.V5_OBJECTS))
    objects[:v.PER_DOMAIN] = volume_records.records(
        read, pages, allocated, content, blocks, current["clocks"][0], header[:16])
    note = objects[0]
    if (bytes.fromhex(note["versions"][0]["content_hex"]) != text or
            note["revision"] != (1 if previous is None else previous["objects"][0]["revision"] + 1)):
        raise ValueError("unexpected installed note or revision")
    state = check_commits(dict(generation=current["generation"], objects=objects), previous,
                          [dict(object=0, length=len(text), content_sum=v.fnv(text))])
    if previous is not None:
        old = previous["objects"][0]
        if (header[:16].hex() != previous["volume"] or state["generation"] <= previous["generation"]
                or note["created"] != old["created"] or note["modified"] <= old["modified"]
                or state["objects"][0]["versions"][1:] != old["versions"][:v.HISTORY]):
            raise ValueError("the installed volume, commit or retained history is inconsistent")
    state["volume"] = header[:16].hex()
    state["cut_copies"] = cut_copies
    return state


def volume_baseline(path: Path, data: tuple[int, int]) -> str:
    """Only the granted sectors after the reserved header may change."""
    first, count = data
    if first < 0 or count < volume_disk.FIRST + SCOPE or (first + count) * SECTOR > path.stat().st_size:
        raise ValueError("the volume does not fit the partition")
    return outside(path, (first + volume_disk.FIRST, partition_scope(data)))


def stored(path: Path, data: tuple[int, int], before: str, previous: dict | None, text: bytes,
           torn: bool = False, cut: bool = False) -> dict:
    """Check the saved note and every byte outside the volume."""
    if volume_baseline(path, data) != before:
        raise ValueError("a byte outside the volume changed")
    with path.open("rb") as file:
        if partition_scope(data) != SCOPE:
            return paged_note(file, data, previous, text, torn, cut)
        if data[0]:
            start = volume_disk.FIRST
            blank = volume_disk.empty_image_bytes(SCOPE)
            volume = install_disk._read(file, data[0] + start, SCOPE)
            raw = blank[:start * SECTOR] + volume + blank[(start + SCOPE) * SECTOR:]
        else:
            raw = install_disk._read(file, 0, volume_disk.image_sectors(SCOPE))
            if file.read(1):
                raise ValueError("unexpected bytes after the standalone volume")
    state = soak_check(raw, previous, [dict(object=0, length=len(text), content_sum=volume_disk.fnv(text))], SCOPE)
    if bytes.fromhex(state["objects"][0]["versions"][0]["content_hex"]) != text:
        raise ValueError("the stored text differs")
    return state


def files_ready(raw: bytes, screen: int = 1, *, identity: tuple[int, int] | None = None,
                after_generation: int = 0) -> dict | None:
    """Current non-content advisory, after INIT; never an ACK or a data oracle."""
    if not cold.product_ready(raw, viewer=True):
        return None
    normalised = cold.normalise_serial(raw)
    tail = normalised.rpartition(b"\n")[2]
    prefix = b"WINDOW:FILES:"
    if tail and (prefix.startswith(tail) or tail.startswith(prefix)):
        return None
    lines = normalised.split(b"\n")[:-1]
    fields = ("PID", "BINDING_EPOCH", "READY", "SCREEN", "PRESENTED_GENERATION")
    begin, end = prefix + b"SNAPSHOT:BEGIN", prefix + b"SNAPSHOT:END"
    current, last, start, last_start = None, None, 0, -1
    for position, line in enumerate(lines):
        if line == begin:
            if current is not None:
                return None
            current, start = {}, position
        elif line == end:
            if current is None or tuple(current) != fields or current["READY"] not in (0, 1):
                return None
            if current["READY"] and any(current[name] == 0 for name in fields if name != "READY"):
                return None
            if not current["READY"] and (current["SCREEN"] or current["PRESENTED_GENERATION"]):
                return None
            last, last_start, current = current, start, None
        elif line.startswith(prefix):
            field = re.fullmatch(rb"WINDOW:FILES:([A-Z_]+):([0-9]{20})", line)
            if current is None or field is None:
                return None
            name, value = field[1].decode(), int(field[2])
            if name not in fields or name in current or value >= 1 << 64:
                return None
            current[name] = value
        elif current is not None:
            return None
    latest_init = len(lines) - 1 - lines[::-1].index(b"WINDOW:INIT:SNAPSHOT:END")
    if (current is not None or last is None or last_start <= latest_init or last["READY"] != 1
            or last["SCREEN"] != screen or last["PRESENTED_GENERATION"] <= after_generation
            or identity is not None and (last["PID"], last["BINDING_EPOCH"]) != identity):
        return None
    return last


class Machine:
    """One start of QEMU, driven by the keyboard until it powers off."""

    def __init__(self, process, serial: Path, control, deadline: float):
        self.process, self.serial, self.control, self.deadline = process, serial, control, deadline
        # The same machine also drives installer and account tests. Only the
        # synthetic disk-layout desktop may produce a diagnostic frame.
        self.layout_diagnostics = False
        self.slow = False
        self.slow_stop = self.stuck_stop = False
        self.phase = "desktop readiness"

    def lines(self) -> bytes:
        return self.serial.read_bytes() if self.serial.exists() else b""

    def kernel(self) -> bytes:
        return desktop.split(self.lines())[1]

    def pause(self, seconds: float) -> None:
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            if self.process.poll() is not None or time.monotonic() > self.deadline:
                raise TimeoutError("QEMU ended or the deadline passed")
            time.sleep(0.05)

    def until(self, ready) -> None:
        while not ready():
            self.pause(0.1)

    def until_or_picture(self, ready, number: int) -> None:
        """Wait, and keep the screen of a layout desktop that is about to run out of time."""
        captured = False

        def seen():
            nonlocal captured
            if ready():
                return True
            # QMP shares the boot deadline. After timeout it is too late
            # to ask for a frame. Never send another key or grant more time.
            if self.layout_diagnostics and not captured and 0 < self.deadline - time.monotonic() <= 10:
                self.control.command("screendump", {"filename": f"pending-{number}.ppm"})
                captured = True
            return False

        self.until(seen)

    def keys(self, *codes: str) -> None:
        self.control.command("send-key", dict(keys=[dict(type="qcode", data=code) for code in codes],
                                              **{"hold-time": 30}))
        self.pause(0.25)

    def discard_at_shutdown(self) -> None:
        """Ask to shut down while Files keeps unsaved text on a slow disk, and discard that text."""
        self.slow_writes(8192)
        self.keys("z")
        self.pause(2)  # Files begins to keep it within a second.
        self.keys("f10")
        self.wait_files(3)
        if self.stuck_stop:
            self.slow_writes(1024)
        self.keys("tab")
        self.keys("ret")
        if self.stuck_stop:
            self.pause(75)  # The shutdown waits for a minute at most and then asks whether to go on.
            if b"WINDOW:CLEANUP" in self.kernel():
                raise ValueError("the disk was not slow enough to keep an app")
            self.keys("f10")

    def slow_writes(self, bytes_per_second: int) -> None:
        none = dict.fromkeys(("bps", "bps_rd", "iops", "iops_rd", "iops_wr"), 0)
        self.control.command("block_set_io_throttle", {"device": "disk", "bps_wr": bytes_per_second, **none})

    def wait_files(self, screen: int = 1, *, identity: tuple[int, int] | None = None,
                   after_generation: int = 0) -> dict:
        observed = None

        def ready():
            nonlocal observed
            observed = files_ready(self.kernel(), screen, identity=identity, after_generation=after_generation)
            return observed is not None

        self.until(ready)
        return observed

    def save(self, number: int, usable: bool = True) -> list[dict]:
        """The first start writes a note; the second finds it by name and adds a letter."""
        self.phase = "note entry" if number == 1 else "note search and edit"
        initial = None
        if usable:
            self.phase = "Files list and presentation readiness"
            initial = self.wait_files()
        self.phase = "note entry" if number == 1 else "note search and edit"
        if number == 1:
            self.keys("ret")
            if usable:
                self.phase = "new document editor presentation"
                self.wait_files(2, identity=(initial["PID"], initial["BINDING_EPOCH"]),
                                after_generation=initial["PRESENTED_GENERATION"])
                self.phase = "note entry"
            else:
                self.pause(1)
        else:
            self.keys("ctrl", "f")
        for char in "baryon":
            self.keys(char)
        if number > 1:
            self.pause(1)
            self.keys("ret")
            self.pause(1)
            self.keys("end")
            self.keys("x")
        # Resolve only an ambiguous prefix of the marker, not unrelated live lines.
        self.phase = "pre-save serial check"
        marker = b"SAVE:ACK:"
        before = self.kernel()
        while marker not in before:
            tail = cold.normalise_serial(before).rpartition(b"\n")[2]
            if not tail or not marker.startswith(tail):
                break
            self.pause(0.1)
            current = self.kernel()
            if not current.startswith(before):
                raise ValueError("the serial transcript changed before Ctrl+S")
            before = current
        else:
            raise ValueError("the desktop began acknowledging a save before Ctrl+S")
        self.phase = "Ctrl+S"
        if self.slow:
            busy(self)
        started_at = time.monotonic()
        self.keys("ctrl", "s")
        if usable:
            self.phase = "waiting for SAVE:ACK"
            self.until_or_picture(lambda: cold.product_acks(self.kernel()), number)
            if self.slow and time.monotonic() - started_at < 5:
                raise ValueError("the disk was not slow during the save")
        self.phase = "post-save serial check"
        self.pause(1 if usable else 5)  # Time for a write that must not come.
        saved = self.kernel()
        if not saved.startswith(before):
            raise ValueError("the serial transcript changed during the save")
        return cold.product_acks(saved)

    def save_and_shutdown(self, number: int, usable: bool = True) -> tuple[list[dict], str]:
        acks = self.save(number, usable)
        # F10 normally emits EXIT_SLOT. Finish the live checks before those exits.
        saved = self.kernel()
        while saved and not cold.normalise_serial(saved).endswith(b"\n"):
            self.pause(0.1)
            saved = self.kernel()
        if cold.product_acks(saved, final=True) != acks:
            raise ValueError("save acknowledgements changed before shutdown")
        self.phase = "F10 and S5 shutdown"
        asked = time.monotonic()
        if self.slow_stop:
            self.discard_at_shutdown()
        else:
            self.keys("f10")
        self.until_or_picture(lambda: b"POWER:S5:WRITE" in self.kernel() or b":FAIL" in self.kernel()
                              or not self.stuck_stop and NOT_CLOSED.search(self.kernel()), number)
        late = not_closed(self.kernel())
        if late and not self.stuck_stop:
            raise ValueError(f"the system cancelled the shutdown: {late} did not close in time")
        if self.stuck_stop and late != "Files":
            raise ValueError(f"the first request had to wait for Files only, not for {late or 'nothing'}")
        if self.slow_stop and time.monotonic() - asked < 5:
            raise ValueError("the disk was not slow enough to test the shutdown")
        if self.stuck_stop and b"WINDOW:APP_ENDED_AT_STOP:" not in self.kernel():
            raise ValueError("no app was left behind at the second request")
        self.pause(1)
        status = self.control.command("query-status")["status"]
        final = self.kernel()
        shutdown = cold.normalise_serial(final[len(saved):])
        if (not final.startswith(saved) or b"SAVE:ACK:" in shutdown
                or any(line and b"SAVE:ACK:".startswith(line) for line in shutdown.splitlines())):
            raise ValueError("save acknowledgements changed during shutdown")
        return acks, status


@contextlib.contextmanager
def started(directory: Path, number: int, drives, qemu: str, timeout: int, images=None, options="", *,
            devices=(), memory: str | None = None, base_env=None, computer: bool = False, ps2=True):
    """QEMU with these drives, ended at the latest when the block ends. `images` replaces the image of a drive,
    `options` belong to the last drive. The installer supplies its own target and TPM in `devices`.
    A `computer` has no random device."""
    log = directory / f"serial-{number}.txt"
    command = [qemu, "-L", ".", *desktop.net.machine_args("default"), "-nodefaults", "-display", "none",
               "-monitor", "none", "-serial", f"file:{log.name}", "-no-reboot", "-no-shutdown", "-nic", "none",
               "-qmp", "stdio", "-device", "VGA,vgamem_mb=4,romfile=VGA.rom,addr=0x2",
               "-drive", "if=pflash,unit=0,format=raw,readonly=on,file=OVMF_CODE.fd",
               "-drive", "if=pflash,unit=1,format=raw,file=OVMF_VARS.fd",
               "-object", "rng-random,id=rng0,filename=/dev/urandom",
               "-device", "virtio-rng-pci,rng=rng0,id=rng,addr=0x6,disable-legacy=on,max-bytes=1048576,period=1000"]
    if computer:
        desktop.net.as_computer(command)
    if not ps2:
        command[command.index("-machine") + 1] += ",i8042=off"
    if memory is not None:
        command[command.index("-m") + 1] = memory
    for name, slot, order, _ in drives:
        model, place = PLACES.get(slot) or ("virtio-blk-pci", f"addr={slot:#x}")
        if place == "bus=bridge":
            command += ["-device", "pcie-root-port,id=bridge,addr=0x9,chassis=1"]
        own = f"serial=BARYON-TEST-{name.upper()}" if model == "nvme" else "disable-legacy=on,num-queues=1,queue-size=8"
        image = (images or {}).get(name, f"if=none,id={name},format=raw,cache=writeback,file={name}.img")
        command += ["-drive", image,
                    "-device", f"{model},drive={name},id={name}blk,{place},{own}" + ("" if order is None else f",bootindex={order}")]
    command[-1] += options
    command.extend(devices)
    with (directory / f"stderr-{number}.txt").open("xb") as stderr:
        env = environment() if base_env is None else base_env
        process = subprocess.Popen(command, cwd=directory, env=env, stdin=subprocess.PIPE,
                                   stdout=subprocess.PIPE, stderr=stderr, bufsize=0)
        try:
            deadline = time.monotonic() + timeout
            machine = Machine(process, log, preview.QmpPipe(process, deadline), deadline)
            try:
                yield machine
                if computer:
                    desktop.net.check_sources(machine.lines(), True)
            except TimeoutError as error:
                if not machine.layout_diagnostics:
                    raise
                raise TimeoutError(f"start {number}, {machine.phase}: {error}") from error
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()


def silence(machine: Machine) -> None:
    """The loader has read the disk. From now on the disk needs hours for each request."""
    machine.until(lambda: b"BOOT:SIGNED:OK" in machine.lines())
    limits = dict.fromkeys(("bps_rd", "bps_wr", "iops", "iops_rd", "iops_wr"), 0)
    machine.control.command("block_set_io_throttle", {"device": "disk", "bps": 128, **limits})
    # The first request after a limit passes at once, so this one is not left to the kernel.
    machine.control.command("human-monitor-command", {"command-line": 'qemu-io disk "read -q 0 1M"'})


def busy(machine: Machine) -> None:
    """The disk still has 7 s of other work, so the next request waits that long. Then it is fast again."""
    limits = dict.fromkeys(("bps_rd", "bps_wr", "iops", "iops_rd", "iops_wr"), 0)
    machine.control.command("block_set_io_throttle", {"device": "disk", "bps": 8 << 20, **limits})
    reply = machine.control.command("human-monitor-command", {"command-line": 'qemu-io disk "read -q 0 56M"'})
    if reply:
        raise ValueError(f"the disk got no other work: {reply}")


def reason_shown(machine: Machine, code: str) -> None:
    """The kernel asks for a restart, where QEMU stops. The screen then holds nothing but
    the page with this code."""
    machine.until(lambda: b"POWER:RESET:WRITE" in machine.lines())
    machine.control.command("screendump", {"filename": "reason.ppm"})
    _, size, _, pixels = (machine.serial.parent / "reason.ppm").read_bytes().split(b"\n", 3)
    text = stop_page(int(size.split()[0]), pixels)
    if set(pixels) != {0, 255} or (text[0], text[4]) != ("BARYON OS DID NOT START.", code) or not text[1]:
        raise ValueError("the screen does not show why the disk did not start")


def written(machine: Machine, drives) -> list[str]:
    counters = {entry.get("device"): entry["stats"] for entry in machine.control.command("query-blockstats")}
    # A drive without a counter raises here: absence is no evidence of zero writes.
    return [name for name, *_ in drives if any(counters[name][key] for key in COUNTERS)]


def quit_now(machine: Machine) -> None:
    machine.control.command("quit")
    machine.process.wait(timeout=20)


def own_variables(variables: bytes) -> list[bytes]:
    """Every record of Baryon OS in the firmware variables, with its state. The firmware also writes its own."""
    records, at = [], -1
    while (at := variables.find(rpb.FLOOR_GUID, at + 1)) >= 0:
        start = at + 16 - rpb.VAR_HEADER
        name, data = struct.unpack_from("<II", variables, start + 36)
        records.append(variables[start:at + 16 + name + data])
    return records


def boot_registered(directory: Path, number: int, case: str, qemu: str, timeout: int) -> dict:
    """The computer knows this TPM, as after an installation. The start changes neither the TPM nor what
    Baryon OS keeps in the firmware."""
    swtpm, tpm, firmware_file = run_tpm.swtpm(), run_tpm.fresh_state(), directory / "OVMF_VARS.fd"
    facts = tpm_seed.seed(*swtpm, tpm, "update-provisioned")
    firmware_file.write_bytes(desktop.registered((b"", firmware_file.read_bytes()), tpm)[1])
    variables = own_variables(firmware_file.read_bytes())
    with run_tpm.backend({}, tpm) as control:
        result = boot(directory, number, case, qemu, timeout, tpm_args(control, directory))
    if not variables or own_variables(firmware_file.read_bytes()) != variables:
        raise ValueError("the start changed the firmware variables of Baryon OS")
    if tpm_seed.snapshot(*swtpm, tpm) != facts:
        raise ValueError("the start changed the TPM")
    return result


def boot(directory: Path, number: int, case: str, qemu: str, timeout: int, devices=()) -> dict:
    """One start and power-off. Every wait has the same deadline."""
    drives, reason, _, target = CASES[case]
    before = {name: digest(directory / f"{name}.img") for name, *_ in drives}
    result = dict(acks=[], status=None)
    images = None
    if UNREADABLE in drives:
        # If only the first header fails, OVMF rewrites it from the backup during discovery.
        # Fail both reads so that even a firmware repair cannot mask a write by the loader.
        faults = "".join(f",inject-error.{index}.{option}"
                         for index, sector in enumerate((1, SIZE // SECTOR - 1))
                         for option in ("event=none", "iotype=read", f"sector={sector}", "errno=5"))
        images = {"other": "driver=blkdebug,if=none,id=other,rerror=report,image.driver=raw,"
                  "image.file.driver=file,image.file.filename=other.img" + faults}
    usb = case == "usb-switch"
    devices = USB_SWITCH if usb else physical() if case == HELD else devices
    with started(directory, number, drives, qemu, timeout, images=images, devices=devices,
                 ps2=not usb) as machine:
        machine.layout_diagnostics = True
        machine.slow = case == SLOW
        machine.slow_stop = case == SLOW_STOP or case == STUCK_STOP and number == 1
        machine.stuck_stop = case == STUCK_STOP and number == 1
        if reason in STOPS:
            machine.phase = "loader refusal"
            machine.until(lambda: f"BOOT:FAIL:{reason}".encode() in machine.lines())
        elif case == HELD:  # Outside a virtual machine the session needs a TPM, which this case does not have.
            machine.phase = "the refusal of the kernel"
            machine.until(lambda: MISMATCH.encode() in machine.lines())
        elif case == SILENT:
            machine.phase = "a disk that does not answer"
            silence(machine)
            reason_shown(machine, "NVME_START_TIME")
        else:
            machine.until(lambda: cold.product_ready(machine.kernel(), viewer=True))
        machine.pause(5)  # Time for a write that must not come.
        if reason not in STOPS and case not in (HELD, SILENT):
            result["acks"], result["status"] = machine.save_and_shutdown(number, bool(target))
        machine.phase = "write counters and quit"
        result["written"] = written(machine, drives)
        quit_now(machine)
    if case == HELD:
        untouched((directory / "trace.txt").read_text(encoding="ascii"))
    if usb and "usb_xhci_stop" not in (directory / "trace.txt").read_text(encoding="ascii").splitlines()[-1]:
        raise ValueError("the USB controller still ran when the computer turned off")
    raw = (directory / f"serial-{number}.txt").read_bytes()
    result["loader"] = desktop.split(raw)[0]
    if reason in STOPS:
        rpb.screen(result["loader"], False, raw.decode("ascii", "replace"))
        if desktop.SIGNED in raw:
            raise ValueError(f"the loader started a system after {reason}")
    result["refusals"] = [line for line in result["loader"] if line.startswith("BOOT:DISK")]
    result["kernel"] = [line.decode("ascii", "replace") for line in raw.replace(b"\r", b"").splitlines()
                        if line.startswith(tuple(prefix.encode() for prefix in KERNEL_LINES))]
    result["changed"] = [name for name in before if digest(directory / f"{name}.img") != before[name]]
    return result


def prepare(directory: Path, roms: tuple[Path, Path]) -> None:
    """The firmware files that every start uses."""
    for source, name in zip((firmware()[0], *roms, rpb.OUT / "desktop-release/OVMF_VARS.fd"),
                            ("OVMF_CODE.fd", "bios-256k.bin", "VGA.rom", "OVMF_VARS.fd")):
        shutil.copyfile(source, directory / name)


def run(case: str, directory: Path, roms: tuple[Path, Path], qemu: str, timeout: int, report: dict) -> None:
    drives, _, _, target = CASES[case]
    prepare(directory, roms)
    data = {name: make(directory / f"{name}.img") for name, _, _, make in drives}
    if target:
        path = directory / f"{target}.img"
        before = volume_baseline(path, data[target])
    state = None
    for number, text in enumerate((b"baryon", b"baryonx") if target else (b"",), 1):
        try:
            start = boot_registered if case == OLDER else boot
            result = report[f"boot{number}"] = start(directory, number, case, qemu, timeout)
        except TimeoutError:
            # QEMU has stopped. A missing or partial frame must never mask the timeout.
            if target:
                with contextlib.suppress(Exception):
                    frame = directory / f"pending-{number}.ppm"
                    (directory / "failed-screen.png").write_bytes(encode_png(frame.read_bytes()))
            raise
        if problems := verdict(case, result, text):
            raise ValueError(f"start {number}: {'; '.join(problems)}")
        if target:
            # A stop that leaves an app behind can interrupt a write, as a power cut does.
            state = stored(path, data[target], before, state, text,
                           torn=case == STUCK_STOP and number == 1, cut=case == STUCK_STOP and number == 1)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--case", action="append", choices=CASES, help="default: all")
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--timeout", type=int, default=240)
    parser.add_argument("--jobs", type=int, default=1, help="cases side by side; each has its own machine and files")
    args = parser.parse_args()
    frozen = source_hash()
    qemu = shutil.which("qemu-system-x86_64", path=environment()["PATH"])
    if not qemu:
        raise RuntimeError("qemu-system-x86_64 not found")
    release = json.loads((rpb.OUT / "desktop-release.json").read_text(encoding="utf-8"))
    if release["passed"] is not True or release["source_sha256"] != frozen:
        raise ValueError("no passed release case of this source")

    def attempt(case: str) -> bool:
        directory = rpb.OUT / f"layout-{case}-{uuid.uuid4().hex[:8]}"
        directory.mkdir()
        report = dict(schema_version=1, case=case, source_sha256=frozen, passed=False)
        try:
            run(case, directory, (args.bios_rom, args.vga_rom), qemu, args.timeout, report)
            if source_hash() != frozen:
                raise ValueError("the source changed during the run")
            report["passed"] = True
        except Exception as error:
            report["error"] = report_error(error)
        (rpb.OUT / f"layout-{case}.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
        print(f"layout {case}: passed={report['passed']} {report.get('error', '')}", flush=True)
        return report["passed"]

    with ThreadPoolExecutor(args.jobs) as pool:
        return int(not all(list(pool.map(attempt, args.case or CASES))))


if __name__ == "__main__":
    sys.exit(main())
