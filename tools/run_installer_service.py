#!/usr/bin/env python3
"""The installer process on virtual disks (issue #1623), with the keys of a person.

The machine starts from a signed installation medium beside one empty disk. The keys choose
that disk and agree. Afterwards the disk must hold exactly the installed layout, the medium
must not have changed, and the machine must start from the disk alone.
`--build` makes the medium. Every disk is a new regular file. QEMU evidence only."""
from __future__ import annotations
import argparse
import re
import shutil
import sys
import time
import uuid
from pathlib import Path

from common import environment, firmware, save_json, source_hash
from evidence_paths import report_error
import install_disk
import run_installer_kernel as medium
import run_product_boot as rpb
import run_window_session_net as net

FEATURE = "native-window-session-installer"
SIZE = 256 * 1024 * 1024
NAME = "BARYON-TEST-EMPTY"
# Choose a drive, the first drive, then Install, which needs a second on the screen.
KEYS = ("tab", "ret", "tab", "ret", "tab", "ret")
PAUSE_S = 2.5
START = ["DISK:CAPTURED", "INSTALLER:START"]
# No process may end, in an installation or in the start after it.
FAILURE = re.compile(rb"^(?:WINDOW:(?:FAIL|EXIT_|FAULT_)|KERNEL:PANIC|M\d+[A-Z]*:FAIL)", re.M)
SEEN = f"INSTALLER:TARGET:{SIZE // 512:020d}"
DONE = ["INSTALLER:WRITE_RIGHT", *(f"INSTALLER:STEP:{n:020d}" for n in (1, 2, 3, 4)), "INSTALLER:DONE"]

# Every process of the session reported, and the new volume served the settings.
DESKTOP = {b"WINDOW:INITMASK:%020d" % 31, b"WINDOW:SETTINGS:SERVED:%020d" % 1}


class Person(net.RelinkFault):
    """One key at a time, once the installer runs, with a picture before each."""

    def __call__(self, serial, process):
        if b"INSTALLER:START" not in serial or len(self.actions) >= len(KEYS):
            return
        if self.qmp is None:
            self.qmp, self.directory = self.connect(self.run_dir, process, self.deadline)
            self.next = time.monotonic() + 2 * PAUSE_S
        if time.monotonic() < self.next:
            return
        key = KEYS[len(self.actions)]
        self.qmp.command("screendump", {"filename": f"before-{len(self.actions)}.ppm"})
        self.qmp.command("send-key", {"keys": [{"type": "qcode", "data": key}], "hold-time": 50})
        self.actions.append(dict(key=key))
        self.next = time.monotonic() + PAUSE_S


class Picture(net.RelinkFault):
    """A picture of the desktop, a few seconds after it reported complete."""

    def __call__(self, serial, process):
        if self.actions or not DESKTOP.issubset(serial.replace(b"\r", b"").split(b"\n")):
            return
        if self.qmp is None:
            self.qmp, self.directory = self.connect(self.run_dir, process, self.deadline)
            self.next = time.monotonic() + 2 * PAUSE_S
        if time.monotonic() >= self.next:
            self.qmp.command("screendump", {"filename": "desktop.ppm"})
            self.actions.append(dict(picture="desktop"))


def machine(qemu: str, directory: Path, disks: list[tuple[str, str]]) -> list[str]:
    command = [qemu, "-L", ".", *net.machine_args("default"), "-nodefaults", "-display", "none", "-monitor", "none",
               "-serial", "file:serial.txt", "-no-reboot", "-nic", "none", "-qmp", "unix:qmp.sock,server=on,wait=off",
               "-device", "VGA,vgamem_mb=4,romfile=VGA.rom,addr=0x2", "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
               "-drive", "if=pflash,unit=0,format=raw,readonly=on,file=OVMF_CODE.fd",
               "-drive", "if=pflash,unit=1,format=raw,file=OVMF_VARS.fd",
               "-object", "rng-random,id=rng0,filename=/dev/urandom",
               "-device", "virtio-rng-pci,rng=rng0,id=rng,addr=0x6,disable-legacy=on,max-bytes=1048576,period=1000"]
    for index, (name, options) in enumerate(disks):
        # The kernel accepts an installation medium only when the device says that it is read-only.
        protect = ",readonly=on" if name == "medium" else ""
        command += ["-drive", f"if=none,id={name},format=raw,cache=writeback,file={name}.img{protect}",
                    "-device", f"virtio-blk-pci,drive={name},{options}" + (",bootindex=0" if index == 0 else "")]
    return command


