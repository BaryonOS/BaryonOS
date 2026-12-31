#!/usr/bin/env python3
"""Protected projects in the networked desktop (kernel feature test-window-session-projects).

A probe client in place of Files creates one project through the resident
project service, and at every later start reopens it, checks its text and saves
the next revision. QEMU logs every write of the first start. The gate then

* restarts the finished disk twice;
* cuts the power after every single logged write: the volume oracle must read
  each of those disks, and no project may exist before its key state does. Each
  distinct outcome also starts natively, at its first and its last write;
* starts with a damaged, unreadable, rewritten, deleted and lost key state and
  with a damaged project. All must be refused without a change to the disk, or
  for the lost key state without a change to the project.

With kernel feature test-window-session-projects-end the service faults while its
client waits for an answer; that build gets one start. After the fault a setting is
changed with the keyboard, and the shell must show the saved change.

Every start must reach a running desktop and keep it. Writes are cut in the order in which
the device received them; loss of an unflushed write behind a later one, physical
disks and rollback of the whole volume are outside this gate."""
from __future__ import annotations

import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import struct
import time
import uuid

from common import BUILD, environment, sha256, source_hash
from product_serial import normalise_serial
from run_fpu import private_path, publish, publish_json
import run_window_session_net as net
import volume_disk as v

FEATURE = "test-window-session-projects"
FAULT = FEATURE + "-end"
PROJECT, KEYS, SETTINGS = 24, 8, 16
SCOPE = v.VOLUME_SECTORS_V5
# Bytes of its 64 KiB stack that each service may use.
STACKS = {b"PROJECTS:STACK": 48 << 10, b"PROJECTS:VOLUME_STACK": 56 << 10}
LINE = re.compile(rb"WINDOW:((?:PROJECTS:)?[A-Z_:]+):([0-9]{20})")
LOG = "driver=raw,file.driver=blklogwrites,file.file.filename=volume.img,file.log.filename=writes.log"
DRIVE = "if=none,id=volume,format=raw,cache=writeback,file=volume.img"
READY = 255  # five app slots, compositor, input source and input policy
ENDED = b"WINDOW:PROJECTS:ENDED:"
WORKERS = min(8, os.cpu_count() or 1)


def outcome(serial: bytes) -> dict:
    """What init, the service and the probe reported, without repeated values."""
    seen: dict[str, list[int]] = {}
    for name, value in LINE.findall(normalise_serial(serial)):
        values = seen.setdefault(name.decode().removeprefix("PROJECTS:"), [])
        if not values or values[-1] != int(value):
            values.append(int(value))
    return {name.lower(): [x for x in seen.get(name, []) if x or not name.startswith(("KEY", "SERV"))]
            for name in ("KEY_STATE", "ADMIN_HELD", "SERVING", "ENDED", "FAULT_SLOT", "INVALID_RETURN_SLOT", "EXIT_SLOT",
                         "EXIT_CODE", "EXIT_STEP", "PROBE:STATUS", "PROBE:FOUND", "PROBE:SAVED")}


def desktop(serial: bytes, after: bytes = b"") -> list[int]:
    """Setting records the shell showed after the first `after`; init must have every process ready."""
    serial = normalise_serial(serial)
    ready = [int(value) for name, value in LINE.findall(serial) if name == b"INITMASK"]
    shown = [int(value) for name, value in LINE.findall(serial.partition(after)[2] if after else serial)
             if name == b"SETTINGS:SHOWN" and int(value)]
    if ready[-1:] != [READY] or not shown:
        raise ValueError(f"no running desktop: ready {ready[-1:]}, settings shown {shown}")
    return shown


def verdict(serial: bytes, wanted: dict, feature: str) -> tuple[bool, str | None]:
    """Whether the start did what it had to, with every reason why not."""
    healthy, error = net.evaluate_product("no-nic", serial, feature=feature)
    got = outcome(serial)
    reasons = [error] if error else []
    if got != wanted:
        reasons.append(f"{got}, expected {wanted}")
    try:
        desktop(serial, ENDED if feature == FAULT else b"")
    except ValueError as missing:
        reasons.append(str(missing))
    return healthy and not reasons, "; ".join(reasons) or None


