#!/usr/bin/env python3
"""The installer process on virtual disks (issue #1623), with the keys of a person.

A new computer starts from a signed installation medium beside one other disk. The keys choose
that disk, agree and shut down. An empty disk must afterwards hold exactly the installed layout and the
token. The computer must then start from that disk alone; the loader installs the exact
recovery inbox in slot 0, and only the token and data partition may otherwise change. A disk that
is in use, has content somewhere, or is too small must keep every byte, and so must every disk of
a computer without a token. QEMU logs each write and flush of the installation. For a power cut, the
runner makes the disk of that moment, with only a part of the writes since the last flush. The
same keys must then complete the installation, or the disk must already be complete.
Every target saves a note and reopens it after shutdown. The separate --account case installs
the signed release with sign-in, creates a disposable account, then signs in on both starts.
It then boots the signed recovery copy after damaging both copies of the release on a clone.
A second clone must stop with the installed recovery copy damaged as well.
Add --disk-32-gib to the virtio account run to test the VM-FR capacity alone.
Its separate account-32-gib.json is not a full VM-FR result.
Add --computer to the account run for a machine without a random device: every seed then
comes from the processor and the virtual TPM. It also shows the refusal when either of the two
fails. Its result is account-computer.json.
Use --account for both the build and the run. It does not replace the power-cut trial.
`--build` makes the medium. Every disk is a new regular file. QEMU evidence only."""
from __future__ import annotations
import argparse
import hashlib
from concurrent.futures import ThreadPoolExecutor
import re
import select
import shutil
import socket
import struct
import sys
import threading
import time
import uuid
from collections.abc import Callable
from contextlib import contextmanager, nullcontext
from functools import partial
from pathlib import Path
from common import environment, firmware, save_json, source_hash, tpm_args
from evidence_paths import report_error
import install_disk
import run_disk_layouts as layouts
import run_installer_kernel as medium
import run_product_boot as rpb
import run_settings
import run_signed_desktop as signed
import run_tpm
from run import intel_iommu_args
from run_vm_fr import SYSTEM_DISK_BYTES
import tpm_seed
import run_window_session_net as net

FEATURE = "native-window-session-net"
SIZE = 640 * 1024 * 1024
NAME = "BARYON-TEST-EMPTY"
# Choose is focused; Accept, the first drive, then Install. Accept and Install need a second on the screen.
KEYS = ("ret", "tab", "tab", "ret", "tab", "ret", "tab", "ret")
# The end of an installation only offers to shut down, because the medium is still there.
SHUT_DOWN = ("tab", "ret")
OFF = b"POWER:S5:WRITE"
PAUSE_S = 2.5
START = ["DISK:CAPTURED", "INSTALLER:START"]
# No process may fail, in an installation or in the start after it.
FAILURE = re.compile(rb"^(?:WINDOW:(?:FAIL|EXIT_CODE:0*[1-9]|FAULT_)|KERNEL:PANIC|M\d+[A-Z]*:FAIL)", re.M)
SEEN = "INSTALLER:TARGET:"
# What the loader says during the registration, and when the TPM did not answer.
SETTING_UP = b"Setting up this computer."
GAVE_UP = b"BOOT:REGISTRATION:STOPPED:6"
OFF_AND_ON = b"Turn the computer off completely, wait a moment and start it"
NO_ANSWER_S = 900  # The firmware waits minutes for each command.
STOPPED = b"SESSION:STOPPED:RESTART_LIMIT"
DONE = ["INSTALLER:WRITE_RIGHT", *(f"INSTALLER:STEP:{n:020d}" for n in (1, 2, 3, 4)), "INSTALLER:DONE"]
# Pictures of the work and of the end, when the installation comes that far.
LATER = {"step": DONE[3].encode(), "done": DONE[-1].encode()}
SETTINGS_SERVED = b"WINDOW:SETTINGS:SERVED:%020d" % 1


class Person(net.RelinkFault):
    """One key at a time, once the installer runs, with a picture before each. A page that is still being
    drawn ignores keys, and that can take longer than PAUSE_S, so a key waits until the picture stands still."""

    choice = KEYS
    last = None

    def __call__(self, serial, process):
        if b"INSTALLER:START" not in serial:
            return
        if self.qmp is None:
            self.qmp, self.directory = self.connect(self.run_dir, process, self.deadline)
            self.next = time.monotonic() + 2 * PAUSE_S
        taken = {action["picture"] for action in self.actions}
        for name, line in LATER.items():
            if line in serial and name not in taken:
                self.picture(name)
                # The line comes before the page is drawn, and a key before that is lost.
                self.next = time.monotonic() + PAUSE_S
        if time.monotonic() < self.next or "end" in taken:
            return
        pressed = sum("key" in action for action in self.actions)
        keys = self.choice + SHUT_DOWN if "done" in taken else self.choice
        self.next = time.monotonic() + PAUSE_S
        if not self.still():
            return
        if pressed == len(keys):
            # An installation that still runs has more keys to come. The last picture is the one
            # that stays on a computer that cannot turn itself off.
            if DONE[0].encode() not in serial or b"INSTALLER:STOPPED:" in serial or OFF in serial:
                self.picture("end")
            return
        self.picture(f"before-{pressed}", key=keys[pressed])
        self.qmp.command("send-key", {"keys": [{"type": "qcode", "data": keys[pressed]}], "hold-time": 50})
        self.last = None  # Only pictures after this key can show that its page stands still.

    def still(self):
        self.qmp.command("screendump", {"filename": "now.ppm"})
        now = self.run_dir / "now.ppm"
        before, self.last = self.last, medium.digest(now)
        now.unlink()
        return before == self.last

    def picture(self, name, **more):
        self.qmp.command("screendump", {"filename": f"{name}.ppm"})
        self.actions.append(dict(picture=name, **more))


class Undecided(Person):
    """The plan is on the screen, and nobody presses Install."""

    choice = KEYS[:-1]


class Decline(Person):
    """The first page of the licence, and there the control that declines and shuts down."""

    choice = ("ret", "tab", "tab", "tab", "ret")


class LeavesPlan(Person):
    """Not now, shut down, before a drive is chosen."""

    choice = ("tab", "ret")


class LeavesChosen(Person):
    """Not now, shut down, one step after the button that installs."""

    choice = (*KEYS[:-1], "tab", "ret")


class Reader(Person):
    """Nothing can be installed: to the page with the code and back, and no key that shuts down."""

    choice = ("tab", "tab", "ret", "esc")


class Picture(net.RelinkFault):
    """A picture of the desktop, a few seconds after it reported complete."""

    def __call__(self, serial, process):
        if self.actions or not desktop(serial):
            return
        if self.qmp is None:
            self.qmp, self.directory = self.connect(self.run_dir, process, self.deadline)
            self.next = time.monotonic() + 2 * PAUSE_S
        if time.monotonic() >= self.next:
            self.qmp.command("screendump", {"filename": "desktop.ppm"})
            self.actions.append(dict(picture="desktop"))


class Text(net.RelinkFault):
    """A picture of the text that stays when the computer may not restart any more."""

    def __call__(self, serial, process):
        if not self.actions and STOPPED in serial:
            self.qmp, self.directory = self.connect(self.run_dir, process, self.deadline)
            self.qmp.command("screendump", {"filename": "text.ppm"})
            self.actions.append(dict(picture="text"))


class Held(threading.Thread):
    """Between QEMU and the software TPM. It can keep the commands back, and the control channel still answers:
    a software TPM that is paused as a whole stops QEMU itself, when the firmware wants to cancel its command."""

    def __init__(self, directory: Path, random: run_tpm.BadRandom | None = None):
        super().__init__(daemon=True)
        self.random = random
        self.answers, self.control = threading.Event(), directory / "ctrl.sock"
        self.answers.set()
        self.server = socket.socket(socket.AF_UNIX)
        self.server.bind(str(directory / "held.sock"))
        self.server.listen(1)

    def run(self):
        qemu, tpm, commands = self.server.accept()[0], socket.socket(socket.AF_UNIX), None
        tpm.connect(str(self.control))
        links = {qemu: tpm, tpm: qemu}
        try:
            while True:
                waiting = [one for one in links if one is not commands or self.answers.is_set()]
                for source in select.select(waiting, [], [], 0.05)[0]:
                    data, passed, *_ = socket.recv_fds(source, 4096, 1)
                    if not data:
                        return
                    if passed:
                        # QEMU hands over the socket for the commands.
                        commands = socket.socket(fileno=passed[0])
                        ours, theirs = socket.socketpair()
                        links.update({commands: ours, ours: commands})
                        with theirs:
                            socket.send_fds(tpm, [data], [theirs.fileno()])
                    else:
                        if self.random and commands and source is commands:
                            data = self.random.request(data)
                        elif self.random and commands and links[source] is commands:
                            data = self.random.answer(data)
                        links[source].sendall(data)
        except OSError:
            pass  # QEMU or the software TPM ended.
        finally:
            for one in (self.server, *links):
                one.close()


