#!/usr/bin/env python3
"""Build the image of a trial installation for one new virtual computer, install it and try its limits.

A trial (issue #2398) is bound to one TPM. So one run makes a new virtual TPM, builds the image with its
name, installs that image and gives every case a copy of the installed computer. Nothing here reaches a
physical disk or TPM, and the image is refused by the release gate.

`--computer` builds the kernel that may start on one physical computer (`kernel/src/m2/computer.rs`), for the
devices of a virtual computer with the disk behind a port, one USB controller and an IOMMU.
`--no-sign` also takes away the sign of a virtual machine, so that every start goes the way of a physical one.

A case passes on what the disk, the TPM and the variables of Baryon OS are afterwards, not only on the
lines of the start. Evidence: `run/trial-installation/<run>/` with the serial logs, screens and `report.json`.
"""
from __future__ import annotations

import argparse
import contextlib
import json
import os
import re
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import uuid
import zlib
from pathlib import Path
from unittest import mock

import run_installer_service as service
import run_tpm
import run_window_sign_in as sign_in
import tpm_seed
from build import SIGNED_DESKTOP_LOADER
from common import BUILD, ROOT, environment, save_json, source_hash
from run_session_stop import desktop_open

layouts, medium = service.layouts, service.medium
rpb, regions = medium.rpb, medium.rpb.disk
SETTING = "BARYON_TRIAL_EK_NAME"
SECTOR = regions.SECTOR
DEVICES = "BARYON_TRIAL_COMPUTER"
OWN_KEY = 0x8101B320  # The place of Baryon OS for the key of a TPM without P-384.
COMPUTER = ("OVMF_CODE.fd", "OVMF_VARS.fd", "bios-256k.bin", "VGA.rom")
T = b"BOOT:TRIAL_INSTALLATION:"
MARK = T + b"NOT_A_RELEASE"
ENDED, UNFINISHED, KEPT, CANCELLED = (T + word for word in (b"ENDED", b"UNFINISHED", b"KEPT", b"CANCELLED"))
DESKTOP = b"WINDOW:MANIFEST:PASS"
COMPUTER_MARK, SAME = b"BOOT:TRIAL_COMPUTER:NOT_A_RELEASE", b"TRIAL_COMPUTER:SAME"
# The computer of `--computer`. A case changes one of these at a time.
SHAPE = dict(iommu=True, port="pcie-root-port", port_at=0xc, disk="", usb="qemu-xhci", usb_at=0xb, processor="", more=())
# A stop switches the virtual machine off. Paused, its last lines and screen can still be read.
PAUSE = ("-action", "shutdown=pause")


def shaped_usb() -> list[str]:
    return ["-device", f"{SHAPE['usb']},id=usb,addr={SHAPE['usb_at']:#x}"]


def shaped_target(_target: str, with_medium: bool) -> list[str]:
    where = "addr=0x8"
    args = [*service.intel_iommu_args()] if SHAPE["iommu"] else []
    if not with_medium:
        args += shaped_usb()
    if SHAPE["port"]:
        args += ["-device", f"{SHAPE['port']},id=above,addr={SHAPE['port_at']:#x},chassis=1"]
        where = "bus=above"
    return [*args, "-device", f"nvme,drive=target,{where}{SHAPE['disk']},serial={service.NAME}"
            + ("" if with_medium else ",bootindex=0"), *SHAPE["more"]]


def shaped_medium(bus: str, place: str, serial_number: str) -> list[str]:
    """The stick is in the only USB controller."""
    if bus != "usb":
        raise ValueError("this computer starts a medium by USB only")
    return [*shaped_usb(), "-device", "usb-storage,id=stick,bus=usb.0,drive=medium,removable=on,bootindex=0"]


def setting() -> str:
    at = SHAPE["port_at"] * 8, SHAPE["usb_at"] * 8
    return f"{at[0]:02x}:1b36000c/00:1b360010/{at[1]:02x}:1b36000d/{service.SIZE // SECTOR:016x}"


TRACE = ("-D", "trace.txt", *(word for event in layouts.TRACED for word in ("-trace", event)), *PAUSE)


def require_marks(serial: bytes) -> bytes:
    """The loader says once that this is a trial, and so does every kernel that starts. The rest, unchanged."""
    serial = serial.replace(b"\r\n", b"\n")
    lines = serial.splitlines()
    if lines.count(MARK) != 1 + lines.count(b"BOOT:EBS_OK"):
        raise ValueError("the mark of a trial is missing or comes too often")
    serial = serial.replace(MARK + b"\n", b"").removesuffix(MARK)
    if DEVICES in os.environ:
        if lines.count(COMPUTER_MARK) != lines.count(b"BOOT:EBS_OK") or lines.count(SAME) > lines.count(COMPUTER_MARK):
            raise ValueError("the mark of a trial on one computer is missing or comes too often")
        for line in (COMPUTER_MARK, SAME):
            serial = serial.replace(line + b"\n", b"")
    return serial


def service_main(args, *more: str) -> int:
    argv = ["run_installer_service.py", "--account", "--target", "nvme", "--timeout", str(args.timeout),
            "--bios-rom", str(args.bios_rom), "--vga-rom", str(args.vga_rom),
            *(["--computer"] if args.no_sign and "--build" not in more else []), *more]
    with mock.patch.object(sys, "argv", argv):
        return service.main()


def build(args) -> None:
    prepare = rpb.prepare

    def ordinary(*given, **named):
        # Loaders of other tests. None of them reaches the medium.
        with mock.patch.dict(os.environ):
            os.environ.pop(SETTING)
            os.environ.pop(DEVICES, None)
            return prepare(*given, **named)

    with mock.patch.object(rpb, "prepare", ordinary):
        if service_main(args, "--build"):
            raise RuntimeError("the image was not built")


def install(args, own: Path) -> Path:
    """The whole journey of an account on an NVMe disk, with `own` as the TPM of that computer."""
    fresh, first = run_tpm.fresh_state, [own]
    slot, stop = service.recovery_slot, service.require_recovery_stop
    known = set(medium.OUT.glob("service-*"))
    with mock.patch.object(run_tpm, "fresh_state", lambda: first.pop() if first else fresh()), \
            mock.patch.object(service, "recovery_slot", lambda serial, **more: slot(require_marks(serial), **more)), \
            mock.patch.object(service, "require_recovery_stop",
                              lambda serial, *given, **more: stop(require_marks(serial), *given, **more)):
        if service_main(args):
            raise RuntimeError("the installation or its first starts failed")
    new, = set(medium.OUT.glob("service-*")) - known
    return new / "empty"