class InputAfterFault(net.SettingsInput):
    """Change Motion over QMP once the service has ended."""

    def __call__(self, serial, process):
        if ENDED in serial:
            super().__call__(serial, process)


def stack_use(serial: bytes) -> list[int]:
    """Bytes of stack that the project service and the volume service used."""
    found = [(name, int(value)) for name, value in LINE.findall(normalise_serial(serial)) if name in STACKS]
    if [name for name, _ in found] != list(STACKS) or any(not 0 < used <= STACKS[name] for name, used in found):
        raise ValueError(f"unexpected stack use {found}")
    return [used for _, used in found]


def expected(keys: list[int], serving: int, status: int, found: int, saved: int, step: int = 0) -> dict:
    # Init must have lost its links for key management once the key state is settled.
    return {"key_state": keys, "admin_held": [0], "serving": [serving], "ended": [], "fault_slot": [], "invalid_return_slot": [],
            "exit_slot": [3], "exit_code": [int(step != 0)], "exit_step": [step],
            "probe:status": [status], "probe:found": [found], "probe:saved": [saved]}


def works(found: int, *, fresh: bool = False) -> dict:
    return expected([1, 2] if fresh else [2], 1, 1, found, (found or 1) + 2)


REFUSED = expected([3], 2, 2, 0, 0)
# The client still waits when the runner stops: no exit and no result.
FAULTED = {name: [] for name in REFUSED} | {"key_state": [1, 2], "admin_held": [0], "serving": [1], "ended": [0],
                                            "invalid_return_slot": [12]}


def objects(image: bytes, *also: int) -> tuple[int, ...]:
    """Revisions of the key state, the project and `also`; every retained byte verified."""
    known = (KEYS, PROJECT, *also)
    state = v.analyse(image, frozenset(known), SCOPE)["objects"]
    present = {i for i, entry in enumerate(state) if entry["present"]}
    if present - set(known):
        raise ValueError(f"unexpected objects {sorted(present)}")
    return tuple(state[i]["revision"] if i in present else 0 for i in known)


def writes(log: bytes) -> list[tuple[int, bytes]]:
    """The (offset, data) writes of a QEMU blklogwrites file, in device order."""
    magic, version, count, size = struct.unpack_from("<QQQI", log)
    if (magic, version) != (0x6A736677736872, 1):
        raise ValueError("not a write log")
    at, out = size, []
    for _ in range(count):
        sector, sectors, flags, _ = struct.unpack_from("<QQQQ", log, at)
        at += size
        if flags & ~3:
            raise ValueError("only writes and flushes were expected")
        if sectors:
            out.append((sector * size, log[at:at + sectors * size]))
            at += sectors * size
    if at != len(log):
        raise ValueError("truncated write log")
    return out


def cuts(blank: bytes, log: list[tuple[int, bytes]], final: bytes) -> tuple[dict[str, bytes], list[dict]]:
    """Every power cut, checked by the oracle, and the disks that must also start."""
    image, states, disks = bytearray(blank), [], []
    for offset, data in [(0, b""), *log]:
        image[offset:offset + len(data)] = data
        disks.append(bytes(image))
        states.append(objects(disks[-1]))
        if states[-1][1] and not states[-1][0]:
            raise ValueError(f"write {len(states) - 1} left a project without a key state")
    if disks[-1] != final:
        raise ValueError("the write log does not reproduce the disk")
    order = list(dict.fromkeys(states))
    if order != sorted(order) or order != [(0, 0), (1, 0), (1, 1), (1, 2), (1, 3)]:
        raise ValueError(f"unexpected order of durable states {order}")
    chosen, summary = {}, []
    for state in order:
        first, last = states.index(state), len(states) - 1 - states[::-1].index(state)
        summary.append({"key_state": state[0], "project": state[1], "first_write": first, "last_write": last})
        chosen |= {f"cut-{n}": disks[n] for n in {first, last}}
    return chosen, summary


