#!/usr/bin/env python3
"""TEST: the kernel's side of an installer start (issue #1623).

The machine starts from a signed installation medium. A probe has the place of the installer and
init asks for one known disk without a person, so this shows only what the kernel gives and refuses.
`--build` makes the medium; each `--case` starts it once with a new target disk. The medium must
never change, and the target only where the probe wrote its one sector."""
from __future__ import annotations
import argparse
import hashlib
import os
import re
import shutil
import sys
import uuid
from contextlib import nullcontext
from pathlib import Path

from common import BUILD, TARGET, environment, firmware, save_json, source_hash
from evidence_paths import build_reference, qemu_report_command, report_error
import hw_inventory_image as esp_image
import install_disk
import run_product_boot as rpb
import run_tpm
from run_signed_desktop import TABLE_USED, table_machine
import run_window_session_net as net
import tpm_seed

FEATURE = "test-window-session-installer"
PROJECTS_FEATURE = "test-window-session-key-gates"
OUT = BUILD / "run/installer-kernel"
SIZE = 1024 * 1024 * 1024
MEDIUM = 512 * 1024 * 1024
SECTOR = 2048
MARK = b"INSTALLER-PROBE1".ljust(512, b"\0")
KNOWN, OTHER = "BARYON-TEST-TARGET", "BARYON-TEST-OTHER"
LINE = re.compile(rb"^((?:INSTALLER:|TEST:INSTALLER_(?!GRANT)|DISK:).*?)\r?$", re.M)
# The kernel stops here, or a check of init failed.
FAILURE = re.compile(rb"^(?:WINDOW:FAIL|LANGUAGE_FILE:FAIL|KERNEL:PANIC|M\d+[A-Z]*:FAIL)", re.M)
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
# A bad question closes the first one; another question after the right was given; done and gone at once.
SPOILED, OTHER_FIRST, AT_ONCE = SIZE // 2, SIZE // 4, SIZE // 8
# One step of the writing takes longer than the watchdog of the firmware's table, which resets after 14 s.
LONG_STEP = SIZE // 16
SIZES = {"screen": REPLACED, "ends": ENDS, "spoiled": SPOILED, "other-first": OTHER_FIRST, "at-once": AT_ONCE,
         "long-step": LONG_STEP}


def sized(expected: list[str], size: int) -> list[str]:
    return [line.replace(SEEN, f"INSTALLER:TARGET:{size // 512:020d}") for line in expected]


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
    "spoiled": (KNOWN, "", "MEDIUM", sized(REFUSED, SPOILED)),
    "other-first": (KNOWN, "", "MEDIUM", sized(GIVEN, OTHER_FIRST)),
    "at-once": (KNOWN, "", "MEDIUM", sized(GIVEN, AT_ONCE)),
    "long-step": (KNOWN, "", "MEDIUM", sized(GIVEN, LONG_STEP)),
    # The disk in the slot of the medium has another size than the loader saw.
    "other-medium": (KNOWN, "", "MEDIUM", ["DISK:REJECTED:MISMATCH", "INSTALLER:START", "INSTALLER:REFUSED",
                                           f"TEST:INSTALLER_EXIT:{100:020d}"]),
    # The loader finds a recovery image below the floor on the medium, and leaves it there.
    "raised-floor": (KNOWN, "", "MEDIUM", GIVEN),
    "write-error": (KNOWN, "", "MEDIUM", [*START, SEEN, "INSTALLER:WRITE_RIGHT", *GIVEN[5:7],
                                          f"TEST:INSTALLER_EXIT:{41:020d}", f"INSTALLER:STOPPED:{0:020d}"]),
    # The loader wants the recovery image in the inbox for a trial, and may not install it on the medium.
    "inbox": (KNOWN, "", "MEDIUM", GIVEN),
    "no-target": (None, "", "MEDIUM", [*START, "INSTALLER:REFUSED", f"TEST:INSTALLER_EXIT:{100:020d}"]),
    # An image with a sign-in, key and project service stops before it makes any process.
    "projects": (KNOWN, "", "MEDIUM", []),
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


class TooLate(RuntimeError):
    """The kernel may have read the size before the change: this run shows nothing."""


class Medium(net.RelinkFault):
    """The medium gets another size after the loader read it and before the kernel starts its driver."""
    late = False

    def __call__(self, serial, process):
        if self.actions or b"BOOT:" not in serial:
            return
        self.qmp, self.directory = self.connect(self.run_dir, process, self.deadline)
        self.qmp.command("block_resize", {"device": "medium", "size": MEDIUM + (1 << 20)})
        self.actions.append(dict(resized=MEDIUM + (1 << 20)))
        Medium.late = b"BOOT:EBS_OK" in (self.run_dir / "serial.txt").read_bytes()
        if Medium.late:
            raise TooLate("the size of the medium changed after the loader had ended")


