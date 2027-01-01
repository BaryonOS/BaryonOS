#!/usr/bin/env python3
"""The product desktop started from a signed slot (ADR-B03-RECOVERY-SLOTS-20261222).

`signed-desktop-test` puts the product boot decision in front of the
`native-window-session-net` image: no unsigned kernel is on the EFI partition,
and the desktop comes from release slot A or, when that slot is damaged, from a
recovery slot. The verdict on the running desktop is that of
`run_window_session_net.py --case no-nic`. The TEST recovery image is the same
desktop under the recovery role, not a restricted recovery environment.

The `usb` case is the release slot on a machine with an IOMMU and a USB keyboard, and
without a PS/2 controller: a key on that keyboard must reach the desktop. The other
cases have no IOMMU, so USB stays off there.

The `trial` chain starts the desktop as an update on an enrolled swtpm
(ADR-B03-KERNEL-TRIAL-CONFIRM-20261222): the kernel closes an attempt that is not
healthy and resets, confirms the healthy one, and the loader finalizes it.

The `failure` and `failure-alone` cases run a release whose session fails in
four ways (ADR-AUTOMATIC-RESET-20261222), with and without a recovery slot, on a
machine that really resets and has no debug-exit device; `failure-tpm` is
`failure` on an enrolled swtpm, whose update records must not change. In
`failure-alone` the machine has no usable ICH9 timer and the kernel uses the
watchdog of an ACPI table, which the product in `release` only reports. The
`display` case ends the display service four times: three restarts of the service,
then one of the machine. TEST keys and disposable images only; no network device."""
from __future__ import annotations
import argparse
import hashlib
import re
import shutil
import struct
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from common import BUILD, TARGET, environment, firmware, save_json, source_hash
from evidence_paths import build_reference, qemu_report_command, report_error
import incident_log
from run_graphics import ppm
from run import intel_iommu_args
import run_product_boot as rpb
import run_tpm
import run_window_session_net as net
import tpm_seed
import update_disk as disk
import volume_disk

FEATURE = "native-window-session-net"
FAILURE_FEATURE = "test-window-session-net-failure"
DISPLAY_FEATURE = "test-window-session-net-relink"  # F12 ends the compositor with ud2
VOLUME_DEVICE = ("virtio-blk-pci,drive=volume,id=volblk,addr=0x5,disable-legacy=on,num-queues=1,queue-size=8,"
                 "serial=NOS-SYSTEM-TEST")
SIGNED = b"BOOT:SIGNED:OK\n"
CASES = {
    "release": (None, [*rpb.CASES["absent"]["lines"]]),
    "recovery": ("flip_image", [rpb.LOST_A, rpb.EMPTY_B, rpb.EMPTY_R1, "BOOT:TPM:ABSENT", "BOOT:FAIL:NO_VALID_SLOT",
                                "BOOT:MODE:RECOVERY:SLOT:0:VERSION:2"]),
}


TRIAL_LINE = re.compile(rb"^UPDATE:TRIAL:(.*?)\r?$", re.MULTILINE)
# Per boot of the trial chain: the volume, the loader lines, the trial lines of the kernel, and whether the
# desktop keeps running. A volume that cannot be served makes the first attempt unhealthy.
TRIAL = [
    ("corrupt", [*rpb.INSTALLED, *rpb.trial(2, 1)], [b"ATTEMPT:%020d" % 1, b"UNHEALTHY"], False),
    ("empty", [*rpb.trial(3, 2)], [b"ATTEMPT:%020d" % 2, b"CONFIRMED"], True),
    ("empty", [rpb.RETIRED, *rpb.final(3)], [], True),
]

SESSION_LINE = re.compile(rb"^SESSION:(.*)$", re.MULTILINE)
SKIPPED_A = "BOOT:SLOT:A:SKIPPED:RESTART_LIMIT"
SKIPPED_B = "BOOT:SLOT:B:SKIPPED:RESTART_LIMIT"
# A panic, an exception in the kernel, a reported failure, and a hang that only the watchdog ends.
FAILURES = [b"RESTARTS=0:TOTAL=0:PREVIOUS=NONE", b"RESTART",
            b"RESTARTS=1:TOTAL=1:PREVIOUS=FAILED:CODE=KERNEL_PANIC:SECONDS=15", b"RESTART",
            b"RESTARTS=2:TOTAL=2:PREVIOUS=FAILED:CODE=KERNEL_EXCEPTION:SECONDS=15", b"RESTART",
            b"RESTARTS=3:TOTAL=3:PREVIOUS=FAILED:CODE=TEST_FAILURE:SECONDS=15"]