def loader(name: str, features: str, env: dict) -> Path:
    target = BUILD / f"trial-{name}"
    subprocess.run(["cargo", "+1.101.0", "build", "--locked", "--release", "--target-dir", str(target), "-p",
                    "os-loader", "--target", "x86_64-unknown-uefi", "--features", features],
                   check=True, cwd=ROOT, env=env)
    efi, = (target / "x86_64-unknown-uefi/release").glob("*.efi")
    return efi


def with_loader(efi: Path, esp: Path) -> Path:
    """The files of the medium with this loader."""
    shutil.copytree(rpb.OUT / "esp-installer", esp)
    boot, = (path for path in esp.rglob("*") if path.name.upper() == "BOOTX64.EFI")
    shutil.copyfile(efi, boot)
    return esp


class Trial:
    def __init__(self, args, base: Path, installed: Path, tpm: Path, qemu: str):
        self.args, self.base, self.installed, self.tpm, self.qemu = args, base, installed, tpm, qemu
        self.env, self.results = environment(), []
        self.medium = medium.OUT / "medium.img"
        report = "account-computer.json" if args.no_sign else "account.json"
        self.store = json.loads((medium.OUT / report).read_text())["disk"]["store"][0]

    def check(self, name: str, passed: bool) -> None:
        self.results.append(dict(name=name, passed=bool(passed)))
        print("OK  " if passed else "FAIL", name, flush=True)


class Computer:
    """A copy of the installed computer, or of `like`: its firmware, its disk and its TPM, or a new TPM."""

    def __init__(self, trial: Trial, name: str, like: Computer | None = None, *, new_tpm: bool = False):
        self.trial, self.directory, self.starts = trial, trial.base / name, 0
        self.directory.mkdir()
        source, tpm = (like.directory, like.tpm) if like else (trial.installed, trial.tpm)
        for file in COMPUTER:
            shutil.copyfile(source / file, self.directory / file)
        self.disk = self.directory / "target.img"
        service.clone_disk(source / "target.img", self.disk)
        self.tpm, self.extra, self.built_in_keyboard = run_tpm.fresh_state(), (), True
        self.control = "ctrl.sock"
        if not new_tpm:
            self.use_tpm(tpm)

    def use_tpm(self, source: Path) -> None:
        shutil.copytree(source / "state", self.tpm / "state", dirs_exist_ok=True)

    def registration(self) -> tuple:
        """Every index and kept key of the TPM with its public name, the values of the known ones, and our own variables.

        The firmware counts its starts and names the USB drive, so its file as a whole always differs."""
        with tpm_seed.server(*run_tpm.swtpm(), self.tpm) as tpm:
            def handles(first: int) -> tuple:
                reply = tpm.ok("GetCapability", params=struct.pack(">III", 1, first, 64))
                count, = struct.unpack(">I", reply[15:19])
                if reply[10] or len(reply) != 19 + 4 * count:
                    raise ValueError("incomplete list of TPM handles")
                return struct.unpack(f">{count}I", reply[19:])

            names = {hex(index): tpm.public(index) for index in handles(0x01000000)}
            # The keys that the TPM keeps: on one without P-384 the trial stored one.
            names |= {hex(key): tpm.ok("ReadPublic", struct.pack(">I", key)) for key in handles(0x81000000)}
        return names, tpm_seed.snapshot(*run_tpm.swtpm(), self.tpm), medium.live(medium.records(self.directory))

    def facts(self) -> tuple:
        return self.registration(), medium.digest(self.disk)

    def second_disk(self) -> tuple[Path, str]:
        """An NVMe disk that is in use: a write to the wrong disk would show."""
        disk = self.directory / "other.img"
        with disk.open("xb") as file:
            file.write(b"\xa5" * (4 << 20))
            file.truncate(service.SIZE)
        self.extra = (*self.extra, "-drive", "if=none,id=other,format=raw,cache=writeback,file=other.img",
                      "-device", "nvme,drive=other,addr=0xd,serial=OTHER")
        return disk, medium.digest(disk)

    def running(self, devices: list, **more):
        self.starts += 1
        devices = ["-drive", "if=none,id=target,format=raw,cache=writeback,file=target.img", *devices,
                   *self.extra, *service.tpm_args(self.tpm / self.control, self.directory)]
        return layouts.started(self.directory, self.starts, (), self.trial.qemu, self.trial.args.timeout,
                               # Also for the disk: a key from a password takes 64 MiB (#2401).
                               devices=devices, memory=medium.MEMORY, base_env=self.trial.env,
                               ps2=self.built_in_keyboard,
                               computer=self.trial.args.no_sign, **more)

    def from_medium(self, *done: bytes, keys=(), early=(), after=()) -> bytes:
        """Start the installation medium and choose Install. `early` are keys from before the page of the trial,
        `after` from after the end, with a picture `start-N.ppm` before them."""
        devices = [*service.target_device("nvme", True), "-drive",
                   f"if=none,id=medium,format=raw,snapshot=on,file={self.trial.medium}",
                   *medium.medium_device("usb", "0x9", "NOS-MEDIUM")]
        with run_tpm.backend({}, self.tpm, base_env=self.trial.env), \
                self.running(devices) as machine:
            machine.until(lambda: b"BOOT:INSTALLER_PREVIEW:READY" in machine.lines())
            machine.pause(1)
            machine.keys("f8")
            for key in early:
                machine.keys(key)
            if keys:
                machine.until(lambda: b"BOOT:TRIAL_END:READY" in machine.lines())
                machine.pause(1)
                machine.control.command("screendump", {"filename": f"page-{self.starts}.ppm"})
                for key in keys:
                    machine.keys(key)
                    machine.pause(1)
            if after:
                machine.until(lambda: any(line in machine.lines() for line in done))
                machine.pause(5)
                machine.control.command("screendump", {"filename": f"start-{self.starts}.ppm"})
                for key in after:
                    machine.keys(key)
                    machine.pause(1)
            return self.ended(machine, done)

    def from_disk(self, *done: bytes) -> bytes:
        with run_tpm.backend({}, self.tpm, base_env=self.trial.env), \
                self.running(service.target_device("nvme", False)) as machine:
            return self.ended(machine, done)

    def ended(self, machine, done: tuple) -> bytes:
        machine.until(lambda: any(line in machine.lines() for line in done))
        machine.pause(2)
        machine.control.command("screendump", {"filename": f"end-{self.starts}.ppm"})
        machine.pause(1)
        return machine.lines()

    def signs_in(self, before=lambda machine: None) -> bool:
        """Start the disk, do what `before` says and give the password of the TEST account: is the desktop open then?"""
        with run_tpm.backend({}, self.tpm, base_env=self.trial.env), \
                self.running(service.target_device("nvme", False)) as machine:
            machine.until(lambda: layouts.cold.product_ready(machine.kernel(), viewer=True))
            machine.pause(4)
            before(machine)
            machine.keys("ret")
            machine.pause(6)
            machine.keys("ret")
            machine.pause(2)
            for character in sign_in.SECRET:
                machine.keys("spc" if character == " " else character.lower())
            machine.keys("ret")
            screen = f"signed-in-{self.starts}.ppm"
            # Without KVM the desktop is still being drawn after 15 seconds.
            for _ in range(12):
                machine.pause(5)
                machine.control.command("screendump", {"filename": screen})
                machine.pause(1)
                if desktop_open((self.directory / screen).read_bytes()):
                    machine.keys("ret")  # A new document, which the disk has to keep.
                    machine.pause(5)
                    return True
            return False

    def slot(self, manifest: int) -> bytes:
        with self.disk.open("rb") as file:
            file.seek((self.trial.store + manifest) * SECTOR)
            return file.read((regions.MANIFEST_SECTORS + regions.IMAGE_CAPACITY_SECTORS) * SECTOR)

    def damage(self, manifest: int) -> None:
        medium.change_byte(self.disk, self.trial.store + manifest + regions.MANIFEST_SECTORS + 1)

    def replace_disk(self, source: Path | None) -> None:
        """A copy of `source`, or an empty disk, in the place of the installed one."""
        self.disk.rename(self.directory / "earlier.img")
        if source is not None:
            service.clone_disk(source, self.disk)
            return
        with self.disk.open("xb") as file:
            file.truncate(service.SIZE)


