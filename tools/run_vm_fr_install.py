#!/usr/bin/env python3
"""Boot the signed USB installer on VM-FR and return from the drive list without selecting a disk.

Run after run_install.py --case empty in the same build. F8 prepares the
installer on fresh virtual TPM and firmware state. --cancel sends only Esc
at the firmware preview. Never select a disk.
At 1280x720 the virtual disk has the partition table of another system, and the page with
its parts is read as well. At 1920x1080 it is empty.
This checks the target and display, not installation or release acceptance.
"""
import argparse
import hashlib
import itertools
import json
import re
import shutil
import struct
import subprocess
import tempfile
import time
import uuid
import zlib
from pathlib import Path

from common import BUILD, ROOT, environment, firmware, save_json, source_hash
from evidence_paths import qemu_report_command, report_error
from install_disk import digest
import run_disk_layouts as layouts
import run_install as install
import run_installer_kernel as medium
import run_materiaal_preview as preview
import run_vm_fr as fr


def dimensions(full_hd: bool) -> tuple[int, int]:
    return (1920, 1080) if full_hd else (1280, 720)


def check_frame(raw: bytes, *, full_hd: bool = False) -> None:
    width, height, pixels = preview.ppm(raw)
    if (width, height) != dimensions(full_hd) or pixels.count(pixels[:3]) == width * height:
        raise ValueError("unexpected installer framebuffer size or uniform image")


# The plan with "Choose" and "Not now, shut down" (#2446), read from a signed installer.
PLAN = "702c3e5e01ea5839b822049134041cedeb8f404dae2aa5262a0cdf21804c1f09"
# The installer medium, a 34 GB virtual disk with parts, Look again and Back.
DRIVES = "cabe67cf0fc2f78db22bf94903154256bad43f2f16a5177e93c89ed3b974c4ee"
# What is on that disk: PARTS and the space behind them.
INSIDE = "cf5f07305561fe09aadf8c020bb3e7db7d50a31c20b917ad7defe5b061c92281"

# The large layout (H63, 974a74ce8c13) doubles the panel dimensions but renders
# its own glyphs. Compare the full content width, excluding the wallpaper.
PLAN_HD = "c68acdba1c93dc344c9e7996ba5b36ed168ef4bf0b0e159d62c77f558feeb4c4"
DRIVES_HD = "11548532bfa7d7adb2938e40766d63f9fa08fbbbf68f8fe753a163f2af1c8ed2"


# The types that a computer with another system has, their size in MiB and their name.
PARTS = (("c12a7328-f81f-11d2-ba4b-00a0c93ec93b", 100, "EFI system partition"),
         ("e3c9e316-0b5c-4db8-817d-f92df00215ae", 16, "Microsoft reserved partition"),
         ("ebd0a0a2-b9e5-4433-87c0-68b6b72699c7", 20000, "Basic data partition"),
         ("de94bba4-06d1-4d40-a16a-bfd50179d6ac", 1000, ""))


def fill(path: Path) -> tuple[bytes, bytes]:
    """Give the empty disk the table of PARTS. Returns its first and last sectors."""
    total, first, entries = path.stat().st_size // 512, 2048, b""
    for number, (kind, size, name) in enumerate(PARTS, 1):
        end = first + size * 2048
        entries += struct.pack("<16s16sQQQ72s", uuid.UUID(kind).bytes_le, bytes([number] * 16), first, end - 1, 0,
                               name.encode("utf-16-le"))
        first = end
    entries = entries.ljust(128 * 128, b"\0")

    def header(at: int, other: int, table: int) -> bytes:
        def pack(checksum: int) -> bytes:
            return struct.pack("<8sIIIIQQQQ16sQIII", b"EFI PART", 0x10000, 92, checksum, 0, at, other, 34,
                               total - 34, bytes([9] * 16), table, 128, 128, zlib.crc32(entries))
        return pack(zlib.crc32(pack(0))).ljust(512, b"\0")

    record = struct.pack("<446s8sII48s2s", b"", bytes([0, 0, 2, 0, 0xee, 255, 255, 255]), 1,
                         min(total - 1, 0xffffffff), b"", b"\x55\xaa")
    front, back = record + header(1, total - 1, 2) + entries, entries + header(total - 1, 1, total - 33)
    with path.open("r+b") as disk:
        disk.write(front)
        disk.seek(-len(back), 2)
        disk.write(back)
    return front, back


