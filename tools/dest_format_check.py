"""Host-side pass rule of the S09 R5 `dest-format` stage (S09-R5-DEST-FORMAT.md 6-7).

Judges the stage's serial output and the disk-1 image before and after the run,
independently of the Rust service: the image goes through the
`destination_disk` oracle's mount rule, and the bytes outside the two catalog
copies are compared with the blank input. `check_kernel` judges the lines the
kernel profile counts itself (`DEST:IO:*`, `DEST:HANDLES:*`, note section 5).
"""
from __future__ import annotations

import re
import struct
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import destination_disk as dd  # noqa: E402

# Deterministic test destination ID (O4 (c) option (b)). The service's
# test-dest-id feature writes these 16 bytes; this copy is deliberately
# independent of the Rust source.
TEST_ID = b"DEST-TEST-ONLY\x00\x01"
assert len(TEST_ID) == dd.ID
# Disk-1 scope of the profile (note section 5): canaries on both sides.
SCOPE_FIRST, SCOPE_SECTORS, DISK_SECTORS = 4, 2040, 2048
EXPECTED = {"DEST:CATALOG:SEQ=": 1, "DEST:ENTRIES=": 0, "DEST:NEXT_FREE=": dd.DATA_START, "DEST:DENIALS=": 0}
FLAGS = ("DEST:ID:TEST-ONLY", "DEST:CASE:dest-format:PASS", "DEST:CASE:dest-grant-once:PASS",
         "DEST:CASE:dest-export:PASS")
# Kernel-counted evidence (note section 5). READS: the blank check reads all
# 2040 scope sectors and the mount check the 16-sector catalog area, each
# sector as four 128-byte broker reads: (2040 + 16) * 4. ORDER, one nibble per
# operation: FLUSH, copy A sectors 0-3, FLUSH, copy B sectors 4-7, FLUSH.
# Masks: block READ|WRITE|FLUSH; control RECV/SEND; reply SEND/RECV.
KERNEL = {"DEST:IO:READS=": (SCOPE_SECTORS + 16) * 4, "DEST:IO:WRITES=": 8, "DEST:IO:FLUSHES=": 3,
          "DEST:IO:ORDER=": 0xF0123F4567F, "DEST:HANDLES:SERVICE:BLOCK=": 97,
          "DEST:HANDLES:SERVICE:CONTROL=": 2, "DEST:HANDLES:SERVICE:REPLY=": 1,
          "DEST:HANDLES:DRIVER:CONTROL=": 1, "DEST:HANDLES:DRIVER:REPLY=": 2,
          "DEST:HANDLES:SERVICE:COUNT=": 3, "DEST:HANDLES:DRIVER:COUNT=": 2,
          "DEST:HANDLES:ESCAPE_PROBES=": 14}
# Ring-3 values the kernel prints under its own labels (D4, B R2 on #840): the
# service's and the dialog's report words, not kernel counts.
REPORTED = {"DEST:FORMATTED=": SCOPE_SECTORS, "DEST:DIALOG:FORMATTED=": SCOPE_SECTORS,
            "DEST:DIALOG:ENTRIES=": 0, "DEST:DIALOG:NEXT_FREE=": dd.DATA_START}


def markers(stdout: str) -> tuple[dict[str, int], set[str]]:
    """Numbered `DEST:` lines and bare flag lines; a repeated numbered line is refused."""
    numbers, flags = {}, set()
    for line in stdout.splitlines():
        line = line.strip()
        match = re.fullmatch(r"(DEST:[A-Z0-9_:]+=)([0-9]+)", line)
        if match:
            if match.group(1) in numbers:
                raise ValueError(f"duplicate evidence {match.group(1)}")
            numbers[match.group(1)] = int(match.group(2))
        elif line in FLAGS:
            flags.add(line)
    return numbers, flags