def nothing_left(facts: tuple) -> bool:
    (names, _, variables), _ = facts
    return not names and not any(variables)


def installation(trial: Trial, name: str, like: Computer) -> service.Bench:
    """An empty disk in the computer `like`, ready for the medium."""
    args = trial.args
    bench = service.Bench(trial.base / name, trial.env, trial.qemu, (args.bios_rom, args.vga_rom), args.timeout, "nvme",
                          args.no_sign)
    shutil.copyfile(like.directory / "OVMF_VARS.fd", bench.directory / "OVMF_VARS.fd")
    shutil.copytree(like.tpm / "state", bench.tpm / "state", dirs_exist_ok=True)
    bench.empty(service.SIZE)
    return bench


def new_installation(trial: Trial, name: str, like: Computer) -> service.Bench:
    """A new installation of the medium on an empty disk in the computer `like`."""
    bench = installation(trial, name, like)
    bench.start("install", service.installed, log=True, bus="usb")
    return bench


def ended_trial(trial: Trial, name: str) -> Computer:
    computer = Computer(trial, name)
    computer.from_medium(ENDED, UNFINISHED, KEPT, keys=["f9"])
    return computer


def case_keys(trial: Trial) -> None:
    """Only F9, pressed on the page that explains it, ends a trial."""
    computer = Computer(trial, "keys")
    before = computer.facts()
    for name, keys, early in (("Esc", ["esc"], ()), ("other keys", ["f8", "ret", "spc", "esc"], ()),
                              ("F9 from before the page", ["esc"], ["f9"] * 2),
                              ("F9 that goes on while the page appears", ["esc"], ["f9"] * 20)):
        computer.from_medium(CANCELLED, keys=keys, early=early)
        trial.check(f"{name}: nothing changes", computer.facts() == before)


def case_other_computer(trial: Trial) -> None:
    computer = Computer(trial, "other-computer", new_tpm=True)
    before = computer.facts()
    computer.from_medium(T + b"OTHER_COMPUTER")
    trial.check("the medium changes nothing on another computer", computer.facts() == before)
    computer.from_disk(T + b"OTHER_COMPUTER")
    trial.check("nor does the installed disk", computer.facts() == before)


def case_end(trial: Trial) -> None:
    computer = Computer(trial, "end")
    disk = computer.facts()[1]
    computer.from_medium(ENDED, UNFINISHED, KEPT, keys=["f9"])
    after = computer.facts()
    trial.check("no index and no variable is left", nothing_left(after))
    trial.check("the disk is as it was", after[1] == disk)
    again = Computer(trial, "end-disk", like=computer)
    raw = again.from_disk(T + b"NOT_REGISTERED", DESKTOP)
    trial.check("the disk of an ended trial does not start and changes nothing",
                DESKTOP not in raw and again.facts() == after)


def case_owner_password(trial: Trial) -> None:
    computer = Computer(trial, "owner")
    with tpm_seed.server(*run_tpm.swtpm(), computer.tpm) as tpm:
        tpm_seed.foreign_owner(tpm)
    before = computer.facts()
    computer.from_medium(KEPT, T + b"ENDING")
    trial.check("an owner password stops the end before it begins", computer.facts() == before)
    trial.check("and that disk still starts", DESKTOP in computer.from_disk(DESKTOP, T + b"ENDING"))


