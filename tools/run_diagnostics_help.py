#!/usr/bin/env python3
"""FR-A10 native diagnostics/help smoke in the window-session app slot.

Boots the window-session probe built with NOS_FORMAT_APP=diagnostics-help,
compares the unmasked app body with the host render of the same library
(help list), focuses the slot with F6, opens a topic, checks
that Escape restores the same focused row, presses Tab twice, compares the "no
diagnosis source" diagnostics frame and the System frame, and shuts down with
F10. A pass needs real kernel markers and raw QEMU exit 33. The host frames
come from the same library, so this proves native delivery of input and
pixels, not independent drawing correctness.
No journal grant, storage, recovery or accessibility claim.
"""
from __future__ import annotations
import argparse
import json
from pathlib import Path
import shutil
import stat
import subprocess
import time
import uuid

from evidence_paths import build_reference, report_error
from common import BUILD, ROOT, TARGET, environment, firmware, qemu_accel, qemu_machine, sha256, source_hash
from build_users import inspect_user
from run_fpu import private_path, publish, publish_json, load_json
from run_system import check_esp, check_image
from run_image_viewer import readonly_bytes
from run_window_session import CALCULATOR_BODY, InputTimedQmp, crop, numbers, ppm, serial, snapshots
import volume_disk

FEATURE = "native-window-session-probe"
ELF = BUILD / "users/format-app/diagnostics-help-app.elf"
MANIFEST = ROOT / "sdk/examples/diagnostics-help/Cargo.toml"
READONLY_BUDGET = 512 * 1024
END = b"WINDOW:CLEANUP:PASS\nWINDOW:CASE:PASS\nM1:PASS\n"


def host_frames(directory: Path) -> dict:
    """Host render of the same library at the slot body: list, selected topic, reading and two Tabs."""
    env = environment()
    env["CARGO_TARGET_DIR"] = str(private_path(TARGET / "diagnostics-help-frames"))
    env["OS_DIAGNOSTICS_FRAME_DIRECTORY"] = str(directory)
    with (directory / "generator.log").open("xb") as log:
        subprocess.run(["cargo", "+1.101.0", "test", "--offline", "--locked", "--manifest-path", str(MANIFEST),
                        "--test", "native_frame", "--", "--nocapture"], cwd=ROOT, env=env, stdout=log,
                       stderr=subprocess.STDOUT, timeout=300, check=True)
    frames = {}
    for phase in ("help", "selected", "reading", "diagnostics", "system"):
        path = private_path(directory / f"{phase}.ppm", regular=True)
        width, height, pixels = ppm(path.read_bytes())
        if (width, height) != CALCULATOR_BODY[2:]:
            raise ValueError("Wrong host frame dimensions")
        frames[phase] = (pixels, sha256(path))
    return frames


def validate_build(frozen: str) -> dict:
    manifest = load_json(private_path(BUILD / "manifest.json", regular=True))
    if (manifest.get("kernel_feature"), manifest.get("loader_feature"), manifest.get("source_sha256"),
            manifest.get("source_fingerprint_version")) != (FEATURE, "desktop-mode", frozen, 3):
        raise ValueError("Build NOS_FORMAT_APP=diagnostics-help tools/build.py --kernel-feature "
                         f"{FEATURE} on this unchanged source first")
    path = private_path(ELF, regular=True)
    if manifest.get("format_app") != {"name": "diagnostics-help-app", "slot": "calculator",
                                      "sha256": sha256(path), "elf": inspect_user(path)}:
        raise ValueError("Diagnostics/help app identity differs from the build manifest")
    if any(app["name"] == "calculator-app" for app in manifest["materiaal"]["apps"]):
        raise ValueError("Calculator still listed in the format-app image")
    check_esp(BUILD / "esp", manifest)
    if path.read_bytes() not in private_path(BUILD / "esp/kernel.elf", regular=True).read_bytes():
        raise ValueError("Diagnostics/help app is not embedded in the kernel")
    if readonly_bytes(manifest["format_app"]["elf"]) > READONLY_BUDGET:
        raise ValueError("Diagnostics/help app read-only segment exceeds 512 KiB")
    return manifest