# Per case: the loader lines of the fifth start, what its session reports, and whether the desktop then runs.
FAILURE_CASES = {
    "failure": ([rpb.EMPTY_B, SKIPPED_A, *CASES["recovery"][1][2:]],
                [b"RESTARTS=0:TOTAL=4:PREVIOUS=UNFINISHED:CODE=:SECONDS=15"], True),
    "failure-alone": ([rpb.EMPTY_B, SKIPPED_A, rpb.EMPTY_R0, rpb.EMPTY_R1, *CASES["release"][1][1:]],
                      [b"RESTARTS=4:TOTAL=4:PREVIOUS=UNFINISHED:CODE=:SECONDS=15", b"STOPPED:RESTART_LIMIT"], False),
    # The loader names every TPM class except the verified one, so exact lines without a class show a verified TPM.
    # The first start made a second copy of the release (issue #1845), so both slots reach the limit. The damaged
    # recovery image comes back from the inbox before that.
    "failure-tpm": ([SKIPPED_A, SKIPPED_B, "BOOT:RECOVERY:0:REJECTED:DIGEST", rpb.EMPTY_R1, rpb.RESTORED,
                     *rpb.FLOOR_1[:2], *CASES["recovery"][1][4:]],
                    [b"RESTARTS=0:TOTAL=4:PREVIOUS=UNFINISHED:CODE=:SECONDS=15"], True),
}

# A machine without a usable ICH9 timer: its ports answer nothing, and an ACPI table describes another watchdog, so
# a hang ends only when the kernel operates that one as the table says.
TABLE_CASE = "failure-alone"
# The whole screen after `stop_screen::stopped`. After a change of its text: look at screen.ppm first.
STOP_TEXT = "02c3c9881b9fa7c3cbcf51a2fc93b9cb7f965505d352407c46510f4052b80976"
TABLE_USED = [b"WATCHDOG:TABLE_FOUND", b"WATCHDOG:TABLE"]
# The same table with a port of something else: the PM1 registers of the chipset, and the first port that OVMF gives
# to a PCI function. The kernel refuses both and keeps the ICH9 timer.
REFUSED_PORTS = {"failure": 0x600, "failure-tpm": 0x6000}
# What the kernel says about the table at each start. The product may only report it.
TABLE_LINES = {TABLE_CASE: TABLE_USED, "release": TABLE_USED[:1],
               **dict.fromkeys(REFUSED_PORTS, [b"WATCHDOG:TABLE_REJECTED"])}


def table_lines(serial: bytes) -> list[bytes]:
    return [line for line in serial.replace(b"\r", b"").splitlines() if line.startswith(b"WATCHDOG:")]


def watchdog_table(stop: int = 0x441) -> bytes:
    """The body of a WDAT for the ISA watchdog of QEMU (ib700); QEMU adds the header and the checksum.

    A write to port 0x443 starts it with 30 s less twice the value; a write to 0x441 stops it. It has no separate
    count, so the time that the kernel asks for is written first, and "serve" then always sets 14 s. The session of
    15 s therefore ends by itself only when the service repeats. No register in memory: OVMF
    lists no page that the kernel accepts, so that path has host tests only."""
    port, byte, start = 1, 1, 0x443
    actions = [(1, 2, start, 8), (6, 3, start, 0), (9, 2, start, 8), (11, 2, stop, 0)]
    return (struct.pack("<IHBBBxxxIIIBxxxI", 32, 0xff, 0xff, 0xff, 0xff, 15000, 15, 1, 1, len(actions))
            + b"".join(struct.pack("<BBxxBBBBQII", action, instruction, port, 8, 0, byte, address, value, 0xf)
                       for action, instruction, address, value in actions))


TABLE_OPTION = "-acpitable", "sig=WDAT,rev=1,data=wdat.bin"


def table_machine(directory: Path) -> list[str]:
    (directory / "wdat.bin").write_bytes(watchdog_table())
    return ["-global", "ICH9-LPC.enable_tco=off", "-device", "ib700", *TABLE_OPTION]