def edit(image: bytes, index: int, change=None) -> bytes:
    """Commit `change(entry, clocks)` on object `index`. Without it, damage its data and
    repair every volume checksum, so that only the owner can notice."""
    base, volume = v.FIRST * v.SECTOR, bytearray(image)
    table = v.choose(image[base:base + SCOPE * v.SECTOR], allow_v5=True)
    entry = table["entries"][index]
    if change:
        change(entry, table["clocks"])
    else:
        current = entry["current"]
        data = bytearray(v.content(image[base:base + SCOPE * v.SECTOR], current))
        data[-1] ^= 1
        for i, chunk in enumerate(current["chunks"]):
            part = data[i * v.CHUNK:(i + 1) * v.CHUNK]
            at = base + (v.DATA_START + chunk * v.CHUNK_SECTORS) * v.SECTOR
            volume[at:at + len(part)] = part
            current["sums"][i] = v.fnv(bytes(part))
        current["content_sum"] = v.fnv(bytes(data))
    generation = table["generation"] + 1
    table["clocks"][0] = generation - sum(table["clocks"][1:])
    for i, sector in enumerate(v.encode_table(generation, table["request_id"], table["entries"],
                                              table["collections"], table["clocks"], table["format"])):
        at = base + v.address(generation % 2, i) * v.SECTOR
        volume[at:at + v.SECTOR] = sector
    return bytes(volume)


def damaged_disks(image: bytes) -> dict[str, bytes]:
    def rewrite(entry, clocks):
        clocks[1] += 1
        entry["revision"] = entry["current"]["revision"] = clocks[1]

    def delete(entry, clocks):
        clocks[1] += 1
        entry.update(v.empty_entry(), revision=clocks[1],
                     **{name: entry[name] for name in ("request_id", "created", "modified")})

    def lose(entry, clocks):
        clocks[1] = 0
        entry.update(v.empty_entry())

    base = v.FIRST * v.SECTOR
    chunk = v.choose(image[base:base + SCOPE * v.SECTOR], allow_v5=True)["entries"][KEYS]["current"]["chunks"][0]
    unreadable = bytearray(image)
    unreadable[base + (v.DATA_START + chunk * v.CHUNK_SECTORS) * v.SECTOR] ^= 1
    return {"keys-damaged": edit(image, KEYS), "keys-unreadable": bytes(unreadable),
            "keys-rewritten": edit(image, KEYS, rewrite), "keys-deleted": edit(image, KEYS, delete),
            "keys-lost": edit(image, KEYS, lose), "project-damaged": edit(image, PROJECT)}


