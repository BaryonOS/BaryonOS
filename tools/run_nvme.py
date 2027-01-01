#!/usr/bin/env python3
"""Issue 1755 QEMU runner: the kernel drives an emulated NVMe disk without a process.

One case per disposable guest, all with the kernel feature native-nvme-probe. The disk sits
on bus 0 or behind a root port and has sectors of 512 or 4096 bytes. The firmware starts the
controller first, and the kernel reports that it found the controller running. With two
controllers the kernel must refuse both before selecting either one.

The cases intel- and amd- have an IOMMU and a USB keyboard beside the disk. Then the kernel
gives the disk its own pages only. USB starts before the disk at the even places and after it
at the odd ones. ENDS says how each trial ends: with a disk that reaches for other memory, which
is then closed for good, with one that loses its pages, or with an orderly stop. The keyboard
works afterwards, except where the IOMMU itself failed.

Oracles independent of the kernel's own report:
- the exact serial lines after the single EBS handoff and raw exit 33;
- the image after the run, byte for byte: the test pattern, the cleared synthetic token and
  nothing else changed. A refused disk is unchanged as a whole.

Scope: QEMU emulator and synthetic images only, never a physical disk. A flush is accepted by
QEMU; this shows nothing about a power cut. The IOMMU is that of QEMU, so its cases show the
rules of the kernel and not those of real hardware.
"""
from __future__ import annotations

import argparse
from datetime import datetime, timezone
import json
import re
import shutil
import struct
import subprocess
import time
import uuid
import zlib
from concurrent.futures import ThreadPoolExecutor

from run import intel_iommu
from common import BUILD, ROOT, environment, firmware, save_json, sha256, source_hash
from install_disk import INBOX_MANIFEST, TOKEN_MAGIC
from evidence_paths import qemu_report_command, report_error
from run_hda import FINAL, LIMIT_US, LONGEST, check_sound, recording
from run_virtio_snd import (BOOT, END, FAILURES, QEMU_SERIES, audiodev, bounded, check_firmware_unchanged,
                            check_output_bound, fixture_machine, qemu_path, run_bounded, stage_firmware)

FEATURE = "native-nvme-probe"
# The same trial with USB kept off, as in a trial installation. It has a build of its own and one case.
USB_OFF = f"{FEATURE}-usb-off"
NO_INTEL, INTEL = "ACPI:UNAVAILABLE:NO_DMAR", "ACPI:DISCOVERY:MCFG_DMAR"
DISK_BYTES = 192 << 20
GUID = b"synthetic-disk-1"
FIRST = 4096
# Only an inbox sector, not an installed system. First 512 bytes of a 4096-byte sector.
TOKEN = (2048 + INBOX_MANIFEST) * 512
BRIDGE_DEPTH = 8
# Place number of the kernel's table: device on bus 0, behind a root port, bytes per sector.
PLACES = ((4, False, 512), (5, False, 4096), (6, True, 512), (7, True, 4096))
PASSING = {"bus-512": 0, "bus-4096": 1, "port-512": 2, "port-4096": 3, "flush-error": 2}
# With an IOMMU before the disk and USB: the place, and what the disk does at the end. It writes (w)
# or reads (r) memory of the kernel, writes (o) its own page that it may only read, reads (n) an
# address without a page, writes (W) or reads (R) a page of USB, loses its pages while it works (a),
# or stops in order (c). With t it starts well, and only the second page of a read is not its own:
# then nothing but the fault that the IOMMU recorded can close the disk. With I it reaches only its own pages, but
# sends an interrupt that names an entry of the table. QEMU lets interrupts of the old form pass, whatever the
# kernel sets, so those are not tried here. The AMD unit of QEMU does refuse the old form, without a record for the
# kernel: the disk goes on, and QEMU itself says that it refused each kind of interrupt. With N two other devices send interrupts, which ends the disk and USB when
# a record of them is lost. With x the unit does not
# confirm a command for the disk in time, which ends the disk, USB and every later device. With p the port above the
# disk loses its check of the numbers before a restart. That ends the disk and USB, or changes nothing for a disk
# without USB beside it. On Intel it first loses its
# pages and gets them back, except as in (a). With b the firmware takes the USB controller back while the disk relies
# on it, which ends both at the next restart of the disk. With i the firmware turns its interrupts on while the disk
# has nothing to do. With f it takes the controller back during its reset, before USB works. With m USB never
# started, and its controller may reach memory again, which ends the disk.
# With q another port of bus 0, which the kernel closed, is opened again, and that ends both.
ENDS = {f"{name}-{place}-{end}": (at, letter) for name in ("intel", "amd")
        for place, at, end, letter in (
            ("bus-512", 0, "write", "w"), ("bus-4096", 1, "read", "r"), ("bus-512", 0, "own-page", "o"),
            ("bus-4096", 1, "no-page", "n"), ("bus-512", 0, "usb-write", "W"), ("bus-4096", 1, "usb-write", "W"),
            ("bus-512", 0, "usb-read", "R"), ("bus-4096", 1, "usb-read", "R"), ("bus-512", 0, "stop", "c"),
            ("bus-4096", 1, "stop", "c"), ("bus-512", 0, "later", "t"), ("bus-4096", 1, "later", "t"),
            ("bus-512", 0, "unconfirmed", "x"), ("bus-4096", 1, "unconfirmed", "x"))}
