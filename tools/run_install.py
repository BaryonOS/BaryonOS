#!/usr/bin/env python3
"""Test disks for the installer, and the check that only the chosen disk is written.

The signed desktop starts beside an empty disk, its twin, a partitioned disk, one
with unknown data and one with a Baryon OS volume. Two independent checks cover every disk that the run may
not write: its bytes afterwards, and the write counter of QEMU during the run,
which also shows a write that was undone.

Without `--case` no disk may be written. `--case` installs from the medium onto one
disk with the keyboard, as a person does. `install_disk.check` then reads the result and
`install_order.check` the order in which it was written; an installed disk starts twice
without the medium and keeps a document. This needs the installer start of the product.

With --check-recovery, damage slot A on a copy after both cold saves. Require
the installed recovery role to reach the desktop without writing the target.

Every disk is a new regular file in a new run directory; no option takes a disk
or a path. First run `tools/run_signed_desktop.py --case release` on the same
source: this uses its images. QEMU evidence only.
"""
from __future__ import annotations
import argparse
import json
import shutil
import sys
import uuid
from contextlib import contextmanager
from pathlib import Path

from common import environment, save_json, source_hash, tpm_args
from evidence_paths import report_error
import install_disk
from install_disk import COUNTERS, SIZE, digest
import install_order
import run_disk_layouts as layouts
import run_installer_service as service
import run_tpm
import run_product_boot as rpb
import run_signed_desktop as desktop
import tpm_seed
import volume_disk

FIXTURES = {"empty": (), "twin": (), "partitioned": volume_disk.FOREIGN_SIGNATURES["gpt"],
            "unknown": volume_disk.FOREIGN_SIGNATURES["unknown"],
            "baryon": ((0, 0, volume_disk.format_marker()),)}
FIRST_SLOT = 0xA  # after the store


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
    "usb-nvme": (_empty(SIZE), None, "installed"),
    "cut-content": (_cut(0), None, "installed"),
    "cut-table": (_cut(1), None, "installed"),
    "cut-second-table": (_cut(2), None, "installed"),
    "foreign-byte": (_foreign, None, "refused"),
    "installed": (_keep, None, "refused"),
    "smallest": (_empty((DATA + MIN_DATA + 33) * 512), None, "installed"),
    "too-small": (_empty((DATA + MIN_DATA + 32) * 512), None, "refused"),
    # The table counts in sectors of 512 bytes, so firmware would not find it on this disk.
    "large-sectors": (_empty(SIZE), None, "refused"),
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


# The list does not offer these disks, so the person can agree to nothing.
NOT_OFFERED = "installed", "too-small", "large-sectors"


def said(case: str, lines: list[str]) -> list[str]:
    """The marks of the installer. The write right comes at most once, and nothing follows the end."""
    for line in lines:
        if line.startswith("WINDOW:FAIL:"):
            raise ValueError(f"installation session failed: {line}")
    if case == "usb-nvme" and [line for line in lines if line.startswith("NVME:")] != ["NVME:TARGET"]:
        raise ValueError("the USB installation did not select the NVMe target exactly once")
    marks = [line for line in lines if line.startswith("INSTALLER:")]
    # install-plan wire::Message::Stopped distinguishes an occupied disk
    # (NotBlank) from an injected target I/O failure (Disk).
    end = {"installed": "INSTALLER:DONE", "failed": f"INSTALLER:STOPPED:{3:020d}",
           "refused": f"INSTALLER:STOPPED:{5:020d}"}[INSTALLS[case][2]]
    rights = marks.count("INSTALLER:WRITE_RIGHT")
    if marks[:1] != ["INSTALLER:START"] or not any(mark.startswith("INSTALLER:TARGET") for mark in marks):
        raise ValueError(f"no installer with a target: {marks}")
    ends = [mark for mark in marks if mark.startswith(("INSTALLER:DONE", "INSTALLER:STOPPED"))]
    if case in NOT_OFFERED:
        if rights or ends:
            raise ValueError(f"a disk that is not offered was installed on: {marks}")
    elif rights != 1 or len(ends) != 1 or marks[-1] != end:
        raise ValueError(f"expected one write right and then {end}: {marks}")
    return marks