ATTEMPTS = 8  # Only for a run that shows nothing (TooLate); a wrong result is final.
HOOKS = {"changed": Resize, "screen": Screen, "other-medium": Medium}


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


def inbox_medium(directory: Path, env: dict) -> Path:
    """Version 3 waits in slot B and its recovery image in the inbox, for an enrolled TPM. Returns its state."""
    swtpm, tpm = run_tpm.swtpm(), run_tpm.fresh_state()
    tpm_seed.seed(*swtpm, tpm, "update-provisioned")
    shutil.copy2(rpb.OUT / "i1.elf", rpb.OUT / "i3.elf")
    rpb.sign(env, "i3", 3)
    store = bytearray((rpb.OUT / "store.img").read_bytes())
    for region, name in (("A", "i1"), ("B", "i3"), ("recovery-0", "r2"), ("recovery-inbox", "r3")):
        rpb.place(store, region, name)
    shutil.copytree(rpb.OUT / "esp-installer", directory / "esp")
    (directory / "esp/ENROLL").write_bytes(rpb.enroll(env, directory, "own", tpm))
    (directory / "medium.img").unlink()
    install_disk.write(directory / "medium.img", bytes(store), esp_image.build_image(directory / "esp"), MEDIUM,
                       medium=True)
    return tpm


def raised(variables: bytes) -> bytes:
    """The same variables with floor 2 in place of the live floor 1."""
    (state, attributes, data), = [r for r in rpb.floor_records(variables) if r[0] == rpb.VAR_ADDED]
    old = rpb.FLOOR_NAME + data
    at = [i for i in range(len(variables)) if variables.startswith(old, i)
          and variables[i - rpb.VAR_HEADER + 2] == rpb.VAR_ADDED]
    result = bytearray(variables)
    result[at[0]:at[0] + len(old)] = rpb.FLOOR_NAME + (2).to_bytes(len(data), "little")
    if len(at) != 1 or rpb.live_floor(bytes(result)) != 2:
        raise ValueError("the floor was not raised")
    return bytes(result)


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
    build(SIGNED_DESKTOP_LOADER, PROJECTS_FEATURE, "signed-key-gates")
    shutil.copy2(TARGET / "x86_64-unknown-none/release/os-kernel", rpb.OUT / "i3.elf")
    rpb.sign(env, "i3", 1)
    projects = bytearray(store)
    rpb.place(projects, "A", "i3")
    shutil.rmtree(OUT, ignore_errors=True)
    OUT.mkdir(parents=True)
    image = esp_image.build_image(rpb.OUT / "esp-installer")
    install_disk.write(OUT / "medium.img", bytes(store), image, MEDIUM, medium=True)
    install_disk.write(OUT / "projects-medium.img", bytes(projects), image, MEDIUM, medium=True)
    # The same release as version 2, with recovery images of versions 1 and 2.
    shutil.copy2(rpb.OUT / "i1.elf", rpb.OUT / "i2.elf")
    rpb.sign(env, "i2", 2)
    for region, name in (("A", "i2"), ("recovery-0", "r1"), ("recovery-1", "r2")):
        rpb.place(store, region, name)
    install_disk.write(OUT / "raised-medium.img", bytes(store), image, MEDIUM, medium=True)
    # A system that starts by itself, but not from a disk that is only the target.
    install_disk.write(OUT / "installed.img", (rpb.OUT / "store.img").read_bytes(), image, SIZE)
    (OUT / "OVMF_VARS.fd").write_bytes(variables)
    (OUT / "raised-OVMF_VARS.fd").write_bytes(raised(variables))
    save_json(OUT / "build.json", dict(source_sha256=source_hash()))


