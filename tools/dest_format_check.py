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
import volume_archive  # noqa: E402

# Deterministic test destination ID (O4 (c) option (b)). The service's
# test-dest-id feature writes these 16 bytes; this copy is deliberately
# independent of the Rust source.
TEST_ID = b"DEST-TEST-ONLY\x00\x01"
assert len(TEST_ID) == dd.ID
# Disk-1 scope of the profile (note section 5): canaries on both sides.
SCOPE_FIRST, SCOPE_SECTORS, DISK_SECTORS = 4, 2040, 2048
EXPECTED = {"DEST:CATALOG:SEQ=": 1, "DEST:ENTRIES=": 0, "DEST:NEXT_FREE=": dd.DATA_START, "DEST:DENIALS=": 0}
FLAGS = ("DEST:ID:TEST-ONLY", "DEST:CASE:dest-format:PASS", "DEST:CASE:dest-grant-once:PASS",
         "DEST:CASE:dest-export:PASS", "DEST:CASE:dest-export-tail:PASS", "DEST:CASE:dest-export-2:PASS",
         "DEST:CASE:dest-restore:PASS", "DEST:CASE:dest-verify:PASS",
         "DEST:CASE:dest-full:PASS", "DEST:CASE:dest-full-verify:PASS")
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
    """Numbered `DEST:` lines and bare flag lines, each at most once."""
    numbers, flags = {}, set()
    for line in stdout.splitlines():
        line = line.strip()
        match = re.fullmatch(r"(DEST:[A-Z0-9_:]+=)([0-9]+)", line)
        if match:
            if match.group(1) in numbers:
                raise ValueError(f"duplicate evidence {match.group(1)}")
            numbers[match.group(1)] = int(match.group(2))
        elif line in FLAGS:
            if line in flags:
                raise ValueError(f"duplicate evidence {line}")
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
# test-only portal gives its one entry, and the destination wire's APPEND/READ bound.
EXPORT_LABEL = b"dest-export"
WIRE_DATA = 160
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

# R4 N19/N20: the portal counts refused probes and the kernel counts the volume's Access replies.
VOLUME_REFUSALS = {"DEST:PORTAL:VOLUME_REFUSALS=": 3, "DEST:IO:VOLUME_ACCESS_REPLIES=": 3}


# dest-export-tail (case 40): the portal's own refusal count and the kernel's
# count of the service's Access replies to it (BIND, APPEND, CREATE while
# bound, INFO after UNBIND). Of the five foreign handle values (mask bits 0-4:
# control lane, lanes 2 and 3, volume domain-1 ingress and reply) the control
# lane and the domain-1 reply name no portal handle in this boot and are probed
# at ring 3; the kernel skips the three that alias a portal handle (its
# DEST_ESCAPE reach check covers those objects). Probes: those two, eight
# missing-right refusals before the upload, five after SEAL. The tail adds the
# dialog's UNBIND to the control exchanges. N22 adds a dialog lane INFO
# before hand-over, one denial, and no reply to the portal.
TAIL = {"DEST:PORTAL:PROBES=": 15, "DEST:PORTAL:FOREIGN_MASK=": 0b10001,
        "DEST:IO:PORTAL_ACCESS_REPLIES=": 4, "DEST:IO:DIALOG_REVOKES=": 1,
        "DEST:IO:WRITES_AFTER_REVOKE=": 0, "DEST:IO:FLUSHES_AFTER_REVOKE=": 0, "DEST:DENIALS=": 5,
        "DEST:IO:DIALOG_LANE_SENDS=": 1, "DEST:PORTAL:REPLYQ=": 0,
        "DEST:IO:SERVICE_REPLIES=": 6, "DEST:IO:DIALOG_SENDS=": 6}
# Lane requests the tail adds to the upload: four after SEAL, one after UNBIND.
TAIL_LANE_SENDS = 5