# Three restarts of the display service, then one of the machine, which starts the same release.
DISPLAY_SESSIONS = re.compile(rb"RESTARTS=0:TOTAL=0:PREVIOUS=NONE\nRESTART\n"
                              rb"RESTARTS=1:TOTAL=1:PREVIOUS=FAILED:CODE=INIT_EXIT:SECONDS=[0-9]+")
DISPLAY_SHOWN = re.compile(rb"^WINDOW:SETTINGS:SHOWN:0*%d\r?$" % net.RELINK_SHOWN, re.M)
DISPLAY_FAULTS = 4


class DisplayFaults(net.RelinkFault):
    """Press F12 each time a new compositor has taken over and shows the settings."""

    def __call__(self, serial, process):
        sent = len(self.actions)
        parts = re.split(rb"^WINDOW:RESTART_GENERATION:", serial, flags=re.M)
        if sent == DISPLAY_FAULTS or len(parts) != sent + 1 or DISPLAY_SHOWN.search(parts[-1]) is None \
                or sent and re.search(rb"^WINDOW:RECOVERIES:0*%d\r?$" % sent, parts[-1], re.M) is None:
            return
        if self.qmp is None:
            self.qmp, self.directory = self.connect(self.run_dir, process, self.deadline)
        self.qmp.command("send-key", {"keys": [{"type": "qcode", "data": "f12"}], "hold-time": 1})
        self.actions.append(dict(key="f12", completed_s=round(time.monotonic() - self.started, 3)))


class UsbKey(net.RelinkFault):
    """Press Enter on the USB keyboard of the settled desktop: the lock page must give way to another page."""

    def screen(self) -> bytes:
        self.qmp.command("screendump", {"filename": "screen.ppm"})
        return ppm((self.run_dir / "screen.ppm").read_bytes())[2]

    def __call__(self, serial, process):
        if self.actions or b"\nUSB:READY" not in serial or DISPLAY_SHOWN.search(serial) is None:
            return
        self.qmp, self.directory = self.connect(self.run_dir, process, self.deadline)
        before, same = None, 0
        while same < 3:  # The desktop still draws: 10 s here, over 30 s on a hosted runner.
            if time.monotonic() > self.deadline:
                raise ValueError("the lock page keeps changing")
            time.sleep(1)
            shown = self.screen()
            before, same = shown, same + 1 if shown == before else 0
        self.qmp.command("send-key", {"keys": [{"type": "qcode", "data": "ret"}], "hold-time": 50})
        # A clock or a cursor changes far less than one twentieth of the screen.
        while sum(a != b for a, b in zip(before, self.screen())) < len(before) // 20:
            if time.monotonic() > self.deadline:
                raise ValueError("the USB key did not change the screen")
            time.sleep(0.25)
        self.actions.append(dict(key="ret", completed_s=round(time.monotonic() - self.started, 3)))


class StopText(net.RelinkFault):
    """The text of a machine that stays stopped, with the code of the failure."""

    def __call__(self, serial, process):
        if self.actions or b"SESSION:STOPPED:RESTART_LIMIT" not in serial:
            return
        self.qmp, self.directory = self.connect(self.run_dir, process, self.deadline)
        until, shown = min(self.deadline, time.monotonic() + 30), None
        while shown != STOP_TEXT:  # The kernel reports the stop before it draws.
            if time.monotonic() > until:
                raise ValueError(f"another picture on the screen: {shown}")
            time.sleep(1)
            self.qmp.command("screendump", {"filename": "screen.ppm"})
            shown = hashlib.sha256(ppm((self.run_dir / "screen.ppm").read_bytes())[2]).hexdigest()
        self.actions.append(dict(text=shown))


def split(serial: bytes) -> tuple[list[str], bytes]:
    """The loader's decision lines and the output of the system it started."""
    decision, found, rest = serial.partition(SIGNED)
    return ([line for line in decision.decode("ascii", "replace").splitlines() if line.startswith("BOOT:")],
            rest if found else b"")