def case_left_key(trial: Trial) -> None:
    """The installer refuses before it makes a key. Where the power goes off after it, the medium takes the key away."""
    def owner(computer: Computer) -> Computer:
        with tpm_seed.server(*run_tpm.swtpm(), computer.tpm) as tpm:
            tpm_seed.foreign_owner(tpm)
        return computer

    ended = ended_trial(trial, "left-ended")
    computer = owner(Computer(trial, "left-refused", like=ended))
    raw = computer.from_medium(b"INSTALLER:START")
    trial.check("the installer refuses a TPM with an owner password", b"BOOT:INSTALLER:NO_TOKEN:9" in raw.splitlines())
    trial.check("and leaves no key", nothing_left(computer.facts()))

    computer = Computer(trial, "left-limits", like=ended)
    with tpm_seed.server(*run_tpm.swtpm(), computer.tpm) as tpm:
        tpm_seed.set_test_policy(tpm, tpm_seed.LIMITS["limits-wide"])
    raw = computer.from_medium(b"INSTALLER:START")
    trial.check("nor for a TPM with other limits", b"BOOT:INSTALLER:NO_TOKEN:12" in raw.splitlines()
                and nothing_left(computer.facts()))

    computer = Computer(trial, "left-measurement", like=ended)
    with tpm_seed.server(*run_tpm.swtpm(), computer.tpm) as tpm:
        # The last thing that a measurement of the TPM takes away.
        tpm.define(tpm_seed.RH_OWNER, 0x0100B3F8, tpm_seed.AUTHWRITE | tpm_seed.AUTHREAD | tpm_seed.NO_DA, size=8)
    before = computer.facts()
    raw = computer.from_medium(b"INSTALLER:START")
    trial.check("nor where a measurement did not end", b"BOOT:INSTALLER:TOKEN" not in raw.splitlines()
                and b"BOOT:INSTALLER:NO_TOKEN:" in raw and computer.facts() == before)

    left = Computer(trial, "left", like=ended)
    efi = loader("cut", f"{SIGNED_DESKTOP_LOADER},trial-installation,product-cut-test", dict(os.environ))
    esp, whole = with_loader(efi, rpb.OUT / f"esp-trial-left-{trial.base.name}"), trial.medium
    (esp / "CUT").write_bytes(b"1P")
    # The installer goes on only with a proof of exactly these files.
    proof = rpb.OUT / "copy-account.bin"
    kept = proof.read_bytes()
    trial.medium = trial.base / "medium-left.img"
    try:
        medium.prepare_proof(dict(os.environ), esp.name.removeprefix("esp-"), "account")
        medium.write_medium(trial.medium, "account", esp.name.removeprefix("esp-"))
        raw = left.from_medium(b"BOOT:CUT", b"INSTALLER:START")
    finally:
        proof.write_bytes(kept)
        trial.medium = whole
    if b"BOOT:CUT" not in raw:
        raise RuntimeError("the power did not go off")
    names, _, variables = left.registration()
    stored = hex(OWN_KEY) in names
    trial.check("a power cut before the record leaves no variable", not any(variables))
    if not stored:
        trial.check("nor a key on a TPM with P-384", not any(name.startswith("0x81") for name in names))
        return
    blocked = owner(Computer(trial, "left-owner", like=left))
    before = blocked.facts()
    raw = blocked.from_medium(KEPT, b"INSTALLER:START")
    trial.check("an owner password keeps the key, and the page says so",
                b"BOOT:TRIAL_END:REFUSED:OWNER_PASSWORD" in raw and KEPT in raw and blocked.facts() == before)
    raw = Computer(trial, "left-goes-on", like=left).from_medium(b"INSTALLER:START", keys=["esc"])
    trial.check("Esc goes on to the installer with a token", b"BOOT:INSTALLER:TOKEN" in raw.splitlines())
    left.from_medium(ENDED, UNFINISHED, KEPT, keys=["f9"])
    trial.check("the medium takes the key away without any record", nothing_left(left.facts()))


def case_other_version(trial: Trial) -> None:
    """A signed TEST release of another version in the other slot, as somebody with the disk can write it."""
    computer = Computer(trial, "version")
    store = bytearray((rpb.OUT / "store.img").read_bytes())
    rpb.place(store, "B", "m3")
    with computer.disk.open("r+b") as file:
        for sector, size in zip(regions.REGIONS["B"], (regions.MANIFEST_SECTORS * SECTOR, regions.MAX_IMAGE_LEN)):
            file.seek((trial.store + sector) * SECTOR)
            file.write(store[sector * SECTOR:sector * SECTOR + size])
    raw = computer.from_disk(DESKTOP, b"BOOT:FAIL")
    trial.check("a signed release of another version does not start in a trial",
                all(line in raw for line in (T + b"OTHER_VERSION", b"BOOT:SLOT:A:VERSION:2", DESKTOP)))


def case_new_installation(trial: Trial) -> None:
    """A new installation after a trial: before its first start, after it, and with the disk of the earlier trial."""
    bench = new_installation(trial, "again", ended_trial(trial, "again-ended"))

    def same_computer(name: str, disk: Path | None) -> Computer:
        computer = Computer(trial, name, new_tpm=True)
        shutil.copyfile(bench.directory / "OVMF_VARS.fd", computer.directory / "OVMF_VARS.fd")
        computer.use_tpm(bench.tpm)
        if disk is not None:
            computer.replace_disk(disk)
        return computer

    computer = same_computer("again-never", bench.target)
    computer.from_medium(ENDED, UNFINISHED, keys=["f9"])
    trial.check("a trial whose disk never started ends", nothing_left(computer.facts()))
    raw = same_computer("again-goes-on", bench.target).from_medium(b"INSTALLER:START", keys=["esc"])
    trial.check("or goes on to the installer", b"INSTALLER:START" in raw)

    computer = same_computer("again-earlier-disk", None)
    computer.extra, before = PAUSE, computer.facts()
    raw = computer.from_disk(b"BOOT:FAIL:REGISTRATION", b"BOOT:EBS_OK")
    trial.check("the disk of the earlier trial does not start", b"BOOT:EBS_OK" not in raw)
    trial.check("and changes nothing", computer.facts() == before)

    store = bytearray((rpb.OUT / "store.img").read_bytes())
    rpb.place(store, "A", "i2")
    rpb.place(store, "recovery-inbox", "a2")
    service.first_starts(bench, service.install_disk.check(bench.target, bytes(store)), account=True)
    trial.check("the new installation starts and signs in", True)