class NoAnswer(Text):
    """The TPM gets no command from the begin of the registration until the loader gave up."""

    def __init__(self, held: Held, *rest):
        super().__init__(*rest)
        self.held = held

    def __call__(self, serial, process):
        path = self.run_dir / "serial.txt"
        while self.held.answers.is_set() and not self.actions and process.poll() is None and time.monotonic() < self.deadline:
            # QEMU makes the file, and it can start later than this.
            if path.exists() and SETTING_UP in path.read_bytes():
                self.held.answers.clear()
            time.sleep(0.001)
        if not self.actions and GAVE_UP in serial:
            self.held.answers.set()
            self.qmp, self.directory = self.connect(self.run_dir, process, self.deadline)
            self.qmp.command("screendump", {"filename": "text.ppm"})
            self.actions.append(dict(picture="text"))

    def close(self):
        self.held.answers.set()
        super().close()


def gave_up(_case, serial, evidence):
    """The loader named the reason, and nothing was started."""
    passed = GAVE_UP in serial and b"Reason: L8 (REGISTRATION_6)" in serial and OFF_AND_ON in serial and b"BOOT:EBS_OK" not in serial
    return passed and bool(evidence["actions"]), "the loader did not stop for the TPM"


def desktop(serial: bytes) -> bool:
    # Settings can serve requests before INIT has started the applications.
    return (b"INSTALLER:" not in serial
            and SETTINGS_SERVED in serial.splitlines()
            and layouts.cold.product_ready(serial, viewer=True))


def installed(_case, serial, evidence):
    found = steps(serial)
    passed = found == [*START, *DONE] and OFF in serial.replace(b"\r", b"").split(b"\n")
    return passed and evidence["actions"][-1:] == [dict(picture="end")], f"the installation reported {found}"


def refused(size: int = SIZE):
    """The installer examined the disk of this size, all keys are gone, and there was no right to write."""
    def check(_case, serial, evidence):
        found = steps(serial)
        seen = {line for line in medium.lines(serial) if line.startswith(SEEN)}
        passed = found == START and seen == {f"{SEEN}{size // 512:020d}"}
        return passed and evidence["actions"][-1:] == [dict(picture="end")], f"the installation reported {found} on {seen}"
    return check


def left(case, serial, evidence):
    """The person shut the computer down: all that refused() asks, and the power went off."""
    passed, found = refused()(case, serial, evidence)
    return passed and OFF in serial.replace(b"\r", b"").split(b"\n"), f"{found}, and leaving asks for {OFF.decode()}"


def settled(variables: bytes) -> str:
    """The digest of the firmware variables without the token, which every start of the medium draws again."""
    head, mark, rest = variables.partition(b"BOSPND01")
    if not mark or b"BOSPND01" in rest or len(rest) < 32:
        raise ValueError("the firmware does not hold one pending installation")
    return hashlib.sha256(head + mark + bytes(32) + rest[32:]).hexdigest()


def stopped(_case, serial, evidence):
    """The reading of the whole disk before the first write found content of its own."""
    found = steps(serial)
    passed = found == [*START, *DONE[:2], f"INSTALLER:STOPPED:{5:020d}"]
    return passed and evidence["actions"][-1:] == [dict(picture="end")], f"the installation reported {found}"


def no_token(reason: int):
    """The support code must agree with the refusal before any installer scan."""
    def check(_case, serial, evidence):
        found = steps(serial)
        passed = found == [START[0], f"INSTALLER:NO_TOKEN:{reason:020d}",
                           f"INSTALLER:SUPPORT:{medium.SUPPORT[reason]}", START[1]]
        passed = passed and SEEN.encode() not in serial and evidence["actions"][-1:] == [dict(picture="end")]
        return passed, f"the installation reported {found}"
    return check


def check_code_page(directory: Path, name: str = "no-token") -> None:
    """Reader opens the help code with Enter and returns to the same focus with Escape."""
    before, code, back = (medium.digest(directory / f"start-{name}-{frame}.ppm")
                          for frame in ("before-2", "before-3", "end"))
    if before == code or before != back:
        raise ValueError("the help code page did not open and return to the refusal")


def either(case, serial, evidence):
    passed, error = installed(case, serial, evidence)
    return passed or refused()(case, serial, evidence)[0], error


def beside(target: str) -> list[str]:
    """USB and the NVMe disk use one IOMMU. Behind a bridge only a USB controller of Intel may stay on."""
    if target == "nvme-bridge":
        return ["IOMMU:DISK:PORTS:CHECKED", "USB:SUPPORT:U10", "IOMMU:DISK:CONTAINED"]
    return ["USB:STARTED", "IOMMU:DISK:CONTAINED"]


def disk_ready(serial: bytes, erase: bool, *, target: str = "virtio") -> bool:
    nvme = target != "virtio"
    names = b"DISK:", b"INSTALL_TOKEN:", b"WINDOW:MANIFEST:", b"NVME:"
    if nvme:
        names += b"USB:SUPPORT:", b"USB:STARTED", b"IOMMU:DISK:"
    events = [line for line in serial.splitlines() if line.startswith(names)]
    expected = [b"DISK:CAPTURED", b"WINDOW:MANIFEST:PASS"]
    if nvme:
        expected.insert(0, b"NVME:INSTALLED")
    if erase:
        expected.insert(0, b"INSTALL_TOKEN:ERASED")
    if nvme:
        expected[:0] = [line.encode() for line in beside(target)]
        if b"POWER:S5:WRITE" in serial.splitlines():
            expected.append(b"NVME:STOPPED")
    return events == expected


def started(_case, serial, evidence, *, erase: bool, target: str = "virtio"):
    if not disk_ready(serial, erase, target=target):
        return False, "unexpected token or disk state before the desktop"
    return desktop(serial) and bool(evidence["actions"]), "the installed disk did not start the desktop"


def kept(kind: str):
    """The kernel stopped at the token, every time, and before any process."""
    def check(_case, serial, evidence):
        passed = b"INSTALL_TOKEN:FAIL:" + kind.upper().encode() in serial and b"WINDOW:" not in serial
        passed = passed and b"INSTALL_TOKEN:ERASED" not in serial
        if kind == "flush":  # The firmware cannot flush either, so it does not start the system again.
            return passed and b"SESSION:RESTART\n" in serial.replace(b"\r", b""), "the start did not stop at the token"
        return passed and STOPPED in serial and bool(evidence["actions"]), "the start did not stop at the token"
    return check


def steps(serial: bytes) -> list[str]:
    return [line for line in medium.lines(serial) if not line.startswith(SEEN)]


def target_device(target: str, with_medium: bool) -> list[str]:
    """The medium stays on virtio. Only a disk started alone owns boot index zero."""
    args = []
    if target == "virtio":
        device = "virtio-blk-pci,drive=target,addr=0x5,disable-legacy=on,num-queues=1,queue-size=8"
    elif target in ("nvme", "nvme-bridge"):
        # Not the slot of the virtio disk or the network card, and once with the numbers of another maker.
        place = "addr=0x8,use-intel-id=on"
        if target == "nvme-bridge":
            args += ["-device", "pcie-root-port,id=bridge,addr=0xc,chassis=1"]
            place = "bus=bridge"
        # This USB controller stands behind the same IOMMU as the disk.
        args = [*intel_iommu_args(), "-device", "qemu-xhci,id=beside,addr=0xb", *args]
        device = f"nvme,drive=target,{place}"
    else:
        raise ValueError("unknown installer target")
    return args + ["-device", f"{device},serial={NAME}" + ("" if with_medium else ",bootindex=0")]


