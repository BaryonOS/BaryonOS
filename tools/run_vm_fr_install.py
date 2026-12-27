#!/usr/bin/env python3
"""Boot the signed USB installer on VM-FR and stop at discovery of the empty disk.

Run after run_install.py --case empty in the same build. F8 prepares the
installer on fresh virtual TPM and firmware state. Never select a disk.
This checks the target and display, not installation or release acceptance.
"""
import argparse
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
    if (b":FAIL" in raw or not raw.endswith(b"\n")
            or medium.preview_markers(raw) != [medium.READY, medium.CONTINUE]
            or markers[:len(expected)] != expected or any(line != expected[-1] for line in markers[len(expected):])):
        raise ValueError("unexpected installer sequence, display or target")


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


def probe(directory: Path, report: dict, *, full_hd: bool = False) -> None:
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
                install.prepare_medium(machine)
                machine.until(lambda: b"INSTALLER:TARGET:" in machine.kernel().rpartition(b"\n")[0]
                              or b":FAIL" in machine.lines())
                machine.control.command("stop")
                if layouts.written(machine, [("medium",), ("system",)]):
                    raise ValueError("write during target discovery")
                frame = directory / "target.ppm"
                machine.control.command("screendump", {"filename": frame.relative_to(ROOT).as_posix()})
                layouts.quit_now(machine)
            finally:
                if process.poll() is None:
                    process.kill()
    check_serial(serial_log.read_bytes(), full_hd=full_hd)
    check_frame(frame.read_bytes(), full_hd=full_hd)
    report["frame_sha256"] = digest(frame)
    if system.stat().st_size != fr.SYSTEM_DISK_BYTES or system.stat().st_blocks:
        raise ValueError("system disk changed or not sparse")
    if digest(image) != report["medium_sha256"] or source_hash() != frozen:
        raise ValueError("medium or source changed")
    report["serial_sha256"] = digest(serial_log)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--full-hd", action="store_true", help="require 1920x1080 instead of 1280x720")
    options = parser.parse_args()
    if not BUILD.resolve().is_relative_to(ROOT.resolve()):
        raise ValueError("VM-FR requires a private build in this checkout")
    directory = Path(tempfile.mkdtemp(prefix="vm-fr-install-", dir=BUILD / "run"))
    report = {"profile": "VM-FR installer target discovery", "passed": False}
    try:
        report["display"] = dimensions(options.full_hd)
        probe(directory, report, full_hd=options.full_hd)
        report["passed"] = True
    except Exception as error:
        report["error"] = report_error(error)
    save_json(directory / "report.json", report)
    print(f"VM-FR installer target: passed={report['passed']} report={directory.name}/report.json")
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