def verdict(serial: bytes, lines: list[str], trial: tuple[bytes, ...] = (), tpm: str = "none",
            runs: bool = True) -> tuple[bool, str | None]:
    decision, desktop = split(serial)
    if decision != lines:
        return False, f"loader lines {decision}"
    if TRIAL_LINE.findall(desktop) != list(trial):
        return False, f"trial lines {TRIAL_LINE.findall(desktop)}"
    # The reset after an unhealthy trial must not count as a failed attempt in the TPM (issue 1675).
    if trial and not runs and b"TPMCRB:CLEAR" not in desktop.rpartition(b"UPDATE:TRIAL:")[2].splitlines():
        return False, "no orderly stop of the TPM before the reset"
    return net.evaluate_product("no-nic", desktop, feature=FEATURE, tpm_option=tpm) if runs else (True, None)


def display_verdict(serial: bytes) -> tuple[bool, str | None]:
    serial = serial.replace(b"\r", b"")
    starts = serial.split(SIGNED)
    reported = b"\n".join(SESSION_LINE.findall(serial))
    if len(starts) != 3 or not DISPLAY_SESSIONS.fullmatch(reported):
        return False, f"{len(starts) - 1} starts, session lines {reported}"
    faults = len(re.findall(rb"^WINDOW:FAULT_SLOT:0*%d$" % net.RELINK_SLOT, starts[1], re.M))
    if faults != DISPLAY_FAULTS or starts[1].count(b"WINDOW:RESTART_GENERATION:") != DISPLAY_FAULTS - 1:
        return False, f"{faults} faults of the display service"
    return net.evaluate_product("no-nic", starts[2], feature=DISPLAY_FEATURE, tpm_option="none")


def failure_verdict(name: str, serial: bytes, tpm: str = "none") -> tuple[bool, str | None]:
    if name == "display":
        return display_verdict(serial)
    lines, sessions, runs = FAILURE_CASES[name]
    reported = SESSION_LINE.findall(serial.replace(b"\r", b""))
    if reported != FAILURES + sessions:
        return False, f"session lines {reported}"
    # The fourth session ends without a line of its own, so count the starts by the loader's handover.
    starts = serial.split(SIGNED)
    if len(starts) != 6:
        return False, f"{len(starts) - 1} starts"
    if table_lines(serial) != TABLE_LINES[name] * 5:
        return False, f"watchdog lines {table_lines(serial)}"
    decisions = [[line for line in start.decode("ascii", "replace").splitlines() if line.startswith("BOOT:")]
                 for start in starts[:5]]
    if decisions[4] != ["BOOT:EBS_OK", *lines]:
        return False, f"loader lines {decisions[4]}"
    release = [rpb.EMPTY_B, rpb.COPIED_B, *rpb.FLOOR_1]
    if tpm != "none" and decisions[:4] != [release, *[["BOOT:EBS_OK", *rpb.FLOOR_1]] * 3]:
        return False, f"loader lines before the limit {decisions[:4]}"
    return net.evaluate_product("no-nic", starts[5], feature=FEATURE, tpm_option=tpm) if runs else (True, None)


def reserve_for_device(directory: Path, start: int, end: int) -> list[str]:
    """A DMAR table that names `start..end` as memory of device 2, without a unit. The memory map stays as it is, as
    with firmware that forgot to list it there."""
    scope = bytes((1, 8, 0, 0, 0, 0, 2, 0))
    region = struct.pack("<HHHHQQ", 1, 24 + len(scope), 0, 0, start, end - 1) + scope
    (directory / "dmar.bin").write_bytes(bytes((38, *bytes(11))) + region)
    return ["-acpitable", "sig=DMAR,rev=1,oem_id=BARYON,oem_table_id=TEST,data=dmar.bin"]