def case_ordinary_loader(trial: Trial) -> None:
    """The disk of a trial with the loader of an ordinary TEST image."""
    env = {key: value for key, value in os.environ.items() if key != SETTING}
    efi = loader("ordinary", SIGNED_DESKTOP_LOADER, env)
    if b"TRIAL_INSTALLATION" in efi.read_bytes():
        raise ValueError("the ordinary loader is one of a trial")
    image = medium.esp_image.build_image(with_loader(efi, trial.base / "esp-ordinary"))
    trial.check("control: the same keys sign in on the running trial", Computer(trial, "ordinary-control").signs_in())
    computer = Computer(trial, "ordinary", like=ended_trial(trial, "ordinary-ended"))
    start, end = medium.esp_image.PART_START * SECTOR, (medium.esp_image.PART_END + 1) * SECTOR
    with computer.disk.open("r+b") as file:
        file.seek(start)
        file.write(image[start:end])
    before = computer.registration()
    if trial.args.computer:
        computer.extra = PAUSE
        raw = computer.from_disk(b"M1:FAIL:OTHER_TPM", DESKTOP)
        trial.check("ended: the kernel does not start without the name from the loader", b"M1:FAIL:OTHER_TPM" in raw)
    else:
        trial.check("ended: the right password opens nothing", not computer.signs_in())
    trial.check("no index or variable came back", computer.registration() == before)


def case_copies(trial: Trial) -> None:
    first, second = regions.SLOT_A_MANIFEST, regions.SLOT_B_MANIFEST
    computer = Computer(trial, "copies")
    whole = computer.slot(first)
    trial.check("both copies of the system are equal and not empty", whole == computer.slot(second) and any(whole))
    computer.damage(first)
    trial.check("the first copy is damaged", computer.slot(first) != whole)
    trial.check("the trial starts from the second copy and signs in", computer.signs_in())
    trial.check("the first copy is repaired", computer.slot(first) == whole)
    trial.check("the second copy is unchanged", computer.slot(second) == whole)
    computer = Computer(trial, "copies-both")
    computer.damage(first)
    computer.damage(second)
    before = computer.registration()
    raw = computer.from_disk(b"BOOT:FAIL:NO_VALID_SLOT", DESKTOP)
    trial.check("with both copies damaged the system does not start", b"BOOT:FAIL:NO_VALID_SLOT" in raw)
    trial.check("and the TPM indices and variables stay", computer.registration() == before)


def case_two_disks(trial: Trial) -> None:
    computer = Computer(trial, "beside")
    disk, content = computer.second_disk()
    if trial.args.computer:
        computer.extra = (*computer.extra, *PAUSE)
        raw = computer.from_disk(b"M1:FAIL:NVME_ROUTE", DESKTOP)
        trial.check("beside a second NVMe disk the trial stops with a code", DESKTOP not in raw)
    else:
        trial.check("beside a second NVMe disk the trial starts and signs in", computer.signs_in())
    trial.check("that disk is unchanged", medium.digest(disk) == content)
    computer = ended_trial(trial, "two")
    computer.replace_disk(None)
    disk, content = computer.second_disk()
    computer.extra, empty = (*computer.extra, *PAUSE), medium.digest(computer.disk)
    raw = computer.from_medium(b"M1:FAIL:NVME_ROUTE", b"INSTALLER:START")
    trial.check("with two NVMe disks the installation stops with a code", b"M1:FAIL:NVME_ROUTE" in raw)
    page = (computer.directory / f"end-{computer.starts}.ppm").read_bytes().split(b"\n", 3)[3]
    trial.check("the reason stands on the screen, in white on black", set(page) == {0, 255})
    trial.check("and does not restart", b"SESSION:RESTART" not in raw.splitlines())
    trial.check("both disks are unchanged", medium.digest(computer.disk) == empty and medium.digest(disk) == content)


def hide_store(disk: Path, store: int) -> None:
    """Give the partition of the store another type, in both tables, and take the mark of the store away."""
    with disk.open("r+b") as file:
        for header in (0, regions.HEADER_COPY):
            file.seek((store + header) * SECTOR)
            file.write(bytes(len(regions.STORE_MAGIC)))
        last = file.seek(0, 2) // SECTOR - 1
        for sector in (1, last):
            file.seek(sector * SECTOR)
            header = bytearray(file.read(92))
            entries, count, size = struct.unpack_from("<QII", header, 72)
            file.seek(entries * SECTOR)
            table = bytearray(file.read(count * size))
            place, = (at for at in range(0, len(table), size) if struct.unpack_from("<Q", table, at + 32)[0] == store)
            table[place] ^= 1
            file.seek(entries * SECTOR)
            file.write(table)
            header[88:92] = struct.pack("<I", zlib.crc32(table))
            header[16:20] = bytes(4)
            header[16:20] = struct.pack("<I", zlib.crc32(header))
            file.seek(sector * SECTOR)
            file.write(header)


def case_own_disk_only(trial: Trial) -> None:
    """The start disk lost its store and a SATA disk has a good one: the loader of a trial does not look there."""
    computer = Computer(trial, "own-disk-only")
    other = computer.directory / "sata.img"
    service.clone_disk(computer.disk, other)
    hide_store(computer.disk, trial.store)
    before = medium.digest(computer.disk), medium.digest(other)
    computer.extra = ("-drive", "if=none,id=sata,format=raw,cache=writeback,file=sata.img",
                      "-device", "ide-hd,drive=sata,bus=ide.0", *PAUSE)
    raw = computer.from_disk(b"BOOT:FAIL:NO_STORE", b"BOOT:EBS_OK")
    trial.check("the loader finds no system", b"BOOT:FAIL:NO_STORE" in raw and b"BOOT:EBS_OK" not in raw)
    trial.check("both disks are unchanged", (medium.digest(computer.disk), medium.digest(other)) == before)


def case_usb_keyboard(trial: Trial) -> None:
    """USB is off, so an installer with only a USB keyboard says so and waits. The same keys work on a built-in one."""
    for built_in in (True, False):
        computer = ended_trial(trial, "keyboard-built-in" if built_in else "keyboard-usb")
        computer.replace_disk(None)
        computer.built_in_keyboard, empty = built_in, medium.digest(computer.disk)
        # The firmware still reads this keyboard: it chooses Install.
        computer.extra = () if built_in else ("-device", "usb-kbd,bus=usb.0")
        # The page about the missing keyboard comes well after the start: wait until the desktop says that it is shown.
        ready = b"INSTALLER:START" if built_in else b"INPUT:SHOWN:000000000000010a"
        raw = computer.from_medium(ready, after=("tab", "ret", "tab", "ret"))
        before, after = ((computer.directory / f"{name}-{computer.starts}.ppm").read_bytes()
                         for name in ("start", "end"))
        if built_in:
            trial.check("keys of a built-in keyboard change the page of the installer", before != after)
        else:
            trial.check("keys of a USB keyboard change nothing on the page", before == after != plan)
            trial.check("and USB is off", b"USB:SUPPORT:U10" in raw.splitlines())
            trial.check("and the disk is unchanged", medium.digest(computer.disk) == empty)
        plan = before


