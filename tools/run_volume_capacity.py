#!/usr/bin/env python3
"""Many documents on the real image: open one, save it, cut the power, start again.

The host writes a volume with many documents into the data partition of a disposable test disk.
The image must find and edit one of them. The power goes off after the confirmation, and in the
later starts at a moment during the save. After every start the host reads the whole volume back:
all other documents are unchanged and the edited one holds the old or the new text.
"""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import uuid

import run_disk_layouts as layouts

MANIFEST = Path(__file__).resolve().parents[1] / "services/volume/Cargo.toml"
SECTOR = 512
# The kernel shows the data partition to the volume service from this sector on.
HEAD = 4
# Seconds between the save command and the power cut.
CUTS = (0.0, 0.02, 0.05, 0.1, 0.2, 0.4)


class PowerCut(Exception):
    pass


def host(test: str, volume: Path, documents: int, edited: str = "") -> None:
    environment = os.environ | {"CAPACITY_VOLUME": str(volume), "CAPACITY_DOCUMENTS": str(documents),
                                "CAPACITY_EDITED": edited}
    done = subprocess.run(["cargo", "+1.100.0", "test", "--locked", "--release", "--manifest-path", str(MANIFEST),
                           "--test", "capacity", "--", "--ignored", "--exact", test],
                          env=environment, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    # A name that matches no test also ends with 0.
    if done.returncode or "1 passed" not in done.stdout:
        raise ValueError(f"{test}: {done.stdout[-1500:]}")


def cut_during_save(delay: float):
    def save(machine: layouts.Machine, _: int) -> list[dict]:
        machine.keys("ctrl", "f")
        for char in "baryon":
            machine.keys(char)
        machine.pause(1)
        machine.keys("ret")
        machine.pause(1)
        machine.keys("end")
        machine.keys("x")
        machine.control.command("send-key", dict(keys=[dict(type="qcode", data=code) for code in ("ctrl", "s")]))
        machine.pause(delay)
        raise PowerCut
    return save


def run(documents: int, roms: tuple[Path, Path], qemu: str, timeout: int) -> dict:
    directory = layouts.rpb.OUT / f"capacity-{uuid.uuid4().hex[:8]}"
    directory.mkdir(parents=True)
    layouts.prepare(directory, roms)
    disk, volume = directory / "disk.img", directory / "volume.img"
    first, sectors = layouts.installed()(disk)
    host("write_for_the_image", volume, documents)
    first, size = first + HEAD, (sectors - HEAD) * SECTOR
    content = volume.read_bytes()
    if any(content[size:]):
        raise ValueError("the volume is larger than the data partition")
    with disk.open("r+b") as target:
        target.seek(first * SECTOR)
        target.write(content[:size])

    def read_back(edited: str) -> None:
        with disk.open("rb") as source:
            source.seek(first * SECTOR)
            volume.write_bytes(source.read(size))
        host("read_after_the_image", volume, documents, edited)

    result = layouts.boot(directory, 2, "one", qemu, timeout)
    if not result["acks"]:
        raise ValueError("the image did not confirm the save")
    read_back("baryonx")
    saved = layouts.Machine.save
    kept = 1
    try:
        for number, delay in enumerate(CUTS, 3):
            layouts.Machine.save = cut_during_save(delay)
            try:
                layouts.boot(directory, number, "one", qemu, timeout)
            except PowerCut:
                pass
            for more in (1, 0):
                try:
                    read_back("baryon" + "x" * (kept + more))
                    kept += more
                    break
                except ValueError:
                    if not more:
                        raise
    finally:
        layouts.Machine.save = saved
    volume.unlink()
    return dict(documents=documents, cuts=len(CUTS), kept_during_cuts=kept - 1, directory=directory.name)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--documents", type=int, default=512)
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--timeout", type=int, default=180)
    options = parser.parse_args()
    qemu = shutil.which("qemu-system-x86_64")
    if not qemu:
        raise SystemExit("qemu-system-x86_64 is missing")
    print(json.dumps(run(options.documents, (options.bios_rom, options.vga_rom), qemu, options.timeout)))
    print("VOLUME CAPACITY PASS")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