def machine(directory: Path, state: tuple[bytes, bytes], volume: str | bytes, qemu: str, roms: tuple,
            control: Path | None = None) -> list[str]:
    """Make the run directory of one boot and return the QEMU command; `volume` names a new volume or is an image."""
    directory.mkdir()
    shutil.copytree(rpb.OUT / "esp-desktop", directory / "esp")
    for source, target in zip((firmware()[0], *roms), ("OVMF_CODE.fd", "bios-256k.bin", "VGA.rom")):
        shutil.copyfile(source, directory / target)
    (directory / "store.img").write_bytes(state[0])
    (directory / "OVMF_VARS.fd").write_bytes(state[1])
    if isinstance(volume, bytes):
        (directory / "volume.img").write_bytes(volume)
    else:
        volume_disk.create_image(directory / "volume.img", volume, volume_disk.scope_for(FEATURE))
    args = net.machine_args("default")
    # The memory in which the sign-in service works with a password lies above 256 MiB (#2401).
    args[args.index("-m") + 1] = "512M"
    # An explicit boot order makes the firmware connect the boot disk only; the loader connects the rest.
    esp = (["-drive", "if=none,id=esp,format=raw,readonly=on,file=fat:esp",
            "-device", "virtio-blk-pci,drive=esp,bootindex=0"] if directory.name == "desktop-recovery"
           else ["-drive", "if=virtio,index=0,format=raw,readonly=on,file=fat:esp"])
    command = [qemu, "-L", ".", *args, "-nodefaults", "-display", "none", "-monitor", "none",
               "-serial", "file:serial.txt", "-no-reboot", "-nic", "none",
               # Leaves the first slot to the ESP, as in the seed boot: OVMF 2024.02 tries its shell before a moved disk.
               "-device", "VGA,vgamem_mb=4,romfile=VGA.rom,addr=0x2", "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
               "-drive", "if=pflash,unit=0,format=raw,readonly=on,file=OVMF_CODE.fd",
               "-drive", "if=pflash,unit=1,format=raw,file=OVMF_VARS.fd",
               *esp,
               "-object", "rng-random,id=rng0,filename=/dev/urandom",
               "-device", "virtio-rng-pci,rng=rng0,id=rng,addr=0x6,disable-legacy=on,max-bytes=1048576,period=1000",
               "-drive", "if=none,id=volume,format=raw,cache=writeback,file=volume.img",
               "-device", VOLUME_DEVICE,
               "-drive", "if=none,id=store,format=raw,cache=writeback,file=store.img",
               "-device", "virtio-blk-pci,drive=store,id=storeblk,addr=0x9"]
    if control is not None:
        command += net.tpm_args(control, directory)
    return command


def boot(directory: Path, state: tuple[bytes, bytes], volume: str, env: dict, qemu: str, roms: tuple, timeout: int,
         report: dict, lines: list[str], trial: tuple[bytes, ...] = (), runs: bool = True,
         control: Path | None = None, failure: str | None = None, disks=None, usb: bool = False,
         keyboard: bool = True) -> tuple[bytes, bytes]:
    """One boot of the update store and the UEFI variables in `state`; returns both as the boot left them.
    `disks` adds the test disks of run_install.py."""
    command = machine(directory, state, volume, qemu, roms, control)
    if failure is not None:
        debug_exit = command.index("isa-debug-exit,iobase=0xf4,iosize=0x04")
        del command[debug_exit - 1:debug_exit + 1]
        command.remove("-no-reboot")
    if usb:
        # No PS/2 controller: a key can only come through USB, which needs an IOMMU.
        command[command.index("-machine") + 1] += ",i8042=off"
        command += [*intel_iommu_args(), "-device", "qemu-xhci,id=xhci,addr=0xa", "-device", "usb-kbd,bus=xhci.0"]
    if not keyboard:
        command[command.index("-machine") + 1] += ",i8042=off"
    if directory.name in ("desktop-release", f"desktop-{TABLE_CASE}"):
        command += table_machine(directory)
    if failure in REFUSED_PORTS:
        (directory / "wdat.bin").write_bytes(watchdog_table(REFUSED_PORTS[failure]))
        command += TABLE_OPTION
    if failure == "failure":
        command += [*intel_iommu_args(), "-device", "qemu-xhci,id=xhci,addr=0xa", "-device", "usb-kbd,bus=xhci.0",
                    "-D", "trace.txt", "-trace", "usb_xhci_run", "-trace", "usb_xhci_stop"]
    if failure in ("display", TABLE_CASE) or usb:
        command += ["-qmp", "unix:qmp.sock,server=on,wait=off"]
    if disks is not None:
        command += disks.create(directory)
    tpm = "none" if control is None else "swtpm-crb"
    def check(serial: bytes) -> tuple[bool, str | None]:
        return failure_verdict(failure, serial, tpm) if failure else verdict(serial, lines, trial, tpm, runs)
    report.update(expected=lines, command=qemu_report_command(command), run_directory=build_reference(directory, BUILD))
    result = net.stopped_boot("no-nic", command, directory, env, timeout,
                              lambda _case, serial, _evidence: check(serial),
                              # The loader names the lost release slots with BOOT:FAIL before it starts recovery;
                              # a loader that halts ends QEMU itself.
                              lambda serial: runs and failure is None and net.FAILURE.search(split(serial)[1]),
                              hook=disks.watch if disks else DisplayFaults if failure == "display"
                              else StopText if failure == TABLE_CASE else UsbKey if usb else None)
    report.update(loader=split(result["serial"])[0], raw_qemu_exit=result["returncode"],
                  duration_s=result["duration_s"])
    passed, error = check(result["serial"])
    if not passed or result["control_error"]:
        raise ValueError(error or result["control_error"])
    if usb and not result["evidence"]["actions"]:
        raise ValueError("no USB key reached the desktop")
    if directory.name == "desktop-release" and (
            table_lines(result["serial"]) != TABLE_LINES["release"]
            or b"NO_WATCHDOG" not in SESSION_LINE.findall(result["serial"].replace(b"\r", b""))):
        raise ValueError("the product did more with the watchdog table than report it")
    if runs and not (result["alive"] and result["settle_completed"]):
        raise ValueError("the desktop ended before it settled")
    if not runs and (result["alive"] or result["returncode"] != 0):
        raise ValueError("the kernel did not reset the machine")
    return (directory / "store.img").read_bytes(), (directory / "OVMF_VARS.fd").read_bytes()