def run(name: str, report: dict, env: dict, qemu: str, roms: tuple, timeout: int) -> None:
    identity, options, serial_number, expected = CASES[name]
    directory = OUT / f"{name}-{uuid.uuid4().hex[:8]}"
    directory.mkdir()
    for source, target in zip((firmware()[0], *roms), ("OVMF_CODE.fd", "bios-256k.bin", "VGA.rom")):
        shutil.copyfile(source, directory / target)
    for image in ("medium.img", "OVMF_VARS.fd"):
        shutil.copyfile(OUT / {("raised-floor", "medium.img"): "raised-medium.img",
                               ("raised-floor", "OVMF_VARS.fd"): "raised-OVMF_VARS.fd",
                               ("projects", "medium.img"): "projects-medium.img"}.get((name, image), image), directory / image)
    tpm = inbox_medium(directory, env) if name == "inbox" else None
    target = directory / "target.img"
    if name == "occupied":
        shutil.copyfile(OUT / "installed.img", target)
    else:
        with target.open("xb") as file:
            file.truncate(SIZES.get(name, SIZE))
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
               "-device", f"virtio-blk-pci,drive=medium,disable-legacy=on,addr={'0x8' if name == 'occupied' else '0x9'},serial={serial_number},"
                          "bootindex=0"]
    if identity is not None:
        drive = "if=none,id=target,format=raw,cache=writeback,file=target.img"
        if name == "write-error":
            drive = ("driver=blkdebug,if=none,id=target,werror=report,cache.writeback=on,image.driver=raw,"
                     "image.file.driver=file,image.file.filename=target.img,inject-error.0.event=pwritev,"
                     f"inject-error.0.sector={SECTOR},inject-error.0.errno=5")
        if name == "long-step":
            drive += ",throttling.iops-write=1"
        command += ["-drive", drive, "-device",
                    "virtio-blk-pci,drive=target,addr=0x5,disable-legacy=on,num-queues=1,queue-size=8"
                    + (f",serial={identity}" if identity else "") + options]
    if name == "long-step":
        command += table_machine(directory)
    if tpm:
        socket = os.path.relpath(tpm / "ctrl.sock", directory)
        command += ["-chardev", f"socket,id=tpmsock,path={socket}", "-tpmdev", "emulator,id=tpm0,chardev=tpmsock",
                    "-device", "tpm-crb,tpmdev=tpm0"]
    if name == "changed":
        # The probe reads its refusals; the kernel must not follow the new size.
        report["fault"] = "block_resize over QMP between the first look and the request for the right"
    report.update(expected=expected, command=qemu_report_command(command), run_directory=build_reference(directory, BUILD))

    def check(_case, serial, _evidence):
        found = lines(serial)
        answers = serial.count(b"TEST:INSTALLER_GRANT_ANSWERED")
        good = found == expected and answers >= (expected is ENDED)
        if name == "projects":
            # KS-01 is the first line of the kernel's own start, long before the first process.
            good = b"WINDOW:FAIL:PROJECTS_ON_MEDIUM" in serial and b"KS-01:" not in serial
        if name == "raised-floor":
            good = good and b"BOOT:RECOVERY:0:RETIRE_FAILED" in serial and b":RETIRED" not in serial
        if name == "long-step":
            good = good and TABLE_USED == [line for line in serial.splitlines() if line.startswith(b"WATCHDOG:")]
        if name == "inbox":
            good = good and b"BOOT:RECOVERY:INBOX:REJECTED:WRITE" in serial and b":INSTALLED" not in serial
        return good, f"lines {found}, {answers} answers"
    with run_tpm.backend(report, tpm) if tpm else nullcontext():
        result = net.stopped_boot("no-nic", command, directory, env, timeout, check, FAILURE.search,
                                  hook=HOOKS.get(name))
    if name == "other-medium" and Medium.late:
        raise TooLate(result["control_error"])
    passed, error = check(name, result["serial"], None)
    report.update(lines=lines(result["serial"]), duration_s=result["duration_s"], raw_qemu_exit=result["returncode"])
    if not passed or result["control_error"]:
        raise ValueError(result["control_error"] or error)
    if name != "projects" and not (result["alive"] and result["settle_completed"]):
        raise ValueError("the system stopped after the installer ended")
    if name == "other-medium":
        with (directory / "medium.img").open("r+b") as file:
            file.truncate(MEDIUM)
    if digest(directory / "medium.img") != before[0]:
        raise ValueError("the medium was written")
    if "INSTALLER:DONE" in expected:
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
            for attempt in range(1, ATTEMPTS + 1):
                report["attempt"] = attempt
                try:
                    run(name, report, env, qemu, (args.bios_rom, args.vga_rom), args.timeout)
                    break
                except TooLate:
                    if attempt == ATTEMPTS:
                        raise
            report["passed"] = source_hash() == frozen
        except Exception as error:
            report["error"] = report_error(error)
        save_json(OUT / f"{name}.json", report)
        print(f"installer kernel {name}: passed={report['passed']} {report.get('error', '')}", flush=True)
        passed &= report["passed"]
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