def check_build() -> dict:
    manifest = json.loads(private_path(BUILD / "manifest.json", regular=True).read_text())
    if manifest.get("kernel_feature") not in (FEATURE, FAULT) or manifest.get("source_sha256") != source_hash():
        raise ValueError(f"Build {FEATURE} or {FAULT} from this source first")
    net.check_esp(BUILD / "esp", manifest)
    return manifest


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--timeout", type=int, default=120, help="seconds per start")
    args = parser.parse_args()
    manifest = check_build()
    env = environment()
    qemu = Path(shutil.which("qemu-system-x86_64", path=env["PATH"]) or "missing")
    path = BUILD / f"{manifest['kernel_feature']}-report.json"
    path.unlink(missing_ok=True)  # a failed run must not leave an older pass behind
    root = private_path(BUILD / "run" / ("window-projects-" + uuid.uuid4().hex))
    feature = manifest["kernel_feature"]
    report = dict(schema_version=1, passed=False, feature=feature, source_sha256=manifest["source_sha256"],
                  qemu_sha256=sha256(qemu), scope=__doc__.split("\n\n", 1)[1], starts={}, error=None)
    started = time.monotonic()

    def start(name: str, image: bytes, wanted: dict, log: bool = False) -> bytes:
        """One start of `image`; returns the disk after the runner stopped QEMU."""
        directory = root / name
        directory.mkdir(parents=True)
        net.stage(directory, args.bios_rom, args.vga_rom)
        publish(directory / "volume.img", image)
        command = [*net.guest_command(qemu), "-nic", "none"]
        if log:
            publish(directory / "writes.log", b"")
            command[command.index(DRIVE)] = f"if=none,id=volume,cache=writeback,{LOG}"

        hook = InputAfterFault if feature == FAULT else None
        if hook:
            command += ["-qmp", "unix:qmp.sock,server=on,wait=off"]

        def check(_case, serial, _evidence):
            return verdict(serial, wanted, feature)

        run = net.stopped_boot("projects", command, directory, env, args.timeout, check, hook=hook)
        passed, error = check(None, run["serial"], None)
        error = "; ".join(filter(None, (run["control_error"], error))) or None
        if not error and not (run["alive"] and run["settle_completed"]):
            error = f"QEMU ended by itself ({run['returncode']})"
        used = None
        if feature != FAULT:
            try:
                used = stack_use(run["serial"])
            except ValueError as wrong:
                error = f"{error}; {wrong}" if error else str(wrong)
        after = private_path(directory / "volume.img", regular=True).read_bytes()
        report["starts"][name] = dict(passed=passed and not error, error=error, outcome=outcome(run["serial"]), stack_bytes=used,
                                      input=(run["evidence"] or {}).get("actions"), disk_before=hashlib.sha256(image).hexdigest(),
                                      disk_after=hashlib.sha256(after).hexdigest(), duration_s=run["duration_s"])
        print(f"{name}: {error or 'passed'}", flush=True)
        if error:
            raise ValueError(f"{name}: {error}")
        return after

    def fault() -> None:
        if objects(start("service-fault", v.empty_image_bytes(SCOPE), FAULTED), SETTINGS) != (1, 0, 1):
            raise ValueError("expected the key state, no project and the changed setting")

    def life() -> None:
        blank = v.empty_image_bytes(SCOPE)
        first = start("first", blank, works(0, fresh=True), log=True)
        log = writes((root / "first/writes.log").read_bytes())
        disks, report["power_cuts"] = cuts(blank, log, first)
        report["logged_writes"] = len(log)
        jobs = {name: (image, works(objects(image)[1], fresh=not objects(image)[0])) for name, image in disks.items()}
        broken = damaged_disks(first)
        jobs |= {name: (image, REFUSED) for name, image in broken.items() if name.startswith("keys-")}
        jobs["keys-lost"] = (broken["keys-lost"], expected([1, 2], 1, 0, 0, 0, ACCESS))
        jobs["project-damaged"] = (broken["project-damaged"], expected([2], 1, 0, 0, 0, DAMAGED))
        with ThreadPoolExecutor(WORKERS) as pool:
            again = pool.submit(lambda: start("restart-2", start("restart-1", first, works(3)), works(5)))
            running = {name: pool.submit(start, name, *job) for name, job in jobs.items()}
            after = {name: job.result() for name, job in running.items()}
            if objects(again.result()) != (1, 7):
                raise ValueError("the restarts did not keep every saved revision")
        for name, image in broken.items():
            if name != "keys-lost" and after[name] != image:
                raise ValueError(f"{name}: a refused start changed the disk")
        kept = [v.analyse(d, frozenset((PROJECT, KEYS)), SCOPE)["objects"][PROJECT]
                for d in (broken["keys-lost"], after["keys-lost"])]
        if kept[0] != kept[1]:
            raise ValueError("a lost key state changed the project")

    try:
        fault() if feature == FAULT else life()
        report["passed"] = True
    except (ValueError, KeyError, IndexError, OSError, struct.error) as error:
        report["error"] = net.report_error(error, build=BUILD)
    report["duration_s"] = round(time.monotonic() - started, 1)
    publish_json(path, report)
    print(json.dumps({k: report[k] for k in ("passed", "error", "duration_s")}), flush=True)
    return 0 if report["passed"] else 1


# Probe step 100 + the wire status of the refused first OPEN. New keys do not fit the stored project.
ACCESS, DAMAGED = 104, 110

if __name__ == "__main__":
    raise SystemExit(main())