def check_firmware(medium: Path, disk: Path, firmware: tuple[int, int]) -> None:
    """Compare the entire firmware partition, including its padding, before first boot."""
    first, count = firmware
    with medium.open("rb") as source, disk.open("rb") as target:
        source.seek(FIRST * 512)
        target.seek(first * 512)
        for offset in range(0, count, 2048):
            size = min(2048, count - offset) * 512
            block = source.read(size)
            if len(block) != size or target.read(size) != block:
                raise ValueError("the installed firmware differs from the installation medium")


def stores(env: dict, blank: bytes, image: bytes) -> tuple[bytes, bytes]:
    """The loader needs an installer in recovery and the release in the inbox."""
    medium, installed = bytearray(blank), bytearray(blank)
    rpb.place(medium, "recovery-0", "s3")
    rpb.place(medium, "inbox", "d3")
    rpb.place(medium, "recovery-inbox", "d4")
    service.medium.sign_copy(env, medium, image, version=3)
    rpb.place(installed, "A", "d3")
    # Only the loader may promote the recovery image to a bootable slot.
    rpb.place(installed, "recovery-inbox", "d4")
    return bytes(medium), bytes(installed)


def prepare_medium(machine: layouts.Machine) -> None:
    """F8 authorises preparation, not a write to the installation target."""
    medium = service.medium

    def observed(expected: list[bytes]) -> bool:
        # Validate the same complete snapshot that satisfied the wait.
        lines = machine.lines()
        if not lines.endswith(b"\n"):
            return False
        found = medium.preview_markers(lines)
        if found is None:
            raise ValueError("the loader did not allow installation preparation")
        if found != expected[:len(found)]:
            raise ValueError("unexpected installation preview sequence")
        return found == expected

    machine.until(lambda: observed([medium.READY]))
    machine.keys(medium.Prepare.key)
    machine.until(lambda: observed([medium.READY, medium.CONTINUE]))


def choose_target(machine: layouts.Machine, offered: bool) -> None:
    """Open the drive list, select the first drive and confirm the plan."""
    def screen(name: str) -> str:
        machine.control.command("screendump", {"filename": name})
        return digest(machine.serial.with_name(name))

    target = b"INSTALLER:TARGET:"
    for step in range(3):
        machine.pause(service.PAUSE_S)
        machine.keys("tab")
        if step == 1:
            # Let the focus change settle before comparing the list with the plan.
            machine.pause(service.PAUSE_S)
            before = screen("list.ppm") if offered else machine.kernel().count(target)
        machine.keys("ret")
        if step == 0:
            machine.until(lambda: target in machine.kernel())
        elif step == 1:
            # Selecting a drive changes pages without another disk query. When
            # no drive is offered, the same keys instead ask for a fresh list.
            if offered:
                machine.until(lambda: screen("plan.ppm") != before)
            else:
                machine.until(lambda: machine.kernel().count(target) > before)


def final_writes(machine: layouts.Machine, drives) -> list[str]:
    """Freeze the guest before sampling. The final hash cannot detect an identical rewrite."""
    machine.control.command("stop")
    if machine.control.command("query-status")["status"] != "paused":
        raise ValueError("the guest is not paused for the final write check")
    writes = layouts.written(machine, drives)
    layouts.quit_now(machine)
    return writes


