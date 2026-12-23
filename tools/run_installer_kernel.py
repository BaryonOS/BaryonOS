#!/usr/bin/env python3
"""TEST: the kernel's side of an installer start (issue #1623).

The machine starts from a signed installation medium. A probe has the place of the installer and
init asks for one known disk without a person, so this shows only what the kernel gives and refuses.
`--build` makes the medium; each `--case` starts it once with a new target disk. The medium must
never change, and the target only where the probe wrote its one sector."""
from __future__ import annotations
import argparse
import hashlib
import re
import shutil
import sys
import uuid
from pathlib import Path

from common import BUILD, TARGET, environment, firmware, save_json, source_hash
from evidence_paths import build_reference, qemu_report_command, report_error
import hw_inventory_image as esp_image
import install_disk
import run_product_boot as rpb
import run_window_session_net as net

FEATURE = "test-window-session-installer"
OUT = BUILD / "run/installer-kernel"
SIZE = 1024 * 1024 * 1024
SECTOR = 2048
MARK = b"INSTALLER-PROBE1".ljust(512, b"\0")
KNOWN, OTHER = "BARYON-TEST-TARGET", "BARYON-TEST-OTHER"
LINE = re.compile(rb"^((?:INSTALLER:|TEST:INSTALLER_(?!GRANT)|DISK:).*?)\r?$", re.M)
# The kernel stops here, or a check of init failed.
FAILURE = re.compile(rb"^(?:WINDOW:FAIL|KERNEL:PANIC|M\d+[A-Z]*:FAIL)", re.M)
SECTORS = SIZE // 512
# The driver itself refuses to write the medium, which is attached writable.
START = ["DISK:CAPTURED", "TEST:INSTALLER_MEDIUM_READ_ONLY", "INSTALLER:START"]
SEEN = f"INSTALLER:TARGET:{SECTORS:020d}"
REFUSED = [*START, SEEN, "INSTALLER:REFUSED", f"TEST:INSTALLER_EXIT:{100:020d}"]
REPLACED = SIZE * 2  # The probe then waits until the screen is replaced.
GIVEN = [*START, SEEN, "INSTALLER:WRITE_RIGHT", *(f"INSTALLER:STEP:{n:020d}" for n in (1, 2, 3)), "INSTALLER:DONE",
         f"TEST:INSTALLER_EXIT:{0:020d}"]
SCREEN = [*START, SEEN.replace(str(SECTORS), str(SECTORS * 2)), *GIVEN[4:7], f"TEST:INSTALLER_LINK:{2:020d}", *GIVEN[7:]]
# Init fetches the answer after the installer has ended, and still hears that the right was given.
ENDS = SIZE * 3
ENDED = [*START, SEEN.replace(str(SECTORS), str(SECTORS * 3)), "INSTALLER:WRITE_RIGHT", f"TEST:INSTALLER_EXIT:{101:020d}",
         f"INSTALLER:STOPPED:{0:020d}"]
# Name: identity and options of the target (None: no such disk), serial of the medium, lines.
CASES = {
    "given": (KNOWN, "", "MEDIUM", GIVEN),
    "read-only-medium": (KNOWN, "", "MEDIUM", GIVEN),
    "occupied": (KNOWN, "", "MEDIUM", GIVEN),
    "other-identity": (OTHER, "", "MEDIUM", REFUSED),
    "no-identity": ("", "", "MEDIUM", REFUSED),
    "medium-named": (OTHER, "", KNOWN, REFUSED),
    "large-sectors": (KNOWN, ",logical_block_size=4096,physical_block_size=4096", "MEDIUM", REFUSED),
    "changed": (KNOWN, "", "MEDIUM", REFUSED),
    "screen": (KNOWN, "", "MEDIUM", SCREEN),
    "ends": (KNOWN, "", "MEDIUM", ENDED),
    "no-target": (None, "", "MEDIUM", [*START, "INSTALLER:REFUSED", f"TEST:INSTALLER_EXIT:{100:020d}"]),
}


