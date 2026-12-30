#!/usr/bin/env python3
"""Real QMP keys/mouse and pixels for the bounded native Materiaal chain.

Requires the separately integrated eight-process diagnostic profile. No guest
memory writes, host document implementation, user disk, network or fake pass.
"""
from __future__ import annotations
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import sys
import time
import uuid

from common import (ROOT, BUILD, environment, firmware, qemu_machine, sha256,
                    source_hash, with_acpi_markers)
from build_users import inspect_user
from evidence_paths import Scrubber, build_reference
from run_fpu import private_path, publish, publish_json, load_json
from run_graphics import Qmp, QmpPipe, ppm, changed_bounds
from run_display_probe import BOOT, external_file, require, SERIAL_LIMIT
from run_system import check_image
import volume_disk as volume

FEATURES = {"normal": "native-system-materiaal-probe", "keyboard": "native-system-materiaal-probe",
            "recover": "test-system-materiaal-recover", "delete": "native-system-materiaal-probe",
            "undelete": "native-system-materiaal-probe", "purge": "native-system-materiaal-probe",
            "purge-all": "native-system-materiaal-probe",
            "versions": "native-system-materiaal-probe", "conflict": "native-system-materiaal-probe"}
# FR-O03 cold disk chain: normal -> delete -> undelete (exact bytes back), and
# delete -> purge (history gone; a new save reuses a freed chunk). "versions"
# continues the normal disk as well: compare, restore, and undo that restore.
# "purge" deletes one file for good, "purge-all" every file in the list.
PURGES = ("purge", "purge-all")
FR_O03_PARENTS = {"delete": "normal", "undelete": "delete", "purge": "delete", "purge-all": "delete",
                  "versions": "normal"}
# "conflict" needs the app built with NOS_TEST_SAVE_CONFLICT=1: a second session
# in the probe app saves over the open file. No other case accepts that build.
FRESH_CASES = {"normal", "keyboard", "conflict"}
ARTIFACT_KEYS = {"passed", "native_runtime_performed", "probe_controller", "apps"}
WRITABLE_CASES = FRESH_CASES | set(FR_O03_PARENTS)
NAMES = ("desktop-init", "keyring-service", "volume-service", "materiaal-app", "native-compositor",
         "input-source", "input-policy", "desktop-controller")
GATES = ("MATERIAAL:SOURCE:READY", "MATERIAAL:POLICY:READY", "MATERIAAL:COMPOSITOR:READY", "MATERIAAL:FOCUS:READY")
FIELDS = ("READY", "PRESENTED_GEN", "FRAMES", "TILES", "KEYS", "MOUSE", "INPUT_ACKS", "SAVE_ACKS",
          "SAVED_REVISION", "SAVED_BYTES", "SAVED_SUM", "SCREEN", "DRAFT_DIRTY", "DRAFT_BYTES", "DRAFT_SUM",
          "OBJECT", "SCALE", "ERRORS")
FINAL_FIELDS = ("DISK_READS", "DISK_WRITES", "DISK_FLUSHES", "LIVE_PROCESSES", "LIVE_HANDLES", "FRAMES_RECOVERED")
END = ("MATERIAAL:CLEANUP:PASS", "MATERIAAL:CASE:PASS", "M1:PASS")
PHASES = {"normal": ("ready", "editor", "dirty", "saved", "list", "reopened"),
          "keyboard": ("ready", "editor", "dirty", "saved", "list", "reopened"),
          "recover": ("ready", "reopened", "readonly"),
          "delete": ("ready", "deleted"),
          "undelete": ("ready", "deleted", "restored"),
          "purge": ("ready", "deleted", "confirm", "purged", "editor", "dirty", "saved", "list", "reopened"),
          "purge-all": ("ready", "deleted", "confirm", "purged", "editor", "dirty", "saved", "list", "reopened"),
          "versions": ("ready", "opened", "changed", "stored", "dirty", "saved", "compared", "restored",
                       "recompared", "undone", "list", "reopened"),
          "conflict": ("ready", "editor", "dirty", "saved", "list", "reopened", "changed", "asked", "kept", "undone")}