def check_output(stdout: str, exit_code: int, case: str = "dest-format") -> list[str]:
    failures = [] if exit_code == 33 else [f"raw exit {exit_code}, not 33"]
    numbers, flags = markers(stdout)
    failures += [f"{key} is {numbers.get(key)}, expected {want}"
                 for key, want in EXPECTED.items() if numbers.get(key) != want]
    failures += [f"missing {flag}" for flag in (FLAGS[0], f"DEST:CASE:{case}:PASS") if flag not in flags]
    return failures


def _compare(stdout: str, expected: dict[str, int]) -> list[str]:
    numbers, _ = markers(stdout)
    return [f"{key} is {numbers.get(key)}, expected {want}"
            for key, want in expected.items() if numbers.get(key) != want]


def check_kernel(stdout: str) -> list[str]:
    return _compare(stdout, KERNEL)


def check_reported(stdout: str) -> list[str]:
    return _compare(stdout, REPORTED)


def check_image(before: bytes, after: bytes) -> list[str]:
    S = dd.SECTOR
    if len(before) != DISK_SECTORS * S or len(after) != len(before):
        return [f"image size {len(after)} / {len(before)}, expected {DISK_SECTORS * S}"]
    lo, hi = SCOPE_FIRST * S, (SCOPE_FIRST + SCOPE_SECTORS) * S
    # 2.6: FORMAT needs an all-zero scope; a reused image would pass unchanged.
    failures = [] if dd._zero(before[lo:hi]) else ["input scope not blank before FORMAT"]
    if after[:lo] != before[:lo] or after[hi:] != before[hi:]:
        failures.append("canary sectors outside the scope changed")
    scope = after[lo:hi]
    result = dd.mount(scope[:dd.AREA], SCOPE_SECTORS)
    if result["state"] != "mounted":
        return failures + [f"mount state {result['state']}, expected mounted"]
    catalog = result["catalog"]
    want = {"sequence": 1, "entries": [], "next_free": dd.DATA_START, "next_entry_id": 1,
            "formatted_sectors": SCOPE_SECTORS, "destination_id": TEST_ID.hex()}
    failures += [f"catalog {key} is {catalog.get(key)!r}, expected {value!r}"
                 for key, value in want.items() if catalog.get(key) != value]
    if scope[:dd.COPY] != scope[dd.COPY:2 * dd.COPY]:
        failures.append("catalog copies A and B differ")
    if not dd._zero(scope[2 * dd.COPY:dd.AREA]):
        failures.append("reserved scope sectors 8-15 not zero")
    if scope[dd.AREA:] != before[lo + dd.AREA:hi]:
        failures.append("scope sectors from 16 changed")
    return failures


# N32 (S09-DESTINATION-SERVICE.md 2.1): the kernel census after both dest
# exits. BEFORE is the growth just after the grant (one block object, five
# handles, SG2); every held round after the exits must show no growth.
GRANT = {"DEST:GRANT:BEFORE:OBJECTS=": 1, "DEST:GRANT:BEFORE:HANDLES=": 5, "DEST:GRANT:OBJECTS=": 0,
         "DEST:GRANT:NODES=": 0, "DEST:GRANT:HANDLES=": 0}
# Census rounds after both exits: at least the eight held ones (M5 restarts need three).
GRANT_ROUNDS = 8


def check_grant_once(stdout: str, exit_code: int, before: bytes, after: bytes) -> list[str]:
    """dest-grant-once: the dest-format pass rule plus the N32 census."""
    problems = (check_output(stdout, exit_code, "dest-grant-once") + check_kernel(stdout)
                + check_reported(stdout) + check_image(before, after) + _compare(stdout, GRANT))
    numbers, _ = markers(stdout)
    if numbers.get("DEST:GRANT:ROUNDS=", 0) < GRANT_ROUNDS:
        problems.append(f"DEST:GRANT:ROUNDS= is {numbers.get('DEST:GRANT:ROUNDS=')}, expected >= {GRANT_ROUNDS}")
    if not numbers.get("DEST:GRANT:BEFORE:NODES="):
        problems.append("DEST:GRANT:BEFORE:NODES= missing or 0: the census saw no grant")
    return problems