def run(*, timeout: int, bios_rom: Path, vga_rom: Path) -> dict:
    # Validate the destination before replacing any existing evidence. An
    # unsafe/unwritable destination is a hard error, never a successful run.
    private_path(BUILD).mkdir(parents=True, exist_ok=True)
    report_path = private_path(BUILD / "diagnostics-help-report.json")
    report = dict(schema_version=1, passed=False, smoke=True, state="starting",
                  attempt_id=uuid.uuid4().hex, kernel_feature=FEATURE)
    start = time.monotonic()
    process = control = directory = guest_start = None
    # Invalidate an old success before source/build checks, Cargo, firmware or
    # any other fallible setup. An interrupted attempt remains non-passing.
    publish_json(report_path, report)
    try:
        if not 30 <= timeout <= 1800:
            raise ValueError("Timeout must be bounded 30..1800 seconds")
        directory = private_path(BUILD / "run" / ("diagnostics-help-" + report["attempt_id"]))
        directory.mkdir(parents=True)
        report["run_directory"] = build_reference(directory, BUILD)
        publish_json(directory / "result.json", report)
        publish_json(report_path, report)
        frozen = source_hash()
        report["source_sha256"] = frozen
        report["source_commit"] = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
        manifest = validate_build(frozen)
        env = environment()
        qemu = Path(shutil.which("qemu-system-x86_64", path=env["PATH"]) or "missing")
        code, variables = firmware()
        frames = host_frames(directory)
        shutil.copytree(BUILD / "esp", directory / "esp")
        check_esp(directory / "esp", manifest)
        for original, name, limit in ((code, "OVMF_CODE.fd", 16 << 20), (variables, "OVMF_VARS.fd", 16 << 20),
                                      (bios_rom, "bios-256k.bin", 1 << 20), (vga_rom, "VGA.rom", 1 << 20)):
            info = original.lstat()
            if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or not 0 < info.st_size <= limit:
                raise ValueError("Invalid external firmware/ROM")
            publish(directory / name, original.read_bytes())
        volume_disk.create_image(directory / "volume.img", "empty")
        check_image(directory / "volume.img")
        # Same machine as the window-session gate, so the slot geometry is identical.
        command = [str(qemu), "-L", ".", "-machine", qemu_machine(), "-accel", qemu_accel(), "-cpu", "qemu64", "-smp", "1", "-m", "256M",
                   "-nodefaults", "-display", "none", "-monitor", "none", "-serial", "file:serial.txt", "-nic", "none", "-no-reboot",
                   "-device", "VGA,vgamem_mb=16,romfile=VGA.rom", "-qmp", "stdio",
                   "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
                   "-drive", "if=pflash,unit=0,format=raw,readonly=on,file=OVMF_CODE.fd",
                   "-drive", "if=pflash,unit=1,format=raw,file=OVMF_VARS.fd",
                   "-drive", "if=virtio,index=0,format=raw,readonly=on,file=fat:esp",
                   "-object", "rng-random,id=rng0,filename=/dev/urandom", "-device", "virtio-rng-pci,rng=rng0,id=rng,addr=0x6,disable-legacy=on,max-bytes=1048576,period=1000",
                   "-drive", "if=none,id=volume,format=raw,cache=writeback,file=volume.img",
                   "-device", "virtio-blk-pci,drive=volume,id=volblk,addr=0x5,disable-legacy=on,num-queues=1,queue-size=8,serial=NOS-SYSTEM-TEST"]
        app = manifest["format_app"]
        report.update(app=app["name"], app_sha256=app["sha256"],
                      readonly_bytes=readonly_bytes(app["elf"]), readonly_budget=READONLY_BUDGET,
                      body=list(CALCULATOR_BODY), host_frames={k: v[1] for k, v in frames.items()},
                      command=[qemu.name, *command[1:]], qemu_sha256=sha256(qemu),
                      scope="Help list, topic and focus return, the no-source diagnostics frame and the System frame drawn by the ring-3 app in the "
                            "calculator slot after real Tab keys; host frames come from the same library. No journal grant, "
                            "storage, recovery or accessibility claim.")
        # Host Cargo/setup keeps its own bounds and does not consume the guest
        # timeout. Total attempt duration and guest duration are kept distinct.
        guest_start = time.monotonic()
        deadline = guest_start + timeout
        report["setup_duration_s"] = guest_start - start
        with (directory / "stderr.txt").open("xb") as stderr:
            process = subprocess.Popen(command, cwd=directory, env=env, stdin=subprocess.PIPE,
                                       stdout=subprocess.PIPE, stderr=stderr, bufsize=0)
            control = InputTimedQmp(process, deadline)

            def wait_frame(phase: str, reference: str | None = None) -> None:
                while True:
                    raw = serial(directory / "serial.txt")
                    views = snapshots(raw, "CALCULATOR")  # Kernel labels the slot, here this app.
                    comp = snapshots(raw, "COMPOSITOR")
                    if views and comp and views[-1]["FRAMES"] >= 1 and comp[-1]["CALCULATOR"] == views[-1]["GEN"]:
                        path = directory / f"{phase}-native.ppm"
                        control.command("screendump", {"filename": path.name})
                        if crop(private_path(path, regular=True).read_bytes(), CALCULATOR_BODY) == frames[reference or phase][0]:
                            report[phase] = dict(app_snapshot=views[-1], compositor_snapshot=comp[-1],
                                                 frame_sha256=sha256(path), seconds=time.monotonic() - guest_start)
                            return
                    if process.poll() is not None:
                        raise RuntimeError(f"QEMU exited {process.returncode} before the {phase} frame matched")
                    if time.monotonic() >= deadline:
                        raise TimeoutError(f"{phase} frame never matched the host frame")
                    time.sleep(0.2)

            wait_frame("help")
            control.command("send-key", {"keys": [{"type": "qcode", "data": "f6"}], "hold-time": 1})
            while (snapshots(serial(directory / "serial.txt"), "COMPOSITOR") or [{}])[-1].get("FOCUSED") != 1:
                if process.poll() is not None:
                    raise RuntimeError(f"QEMU exited {process.returncode} before F6 focused the app slot")
                if time.monotonic() >= deadline:
                    raise TimeoutError("F6 never focused the app slot")
                time.sleep(0.05)
            for code, phase in (("down", "selected"), ("ret", "reading"), ("esc", "restored"),
                                ("tab", "diagnostics"), ("tab", "system")):
                control.command("send-key", {"keys": [{"type": "qcode", "data": code}], "hold-time": 1})
                wait_frame(phase, "selected" if phase == "restored" else phase)
            control.command("send-key", {"keys": [{"type": "qcode", "data": "f10"}], "hold-time": 1})
            process.wait(timeout=max(0.1, deadline - time.monotonic()))
            raw = serial(directory / "serial.txt")
            report["raw_qemu_exit"] = process.returncode
            if process.returncode != 33 or not raw.endswith(END):
                raise ValueError("Missing actual cleanup/normal exit")
            if numbers(raw, "WINDOW:FAULT_SLOT") or numbers(raw, "WINDOW:RESTARTS") not in ([], [0]):
                raise ValueError("Unexpected fault or restart")
            if source_hash() != frozen or validate_build(frozen) != manifest:
                raise ValueError("Source or build changed during the run")
            report.update(passed=True, markers=[m.decode() for m in END.split()],
                          serial_sha256=sha256(directory / "serial.txt"))
    except Exception as error:
        report["error"] = report_error(error, build=BUILD)
    finally:
        cleanup_errors = []
        if process is not None:
            try:
                if process.poll() is None:
                    try:
                        process.wait(timeout=0.25)
                    except subprocess.TimeoutExpired:
                        process.kill()
                        process.wait(timeout=5)
            except Exception as error:
                cleanup_errors.append("process: " + report_error(error, build=BUILD))
            report["raw_qemu_exit"] = process.returncode
        if control is not None:
            report["qmp_trace"] = control.trace
            try:
                control.close()
            except Exception as error:
                cleanup_errors.append("QMP: " + report_error(error, build=BUILD))
        if cleanup_errors:
            report.update(passed=False, cleanup_errors=cleanup_errors)
        report.update(state="complete", duration_s=time.monotonic() - start)
        if guest_start is not None:
            report["guest_duration_s"] = time.monotonic() - guest_start
        # Publish the top-level result even if the private attempt result cannot
        # be written. A publication error still propagates as a nonzero exit.
        try:
            if directory is not None:
                publish_json(directory / "result.json", report)
        except Exception as error:
            report.update(passed=False, publication_error=report_error(error, build=BUILD))
            raise
        finally:
            publish_json(report_path, report)
    print(json.dumps({k: report.get(k) for k in ("passed", "raw_qemu_exit", "readonly_bytes", "error", "run_directory")}), flush=True)
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--smoke", action="store_true", required=True, help="The only mode: open, compare, F6, Down, Enter, Escape, Tab, Tab, F10")
    parser.add_argument("--timeout", type=int, default=900)
    parser.add_argument("--bios-rom", type=Path, default=Path("/usr/share/seabios/bios-256k.bin"))
    parser.add_argument("--vga-rom", type=Path, default=Path("/usr/share/seabios/vgabios-stdvga.bin"))
    args = parser.parse_args()
    raise SystemExit(0 if run(timeout=args.timeout, bios_rom=args.bios_rom, vga_rom=args.vga_rom)["passed"] else 1)