def install(case: str, good: Path | None, one: service.Bench, stores: tuple[bytes, bytes],
            boot_image: bytes) -> dict:
    """One installation. `good` is the directory of an earlier one that succeeded."""
    make, fail, _ = INSTALLS[case]
    directory, disk = one.directory, one.target
    medium, log = directory / "medium.img", directory / "target.log"
    install_disk.write(medium, stores[0], boot_image, service.medium.MEDIUM, medium=True)
    make(good, disk)
    log.open("xb").close()
    before = {path: digest(path) for path in (medium, disk)}
    bus = "usb" if case == "usb-nvme" else "virtio"
    place = "0xa" if case == "smallest" else "0x9"
    devices = ["-drive", "if=none,id=medium,format=raw,cache=writeback,file=medium.img",
               *service.medium.medium_device(bus, place, "NOS-MEDIUM"),
               "-drive", install_order.drive("target", fail),
               *service.target_device(one.transport, with_medium=True)]
    if case == "large-sectors":
        devices[-1] += ",logical_block_size=4096,physical_block_size=4096"
    devices += tpm_args(one.tpm / one.control, directory)
    with run_tpm.backend({}, one.tpm, base_env=one.env), layouts.started(
            directory, 0, (), one.qemu, one.timeout, devices=devices, memory=service.medium.MEMORY,
            base_env=one.env) as machine:
        prepare_medium(machine)
        machine.until(lambda: b"INSTALLER:START" in machine.kernel() or b"BOOT:FAIL:" in machine.lines())
        if b"BOOT:FAIL:" in machine.lines():
            raise ValueError("the loader refused the installation medium")
        machine.pause(5)
        choose_target(machine, case not in NOT_OFFERED)
        if case in NOT_OFFERED:
            machine.pause(10)
        else:
            machine.until(lambda: b"INSTALLER:DONE" in machine.kernel() or b"INSTALLER:STOPPED" in machine.kernel())
            machine.pause(3)  # Time for a write after the end.
        # No power-off: what the installer calls done must already be on the disk.
        if "medium" in final_writes(machine, [("medium",), ("target",)]):
            raise ValueError("the installation medium was written")
        lines = machine.kernel().replace(b"\r", b"").decode("ascii", "replace").splitlines()
    if digest(medium) != before[medium]:
        raise ValueError("the installation medium changed")
    # Bench removes its temporary medium.img after each boot. Preserve this
    # installation input separately and detach it before starting the target.
    medium.rename(directory / "installation.img")
    return dict(marks=said(case, lines), medium_sha256=before[medium],
                **judge(case, disk, log, before[disk], stores[1]))


def require_release(frozen: str) -> None:
    """Release and recovery copies and the loader must still match the signed desktop build."""
    kernel = digest(rpb.OUT / "d1.elf")
    if kernel != digest(rpb.OUT / "d3.elf"):
        raise ValueError("the installation kernel differs from the tested release")
    if kernel != digest(rpb.OUT / "d4.elf"):
        raise ValueError("the recovery kernel differs from the tested release")
    manifest = desktop.BUILD / "logs/build-signed-desktop-manifest.json"
    build = json.loads(manifest.read_bytes())
    if (build["source_sha256"] != frozen or build["kernel_feature"] != desktop.FEATURE
            or build["kernel"]["sha256"] != kernel
            or build["loader"]["sha256"] != digest(rpb.OUT / "esp-desktop/EFI/BOOT/BOOTX64.EFI")):
        raise ValueError("installation inputs differ from the signed desktop build")


def recovery_slot(serial: bytes) -> int:
    """The first installation has one version 3 recovery image and no fallback release."""
    if serial.splitlines().count(desktop.SIGNED.rstrip()) != 1:
        raise ValueError("expected one signed recovery handover")
    for slot, empty in enumerate((rpb.EMPTY_R1, rpb.EMPTY_R0)):
        expected = [rpb.LOST_A, rpb.EMPTY_B, empty, "BOOT:FLOOR:3", "BOOT:MODE:KNOWN_GOOD",
                    "BOOT:FAIL:NO_VALID_SLOT", f"BOOT:MODE:RECOVERY:SLOT:{slot}:VERSION:3"]
        if desktop.split(serial)[0] == expected:
            passed, error = desktop.verdict(serial, expected, tpm="swtpm-crb")
            if not passed:
                raise ValueError(error)
            return slot
    raise ValueError("the installed recovery image did not replace the damaged release")


@contextmanager
def unchanged_registration(directory: Path, state: Path, env: dict):
    """Compare Baryon OS variable histories and observable persistent TPM state, not volatile PCRs."""
    firmware = service.medium.records(directory)
    swtpm = run_tpm.swtpm(env)
    facts = tpm_seed.snapshot(*swtpm, state)
    yield
    if service.medium.records(directory) != firmware:
        raise ValueError("recovery changed firmware registration records")
    if tpm_seed.snapshot(*swtpm, state) != facts:
        raise ValueError("recovery changed persistent TPM state")