# Behind a bridge the AMD unit of QEMU 11.2 records a fault with bus 0, so there it cannot close the disk.
ENDS |= {"intel-port-512-write": (2, "w"), "intel-port-4096-no-page": (3, "n"),
         "amd-port-512-stop": (2, "c"), "amd-port-4096-stop": (3, "c"),
         "intel-port-512-lost": (2, "p"), "intel-port-4096-lost": (3, "p"), "intel-port-4096-no-check": (3, "c"),
         "intel-port-512-usb-write": (2, "W"), "intel-port-4096-usb-read": (3, "R"),
         "intel-port-512-processor": (2, "p"), "intel-port-512-usb-card": (2, "c"),
         "intel-bus-512-interrupt": (0, "I"),
         "intel-port-512-interrupt": (2, "I"), "intel-bus-512-neighbour": (0, "N"),
         "intel-bus-4096-neighbour": (1, "N"), "intel-bus-512-forbidden": (0, "c"),
         "intel-bus-4096-forbidden": (1, "c"),
         "intel-bus-512-reserved": (0, "c"), "intel-bus-4096-reserved": (1, "b"),
         "intel-port-512-reserved": (2, "b"), "intel-port-4096-reserved": (3, "c"),
         "intel-bus-512-idle-reserved": (0, "i"), "intel-bus-512-in-reset-reserved": (0, "f"),
         "intel-bus-512-held-reset-reserved": (0, "f"),
         "intel-port-4096-no-check-reserved": (3, "m"),
         "intel-bus-512-others": (0, "q"), "amd-bus-4096-others": (1, "c"),
         "amd-bus-512-asked-absent": (0, "c"), "amd-port-4096-asked-absent": (3, "c"),
         # QEMU 11.2 records each refused access on AMD. The kernel asks the unit to record none for a refused device,
         # so a QEMU that follows that needs other ends for these four. That is no fault of the kernel.
         "amd-bus-512-withheld": (0, "a"), "amd-bus-4096-withheld": (1, "a"),
         "amd-bus-512-interrupt": (0, "I"), "amd-bus-4096-interrupt": (1, "I")}
# USB is never started, and nothing reserves memory for it. When its controller may reach memory again, the disk closes.
KEPT_OFF = "intel-bus-512-kept-off"
ENDS[KEPT_OFF] = (0, "m")
# A sound card beside the disk and USB, in a build of its own. With h it plays, or reaches for memory of the kernel and
# the IOMMU does not record that. With H it does record it, and then the disk and USB end: a neighbour fills the one
# record of QEMU after every tick of the sound, so one more fault is a lost record.
BESIDE = "native-hda-beside"
SOUND = {"intel-bus-512-sound": (0, "h"), "intel-bus-4096-sound": (1, "h"), "intel-bus-512-sound-astray": (0, "h"),
         "intel-bus-4096-sound-astray": (1, "h"), "intel-bus-512-sound-recorded": (0, "H"),
         "intel-bus-4096-sound-recorded": (1, "H"), "intel-bus-512-sound-no-memory": (0, "h"),
         "intel-bus-4096-sound-stays-on": (1, "h"), "intel-bus-512-sound-fault": (0, "h"),
         "intel-bus-4096-sound-power-off": (1, "h"), "intel-bus-512-sound-restart": (0, "h")}
# The test devices that choose what the card or the computer does: as in run_hda.py, but from place 20 on.
SOUND_MARKS = {"sound": (), "astray": (11, 23), "recorded": (11, 23, 20), "no-memory": (30,),
               "stays-on": (24,), "fault": (25,), "power-off": (26,), "restart": (28,)}
# The computer ends halfway the sound, with the exit code of QEMU.
SOUND_ENDS = {"fault": 35, "power-off": 0, "restart": 0}
ENDS |= SOUND
BUILDS = {KEPT_OFF: USB_OFF} | dict.fromkeys(SOUND, BESIDE)
KINDS = ("data 0x0", "data 0x400", "data 0x500", "data 0x700")  # ordinary, NMI, INIT, old controller
# Here the IOMMU has no table for interrupts. The disk and USB still work, and the start reports it.
OPEN_INTERRUPTS = "intel-bus-4096-stop"
IOMMU = {case: at for case, (at, _) in ENDS.items()}
PASSING |= IOMMU
# This port cannot check the numbers in requests.
NO_CHECK = ("intel-port-4096-no-check", "intel-port-4096-no-check-reserved")
# Behind a port that checks, USB still stays off: the processor is not of Intel, or USB is on a card behind a port.
NOT_TRUSTED = ("intel-port-512-processor", "intel-port-512-usb-card")
# The queue of the unit does not answer, so the unit serves neither the disk nor USB.
NO_ANSWER = {"intel-bus-512-no-answer": 0, "intel-bus-4096-no-answer": 1}
IOMMU |= NO_ANSWER
# Memory is reserved for the USB controller. The kernel cannot show that the firmware gave it away, so the disk stays
# closed: the firmware keeps it, there is no register that tells (QEMU as it is), or the processor is not of Intel.
KEPT = {"intel-bus-512-silent": 0, "intel-port-4096-silent": 3, "intel-port-512-untold": 2, "intel-bus-4096-untold": 1,
        "intel-port-512-unbuilt": 2}