def run_case(report: dict, name: str, state: tuple[bytes, bytes], *machine) -> None:
    after = boot(rpb.OUT / f"desktop-{name}", state, "empty", *machine, report,
                 CASES["release" if name == "usb" else name][1], usb=name == "usb")
    if after[0] != state[0]:
        raise ValueError("the update store changed")
    if rpb.floor_records(after[1]) != rpb.floor_records(state[1]):
        raise ValueError("the version floor changed")


def failure_log(name: str, image: bytes) -> list[dict]:
    """Every failed session is in the log on the disk, which stays through the restarts."""
    entries = incident_log.read(image)
    seen = [(entry["service"], entry["fault"], entry["code"], entry["outcome"], entry["attempt"], entry["count"])
            for entry in entries]
    if name == "display":
        wanted = [("Compositor", entries[0]["fault"] if entries else None, "", "Restarted", 3, 3),
                  (None, "KernelPanic", "INIT_EXIT", "Restarted", 1, 1)]
    else:
        wanted = [(None, "KernelPanic", code, "Restarted", number, 1) for number, code in
                  enumerate(("KERNEL_PANIC", "KERNEL_EXCEPTION", "TEST_FAILURE"), 1)]
        # The fifth start also runs for a while without a recovery slot, before it stops.
        wanted.append((None, "Timeout", "", "Restarted", 4, 1))
    if seen != wanted:
        raise ValueError(f"incidents {seen}, expected {wanted}")
    return entries


def run_failure(report: dict, name: str, state: tuple[bytes, bytes], *machine, store: bytes | None = None,
                **tpm) -> None:
    lines = CASES["release"][1] if name == "display" else FAILURE_CASES[name][0]
    after = boot(rpb.OUT / f"desktop-{name}", state, "empty", *machine, report, lines, failure=name, **tpm)
    if name == "failure":
        # Four sessions fail. The kernel does not use its USB driver then, so the next start runs the controller
        # without a stop before it. The firmware does stop it.
        events = (rpb.OUT / f"desktop-{name}/trace.txt").read_text(encoding="ascii").split()
        if sum(pair == ("usb_xhci_run",) * 2 for pair in zip(events, events[1:])) != 4:
            raise ValueError(f"USB at a failure: {events}")
    expected = store or state[0]
    if name == "failure-tpm":
        expected = rpb.with_copies(expected, [rpb.COPIED_B])
    if after[0] != expected or rpb.floor_records(after[1]) != rpb.floor_records(state[1]):
        raise ValueError("a failing session changed the update store or the version floor")
    report["incidents"] = failure_log(name, (rpb.OUT / f"desktop-{name}/volume.img").read_bytes())


def registered(state: tuple[bytes, bytes], tpm: Path, name: bytes | None = None) -> tuple[bytes, bytes]:
    """The computer as a finished installation leaves it: the firmware knows this TPM."""
    name = name or tpm_seed.ek_name(*run_tpm.swtpm(), tpm)
    import run_installer_kernel as ik  # Here, because that runner takes `table_machine` from this one.
    return state[0], ik.posed(state[1], ik.record(ik.REGISTERED, ik.registered(name=name)))