def check_loss(case: str, stdout: str, exit_code: int, before: bytes, after: bytes) -> list[str]:
    """Independent host rule for the two TEST-only facility-loss profiles."""
    if case not in ("dest-format-revoke", "dest-format-closed"):
        raise ValueError(f"unknown facility-loss case {case}")
    problems = [] if exit_code == 33 else [f"raw exit {exit_code}, expected 33"]
    lines = stdout.splitlines()
    marker = f"DEST:CASE:{case}:PASS"
    if lines.count(marker) != 1:
        problems.append(f"{marker} count {lines.count(marker)}, expected 1")
    if after != before:
        problems.append("disk 1 changed after read-only facility-loss request")
    negative = lambda code: code & ((1 << 64) - 1)
    common = {"DEST:IO:READS=": 64, "DEST:IO:WRITES=": 0,
              "DEST:IO:FLUSHES=": 1, "DEST:IO:ORDER=": 0xF,
              "DEST:IO:SERVICE_REPLIES=": 1,
              "DEST:IO:DIALOG_SENDS=": 1 if case.endswith("revoke") else 3,
              "DEST:FACILITY:AFTER_LOSS=": 0 if case.endswith("revoke") else 2,
              "DEST:FACILITY:SEND_FIRST=": 0 if case.endswith("revoke") else negative(-9),
              "DEST:FACILITY:SEND_SECOND=": 0 if case.endswith("revoke") else negative(-9),
              "DEST:FACILITY:SEND_COUNT=": 0 if case.endswith("revoke") else 2,
              "DEST:FACILITY:KERNEL_CODE=": negative(-10 if case.endswith("revoke") else -9)}
    if case.endswith("closed"):
        common.update({"DEST:FACILITY:PROBE_CODE=": negative(-9),
                       "DEST:FACILITY:TRANSITIONS=": 1,
                       "DEST:FACILITY:LAST_STATUS=": negative(-5),
                       "DEST:FACILITY:HANDLED=": 3,
                       "DEST:FACILITY:LATCHED=": 1})
    else:
        common.update({"DEST:FACILITY:PROBE_CODE=": 0,
                       "DEST:FACILITY:TRANSITIONS=": 0,
                       "DEST:FACILITY:LAST_STATUS=": negative(-19),
                       "DEST:FACILITY:HANDLED=": 1,
                       "DEST:FACILITY:LATCHED=": 0})
    problems += _compare(stdout, common)
    return problems


# S09 R5 dest-export (S09-DESTINATION-SERVICE.md 4.3, 7): the label the
# test-only portal gives its one entry, and the destination wire's APPEND bound.
EXPORT_LABEL = b"dest-export"
APPEND_BYTES = 160
# Rights masks of the 4.3 grant (SEND 1, RECV 2, TRANSFER 8, REVOKE 16;
# BLOCK_READ 1): service RECV on lanes 1-3 and SEND on the portal's reply
# endpoint; dialog SEND|TRANSFER|REVOKE on each lane and SEND on the hand-over
# endpoint; portal RECV on its two endpoints, SEND on the volume ingress, RECV
# on its volume reply endpoint and, after the hand-over, SEND on lane 1; the
# volume service BLOCK_READ only; four portal handles at the grant.
EXPORT_HANDLES = {"DEST:HANDLES:SERVICE:BLOCK=": 97, "DEST:HANDLES:SERVICE:CONTROL=": 2,
                  "DEST:HANDLES:SERVICE:REPLY=": 1, "DEST:HANDLES:DRIVER:CONTROL=": 1,
                  "DEST:HANDLES:DRIVER:REPLY=": 2, "DEST:HANDLES:SERVICE:COUNT=": 7,
                  "DEST:HANDLES:DRIVER:COUNT=": 6, "DEST:HANDLES:SERVICE:LANE1=": 2,
                  "DEST:HANDLES:SERVICE:LANE2=": 2, "DEST:HANDLES:SERVICE:LANE3=": 2,
                  "DEST:HANDLES:SERVICE:PORTAL_REPLY=": 1, "DEST:HANDLES:DRIVER:LANE1=": 25,
                  "DEST:HANDLES:DRIVER:LANE2=": 25, "DEST:HANDLES:DRIVER:LANE3=": 25,
                  "DEST:HANDLES:DRIVER:HANDOVER=": 1, "DEST:HANDLES:PORTAL:REPLY=": 2,
                  "DEST:HANDLES:PORTAL:HANDOVER=": 2, "DEST:HANDLES:PORTAL:VOLUME_SEND=": 1,
                  "DEST:HANDLES:PORTAL:VOLUME_REPLY=": 2, "DEST:HANDLES:VOLUME:BLOCK=": 1,
                  "DEST:HANDLES:PORTAL:COUNT=": 4, "DEST:HANDLES:PORTAL:LANE=": 1}