def put_away(directory: Path, name: str) -> None:
    """Keep the files of one start, and make room for those of the next."""
    for path in [*directory.glob("before-*.ppm"), directory / "serial.txt", directory / "stderr.txt"]:
        path.rename(path.with_name(f"{name}-{path.name}"))
    (directory / "qmp.sock").unlink(missing_ok=True)


def run(directory: Path, report: dict, env: dict, qemu: str, roms: tuple, timeout: int) -> None:
    for source, target in zip((firmware()[0], *roms), ("OVMF_CODE.fd", "bios-256k.bin", "VGA.rom")):
        shutil.copyfile(source, directory / target)
    for image in ("medium.img", "OVMF_VARS.fd"):
        shutil.copyfile(medium.OUT / image, directory / image)
    target = directory / "target.img"
    with target.open("xb") as file:
        file.truncate(SIZE)
    before = medium.digest(directory / "medium.img")
    system = f"addr=0x5,disable-legacy=on,num-queues=1,queue-size=8,serial={NAME}"

    def installed(_case, serial, _evidence):
        found = [line for line in medium.lines(serial) if line != SEEN]
        return found == [*START, *DONE], f"lines {found}"
    both = [("medium", "disable-legacy=on,addr=0x9,serial=MEDIUM"), ("target", system)]
    result = net.stopped_boot("no-nic", machine(qemu, directory, both),
                              directory, env, timeout, installed, FAILURE.search, hook=Person)
    passed, error = installed(None, result["serial"], None)
    report["install"] = dict(lines=medium.lines(result["serial"]), duration_s=result["duration_s"])
    if not passed or result["control_error"]:
        raise ValueError(result["control_error"] or error)
    if medium.digest(directory / "medium.img") != before:
        raise ValueError("the medium was written")
    # The same store as `prepare` puts on the medium.
    store = bytearray((rpb.OUT / "store.img").read_bytes())
    rpb.place(store, "A", "i1")
    report["disk"] = install_disk.check(target, bytes(store))
    put_away(directory, "install")

    def started(_case, serial, evidence):
        ready = DESKTOP.issubset(serial.replace(b"\r", b"").split(b"\n")) and b"INSTALLER:" not in serial
        return ready and bool(evidence["actions"]), "the installed disk did not start the desktop"
    result = net.stopped_boot("no-nic", machine(qemu, directory, [("target", system)]), directory, env, timeout,
                              started, FAILURE.search, hook=Picture)
    report["start"] = dict(duration_s=result["duration_s"], alive=result["alive"])
    passed, error = started(None, result["serial"], result["evidence"])
    if not passed or not result["settle_completed"] or result["control_error"]:
        raise ValueError(result["control_error"] or error)
    put_away(directory, "start")

    # The same keys with a disk that now has a system: no right to write and no changed byte.
    before = medium.digest(target)

    def refused(_case, serial, evidence):
        found = [line for line in medium.lines(serial) if line != SEEN]
        return found == START and len(evidence["actions"]) == len(KEYS), f"lines with an occupied disk {found}"
    result = net.stopped_boot("no-nic", machine(qemu, directory, both), directory, env, timeout, refused,
                              FAILURE.search, hook=Person)
    passed, error = refused(None, result["serial"], result["evidence"])
    report["occupied"] = dict(duration_s=result["duration_s"], unchanged=medium.digest(target) == before)
    if not passed or not result["settle_completed"] or result["control_error"]:
        raise ValueError(result["control_error"] or error)
    if not report["occupied"]["unchanged"]:
        raise ValueError("a disk with a system on it was written")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--timeout", type=int, default=300)
    parser.add_argument("--build", action="store_true")
    args = parser.parse_args()
    frozen, env = source_hash(), environment()
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if not qemu:
        raise RuntimeError("qemu-system-x86_64 not found")
    if args.build:
        medium.FEATURE = FEATURE
        medium.prepare(env, qemu)
        return 0
    if frozen not in (medium.OUT / "build.json").read_text(encoding="utf-8"):
        raise RuntimeError("run --build on this source first")
    directory = medium.OUT / f"service-{uuid.uuid4().hex[:8]}"
    directory.mkdir()
    report = dict(schema_version=1, source_sha256=frozen, passed=False)
    try:
        run(directory, report, env, qemu, (args.bios_rom, args.vga_rom), args.timeout)
        report["passed"] = source_hash() == frozen
    except Exception as error:
        report["error"] = report_error(error)
    save_json(medium.OUT / "service.json", report)
    print(f"installer service: passed={report['passed']} {report.get('error', '')} {directory.name}", flush=True)
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    sys.exit(main())
