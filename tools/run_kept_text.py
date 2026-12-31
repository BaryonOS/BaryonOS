#!/usr/bin/env python3
"""Unsaved text through power cuts, on the signed desktop from one partitioned disk (#2258).

One start types text, waits until it is kept, types more, saves, types again and ends without a
save. QEMU logs every write and flush of the disk. Then, outside the machine:

* the power is cut after every single write of that log from the first save on. Per cut, the writes since the last flush
  are all there, all lost, or lost in part. The independent volume reader must find the document
  and its earlier versions exactly as saved, and kept text that was really typed;
* a new start from chosen cuts must ask about the text or stay silent, and "Restore" and
  "Discard text" must do what they say.

First run `tools/run_signed_desktop.py --case release` on the same source. The log models a disk
that keeps what it flushed and writes whole sectors; it is no evidence for a physical disk."""
from __future__ import annotations

import argparse
import json
import random
import shutil
import struct
import sys
import uuid
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import run_disk_layouts as layouts
import run_materiaal_cold as cold
import run_product_boot as rpb
import volume_disk as v
import volume_pages
import volume_records
from common import environment, source_hash
from evidence_paths import report_error
from install_disk import SECTOR

KEPT = volume_records.KEPT
QUESTION = 11  # the screen number of the question in Files
LIST, EDITOR = 1, 2
MAGIC, FLUSH, FUA, DISCARD = 0x6A736677736872, 1, 2, 4
DRIVES = [("disk", layouts.VOLUME_SLOT, 1, None)]


def log_entries(path: Path):
    """(flags, first sector, bytes, end in the log) of each complete entry."""
    raw = path.read_bytes()
    if len(raw) < SECTOR:
        return
    magic, version, _, size = struct.unpack_from("<QQQI", raw)
    if (magic, version, size) != (MAGIC, 1, SECTOR):
        raise ValueError("not a write log")
    at = SECTOR
    while at + SECTOR <= len(raw):
        sector, count, flags, _ = struct.unpack_from("<4Q", raw, at)
        end = at + SECTOR + (0 if flags & DISCARD else count * SECTOR)
        # QEMU writes the entry and its data in one request; an empty entry was not written yet.
        if end > len(raw) or not count and not flags:
            return
        yield flags, sector, raw[at + SECTOR:end], end
        at = end