# Refused (process, handle value) probes of the 4.3 reach matrix: four
# processes times 22 values, less the 57 pairs that name a live handle.
EXPORT_PROBES = 31


def export_order(target: int) -> tuple[int, int]:
    """The two order words of dest-export: FORMAT as in dest-format, then the
    one data run (D), FLUSH, the target catalog copy, FLUSH, the other copy,
    FLUSH (2.7); `target` is the first sector of the copy written first."""
    other = 4 - target
    nibbles = ([0xF, 0, 1, 2, 3, 0xF, 4, 5, 6, 7, 0xF, 0xD, 0xF] + list(range(target, target + 4))
               + [0xF] + list(range(other, other + 4)) + [0xF])
    pack = lambda part: sum(n << 4 * (len(part) - 1 - i) for i, n in enumerate(part))
    return pack(nibbles[:16]), pack(nibbles[16:])


def check_export(stdout: str, exit_code: int, before: bytes, after: bytes, reference: bytes | None) -> list[str]:
    """dest-export: the portal's sealed entry holds exactly the archive the
    export stage stored on disk 0, the catalog records it as the one entry,
    and every kernel count matches the 4.3 grant and the 2.7 commit order."""
    if not reference:
        return ["no reference archive from the export stage"]
    length, sectors = len(reference), -(-len(reference) // dd.SECTOR)
    appends = -(-length // APPEND_BYTES)
    problems = [] if exit_code == 33 else [f"raw exit {exit_code}, not 33"]
    numbers, flags = markers(stdout)
    problems += [f"missing {flag}" for flag in (FLAGS[0], "DEST:CASE:dest-export:PASS") if flag not in flags]
    trailer = struct.unpack("<Q", reference[-8:])[0]
    want = {"DEST:CATALOG:SEQ=": 2, "DEST:ENTRIES=": 1, "DEST:NEXT_FREE=": dd.DATA_START + sectors,
            "DEST:DENIALS=": 0, "DEST:FORMATTED=": SCOPE_SECTORS, "DEST:DIALOG:FORMATTED=": SCOPE_SECTORS,
            "DEST:DIALOG:ENTRIES=": 1, "DEST:DIALOG:NEXT_FREE=": dd.DATA_START + sectors,
            "DEST:IO:WRITES=": 16 + sectors, "DEST:IO:FLUSHES=": 6, "DEST:IO:DATA_SECTORS=": sectors,
            # dest-format's reads plus the SEAL readback of the data run (2.7).
            "DEST:IO:READS=": (SCOPE_SECTORS + 16 + sectors) * 4, "DEST:HANDLES:ESCAPE_PROBES=": EXPORT_PROBES,
            "DEST:IO:SERVICE_REPLIES=": 5, "DEST:IO:DIALOG_SENDS=": 5, "DEST:IO:HANDOVERS=": 1,
            "DEST:IO:PORTAL_REPLIES=": 2 + appends, "DEST:IO:PORTAL_LANE_SENDS=": 2 + appends,
            "DEST:EXPORT:ENTRY=": 1, "DEST:EXPORT:LENGTH=": length, "DEST:EXPORT:TRAILER=": trailer,
            **EXPORT_HANDLES}
    problems += [f"{key} is {numbers.get(key)}, expected {value}"
                 for key, value in want.items() if numbers.get(key) != value]
    order = (numbers.get("DEST:IO:ORDER="), numbers.get("DEST:IO:ORDER2="))
    if order not in (export_order(0), export_order(4)):
        problems.append(f"write order {order} is not FORMAT, data, target copy, other copy")
    if not numbers.get("DEST:IO:PORTAL_VOLUME_SENDS="):
        problems.append("the portal sent no volume request")
    if len(before) != DISK_SECTORS * dd.SECTOR or len(after) != len(before):
        return problems + [f"image size {len(after)} / {len(before)}"]
    lo, hi = SCOPE_FIRST * dd.SECTOR, (SCOPE_FIRST + SCOPE_SECTORS) * dd.SECTOR
    if not dd._zero(before[lo:hi]):
        problems.append("input scope not blank before FORMAT")
    if after[:lo] != before[:lo] or after[hi:] != before[hi:]:
        problems.append("canary sectors outside the scope changed")
    scope = after[lo:hi]
    result = dd.mount(scope[:dd.AREA], SCOPE_SECTORS)
    if result["state"] != "mounted":
        return problems + [f"mount state {result['state']}, expected mounted"]
    catalog = result["catalog"]
    record = {"id": 1, "first": dd.DATA_START, "length": length, "sectors": sectors,
              "end": dd.DATA_START + sectors, "trailer": trailer, "sealed_sequence": 2,
              "label": EXPORT_LABEL.hex()}
    expected = {"sequence": 2, "entries": [record], "next_free": dd.DATA_START + sectors, "next_entry_id": 2,
                "formatted_sectors": SCOPE_SECTORS, "destination_id": TEST_ID.hex()}
    problems += [f"catalog {key} is {catalog.get(key)!r}, expected {value!r}"
                 for key, value in expected.items() if catalog.get(key) != value]
    if scope[:dd.COPY] != scope[dd.COPY:2 * dd.COPY]:
        problems.append("catalog copies A and B differ")
    if not dd._zero(scope[2 * dd.COPY:dd.AREA]):
        problems.append("reserved scope sectors 8-15 not zero")
    extent = scope[dd.AREA:dd.AREA + sectors * dd.SECTOR]
    if extent[:length] != reference:
        problems.append("the extent differs from the export stage's archive")
    if not dd._zero(extent[length:]):
        problems.append("extent tail padding is not zero")
    if scope[dd.AREA + sectors * dd.SECTOR:] != before[lo + dd.AREA + sectors * dd.SECTOR:hi]:
        problems.append("scope sectors past the extent changed")
    return problems


if __name__ == "__main__":
    import argparse
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("serial", type=Path)
    parser.add_argument("exit_code", type=int)
    parser.add_argument("--case", choices=("dest-format", "dest-grant-once", "dest-export"), default="dest-format")
    parser.add_argument("--reference", type=Path, help="dest-export: the archive the export stage stored")
    args = parser.parse_args()
    serial = args.serial.read_text(errors="replace")
    before, after = args.before.read_bytes(), args.after.read_bytes()
    if args.case == "dest-grant-once":
        problems = check_grant_once(serial, args.exit_code, before, after)
    elif args.case == "dest-export":
        reference = args.reference.read_bytes() if args.reference else None
        problems = check_export(serial, args.exit_code, before, after, reference)
    else:
        problems = (check_output(serial, args.exit_code) + check_kernel(serial) + check_reported(serial)
                    + check_image(before, after))
    for problem in problems:
        print(f"FAIL {problem}")
    print(f"DEST:CASE:{args.case}:HOST-CHECK:" + ("FAIL" if problems else "PASS"))
    sys.exit(1 if problems else 0)