DIFFERENT = {
    "the port in another place": (dict(port_at=0xa), b"OTHER_PLACE"),
    "no port": (dict(port=None), b"OTHER_PLACE"),
    "another port": (dict(port="ioh3420"), b"OTHER_PORT"),
    "another disk": (dict(disk=",use-intel-id=on"), b"OTHER_DISK"),
    "USB in another place": (dict(usb_at=0xe), b"OTHER_USB"),
    "another USB controller in the same place": (dict(usb="nec-usb-xhci"), b"OTHER_USB"),
    # Before the right one: the last controller is then the right one, and only their number can refuse.
    "a second USB controller": (dict(more=("-device", "qemu-xhci,id=second,addr=0xa")), b"OTHER_USB"),
    "an older USB controller": (dict(more=("-device", "ich9-usb-uhci1,id=old,addr=0xe")), b"OLDER_USB"),
    "no IOMMU": (dict(iommu=False), b"NVME_UNIT"),
}


def case_different(trial: Trial) -> None:
    """One device differs at a time: a code, and after the firmware nothing reaches the disk controller."""
    if not trial.args.computer:
        return trial.check("only with --computer", True)
    empty = ended_trial(trial, "different-ended")
    empty.replace_disk(None)
    for number, (name, (change, code)) in enumerate(DIFFERENT.items()):
        for medium_start in (False, True):
            computer = Computer(trial, f"different-{number}-{medium_start:d}", like=empty if medium_start else None)
            computer.extra, disk = TRACE, medium.digest(computer.disk)
            with mock.patch.dict(SHAPE, change):
                raw = (computer.from_medium if medium_start else computer.from_disk)(
                    b"M1:FAIL:" + code, DESKTOP, SAME)
            where = "medium" if medium_start else "disk"
            trial.check(f"{name}, from the {where}: stops with its own code", b"M1:FAIL:" + code in raw and SAME not in raw)
            layouts.untouched((computer.directory / "trace.txt").read_text(errors="replace"))
            trial.check(f"{name}, from the {where}: the disk is unchanged", medium.digest(computer.disk) == disk)
        # What stopped does not end the way back: F9 on the medium, in the computer as it was.
    computer = Computer(trial, "different-end")
    with mock.patch.dict(SHAPE, usb_at=0xe):
        computer.extra = PAUSE
        computer.from_disk(b"M1:FAIL:OTHER_USB", DESKTOP)
        computer.extra = ()
        computer.from_medium(ENDED, UNFINISHED, KEPT, keys=["f9"])
    trial.check("after a refusal, and in the computer that is refused, F9 still ends the trial",
                nothing_left(computer.facts()))
    for medium_start in (False, True):
        computer = Computer(trial, f"different-size-{medium_start:d}", like=empty if medium_start else None)
        with computer.disk.open("r+b") as file:
            file.truncate(service.SIZE + 8 * SECTOR)
        computer.extra, disk = PAUSE, medium.digest(computer.disk)
        code = b"M1:FAIL:" + (b"OTHER_SIZE" if medium_start else b"NVME_START_OTHER")
        raw = (computer.from_medium if medium_start else computer.from_disk)(code, DESKTOP, b"INSTALLER:START")
        trial.check(f"a disk of another size, {'medium' if medium_start else 'disk'}: stops before anything is written",
                    code in raw and medium.digest(computer.disk) == disk)


def case_other_tpm(trial: Trial) -> None:
    """A loader for this TPM with the kernels for another one: the kernel compares the name itself."""
    if not trial.args.computer:
        return trial.check("only with --computer", True)
    computer = Computer(trial, "other-tpm", new_tpm=True)
    shutil.copyfile(service.firmware()[1], computer.directory / "OVMF_VARS.fd")
    name = trial.base.parent / f"name-{trial.base.name}"
    name.write_bytes(tpm_seed.ek_name(*run_tpm.swtpm(), computer.tpm))
    efi = loader("other-tpm", f"{SIGNED_DESKTOP_LOADER},trial-installation", os.environ | {SETTING: str(name)})
    esp = with_loader(efi, rpb.OUT / f"esp-trial-tpm-{trial.base.name}")
    whole, proof = trial.medium.with_name("medium-whole.img"), rpb.OUT / "copy-account.bin"
    own = proof.read_bytes()
    trial.medium.rename(whole)
    try:
        # The installer copies only a loader that the release was signed with.
        medium.prepare_proof(environment(), esp.name.removeprefix("esp-"), "account")
        medium.write_medium(trial.medium, "account", esp.name.removeprefix("esp-"))
        bench = new_installation(trial, "other-tpm-installed", computer)
    finally:
        whole.replace(trial.medium)
        proof.write_bytes(own)
    shutil.copyfile(bench.directory / "OVMF_VARS.fd", computer.directory / "OVMF_VARS.fd")
    computer.use_tpm(bench.tpm)
    computer.replace_disk(bench.target)
    # At the first start the loader itself writes the second copy and the recovery image to the store.
    store = trial.store, regions.STORE_SECTORS
    computer.extra, others = TRACE, layouts.outside(computer.disk, store)
    raw = computer.from_disk(b"M1:FAIL:OTHER_TPM", DESKTOP, SAME)
    trial.check("the kernel for another TPM stops with its own code", b"M1:FAIL:OTHER_TPM" in raw and SAME not in raw)
    layouts.untouched((computer.directory / "trace.txt").read_text(errors="replace"))
    trial.check("only the loader used the disk, and only its own part", layouts.outside(computer.disk, store) == others)