IOMMU |= KEPT
# Another port of bus 0 does not close, so neither the disk nor USB gets an entry.
STAYS_OPEN = {"intel-bus-512-stays-open": 0, "intel-port-4096-stays-open": 3}
IOMMU |= STAYS_OPEN
# On AMD the firmware asks that the disk, or the port above it, can still reach some memory. The disk then stays closed.
ASKED = {"amd-bus-4096-asked-disk": 1, "amd-port-512-asked-port": 2}
IOMMU |= ASKED
LAST = 6144 * 512
REFUSED = ("other-controller", "other-disk", "other-size", "other-sectors", "damaged-table", "no-table")
CASES = (*PASSING, *REFUSED, *NO_ANSWER, *KEPT, *STAYS_OPEN, *ASKED, "no-device", "two-disks")
SILENT = "HDA:SILENT:"
VARIABLE = (SILENT, "HDA:LONGEST_US:", "HANDOVER:MS:", "USB:PAGES:", "USB:FIRMWARE:STATUS:")
# The firmware takes the USB controller back while it is reset. Neither USB nor the disk works then.
IN_RESET = "intel-bus-512-in-reset-reserved"
# The same, but the disk is ready and in use before that reset ends.
HELD_RESET = "intel-bus-512-held-reset-reserved"
READY = "USB:READY"


def crc(data: bytes) -> int:
    return zlib.crc32(data)


def table(size: int, sector: int, guid: bytes) -> dict[int, bytes]:
    """Protective MBR and both partition tables without partitions, by byte offset."""
    last = size // sector - 1
    entries = bytes(16384)
    span = len(entries) // sector

    def header(own: int, other: int, first_entry: int) -> bytes:
        fields = [b"EFI PART", 0x10000, 92, 0, 0, own, other, 2 + span, last - span - 1, guid, first_entry, 128, 128,
                  crc(entries)]
        fields[3] = crc(struct.pack("<8sIIIIQQQQ16sQIII", *fields))
        return struct.pack("<8sIIIIQQQQ16sQIII", *fields).ljust(sector, b"\0")

    protective = bytes(446) + struct.pack("<8BII", 0, 0, 2, 0, 0xEE, 0xFF, 0xFF, 0xFF, 1, min(last, 0xFFFFFFFF))
    return {0: protective.ljust(510, b"\0") + b"\x55\xaa", sector: header(1, last, 2), 2 * sector: entries,
            (last - span) * sector: entries, last * sector: header(last, 1, last - span)}


def place(case: str) -> int:
    # Every refused disk is behind a root port with a 512-byte record, so the port and the disk close again.
    return (PASSING | NO_ANSWER | KEPT | STAYS_OPEN | ASKED).get(case, 2)


def image(case: str) -> bytes:
    """The image before the run. Bytes outside the tables are not zero, so that a stray write shows."""
    sector = 4096 if case == "other-sectors" else PLACES[place(case)][2]
    size = DISK_BYTES * 2 if case == "other-size" else DISK_BYTES
    data = bytearray(b"\xa5" * size)
    guid = b"synthetic-disk-2" if case == "other-disk" else GUID
    for offset, part in table(size, sector, guid).items():
        data[offset:offset + len(part)] = part
    # The firmware repairs one table from the other, so both headers are damaged.
    for header in (sector, size - sector):
        if case == "damaged-table":
            data[header + 40] ^= 1
        elif case == "no-table":
            data[header:header + 8] = bytes(8)
    data[TOKEN:TOKEN + 512] = TOKEN_MAGIC + bytes(range(32)) + bytes(464)
    if case in ENDS:
        data[LAST:LAST + 512] = ENDS[case][1].encode().ljust(512, b"\0")
    return bytes(data)


def pattern(sector: int, round_: int) -> bytes:
    return bytes((sector * 31 & 0xFF) ^ (at & 0xFF) ^ round_ for at in range(512))


def expected_image(case: str, before: bytes) -> bytes:
    if case not in PASSING or case in (IN_RESET, HELD_RESET):
        return before
    after = bytearray(before)
    for first, count, round_ in ((FIRST, 16, 1), (FIRST + 3, 1, 2), (FIRST + 6, 4, 3), (FIRST + 16, 1, 4)):
        for sector in range(first, first + count):
            after[sector * 512:(sector + 1) * 512] = pattern(sector, round_)
    if plays(case):
        # Written halfway the sound and not flushed.
        after[(FIRST + 20) * 512:(FIRST + 21) * 512] = pattern(FIRST + 20, 5)
    after[TOKEN:TOKEN + 512] = bytes(512)
    return bytes(after)


