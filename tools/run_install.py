#!/usr/bin/env python3
"""Test disks for the installer, and the check that only the chosen disk is written.

The signed desktop starts beside an empty disk, its twin, a partitioned disk, one
with unknown data and one with a Baryon OS volume. Two independent checks cover every disk that the run may
not write: its bytes afterwards, and the write counter of QEMU during the run,
which also shows a write that was undone.

Without `--case` no disk may be written. `--case` installs from the medium onto one
disk with the keyboard, as a person does, beside a neighbour that keeps every byte. The computer never
ran Baryon OS: blank firmware variables, a new TPM, and nothing prepared. `install_disk.check` then reads
the result and `install_order.check` the order in which it was written; an installed disk starts twice
without the medium, with the same firmware and TPM, and keeps a document.

Every disk is a new regular file in a new run directory; no option takes a disk
or a path. First run `tools/run_installer_service.py --build` on the same source for
`--case`, or `tools/run_signed_desktop.py --case release` without it. QEMU evidence only.
"""
from __future__ import annotations
import argparse
import hashlib
import json
import shutil
import sys
import uuid
from pathlib import Path

from common import environment, firmware, save_json, source_hash
from evidence_paths import report_error
import install_disk
from install_disk import COUNTERS, SIZE, digest
import install_order
import run_disk_layouts as layouts
import run_installer_kernel as medium
import run_product_boot as rpb
import run_signed_desktop as desktop
import run_tpm
import tpm_seed
import volume_disk

FIXTURES = {"empty": (), "twin": (), "partitioned": volume_disk.FOREIGN_SIGNATURES["gpt"],
            "unknown": volume_disk.FOREIGN_SIGNATURES["unknown"],
            "baryon": ((0, 0, volume_disk.format_marker()),)}
FIRST_SLOT = 0xA  # after the store


def _keep(run: Path, disk: Path) -> None:
    shutil.copyfile(run / "target.img", disk)


def _used(run: Path, disk: Path) -> None:
    shutil.copyfile(run / "alone/target.img", disk)