def check_recovery(one: service.Bench, layout: dict) -> int:
    """Fault a disposable clone, retaining the installed firmware and TPM identity."""
    directory = one.directory / "recovery"
    directory.mkdir()
    for name in ("target.img", "OVMF_CODE.fd", "OVMF_VARS.fd", "bios-256k.bin", "VGA.rom"):
        shutil.copyfile(one.directory / name, directory / name)
    disk = directory / "target.img"
    service.medium.change_byte(disk, layout["store"][0] + rpb.disk.REGIONS["A"][1] + 1)
    before = digest(disk)
    state = run_tpm.fresh_state()
    shutil.copytree(one.tpm / "state", state / "state", dirs_exist_ok=True)
    devices = ["-drive", "if=none,id=target,format=raw,cache=writeback,file=target.img",
               *service.target_device(one.transport, False), *tpm_args(state / one.control, directory)]
    with unchanged_registration(directory, state, one.env), \
            run_tpm.backend({}, state, base_env=one.env), layouts.started(
            directory, 0, (), one.qemu, one.timeout, devices=devices, base_env=one.env) as machine:
        machine.until(lambda: b"BOOT:RECOVERY:REQUIRED" in machine.lines()
                      or (desktop.SIGNED in machine.lines() and layouts.cold.product_ready(machine.kernel(), viewer=True)))
        machine.pause(3)
        writes = final_writes(machine, [("target",)])
        raw = machine.lines()
    if writes or digest(disk) != before:
        raise ValueError("recovery wrote to the installed disk")
    return recovery_slot(raw)


def run_cases(cases: list[str], roms: tuple[Path, Path], qemu: str, timeout: int, frozen: str, env: dict,
              *, recovery: bool = False) -> bool:
    """The other cases start from what the case `empty` leaves, so that one runs first."""
    # Same product ELF as the signed release, with a separate QEMU-only installer role.
    # d1 is the booted release. d3 carries its image at a version that also
    # meets the recovery floor for the installer.
    require_release(frozen)
    shutil.copyfile(rpb.OUT / "d3.elf", rpb.OUT / "s3.elf")
    rpb.sign(env, "s3", 3, "installer")
    blank = rpb.OUT / "install-blank.img"
    rpb.pack(env, blank, (), "A")
    boot_image = layouts.boot_image()
    prepared = stores(env, blank.read_bytes(), boot_image)
    good, passed = None, True
    for case in ["empty", *(case for case in cases if case != "empty")]:
        directory = rpb.OUT / f"install-{case}-{uuid.uuid4().hex[:8]}"
        report = dict(schema_version=2, case=case, source_sha256=frozen, directory=directory.name, passed=False)
        try:
            one = service.Bench(directory, env, qemu, roms, timeout,
                                target="nvme" if case == "usb-nvme" else "virtio")
            report["install"] = install(case, good, one, prepared, boot_image)
            if case == "empty":
                good = directory
            if INSTALLS[case][2] == "installed":
                layout = report["install"]["layout"]
                check_firmware(directory / "installation.img", one.target, layout["firmware"])
                service.first_starts(one, layout)
                report["alone"] = service.cold_edits(one, layout)
                if recovery:
                    report["recovery_slot"] = check_recovery(one, layout)
            report["passed"] = source_hash() == frozen
        except Exception as error:
            report["error"] = report_error(error)
        save_json(rpb.OUT / f"install-{case}.json", report)
        print(f"install {case}: passed={report['passed']} {report.get('error', '')}", flush=True)
        passed &= report["passed"]
        if good is None:
            return False
    return passed


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--case", action="append", choices=INSTALLS, help="install; `empty` always runs first")
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--timeout", type=int, default=300)
    parser.add_argument("--check-recovery", action="store_true",
                        help="boot a damaged copy after installing on empty or usb-nvme")
    args = parser.parse_args()
    if args.check_recovery and (not args.case or set(args.case) - {"empty", "usb-nvme"}):
        parser.error("--check-recovery requires --case empty or --case usb-nvme")
    frozen, env = source_hash(), environment()
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if not qemu:
        raise RuntimeError("qemu-system-x86_64 not found")
    # The first requested installation always starts with the empty disk.
    # A setup failure must invalidate that result and leave the no-write run intact.
    case = "empty" if args.case else "untouched"
    report = dict(schema_version=2 if args.case else 1, case=case, source_sha256=frozen, passed=False)
    try:
        release = json.loads((rpb.OUT / "desktop-release.json").read_text(encoding="utf-8"))
        if release["passed"] is not True or release["source_sha256"] != frozen:
            raise ValueError("no passed release case of this source")
        if args.case:
            return int(not run_cases(args.case, (args.bios_rom, args.vga_rom), qemu, args.timeout, frozen, env,
                                     recovery=args.check_recovery))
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
    save_json(rpb.OUT / f"install-{case}.json", report)
    print(f"install {case}: passed={report['passed']} {report.get('error', '')}", flush=True)
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    sys.exit(main())