def expected_lines(case: str) -> list[str]:
    if case not in CASES:
        raise ValueError("unknown NVMe case")
    if case == "no-device":
        return ["NVME:BEGIN", "NVME:ABSENT"]
    if case == "two-disks":
        return ["NVME:BEGIN", f"NVME:SCAN:LIMIT:{BRIDGE_DEPTH:016x}",
                "NVME:SCAN:SKIPPED:0000000000000001", "NVME:REFUSED:MULTIPLE"]
    lines = ["NVME:BEGIN", f"NVME:PLACE:{place(case)}", *start(case)]
    if case in (*NO_ANSWER, *KEPT, *STAYS_OPEN, *ASKED):
        return [*lines, "NVME:REFUSED:ISOLATION"]
    lines.append("NVME:FOUND:RUNNING")
    if case == IN_RESET:
        return [*lines, *taken_back(owner=True), "USB:STOPPED:0000000000000017", "USB:SUPPORT:U0", "NVME:REFUSED:FAULT"]
    if case == HELD_RESET:
        return [*lines, "NVME:IDENTITY:OK", "NVME:READY", *taken_back(owner=True), "USB:STOPPED:0000000000000017",
                "USB:SUPPORT:U0", "NVME:FIRMWARE:BOTH_CLOSED", "NVME:CLOSED"]
    if case == "other-controller":
        return lines + ["NVME:IDENTITY:MISMATCH", "NVME:REFUSED:OTHER_DISK"]
    if case in REFUSED:
        return lines + ["NVME:REFUSED:OTHER_DISK"]
    flush = "UNKNOWN" if case == "flush-error" else "OK"
    lines += ["NVME:IDENTITY:OK", "NVME:READY", "NVME:TRANSFER:OK", f"NVME:FLUSH:{flush}",
              "NVME:IDENTITY:OK", "NVME:RESTART:SAME_DISK", "NVME:TOKEN:ERASED"]
    if case in IOMMU:
        if case.startswith("intel-"):
            lines += ["NVME:WITHHELD:NO_ANSWER", "NVME:IDENTITY:OK", "NVME:RESTART:SAME_DISK"]
        lines += ["NVME:IDENTITY:OK"] * (ENDS[case][1] == "t")
        if ENDS[case][1] == "m":
            return [*lines, *taken_back(register=case != KEPT_OFF), "NVME:FIRMWARE:BOTH_CLOSED", "NVME:CLOSED"]
        if ENDS[case][1] in "bi":
            back = taken_back(owner=ENDS[case][1] == "b", interrupts=ENDS[case][1] == "i")
            return [*lines, "NVME:USB_BESIDE:OK", *back, "USB:STOPPED:0000000000000017",
                    "USB:SUPPORT:U0", "USB:OFF", "NVME:FIRMWARE:BOTH_CLOSED", "NVME:CLOSED"]
        if ENDS[case][1] == "q":
            return [*lines, "NVME:USB_BESIDE:OK", "IOMMU:DISK:OTHER_PORTS:OPEN", "USB:STOPPED:0000000000000017",
                    "USB:SUPPORT:U0", "USB:OFF", "NVME:PORTS:BOTH_CLOSED", "NVME:CLOSED"]
        if ENDS[case][1] == "p" and keyboard(case):
            return [*lines, "NVME:USB_BESIDE:OK", "IOMMU:DISK:PORTS:LOST:0000000000000006",
                    "USB:STOPPED:0000000000000017", "USB:SUPPORT:U0", "USB:OFF", "NVME:PORTS:BOTH_CLOSED",
                    "NVME:CLOSED"]
        if ENDS[case][1] == "p":
            again = ["NVME:IDENTITY:OK", "NVME:RESTART:SAME_DISK"]
            lines += ["IOMMU:DISK:PORTS:LOST:0000000000000006", *again, *again]
        # An AMD IOMMU also records what a device without pages does, and that closes the disk.
        if ENDS[case][1] == "x":
            return [*lines, "NVME:USB_BESIDE:OK", "USB:STOPPED:0000000000000006", "USB:SUPPORT:U0",
                    "USB:OFF", "NVME:UNIT:REFUSES_ALL", "NVME:CLOSED"]
        if ENDS[case][1] == "N":
            return [*lines, "NVME:USB_BESIDE:OK", "NVME:NEIGHBOUR:REFUSED", "USB:STOPPED:0000000000000006",
                    "USB:SUPPORT:U0", "USB:OFF", "NVME:NEIGHBOUR:STOPS_ALL", "NVME:CLOSED"]
        if case in SOUND:
            lines += ["NVME:USB_BESIDE:OK", *sound(case)]
            if variant(case) in SOUND_ENDS:
                return lines
            if ENDS[case][1] == "H":
                return [*lines, "USB:STOPPED:0000000000000006", "USB:SUPPORT:U0", "USB:OFF", "NVME:NEIGHBOUR:STOPS_ALL",
                        "NVME:CLOSED"]
            return [*lines, "NVME:SOUND_BESIDE:OK", "NVME:STOPPED:NO_ACCESS", "NVME:USB_BESIDE:OK", "NVME:CLOSED"]
        if case.endswith("-interrupt") and case.startswith("amd-"):
            lines += [*["NVME:IDENTITY:OK", "NVME:RESTART:SAME_DISK"] * len(KINDS), "NVME:INTERRUPT:SENT", "NVME:STOPPED:NO_ACCESS"]
            return [*lines, "NVME:USB_BESIDE:OK", "NVME:CLOSED"]
        lines.append({"a": "NVME:WITHHELD:STOPPED", "c": "NVME:STOPPED:NO_ACCESS", "p": "NVME:STOPPED:NO_ACCESS"}.get(
            ENDS[case][1], "NVME:OUTSIDE:STOPPED"))
        lines += ["NVME:USB_BESIDE:OK"] * keyboard(case)
    return [*lines, "NVME:CLOSED"]