def export_order(target: int, formatted: bool = True) -> tuple[int, int]:
    """The two order words of dest-export: the mount FLUSH (2.6) and FORMAT as
    in dest-format (dest-export-2: the mount FLUSH only), then the one data
    run (D), FLUSH, the target catalog copy, FLUSH, the other copy, FLUSH
    (2.7); `target` is the first sector of the copy written first."""
    other = 4 - target
    nibbles = (([0xF, 0, 1, 2, 3, 0xF, 4, 5, 6, 7, 0xF] if formatted else [0xF]) + [0xD, 0xF]
               + list(range(target, target + 4)) + [0xF] + list(range(other, other + 4)) + [0xF])
    pack = lambda part: sum(n << 4 * (len(part) - 1 - i) for i, n in enumerate(part))
    return pack(nibbles[:16]), pack(nibbles[16:])


def check_export(stdout: str, exit_code: int, before: bytes, after: bytes, reference: bytes | None,
                 case: str = "dest-export") -> list[str]:
    """dest-export: the portal's sealed entry holds exactly the archive the
    export stage stored on disk 0, the catalog records it as the one entry,
    and every kernel count matches the 4.3 grant and the 2.7 commit order.
    dest-export-tail adds TAIL; dest-export-2 is a second entry behind the
    first, which stays byte-identical (spec 7)."""
    if not reference:
        return ["no reference archive from the export stage"]
    length, sectors = len(reference), -(-len(reference) // dd.SECTOR)
    appends = -(-length // WIRE_DATA)
    second = case == "dest-export-2"
    # The new entry's place: after FORMAT the first extent sector; in
    # dest-export-2 behind the first entry, which has the same length.
    first = dd.DATA_START + (sectors if second else 0)
    entry, sequence = (2, 3) if second else (1, 2)
    problems = [] if exit_code == 33 else [f"raw exit {exit_code}, not 33"]
    numbers, flags = markers(stdout)
    problems += [f"missing {flag}" for flag in (FLAGS[0], f"DEST:CASE:{case}:PASS") if flag not in flags]
    trailer = struct.unpack("<Q", reference[-8:])[0]
    lane_sends = 2 + appends + (TAIL_LANE_SENDS if case == "dest-export-tail" else 0)
    want = {"DEST:CATALOG:SEQ=": sequence, "DEST:ENTRIES=": entry, "DEST:NEXT_FREE=": first + sectors,
            "DEST:DENIALS=": 0, "DEST:FORMATTED=": SCOPE_SECTORS, "DEST:DIALOG:FORMATTED=": SCOPE_SECTORS,
            "DEST:DIALOG:ENTRIES=": entry, "DEST:DIALOG:NEXT_FREE=": first + sectors,
            "DEST:IO:WRITES=": 16 + sectors, "DEST:IO:FLUSHES=": 6, "DEST:IO:DATA_SECTORS=": sectors,
            # dest-format's reads plus the SEAL readback of the data run (2.7).
            "DEST:IO:READS=": (SCOPE_SECTORS + 16 + sectors) * 4, "DEST:HANDLES:ESCAPE_PROBES=": EXPORT_PROBES,
            "DEST:IO:SERVICE_REPLIES=": 5, "DEST:IO:DIALOG_SENDS=": 5, "DEST:IO:HANDOVERS=": 1,
            "DEST:IO:PORTAL_REPLIES=": lane_sends, "DEST:IO:PORTAL_LANE_SENDS=": lane_sends,
            "DEST:EXPORT:ENTRY=": entry, "DEST:EXPORT:LENGTH=": length, "DEST:EXPORT:TRAILER=": trailer,
            **EXPORT_HANDLES, **VOLUME_REFUSALS}
    if case == "dest-export-tail":
        want.update(TAIL)
    if second:
        # No FORMAT in this boot: the mount flushes and reads the catalog
        # area, SEAL reads back the new run; the dialog runs INFO, BIND, INFO.
        want.update({"DEST:DIALOG:FORMATTED=": 0, "DEST:IO:WRITES=": 8 + sectors, "DEST:IO:FLUSHES=": 4,
                     "DEST:IO:READS=": (16 + sectors) * 4, "DEST:IO:DATA_FIRST=": first,
                     "DEST:IO:SERVICE_REPLIES=": 3, "DEST:IO:DIALOG_SENDS=": 3})
    problems += [f"{key} is {numbers.get(key)}, expected {value}"
                 for key, value in want.items() if numbers.get(key) != value]
    order = (numbers.get("DEST:IO:ORDER="), numbers.get("DEST:IO:ORDER2="))
    if order not in (export_order(0, not second), export_order(4, not second)):
        problems.append(f"write order {order} is not FORMAT, data, target copy, other copy")
    if not numbers.get("DEST:IO:PORTAL_VOLUME_SENDS="):
        problems.append("the portal sent no volume request")
    if len(before) != DISK_SECTORS * dd.SECTOR or len(after) != len(before):
        return problems + [f"image size {len(after)} / {len(before)}"]
    lo, hi = SCOPE_FIRST * dd.SECTOR, (SCOPE_FIRST + SCOPE_SECTORS) * dd.SECTOR
    if second:
        prior = dd.mount(before[lo:lo + dd.AREA], SCOPE_SECTORS)
        records = prior.get("catalog", {}).get("entries", []) if prior["state"] == "mounted" else []
        if len(records) != 1 or records[0].get("end") != first:
            problems.append("the input destination does not hold exactly the first export's entry")
    elif not dd._zero(before[lo:hi]):
        problems.append("input scope not blank before FORMAT")
    if after[:lo] != before[:lo] or after[hi:] != before[hi:]:
        problems.append("canary sectors outside the scope changed")
    scope = after[lo:hi]
    result = dd.mount(scope[:dd.AREA], SCOPE_SECTORS)
    if result["state"] != "mounted":
        return problems + [f"mount state {result['state']}, expected mounted"]
    catalog = result["catalog"]
    record = {"id": entry, "first": first, "length": length, "sectors": sectors,
              "end": first + sectors, "trailer": trailer, "sealed_sequence": sequence,
              "label": EXPORT_LABEL.hex()}
    expected = {"sequence": sequence, "entries": [*records, record] if second else [record],
                "next_free": first + sectors, "next_entry_id": entry + 1,
                "formatted_sectors": SCOPE_SECTORS, "destination_id": TEST_ID.hex()}
    problems += [f"catalog {key} is {catalog.get(key)!r}, expected {value!r}"
                 for key, value in expected.items() if catalog.get(key) != value]
    if scope[:dd.COPY] != scope[dd.COPY:2 * dd.COPY]:
        problems.append("catalog copies A and B differ")
    if not dd._zero(scope[2 * dd.COPY:dd.AREA]):
        problems.append("reserved scope sectors 8-15 not zero")
    start = (first - dd.DATA_START) * dd.SECTOR
    if second and scope[dd.AREA:dd.AREA + start] != before[lo + dd.AREA:lo + dd.AREA + start]:
        problems.append("the first entry's extent changed")
    extent = scope[dd.AREA + start:dd.AREA + start + sectors * dd.SECTOR]
    if extent[:length] != reference:
        problems.append("the extent differs from the export stage's archive")
    if not dd._zero(extent[length:]):
        problems.append("extent tail padding is not zero")
    end = dd.AREA + start + sectors * dd.SECTOR
    if scope[end:] != before[lo + end:hi]:
        problems.append("scope sectors past the extent changed")
    return problems


FULL_ENTRIES = 11  # The two native exports plus nine copies leave 44 sectors free.


def restore_catalog(path: Path, count: int = 2) -> dict:
    """Require every sealed entry and both catalog copies at the expected sequence."""
    result = dd.analyse(path, SCOPE_SECTORS, SCOPE_FIRST)
    catalog = result["catalog"]
    if (result["state"] != "mounted" or catalog["destination_id"] != TEST_ID.hex()
            or any(copy["sequence"] != count + 1 for copy in result["copies"])
            or [entry["id"] for entry in catalog["entries"]] != list(range(1, count + 1))
            or any(not (entry["trailer_ok"] and entry["padding_zero"]) for entry in catalog["entries"])):
        raise ValueError(f"destination does not hold {count} sealed exports")
    return catalog


def full_image(parent: Path, reference: bytes) -> bytes:
    """N15 fixture: extend the native pair with distinct contiguous copies, without FORMAT."""
    catalog = restore_catalog(parent)
    records = catalog["entries"]
    if any(dd.extent_bytes(parent, entry, SCOPE_FIRST) != reference for entry in records):
        raise ValueError("the sealed exports differ from the source archive")
    disk = bytearray(parent.read_bytes())
    first = catalog["next_free"]
    sectors = records[0]["sectors"]
    end = first + (FULL_ENTRIES - len(records)) * sectors
    if not 0 < SCOPE_SECTORS - end < sectors:
        raise ValueError("N15 requires room for CREATE but not the complete archive")
    lo = SCOPE_FIRST * dd.SECTOR
    for entry in range(3, FULL_ENTRIES + 1):
        records.append(dict(records[0], id=entry, first=first, sealed_sequence=entry + 1))
        at = lo + first * dd.SECTOR
        disk[at:at + len(reference)] = reference
        first += sectors
    copy = dd.encode_copy(TEST_ID, FULL_ENTRIES + 1, FULL_ENTRIES + 1, end, SCOPE_SECTORS, records)
    disk[lo:lo + 2 * dd.COPY] = copy * 2
    return bytes(disk)


def check_full(stdout: str, exit_code: int, before: bytes, after: Path, reference: bytes) -> dict[str, int]:
    """N15: only complete sectors of the accepted APPEND prefix may have changed."""
    numbers, flags = markers(stdout)
    if exit_code != 33 or flags != {FLAGS[0], "DEST:CASE:dest-full:PASS"}:
        raise ValueError(f"unexpected dest-full exit {exit_code} or flags {flags}")
    volume_archive.parse(reference)
    catalog = restore_catalog(after, FULL_ENTRIES)
    if any(dd.extent_bytes(after, entry, SCOPE_FIRST) != reference for entry in catalog["entries"]):
        raise ValueError("an earlier export differs from the original archive")
    first = catalog["next_free"]
    accepted = (SCOPE_SECTORS - first) * dd.SECTOR // WIRE_DATA
    writes = accepted * WIRE_DATA // dd.SECTOR
    if not writes or (accepted + 1) * WIRE_DATA > len(reference):
        raise ValueError("expected an APPEND refusal during export")
    at = (SCOPE_FIRST + first) * dd.SECTOR
    size = writes * dd.SECTOR
    expected = before[:at] + reference[:size] + before[at + size:]
    if len(before) != DISK_SECTORS * dd.SECTOR or after.read_bytes() != expected:
        raise ValueError("destination changed outside the exact unsealed prefix")
    # CREATE, accepted full-size APPENDs and the one refused APPEND. No SEAL.
    want = {**EXPORT_HANDLES, **VOLUME_REFUSALS,
            "DEST:CATALOG:SEQ=": FULL_ENTRIES + 1, "DEST:ENTRIES=": FULL_ENTRIES,
            "DEST:NEXT_FREE=": first, "DEST:FORMATTED=": SCOPE_SECTORS, "DEST:DENIALS=": 0,
            "DEST:DIALOG:FORMATTED=": 0, "DEST:DIALOG:ENTRIES=": FULL_ENTRIES, "DEST:DIALOG:NEXT_FREE=": first,
            "DEST:HANDLES:ESCAPE_PROBES=": EXPORT_PROBES, "DEST:PORTAL:APPEND_STATUS=": (1 << 64) - 17,
            "DEST:IO:APPEND_FULL_REPLIES=": 1, "DEST:IO:PORTAL_REPLIES=": accepted + 2,
            "DEST:IO:PORTAL_LANE_SENDS=": accepted + 2, "DEST:IO:SERVICE_REPLIES=": 3,
            "DEST:IO:DIALOG_SENDS=": 3, "DEST:IO:HANDOVERS=": 1, "DEST:IO:READS=": dd.AREA_SECTORS * 4,
            "DEST:IO:WRITES=": writes, "DEST:IO:FLUSHES=": 1, "DEST:IO:DATA_SECTORS=": writes,
            "DEST:IO:DATA_FIRST=": first, "DEST:IO:ORDER=": 0xFD, "DEST:IO:ORDER2=": 0}
    if not numbers.get("DEST:IO:PORTAL_VOLUME_SENDS=") or any(k.startswith("DEST:EXPORT:") for k in numbers):
        raise ValueError("missing volume traffic or unexpected SEAL report")
    problems = _compare(stdout, want)
    if problems:
        raise ValueError("; ".join(problems))
    return numbers


def _sealed_reader(case: str, stdout: str, exit_code: int, before: bytes, after: Path):
    """Cold readers share an immutable destination and one mount FLUSH."""
    if exit_code != 33:
        raise ValueError(f"raw exit {exit_code}, not 33")
    numbers, flags = markers(stdout)
    if flags != {FLAGS[0], f"DEST:CASE:{case}:PASS"}:
        raise ValueError(f"unexpected {case} flags {flags}")
    if len(before) != DISK_SECTORS * dd.SECTOR or after.read_bytes() != before:
        raise ValueError(f"wrong size or changed destination during {case}")
    count = FULL_ENTRIES if case == "dest-full-verify" else 2
    catalog = restore_catalog(after, count)
    data = dd.extent_bytes(after, catalog["entries"][1], SCOPE_FIRST)
    want = {**EXPORT_HANDLES, "DEST:HANDLES:SERVICE:BLOCK=": 65,
            "DEST:CATALOG:SEQ=": count + 1, "DEST:ENTRIES=": count, "DEST:NEXT_FREE=": catalog["next_free"],
            "DEST:FORMATTED=": SCOPE_SECTORS, "DEST:DIALOG:FORMATTED=": 0,
            "DEST:DIALOG:ENTRIES=": count, "DEST:DIALOG:NEXT_FREE=": catalog["next_free"],
            "DEST:IO:WRITES=": 0, "DEST:IO:DATA_SECTORS=": 0, "DEST:IO:FLUSHES=": 1,
            "DEST:IO:ORDER=": 0xF, "DEST:IO:ORDER2=": 0, "DEST:IO:SERVICE_REPLIES=": 3,
            "DEST:IO:DIALOG_SENDS=": 3, "DEST:IO:HANDOVERS=": 1}
    return numbers, data, want


def check_verify(stdout: str, exit_code: int, before: bytes, after: Path, case: str = "dest-verify") -> dict[str, int]:
    """N3/N7. No volume endpoints. Two denied operations followed by VERIFY on entry 2."""
    numbers, data, want = _sealed_reader(case, stdout, exit_code, before, after)
    archive = volume_archive.parse(data)
    # Four processes probe 20 handle values. With no volume pair, 36 lookups miss.
    sectors = -(-len(data) // dd.SECTOR)
    want.update({"DEST:HANDLES:PORTAL:COUNT=": 2, "DEST:HANDLES:PORTAL:VOLUME_SEND=": 0,
                 "DEST:HANDLES:PORTAL:VOLUME_REPLY=": 0, "DEST:HANDLES:ESCAPE_PROBES=": 36,
                 "DEST:IO:PORTAL_LANE_SENDS=": 3, "DEST:IO:PORTAL_REPLIES=": 3,
                 "DEST:IO:PORTAL_ACCESS_REPLIES=": 2, "DEST:DENIALS=": 2,
                 "DEST:IO:PORTAL_VOLUME_SENDS=": 0, "DEST:IO:VOLUME_ACCESS_REPLIES=": 0,
                 "DEST:PORTAL:VOLUME_REFUSALS=": 0,
                 "DEST:IO:READS=": (dd.AREA_SECTORS + sectors) * 4,
                 "DEST:VERIFY:ENTRY=": 2, "DEST:VERIFY:GENERATION=": archive["generation"],
                 "DEST:VERIFY:OBJECTS=": len(archive["objects"])})
    for key, value in want.items():
        if numbers.get(key) != value:
            raise ValueError(f"{key} is {numbers.get(key)}, expected {value}")
    return numbers


def check_restore(stdout: str, exit_code: int, before: bytes, after: Path) -> tuple[dict[str, int], bytes]:
    """R5: check the destination and return entry 2 for the independent v1 restore oracle."""
    numbers, data, want = _sealed_reader("dest-restore", stdout, exit_code, before, after)
    # Each READ fetches one sector and a second if the chunk straddles a sector boundary.
    chunks = -(-len(data) // WIRE_DATA)
    crossings = sum(1 for offset in range(dd.SECTOR, len(data), dd.SECTOR) if offset % WIRE_DATA)
    lane_sends = 2 + chunks  # Refused READ of entry 1, LIST, then READs of entry 2.
    want.update({**VOLUME_REFUSALS, "DEST:HANDLES:VOLUME:BLOCK=": 97,
                 "DEST:HANDLES:ESCAPE_PROBES=": EXPORT_PROBES,
                 "DEST:IO:READS=": (dd.AREA_SECTORS + chunks + crossings) * 4,
                 "DEST:IO:PORTAL_REPLIES=": lane_sends, "DEST:IO:PORTAL_LANE_SENDS=": lane_sends,
                 "DEST:IO:PORTAL_ACCESS_REPLIES=": 1, "DEST:DENIALS=": 1,
                 "DEST:RESTORE:ENTRY=": 2, "DEST:RESTORE:CONFLICTS=": 0})
    for key, value in want.items():
        if numbers.get(key) != value:
            raise ValueError(f"{key} is {numbers.get(key)}, expected {value}")
    if not numbers.get("DEST:IO:PORTAL_VOLUME_SENDS="):
        raise ValueError("the portal sent no volume request")
    return numbers, data


def check_badseal(before: bytes, after: bytes, reference: bytes | None) -> list[str]:
    """dest-export-badseal (red control of the SEAL verifier): FORMAT happened
    and the APPENDed bytes (the export stage's archive with byte 0 flipped)
    reached their sectors, but SEAL refused, so the catalog is still the
    formatted one: sequence 1, no entry, next_free DATA_START."""
    if not reference:
        return ["no reference archive from the export stage"]
    altered = bytes([reference[0] ^ 1]) + reference[1:]
    length, sectors = len(altered), -(-len(altered) // dd.SECTOR)
    if len(before) != DISK_SECTORS * dd.SECTOR or len(after) != len(before):
        return [f"image size {len(after)} / {len(before)}"]
    lo, hi = SCOPE_FIRST * dd.SECTOR, (SCOPE_FIRST + SCOPE_SECTORS) * dd.SECTOR
    problems = [] if dd._zero(before[lo:hi]) else ["input scope not blank before FORMAT"]
    if after[:lo] != before[:lo] or after[hi:] != before[hi:]:
        problems.append("canary sectors outside the scope changed")
    scope = after[lo:hi]
    result = dd.mount(scope[:dd.AREA], SCOPE_SECTORS)
    if result["state"] != "mounted":
        return problems + [f"mount state {result['state']}, expected mounted"]
    catalog = result["catalog"]
    want = {"sequence": 1, "entries": [], "next_free": dd.DATA_START, "next_entry_id": 1,
            "formatted_sectors": SCOPE_SECTORS, "destination_id": TEST_ID.hex()}
    problems += [f"catalog {key} is {catalog.get(key)!r}, expected {value!r}"
                 for key, value in want.items() if catalog.get(key) != value]
    if scope[:dd.COPY] != scope[dd.COPY:2 * dd.COPY]:
        problems.append("catalog copies A and B differ")
    if not dd._zero(scope[2 * dd.COPY:dd.AREA]):
        problems.append("reserved scope sectors 8-15 not zero")
    extent = scope[dd.AREA:dd.AREA + sectors * dd.SECTOR]
    if extent[:length] != altered or not dd._zero(extent[length:]):
        problems.append("the refused entry's sectors do not hold the altered upload")
    if not dd._zero(scope[dd.AREA + sectors * dd.SECTOR:]):
        problems.append("scope sectors past the refused entry are not blank")
    return problems


if __name__ == "__main__":
    import argparse
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("serial", type=Path)
    parser.add_argument("exit_code", type=int)
    exports = ("dest-export", "dest-export-tail", "dest-export-2")
    parser.add_argument("--case", choices=("dest-format", "dest-grant-once", *exports), default="dest-format")
    parser.add_argument("--reference", type=Path, help="dest-export: the archive the export stage stored")
    args = parser.parse_args()
    serial = args.serial.read_text(errors="replace")
    before, after = args.before.read_bytes(), args.after.read_bytes()
    if args.case == "dest-grant-once":
        problems = check_grant_once(serial, args.exit_code, before, after)
    elif args.case in exports:
        reference = args.reference.read_bytes() if args.reference else None
        problems = check_export(serial, args.exit_code, before, after, reference, args.case)
    else:
        problems = (check_output(serial, args.exit_code) + check_kernel(serial) + check_reported(serial)
                    + check_image(before, after))
    for problem in problems:
        print(f"FAIL {problem}")
    print(f"DEST:CASE:{args.case}:HOST-CHECK:" + ("FAIL" if problems else "PASS"))
    sys.exit(1 if problems else 0)