class Resize(net.RelinkFault):
    """The disk gets another size after the installer saw it and before init asks for the right."""

    def __call__(self, serial, process):
        if self.actions or SEEN.encode() not in serial:
            return
        self.qmp, self.directory = self.connect(self.run_dir, process, self.deadline)
        self.qmp.command("block_resize", {"device": "target", "size": SIZE * 2})
        self.actions.append(dict(resized=SIZE * 2))


class Screen(net.RelinkFault):
    """F12 ends the TEST compositor while the installer writes."""

    def __call__(self, serial, process):
        if self.actions or f"INSTALLER:STEP:{2:020d}".encode() not in serial:
            return
        self.qmp, self.directory = self.connect(self.run_dir, process, self.deadline)
        self.qmp.command("send-key", {"keys": [{"type": "qcode", "data": "f12"}], "hold-time": 1})
        self.actions.append(dict(key="f12"))


HOOKS = {"changed": Resize, "screen": Screen}


def lines(serial: bytes) -> list[str]:
    return [line.decode("ascii", "replace") for line in LINE.findall(serial)]


def digest(path: Path, skip: int | None = None) -> str:
    """SHA-256 of a disk; the sector `skip` counts as zeroes."""
    result = hashlib.sha256()
    with path.open("rb") as file:
        for at in range(0, path.stat().st_size, 1 << 20):
            block = bytearray(file.read(1 << 20))
            if skip is not None and at <= skip * 512 < at + len(block):
                block[skip * 512 - at:skip * 512 - at + 512] = bytes(512)
            result.update(block)
    return result.hexdigest()


def prepare(env: dict, qemu: str) -> None:
    from build import SIGNED_DESKTOP_LOADER, build
    rpb.prepare(env)
    variables = rpb.seed(env, qemu, firmware()[1])
    build(SIGNED_DESKTOP_LOADER, FEATURE, "signed-installer")
    shutil.copytree(BUILD / "esp", rpb.OUT / "esp-installer")
    shutil.copy2(TARGET / "x86_64-unknown-none/release/os-kernel", rpb.OUT / "i1.elf")
    rpb.sign(env, "i1", 1)
    rpb.pack(env, rpb.OUT / "store.img", ("a",), "A")
    store = bytearray((rpb.OUT / "store.img").read_bytes())
    rpb.place(store, "A", "i1")
    shutil.rmtree(OUT, ignore_errors=True)
    OUT.mkdir(parents=True)
    image = esp_image.build_image(rpb.OUT / "esp-installer")
    install_disk.write(OUT / "medium.img", bytes(store), image, 512 * 1024 * 1024, medium=True)
    # A system that starts by itself, but not from a disk that is only the target.
    install_disk.write(OUT / "installed.img", (rpb.OUT / "store.img").read_bytes(), image, SIZE)
    (OUT / "OVMF_VARS.fd").write_bytes(variables)
    save_json(OUT / "build.json", dict(source_sha256=source_hash()))


