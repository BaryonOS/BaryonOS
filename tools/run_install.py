#!/usr/bin/env python3
"""Test disks for the installer, and the check that only the chosen disk is written.

The signed desktop starts beside an empty disk, its twin, a partitioned disk, one
with unknown data and one with a Baryon OS volume. Two independent checks cover every disk that the run may
not write: its bytes afterwards, and the write counter of QEMU during the run,
which also shows a write that was undone.

There is no installer yet, so no disk may be written. An installer run names its
one disk with `Disks(target=...)`; `install_disk.check` then reads the result, and
`install_order.check` the order in which it was written.

Every disk is a new regular file in a new run directory; no option takes a disk
or a path. First run `tools/run_signed_desktop.py --case release` on the same
source: this uses its images. QEMU evidence only.
"""
from __future__ import annotations
import argparse
import hashlib
import json
import shutil
import stat
import sys
import uuid
from pathlib import Path

from common import environment, save_json, source_hash
from evidence_paths import report_error
import install_disk
import install_order
import run_product_boot as rpb
import run_signed_desktop as desktop
import volume_disk

# Holds the update store, which needs 96 MiB. The files are sparse.
SIZE = 256 * 1024 * 1024
FIXTURES = {"empty": (), "twin": (), "partitioned": volume_disk.FOREIGN_SIGNATURES["gpt"],
            "unknown": volume_disk.FOREIGN_SIGNATURES["unknown"],
            "baryon": ((0, 0, volume_disk.format_marker()),)}
FIRST_SLOT = 0xA  # after the store
# A discard erases data on a real disk but is no write to QEMU; a refused attempt is one too.
COUNTERS = [f"{outcome}{kind}_operations" for kind in ("wr", "unmap") for outcome in ("", "failed_", "invalid_")]


def digest(path: Path) -> str:
    """The bytes of a private regular file: no link, no device."""
    info = path.lstat()
    if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1:
        raise ValueError(f"{path.name} is not a private regular file")
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def _keep(run: Path, disk: Path) -> None:
    shutil.copyfile(run / "target.img", disk)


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
INSTALLS = {
    "empty": (_empty(SIZE), None, "installed"),
    "cut-content": (_cut(0), None, "installed"),
    "cut-table": (_cut(1), None, "installed"),
    "cut-second-table": (_cut(2), None, "installed"),
    "foreign-byte": (_foreign, None, "refused"),
    "installed": (_keep, None, "refused"),
    "smallest": (_empty((DATA + MIN_DATA + 33) * 512), None, "installed"),
    "too-small": (_empty((DATA + MIN_DATA + 32) * 512), None, "refused"),
    "first-write-fails": (_empty(SIZE), FIRST, "failed"),
    "last-write-fails": (_empty(SIZE), DATA - 1, "failed"),
    "flush-fails": (_empty(SIZE), "flush", "failed"),
}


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
    order = install_order.check(log, disk.stat().st_size // 512, fail)
    if outcome == "installed":
        order["layout"] = install_disk.check(disk, store)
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


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--timeout", type=int, default=300)
    args = parser.parse_args()
    frozen, env = source_hash(), environment()
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if not qemu:
        raise RuntimeError("qemu-system-x86_64 not found")
    report = dict(schema_version=1, case="untouched", source_sha256=frozen, passed=False)
    try:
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