def run_failure_tpm(report: dict, state: tuple[bytes, bytes], env: dict, *machine) -> None:
    swtpm, tpm = run_tpm.swtpm(), run_tpm.fresh_state()
    before = report["tpm_before"] = tpm_seed.seed(*swtpm, tpm, "update-provisioned")
    store = bytearray(state[0])
    rpb.place(store, "recovery-inbox", "d2")
    worn = bytearray(store)
    rpb.ru.mutate(worn, [("flip_image", "recovery-0", 1000)])
    state = registered((bytes(worn), state[1]), tpm)
    with run_tpm.backend(report, tpm) as control:
        run_failure(report, "failure-tpm", state, env, *machine, store=bytes(store), control=control)
    after = report["tpm"] = tpm_seed.snapshot(*swtpm, tpm)
    # The restart limit hides a release for one start; a rejection would be a record here.
    changed = [index for index in ("trial", "confirm", "floor", "gen") if after[index] != before[index]]
    if changed:
        raise ValueError(f"hiding a release changed the TPM records {changed}")


def run_trial(report: dict, state: tuple[bytes, bytes], env: dict, *machine) -> None:
    report["boots"] = []
    swtpm, tpm = run_tpm.swtpm(), run_tpm.fresh_state()
    tpm_seed.seed(*swtpm, tpm, "update-provisioned")
    state = registered(state, tpm)
    digest = hashlib.sha256((rpb.OUT / "d3.bin").read_bytes()[:84]).digest()
    for number, (volume, lines, trial, runs) in enumerate(TRIAL, 1):
        result = {}
        report["boots"].append(result)
        with run_tpm.backend(result, tpm) as control:
            state = boot(rpb.OUT / f"desktop-trial-{number}", state, volume, env, *machine, result, lines, trial,
                         runs, control)
        facts = result["tpm"] = tpm_seed.snapshot(*swtpm, tpm)
        confirmed = facts["confirm"].get("value")
        if number == 1 and confirmed is not None:
            raise ValueError("an unhealthy trial wrote CONFIRM")
        # Slot B, HEALTH-LIST-2, PASS, trial counter 3, version 3 (REL-05 section 6.2).
        if number > 1 and confirmed != (b"NOSCNF01" + struct.pack("<BBHIQQ", 1, 1, 2, 0x50415353, 3, 3) + digest).hex():
            raise ValueError(f"CONFIRM holds {confirmed}")
    floor = bytes.fromhex(facts["floor"]["value"])
    if (struct.unpack_from("<Q", floor, 16)[0], rpb.live_floor(state[1])) != (3, 3) or floor[32:] != digest:
        raise ValueError("the confirmed update is not final")