def variant(case: str) -> str:
    """What the card or the computer does in a case with sound."""
    return case.split("-sound-")[1] if "-sound-" in case else "sound"


def plays(case: str) -> bool:
    return case in SOUND and variant(case) in ("sound", "stays-on", *SOUND_ENDS)


def sound(case: str) -> list[str]:
    if variant(case) == "no-memory":
        return []
    if plays(case):
        lines = ["HDA:READY", "HDA:OUTPUT:LINE"]
        if variant(case) == "fault":
            return [*lines, "HDA:FAULT", "M2:FAIL:KERNEL_EXCEPTION", "HDA:CUT"]
        if variant(case) in SOUND_ENDS:
            return [*lines, "HDA:CUT", "NVME:SHUT_DOWN:IN_SILENCE"]
        return [*lines, f"HDA:PLAYED:{200:016x}", f"HDA:STARVED:{0:016x}", f"HDA:LATE:{0:016x}",
                "HDA:STOP:NOT_CONFIRMED" if variant(case) == "stays-on" else "HDA:STOPPED", "HDA:CLOSED"]
    return [f"HDA:ASTRAY:{'RECORDED' if ENDS[case][1] == 'H' else 'REFUSED'}", "HDA:CLOSED"]


def taken_back(owner: bool = False, interrupts: bool = False, register: bool = True) -> list[str]:
    """The report on a controller that the firmware owns again, that interrupts it, or that only reaches memory."""
    return ["USB:TAKEN_BACK", f"USB:FIRMWARE:OWNER:{(0x1000401 | owner << 16) * register:016x}",
            f"USB:FIRMWARE:INTERRUPTS:{interrupts:016x}"]


def works(case: str) -> bool:
    return keyboard(case) and case not in (IN_RESET, HELD_RESET, *ASKED)


def keyboard(case: str) -> bool:
    """USB works beside a disk on bus 0, and on Intel beside one behind a port that checks the numbers."""
    return (case in IOMMU and case not in (*NO_ANSWER, *KEPT, *STAYS_OPEN, *NO_CHECK, *NOT_TRUSTED, KEPT_OFF)
            and not case.startswith("amd-port"))


def interrupts(case: str) -> str:
    return "OPEN:HARDWARE" if case == OPEN_INTERRUPTS else "OPEN:FIRMWARE" if case.endswith("forbidden") else "CLOSED"


def start(case: str) -> list[str]:
    """The disk and USB, in the order of the place. The first of them turns an Intel IOMMU on."""
    before = []
    if case in NO_ANSWER:
        # The first of them finds it out. The unit is then used up for the other.
        usb, disk = [(("0000000000000006", "U0"), "5"), (("0000000000000013", "U6"), "b")][place(case)]
        usb = [f"USB:UNAVAILABLE:{usb[0]}", f"USB:SUPPORT:{usb[1]}"]
        disk = [f"IOMMU:DISK:REFUSED:{disk:0>16}"]
    elif case not in IOMMU:
        usb = ["USB:UNAVAILABLE:0000000000000001", "USB:SUPPORT:U9"]
        disk = ["IOMMU:DISK:ABSENT"]
    else:
        usb = ["USB:STARTED"] if keyboard(case) else ["USB:UNAVAILABLE:0000000000000016", "USB:SUPPORT:U10"]
        usb = ["USB:KEPT_OFF"] * (case == KEPT_OFF) + usb
        disk = ["IOMMU:DISK:CONTAINED"]
        ports = ["IOMMU:DISK:PORTS:UNCHECKED:0000000000000005" if case in NO_CHECK else "IOMMU:DISK:PORTS:CHECKED"]
        if PLACES[place(case)][1]:
            before = ports
        if case in (*KEPT, *ASKED):
            disk = ["IOMMU:DISK:REFUSED:0000000000000000"]
        elif case in STAYS_OPEN:
            disk = []
        elif case.startswith("intel-"):
            first = usb if keyboard(case) and place(case) % 2 == 0 else disk
            first[:0] = [f"IOMMU:INTERRUPTS:{interrupts(case)}",
                         "IOMMU:LEVELS:0000000000000003"]
    if case in KEPT:
        before.insert(0, f"USB:NOT_RELEASED:{15 if case.endswith('unbuilt') else 8:016x}")
    elif case.endswith("reserved"):
        before.insert(0, "USB:RELEASED")
    if case.endswith("others") or case in (*NO_CHECK, NOT_TRUSTED[1]):
        before.append(f"IOMMU:DISK:OTHER_PORTS:CLOSED:{1:016x}")
    if case in STAYS_OPEN:
        before.append("IOMMU:DISK:OTHER_PORTS:NOT_CLOSED")
    # Two other devices sent interrupts while USB waited for its reset and before the disk had its pages.
    early = ["NVME:NEIGHBOUR:EARLY"] * (case == "intel-bus-512-neighbour")
    after = ["HDA:BEGIN", "HDA:REFUSED:ISOLATION" if variant(case) == "no-memory" else "HDA:CONTAINED"] * (case in SOUND)
    return [*before, *disk, *usb, *after] if place(case) % 2 else [*before, *usb, *early, *disk, *after]