def case_slow_tpm(trial: Trial) -> None:
    """The TPM is too slow while the account is made. The end of the trial still takes everything away."""
    bench = new_installation(trial, "slow", ended_trial(trial, "slow-ended"))
    computer = Computer(trial, "slow-making", new_tpm=True)
    shutil.copyfile(bench.directory / "OVMF_VARS.fd", computer.directory / "OVMF_VARS.fd")
    computer.use_tpm(bench.tpm)
    computer.replace_disk(bench.target)
    slow, key = run_tpm.SlowCommands(), sign_in.First.key
    service.Held(computer.tpm, slow).start()

    def then_slow(person):
        # Only the account is made slowly: from the moment that its recovery key is on the screen.
        found = key(person)
        slow.slow = slow.slow or found is not None
        return found

    computer.control = "held.sock"
    with run_tpm.backend({}, computer.tpm, base_env=trial.env), \
            computer.running(service.target_device("nvme", False)) as machine, \
            mock.patch.object(sign_in.First, "key", then_slow):
        machine.until(lambda: layouts.cold.product_ready(machine.kernel(), viewer=True))
        machine.pause(5)
        service.sign_in(machine, 1)
        machine.pause(30)
        machine.control.command("screendump", {"filename": "slow.ppm"})
        machine.pause(1)
        shown = desktop_open((computer.directory / "slow.ppm").read_bytes())
    computer.control = "ctrl.sock"
    trial.check("the TPM was too slow and no account opened", slow.spoiled > 2 and not shown)
    computer.from_medium(ENDED, UNFINISHED, KEPT, keys=["f9"])
    trial.check("the trial ends and nothing is left", nothing_left(computer.facts()))


def with_memory(command, directory: Path, work) -> None:
    """Stop the guest and let `work(address, value)` write four bytes as a device would see them, or read them
    without a value. Only the debug server of QEMU reaches the registers of a device from outside."""
    path = directory / "gdb.sock"
    command("human-monitor-command", {"command-line": "gdbserver unix:gdb.sock,server=on,wait=off"})
    with socket.socket(socket.AF_UNIX) as server:
        server.settimeout(10)
        server.connect(os.path.relpath(path))

        def ask(text: str) -> str:
            server.sendall(b"$%s#%02x" % (text.encode(), sum(text.encode()) & 255))
            data = b""
            while not (found := re.search(rb"\$([^#]*)#..", data)):
                if not (part := server.recv(4096)):
                    raise RuntimeError("the debug server of QEMU ended")
                data += part
            server.sendall(b"+")
            return found[1].decode()

        def at(address: int, value: int | None = None) -> int:
            if value is None:
                return int.from_bytes(bytes.fromhex(ask(f"m{address:x},4")), "little")
            if ask(f"M{address:x},4:{value.to_bytes(4, 'little').hex()}") != "OK":
                raise RuntimeError("QEMU refused a write")
            return value

        if ask("Qqemu.PhyMemMode:1") != "OK":
            raise RuntimeError("QEMU has no access to physical memory here")
        work(at)
        ask("D")
    command("human-monitor-command", {"command-line": "gdbserver none"})


def usb_controller(command) -> tuple[int, int]:
    """The bus address and the first register of the one USB controller."""
    found = [(one["bus"] << 20 | one["slot"] << 15 | one["function"] << 12, one["regions"][0]["address"])
             for bus in command("query-pci") for one in bus["devices"] if one["class_info"]["class"] == 0x0c03]
    if len(found) != 1:
        raise RuntimeError(f"{len(found)} USB controllers")
    return found[0]


def start_usb(command, directory: Path) -> None:
    """The controller that the kernel stopped runs again, as when the firmware uses it."""
    _, registers = usb_controller(command)

    def work(at):
        operation = registers + (at(registers) & 0xff)
        if at(operation + 4) & 1 != 1:
            raise RuntimeError("the kernel did not stop the USB controller")
        at(operation, at(operation) | 1)

    with_memory(command, directory, work)


def lose_usb(command, directory: Path) -> None:
    """The controller has no registers any more, so the kernel cannot take it from the firmware."""
    place, _ = usb_controller(command)

    def work(at):
        # Where q35 firmware puts the configuration space of the devices.
        base = next(base for base in (0xe0000000, 0xb0000000) if at(base + place + 8) >> 8 == 0x0c0330)
        at(base + place + 0x10, 0)
        at(base + place + 0x14, 0)

    with_memory(command, directory, work)


class UsbMoves(service.Person):
    """USB runs again while the installer writes."""
    moved = False

    def __call__(self, serial, process):
        super().__call__(serial, process)
        if not self.moved and self.qmp is not None and service.DONE[2].encode() in serial:
            self.moved = True
            start_usb(self.qmp.command, self.run_dir)


def case_usb_moves(trial: Trial) -> None:
    """USB stays with the firmware, or runs again once the disk is open."""
    if not trial.args.computer:
        return trial.check("only with --computer", True)

    computer = Computer(trial, "usb-kept")
    disk = medium.digest(computer.disk)
    with run_tpm.backend({}, computer.tpm, base_env=trial.env), \
            computer.running(service.target_device("nvme", False)) as machine:
        machine.until(lambda: b"BOOT:SIGNED:OK" in machine.lines())
        lose_usb(machine.control.command, computer.directory)
        raw = computer.ended(machine, (b"M1:FAIL:USB_NOT_KEPT_OFF", DESKTOP))
    trial.check("USB that the kernel cannot take: stops with its own code", b"M1:FAIL:USB_NOT_KEPT_OFF" in raw)
    trial.check("USB that the kernel cannot take: no desktop and the disk is unchanged",
                DESKTOP not in raw and medium.digest(computer.disk) == disk)
    computer = Computer(trial, "usb-moves")
    # The password can still open the session, from what the start read. The disk itself gets nothing any more.
    computer.extra = ("-D", "trace.txt", "-trace", "pci_nvme_io_cmd", "-trace", "pci_nvme_admin_cmd", *PAUSE)
    trace, seen = computer.directory / "trace.txt", []

    def moves(machine):
        start_usb(machine.control.command, computer.directory)
        machine.until(lambda: b"USB:TAKEN_BACK" in machine.lines())
        machine.pause(2)
        seen.append(trace.stat().st_size)

    computer.signs_in(moves)
    trial.check("USB that runs again is seen, and no command reaches the disk after that",
                seen[0] > 0 and trace.stat().st_size == seen[0])
    trial.check("after a restart the same password works", computer.signs_in(
        lambda machine: seen.append(trace.stat().st_size)))
    trial.check("and there the same steps do reach the disk", trace.stat().st_size > seen[1])

    def stopped(_case, serial, evidence):
        found = service.steps(serial)
        return (b"USB:TAKEN_BACK" in serial and service.DONE[-1] not in found
                and any(line.startswith("INSTALLER:STOPPED:") for line in found)
                and evidence["actions"][-1:] == [dict(picture="end")]), f"the installation reported {found}"

    like = ended_trial(trial, "usb-ended")
    bench = installation(trial, "usb-install", like)
    bench.start("usb", stopped, person=UsbMoves, bus="usb")
    trial.check("USB that runs again during the installation: it stops and is not done", True)