def run_trial_without_input(report: dict, state: tuple[bytes, bytes], env: dict, *machine) -> None:
    """An update that turns the input off: this machine has no PS/2 controller and no USB. The services run, but
    nobody could choose the old release (#1854). The TPM is slow, and the reset must still wait for it (#2372)."""
    from run_window_sign_in import relay  # That module imports this one.
    swtpm, tpm = run_tpm.swtpm(), run_tpm.fresh_state()
    tpm_seed.seed(*swtpm, tpm, "update-provisioned")
    state = registered(state, tpm)  # Before the machine: one swtpm at a time uses this directory.
    _, lines, trial, runs = TRIAL[0]  # As unhealthy as a volume that cannot be served.
    slow = run_tpm.SlowExtend()
    with run_tpm.backend(report, tpm) as backend, relay(backend, slow) as control:
        boot(rpb.OUT / "desktop-trial-input", state, "empty", env, *machine, report, lines, trial, runs,
             control, keyboard=False)
    if not slow.spoiled:
        raise ValueError("no slow extend")
    report["tpm"] = tpm_seed.snapshot(*swtpm, tpm)
    if report["tpm"]["confirm"].get("value") is not None:
        raise ValueError("a trial without any input wrote CONFIRM")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--timeout", type=int, default=300)
    parser.add_argument("--case", action="append", choices=("release", "usb", "recovery", "trial", "trial-input", *FAILURE_CASES, "display"))
    args = parser.parse_args()
    from build import SIGNED_DESKTOP_LOADER, build
    frozen, env = source_hash(), environment()
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if not qemu:
        raise RuntimeError("qemu-system-x86_64 not found")
    try:
        rpb.prepare(env, seed_only=True)
        variables = rpb.seed(env, qemu, firmware()[1])
        build(SIGNED_DESKTOP_LOADER, FAILURE_FEATURE, "signed-failure")
        shutil.copy2(TARGET / "x86_64-unknown-none/release/os-kernel", rpb.OUT / "d5.elf")
        rpb.sign(env, "d5", 1)
        build(SIGNED_DESKTOP_LOADER, DISPLAY_FEATURE, "signed-display")
        shutil.copy2(TARGET / "x86_64-unknown-none/release/os-kernel", rpb.OUT / "d6.elf")
        rpb.sign(env, "d6", 1)
        build(SIGNED_DESKTOP_LOADER, FEATURE, "signed-desktop")
        shutil.copytree(BUILD / "esp", rpb.OUT / "esp-desktop")
        if (rpb.OUT / "esp-desktop/kernel.elf").exists():
            raise ValueError("the signed desktop ESP holds an unsigned kernel")
        for name, version, role in (("d1", 1, "release"), ("d2", 2, "recovery"), ("d3", 3, "release"),
                                    ("d4", 3, "recovery")):
            shutil.copy2(TARGET / "x86_64-unknown-none/release/os-kernel", rpb.OUT / f"{name}.elf")
            rpb.sign(env, name, version, role)
        print(f"desktop image: {(rpb.OUT / 'd1.elf').stat().st_size} bytes, slot: {disk.MAX_IMAGE_LEN} bytes")
        rpb.pack(env, rpb.OUT / "store.img", ("a",), "A")
        store = bytearray((rpb.OUT / "store.img").read_bytes())
        rpb.place(store, "A", "d1")
        rpb.place(store, "recovery-0", "d2")
        update = bytearray(store)
        rpb.place(update, "B", "d3")
        rpb.place(update, "recovery-inbox", "d4")
        damaged = bytearray(store)
        rpb.ru.mutate(damaged, [(CASES["recovery"][0], "A", 1000)])
        failing = bytearray(store)
        rpb.place(failing, "A", "d5")
        alone = bytearray((rpb.OUT / "store.img").read_bytes())
        rpb.place(alone, "A", "d5")
        display = bytearray(store)
        rpb.place(display, "A", "d6")
        machine = (env, qemu, (args.bios_rom, args.vga_rom), args.timeout)
        cases = {"release": lambda report: run_case(report, "release", (bytes(store), variables), *machine),
                 "usb": lambda report: run_case(report, "usb", (bytes(store), variables), *machine),
                 "recovery": lambda report: run_case(report, "recovery", (bytes(damaged), variables), *machine),
                 "trial": lambda report: run_trial(report, (bytes(update), variables), *machine),
                 "trial-input": lambda report: run_trial_without_input(report, (bytes(update), variables), *machine),
                 "failure": lambda report: run_failure(report, "failure", (bytes(failing), variables), *machine),
                 "failure-alone": lambda report: run_failure(report, "failure-alone", (bytes(alone), variables),
                                                             *machine),
                 "failure-tpm": lambda report: run_failure_tpm(report, (bytes(failing), variables), *machine),
                 "display": lambda report: run_failure(report, "display", (bytes(display), variables), *machine)}

        def judge(name: str) -> bool:
            report = dict(schema_version=2, case=name, source_sha256=frozen, passed=False)
            try:
                cases[name](report)
                report["passed"] = source_hash() == frozen
            except Exception as error:
                report["error"] = report_error(error)
            save_json(rpb.OUT / f"desktop-{name}.json", report)
            print(f"signed desktop {name}: passed={report['passed']} {report.get('error', '')}", flush=True)
            return report["passed"]

        # Every case has its own directory and images. Two at a time: the failure cases must store the previous
        # failure within 15 s, and with a third machine a hosted runner (four CPUs) once did not (#1700).
        with ThreadPoolExecutor(2) as pool:
            passed = all(list(pool.map(judge, dict.fromkeys(args.case or cases))))
    finally:
        build()  # restore the normal artifacts, as tools/test.py does
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