def ends(path: Path) -> tuple[bytes, bytes]:
    with path.open("rb") as disk:
        front = disk.read(34 * 512)
        disk.seek(-33 * 512, 2)
        return front, disk.read()


def panel_hash(raw: bytes, half_height: int, *, full_hd: bool = False) -> str:
    width, height, pixels = preview.ppm(raw)
    scale = 2 if full_hd else 1
    half_height *= scale
    if (width, height) != dimensions(full_hd) or not 0 < half_height <= height // 2:
        raise ValueError("unexpected installer panel dimensions")
    panel_width = 640 * scale
    left = (width - panel_width) // 2
    panel = hashlib.sha256()
    for y in range(height // 2 - half_height, height // 2 + half_height):
        start = (y * width + left) * 3
        panel.update(pixels[start:start + panel_width * 3])
    return panel.hexdigest()


def inspect_drives(machine: layouts.Machine, directory: Path, *, full_hd: bool) -> dict:
    def screen(name: str) -> str:
        path = directory / name
        machine.control.command("screendump", {"filename": path.relative_to(ROOT).as_posix()})
        return digest(path)

    def capture(name: str, half_height: int, expected: str, *, frame: str | None = None) -> str:
        path = directory / name

        def visible():
            if b":FAIL" in machine.lines():
                raise ValueError("guest failed during drive inspection")
            screen(name)
            if panel_hash(path.read_bytes(), half_height, full_hd=full_hd) != expected:
                return False
            # The taller drive list can still be visible below the restored plan.
            return frame is None or digest(path) == frame

        machine.until(visible)
        return digest(path)

    plan, drives = (PLAN_HD, DRIVES_HD) if full_hd else (PLAN, DRIVES)
    initial = capture("plan.ppm", 108, plan)
    # The panel can appear before the guest finishes painting all tiles.
    # Allow the larger frame to settle within the same deadline. Never retry Enter.
    machine.pause(install.service.PAUSE_S * (3 if full_hd else 1))
    if full_hd and capture("settled.ppm", 108, plan) != initial:
        raise ValueError("installer plan changed before drive inspection")
    # Choose is focused; past "Next page" to "Accept". Never press Enter in the drive list.
    install.press(machine, lambda: screen("licence.ppm"), "ret", "tab", "tab", "ret")
    listing = capture("drives.ppm", 190, drives)
    machine.pause(install.service.PAUSE_S)
    found = dict(plan_sha256=initial, drives_sha256=listing)
    if not full_hd:
        # The disk is not empty, so the first button of the list shows what is on it.
        install.press(machine, lambda: screen("focus.ppm"), "tab", "ret")
        found["inside_sha256"] = capture("inside.ppm", 220, INSIDE)
        install.press(machine, lambda: screen("focus.ppm"), "esc")
        install.settle(machine, lambda: screen("focus.ppm"))
    machine.keys("esc")
    capture("back.ppm", 108, plan, frame=initial)
    return found


def check_serial(raw: bytes, *, full_hd: bool = False) -> None:
    width, height = dimensions(full_hd)
    expected = [medium.READY, medium.CONTINUE, b"BOOT:INSTALLER:TOKEN", b"BOOT:SIGNED:OK",
                b"BOOT:EBS_OK", b"INSTALLER:START", f"WINDOW:DISPLAY:WIDTH:{width:020d}".encode(),
                f"WINDOW:DISPLAY:HEIGHT:{height:020d}".encode(),
                f"INSTALLER:TARGET:{fr.SYSTEM_DISK_BYTES // 512:020d}".encode()]
    prefixes = (b"BOOT:INSTALLER", b"BOOT:SIGNED:", b"BOOT:EBS_OK", b"INSTALLER:",
                b"WINDOW:DISPLAY:WIDTH:", b"WINDOW:DISPLAY:HEIGHT:")
    # The kernel reports capacity on every lookup, including revalidation.
    markers = [line for line in raw.splitlines() if line.startswith(prefixes)]
    if (b":FAIL" in raw or b":PANIC" in raw or not raw.endswith(b"\n")
            or medium.preview_markers(raw) != [medium.READY, medium.CONTINUE]
            or markers[:len(expected)] != expected or any(line != expected[-1] for line in markers[len(expected):])):
        raise ValueError("unexpected installer sequence, display or target")


def check_cancelled(raw: bytes) -> None:
    if (not raw.endswith(b"\n") or medium.preview_markers(raw) != [medium.READY, medium.CANCELLED]
            or any(step in raw for step in (b":FAIL", b":PANIC", b"INSTALLER:", b"BOOT:EBS_OK", b"BOOT:SIGNED:"))):
        raise ValueError("unexpected handover or preparation during cancellation")


def check_cancel_frames(ready: bytes, cancelled: bytes) -> None:
    """Check the OVMF text layout, without assuming the kernel resolution or a font bitmap."""
    def lines(raw):
        width, height, pixels = preview.ppm(raw)
        stride = width * 3
        # The console clears to black. Consecutive rows of ink form one line.
        ends = (len(pixels[i:i + stride].rstrip(b"\0")) for i in range(0, len(pixels), stride))
        return (width, height), [max(rows) for visible, rows in itertools.groupby(ends, bool) if visible]

    size, before = lines(ready)
    final_size, after = lines(cancelled)
    # Title, optional storage notice, F8, Esc and two warnings. The single
    # shutdown instruction extends beyond the title in this fixed-width console.
    if (size != final_size or len(before) not in (5, 6) or len(after) != 1
            or after[0] <= before[0]):
        raise ValueError("unexpected installer preview or cancellation text layout")


def cancel_preview(machine: layouts.Machine, directory: Path) -> None:
    def observed(expected: list[bytes]) -> bool:
        raw = machine.lines()
        if not raw.endswith(b"\n"):
            return False
        found = medium.preview_markers(raw)
        if found is None or found != expected[:len(found)]:
            raise ValueError("unexpected installer preview during cancellation")
        return found == expected

    machine.until(lambda: observed([medium.READY]))
    machine.control.command("screendump", {"filename": (directory / "preview.ppm").relative_to(ROOT).as_posix()})
    machine.keys("esc")
    machine.until(lambda: observed([medium.READY, medium.CANCELLED]))
    machine.pause(install.service.PAUSE_S)


def copy_medium(output: Path, destination: Path, frozen: str) -> str:
    evidence = json.loads((output / "install-empty.json").read_bytes())
    name = evidence["directory"]
    if (evidence["passed"] is not True or evidence["case"] != "empty"
            or evidence["source_sha256"] != frozen or not re.fullmatch(r"install-empty-[0-9a-f]{8}", name)
            or (output / name).is_symlink()):
        raise ValueError("no matching empty disk installation")
    source = output / name / "installation.img"
    expected = evidence["install"]["medium_sha256"]
    if digest(source) != expected:
        raise ValueError("installation medium changed")
    shutil.copyfile(source, destination)
    if digest(destination) != expected:
        raise ValueError("medium copy differs")
    return expected


def stop_for_evidence(machine: layouts.Machine) -> None:
    machine.control.command("stop")
    if machine.control.command("query-status")["status"] != "paused":
        raise ValueError("the installer is not paused for the final write check")
    if layouts.written(machine, [("medium",), ("system",)]):
        raise ValueError("write during target discovery")


def probe(directory: Path, report: dict, *, full_hd: bool = False, cancel: bool = False) -> None:
    env = environment()
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if not qemu:
        raise RuntimeError("qemu-system-x86_64 not found")
    frozen = source_hash()
    report["source_sha256"] = frozen
    install.require_release(frozen)
    image = directory / "medium.img"
    report["medium_sha256"] = copy_medium(install.rpb.OUT, image, frozen)
    system = directory / "system.img"
    fr.create_system_disk(system)
    filled = not (full_hd or cancel)
    before_ends = fill(system) if filled else ends(system)
    blocks = system.stat().st_blocks
    for source, name in zip(firmware(), ("OVMF_CODE.fd", "OVMF_VARS.fd")):
        shutil.copyfile(source, directory / name)
        report[name] = digest(directory / name)

    if cancel:
        before = medium.records(directory)
    serial_log = directory / "serial.txt"
    with fr.backend(report) as control, (directory / "stderr.txt").open("xb") as err:
        args = fr.qemu_args(qemu, directory.relative_to(ROOT).as_posix(), control.relative_to(ROOT).as_posix(),
                            installer=True, full_hd=full_hd)
        report["command"] = qemu_report_command(args)
        with subprocess.Popen(args, cwd=ROOT, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              stderr=err, bufsize=0) as process:
            try:
                deadline = time.monotonic() + fr.TIMEOUT_S
                machine = layouts.Machine(process, serial_log, preview.QmpPipe(process, deadline), deadline)
                if cancel:
                    cancel_preview(machine, directory)
                else:
                    install.prepare_medium(machine)
                    machine.until(lambda: b"INSTALLER:TARGET:" in machine.kernel().rpartition(b"\n")[0]
                                  or b":FAIL" in machine.lines())
                    report.update(inspect_drives(machine, directory, full_hd=full_hd))
                stop_for_evidence(machine)
                frame = directory / ("cancelled.ppm" if cancel else "target.ppm")
                machine.control.command("screendump", {"filename": frame.relative_to(ROOT).as_posix()})
                layouts.quit_now(machine)
            finally:
                if process.poll() is None:
                    process.kill()
    report["frame_sha256"] = digest(frame)
    if cancel:
        check_cancelled(serial_log.read_bytes())
        if medium.records(directory) != before or medium.probes(control.parent, env):
            raise ValueError("cancellation changed firmware records or left trial TPM indices")
        check_cancel_frames((directory / "preview.ppm").read_bytes(), frame.read_bytes())
        report["preview_sha256"] = digest(directory / "preview.ppm")
        if report["preview_sha256"] == report["frame_sha256"]:
            raise ValueError("no visible change after cancellation")
    else:
        check_serial(serial_log.read_bytes(), full_hd=full_hd)
        check_frame(frame.read_bytes(), full_hd=full_hd)
        if report["frame_sha256"] != report["plan_sha256"]:
            raise ValueError("the stopped installer no longer shows the original plan")
    after = system.stat()
    if (after.st_size, after.st_blocks) != (fr.SYSTEM_DISK_BYTES, blocks) or ends(system) != before_ends:
        raise ValueError("system disk changed")
    if digest(image) != report["medium_sha256"] or source_hash() != frozen:
        raise ValueError("medium or source changed")
    report["serial_sha256"] = digest(serial_log)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--full-hd", action="store_true", help="require 1920x1080 instead of 1280x720")
    parser.add_argument("--cancel", action="store_true", help="cancel the firmware preview before preparation")
    options = parser.parse_args()
    if not BUILD.resolve().is_relative_to(ROOT.resolve()):
        raise ValueError("VM-FR requires a private build in this checkout")
    case = "1080" if options.full_hd else "720"
    if options.cancel:
        case = "cancel-full-hd" if options.full_hd else "cancel"
    summary = install.rpb.OUT / f"vm-fr-{case}.json"
    summary.unlink(missing_ok=True)
    directory = Path(tempfile.mkdtemp(prefix="vm-fr-install-", dir=BUILD / "run"))
    profile = "VM-FR installer cancellation" if options.cancel else "VM-FR installer target discovery"
    report = {"profile": profile, "passed": False}
    try:
        if not options.cancel:
            report["display"] = dimensions(options.full_hd)
        probe(directory, report, full_hd=options.full_hd, cancel=options.cancel)
        report["passed"] = True
    except Exception as error:
        report["error"] = report_error(error)
    save_json(directory / "report.json", report)
    # Keep launch arguments, temporary paths and backend logs with the local run.
    save_json(summary, {key: value for key, value in report.items()
                        if key not in ("command", "backend")})
    print(f"{profile}: passed={report['passed']} report={directory.name}/report.json")
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