def without_pauses(heard: bytes, stdout: str) -> tuple[bytes, int]:
    """The recording without whole silent periods between the sound, no more of them than the kernel counted."""
    counted = [int(line.removeprefix(SILENT), 16) for line in stdout.splitlines() if line.startswith(SILENT)]
    period, whole = bytes(1920), heard.rstrip(b"\0")
    at, pauses = len(heard) - len(heard.lstrip(b"\0")) & ~3, 0
    result = heard[:at]
    while at < len(whole):
        part = heard[at:at + len(period)]
        pauses += part == period
        result += part * (part != period)
        at += len(period)
    if len(counted) != 1 or pauses > counted[0]:
        raise ValueError(f"{pauses} pauses in the sound, and the kernel counted {counted}")
    return result + heard[at:], pauses


def check_refused(trace: str, sender: int) -> None:
    """The disk sent every kind of interrupt, and QEMU let none of them through."""
    sent = [part for part in trace.split("amdvi_ir_remap_msi_req ")[1:] if re.search(rf"devid {sender:#x}\b", part)]
    for kind in KINDS:
        if not any(re.search(rf"{kind}\b", part) for part in sent):
            raise ValueError(f"the disk sent no interrupt with {kind}")
    for part in sent:
        if "->" in part or not re.search("amdvi_ir_(target_abort|err) ", part):
            raise ValueError("QEMU did not refuse an interrupt of the disk")


def check_serial(case: str, stdout: str, raw_exit, timed_out: bool) -> None:
    end = variant(case) if case in SOUND else ""
    wanted = SOUND_ENDS.get(end, 33)
    if timed_out or raw_exit != wanted:
        raise ValueError(f"raw exit {raw_exit} (timed_out={timed_out}), expected {wanted}")
    lines = stdout.splitlines()
    longest = [int(line.removeprefix(LONGEST), 16) for line in lines if line.startswith(LONGEST)]
    if len(longest) != (plays(case) and end not in SOUND_ENDS) or any(time > LIMIT_US for time in longest):
        raise ValueError(f"a tick of the sound took too long, or its time is missing: {longest}")
    if end != "fault" and any(marker in line for line in lines for marker in FAILURES):
        raise ValueError("failure marker present")
    if lines.count(BOOT[0]) != 1:
        raise ValueError("missing or repeated EBS handoff")
    start = lines.index(BOOT[0])
    if any(line.startswith("NVME:") for line in lines[:start]):
        raise ValueError("NVME marker before the kernel handoff")
    lines = [line for line in lines[start:] if not line.startswith(VARIABLE)]
    # The keyboard answers at a moment of its own.
    if lines.count(READY) != works(case):
        raise ValueError("the keyboard was not found exactly once, or without USB")
    lines = [line for line in lines if line != READY]
    boot = [INTEL if line == NO_INTEL and case.startswith("intel-") else line for line in BOOT]
    expected = [*boot, *expected_lines(case), *([] if end in SOUND_ENDS else END)]
    if end in FINAL:
        # What follows is the text of the power-off or the restart itself, up to the write that does it.
        rest = lines[len(expected):]
        lines = lines[:len(expected)]
        if rest.count(FINAL[end]) != 1 or not all(line.startswith(FINAL[end].removesuffix("WRITE")) for line in rest):
            raise ValueError(f"unexpected lines at the end: {rest}")
    if lines != expected:
        raise ValueError(f"unexpected lines after the handoff: {lines}")