class Cut:
    """The disk after a power cut: the first image and the writes that reached it."""

    def __init__(self, base: Path, data: tuple[int, int]):
        self.file, self.start, self.count = base.open("rb"), data[0] + v.FIRST, layouts.partition_scope(data)
        self.sectors: dict[int, bytes] = {}

    def write(self, sector: int, raw: bytes) -> None:
        for at in range(0, len(raw), SECTOR):
            self.sectors[sector + at // SECTOR] = raw[at:at + SECTOR]

    def read(self, first: int, count: int) -> bytes:
        if first < 0 or count <= 0 or first + count > self.count:
            raise ValueError("read outside the volume")
        first += self.start
        self.file.seek(first * SECTOR)
        raw = bytearray(self.file.read(count * SECTOR))
        for at in range(count):
            if (sector := self.sectors.get(first + at)) is not None:
                raw[at * SECTOR:(at + 1) * SECTOR] = sector
        return bytes(raw)

    def save(self, path: Path) -> None:
        with path.open("r+b") as file:
            for sector, raw in self.sectors.items():
                file.seek(sector * SECTOR)
                file.write(raw)


def newest(read, sectors: int, *, roots_needed: int = 1, power_cut: bool = True) -> tuple[tuple, dict, bytes]:
    """The pages, the table and the header of the newest complete root. One torn root is what a power cut may leave."""
    fixed = read(0, v.VOLUME_SECTORS_V5)
    roots = []
    for slot in range(2):
        raw = read(0 if slot == 0 else v.DATA_START + 512 * v.CHUNK_SECTORS, v.TABLE_SECTORS)
        table = [raw[at:at + SECTOR] for at in range(0, len(raw), SECTOR)]
        for index in range(v.TABLE_SECTORS, v.copy_sectors(v.V5)):
            at = v.address(slot, index) * SECTOR
            table.append(fixed[at:at + SECTOR])
        try:
            roots.append((v.decode_table(slot, table, paged=True),
                          table[0][v.PROJECT_CLOCK_END:v.PROJECT_CLOCK_END + 36], table[2:18]))
        except ValueError:
            continue
    if len(roots) < roots_needed:
        raise ValueError(f"{len(roots)} complete roots, not {roots_needed}")
    current, header, root = max(roots, key=lambda row: row[0]["generation"])
    return volume_pages.pages(read, sectors, current["generation"], header, root, power_cut=power_cut), current, header


def personal(read, sectors: int) -> dict[int, dict]:
    pages, current, header = newest(read, sectors)
    return volume_records.documents(read, *pages, current["clocks"][0], header[:16])


def texts(record: dict | None) -> tuple[bytes, ...]:
    """The contents of a record, newest first. A removed document has none."""
    if record is None or not record["present"]:
        return ()
    return tuple(bytes.fromhex(version["content_hex"]) for version in record["versions"])


def seen(records: dict[int, dict]) -> tuple[tuple[bytes, ...], bytes | None]:
    """The document with its earlier versions, and the kept text."""
    if set(records) - {0, KEPT}:
        raise ValueError(f"unexpected documents: {sorted(records)}")
    kept = records.get(KEPT)
    if kept and kept["present"] and 0 not in records:
        raise ValueError("kept text without its document")
    if kept and kept["present"] and kept["versions"][0]["name"] != records[0]["versions"][0]["name"]:
        raise ValueError("the kept text has another name")
    return texts(records.get(0)), next(iter(texts(kept)), None)


def image_state(path: Path, data: tuple[int, int]):
    cut = Cut(path, data)
    with cut.file:
        return seen(personal(cut.read, cut.count))


# What the first start does. After each step: the document, the kept text.
FIRST, SAVED = (b"baryon",), (b"baryonxy", b"baryon")
STEPS = (("saved", FIRST, None), ("kept", FIRST, b"baryonx"), ("kept-again", FIRST, b"baryonxy"),
         ("saved-again", SAVED, None), ("kept-last", SAVED, b"baryonxyz"))


def allowed(step: int) -> set:
    """Every state that a power cut may leave between step - 1 and step."""
    before, after = STEPS[step - 1][1:], STEPS[step][1:]
    # A save writes the document first, and removes the kept text only after that.
    return {before, after} | ({(SAVED, b"baryonxy")} if STEPS[step][0] == "saved-again" else set())


def write_log(directory: Path, base: Path, data, qemu: str, timeout: int) -> list[int]:
    """Type, and return the end of the log after each step."""
    disk, log = directory / "disk.img", directory / "disk.log"
    shutil.copyfile(base, disk)
    log.touch()
    logged = ("if=none,id=disk,driver=blklogwrites,file.driver=raw,file.file.driver=file,"
              "file.file.filename=disk.img,log.driver=raw,log.file.driver=file,log.file.filename=disk.log")
    ends = []
    with layouts.started(directory, 1, DRIVES, qemu, timeout, images={"disk": logged}) as machine:
        machine.until(lambda: cold.product_ready(machine.kernel(), viewer=True))

        def reached(step: int) -> None:
            machine.phase = STEPS[step][0]

            def ready():
                try:
                    return image_state(disk, data) == STEPS[step][1:]
                except ValueError:  # A change that is being written.
                    return False
            machine.until(ready)
            size = -1
            while size != (size := log.stat().st_size):  # The last flush.
                machine.pause(2)
            ends.append(size)

        machine.save(1)
        reached(0)
        machine.keys("x")
        reached(1)
        machine.keys("y")
        reached(2)
        machine.keys("ctrl", "s")
        machine.until(lambda: len(cold.product_acks(machine.kernel())) == 2)
        reached(3)
        machine.keys("z")
        reached(4)
        # The power-off key asks first; without an answer the machine stays on and the text kept.
        machine.keys("f10")
        machine.pause(12)
        machine.control.command("screendump", {"filename": "power-off.ppm"})
        layouts.quit_now(machine)
    if image_state(disk, data) != STEPS[4][1:]:
        raise ValueError("the power-off key changed the document or the kept text")
    return ends


def cuts(directory: Path, base: Path, data, ends: list[int], seed: int) -> tuple[dict, dict]:
    """Cut the power after every write. Returns counts and the chosen cuts."""
    entries = list(log_entries(directory / "disk.log"))
    durable, pending = Cut(base, data), []
    chance, step, states, count = random.Random(seed), 0, {}, 0
    chosen: dict[str, tuple] = {}
    for flags, sector, raw, end in entries:
        if flags & ~(FLUSH | FUA):
            raise ValueError(f"unexpected write flags {flags}")
        if flags & FLUSH:
            for item in pending:
                durable.write(*item)
            pending = []
        if raw:
            if flags & FUA:
                raise ValueError("unexpected write through the cache")
            pending.append((sector, raw))
        while step < len(ends) and end > ends[step]:
            step += 1
        if end < ends[0] or step == len(ends):
            continue
        expected = allowed(max(step, 1))
        # All pending writes arrived, none, only the newest, a random part, half of the newest.
        variants = [pending, []]
        if pending:
            variants += [pending[-1:], [item for item in pending if chance.random() < 0.5]]
            sector, raw = pending[-1]
            half = len(raw) // SECTOR // 2 * SECTOR
            variants.append(pending[:-1] + [(sector, raw[:half])])
        for arrived in variants:
            cut = Cut(base, data)
            cut.sectors = dict(durable.sectors)
            for item in arrived:
                cut.write(*item)
            with cut.file:
                records = personal(cut.read, cut.count)
            state = seen(records)
            count += 1
            if state not in expected:
                raise ValueError(f"cut after {end} bytes of the log, step {STEPS[step][0]}: {state}")
            # Once a step was flushed and answered, no cut takes it back.
            name = f"{state[0][0].decode()}/{(state[1] or b'-').decode()}"
            states[name] = states.get(name, 0) + 1
            kept = records.get(KEPT)
            if step == 1 and state[1] is None and arrived is pending and pending:
                chosen["unfinished"] = (cut, state)  # The last cut before the text is kept.
            elif step == 2 and state[1] == b"baryonx":
                chosen["restore"] = (cut, state)
            elif step == 3 and state == (FIRST, b"baryonxy"):
                chosen["discard"] = (cut, state)  # In the middle of a save.
            elif step == 3 and state == (SAVED, b"baryonxy"):
                chosen["saved"] = (cut, state)
            elif step == 3 and state == (SAVED, None) and kept and kept["versions"]:
                chosen["half-removed"] = (cut, state)
    count = dict(writes=sum(bool(raw) for _, _, raw, _ in entries), cuts=count, states=states)
    return count, chosen


# Per start: must Files ask, the keys of the answer, then the document and the kept text on the disk.
STARTS = {
    "unfinished": (False, (), FIRST, None),
    "restore": (True, ("ret",), (b"baryonx", b"baryon"), None),
    "discard": (True, ("tab", "ret"), FIRST, None),
    "saved": (False, (), SAVED, None),
    "half-removed": (False, (), SAVED, None),
    "restart": (True, ("ret",), (b"baryonxyz", b"baryonxy", b"baryon"), None),
}


def start(directory: Path, name: str, chosen: dict, data, roms, qemu: str, timeout: int) -> dict:
    asks, answer, document, kept = STARTS[name]
    place = directory / name
    place.mkdir()
    layouts.prepare(place, roms)
    disk = place / "disk.img"
    if name == "restart":  # The disk as the first start left it.
        state = STEPS[4][1:]
        shutil.copyfile(directory / "disk.img", disk)
    else:
        cut, state = chosen[name]
        shutil.copyfile(directory / "base.img", disk)
        cut.save(disk)
    if image_state(disk, data) != state:
        raise ValueError("the image of a cut differs from the cut")
    with layouts.started(place, 1, DRIVES, qemu, timeout) as machine:
        machine.phase = "question" if asks else "list"
        first = machine.wait_files(QUESTION if asks else LIST)
        machine.pause(3)
        machine.control.command("screendump", {"filename": "first.ppm"})
        if asks:
            if image_state(disk, data) != state:
                raise ValueError("the start changed something before the answer")
            machine.phase = "answer"
            for key in answer:
                machine.keys(key)
            restored = answer == ("ret",)
            machine.wait_files(EDITOR if restored else LIST, after_generation=first["PRESENTED_GENERATION"])
            machine.pause(1)
            machine.control.command("screendump", {"filename": "answered.ppm"})
            if restored:
                if image_state(disk, data)[0] != state[0]:
                    raise ValueError("Restore changed the document")
                machine.phase = "save"
                machine.keys("ctrl", "s")
                machine.until(lambda: cold.product_acks(machine.kernel()))

        def done():
            try:
                cut = Cut(disk, data)
                with cut.file:
                    records = personal(cut.read, cut.count)
            except ValueError:
                return False
            left = records.get(KEPT)
            return seen(records) == (document, kept) and not (left and left["versions"])
        machine.phase = "stored result"
        machine.until(done)
        machine.pause(12)  # Nothing is kept again.
        if not done():
            raise ValueError("the kept text came back")
        layouts.quit_now(machine)
    disk.unlink()  # 256 MiB; a failed start keeps its image.
    return dict(asked=asks, document=[text.decode() for text in document], kept=kept)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--timeout", type=int, default=400)
    parser.add_argument("--jobs", type=int, default=2, help="starts side by side")
    parser.add_argument("--seed", type=int, default=2258, help="for the writes that a cut loses")
    args = parser.parse_args()
    frozen = source_hash()
    qemu = shutil.which("qemu-system-x86_64", path=environment()["PATH"])
    if not qemu:
        raise RuntimeError("qemu-system-x86_64 not found")
    release = json.loads((rpb.OUT / "desktop-release.json").read_text(encoding="utf-8"))
    if release["passed"] is not True or release["source_sha256"] != frozen:
        raise ValueError("no passed release case of this source")
    roms = (args.bios_rom, args.vga_rom)
    directory = rpb.OUT / f"kept-{uuid.uuid4().hex[:8]}"
    directory.mkdir()
    report = dict(schema_version=1, source_sha256=frozen, seed=args.seed, passed=False, starts={})
    try:
        layouts.prepare(directory, roms)
        base = directory / "base.img"
        data = layouts.installed()(base)
        ends = write_log(directory, base, data, qemu, args.timeout)
        report["log"], chosen = cuts(directory, base, data, ends, args.seed)
        print(f"kept text cuts: {json.dumps(report['log'])}", flush=True)
        if missing := STARTS.keys() - chosen.keys() - {"restart"}:
            raise ValueError(f"the log has no such cut: {sorted(missing)}")

        def attempt(name: str) -> bool:
            try:
                report["starts"][name] = start(directory, name, chosen, data, roms, qemu, args.timeout)
                error = ""
            except Exception as problem:
                report["starts"][name] = dict(error=(error := report_error(problem)))
            print(f"kept text {name}: passed={not error} {error}", flush=True)
            return not error

        with ThreadPoolExecutor(args.jobs) as pool:
            report["passed"] = all(list(pool.map(attempt, STARTS))) and source_hash() == frozen
    except Exception as error:
        report["error"] = report_error(error)
    (rpb.OUT / "kept-text.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(f"kept text: passed={report['passed']} {report.get('error', '')}", flush=True)
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    sys.exit(main())