TEXT = b"baryon os runs"
TEXT_SUM = volume.fnv(TEXT)
# The "versions" case types one letter at the start, where a file opens.
OTHER = b"my " + TEXT
OTHER_SUM = volume.fnv(OTHER)
# "conflict": the draft is OTHER, and this is what the other session stored.
ELSEWHERE = b"from elsewhere"
U64_MAX = (1 << 64) - 1
HEX = re.compile(r"[0-9a-f]{64}")
WIDTH, HEIGHT = 800, 600
ASSIGNED = (16, 48, 768, 536)
# App-local rectangles of Frame::layout() at the fixed 768x536/100% profile.
# Layout::for_screen adds the second toolbar row at widths 700..783. The
# actual Frame-render reproduction is stored in the U03 evidence bundle;
# save updates revision metadata at y=184, outside the editor.
EDITOR = (24, 216, 720, 256)
# Frame::status_x uses the editor padding, independent of the Files list inset.
# Check the start of the first line where both status labels paint glyphs.
SAVE_STATUS = (24, 488, 128, 24)
TILES = ((ASSIGNED[2] + 31) // 32) * ((ASSIGNED[3] + 7) // 8)


def numeric(line: str, name: str) -> int:
    match = re.fullmatch(re.escape("MATERIAAL:" + name + ":") + r"([0-9]{20})", line)
    require(match is not None and int(match[1]) <= U64_MAX, "Malformed numeric field " + name)
    return int(match[1])


def snapshot_checks(current: dict, previous: dict | None, case: str) -> None:
    require(current["READY"] == 1 and current["PRESENTED_GEN"] > 0 and current["FRAMES"] > 0
            # SUR1 sparse frames: the first frame sends every tile, every later
            # frame at least its final tile. Pixels are checked exactly elsewhere.
            and current["TILES"] >= TILES + current["FRAMES"] - 1 and current["SCALE"] == 1
            and current["SCREEN"] in ((1, 2, 6) if case == "versions" else (1, 2, 10) if case == "conflict" else (1, 2, 3, 8, 9) if case in FR_O03_PARENTS else (1, 2, 3)) and current["DRAFT_DIRTY"] in (0, 1)
            and current["INPUT_ACKS"] >= current["KEYS"] + current["MOUSE"]
            and current["SAVE_ACKS"] in ((0, 1, 2) if case == "versions" else (0, 1, 2, 3) if case == "conflict" else (0, 1)), "Invalid actual frame/counter snapshot")
    # The refused save is the one error of "conflict".
    require(current["ERRORS"] <= (0 if case in WRITABLE_CASES and case != "conflict" else 1),
            "Unexpected app error")
    if current["SAVE_ACKS"] and case == "versions":
        # Two saves; a restore is a commit of its own and never counts as one.
        require((current["SAVED_BYTES"], current["SAVED_SUM"], current["SAVED_REVISION"])
                == ((len(OTHER), OTHER_SUM, 2) if current["SAVE_ACKS"] == 1 else (len(TEXT), TEXT_SUM, 3)),
                "Wrong actual save response")
    elif current["SAVE_ACKS"] >= 2:
        # Revision 2 came from the other session.
        require((current["SAVED_BYTES"], current["SAVED_SUM"], current["SAVED_REVISION"])
                == ((len(OTHER), OTHER_SUM, 3) if current["SAVE_ACKS"] == 2 else (len(TEXT), TEXT_SUM, 4)),
                "Wrong actual save response")
    elif current["SAVE_ACKS"]:
        # The fixed chain is create (1), delete (2), purge (3), create again (4).
        require((current["SAVED_BYTES"], current["SAVED_SUM"]) == (len(TEXT), TEXT_SUM)
                and current["SAVED_REVISION"] == (4 if case in PURGES else 1),
                "Wrong actual save response")
    else:
        require((current["SAVED_REVISION"], current["SAVED_BYTES"], current["SAVED_SUM"]) == (0, 0, 0),
                "Saved metadata without an actual COMMIT ACK")
    if case == "recover":
        require(current["SAVE_ACKS"] == 0 and current["DRAFT_DIRTY"] == 0, "Readonly app changed draft or committed")
    if previous is not None:
        require(current["PRESENTED_GEN"] > previous["PRESENTED_GEN"] and current["FRAMES"] > previous["FRAMES"]
                and current["TILES"] >= previous["TILES"] + current["FRAMES"] - previous["FRAMES"], "Repeated/stale/incomplete presented frame")
        require(all(current[key] >= previous[key] for key in ("KEYS", "MOUSE", "INPUT_ACKS", "SAVE_ACKS", "ERRORS")),
                "Regressing actual counters")


def transcript(raw: bytes, case="normal", *, final=False) -> dict:
    """Strict incremental grammar. Only complete newline-terminated records count."""
    require(case in FEATURES and isinstance(raw, bytes) and len(raw) <= SERIAL_LIMIT
            and not any(word in raw for word in (b"FAIL", b"PANIC", b"\0")), "Failed/oversized native transcript")
    text = raw.decode("utf-8", "strict")
    lines = text.splitlines()
    pending_record = bool(text and not text.endswith("\n"))
    if text and not text.endswith("\n"):
        require(not final, "Truncated final native record")
        lines = lines[:-1]
    result = {"gates": [], "snapshots": [], "exits": [], "barrier": None, "controller_released": False,
              "final": {}, "finished": False, "pending_record": pending_record}
    if BOOT[0] not in lines:
        require(not final and not any(re.search(r"(?:BOOT:|BOOTINFO:|KERNEL:|KS-|M[0-9]+:|MATERIAAL:|ACPI:|DEVICE-EXECUTION:)", s) for s in lines),
                "Native marker before boot handoff or missing boot")
        return result
    start = lines.index(BOOT[0])
    require(not any(re.search(r"(?:BOOT:|BOOTINFO:|KERNEL:|KS-|M[0-9]+:|MATERIAAL:|ACPI:|DEVICE-EXECUTION:)", s) for s in lines[:start]),
            "Native marker before handoff")
    lines = lines[start:]
    # Keep the exact ACPI pair in the grammar, including partially read records.
    opening = with_acpi_markers(BOOT) + ("MATERIAAL:MANIFEST:PASS",)
    require(tuple(lines[:len(opening)]) == opening[:len(lines)], "Wrong boot/manifest sequence")
    if len(lines) < len(opening):
        require(not final, "Truncated boot")
        return result
    at = len(opening)
    while at < len(lines):
        line = lines[at]
        if line in GATES:
            require(not result["snapshots"] and line not in result["gates"], "Late or duplicate readiness gate")
            if line == GATES[3]:
                require(set(result["gates"]) == set(GATES[:3]), "Focus precedes ready services")
            result["gates"].append(line)
            at += 1
        elif line == "MATERIAAL:SNAPSHOT:BEGIN":
            require(set(result["gates"]) == set(GATES) and not result["exits"] and result["barrier"] is None,
                    "Snapshot outside the live ready-service interval")
            available = min(len(FIELDS), len(lines) - at - 1)
            values = {name: numeric(lines[at + 1 + i], name) for i, name in enumerate(FIELDS[:available])}
            if len(lines) < at + len(FIELDS) + 2:
                require(not final, "Truncated snapshot")
                result["pending_record"] = True
                break
            require(lines[at + len(FIELDS) + 1] == "MATERIAAL:SNAPSHOT:END", "Missing or altered snapshot end")
            snapshot_checks(values, result["snapshots"][-1] if result["snapshots"] else None, case)
            result["snapshots"].append(values)
            at += len(FIELDS) + 2
        elif line.startswith("MATERIAAL:F12_BARRIER:"):
            require(result["barrier"] is None and not result["exits"] and phases(result, case, complete=True),
                    "Premature/repeated F12 closure barrier")
            result["barrier"] = numeric(line, "F12_BARRIER")
            require(result["barrier"] == 1, "F12 must be one real new Press")
            at += 1
        elif line.startswith("MATERIAAL:EXIT_SLOT:"):
            require(result["barrier"] == 1 and result["controller_released"], "Process exited before observed F12/controller release")
            slot = numeric(line, "EXIT_SLOT")
            require(slot in (0, 3, 7) and slot not in result["exits"], "Wrong or repeated process exit")
            if at + 3 > len(lines):
                require(not final, "Truncated exit")
                break
            require(numeric(lines[at + 1], "EXIT_CODE") == 0 and numeric(lines[at + 2], "EXIT_STEP") == 0,
                    "Nonclean native process exit")
            result["exits"].append(slot)
            at += 3
        elif line == "MATERIAAL:CONTROLLER:RELEASED":
            require(result["barrier"] == 1 and not result["controller_released"] and not result["exits"],
                    "Premature/duplicate test controller release")
            result["controller_released"] = True
            at += 1
        elif line.startswith("MATERIAAL:" + FINAL_FIELDS[0] + ":"):
            require(set(result["exits"]) == {0, 3, 7} and not result["final"], "Final counters before real cleanup")
            available = min(len(FINAL_FIELDS), len(lines) - at)
            values = {name: numeric(lines[at + i], name) for i, name in enumerate(FINAL_FIELDS[:available])}
            if len(lines) < at + len(FINAL_FIELDS) + len(END):
                require(not final, "Truncated final counters/end")
                break
            require(tuple(lines[at + len(FINAL_FIELDS):]) == END, "Wrong or extra final native markers")
            require(values["DISK_READS"] > 0 and values["LIVE_PROCESSES"] == 0 and values["LIVE_HANDLES"] == 0
                    and values["FRAMES_RECOVERED"] == 1, "Incomplete actual native cleanup")
            require((values["DISK_WRITES"] > 0 and values["DISK_FLUSHES"] >= 2) if case in WRITABLE_CASES
                    else values["DISK_WRITES"] == values["DISK_FLUSHES"] == 0, "Wrong writable/readonly disk activity")
            result["final"] = values
            result["finished"] = True
            at = len(lines)
        else:
            raise ValueError("Unknown native record: " + line[:120])
    require(not final or result["finished"], "Incomplete actual native run")
    return result


def phase_matches(name: str, value: dict, case: str) -> bool:
    same = (value["DRAFT_BYTES"], value["DRAFT_SUM"], value["OBJECT"]) == (len(TEXT), TEXT_SUM, 0)
    screen, dirty, saves = value["SCREEN"], value["DRAFT_DIRTY"], value["SAVE_ACKS"]
    if case == "versions" and name != "ready":
        other = (value["DRAFT_BYTES"], value["DRAFT_SUM"], value["OBJECT"]) == (len(OTHER), OTHER_SUM, 0)
        # (screen, unsaved changes, saves, the changed text is current)
        return (screen, dirty, saves, other) == {
            "opened": (2, 0, 0, False), "changed": (2, 1, 0, True), "stored": (2, 0, 1, True),
            "dirty": (2, 1, 1, False), "saved": (2, 0, 2, False), "compared": (6, 0, 2, False),
            "restored": (2, 0, 2, True), "recompared": (6, 0, 2, True), "undone": (2, 0, 2, False),
            "list": (1, 0, 2, False), "reopened": (2, 0, 2, False)}[name] and (same or other)
    if case == "conflict" and name in ("changed", "asked", "kept", "undone"):
        mine = (value["DRAFT_BYTES"], value["DRAFT_SUM"], value["OBJECT"]) == (len(OTHER), OTHER_SUM, 0)
        return (same if name == "undone" else mine) and (screen, dirty, saves, value["ERRORS"]) == {
            "changed": (2, 1, 1, 0), "asked": (10, 1, 1, 1), "kept": (2, 0, 2, 1), "undone": (2, 0, 3, 1)}[name]
    if name == "ready":
        return screen == 1 and dirty == saves == 0 and (value["DRAFT_BYTES"], value["DRAFT_SUM"], value["OBJECT"]) == (0, 0, U64_MAX)
    if name == "editor":
        return screen == 2 and dirty == 1 and saves == 0 and (value["DRAFT_BYTES"], value["DRAFT_SUM"], value["OBJECT"]) == (0, volume.FNV_OFFSET, 0)
    if name == "dirty":
        return screen == 2 and dirty == 1 and saves == 0 and same
    if name in ("saved", "reopened"):
        return screen == 2 and dirty == 0 and saves == (1 if case in WRITABLE_CASES else 0) and same and value["ERRORS"] == 0
    if name == "list":
        return screen == 1 and dirty == 0 and saves == 1 and same
    if name == "readonly":
        return screen == 2 and dirty == saves == 0 and same and value["ERRORS"] == 1
    closed = dirty == saves == 0 and value["OBJECT"] == U64_MAX
    if name in ("deleted", "purged"):
        return screen == 8 and closed
    if name == "confirm":
        return screen == 9 and closed
    if name == "restored":
        # Native: undelete returns to Material with the restored object 0 selected.
        return screen == 1 and dirty == saves == 0 and value["OBJECT"] == 0
    return False


def phases(parsed: dict, case: str, *, complete=False) -> dict:
    selected = {}
    wanted = iter(PHASES[case])
    name = next(wanted, None)
    for snapshot in parsed["snapshots"]:
        if name and phase_matches(name, snapshot, case):
            selected[name] = snapshot
            name = next(wanted, None)
    require(not complete or name is None, "Missing actual ordered UI phase")
    return selected


def capture_snapshot(parsed: dict, case: str, phase: str) -> dict | None:
    """A camera observes the current live frame, never a historical match."""
    require(parsed["barrier"] is None and not parsed["controller_released"] and not parsed["exits"]
            and not parsed["final"] and not parsed["finished"], "Capture prefix is after native closure began")
    selected=phases(parsed,case)
    expected=PHASES[case][:PHASES[case].index(phase)+1]
    require(len(selected) <= len(expected), "Capture prefix already contains a later UI phase")
    if parsed["pending_record"] or list(selected) != list(expected) or not parsed["snapshots"]:
        return None
    current=parsed["snapshots"][-1]
    return current if phase_matches(phase,current,case) else None


def qmp_groups(directory: Path, case: str) -> list[tuple[str, list[dict]]]:
    require(case in FEATURES, "Unknown GUI case")
    def key(*codes):
        return {"execute": "send-key", "arguments": {"keys": [{"type": "qcode", "data": c} for c in codes], "hold-time": 30}}
    def shot(name):
        return {"execute": "screendump", "arguments": {"filename": str(directory / f"{name}.ppm")}}
    # Material's visual/semantic order is New (when writable), Refresh, Search,
    # Filter, Object(0). Target the object itself; Enter on an empty Search also
    # opens it, but would not prove the native list-item keyboard path (#449).
    reopen = [key("tab") for _ in range(4 if case in WRITABLE_CASES else 3)]
    reopen += [key("ret"), shot("reopened")]
    groups = [("ready", [shot("ready")])]
    if case in FR_O03_PARENTS:
        for name, keys in fr_o03_keys(case):
            groups.append((name, [key(*k) for k in keys] + [shot(name)]))
        return groups + [("close", [key("f12")])]
    if case in WRITABLE_CASES:
        if case in ("keyboard", "conflict"):
            # The question opens with Back in focus; Keep mine is two stops before it.
            # The kernel gate ends a run only with TEXT open again, so the last
            # step takes the change back with an ordinary save.
            ask = [("changed", [key(c) for c in ("m", "y", "spc")] + [shot("changed")]),
                   ("asked", [key("ctrl", "s"), shot("asked")]),
                   ("kept", [key("shift", "tab"), key("shift", "tab"), key("ret"), shot("kept")]),
                   ("undone", [key("backspace") for _ in range(3)] + [key("ctrl", "s"), shot("undone")])]
            groups += [("editor", [key("ret"), shot("editor")]),
                       ("dirty", [key("spc" if c == " " else c) for c in TEXT.decode()] + [shot("dirty")]),
                       ("saved", [key("ctrl", "s"), shot("saved")]),
                       ("list", [key("esc"), shot("list")]),
                       ("reopened", reopen),
                       *(ask if case == "conflict" else ())]
            return groups + [("close", [key("f12")])]
        # The source-checked ui-core Cursor::new starts at global (0,0). Move
        # without buttons, in bounded relative steps, before a fresh click.
        x, y = 0, 0
        target_x, target_y = ASSIGNED[0] + 280, ASSIGNED[1] + 74
        moves = []
        while (x, y) != (target_x, target_y):
            dx, dy = max(-96, min(96, target_x-x)), max(-96, min(96, target_y-y))
            events = [{"type": "rel", "data": {"axis": axis, "value": value}} for axis, value in (("x", dx), ("y", dy)) if value]
            moves.append({"execute": "input-send-event", "arguments": {"events": events}})
            x += dx; y += dy
        for down in (True, False):
            moves.append({"execute": "input-send-event", "arguments": {"events": [{"type": "btn", "data": {"down": down, "button": "left"}}]}})
        groups += [("editor", moves + [shot("editor")]),
                   ("dirty", [key("spc" if c == " " else c) for c in TEXT.decode()] + [shot("dirty")]),
                   ("saved", [key("ctrl", "s"), shot("saved")]),
                   ("list", [key("esc"), shot("list")]),
                   ("reopened", reopen)]
    else:
        groups += [("reopened", reopen),
                   ("readonly", [key("ctrl", "s"), shot("readonly")])]
    groups.append(("close", [key("f12")]))
    return groups


def qmp_requests(directory: Path, case: str) -> list[dict]:
    requests = [{"execute": "qmp_capabilities"}] + [r for _, group in qmp_groups(directory, case) for r in group]
    return [{**request, "id": i} for i, request in enumerate(requests, 1)]


def validate_qmp(trace: object, directory: Path, case: str) -> None:
    expected = qmp_requests(directory, case)
    require(isinstance(trace, list) and len(trace) == len(expected), "Missing/extra QMP hardware operation")
    for actual, request in zip(trace, expected):
        require(isinstance(actual, dict) and set(actual) == {"request", "response"}
                and json.dumps(actual["request"], sort_keys=True, allow_nan=False) == json.dumps(request, sort_keys=True, allow_nan=False)
                and json.dumps(actual["response"], sort_keys=True, allow_nan=False)
                == json.dumps({"return": {}, "id": request["id"]}, sort_keys=True), "Altered, uncorrelated or failed QMP command")


def granted_volume(raw: bytes) -> bytes:
    """The granted test volume of a disk image; every sector outside it as created (volume_disk.outside)."""
    require(len(raw) == volume.IMAGE_SECTORS * volume.SECTOR, "Wrong generated disk geometry")
    require(all(raw[i*volume.SECTOR:(i+1)*volume.SECTOR] == volume.outside(i)
                for i in range(volume.IMAGE_SECTORS) if not volume.FIRST <= i < volume.FIRST+volume.VOLUME_SECTORS),
            "Write outside granted test volume")
    return raw[volume.FIRST*volume.SECTOR:(volume.FIRST+volume.VOLUME_SECTORS)*volume.SECTOR]


# FR-O03 native leg.
# U's FR-O03 key contract (Screen Material, existing keys unchanged): Delete on
# a focused Object row moves it to Recently deleted; Alt+R opens Recently
# deleted (Escape back); Enter on a row restores and returns to Material;
# Shift+Delete on a row asks "Definitief verwijderen?" with focus on Cancel,
# so Tab then Enter confirms. Rows keep deleted() order.
# Tab counts fixed by U: the Recently deleted button sits after the rows, so
# Object(0) is still 4 Tabs away; Alt+R lands on the first deleted row.
FR_O03_ROW_TABS: dict[str, int | None] = {"material": 4, "deleted": 0}


def fr_o03_keys(case: str) -> tuple[tuple[str, tuple[tuple[str, ...], ...]], ...]:
    """(phase, keys) after the ready capture. Every phase ends on a screen the
    snapshot can tell apart: Recently deleted (8) or its purge confirm (9)."""
    require(case in FR_O03_PARENTS, "Unknown FR-O03 case")
    material, deleted = FR_O03_ROW_TABS["material"], FR_O03_ROW_TABS["deleted"]
    require(material is not None and deleted is not None, f"FR-O03 {case}: row Tab counts pending the UI slice")
    open_deleted = (("alt", "r"),) + (("tab",),) * deleted
    if case == "delete":
        return (("deleted", (("tab",),) * material + (("delete",),) + open_deleted),)
    if case == "undelete":
        return (("deleted", open_deleted), ("restored", (("ret",),)))
    if case == "versions":
        # Alt+H focuses the newest earlier version. Tab moves through
        # Current and Cancel to Restore without changing the selection.
        open_file, restore = (("tab",),) * material + (("ret",),), (("tab",),) * 3 + (("ret",),)
        return (("opened", open_file), ("changed", (("m",), ("y",), ("spc",))), ("stored", (("ctrl", "s"),)),
                ("dirty", (("backspace",),) * 3), ("saved", (("ctrl", "s"),)),
                ("compared", (("alt", "h"),)), ("restored", restore),
                ("recompared", (("alt", "h"),)), ("undone", restore),
                ("list", (("esc",),)), ("reopened", open_file))
    # "Delete all" is one step before the first row.
    purge = (("shift", "tab"), ("ret",)) if case == "purge-all" else (("shift", "delete"),)
    # Esc from Recently deleted focuses its Material button; Tab wraps to New.
    return (("deleted", open_deleted), ("confirm", purge), ("purged", (("tab",), ("ret",))),
            ("editor", (("esc",), ("tab",), ("ret",))),
            ("dirty", tuple(("spc" if c == " " else c,) for c in TEXT.decode())),
            ("saved", (("ctrl", "s"),)),
            # The kernel stop barrier needs saved -> list -> reopened, as in keyboard.
            ("list", (("esc",),)), ("reopened", (("tab",),) * 4 + (("ret",),)))



def fr_o03_check(case: str, before: dict, after: dict, read_before, read_after) -> dict:
    """Compare the parent disk's table with this run's table (both decoded by
    volume_disk.choose); read_* return a version's stored bytes."""
    require(case in FR_O03_PARENTS, "Unknown FR-O03 case")
    old, new = before["entries"][0], after["entries"][0]
    others = [i for i in range(1, len(after["entries"])) if after["entries"][i] != before["entries"][i]]
    if case == "versions":
        # A restore is a new version. It takes the restored version out of the
        # history and puts the replaced one in, so the first text of revision 1
        # is still there after two restores, beside the replaced revision 4.
        kept = [new["current"], *new["history"]]
        require(old["present"] and new["present"] and [v["revision"] for v in kept] == [5, 4, 1]
                and [read_after(v) for v in kept] == [TEXT, OTHER, TEXT] and read_before(old["current"]) == TEXT
                and all(v["name"] == old["current"]["name"] for v in kept), "Restore did not keep the replaced version")
        require(not others, "Another object changed")
        return {"case": case, "revisions": [5, 4, 1], "sha256": hashlib.sha256(TEXT).hexdigest()}
    if case == "delete":
        require(old["present"] and not new["present"] and new["history"]
                and read_after(new["history"][0]) == read_before(old["current"]) == TEXT
                and new["history"][0]["name"] == old["current"]["name"], "DELETE did not keep the document as history[0]")
        require(not others, "Another object changed")
        return {"case": case, "history": len(new["history"]), "sha256": hashlib.sha256(TEXT).hexdigest()}
    if case == "undelete":
        require(not old["present"] and old["history"] and new["present"], "UNDELETE did not make the document present")
        restored = read_after(new["current"])
        require(restored == read_before(old["history"][0]) == TEXT and new["current"]["name"] == old["history"][0]["name"],
                "Restored bytes or name differ from the deleted version")
        require(not others, "Another object changed")
        return {"case": case, "revision": new["current"]["revision"], "sha256": hashlib.sha256(restored).hexdigest()}
    # Create takes the first unlisted slot, which the purge freed: object 0.
    freed = volume.unique_chunks(old)
    require(not old["present"] and old["history"] and freed and new["present"] and not new["history"]
            and read_after(new["current"]) == TEXT, "PURGE left history or the new save is wrong")
    require(not others, "Another object changed")
    reused = freed & volume.unique_chunks(new)
    require(reused, "The new save did not reuse a chunk freed by PURGE")
    require(new["current"]["revision"] == 4, "Unexpected revision after PURGE and slot reuse")
    return {"case": case, "freed": len(freed), "reused": len(reused), "revision": new["current"]["revision"]}


def disk_oracle(raw: bytes) -> dict:
    """Reuse the independent volume decoder, but check the actual typed bytes.
    volume.analyse intentionally accepts only its old generated binary fixture;
    do not relabel typed text as that fixture or skip checksums/canaries here.
    """
    data = granted_volume(raw)
    table = volume.choose(data)
    item = table["entries"][0]
    require(table["generation"] == 1 and table["clocks"] == [1, 0] and item["present"]
            and item["revision"] == 1 and not item["history"] and item["collection"] == item["kind"] == item["tags"] == 0,
            "Wrong committed object metadata/history")
    version = item["current"]
    require(version["revision"] == 1 and version["length"] == len(TEXT) and version["name"] == b"New document"
            and volume.content(data, version) == TEXT, "Stored bytes/name/revision differ from real typed fixture")
    require(all(e == volume.empty_entry() for e in table["entries"][1:]), "Another object/domain changed")
    require(all(not c["present"] and c["revision"] == c["request_id"] == 0 and c["name"] == b"" for c in table["collections"]),
            "Unrelated collection changed")
    return {"object": 0, "revision": 1, "name": "New document", "length": len(TEXT), "sha256": hashlib.sha256(TEXT).hexdigest(),
            "fnv": TEXT_SUM, "generation": 1, "clocks": [1, 0], "canaries_intact": True}


def conflict_oracle(raw: bytes) -> dict:
    """Neither writer lost anything: the kept draft and the other version are history."""
    data = granted_volume(raw)
    table = volume.choose(data)
    item = table["entries"][0]
    kept = [item["current"], *item["history"]]
    require(item["present"] and [v["revision"] for v in kept] == [4, 3, 2]
            and [volume.content(data, v) for v in kept] == [TEXT, OTHER, ELSEWHERE]
            and all(v["name"] == b"New document" for v in kept), "The conflict lost a version")
    require(all(e == volume.empty_entry() for e in table["entries"][1:]), "Another object/domain changed")
    return {"object": 0, "revisions": [4, 3, 2], "sha256": [hashlib.sha256(t).hexdigest() for t in (TEXT, OTHER, ELSEWHERE)]}


def same_app_region(before: bytes, after: bytes, rectangle: tuple[int, int, int, int]) -> bool:
    """Compare every RGB byte, including border pixels, in an app-local rect."""
    local_x, local_y, width, height = rectangle
    require(len(before) == len(after) == WIDTH * HEIGHT * 3
            and 0 <= local_x < local_x + width <= ASSIGNED[2]
            and 0 <= local_y < local_y + height <= ASSIGNED[3],
            "Invalid app-local pixel comparison")
    x, y = ASSIGNED[0] + local_x, ASSIGNED[1] + local_y
    return all(before[(row * WIDTH + x) * 3:(row * WIDTH + x + width) * 3]
               == after[(row * WIDTH + x) * 3:(row * WIDTH + x + width) * 3]
               for row in range(y, y + height))


def validate_frames(frames: dict[str, bytes], case: str) -> dict:
    require(set(frames) == set(PHASES[case]), "Missing or extra captured UI stage")
    decoded = {name: ppm(raw) for name, raw in frames.items()}
    require(all((w, h) == (WIDTH, HEIGHT) for w, h, _ in decoded.values()), "Wrong real GOP development geometry")
    names = PHASES[case]
    base = decoded[names[0]][2]
    require(len({base[i:i+3] for i in range(0,len(base),3)}) > 8, "Empty/unrendered native scene")
    x, y, width, height = ASSIGNED
    for name in names[1:]:
        pixels = decoded[name][2]
        for row in range(HEIGHT):
            start, end = row*WIDTH*3, (row+1)*WIDTH*3
            left, right = start+x*3, start+(x+width)*3
            require((base[start:end] == pixels[start:end]) if not y <= row < y+height else
                    base[start:left] == pixels[start:left] and base[right:end] == pixels[right:end],
                    "App paint escaped its assigned surface/system chrome changed")
    transitions = {f"{a}->{b}": changed_bounds(frames[a], frames[b]) for a,b in zip(names,names[1:])}
    require(all(bounds is not None for bounds in transitions.values()), "A real UI action changed no actual pixels")
    if "saved" in decoded:
        # Saving must preserve the rendered text/caret area, while the genuine
        # status pixels change. The revision caption is allowed to change;
        # neither that caption nor an arbitrary changed control can substitute
        # for visible save feedback. Every editor byte remains compared.
        old, new = decoded["dirty"][2], decoded["saved"][2]
        require(same_app_region(old, new, EDITOR), "Save changed rendered document bytes/caret")
        require(not same_app_region(old, new, SAVE_STATUS), "Save did not change visible status feedback")
    return {"width":WIDTH,"height":HEIGHT,"assigned":list(ASSIGNED),"changed_bounds":transitions,
            "system_chrome_preserved":True,"manual_visual_quality_review_performed":False}


def build_path(path: Path) -> Path:
    path = private_path(Path(path)).resolve()
    require(path.is_relative_to((ROOT / "build").resolve()), "Build outputs must stay under generated ROOT/build")
    return path


def inspected_bound(manifest: dict, artifact: dict, directory: Path, frozen: str, case: str) -> dict:
    require(isinstance(manifest, dict) and manifest.get("source_sha256") == frozen
            and type(manifest.get("source_fingerprint_version")) is int and manifest["source_fingerprint_version"] == 3
            and manifest.get("kernel_feature") in FEATURES.values() and manifest.get("loader_feature") == "framebuffer"
            and manifest.get("sdk_runtime") is False and manifest.get("document_session") is False,
            "Wrong/stale paired native Materiaal/framebuffer build")
    require(isinstance(artifact, dict) and set(artifact) == ARTIFACT_KEYS | ({"save_conflict_fixture"} if case == "conflict" else set())
            and artifact["passed"] is True and artifact["native_runtime_performed"] is False and artifact["probe_controller"] is True
            and isinstance(artifact["apps"], list) and len(artifact["apps"]) == len(NAMES)
            and manifest.get("materiaal") == artifact, "Missing/unbound eight-process build inspection")
    kernel = private_path(directory / "esp/kernel.elf", regular=True).read_bytes()
    expected = {}
    for name, item in zip(NAMES, artifact["apps"]):
        require(isinstance(item, dict) and set(item) == {"name", "sha256", "elf"} and item["name"] == name
                and isinstance(item["sha256"], str) and HEX.fullmatch(item["sha256"]), "Wrong/reordered userspace image")
        image = private_path(directory / f"inputs/{name}.elf", regular=True)
        require(sha256(image) == item["sha256"] and inspect_user(image) == item["elf"] and image.read_bytes() in kernel,
                "Changed/nonembedded/uninspected userspace image")
    for key, name in (("kernel", "esp/kernel.elf"), ("loader", "esp/EFI/BOOT/BOOTX64.EFI")):
        details = manifest.get(key)
        require(isinstance(details, dict) and isinstance(details.get("sha256"), str) and HEX.fullmatch(details["sha256"])
                and sha256(private_path(directory / name, regular=True)) == details["sha256"], "Changed kernel/loader bytes")
        expected[name] = details["sha256"]
    files = set()
    for path in (directory / "esp").rglob("*"):
        private_path(path)
        if path.is_file(): files.add(path.relative_to(directory).as_posix())
    require(files == set(expected), "Unexpected ESP input")
    return {"manifest": manifest, "artifact": artifact, "expected": expected}


def validate_build(build: Path, frozen: str, case: str) -> dict:
    build = build_path(build)
    require(case in FEATURES and isinstance(frozen, str) and HEX.fullmatch(frozen), "Wrong case/source fingerprint")
    manifest = load_json(private_path(build / "manifest.json", regular=True))
    artifact = load_json(private_path(build / "users/materiaal/build-report.json", regular=True))
    require(manifest.get("kernel_feature") == FEATURES[case], "Build the exact requested diagnostic case first")
    # Inspect in-place through a read-only view of the selected build layout.
    # The run layout names the eight immutable copies under inputs/ instead.
    require(isinstance(artifact, dict) and isinstance(artifact.get("apps"), list) and len(artifact["apps"]) == len(NAMES),
            "Missing eight real user executables")
    require(manifest.get("source_sha256") == frozen and manifest.get("loader_feature") == "framebuffer"
            and manifest.get("source_fingerprint_version") == 3 and type(manifest.get("source_fingerprint_version")) is int
            and manifest.get("materiaal") == artifact and artifact.get("passed") is True
            and artifact.get("native_runtime_performed") is False and artifact.get("probe_controller") is True
            and set(artifact) == ARTIFACT_KEYS | ({"save_conflict_fixture"} if case == "conflict" else set())
            and manifest.get("sdk_runtime") is False and manifest.get("document_session") is False,
            "Wrong or stale build/artifact manifest")
    kernel = private_path(build / "esp/kernel.elf", regular=True).read_bytes()
    for name, item in zip(NAMES, artifact["apps"]):
        path = private_path(build / f"users/materiaal/{name}.elf", regular=True)
        require(isinstance(item, dict) and set(item) == {"name", "sha256", "elf"} and item["name"] == name
                and isinstance(item["sha256"], str) and HEX.fullmatch(item["sha256"])
                and sha256(path) == item["sha256"] and inspect_user(path) == item["elf"] and path.read_bytes() in kernel,
                "Unbound actual user ELF")
    expected = {}
    for key, name in (("kernel", "esp/kernel.elf"), ("loader", "esp/EFI/BOOT/BOOTX64.EFI")):
        details=manifest.get(key)
        require(isinstance(details, dict) and isinstance(details.get("sha256"), str) and HEX.fullmatch(details["sha256"])
                and sha256(private_path(build / name, regular=True)) == details["sha256"], "Changed ESP executable")
        expected[name] = details["sha256"]
    files=set()
    for path in (build / "esp").rglob("*"):
        private_path(path)
        if path.is_file(): files.add(path.relative_to(build).as_posix())
    require(files == set(expected), "Unexpected ESP file")
    return {"manifest":manifest,"artifact":artifact,"expected":expected}


def qemu_arguments(qemu: str, machine: str, transport: str, case: str) -> list[str]:
    require(machine == qemu_machine(machine) and transport in ("unix", "pipe") and case in FEATURES, "Wrong VM profile")
    return [qemu,"-machine",machine,"-accel","tcg,thread=single","-cpu","qemu64","-smp","1","-m","256M",
            "-nodefaults","-display","none","-monitor","none","-serial","file:serial.txt" if transport == "pipe" else "stdio",
            "-nic","none","-no-reboot","-device","VGA,vgamem_mb=16,romfile=VGA.rom",
            "-qmp","stdio" if transport == "pipe" else "unix:qmp.sock,server=on,wait=off",
            "-drive","if=pflash,unit=0,format=raw,readonly=on,file=OVMF_CODE.fd",
            "-drive","if=pflash,unit=1,format=raw,file=OVMF_VARS.fd",
            "-drive","if=virtio,index=0,format=raw,readonly=on,file=fat:esp",
            "-drive",f"if=none,id=volume,format=raw,cache=writeback,readonly={'on' if case == 'recover' else 'off'},file=volume.img",
            "-device","virtio-blk-pci,drive=volume,id=volblk,addr=0x5,disable-legacy=on,num-queues=1,queue-size=8,serial=NOS-SYSTEM-TEST",
            "-object","rng-random,id=rng0,filename=/dev/urandom",
            "-device","virtio-rng-pci,rng=rng0,id=rng,addr=0x6,disable-legacy=on,max-bytes=1048576,period=1000",
            "-device","isa-debug-exit,iobase=0xf4,iosize=0x04"]


def serial_bytes(directory: Path) -> bytes:
    with private_path(directory / "serial.txt",regular=True).open("rb") as stream: raw=stream.read(SERIAL_LIMIT+1)
    require(len(raw) <= SERIAL_LIMIT,"Oversized native transcript")
    return raw


def frame_bytes(directory: Path, name: str) -> bytes:
    path=private_path(directory / f"{name}.ppm",regular=True)
    require(path.stat().st_size <= WIDTH*HEIGHT*3+128,"Oversized actual screenshot")
    raw=path.read_bytes();require(ppm(raw)[:2] == (WIDTH,HEIGHT),"Wrong actual GOP dimensions")
    return raw


def diagnostic_exit_grace(process, directory: Path) -> None:
    """At most one second to preserve native fatal diagnostics and raw exit.
    This never changes a failure into success or extends the acceptance timer.
    """
    if process.poll() is not None:
        return
    try:
        raw=serial_bytes(directory)
    except (OSError,ValueError):
        return
    if not any(marker in raw for marker in (b"MATERIAAL:TIMEOUT_SLOT:",b"MATERIAAL:FAIL:",b"PANIC")):
        return
    try:
        process.wait(timeout=1.0)
    except subprocess.TimeoutExpired:
        return


def guest_diagnostics(raw: bytes) -> dict:
    """Extract bounded failure-only timeout counters; never use them as proof."""
    require(isinstance(raw, bytes) and len(raw) <= SERIAL_LIMIT, "Oversized diagnostic transcript")
    lines = raw.decode("utf-8", "replace").splitlines()
    slots = []
    current = None
    for line in lines:
        match = re.fullmatch(r"MATERIAAL:TIMEOUT_SLOT:([0-9]{20})", line)
        if match:
            slot = int(match[1])
            require(slot < 8, "Invalid native timeout diagnostic slot")
            current = {"slot": slot, "words": []}
            slots.append(current)
            continue
        if current is None:
            continue
        match = re.fullmatch(r"MATERIAAL:AT:([0-9]{20})", line)
        if match:
            offset = int(match[1])
            require(offset in (40, 192, 240, 400, 408, 416, 424, 432, 440, 472, 480, 488, 496),
                    "Invalid native timeout diagnostic offset")
            current["pending_offset"] = offset
            continue
        match = re.fullmatch(r"MATERIAAL:VALUE:([0-9]{20})", line)
        if match and "pending_offset" in current:
            current["words"].append({"offset": current.pop("pending_offset"), "value": int(match[1])})
            continue
        if line.startswith("MATERIAAL:") and not line.startswith(("MATERIAAL:AT:", "MATERIAAL:VALUE:")):
            current = None
    for slot in slots:
        require("pending_offset" not in slot, "Incomplete native timeout diagnostic")
    return {
        "guest_timeout": any(line.startswith("MATERIAAL:TIMEOUT_SLOT:") for line in lines),
        "guest_failure": "MATERIAAL:FAIL:TIMEOUT" in lines,
        "slots": slots,
    }


def replay(report: dict, directory: Path, frozen: str) -> dict:
    """Recompute the proof from frozen bytes, never trust a stored passed flag."""
    case=report.get("case");require(case in FEATURES,"Unknown recorded case")
    require(isinstance(frozen,str) and HEX.fullmatch(frozen)
            and isinstance(report.get("qemu_entry_path"),str) and report["qemu_entry_path"]
            and all(isinstance(report.get(name),str) and HEX.fullmatch(report[name])
                    for name in ("qemu_entry_sha256","qemu_implementation_sha256")),
            "Missing source/tool identities")
    build=directory.parent.parent
    portable=report.get("cwd") != str(directory)
    qmp_dir=Path(".") if portable else directory
    if portable:
        run=build_reference(directory,build)
        implementation=report.get("qemu_implementation_path")
        require(directory.parent.name == "run" and report.get("cwd") == report.get("run_directory") == run
                and report.get("build_directory") == build.relative_to(ROOT).as_posix()
                and report["qemu_entry_path"] == "qemu-system-x86_64"
                and isinstance(implementation,str) and implementation not in ("","..")
                and Path(implementation).name == implementation,"Recorded probe paths differ")
    else:
        require(report.get("run_directory",str(directory)) == str(directory)
                and report.get("build_directory",str(build)) == str(build),"Recorded legacy paths differ")
    actual_hashes=artifact_hashes(directory)
    require(report.get("artifact_sha256") == actual_hashes,"Captured artifact hash set changed")
    require(report.get("source_sha256") == frozen and report.get("source_fingerprint_version") == 3
            and type(report.get("source_fingerprint_version")) is int and report.get("kernel_feature") == FEATURES[case]
            and report.get("profile") == f'{report.get("machine")}/qemu64/TCG/1CPU/256MiB/VGA/PS2'
            and type(report.get("raw_qemu_exit")) is int and report["raw_qemu_exit"] == 33
            and report.get("timed_out") is False
            and report.get("command") == qemu_arguments(report.get("qemu_entry_path"),report.get("machine"),report.get("qmp_transport"),case),
            "Recorded VM run/profile/exit differs")
    frozen_files=report.get("frozen_artifacts")
    names={"esp/kernel.elf","esp/EFI/BOOT/BOOTX64.EFI","OVMF_CODE.fd","OVMF_VARS.template.fd","VGA.rom","inputs/manifest.json","inputs/build-report.json"}
    names |= {f"inputs/{name}.elf" for name in NAMES}
    require(isinstance(frozen_files,dict) and set(frozen_files) == names,"Wrong frozen input set")
    for name,value in frozen_files.items():
        require(isinstance(value,str) and HEX.fullmatch(value) and sha256(private_path(directory/name,regular=True)) == value,
                "Frozen run input changed")
    manifest=load_json(private_path(directory/"inputs/manifest.json",regular=True))
    artifact=load_json(private_path(directory/"inputs/build-report.json",regular=True))
    require(manifest.get("kernel_feature") == FEATURES[case],"Wrong case kernel")
    inspected_bound(manifest,artifact,directory,frozen,case)
    raw=serial_bytes(directory)
    require(report.get("stdout") == raw.decode("utf-8","strict"),"Reported serial differs from actual bytes")
    parsed=transcript(raw,case,final=True);phases(parsed,case,complete=True)
    validate_qmp(load_json(private_path(directory/"qmp-trace.json",regular=True)),qmp_dir,case)
    stages=report.get("stages")
    require(isinstance(stages,list) and [s.get("phase") for s in stages] == list(PHASES[case]),"Missing/extra captured stages")
    requests=qmp_requests(qmp_dir,case);previous=0;previous_generation=0
    for stage,name in zip(stages,PHASES[case]):
        require(set(stage) == {"phase","snapshot","serial_size","serial_sha256","qmp_index"}
                and type(stage["serial_size"]) is int and previous < stage["serial_size"] <= len(raw)
                and hashlib.sha256(raw[:stage["serial_size"]]).hexdigest() == stage["serial_sha256"],"Changed stage serial prefix")
        prefix=transcript(raw[:stage["serial_size"]],case)
        observed=capture_snapshot(prefix,case,name)
        require(json.dumps(observed,sort_keys=True) == json.dumps(stage["snapshot"],sort_keys=True)
                and observed is not None and observed["PRESENTED_GEN"] > previous_generation,
                "Stage is not bound to the current live complete serial snapshot")
        require(type(stage["qmp_index"]) is int and 1 <= stage["qmp_index"] <= len(requests)
                and requests[stage["qmp_index"]-1] == {"execute":"screendump","arguments":{"filename":str(qmp_dir/f"{name}.ppm")},"id":stage["qmp_index"]},
                "Captured stage is not bound to its actual screendump")
        previous=stage["serial_size"]
        previous_generation=observed["PRESENTED_GEN"]
    pixels=validate_frames({name:frame_bytes(directory,name) for name in PHASES[case]},case)
    before=private_path(directory/"volume.before.img",regular=True);after=private_path(directory/"volume.after.img",regular=True)
    check_image(before);check_image(after)
    require(sha256(before) == report.get("before_sha256") and sha256(after) == report.get("after_sha256"),"Disk snapshot hash mismatch")
    active=private_path(directory/"volume.img",regular=True);check_image(active)
    require(active.read_bytes() == after.read_bytes(), "The active QEMU disk differs from the inspected afterimage")
    if case not in FRESH_CASES:
        require(isinstance(report.get("parent_run"),str), "Cold replay requires its actual parent")
        parent_path=Path(report["parent_run"])
        if portable:
            require(parent_path.parent == Path("run") and parent_path.as_posix() == report["parent_run"],
                    "Cold parent must use its build-relative run path")
            parent_path=build/parent_path
        parent_image,parent=parent_run(parent_path,build,frozen,FR_O03_PARENTS.get(case,"normal"))
        require(parent["after_sha256"] == report["before_sha256"] and parent_image.read_bytes() == before.read_bytes()
                and parent.get("machine") == report.get("machine") and parent.get("profile") == report.get("profile")
                and parent.get("qemu_entry_sha256") == report.get("qemu_entry_sha256")
                and parent.get("qemu_implementation_sha256") == report.get("qemu_implementation_sha256"),
                "Cold run is not the same-profile byte-exact continuation of its checked normal parent")
        same_inputs=("esp/EFI/BOOT/BOOTX64.EFI","OVMF_CODE.fd","OVMF_VARS.template.fd","VGA.rom",*[f"inputs/{name}.elf" for name in NAMES])
        require(all(parent["frozen_artifacts"][name] == frozen_files[name] for name in same_inputs),
                "Cold loader/firmware/userspace profile differs from its normal parent")
        if case == "recover":
            require(before.read_bytes() == after.read_bytes(),"Cold readonly run changed disk bytes")
            oracle=disk_oracle(after.read_bytes())
        else:
            old,new=granted_volume(before.read_bytes()),granted_volume(after.read_bytes())
            oracle=fr_o03_check(case,volume.choose(old),volume.choose(new),
                                lambda v:volume.content(old,v),lambda v:volume.content(new,v))
            if case in PURGES:
                revisions = {s["SAVED_REVISION"] for s in parsed["snapshots"] if s["SAVE_ACKS"]}
                require(revisions == {oracle["revision"]}, "Save response differs from the reused slot on disk")
    else:
        require(report.get("parent_run") is None,"Normal replay cannot reference another run")
        data=before.read_bytes()
        require(all(data[i*volume.SECTOR:(i+1)*volume.SECTOR] == (bytes(volume.SECTOR) if volume.FIRST <= i < volume.FIRST+volume.VOLUME_SECTORS else volume.outside(i)) for i in range(volume.IMAGE_SECTORS)),"Normal run was not the canonical empty generated image")
        oracle=(conflict_oracle if case == "conflict" else disk_oracle)(after.read_bytes())
    return {"native":parsed,"phases":{stage["phase"]:stage["snapshot"] for stage in stages},"frames":pixels,"disk":oracle}


def artifact_hashes(directory: Path, *, exclude: tuple[Path, ...] = ()) -> dict:
    return {p.relative_to(directory).as_posix():sha256(private_path(p,regular=True))
            for p in directory.rglob("*") if p not in exclude and p.is_file() and p.name != "result.json"}


def parent_run(path: Path, build: Path, frozen: str, expected: str = "normal") -> tuple[Path, dict]:
    directory=private_path(Path(path)).resolve(strict=True)
    require(directory.parent == (build/"run").resolve() and directory.name.startswith("materiaal-"),"Cold parent must be an owned generated run")
    report=load_json(private_path(directory/"result.json",regular=True))
    require(isinstance(report,dict) and report.get("passed") is True and report.get("case") == expected,"Cold parent must be a complete passing "+expected+" case")
    replay(report,directory,frozen)
    return private_path(directory/"volume.after.img",regular=True),report


def run_materiaal_probe(*,case="normal",build_directory=BUILD,run_root=None,parent=None,machine=None,
                       qmp_transport="pipe",vga_rom=None,vga_rom_sha256=None,timeout=240) -> dict:
    require(sys.platform == "linux" and case in FEATURES,"Linux/private-QMP diagnostic case required")
    require(type(timeout) in (int,float) and 1 <= timeout <= 240,"Unbounded VM timeout")
    require(qmp_transport in ("unix","pipe"),"Unknown QMP transport")
    machine=qemu_machine(machine);build=build_path(Path(build_directory));build.mkdir(parents=True,exist_ok=True)
    run_root=private_path(build/"run" if run_root is None else Path(run_root)).resolve()
    require(run_root == build/"run","Runs must use the dedicated BUILD/run directory")
    run_root.mkdir(parents=True,exist_ok=True)
    report_path=private_path(build/"materiaal-probe-report.json")
    publish_json(report_path,{"passed":False,"stage":"preflight","case":case})
    frozen=source_hash();bound=validate_build(build,frozen,case)
    require((parent is None) == (case in FRESH_CASES),"Cold cases require one validated parent; fresh cases accept no parent/disk")
    parent_image,parent_report=parent_run(parent,build,frozen,FR_O03_PARENTS.get(case,"normal")) if parent else (None,None)
    env=environment();qemu=shutil.which("qemu-system-x86_64",path=env["PATH"]);require(qemu is not None,"Missing existing QEMU")
    entry=external_file(Path(qemu),256*1024*1024);entry_hash=sha256(entry)
    require(vga_rom is not None and (vga_rom_sha256 is None or isinstance(vga_rom_sha256,str) and HEX.fullmatch(vga_rom_sha256)),"Explicit existing VGA ROM required")
    code,variables=firmware()
    directory=private_path(run_root/("materiaal-"+case+"-"+uuid.uuid4().hex[:10]));directory.mkdir()
    require(qmp_transport != "unix" or len(os.fsencode(directory/"qmp.sock")) < 104,"Long QMP path; use pipe transport")
    (directory/"inputs").mkdir();inputs={}
    for source,name in ((code,"OVMF_CODE.fd"),(variables,"OVMF_VARS.template.fd"),(vga_rom,"VGA.rom")):
        source=external_file(Path(source),1024*1024 if name == "VGA.rom" else 16*1024*1024)
        publish(directory/name,source.read_bytes());inputs[name]=sha256(directory/name)
    require(vga_rom_sha256 is None or inputs["VGA.rom"] == vga_rom_sha256,"Wrong explicitly pinned VGA ROM")
    publish(directory/"OVMF_VARS.fd",(directory/"OVMF_VARS.template.fd").read_bytes())
    for name,expected in bound["expected"].items():
        path=directory/name;path.parent.mkdir(parents=True,exist_ok=True);publish(path,private_path(build/name,regular=True).read_bytes())
        require(sha256(path) == expected,"ESP changed during snapshot");inputs[name]=expected;path.chmod(0o444)
    for name,item in zip(NAMES,bound["artifact"]["apps"]):
        publish(directory/f"inputs/{name}.elf",private_path(build/f"users/materiaal/{name}.elf",regular=True).read_bytes())
        require(sha256(directory/f"inputs/{name}.elf") == item["sha256"],"ELF changed during copy");inputs[f"inputs/{name}.elf"]=item["sha256"]
    for name,value in (("manifest.json",bound["manifest"]),("build-report.json",bound["artifact"])):
        publish_json(directory/"inputs"/name,value);inputs["inputs/"+name]=sha256(directory/"inputs"/name)
    if case in FRESH_CASES: volume.create_image(directory/"volume.img","empty")
    else: publish(directory/"volume.img",parent_image.read_bytes())
    check_image(directory/"volume.img");publish(directory/"volume.before.img",(directory/"volume.img").read_bytes())
    before=sha256(directory/"volume.before.img")
    require(case in FRESH_CASES or before == parent_report["after_sha256"],"Broken cold disk chain")
    command=qemu_arguments(qemu,machine,qmp_transport,case)
    run=build_reference(directory,build)
    scrubber=Scrubber(root=str(ROOT),build=str(build),home=str(Path.home()))
    report={"schema_version":1,"passed":False,"scope":"partial native GUI/input/document chain on generated plaintext fixture; not full Materiaal, encrypted durable storage, release or physical hardware acceptance",
            "case":case,"source_sha256":frozen,"source_fingerprint_version":3,"kernel_feature":FEATURES[case],
            "source_commit":subprocess.check_output(["git","rev-parse","HEAD"],cwd=ROOT,text=True).strip(),
            "run_directory":run,"build_directory":build.relative_to(ROOT).as_posix(),"cwd":run,"command":[Path(qemu).name,*command[1:]],
            "qemu_entry_path":Path(qemu).name,"qemu_entry_sha256":entry_hash,"machine":machine,"qmp_transport":qmp_transport,
            "profile":f"{machine}/qemu64/TCG/1CPU/256MiB/VGA/PS2",
            "qemu_version":subprocess.check_output([qemu,"--version"],env=env,text=True,timeout=10).strip(),
            "frozen_artifacts":inputs,"before_sha256":before,"raw_qemu_exit":None,"timed_out":False,"timeout_s":timeout,
            "parent_run":build_reference(parent_image.parent,build) if parent_image else None,
            "stages":[],"checks":{},"visual_quality_acceptance":False}
    publish_json(report_path,report);publish_json(directory/"result.json",report)
    process=control=None;trace=[];start=time.monotonic();deadline=start+timeout
    try:
        require(source_hash() == frozen,"Source changed while preparing VM")
        with (directory/"serial.txt").open("xb") as stdout,(directory/"stderr.txt").open("xb") as stderr:
            process=subprocess.Popen(command,cwd=directory,env=env,stdout=subprocess.PIPE if qmp_transport == "pipe" else stdout,
                                     stdin=subprocess.PIPE if qmp_transport == "pipe" else subprocess.DEVNULL,stderr=stderr,bufsize=0)
            try:
                control=QmpPipe(process,deadline) if qmp_transport == "pipe" else Qmp(directory/"qmp.sock",deadline,process)
                implementation=external_file(Path(os.readlink(f"/proc/{process.pid}/exe")),256*1024*1024)
                report["qemu_implementation_path"]=implementation.name;report["qemu_implementation_sha256"]=sha256(implementation)
                for name,group in qmp_groups(Path("."),case):
                    for request in group:
                        if request["execute"] == "screendump":
                            while True:
                                raw=serial_bytes(directory);parsed=transcript(raw,case)
                                current=capture_snapshot(parsed,case,name)
                                if current is not None: break
                                require(time.monotonic() < deadline and process.poll() is None,"Guest did not complete actual UI phase "+name)
                                time.sleep(0.01)
                            control.command(request["execute"],request["arguments"])
                            frame_bytes(directory,name)
                            report["stages"].append({"phase":name,"snapshot":current,"serial_size":len(raw),
                                                     "serial_sha256":hashlib.sha256(raw).hexdigest(),"qmp_index":len(control.trace)})
                        else:
                            # The first input follows an observed ready frame;
                            # F12 is last and follows the real reopened capture.
                            require(report["stages"],"No native ready/focus/frame proof before QMP input")
                            control.command(request["execute"],request["arguments"])
                            remaining=deadline-time.monotonic();require(remaining>0,"Shared VM deadline exceeded")
                            time.sleep(min(0.08,remaining))
                report["raw_qemu_exit"]=process.wait(timeout=max(0.01,deadline-time.monotonic()))
                require(time.monotonic()<deadline,"Native run exceeded its deadline")
            finally:
                if sys.exc_info()[0] is not None:
                    diagnostic_exit_grace(process,directory)
                if control is not None:trace=control.trace;control.close()
                if process.poll() is None:process.kill();process.wait(timeout=10)
                if report["raw_qemu_exit"] is None:report["raw_qemu_exit"]=process.returncode
        publish_json(directory/"qmp-trace.json",trace)
        publish(directory/"volume.after.img",private_path(directory/"volume.img",regular=True).read_bytes())
        report["after_sha256"]=sha256(directory/"volume.after.img");report["stdout"]=serial_bytes(directory).decode("utf-8","strict")
        report["artifact_sha256"]=artifact_hashes(directory)
        report["observed"]=replay(report,directory,frozen)
        report["checks"]={"native_transcript_qmp_pixels_disk_recomputed":True,"source_unchanged":source_hash() == frozen,
                          "qemu_entry_unchanged":sha256(entry) == entry_hash,"qemu_implementation_unchanged":sha256(implementation) == report["qemu_implementation_sha256"]}
        validate_build(build,frozen,case);report["checks"]["current_build_unchanged"]=True
        report["passed"]=all(report["checks"].values())
    except Exception as error:
        report["error"]=scrubber.text(f"{type(error).__name__}: {error}")
        report["timed_out"]=isinstance(error,(TimeoutError,subprocess.TimeoutExpired)) or time.monotonic()>=deadline
        try:
            diagnostics = guest_diagnostics(serial_bytes(directory))
            report["guest_timeout"] = diagnostics["guest_timeout"]
            if diagnostics["guest_timeout"] or diagnostics["guest_failure"]:
                report["guest_diagnostics"] = diagnostics
            report["timed_out"] |= diagnostics["guest_timeout"] or diagnostics["guest_failure"]
        except (OSError,ValueError) as diagnostic_error:
            report["guest_diagnostics_error"] = scrubber.text(f"{type(diagnostic_error).__name__}: {diagnostic_error}")
    finally:
        if process is not None and process.poll() is None:process.kill();process.wait(timeout=10)
        publish_json(directory/"qmp-trace.json",trace)
        if (directory/"serial.txt").is_file():
            try:report["stdout"]=serial_bytes(directory).decode("utf-8","replace")
            except (OSError,ValueError) as error:
                report["passed"]=False
                report["serial_error"]=scrubber.text(str(error))
        image=directory/"volume.img"
        if image.is_file():
            try:
                check_image(image)
            except (OSError,ValueError) as error:
                report["passed"]=False
                report["disk_error"]=scrubber.text(str(error))
            else:
                publish(directory/"volume.after.img",image.read_bytes());report["after_sha256"]=sha256(directory/"volume.after.img")
        socket=directory/"qmp.sock"
        if socket.exists() and stat.S_ISSOCK(socket.lstat().st_mode):socket.unlink()
        report["duration_s"]=time.monotonic()-start
        report["artifact_sha256"]=artifact_hashes(directory,exclude=(image,) if "disk_error" in report else ())
        publish_json(directory/"result.json",report);publish_json(report_path,report)
    return report


if __name__ == "__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--case",choices=tuple(FEATURES),default="normal")
    parser.add_argument("--build-dir",type=Path,default=BUILD)
    parser.add_argument("--run-root",type=Path)
    parser.add_argument("--parent",type=Path)
    parser.add_argument("--machine",choices=("pc-q35-10.0","pc-q35-8.2","pc-q35-7.2"))
    parser.add_argument("--qmp-transport",choices=("unix","pipe"),default="pipe")
    parser.add_argument("--vga-rom",type=Path,required=True)
    parser.add_argument("--vga-rom-sha256")
    parser.add_argument("--timeout",type=int,default=240)
    args=parser.parse_args()
    result=run_materiaal_probe(case=args.case,build_directory=args.build_dir,run_root=args.run_root,parent=args.parent,
                              machine=args.machine,qmp_transport=args.qmp_transport,vga_rom=args.vga_rom,
                              vga_rom_sha256=args.vga_rom_sha256,timeout=args.timeout)
    print(f'Materiaal {args.case}: passed={result["passed"]}; raw={result["raw_qemu_exit"]}; {result["run_directory"]}')
    if "error" in result:print(result["error"])
    raise SystemExit(0 if result["passed"] else 1)