def qemu_arguments(case: str, qemu: str, rel: str, machine: str) -> list[str]:
    intel = case.startswith("intel-") and case not in (NOT_TRUSTED[0], "intel-port-512-unbuilt")
    args = [qemu, "-machine", f"{machine},accel=tcg", "-cpu", "max" + ",vendor=GenuineIntel" * intel, "-m", "512M",
            "-smp", "1",
            "-nodefaults", "-no-user-config", "-display", "none", "-monitor", "none", "-serial", "stdio",
            "-no-reboot", "-nic", "none", "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
            "-drive", f"if=pflash,format=raw,unit=0,readonly=on,file={rel}/OVMF_CODE.fd",
            "-drive", f"if=pflash,format=raw,unit=1,file={rel}/OVMF_VARS.fd",
            "-drive", f"if=none,id=boot,format=raw,readonly=on,file=fat:{rel}/esp",
            "-device", "virtio-blk-pci,drive=boot,bootindex=0,addr=0x3"]
    if case == "no-device":
        return args
    if case in IOMMU:
        args += ["-device", "amd-iommu,dma-remap=on" if case.startswith("amd-")
                 else intel_iommu(interrupts=case != OPEN_INTERRUPTS),
                 *(["-device", "pcie-root-port,id=card,chassis=3,addr=0x9"] * (case == NOT_TRUSTED[1])),
                 "-device", f"qemu-xhci,id=xhci,{'bus=card' if case == NOT_TRUSTED[1] else 'addr=0x9'},p2=2,p3=0", "-device", "usb-kbd,bus=xhci.0,port=1,usb_version=1"]
        if ENDS.get(case, (0, ""))[1] == "N":
            args += ["-device", "edu,addr=0xb", "-device", "edu,addr=0xc"]
        if case.endswith(("others", "stays-open")):
            args += ["-device", "pcie-root-port,id=other,chassis=5,addr=0x8", "-device", "edu,bus=other"]
        if case in SOUND:
            # An instruction takes a fixed time. A read of the disk does not: on a busy computer the sound can pause.
            args += ["-icount", "shift=3,sleep=off", *audiodev(rel), "-device", "ich9-intel-hda,id=hda,addr=0x1b",
                     "-device", "hda-output,bus=hda.0,audiodev=snd0"]
            args += [item for at in SOUND_MARKS[variant(case)] for item in ("-device", f"edu,addr={at:#x}")]
        args += ["-trace", "amdvi_ir_*"] * (case.startswith("amd-") and case.endswith("-interrupt"))
        # The kernel of the trial reads these places: firmware that forbids the table, a queue without an answer.
        args += [item for name, at in (("forbidden", 13), ("no-answer", 14), ("reserved", 15), ("silent", 16),
                                         ("untold", 17), ("unbuilt", 15), ("in-reset-reserved", 18), ("held-reset-reserved", 20),
                                         ("stays-open", 19), ("asked-absent", 22), ("asked-disk", 23), ("asked-port", 23))
                 if case.endswith(name)
                 for item in ("-device", f"edu,addr={at:#x}")]
    device, port, sector = PLACES[place(case)]
    sector = 4096 if case == "other-sectors" else sector
    if case == "flush-error":
        # Only the first flush after the kernel's writes fails; the firmware sends none.
        args += ["-blockdev", json.dumps({"driver": "blkdebug", "node-name": "medium", "image": {
            "driver": "file", "filename": f"{rel}/disk.img"}, "inject-error": [
                {"event": "none", "iotype": "flush", "errno": 5, "once": True}]})]
    else:
        args += ["-blockdev", json.dumps({"driver": "file", "node-name": "medium", "filename": f"{rel}/disk.img"})]
    # A place in the boot order makes the firmware start the controller.
    args += ["-blockdev", json.dumps({"driver": "raw", "node-name": "disk", "file": "medium"})]
    where = f"addr={device:#x}"
    if port:
        kind = "ioh3420" if case in NO_CHECK else "pcie-root-port"
        # This port has no registers in memory. With firmware that turns the other devices off, the kernel then
        # cannot tell where those of the disk end, and does not ask the port. A second port shows the end.
        args += ["-device", "pcie-root-port,id=end,chassis=4,addr=0xa"] * (case in NO_CHECK)
        args += ["-device", f"{kind},id=above,chassis=1,addr={device:#x}"]
        where = "bus=above"
    if case == "two-disks":
        args += ["-drive", f"if=none,id=other,format=raw,file={rel}/other.img",
                 "-device", "nvme,serial=synthetic2,drive=other,bootindex=2,addr=0x4"]
        # A root port, a PCIe bridge and BRIDGE_DEPTH - 2 PCI bridges leave
        # no room for an endpoint within MAX_PATH. Skipping the last bus must
        # not mask the two controllers already found on the shorter paths.
        args += ["-device", "pcie-root-port,id=extra,chassis=2,addr=0xa",
                 "-device", "pcie-pci-bridge,id=p0,bus=extra"]
        for i in range(1, BRIDGE_DEPTH - 1):
            args += ["-device", f"pci-bridge,id=p{i},bus=p{i - 1},chassis_nr={10 + i}"]
    name = "synthetic2" if case == "other-controller" else "synthetic"
    return args + ["-device", f"nvme,serial={name},drive=disk,bootindex=1,{where},"
                              f"logical_block_size={sector},physical_block_size={sector}"]