def _cut(table_writes: int):
    return lambda run, disk: install_order.cut(run / "target.log", disk, SIZE // 512, table_writes)


def _foreign(run: Path, disk: Path) -> None:
    """Interrupted, and one byte that no installation writes, where the data partition will be."""
    _cut(0)(run, disk)
    with disk.open("r+b") as file:
        file.seek((DATA + MIN_DATA // 2) * 512)
        file.write(b"\1")


def _empty(size: int):
    def make(_, disk: Path) -> None:
        with disk.open("xb") as file:
            file.truncate(size)
    return make


# The target before the installer starts, made from the directory of a good run, what it refuses
# to write, and the outcome. A disk that is refused gets no write at all.
FIRST = install_disk.esp.PART_START
DATA = FIRST + install_disk.FIRMWARE + install_disk.STORE
MIN_DATA = 131072  # sectors
TOKEN = FIRST + install_disk.FIRMWARE + install_disk.REGIONS["inbox"][0]
INSTALLS = {
    "empty": (_empty(SIZE), None, "installed"),
    "cut-content": (_cut(0), None, "installed"),
    "cut-table": (_cut(1), None, "installed"),
    "cut-second-table": (_cut(2), None, "installed"),
    "foreign-byte": (_foreign, None, "refused"),
    # A complete disk that never started, and the medium again in the same computer: a whole new copy.
    "never-started": (_keep, None, "installed"),
    # A disk on which the desktop ran holds the work of a person. This is another, new computer.
    "used": (_used, None, "refused"),
    "smallest": (_empty((DATA + MIN_DATA + 33) * 512), None, "installed"),
    "too-small": (_empty((DATA + MIN_DATA + 32) * 512), None, "refused"),
    # The table counts in sectors of 512 bytes, so firmware would not find it on this disk.
    "large-sectors": (_empty(SIZE), None, "refused"),
    "first-write-fails": (_empty(SIZE), FIRST, "failed"),
    "last-write-fails": (_empty(SIZE), DATA - 1, "failed"),
    "flush-fails": (_empty(SIZE), "flush", "failed"),
    # A computer without a TPM: the installer says so, and no disk can be written.
    "no-tpm": (_empty(SIZE), None, "refused"),
    # An earlier system left a password on the TPM, so the first start cannot register. Better no disk is written.
    "owned-tpm": (_empty(SIZE), None, "refused"),
}
NO_TOKEN = "no-tpm", "owned-tpm"


def installed(disk: Path, store: bytes) -> dict:
    """The disk holds what the medium with this store installs."""
    return install_disk.check(disk, install_disk.installed_store(store, install_disk.token_of(install_disk.store_of(disk))))


def firmware_after(case: str, directory: Path) -> None:
    """The start of the medium leaves one record: the hash of the token that is on the disk."""
    found = medium.records(directory)
    if case in NO_TOKEN:
        if any(found):
            raise ValueError("a computer that cannot be registered got a record in its firmware")
        return
    floor, pending, registered = medium.live(found)
    if floor or registered or len(pending) != 1:
        raise ValueError("the firmware holds something else than one new record of the medium")
    if INSTALLS[case][2] == "installed":
        token = install_disk.token_of(install_disk.store_of(directory / "target.img"))
        if pending != [medium.pending(hashlib.sha256(token).digest())]:
            raise ValueError("the record in the firmware is not that of the token on the disk")


def judge(case: str, disk: Path, log: Path, before: str, store: bytes) -> dict:
    """The target after the installer said that it is ready, or that it stopped."""
    _, fail, outcome = INSTALLS[case]
    if outcome == "refused":
        with log.open("rb") as file:
            # An unused log is empty; one of a disk without a write may hold flushes.
            if log.stat().st_size and any(length for _, length, *_ in install_order.entries(file)):
                raise ValueError("a refused disk was written")
        if digest(disk) != before:
            raise ValueError("a refused disk changed")
        return {}
    order = install_order.check(log, disk.stat().st_size // 512, fail, case == "never-started")
    if outcome == "installed":
        order["layout"] = installed(disk, store)
    elif order["table_writes"]:
        raise ValueError("a failed installation left a partition table")
    return order


class Disks:
    """The disks of one run. Only `target` may be written; None: no disk may.

    `fail` is what the target refuses, as for `install_order.drive`."""

    def __init__(self, target: str | None = None, fail: int | str | None = None):
        if target is not None and target not in FIXTURES:
            raise ValueError("unknown target disk")
        self.fail = fail
        self.guarded = [name for name in FIXTURES if name != target]
        self.before: dict[str, str] = {}
        self.monitor = None

    def create(self, directory: Path) -> list[str]:
        """Write the images into the new run directory and return the arguments of QEMU."""
        arguments = ["-qmp", "unix:qmp.sock,server=on,wait=off"]
        for slot, (name, signatures) in enumerate(FIXTURES.items(), FIRST_SLOT):
            path = directory / f"{name}.img"
            with path.open("xb") as file:
                file.truncate(SIZE)
                for sector, offset, magic in signatures:
                    file.seek(sector * 512 + offset)
                    file.write(magic)
            self.before[name] = digest(path)
            drive = f"if=none,id={name},format=raw,cache=writeback,file={name}.img"
            if name not in self.guarded:
                (directory / f"{name}.log").open("xb").close()
                drive = install_order.drive(name, self.fail)
            arguments += ["-drive", drive,
                          "-device", f"virtio-blk-pci,drive={name},id={name}blk,serial={name},addr={slot:#x}"]
        return arguments

    def watch(self, directory: Path, deadline: float) -> Writes:
        self.monitor = Writes(directory, deadline, guarded=self.guarded)
        return self.monitor

    def check(self, directory: Path) -> dict:
        """After the run: the counters were read and every guarded disk has its old bytes."""
        writes = self.monitor.writes if self.monitor else {}
        if set(writes) != set(FIXTURES):
            raise ValueError("the write counters were not read for every disk")
        changed = [name for name in self.guarded
                   if writes[name] or digest(directory / f"{name}.img") != self.before[name]]
        if changed:
            raise ValueError(f"written without permission: {', '.join(changed)}")
        return dict(guarded=self.guarded, writes=writes, sha256=self.before)


class Writes(desktop.net.RelinkFault):
    """Read the write counters of QEMU at every poll; a write to a guarded disk ends the run.

    Not seen: a write after the last poll that is undone before the machine stops."""

    def __init__(self, *args, guarded, **options):
        super().__init__(*args, **options)
        self.guarded, self.writes = guarded, {}

    def __call__(self, serial, process):
        if self.qmp is None:
            self.qmp, self.directory = self.connect(self.run_dir, process, self.deadline)
        counters = {entry.get("device"): entry["stats"] for entry in self.qmp.command("query-blockstats")}
        # A disk without a counter raises here: absence is no evidence of zero writes.
        self.writes = {name: sum(counters[name][key] for key in COUNTERS) for name in FIXTURES}
        written = [name for name in self.guarded if self.writes[name]]
        if written:
            raise RuntimeError(f"written without permission: {', '.join(written)}")

    def evidence(self):
        return dict(kind="QMP query-blockstats", writes=dict(self.writes))


# The list does not offer these disks, so the person can agree to nothing.
NOT_OFFERED = "used", "too-small", "large-sectors", *NO_TOKEN
NO_TPM = f"INSTALLER:NO_TOKEN:{medium.REASONS['no-tpm']:020d}"
TARGET = ("target", layouts.VOLUME_SLOT, None, None)


def _neighbour(path: Path) -> None:
    """Another disk of the machine, with a partition table and data. No start may write it."""
    with path.open("xb") as file:
        file.truncate(SIZE)
        for sector, offset, magic in volume_disk.FOREIGN_SIGNATURES["gpt"]:
            file.seek(sector * 512 + offset)
            file.write(magic)
        file.seek(SIZE // 2)
        file.write(b"a file of somebody")


NEIGHBOUR = ("neighbour", 0xB, None, _neighbour)


def said(case: str, lines: list[str]) -> list[str]:
    """The marks of the installer. The write right comes at most once, and nothing follows the end."""
    marks = [line for line in lines if line.startswith("INSTALLER:")]
    end = {"installed": "INSTALLER:DONE", "failed": "INSTALLER:STOPPED", "refused": "INSTALLER:STOPPED"}[INSTALLS[case][2]]
    rights = marks.count("INSTALLER:WRITE_RIGHT")
    if case in NO_TOKEN:
        # The list may show the drive, but nothing can be chosen.
        reason = marks[:1] == [NO_TPM] if case == "no-tpm" else marks and marks[0].startswith("INSTALLER:NO_TOKEN:")
        if not reason or marks[1:2] != ["INSTALLER:START"] or any(not mark.startswith("INSTALLER:TARGET") for mark in marks[2:]):
            raise ValueError(f"expected only the reason why nothing can be installed: {marks}")
        return marks
    if marks[:1] != ["INSTALLER:START"] or not any(mark.startswith("INSTALLER:TARGET") for mark in marks):
        raise ValueError(f"no installer with a target: {marks}")
    ends = [mark for mark in marks if mark.startswith(("INSTALLER:DONE", "INSTALLER:STOPPED"))]
    if case in NOT_OFFERED:
        if rights or ends:
            raise ValueError(f"a disk that is not offered was installed on: {marks}")
    elif rights != 1 or len(ends) != 1 or not marks[-1].startswith(end):
        raise ValueError(f"expected one write right and then {end}: {marks}")
    return marks


def install(case: str, good: Path | None, directory: Path, roms: tuple[Path, Path], qemu: str, timeout: int,
            tpm: Path | None = None) -> dict:
    """One installation. `good` is the directory of an earlier one that succeeded."""
    make, fail, _ = INSTALLS[case]
    stick, disk, log = (directory / name for name in ("medium.img", "target.img", "target.log"))
    same = case == "never-started"  # the computer of the earlier installation
    layouts.prepare(directory, roms, good / "OVMF_VARS.fd" if same else firmware()[1])
    if not same and any(medium.records(directory)):
        raise ValueError("the firmware template is not blank")
    shutil.copyfile(medium.OUT / "medium.img", stick)
    make(good, disk)
    _neighbour(directory / "neighbour.img")
    log.open("xb").close()
    before = {path: digest(path) for path in (stick, disk, directory / "neighbour.img")}
    # The medium is the disk of this start, wherever it sits.
    drives = [("medium", 10 if case == "smallest" else 9, 0, None), NEIGHBOUR, TARGET]
    # A drive without a serial number is shown, but nobody can choose it.
    options = ",serial=BARYON-TEST-TARGET"
    options += ",logical_block_size=4096,physical_block_size=4096" if case == "large-sectors" else ""
    with layouts.started(directory, 0, drives, qemu, timeout, {"target": install_order.drive("target", fail)},
                         options, tpm) as machine:
        machine.until(lambda: layouts.halted(machine) or b"INSTALLER:START" in machine.kernel())
        machine.pause(5)
        # Choose a drive; the first drive of the list; then the plan, which is read for a second before Install.
        for step, mark in enumerate((b"INSTALLER:START", b"INSTALLER:TARGET", b"INSTALLER:TARGET")):
            if case not in NO_TOKEN:
                machine.until(lambda: mark in machine.kernel())
            machine.pause(2)
            machine.keys("tab")
            machine.pause(1)
            # A picture of each step: without it a run that stops here says nothing.
            machine.control.command("screendump", dict(filename=str(directory / f"step-{step}.ppm")))
            machine.keys("ret")
        machine.pause(2)
        machine.control.command("screendump", dict(filename=str(directory / "after-keys.ppm")))
        if case in NOT_OFFERED:
            machine.pause(10)
        else:
            machine.until(lambda: b"INSTALLER:DONE" in machine.kernel() or b"INSTALLER:STOPPED" in machine.kernel())
            machine.pause(3)  # Time for a write after the end.
        if others := {"medium", "neighbour"}.intersection(layouts.written(machine, drives)):
            raise ValueError(f"written without permission: {sorted(others)}")
        # No power-off: what the installer calls done must already be on the disk.
        layouts.quit_now(machine)
        lines = machine.kernel().replace(b"\r", b"").decode("ascii", "replace").splitlines()
    if changed := [path.stem for path in before if path != disk and digest(path) != before[path]]:
        raise ValueError(f"changed without permission: {changed}")
    result = dict(marks=said(case, lines), **judge(case, disk, log, before[disk], install_disk.store_of(stick)))
    firmware_after(case, directory)
    return result


def starts_alone(source: Path, directory: Path, roms: tuple[Path, Path], qemu: str, timeout: int, tpm: Path) -> dict:
    """Two ordinary starts without the medium, on the computer of the installation; the second finds the document
    of the first. The first start clears the token, and nothing else outside the volume. `source` is the directory
    of that installation."""
    def copy(path: Path) -> tuple[int, int]:
        shutil.copyfile(source / "target.img", path)
        return installed(path, install_disk.store_of(source / "medium.img"))["data"]
    report: dict = {}
    layouts.CASES["target-alone"] = ([("target", layouts.VOLUME_SLOT, 0, copy), NEIGHBOUR], "", [layouts.CAPTURED], "target")
    layouts.run("target-alone", directory, roms, qemu, timeout, report, source / "OVMF_VARS.fd", tpm, TOKEN)
    return report


def copy_tpm(tpm: Path) -> Path:
    """The same TPM as it is now."""
    copy = run_tpm.fresh_state()
    shutil.copytree(tpm / "state", copy / "state", dirs_exist_ok=True)
    return copy


def run_cases(cases: list[str], roms: tuple[Path, Path], qemu: str, timeout: int, frozen: str) -> bool:
    """The other cases start from what the case `empty` leaves, so that one runs first; `NO_TOKEN` needs nothing."""
    good, passed = None, True
    needed = [] if set(cases) <= set(NO_TOKEN) else ["empty"]
    for case in [*needed, *(case for case in cases if case != "empty")]:
        directory = rpb.OUT / f"install-{case}-{uuid.uuid4().hex[:8]}"
        directory.mkdir()
        report = dict(schema_version=1, case=case, source_sha256=frozen, passed=False)
        try:
            tpm = None if case == "no-tpm" else copy_tpm(installed_tpm) if case == "never-started" else run_tpm.fresh_state()
            if case == "owned-tpm":
                tpm_seed.seed(*run_tpm.swtpm(), tpm, "foreign-owner")
            report["install"] = install(case, good, directory, roms, qemu, timeout, tpm)
            if case == "empty":
                good, installed_tpm = directory, copy_tpm(tpm)  # before the first start from the disk
            if INSTALLS[case][2] == "installed":
                alone = directory / "alone"
                alone.mkdir()
                report["alone"] = starts_alone(directory, alone, roms, qemu, timeout, tpm)
            report["passed"] = source_hash() == frozen
        except Exception as error:
            report["error"] = report_error(error)
        save_json(rpb.OUT / f"install-{case}.json", report)
        print(f"install {case}: passed={report['passed']} {report.get('error', '')}", flush=True)
        passed &= report["passed"]
        if needed and good is None:
            return False
    return passed


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--case", action="append", choices=INSTALLS, help="install; `empty` runs first, except before `no-tpm` and `owned-tpm` alone")
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--timeout", type=int, default=900, help="seconds per start; an installation takes minutes")
    args = parser.parse_args()
    frozen, env = source_hash(), environment()
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if not qemu:
        raise RuntimeError("qemu-system-x86_64 not found")
    report = dict(schema_version=1, case="untouched", source_sha256=frozen, passed=False)
    try:
        if args.case:
            if json.loads((medium.OUT / "build.json").read_text(encoding="utf-8"))["source_sha256"] != frozen:
                raise ValueError("run tools/run_installer_service.py --build on this source first")
            return int(not run_cases(args.case, (args.bios_rom, args.vga_rom), qemu, args.timeout, frozen))
        release = json.loads((rpb.OUT / "desktop-release.json").read_text(encoding="utf-8"))
        if release["passed"] is not True or release["source_sha256"] != frozen:
            raise ValueError("no passed release case of this source")
        seeded = rpb.OUT / "desktop-release"
        state = ((seeded / "store.img").read_bytes(), (seeded / "OVMF_VARS.fd").read_bytes())
        directory, disks = rpb.OUT / f"install-{uuid.uuid4().hex[:8]}", Disks()
        after = desktop.boot(directory, state, "empty", env, qemu, (args.bios_rom, args.vga_rom), args.timeout,
                             report, desktop.CASES["release"][1], disks=disks)
        if after[0] != state[0]:
            raise ValueError("the installation medium changed")
        report["disks"] = disks.check(directory)
        report["passed"] = source_hash() == frozen
    except Exception as error:
        report["error"] = report_error(error)
    save_json(rpb.OUT / "install-untouched.json", report)
    print(f"install untouched: passed={report['passed']} {report.get('error', '')}", flush=True)
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    sys.exit(main())