def case_no_random_source(trial: Trial) -> None:
    """The processor of a computer gives no random numbers. The loader stops before the first change."""
    if not trial.args.no_sign:
        return trial.check("only with --no-sign", True)
    computer = Computer(trial, "no-random", new_tpm=True)
    shutil.copyfile(service.firmware()[1], computer.directory / "OVMF_VARS.fd")
    computer.replace_disk(None)
    before = computer.facts()
    with mock.patch.dict(SHAPE, processor=",-rdseed"):
        raw = computer.from_medium(T + b"TPM:ENTROPY:0000000000000000", b"INSTALLER:START")
    trial.check("the loader names the source that failed and stops",
                b"BOOT:RNG_PROCESSOR:FAILED" in raw and b"INSTALLER:START" not in raw)
    trial.check("nothing changed", computer.facts() == before)


def case_power_cuts(trial: Trial) -> None:
    """The power goes off after each write of the end. The disk does not start then, and the medium goes on."""
    efi = loader("cut", f"{SIGNED_DESKTOP_LOADER},trial-installation,product-cut-test", dict(os.environ))
    esp, whole = with_loader(efi, rpb.OUT / f"esp-trial-cut-{trial.base.name}"), trial.medium
    for number in range(1, 20):
        computer = Computer(trial, f"cut-{number}")
        disk = computer.facts()[1]
        (esp / "CUT").write_bytes(bytes([48 + number]) + b"P")
        trial.medium = trial.base / "medium-cut.img"
        medium.write_medium(trial.medium, "account", esp.name.removeprefix("esp-"))
        raw = computer.from_medium(b"BOOT:CUT", ENDED, UNFINISHED, KEPT, keys=["f9"])
        trial.medium = whole
        if b"BOOT:CUT" not in raw:
            trial.check(f"the end has {number - 1} writes and each was cut", ENDED in raw and number > 1)
            return
        # The last write takes the last variable, and with it what says that a trial was here.
        last = not any(computer.registration()[2])
        words = T + b"ENDING", T + b"NOT_REGISTERED"
        raw = computer.from_disk(*words, DESKTOP)
        trial.check(f"cut {number}: the disk does not start", words[last] in raw and DESKTOP not in raw)
        if not last:
            computer.from_medium(ENDED, UNFINISHED, KEPT, keys=["f9"])
        after = computer.facts()
        trial.check(f"cut {number}: the end is complete and the disk is as it was",
                    nothing_left(after) and after[1] == disk)
    raise ValueError("the end of a trial has more writes than this test cuts")


CASES = {name.removeprefix("case_").replace("_", "-"): case for name, case in list(globals().items())
         if name.startswith("case_")}


def passed(report: dict) -> bool:
    """A case without any result did not run, so it does not pass."""
    return "error" not in report and bool(report["cases"]) and all(
        case and all(result["passed"] for result in case) for case in report["cases"].values())


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--timeout", type=int, default=300)
    parser.add_argument("--case", action="append", choices=CASES, help="Only this case. The image is always built.")
    parser.add_argument("--computer", action="store_true", help="The kernel for one computer, with the disk behind a port.")
    parser.add_argument("--no-sign", action="store_true", help="With --computer: no sign of a virtual machine.")
    args = parser.parse_args()
    if args.no_sign and not args.computer:
        parser.error("every other kernel stops without the sign of a virtual machine")
    if any(key.startswith("BARYON_TRIAL") or key.endswith("TRIAL_EK_NAME") for key in os.environ):
        parser.error("this run makes its own virtual computer; a setting for another one is refused")
    qemu = shutil.which("qemu-system-x86_64")
    if qemu is None:
        parser.error("qemu-system-x86_64 is missing")
    frozen, tpm = source_hash(), run_tpm.fresh_state()
    base = BUILD / "run/trial-installation" / uuid.uuid4().hex[:8]
    base.mkdir(parents=True)
    report = dict(schema_version=1, source_sha256=frozen, tpm="TEST: virtual TPM", cases={},
                  computer=args.computer, sign_of_a_virtual_machine=not args.no_sign)
    # The name of the computer stays outside the repository, also when it is a virtual one.
    with tempfile.TemporaryDirectory(prefix="trial-name-") as directory:
        name = Path(directory) / "name"
        name.write_bytes(tpm_seed.ek_name(*run_tpm.swtpm(), tpm))
        settings, patches = {SETTING: str(name)}, contextlib.ExitStack()
        # USB stays off in a trial.
        beside = ["USB:SUPPORT:U10", "IOMMU:DISK:CONTAINED"]
        if args.computer:
            devices = Path(directory) / "devices"
            devices.write_text(setting())
            settings[DEVICES] = str(devices)
            beside.insert(0, "IOMMU:DISK:PORTS:CHECKED")
            patches.enter_context(mock.patch.object(service, "target_device", shaped_target))
            patches.enter_context(mock.patch.object(medium, "medium_device", shaped_medium))
        if args.no_sign:
            net, plain = service.net, service.net.as_computer
            patches.enter_context(mock.patch.object(net, "as_computer", lambda command, processor=net.COMPUTER:
                                                    plain(command, processor + SHAPE["processor"] + ",-hypervisor")))
            # A trial stops earlier when a source fails: `case_no_random_source`.
            patches.enter_context(mock.patch.object(service, "no_random", lambda name, _bench: {"not_run": name}))
        with patches, mock.patch.dict(os.environ, settings), \
                mock.patch.object(service, "beside", lambda _target: beside):
            build(args)
            trial = Trial(args, base, install(args, tpm), tpm, qemu)
            for case in args.case or CASES:
                trial.results = report["cases"][case] = []
                try:
                    CASES[case](trial)
                except (OSError, RuntimeError, ValueError, subprocess.CalledProcessError) as error:
                    trial.check(f"{case} stopped: {type(error).__name__}: {error}", False)
    if source_hash() != frozen:
        report["error"] = "the source changed during the run"
    report["passed"] = passed(report)
    save_json(base / "report.json", report)
    print(f"trial installation (TEST virtual TPM): passed={report['passed']} {base.name}", flush=True)
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    sys.exit(main())