def run_case(case: str, timeout: int) -> dict:
    if case not in CASES or not 0 < timeout <= 240:
        raise ValueError("unknown NVMe case or invalid timeout")
    machine = fixture_machine()
    if not BUILD.resolve().is_relative_to(ROOT.resolve()):
        raise ValueError("NOS_BUILD_DIR must be inside the checkout for QEMU runs")
    qemu_path(BUILD.resolve().relative_to(ROOT.resolve()).as_posix())
    frozen = source_hash()
    manifest_path = BUILD / "manifest.json"
    manifest_hash = sha256(manifest_path)
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    feature = BUILDS.get(case, FEATURE)
    if (manifest.get("kernel_feature") != feature or manifest.get("loader_feature") is not None
            or manifest.get("source_fingerprint_version") != 3 or manifest.get("source_sha256") != frozen):
        raise ValueError(f"build {feature} from the current source first")
    env = environment()
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if not qemu:
        raise RuntimeError("qemu-system-x86_64 not found")
    version = subprocess.run([qemu, "--version"], env=env, capture_output=True, text=True,
                             timeout=30, check=True).stdout.strip()
    if not version.startswith(QEMU_SERIES):
        raise RuntimeError(f"fixture pinned to the QEMU series that it was tried with, found {version!r}")
    code, variables = firmware()
    run_dir = BUILD / "run" / f"nvme-{case}-{uuid.uuid4().hex[:10]}"
    run_dir.mkdir(parents=True)
    shutil.copytree(BUILD / "esp", run_dir / "esp")
    for name, key in (("esp/kernel.elf", "kernel"), ("esp/EFI/BOOT/BOOTX64.EFI", "loader")):
        if sha256(run_dir / name) != manifest[key]["sha256"]:
            raise ValueError(f"snapshotted {name} does not match the build manifest")
    firmware_hashes = stage_firmware(run_dir, code, variables)
    disk, before = run_dir / "disk.img", b""
    if case != "no-device":
        before = image(case)
        disk.write_bytes(before)
    other = run_dir / "other.img"
    if case == "two-disks":
        other.write_bytes(before)
    rel = run_dir.relative_to(ROOT).as_posix()
    args = qemu_arguments(case, qemu, rel, machine)
    started, start = datetime.now(timezone.utc).isoformat(), time.monotonic()
    rc, out, err, timed_out, stats = run_bounded(args, env, timeout=timeout)
    duration = time.monotonic() - start
    stdout, stderr = bounded(out), bounded(err)
    (run_dir / "serial.txt").write_text(stdout, encoding="utf-8")
    (run_dir / "stderr.txt").write_text(stderr, encoding="utf-8")
    report = dict(schema_version=1, task="issue-1755", case=case, kernel_feature=feature, started_utc=started,
                  duration_s=round(duration, 3), timeout_s=timeout, timed_out=timed_out, raw_qemu_exit=rc,
                  command=qemu_report_command(args), qemu_version=version, qemu_machine=machine,
                  source_fingerprint_version=3, source_sha256=frozen, manifest_sha256=manifest_hash,
                  kernel_sha256=manifest["kernel"]["sha256"], loader_sha256=manifest["loader"]["sha256"],
                  run_directory=rel, **firmware_hashes, **stats,
                  scope="Emulated NVMe disk with a synthetic image, driven by the kernel alone. No process, "
                        "physical disk or power cut. The cases with an IOMMU show the isolation of the emulator only",
                  stdout=stdout, stderr=stderr, passed=False)
    try:
        check_output_bound(out, err)
        check_firmware_unchanged(run_dir, firmware_hashes)
        if case != "no-device":
            report["disk_sha256"] = sha256(disk)
        if case == "two-disks":
            report["other_sha256"] = sha256(other)
            if other.read_bytes() != before:
                raise ValueError("the second disk changed without a unique target")
        check_serial(case, stdout, rc, timed_out)
        if "-trace" in args:
            check_refused(stderr, PLACES[place(case)][0] << 3)
        if case in SOUND:
            wav = run_dir / "out.wav"
            heard = recording(wav.read_bytes()) if wav.exists() and wav.stat().st_size else b""
            if plays(case):
                heard, report["pauses"] = without_pauses(heard, stdout)
            report["sound"] = check_sound(
                "astray" if not plays(case) else variant(case) if variant(case) in SOUND_ENDS else "normal", heard)
        if case != "no-device" and disk.read_bytes() != expected_image(case, before):
            raise ValueError("the image does not hold exactly the expected sectors")
        if source_hash() != frozen or sha256(manifest_path) != manifest_hash:
            raise ValueError("source or manifest changed during the run")
        report["passed"] = True
        disk.unlink(missing_ok=True)
        if case == "two-disks":
            other.unlink()
    except Exception as error:
        report["error"] = report_error(error, root=ROOT, build=BUILD)
    save_json(run_dir / "result.json", report)
    save_json(BUILD / f"nvme-{case}-report.json", report)
    print(f"NVMe {case}: passed={report['passed']} raw={rc} duration={duration:.1f}s {rel}")
    if "error" in report:
        print(report["error"])
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--case", choices=CASES, action="append", help=f"default: every case of the build {FEATURE}")
    parser.add_argument("--timeout", type=int, default=120)
    arguments = parser.parse_args()
    cases = dict.fromkeys(arguments.case or (case for case in CASES if case not in BUILDS))
    # Each case has its own directory and a guest with one processor. Three leave one of a hosted runner's four free.
    with ThreadPoolExecutor(3) as pool:
        results = list(pool.map(lambda case: run_case(case, arguments.timeout), cases))
    # At the end once more: the output filter of CI keeps the last lines and left the failed case out.
    for result in results:
        if not result["passed"]:
            print(f"NVMe {result['case']} failed: {result['error']}")
    raise SystemExit(0 if all(result["passed"] for result in results) else 1)