def run(name: str, report: dict, env: dict, qemu: str, roms: tuple, timeout: int) -> None:
    identity, options, medium, expected = CASES[name]
    directory = OUT / f"{name}-{uuid.uuid4().hex[:8]}"
    directory.mkdir()
    for source, target in zip((firmware()[0], *roms), ("OVMF_CODE.fd", "bios-256k.bin", "VGA.rom")):
        shutil.copyfile(source, directory / target)
    for image in ("medium.img", "OVMF_VARS.fd"):
        shutil.copyfile(OUT / image, directory / image)
    target = directory / "target.img"
    if name == "occupied":
        shutil.copyfile(OUT / "installed.img", target)
    else:
        with target.open("xb") as file:
            file.truncate({"screen": REPLACED, "ends": ENDS}.get(name, SIZE))
    before = digest(directory / "medium.img"), digest(target), digest(target, SECTOR)
    command = [qemu, "-L", ".", *net.machine_args("default"), "-nodefaults", "-display", "none", "-monitor", "none",
               "-serial", "file:serial.txt", "-no-reboot", "-nic", "none", "-qmp", "unix:qmp.sock,server=on,wait=off",
               "-device", "VGA,vgamem_mb=4,romfile=VGA.rom,addr=0x2", "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
               "-drive", "if=pflash,unit=0,format=raw,readonly=on,file=OVMF_CODE.fd",
               "-drive", "if=pflash,unit=1,format=raw,file=OVMF_VARS.fd",
               "-object", "rng-random,id=rng0,filename=/dev/urandom",
               "-device", "virtio-rng-pci,rng=rng0,id=rng,addr=0x6,disable-legacy=on,max-bytes=1048576,period=1000",
               "-drive", "if=none,id=medium,format=raw,cache=writeback,file=medium.img"
                         + (",readonly=on" if name == "read-only-medium" else ""),
               "-device", f"virtio-blk-pci,drive=medium,disable-legacy=on,addr={'0x8' if name == 'occupied' else '0x9'},serial={medium},"
                          "bootindex=0"]
    if identity is not None:
        command += ["-drive", "if=none,id=target,format=raw,cache=writeback,file=target.img", "-device",
                    "virtio-blk-pci,drive=target,addr=0x5,disable-legacy=on,num-queues=1,queue-size=8"
                    + (f",serial={identity}" if identity else "") + options]
    if name == "changed":
        # The probe reads its refusals; the kernel must not follow the new size.
        report["fault"] = "block_resize over QMP between the first look and the request for the right"
    report.update(expected=expected, command=qemu_report_command(command), run_directory=build_reference(directory, BUILD))

    def check(_case, serial, _evidence):
        found = lines(serial)
        answers = serial.count(b"TEST:INSTALLER_GRANT_ANSWERED")
        good = found == expected and answers == expected.count("INSTALLER:WRITE_RIGHT")
        return good, f"lines {found}, {answers} answers"
    result = net.stopped_boot("no-nic", command, directory, env, timeout, check, FAILURE.search,
                              hook=HOOKS.get(name))
    passed, error = check(name, result["serial"], None)
    report.update(lines=lines(result["serial"]), duration_s=result["duration_s"], raw_qemu_exit=result["returncode"])
    if not passed or result["control_error"]:
        raise ValueError(result["control_error"] or error)
    if not (result["alive"] and result["settle_completed"]):
        raise ValueError("the system stopped after the installer ended")
    if digest(directory / "medium.img") != before[0]:
        raise ValueError("the medium was written")
    if expected in (GIVEN, SCREEN):
        with target.open("rb") as file:
            file.seek(SECTOR * 512)
            if file.read(512) != MARK:
                raise ValueError("the marked sector is not on the target")
        if digest(target, SECTOR) != before[2]:
            raise ValueError("more than the marked sector was written")
    else:
        if name == "changed":
            with target.open("r+b") as file:
                file.truncate(SIZE)
        if digest(target) != before[1]:
            raise ValueError("a refused disk was written")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--timeout", type=int, default=180)
    parser.add_argument("--build", action="store_true")
    parser.add_argument("--case", action="append", choices=CASES)
    args = parser.parse_args()
    frozen, env = source_hash(), environment()
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if not qemu:
        raise RuntimeError("qemu-system-x86_64 not found")
    if args.build:
        prepare(env, qemu)
        return 0
    if frozen not in (OUT / "build.json").read_text(encoding="utf-8"):
        raise RuntimeError("run --build on this source first")
    passed = True
    for name in args.case or CASES:
        report = dict(schema_version=1, case=name, source_sha256=frozen, passed=False)
        try:
            run(name, report, env, qemu, (args.bios_rom, args.vga_rom), args.timeout)
            report["passed"] = source_hash() == frozen
        except Exception as error:
            report["error"] = report_error(error)
        save_json(OUT / f"{name}.json", report)
        print(f"installer kernel {name}: passed={report['passed']} {report.get('error', '')}", flush=True)
        passed &= report["passed"]
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
