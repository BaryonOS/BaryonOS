#!/usr/bin/env python3
"""Boot the signed USB installer on VM-FR and return from the drive list without selecting a disk.

Run after run_install.py --case empty in the same build. F8 prepares the
installer on fresh virtual TPM and firmware state. --cancel sends only Esc
at the firmware preview. Never select a disk.
This checks the target and display, not installation or release acceptance.
"""
import argparse
import hashlib
import itertools
import json
import re
import shutil
import subprocess
import tempfile
import time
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


# The 720p layout retains its original signed desktop references (97e2aeedbfbf).
PLAN = "d6e3f28c74d125a84404322659f84f352c0ec1946e457f7a0f9fc84707c5d017"
# The installer medium, empty 34 GB virtual disk, Look again and Back.
DRIVES = "f6d6b9ea2cb3f6cf0b0f199ce0485a581133d7d245dbe92fae76d98a78ad448a"

# The large layout (H63, 974a74ce8c13) doubles the panel dimensions but renders
# its own glyphs. Compare the full content width, excluding the wallpaper.
PLAN_HD = "1d7c63f26daebf9de57d235badd7aea61279e8589e1759d1285d99fa2b1358fd"
DRIVES_HD = "11548532bfa7d7adb2938e40766d63f9fa08fbbbf68f8fe753a163f2af1c8ed2"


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
    def capture(name: str, half_height: int, expected: str, *, frame: str | None = None) -> str:
        path = directory / name

        def visible():
            if b":FAIL" in machine.lines():
                raise ValueError("guest failed during drive inspection")
            machine.control.command("screendump", {"filename": path.relative_to(ROOT).as_posix()})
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
    machine.keys("tab")
    machine.keys("ret")  # Choose is focused.
    machine.pause(install.service.PAUSE_S * (3 if full_hd else 1))
    for key in ("tab", "tab"):  # Past "Next page" to "Accept".
        machine.keys(key)
    machine.pause(install.service.PAUSE_S)
    machine.keys("ret")  # Never press Enter in the drive list.
    listing = capture("drives.ppm", 190, drives)
    machine.pause(install.service.PAUSE_S)
    machine.keys("esc")
    capture("back.ppm", 108, plan, frame=initial)
    return dict(plan_sha256=initial, drives_sha256=listing)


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
    if system.stat().st_size != fr.SYSTEM_DISK_BYTES or system.stat().st_blocks:
        raise ValueError("system disk changed or not sparse")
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