def medium_payload(path: Path, size: int, expected: str | None = None) -> str:
    """Compare the MBR and all non-GPT sectors across independently identified media."""
    install_disk.check_medium(path, size)
    # Disk and partition GUIDs and their checksums vary. Keep medium_sha256 for the entire image.
    span = 1 + install_disk.TABLE
    payload = layouts.outside(path, (1, span), (size // install_disk.SECTOR - span, span))
    if expected is not None and payload != expected:
        raise ValueError("the installation payload differs from the empty case")
    return payload


def medium_evidence(path: Path, size: int, initial: str) -> dict[str, str]:
    """Bind the comparable payload to the unchanged copy used by the VM."""
    if medium.digest(path) != initial:
        raise ValueError("the medium was written")
    return dict(medium_sha256=initial, medium_payload_sha256=medium_payload(path, size))


class Bench:
    """One new computer, with blank firmware and a new TPM, for the starts of one disk, `target.img`."""

    def __init__(self, directory: Path, env: dict, qemu: str, roms: tuple, timeout: int, target: str = "virtio",
                 computer: bool = False):
        self.transport, self.computer = target, computer
        self.processor = net.COMPUTER
        self.directory, self.env, self.qemu, self.timeout = directory, env, qemu, timeout
        directory.mkdir()
        for source, target in zip((*firmware(), *roms),
                                  ("OVMF_CODE.fd", "OVMF_VARS.fd", "bios-256k.bin", "VGA.rom")):
            shutil.copyfile(source, directory / target)
        self.target = directory / "target.img"
        self.tpm, self.control = run_tpm.fresh_state(), "ctrl.sock"

    def start(self, name: str, check, *, with_medium: bool = True, log: bool = False,
              random: bool = True, tpm: bool = True, person: Callable | None = None, fault: str = "", ends: int = 0,
              bus: str = "virtio", four_kn: bool = False, reason: bool = False) -> dict:
        """One start that must pass `check` and stay alive; its files keep the name.
        With `ends` it is a start of an own medium that ends in the loader with that exit code, and with `reason`
        one that the kernel ends with the reason on the screen."""
        log = log or four_kn
        own = self.directory / "medium.img"
        command = [self.qemu, "-L", ".", *net.machine_args("default"), "-nodefaults", "-display", "none", "-monitor", "none",
                   "-serial", "file:serial.txt", "-nic", "none", "-no-shutdown", "-qmp", "unix:qmp.sock,server=on,wait=off",
                   "-device", "VGA,vgamem_mb=4,romfile=VGA.rom,addr=0x2", "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
                   "-drive", "if=pflash,unit=0,format=raw,readonly=on,file=OVMF_CODE.fd",
                   "-drive", "if=pflash,unit=1,format=raw,file=OVMF_VARS.fd",
                   "-object", "rng-random,id=rng0,filename=/dev/urandom"]
        if random:
            command += ["-device",
                        "virtio-rng-pci,rng=rng0,id=rng,addr=0x6,disable-legacy=on,max-bytes=1048576,period=1000"]
        # The medium needs this, and so does the memory in which a password becomes a key (#2401).
        command[command.index("-m") + 1] = medium.MEMORY
        if with_medium:
            # Nothing keeps the guest from a write to its medium except the kernel. The start with a log
            # has a copy of its own, which must stay equal. The others share one, with a temporary layer.
            if log:
                shutil.copyfile(medium.OUT / own.name, own)
                if name in medium.CHANGES:
                    medium.change_byte(own, medium.CHANGES[name])
                    initial_medium = medium.digest(own)
                else:
                    initial_medium = medium.digest(medium.OUT / own.name)
            source = f"file={own}" if log or ends or reason else f"snapshot=on,file={medium.OUT / own.name}"
            command += ["-drive", f"if=none,id=medium,format=raw,{source}", *medium.medium_device(bus, "0x9", "NOS-MEDIUM")]
        if self.computer:
            net.as_computer(command, self.processor)
        source = "format=raw,file=target.img"
        if log:
            (self.directory / "target.log").touch(exist_ok=False)
            source = ("driver=blklogwrites,file.driver=file,file.filename=target.img,"
                      "log.driver=file,log.filename=target.log")
        if fault:
            source = ("driver=blkdebug,werror=report,image.driver=raw,image.file.driver=file,image.file.filename=target.img,"
                      f"inject-error.0.event=none,inject-error.0.errno=5,inject-error.0.{fault}")
            # As on a real computer: a failure restarts it, up to the limit.
            place = command.index("isa-debug-exit,iobase=0xf4,iosize=0x04")
            del command[place - 1:place + 1]
        command += ["-drive", f"if=none,id=target,cache=writeback,{source}"]
        command += target_device(self.transport, with_medium)
        if four_kn:
            command[-1] += ",logical_block_size=4096,physical_block_size=4096"
        reads = self.directory / "target-reads.txt"
        if self.transport != "virtio":
            reads.unlink(missing_ok=True)
            command += ["-trace", f"enable=pci_nvme_read,file={reads.name}"]
        command += self.add_sata()
        if tpm:
            command += tpm_args(self.tpm / self.control, self.directory)
        if ends or reason:
            if reason:  # As on a real computer, where the kernel restarts it. QEMU then waits with the picture.
                place = command.index("isa-debug-exit,iobase=0xf4,iosize=0x04")
                command[place - 1:place + 1] = ["-no-reboot"]
            else:  # With -no-shutdown the exit device only pauses QEMU.
                command.remove("-no-shutdown")
            before = medium.digest(own)
            medium.loader_ends(command, self.directory, self.env, {}, self.tpm, ends, self.reason_shown if reason else None)
            self.check_sata(name)
            if medium.digest(own) != before:
                raise ValueError(f"{name}: the medium was written")
            own.unlink()
            (self.directory / "serial.txt").rename(self.directory / f"start-{name}-serial.txt")
            return {}
        with run_tpm.backend({}, self.tpm, base_env=self.env) if tpm else nullcontext():
            hook = medium.preparing(person or Person) if with_medium else (person or Picture)
            result = net.stopped_boot("no-nic", command, self.directory, self.env, self.timeout, check,
                                      FAILURE.search, hook=hook)
        self.check_sata(name)
        for path in [*self.directory.glob("*.ppm"), self.directory / "serial.txt", self.directory / "stderr.txt"]:
            if not path.name.startswith("start-"):
                path.rename(path.with_name(f"start-{name}-{path.name}"))
        (self.directory / "qmp.sock").unlink(missing_ok=True)
        if self.transport != "virtio":
            markers = result["serial"].splitlines()
            if b"INSTALLER:START" in markers:
                expected = [] if any(line.startswith(b"INSTALLER:NO_TOKEN:") for line in markers) else [b"NVME:TARGET"]
            elif b"WINDOW:MANIFEST:PASS" in markers:
                expected = [b"NVME:INSTALLED"]
            else:
                expected = []  # Registration or erasure stopped before the desktop.
            if expected and b"POWER:S5:WRITE" in markers:
                expected.append(b"NVME:STOPPED")
            if [line for line in markers if line.startswith(b"NVME:")] != expected:
                raise ValueError(f"{name}: unexpected NVMe selection")
        net.check_sources(result["serial"], self.computer or not random)
        passed, error = check(None, result["serial"], result["evidence"])
        if not passed or result["control_error"]:
            raise ValueError(f"{name}: {result['control_error'] or error}")
        if not result["settle_completed"]:
            raise ValueError(f"{name}: settle interval of {net.NO_NIC_SETTLE_S:g}s did not complete")
        if four_kn and (self.directory / "target.log").stat().st_size:
            raise ValueError("the refused 4Kn disk received a write or flush")
        evidence = dict(lines=steps(result["serial"]), duration_s=result["duration_s"])
        if self.transport != "virtio" and with_medium:
            evidence["long_reads"] = long_reads(reads.read_text(encoding="ascii"))
        if log and with_medium:
            try:
                evidence.update(medium_evidence(own, medium.MEDIUM, initial_medium))
            except ValueError as error:
                raise ValueError(f"{name}: {error}") from error
        own.unlink(missing_ok=True)
        before = self.directory / f"start-{name}-before-{len(KEYS + SHUT_DOWN) - 1}.ppm"
        if before.exists() and not whole(before.read_bytes(), before.with_name(f"start-{name}-end.ppm").read_bytes()):
            raise ValueError(f"{name}: the last picture is not complete")
        return evidence

    def reason_shown(self, control, process, deadline: float) -> None:
        machine = layouts.Machine(process, self.directory / "serial.txt", control, deadline)
        layouts.reason_shown(machine, "NVME_ROUTE")
        layouts.quit_now(machine)

    def add_sata(self) -> list[str]:
        """A SATA disk beside an NVMe target: larger and empty, so it looks like the better target, or with the
        bytes of somebody."""
        if self.transport == "virtio":
            return []
        disk = self.directory / "sata.img"
        if not disk.exists():
            with disk.open("xb") as file:
                file.truncate(2 * SIZE)
                if self.transport == "nvme-bridge":
                    file.write(b"the first sector of somebody")
                    file.seek(SIZE)
                    file.write(b"a file of somebody")
            self.sata = medium.digest(disk)
        (self.directory / "sata.log").touch(exist_ok=False)
        return ["-drive", "if=none,id=sata,driver=blklogwrites,file.driver=file,file.filename=sata.img,"
                "log.driver=file,log.filename=sata.log", "-device", "ide-hd,drive=sata,bus=ide.0"]

    def check_sata(self, name: str) -> None:
        """No start writes to it or flushes it, from the firmware to the end. The log stays empty until then; it has no reads."""
        if self.transport == "virtio":
            return
        log = self.directory / "sata.log"
        if log.stat().st_size or medium.digest(self.directory / "sata.img") != self.sata:
            raise ValueError(f"{name}: the SATA disk beside the target was written")
        log.unlink()

    def empty(self, size: int = SIZE) -> None:
        with self.target.open("xb") as file:
            file.truncate(size)


def long_reads(trace: str) -> int:
    """How often the disk was asked whether a range of 128 KiB is zero."""
    return len(re.findall(r"^\S*pci_nvme_read .*\bnlb 256\b", trace, re.M))


def check_empty_scan(directory: Path, size: int) -> None:
    """Keep the first NVMe trace before a medium-free start reuses the trace path."""
    trace = (directory / "target-reads.txt").rename(directory / "first-install.trace")
    # The empty fixture uses one namespace and 512-byte sectors. Other reads
    # (including the checks at both ends) cannot fill a gap in its full scan.
    read = re.compile(
        r"(?:[0-9]+@[0-9]+\.[0-9]+:)?pci_nvme_read cid ([0-9]+) nsid 1 nlb 256 count 131072 lba (0x[0-9a-fA-F]+)"
    )
    sector = next_cid = 0
    with trace.open(encoding="ascii") as lines:
        for line in lines:
            match = read.fullmatch(line.rstrip("\n"))
            if not match:
                sector = 0
                continue
            cid, lba = int(match[1]), int(match[2], 16)
            if lba == 0:
                sector = 0
            if cid >= 0xffff or lba != sector or (sector and cid != next_cid):
                sector = 0
                continue
            sector += 256
            # Device::issue skips the reserved identifier 0xffff.
            next_cid = (cid + 1) % 0xffff
            if sector * 512 == size:
                return
    raise ValueError("no contiguous 128 KiB read sequence across the empty NVMe disk")


def whole(before: bytes, end: bytes) -> bool:
    """The question for the power button makes the panel in the middle of the screen higher at both
    ends. When the computer stops halfway a picture, only the upper end moved."""
    kind, size, _, old = before.split(b"\n", 3)
    width, height = map(int, size.split())
    new = end.split(b"\n", 3)[3]
    row = 3 * width
    if kind != b"P6" or len(old) != row * height or len(new) != len(old):
        raise ValueError("unexpected picture")
    changed = [y for y in range(height) if old[y * row:(y + 1) * row] != new[y * row:(y + 1) * row]]
    return bool(changed) and abs(changed[0] + changed[-1] - (height - 1)) <= 2


def entries(log: Path) -> list[tuple[int, int, bool, int]]:
    """First sector, length in bytes, flush, and place of the data, for each request in the log."""
    found = []
    with log.open("rb") as file:
        magic, version, count, sector = struct.unpack("<QQQI", file.read(28))
        if (magic, version, sector) != (0x6A736677736872, 1, 512):
            raise ValueError("unknown log of writes")
        at = sector
        for _ in range(count):
            file.seek(at)
            first, sectors, flags, _ = struct.unpack("<QQQQ", file.read(32))
            if flags & ~1:
                raise ValueError(f"unexpected request in the log: flags {flags}")
            found.append((first, sectors * sector, bool(flags & 1), at + sector))
            at += sector + sectors * sector
    return found


def cut(log: Path, requests: list, upto: int, target: Path, odd: int = 0) -> None:
    """The disk when the power fails after `upto` requests: every other write since the last flush is lost.
    With `odd` the first of them is lost and the second is kept, without it the other way round."""
    flushed = max((i for i, request in enumerate(requests[:upto]) if request[2]), default=-1)
    with log.open("rb") as source, target.open("xb") as disk:
        disk.truncate(SIZE)
        for i, (first, length, _, at) in enumerate(requests[:upto]):
            if i < flushed or (i - flushed + odd) % 2:
                source.seek(at)
                disk.seek(first * 512)
                disk.write(source.read(length))


def moments(requests: list) -> list[tuple[int, int]]:
    """In the middle of a group of writes between two flushes and just before its flush, losing either half.
    Of the many equal groups of the content, the first, the middle and the last one stand for all."""
    groups, begin = [], 0
    for i, request in enumerate(requests):
        if request[2]:
            if i > begin:
                groups.append((begin, i))
            begin = i + 1
    if len(groups) < 2:
        raise ValueError("the installation did not flush between its steps")
    longest = max(last - first for first, last in groups)
    equal = [group for group in groups if group[1] - group[0] == longest]
    kept = {equal[0], equal[len(equal) // 2], equal[-1], *(set(groups) - set(equal))}
    return sorted({(upto, odd) for first, last in kept for upto in ((first + last + 1) // 2, last)
                   for odd in (0, 1)})


# What depends on the driver of the target. The full virtio run has the other refusals.
NIGHTLY = ("occupied", "unused", "token-write", "token-flush", "medium-nvme", "4kn")


def tonight(cuts: list, night: int) -> list:
    """Every fifth power cut, another part each night: five nights in a row take them all.
    The two halves of one moment follow each other, so each night has both kinds."""
    return cuts[night % 5::5]


def check_account_inputs(path: Path, *, product: Path | None = None) -> None:
    """Bind the nightly scan inputs to the USB image used for account installation."""
    product = rpb.OUT if product is None else product
    disk, esp = rpb.disk, medium.esp_image
    with path.open("rb") as source:
        image = memoryview(esp.installation_image(product / "esp-installer"))
        start = esp.PART_START * disk.SECTOR
        source.seek(start)
        end = (esp.PART_END + 1) * disk.SECTOR
        # Hash install_plan::pieces in copy order, including all sector padding.
        digest = hashlib.sha256()
        for offset in range(start, end, 1024 * 1024):
            chunk = image[offset:min(offset + 1024 * 1024, end)]
            if source.read(len(chunk)) != chunk:
                raise ValueError("the account medium differs from the installer ESP")
            digest.update(chunk)
        # The FAT payload stops before the end of the aligned firmware partition.
        padding = medium.STORE_START - esp.PART_END - 1
        tail = install_disk._read(source, esp.PART_END + 1, padding)
        if any(tail):
            raise ValueError("the account medium has nonzero firmware padding")
        digest.update(tail)
        digest.update(install_disk._read(source, medium.STORE_START, disk.HEADER_SECTORS))
        release_version = None
        # Installer role 3 is defined by update-core::TARGET_INSTALLER.
        for region, name, role in (("recovery-0", "s2", 3), ("inbox", "i2", disk.TARGET_RELEASE),
                                   ("recovery-inbox", "a2", disk.TARGET_RECOVERY)):
            manifest, payload = disk.REGIONS[region]
            header = (product / f"{name}.bin").read_bytes()
            info = disk.parse_manifest(header, role)
            padded = install_disk._read(source, medium.STORE_START + manifest, disk.MANIFEST_SECTORS)
            if not info or padded != header.ljust(len(padded), b"\0"):
                raise ValueError(f"the account medium differs from {name}.bin")
            if region == "inbox":
                release_version = info["version"]
            data = (product / f"{name}.elf").read_bytes()
            actual = install_disk._read(source, medium.STORE_START + payload, disk.IMAGE_CAPACITY_SECTORS)
            if (len(data) != info["image_length"] or hashlib.sha256(data).hexdigest() != info["image_sha256"]
                    or actual != data.ljust(len(actual), b"\0")):
                raise ValueError(f"the account medium differs from {name}.elf")
            if region in ("inbox", "recovery-inbox"):
                digest.update(padded)
                digest.update(memoryview(actual)[:-(-len(data) // 4096) * 4096])
        digest.update(install_disk._read(source, medium.STORE_START + disk.HEADER_COPY, disk.HEADER_SECTORS))
        # Role 4 signs the digest as a 32-byte image. Signature verification stays in the loader.
        proof = (product / "copy-account.bin").read_bytes()
        copy = disk.parse_manifest(proof, 4)
        actual = install_disk._read(source, medium.STORE_START + disk.SLOT_A_MANIFEST, disk.MANIFEST_SECTORS)
        if (not copy or actual != proof.ljust(len(actual), b"\0") or copy["version"] != release_version
                or copy["image_length"] != digest.digest_size
                or copy["image_sha256"] != hashlib.sha256(digest.digest()).hexdigest()):
            raise ValueError("the account copy does not match copy-account.bin")


def check_firmware(source_path: Path, disk: Path, firmware: tuple[int, int]) -> None:
    """Compare the entire firmware partition, including its padding, before first boot."""
    first, count = firmware
    with source_path.open("rb") as source, disk.open("rb") as target:
        source.seek(install_disk.esp.PART_START * 512)
        target.seek(first * 512)
        for offset in range(0, count, 2048):
            size = min(2048, count - offset) * 512
            block = source.read(size)
            if len(block) != size or target.read(size) != block:
                raise ValueError("the installed firmware differs from the installation medium")


def check_start_settings(serial: bytes) -> dict:
    """Check a completed account boot, not the live desktop/settle predicate."""
    served = 0
    unavailable_at = None
    confirmed = None
    for line in serial.splitlines(keepends=True):
        if not line.startswith((b"WINDOW:SETTINGS:SHOWN", b"WINDOW:SETTINGS:SERVED")):
            continue
        match = re.fullmatch(rb"WINDOW:SETTINGS:(SHOWN|SERVED):([0-9]{20})\r?\n", line)
        if not match or (word := int(match[2])) >= 1 << 64:
            raise ValueError("malformed settings report")
        if match[1] == b"SERVED":
            if word < served:
                raise ValueError("settings service count regressed")
            served = word
            continue
        # An early unavailable GET is legal. Its own service count cannot
        # substantiate a later confirmation without another reply.
        if word in (0, net.UNAVAILABLE):
            if word == net.UNAVAILABLE:
                unavailable_at = served
            confirmed = None
            continue
        flags = word & ~(net.SHOWN - 1)
        value = (word & (net.SHOWN - 1)).to_bytes(8, "little")
        if flags not in (net.SHOWN, net.SHOWN | net.DEFAULTED) or run_settings.decode_settings(value) is None:
            raise ValueError("invalid settings confirmation")
        confirmed = flags if served > (unavailable_at or 0) else None
    if confirmed is None:
        raise ValueError("no final service-confirmed settings on the installed desktop")
    return {"saw_unavailable": unavailable_at is not None,
            "final": "defaulted" if confirmed & net.DEFAULTED else "committed"}


def first_starts(one: Bench, layout: dict, *, prefix: str = "", account: bool = False,
                 report: dict | None = None) -> str:
    """Two starts alone: exact recovery installation, a second copy of the release, token erasure, then no change."""
    if not layout["token"]:
        raise ValueError("the installed disk has no token")
    token = layout["store"][0] + install_disk.INBOX_MANIFEST
    disk = rpb.disk
    base = layout["store"][0]
    count = disk.MANIFEST_SECTORS + disk.IMAGE_CAPACITY_SECTORS
    recovery = base + disk.RECOVERY_0_MANIFEST
    copy = base + disk.SLOT_B_MANIFEST
    with one.target.open("rb") as file:
        expected = install_disk._read(file, base + disk.RECOVERY_INBOX_MANIFEST, count)
        release = disk.parse_manifest(install_disk._read(file, base + disk.SLOT_A_MANIFEST,
                                                       disk.MANIFEST_SECTORS)[:disk.MANIFEST_LEN])
        previous = install_disk._read(file, recovery, count)
    manifest = disk.parse_manifest(expected[:disk.MANIFEST_LEN], disk.TARGET_RECOVERY)
    if not manifest or not release or manifest["version"] < release["version"]:
        raise ValueError("missing or outdated installed recovery inbox")
    image = disk.MANIFEST_SECTORS * disk.SECTOR
    end = image + manifest["image_length"]
    if (end > len(expected) or any(expected[disk.MANIFEST_LEN:image]) or any(expected[end:])
            or hashlib.sha256(memoryview(expected)[image:end]).hexdigest() != manifest["image_sha256"]):
        raise ValueError("invalid installed recovery image or padding")
    if account and manifest["image_sha256"] != release["image_sha256"]:
        raise ValueError("the account recovery kernel differs from the installed release")
    if any(previous) and previous != expected:
        raise ValueError("the initial recovery slot differs from the inbox")

    def checked():
        with one.target.open("rb") as disk:
            sector = install_disk._read(disk, token)
        return sector != bytes(install_disk.SECTOR), layouts.outside(
            one.target, *sorted([(copy, count), (token, 1), (recovery, count), layout["data"]]))

    # A failed flush can leave the preceding zero write visible on retry.
    erase, wanted = checked()
    names = (prefix + "disk", prefix + "disk-again")
    for name in names:
        one.start(name, partial(started, erase=erase, target=one.transport), with_medium=False)
        erase = False
        with one.target.open("rb") as file:
            installed = install_disk._read(file, recovery, count)
            copies = [install_disk._read(file, base + slot, count)
                      for slot in (disk.SLOT_A_MANIFEST, disk.SLOT_B_MANIFEST)]
        if copies[0] != copies[1]:
            raise ValueError(f"{name}: the second copy of the release differs from the first")
        if installed != expected or checked() != (False, wanted):
            raise ValueError(f"{name}: recovery differs, the token remains or other bytes outside the data partition changed")
    if account:
        # The nightly account receipt is retained without the raw sign-in logs.
        settings = {}
        if report is not None:
            report["start_settings"] = settings
        for name in names:
            try:
                transcript = (one.directory / f"start-{name}-serial.txt").read_bytes()
                settings[name] = check_start_settings(transcript)
            except OSError as error:
                raise ValueError(f"{name}: cannot read settings evidence") from error
            except ValueError as error:
                raise ValueError(f"{name}: {error}") from error
    return release["image_sha256"]


def prepare_token_fault(one: Bench, layout: dict) -> list[tuple[int, bytes]]:
    """Provision recovery, re-arm the TEST token and quarantine one magic byte of the recovery
    and of its copy in the inbox, from which the loader would restore it."""
    token = layout["store"][0] + install_disk.INBOX_MANIFEST
    with one.target.open("rb") as file:
        original = install_disk._read(file, token)
    if not any(original):
        raise ValueError("the token-fault fixture has no token")
    first_starts(one, layout, prefix="token-ready-")
    # Recovery writes must finish before an all-flush fault targets kernel erasure.
    with one.target.open("r+b") as file:
        if any(install_disk._read(file, token)):
            raise ValueError("the token-fault prerequisite did not erase the token")
        disk, base = rpb.disk, layout["store"][0]
        if any(install_disk._read(file, base + disk.RECOVERY_1_MANIFEST, disk.MANIFEST_SECTORS)):
            raise ValueError("the token-fault fixture has another recovery manifest")
        backups = [(at * install_disk.SECTOR, install_disk._read(file, at))
                   for at in (base + disk.RECOVERY_0_MANIFEST, base + disk.RECOVERY_INBOX_MANIFEST)]
        file.seek(token * install_disk.SECTOR)
        file.write(original)
        for offset, backup in backups:
            file.seek(offset)
            file.write(bytes([backup[0] ^ 1]))
    return backups


def sign_in(machine: layouts.Machine, number: int) -> None:
    """Only on a new disposable VM. No captures during enrolment, key logs or TEST orders."""
    import run_window_sign_in as auth
    from run_session_stop import desktop_open

    def desktop_visible():
        # Second start only, after enrolment. Discard the frame before the next key.
        path = machine.serial.parent / "login.ppm"
        try:
            machine.control.command("screendump", {"filename": path.name})
            return desktop_open(path.read_bytes())
        finally:
            path.unlink(missing_ok=True)

    def enter(seconds=1):
        machine.keys("ret")
        machine.pause(seconds)

    def type_text(text):
        for char in text:
            machine.keys("spc" if char == " " else char.lower())

    enter(6)  # Wait for the list of accounts on the lock screen.
    if number == 1:
        enter()
        enter()
        # No place yet: past the field and the button of the keyboard.
        machine.keys("tab")
        machine.keys("tab")
        enter()
        # Without a place the focus starts on the second row: the first, the time, cannot be corrected.
        for _ in range(4):
            machine.keys("shift", "tab")
        enter()
        # An English keyboard: its letter, Enter to choose it and Enter to go on; then past the field to try it.
        machine.keys("e")
        enter()
        enter()
        enter()
        type_text("test person")
        enter()
        type_text(auth.SECRET)
        machine.keys("tab")
        type_text(auth.SECRET)
        enter()
        enter()
        enter(5)
        # Reuse the sign-in trial's in-memory copy of the synthetic recovery text.
        person = auth.First(machine.serial.parent, machine.deadline)
        person.pid = machine.process.pid
        while (copy := person.key()) is None:
            machine.pause(2)
        enter()
        type_text(copy.replace("-", ""))
        del copy
        enter(9)
    else:
        enter(2)
        type_text(auth.WRONG)
        machine.keys("ret")
        # Sample throughout the same rejection window, including its endpoint.
        until = time.monotonic() + 10
        while True:
            remaining = until - time.monotonic()
            if desktop_visible():
                raise ValueError("the desktop opened after a wrong password")
            if remaining <= 0:
                break
            machine.pause(min(1, remaining))
    type_text(auth.SECRET)
    enter(10)
    if number == 2 and not desktop_visible():
        raise ValueError("the desktop did not open after sign-in")


def account_workspace(picture: bytes, *, welcome: bool) -> bool:
    """1280x720 account fixture, English setup and English or Dutch return."""
    from run_graphics import ppm
    from run_session_stop import desktop_open

    width, height, pixels = ppm(picture)
    if (width, height) != (1280, 720) or not desktop_open(picture):
        return False

    def row(x, y, length):
        start = (y * width + x) * 3
        return pixels[start:start + length * 3]

    # A focus outline is not a selection. Check inside all three buttons
    # (Now, Files, Empty), then require both actions, absent on manual Empty.
    accent = bytes((173, 205, 246))
    # Menu and Settings are centred below the mode row. Now uses the full width.
    # Card edges, selection row and (start, width) of the only selection bar.
    expected = [(337, 396, 161, ((1190, 52),))] if welcome else [
        (184, 347, 161, ((1018, 52),)), (200, 439, 177, ((979, 58), (931, 52)))]
    if welcome and not all(row(296, y, 688) == accent * 688 for y in (261, 420)):
        return False
    left, right, span = (308, 660, 312) if welcome else (38, 662, 580)
    for top, bottom, stripe, bars in expected:
        if not all(row(x, y, span) == accent * span for x in (left, right) for y in (top, bottom)):
            continue
        lines = [row(900, y, 356) for y in range(stripe, stripe + 3)]
        return any(all(line.count(accent * 40) == 1 and line.startswith(accent * length, (x - 900) * 3)
                       for line in lines) for x, length in bars)
    return False


def wait_account_frame(machine: layouts.Machine, check: Callable[[bytes], bool]) -> None:
    path = machine.serial.parent / "workspace-check.ppm"

    def ready():
        try:
            machine.control.command("screendump", {"filename": path.name})
            return check(path.read_bytes())
        finally:
            path.unlink(missing_ok=True)

    machine.until(ready)


def open_account_files(machine: layouts.Machine, *, welcome: bool) -> None:
    """Only on the first successful sign-in of this boot, never on unlock."""
    wait_account_frame(machine, lambda picture: account_workspace(picture, welcome=welcome))
    machine.keys("meta_l", "e")


def cold_edits(one: Bench, layout: dict, *, account: bool = False) -> list[dict]:
    """Keep the installed drive, firmware and TPM through two separate QEMU processes."""
    before = layouts.volume_baseline(one.target, layout["data"])
    state, saves = None, []
    devices = ["-drive", "if=none,id=target,format=raw,cache=writeback,file=target.img",
               *target_device(one.transport, False), *tpm_args(one.tpm / one.control, one.directory)]
    for number, text in enumerate((b"baryon", b"baryonx"), 1):
        with run_tpm.backend({}, one.tpm, base_env=one.env), layouts.started(
                one.directory, number, (), one.qemu, one.timeout, devices=devices, memory=medium.MEMORY, base_env=one.env,
                computer=one.computer) as machine:
            machine.until(lambda: layouts.cold.product_ready(machine.kernel(), viewer=True))
            machine.pause(5)
            if account:
                sign_in(machine, number)
                open_account_files(machine, welcome=number == 1)
            acks, status = machine.save_and_shutdown(number)
            raw = machine.lines()
            if not disk_ready(raw, False, target=one.transport):
                raise ValueError("the installed disk was not confirmed after restart")
            if status != "shutdown" or b"WINDOW:CASE:PASS" not in raw or b"POWER:S5:WRITE" not in raw or b":FAIL" in raw:
                raise ValueError("the installed desktop did not shut down cleanly")
            if acks != [dict(count=1, object=0, length=len(text))]:
                raise ValueError("unexpected save acknowledgement from the installed desktop")
            layouts.quit_now(machine)
        state = layouts.stored(one.target, layout["data"], before, state, text)
        saves.append(dict(acks=acks, status=status))
        if account:
            failures = tpm_seed.snapshot(*run_tpm.swtpm(one.env), one.tpm)["lockout_counter"]
            if failures != number - 1:
                raise ValueError("the virtual TPM did not count exactly the expected password failures")
            saves[-1]["failed_attempts"] = failures
    if account:
        # tools/run_installed_day.py continues from this disk, document and disposable TPM.
        save_json(one.directory / "document.json", state)
        shutil.copytree(one.tpm / "state", one.directory / "tpm-state")
    return saves


def final_writes(machine: layouts.Machine, drives) -> list[str]:
    """Freeze the guest before sampling. The final hash cannot detect an identical rewrite."""
    machine.control.command("stop")
    if machine.control.command("query-status")["status"] != "paused":
        raise ValueError("the guest is not paused for the final write check")
    writes = layouts.written(machine, drives)
    layouts.quit_now(machine)
    return writes


def no_random(name: str, bench) -> dict:
    """One of the two sources of a computer fails: no token, and nothing changed on the disk, in the firmware or in the TPM."""
    one = bench(f"no-random-{name}")
    one.empty()
    before, processor = medium.digest(one.target), name == "processor"
    fault = None if processor else run_tpm.BadRandom(name)
    if fault:
        Held(one.tpm, fault).start()
        one.control = "held.sock"
    else:
        one.processor = net.COMPUTER.replace("+rdseed", "-rdseed")
    result = one.start(name, no_token(2), person=Reader, bus="usb")
    raw = (one.directory / f"start-{name}-serial.txt").read_bytes()
    source = b"PROCESSOR" if processor else b"TPM"
    if len(re.findall(rb"^BOOT:RNG_%s:FAILED\r?$" % source, raw, re.M)) != 1:
        raise ValueError(f"{name}: the loader did not name the source that failed")
    if fault and not fault.spoiled:
        raise ValueError(f"{name}: the TPM was never asked")
    if medium.digest(one.target) != before:
        raise ValueError(f"{name}: the disk was written")
    if any(medium.records(one.directory)) or medium.probes(one.tpm, one.env):
        raise ValueError(f"{name}: the refusal changed the firmware or the TPM")
    return result


def recovery_slot(serial: bytes, *, version: int) -> int:
    """The first installation has one matching recovery image, and both copies of the release are damaged."""
    if serial.splitlines().count(signed.SIGNED.rstrip()) != 1:
        raise ValueError("expected one signed recovery handover")
    for slot, empty in enumerate((rpb.EMPTY_R1, rpb.EMPTY_R0)):
        expected = [rpb.LOST_A, rpb.LOST_B, empty, f"BOOT:FLOOR:{version}", "BOOT:MODE:KNOWN_GOOD",
                    "BOOT:FAIL:NO_VALID_SLOT", f"BOOT:MODE:RECOVERY:SLOT:{slot}:VERSION:{version}"]
        if signed.split(serial)[0] == expected:
            passed, error = signed.verdict(serial, expected, tpm="swtpm-crb")
            if not passed:
                raise ValueError(error)
            return slot
    raise ValueError("the installed recovery image did not replace the damaged release")


@contextmanager
def unchanged_registration(directory: Path, state: Path, env: dict):
    """Compare Baryon OS variable histories and observable persistent TPM state, not volatile PCRs."""
    firmware = medium.records(directory)
    swtpm = run_tpm.swtpm(env)
    facts = tpm_seed.snapshot(*swtpm, state)
    yield
    if medium.records(directory) != firmware:
        raise ValueError("recovery changed firmware registration records")
    if tpm_seed.snapshot(*swtpm, state) != facts:
        raise ValueError("recovery changed persistent TPM state")


def clone_disk(source: Path, target: Path) -> None:
    """Preserve zero ranges on a fresh sparse disk, including the final hole."""
    expected = install_disk.digest(source)
    zero = bytes(1024 * 1024)
    with source.open("rb") as original, target.open("xb") as clone:
        while block := original.read(len(zero)):
            if block == zero:
                clone.seek(len(block), 1)
            else:
                clone.write(block)
        clone.truncate()
    if install_disk.digest(target) != expected:
        raise ValueError("the recovery clone differs from the installed disk")


def recovery_boot(one: Bench, layout: dict, *, damage_slot: int | None = None) -> bytes:
    """Fault a disposable clone, retaining the installed firmware and TPM identity."""
    directory = one.directory / ("recovery" if damage_slot is None else "recovery-stop")
    directory.mkdir()
    for name in ("OVMF_CODE.fd", "OVMF_VARS.fd", "bios-256k.bin", "VGA.rom"):
        shutil.copyfile(one.directory / name, directory / name)
    disk = directory / "target.img"
    clone_disk(one.target, disk)
    store = layout["store"][0]
    for slot in "AB":
        medium.change_byte(disk, store + rpb.disk.REGIONS[slot][1] + 1)
    if damage_slot is not None:
        for region in (f"recovery-{damage_slot}", "recovery-inbox"):
            medium.change_byte(disk, store + rpb.disk.REGIONS[region][1] + 1)
    before = install_disk.digest(disk)
    state = run_tpm.fresh_state()
    shutil.copytree(one.tpm / "state", state / "state", dirs_exist_ok=True)
    devices = ["-drive", "if=none,id=target,format=raw,cache=writeback,file=target.img",
               *target_device(one.transport, False), *tpm_args(state / one.control, directory)]
    with unchanged_registration(directory, state, one.env), \
            run_tpm.backend({}, state, base_env=one.env), layouts.started(
            directory, 0, (), one.qemu, one.timeout, devices=devices, memory=medium.MEMORY, base_env=one.env,
            computer=one.computer) as machine:
        machine.until(lambda: b"BOOT:RECOVERY:REQUIRED" in machine.lines()
                      or (signed.SIGNED in machine.lines() and layouts.cold.product_ready(machine.kernel(), viewer=True)))
        machine.pause(3)
        writes = final_writes(machine, [("target",)])
        raw = machine.lines()
    if writes or install_disk.digest(disk) != before:
        raise ValueError("recovery wrote to the installed disk")
    return raw


def check_recovery(one: Bench, layout: dict, *, version: int) -> int:
    return recovery_slot(recovery_boot(one, layout), version=version)


def require_recovery_stop(serial: bytes, slot: int, *, version: int) -> None:
    """Without a good recovery image, also in the inbox, a registered computer stops and writes nothing."""
    expected = [rpb.LOST_A, rpb.LOST_B]
    for index, empty in enumerate((rpb.EMPTY_R0, rpb.EMPTY_R1)):
        expected.append(f"BOOT:RECOVERY:{index}:REJECTED:DIGEST" if index == slot else empty)
    expected += ["BOOT:RECOVERY:NOT_RESTORED:DIGEST", f"BOOT:FLOOR:{version}", "BOOT:MODE:KNOWN_GOOD", "BOOT:FAIL:NO_VALID_SLOT", rpb.REQUIRED]
    markers = [line for line in serial.decode("ascii", "replace").splitlines() if line.startswith(rpb.PREFIXES)]
    if (slot not in (0, 1) or markers != expected
            or not serial.endswith((rpb.REQUIRED + "\n").encode())
            or b"BOOT:SIGNED:" in serial or b"WINDOW:" in serial):
        raise ValueError("expected recovery required without handover after every copy failed")


def run(directory: Path, report: dict, env: dict, qemu: str, roms: tuple, timeout: int,
        target: str = "virtio", *, account: bool = False, size: int = SIZE, night: int | None = None,
        computer: bool = False) -> None:
    def bench(name: str) -> Bench:
        return Bench(directory / name, env, qemu, roms, timeout, target, computer)
    # The release from the inbox of the medium, in the first slot.
    store = bytearray((rpb.OUT / "store.img").read_bytes())
    rpb.place(store, "A", "i2")
    rpb.place(store, "recovery-inbox", "a2" if account else "r2")
    store = bytes(store)

    if account:
        check_account_inputs(medium.OUT / "medium.img")
    first = bench("empty")
    first.empty(size)
    report["install"] = first.start("install", installed, log=True, bus="usb" if account else "virtio")
    if first.target.stat().st_size != size:
        raise ValueError("unexpected installed disk capacity")
    if target != "virtio":
        check_empty_scan(first.directory, size)
    report["disk"] = install_disk.check(first.target, store)
    if account:
        check_firmware(medium.OUT / "medium.img", first.target, report["disk"]["firmware"])
    report["release_sha256"] = first_starts(first, report["disk"], account=account, report=report)
    log = first.directory / "target.log"
    requests = entries(log)
    # The look at both ends and the full look before the first write, except for the last piece.
    if target != "virtio" and report["install"]["long_reads"] < size // (128 * 1024):
        raise ValueError(f"the empty disk was read in small pieces: {report['install']['long_reads']}")
    report["requests"] = dict(writes=sum(not request[2] for request in requests),
                              flushes=sum(request[2] for request in requests))

    def unchanged(name: str, check, one: Bench, **more) -> dict:
        held = medium.digest(one.target)
        result = one.start(name, check, **more)
        if medium.digest(one.target) != held:
            raise ValueError(f"{name}: the disk was written")
        return result

    if account:
        report["medium"] = "usb"
        report["tpm_evidence"] = "TEST: disposable virtual TPM with password sessions"
    report["cold_edits"] = cold_edits(first, report["disk"], account=account)
    if account:
        slot = check_recovery(first, report["disk"], version=2)
        report["recovery_slot"] = slot
        require_recovery_stop(recovery_boot(first, report["disk"], damage_slot=slot), slot, version=2)
        report["recovery_required"] = True
        if computer:
            report["refusals"] = {name: no_random(name, bench) for name in ("processor", *run_tpm.BadRandom.KINDS)}
        return
    if target != "virtio":
        # The same computer refuses before scanning. A fresh one (occupied
        # below) must inspect the drive and refuse it on its own merits.
        report["registered"] = unchanged("registered", no_token(4), first, person=Reader)
        check_code_page(first.directory, "registered")

    def small() -> dict:
        one = bench("small")
        one.empty(64 * 1024 * 1024)
        return unchanged("small", refused(one.target.stat().st_size), one)

    def undecided() -> dict:
        one = bench("undecided")
        one.empty()
        return dict(unchanged("undecided", refused(), one, person=Undecided), kept=remains(one))

    def leaves(name: str, person) -> dict:
        one = bench(name)
        one.empty()
        return dict(unchanged(name, left, one, person=person), kept=remains(one))

    def remains(one: Bench) -> dict:
        return dict(variables=settled((one.directory / "OVMF_VARS.fd").read_bytes()),
                    tpm=tpm_seed.snapshot(*run_tpm.swtpm(one.env), one.tpm))

    def early(name: str, reason: int, **devices) -> dict:
        one = bench(name)
        one.empty()
        result = unchanged(name, no_token(reason), one, person=Reader, log=name in medium.CHANGES, **devices)
        # blklogwrites leaves a zero-byte file until the first request.
        if name in medium.CHANGES and (one.directory / "target.log").stat().st_size:
            raise ValueError("the refused installation submitted a disk request")
        check_code_page(one.directory, name)
        return result

    def occupied() -> dict:
        one = bench("occupied")
        shutil.copyfile(first.target, one.target)
        return unchanged("occupied", refused(), one)

    def unused() -> dict:
        one = bench("unused")
        one.empty(SIZE + 44 * 1024 * 1024 + 4096)  # A size that nothing in the kernel names.
        one.start("install", installed)
        # The medium starts again, so the token on this disk no longer counts.
        result = one.start("never-started", installed)
        first_starts(one, install_disk.check(one.target, store))
        return result

    def left_over() -> dict:
        """The medium starts again and the power goes while its trial indices are in the TPM. The disk is complete."""
        one = bench("left-over")
        one.empty()
        one.start("install", installed)
        layout, held = install_disk.check(one.target, store), medium.digest(one.target)
        medium.write_medium(one.directory / "medium.img", "", "cut-probe")
        one.start("cut", None, ends=37)
        if medium.digest(one.target) != held or medium.probes(one.tpm, one.env) != [0, 1, 2, 3, 4]:
            raise ValueError("left-over: the cut left something else")
        first_starts(one, layout)
        if medium.probes(one.tpm, one.env):
            raise ValueError("left-over: a trial index is still in the TPM")
        return dict(cleared=True)

    def no_answer() -> dict:
        """The TPM does not answer during the registration. The next start finishes it."""
        one = bench("no-answer")
        one.empty()
        one.start("install", installed)
        layout = install_disk.check(one.target, store)
        held = Held(one.tpm)
        held.start()
        one.timeout, one.control = NO_ANSWER_S, "held.sock"
        result = unchanged("no-answer", gave_up, one, with_medium=False, person=partial(NoAnswer, held))
        one.timeout, one.control = timeout, "ctrl.sock"
        first_starts(one, layout)
        return result

    def broken(kind: str) -> dict:
        """The disk refuses to erase the token: no process starts, and a later start erases it."""
        one = bench(f"token-{kind}")
        one.empty()
        one.start("install", installed)
        layout = install_disk.check(one.target, store)
        backups = prepare_token_fault(one, layout)
        held, sector = medium.digest(one.target), layout["store"][0] + install_disk.INBOX_MANIFEST
        outside = layouts.outside(one.target, (sector, 1))
        fault = f"iotype={kind}" + (f",inject-error.0.sector={sector}" if kind == "write" else "")
        result = one.start("broken", kept(kind), with_medium=False, person=Text, fault=fault)
        if kind == "write" and medium.digest(one.target) != held:
            raise ValueError("the disk was written")
        if layouts.outside(one.target, (sector, 1)) != outside:
            raise ValueError("the token fault changed other disk bytes")
        raw = (one.directory / "start-broken-serial.txt").read_bytes()
        if b"BOOT:MODE:RECOVERY:" in raw or any(line.startswith((b"BOOT:FAIL:", b"M1:FAIL:")) for line in raw.splitlines()):
            raise ValueError("the kernel token fault entered recovery or another failure")
        if kind == "write" and (raw.count(b"INSTALL_TOKEN:FAIL:WRITE"), raw.count(b"SESSION:RESTART\r\n")
                               + raw.count(b"SESSION:RESTART\n"), raw.count(STOPPED)) != (5, 4, 1):
            raise ValueError("unexpected token write restart limit")
        result["recovery_quarantine"] = dict(outside_sha256=outside, sectors=[
            dict(byte_offset=offset, original_sector=backup.hex(), sector_sha256=hashlib.sha256(backup).hexdigest())
            for offset, backup in backups])
        with one.target.open("r+b") as file:
            for offset, backup in backups:
                file.seek(offset)
                file.write(backup[:1])
        first_starts(one, layout)
        return result

    def other_bus(bus: str) -> dict:
        """The firmware reads the medium, so the kernel needs no driver for it."""
        one = bench(f"medium-{bus}")
        one.empty()
        if bus == "nvme" and target != "virtio":
            # The target driver requires a single NVMe controller. Never guess which
            # one is the target when the installation medium adds a second one.
            shutil.copyfile(medium.OUT / "medium.img", one.directory / "medium.img")
            unchanged("ambiguous", None, one, bus=bus, reason=True)
            lines = (one.directory / "start-ambiguous-serial.txt").read_bytes().splitlines()
            if lines.count(b"M1:FAIL:NVME_ROUTE") != 1 or any(
                    line.startswith((b"NVME:", b"INSTALLER:WRITE_RIGHT", b"DISK:CAPTURED")) for line in lines):
                raise ValueError("two NVMe controllers were not refused before selection")
            return dict(refused="NVME_ROUTE", reason_on_screen=True)
        result = one.start("install", installed, bus=bus, log=True)
        layout = install_disk.check(one.target, store)
        first_starts(one, layout)
        if bus == "usb":
            result["cold_edits"] = cold_edits(one, layout)
        return result

    def content() -> dict:
        one = bench("content")
        one.empty()
        with one.target.open("r+b") as file:
            file.seek(SIZE // 2 + 12345 * 512)
            file.write(b"a file of somebody")
        return unchanged("content", stopped, one)

    def power(upto: int, odd: int) -> dict:
        one = bench(f"cut-{upto}-{odd}")
        cut(log, requests, upto, one.target, odd)
        result = one.start("again", either)
        first_starts(one, install_disk.check(one.target, store))
        result["again"] = result.pop("lines") != START
        one.target.unlink()
        return dict(result, after=upto, odd=odd)

    taken = moments(requests)
    if night is not None:
        report["night"], report["all_cuts"] = night, len(taken)
        taken = tonight(taken, night)
    with ThreadPoolExecutor(3) as pool:
        cases = {"occupied": occupied, "unused": unused, "left-over": left_over, "no-answer": no_answer,
                 "token-write": partial(broken, "write"), "token-flush": partial(broken, "flush"), "small": small,
                 "undecided": undecided,
                 "leaves-plan": partial(leaves, "leaves-plan", LeavesPlan),
                 "leaves-chosen": partial(leaves, "leaves-chosen", LeavesChosen),
                 "decline": partial(leaves, "decline", Decline),
                 "medium-usb": partial(other_bus, "usb"), "medium-nvme": partial(other_bus, "nvme"),
                 "content": content, "no-token": partial(early, "no-token", 2, random=False),
                 "changed-firmware": partial(early, "changed-firmware", 6, bus="usb"),
                 "no-tpm": partial(early, "no-tpm", 1, tpm=False)}
        if target != "virtio":
            cases["4kn"] = partial(early, "4kn", 128, four_kn=True, bus="usb")
        if night is not None:
            cases = {name: cases[name] for name in NIGHTLY}
        jobs = {name: pool.submit(case) for name, case in cases.items()}
        cuts = [pool.submit(power, *moment) for moment in taken]
        report.update({name: job.result() for name, job in jobs.items()})
        if night is None:
            for name in ("leaves-plan", "leaves-chosen", "decline"):
                if report[name]["kept"] != report["undecided"]["kept"]:
                    raise ValueError(f"{name}: leaving changed the firmware variables or the TPM")
            # Undecided stands on Install. The other left from that very page.
            stood = [medium.digest(directory / name / f"start-{name}-{frame}.ppm") for name, frame in
                     (("undecided", "end"), ("leaves-chosen", f"before-{len(KEYS) - 1}"))]
            if stood[0] != stood[1]:
                raise ValueError("leaves-chosen: Install was not on the screen")
        report["cuts"] = [job.result() for job in cuts]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--timeout", type=int, default=300)
    parser.add_argument("--build", action="store_true")
    parser.add_argument("--account", action="store_true", help="Run the separate installed sign-in journey.")
    parser.add_argument("--target", choices=("virtio", "nvme", "nvme-bridge"), default="virtio",
                        help="Select the QEMU disk for this run. All targets use the same desktop image.")
    parser.add_argument("--disk-32-gib", action="store_true", help="Use a 32 GiB virtio account target.")
    parser.add_argument("--night", type=int, help="Run the NVMe refusals and one fifth of the power cuts, chosen by this number.")
    parser.add_argument("--computer", action="store_true", help="Run the account journey without a random device.")
    args = parser.parse_args()
    if args.computer and (not args.account or args.disk_32_gib):
        parser.error("--computer requires --account, without --disk-32-gib")
    if args.night is not None and (args.account or args.target == "virtio" or args.night < 0):
        parser.error("--night requires an NVMe target, no --account and a number from 0")
    if args.disk_32_gib and (not args.account or args.target != "virtio" or not 0 < args.timeout <= 300):
        parser.error("--disk-32-gib requires --account, virtio and a positive timeout of at most 300 seconds")
    size = SYSTEM_DISK_BYTES if args.disk_32_gib else SIZE
    frozen, env = source_hash(), environment()
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if not qemu:
        raise RuntimeError("qemu-system-x86_64 not found")
    if args.build:
        medium.FEATURE = FEATURE
        medium.prepare(env, qemu, account=args.account)
        return 0
    medium.require_build(frozen, FEATURE, account=args.account)
    directory = (medium.OUT / f"service-{uuid.uuid4().hex[:8]}").resolve()
    directory.mkdir()
    report = dict(schema_version=1, source_sha256=frozen, target=args.target, target_bytes=size, kernel_feature=FEATURE,
                  release_feature=medium.RELEASE_FEATURE if args.account else FEATURE, passed=False)
    try:
        run(directory, report, env, qemu, (args.bios_rom, args.vga_rom), args.timeout, args.target,
            account=args.account, size=size, night=args.night, computer=args.computer)
        report["passed"] = source_hash() == frozen
    except Exception as error:
        report["error"] = report_error(error)
    output = "account.json" if args.account else "service.json"
    if args.disk_32_gib or args.computer:
        output = "account-32-gib.json" if args.disk_32_gib else "account-computer.json"
    save_json(medium.OUT / output, report)
    label = "installer account (TEST virtual TPM)" if args.account else "installer service"
    print(f"{label}: passed={report['passed']} {report.get('error', '')} {directory.name}", flush=True)
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    sys.exit(main())
