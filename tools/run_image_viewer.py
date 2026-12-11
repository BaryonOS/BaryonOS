#!/usr/bin/env python3
"""A-FMT-1 native image-viewer smoke in the window-session app slot.

Boots the window-session probe built with NOS_FORMAT_APP=image-viewer, waits
for the kernel's app-slot snapshot plus the compositor's matching frame,
compares the unmasked app body with an independent host oracle of the decoded
fixture and shuts down with F10. With --escape it first focuses the viewer (F6),
presses Escape and requires the image to leave the slot before F10. A pass needs real kernel markers and raw QEMU
exit 33. Not a portal, storage, input-behaviour or accessibility gate.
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

from common import BUILD, ROOT, environment, firmware, qemu_accel, qemu_machine, sha256, source_hash
from build_users import inspect_user
from run_fpu import private_path, publish, publish_json, load_json
from run_system import check_esp, check_image
from run_window_session import CALCULATOR_BODY, InputTimedQmp, crop, numbers, serial, snapshots
import volume_disk

FEATURE = "native-window-session-probe"
ELF = BUILD / "users/format-app/image-viewer-app.elf"
# Reference RGBA8 of the fixture the app embeds (alpha.png), kept by the codec.
FIXTURE = ROOT / "services/image-codec/fixtures/alpha.png.rgba"
FIXTURE_SIZE = (128, 96)
BACKGROUND = (0x20, 0x20, 0x20)
READONLY_BUDGET = 512 * 1024
END = b"WINDOW:CLEANUP:PASS\nWINDOW:CASE:PASS\nM1:PASS\n"


def expected_body(rgba: bytes, size: tuple, body: tuple, background: tuple) -> bytes:
    """RGB oracle of Fit, nearest-neighbour sampling and alpha over the background."""
    width, height = size
    view_w, view_h = body[2], body[3]
    if len(rgba) != width * height * 4:
        raise ValueError("Fixture oracle has the wrong size")
    if view_w * height <= view_h * width:
        shown_w, shown_h = view_w, max(1, height * view_w // width)
    else:
        shown_w, shown_h = max(1, width * view_h // height), view_h
    left, top = (view_w - shown_w) // 2, (view_h - shown_h) // 2
    out = bytearray()
    for y in range(view_h):
        for x in range(view_w):
            if left <= x < left + shown_w and top <= y < top + shown_h:
                at = (((y - top) * height // shown_h) * width + (x - left) * width // shown_w) * 4
                r, g, b, a = rgba[at:at + 4]
                out += bytes((c * a + bg * (255 - a) + 127) // 255 for c, bg in zip((r, g, b), background))
            else:
                out += bytes(background)
    return bytes(out)


def readonly_bytes(elf: dict) -> int:
    return sum(s["memsz"] for s in elf["segments"] if s["flags"] == 4)


def validate_build(frozen: str) -> dict:
    manifest = load_json(private_path(BUILD / "manifest.json", regular=True))
    if (manifest.get("kernel_feature"), manifest.get("loader_feature"), manifest.get("source_sha256"),
            manifest.get("source_fingerprint_version")) != (FEATURE, "desktop-mode", frozen, 3):
        raise ValueError("Build NOS_FORMAT_APP=image-viewer tools/build.py --kernel-feature "
                         f"{FEATURE} on this unchanged source first")
    path = private_path(ELF, regular=True)
    if manifest.get("format_app") != {"name": "image-viewer-app", "slot": "calculator",
                                      "sha256": sha256(path), "elf": inspect_user(path)}:
        raise ValueError("Image viewer identity differs from the build manifest")
    if any(app["name"] == "calculator-app" for app in manifest["materiaal"]["apps"]):
        raise ValueError("Calculator still listed in the format-app image")
    check_esp(BUILD / "esp", manifest)
    if path.read_bytes() not in private_path(BUILD / "esp/kernel.elf", regular=True).read_bytes():
        raise ValueError("Image viewer is not embedded in the kernel")
    if readonly_bytes(manifest["format_app"]["elf"]) > READONLY_BUDGET:
        raise ValueError("Image viewer read-only segment exceeds 512 KiB")
    return manifest


def run(*, timeout: int, bios_rom: Path, vga_rom: Path, escape: bool = False) -> dict:
    if not 30 <= timeout <= 1800:
        raise ValueError("Timeout must be bounded 30..1800 seconds")
    private_path(BUILD)
    frozen = source_hash()
    manifest = validate_build(frozen)
    oracle = expected_body(FIXTURE.read_bytes(), FIXTURE_SIZE, CALCULATOR_BODY, BACKGROUND)
    env = environment()
    qemu = Path(shutil.which("qemu-system-x86_64", path=env["PATH"]) or "missing")
    code, variables = firmware()
    directory = private_path(BUILD / "run" / ("image-viewer-" + uuid.uuid4().hex))
    directory.mkdir(parents=True)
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
    report = dict(schema_version=1, passed=False, smoke=True, source_sha256=frozen,
                  source_commit=subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
                  kernel_feature=FEATURE, escape=escape, app=app["name"], app_sha256=app["sha256"],
                  readonly_bytes=readonly_bytes(app["elf"]), readonly_budget=READONLY_BUDGET,
                  body=list(CALCULATOR_BODY), oracle_sha256=sha256(FIXTURE), run_directory=str(directory),
                  command=command, qemu_sha256=sha256(qemu),
                  scope="Embedded fixture decoded and drawn by the ring-3 viewer in the calculator app slot; "
                        "no portal/object READ, storage, input-behaviour, recovery or accessibility claim.")
    start = time.monotonic()
    deadline = start + timeout
    process = control = None
    try:
        with (directory / "stderr.txt").open("xb") as stderr:
            process = subprocess.Popen(command, cwd=directory, env=env, stdin=subprocess.PIPE,
                                       stdout=subprocess.PIPE, stderr=stderr, bufsize=0)
            control = InputTimedQmp(process, deadline)
            while True:
                raw = serial(directory / "serial.txt")
                views = snapshots(raw, "CALCULATOR")  # Kernel labels the slot, here the viewer.
                comp = snapshots(raw, "COMPOSITOR")
                if views and comp and views[-1]["FRAMES"] >= 1 and comp[-1]["CALCULATOR"] == views[-1]["GEN"]:
                    path = directory / "viewer.ppm"
                    control.command("screendump", {"filename": str(path)})
                    image = private_path(path, regular=True).read_bytes()
                    if crop(image, CALCULATOR_BODY) == oracle:
                        report.update(app_snapshot=views[-1], compositor_snapshot=comp[-1],
                                      frame_sha256=sha256(path), frame_seconds=time.monotonic() - start)
                        break
                if process.poll() is not None or time.monotonic() >= deadline:
                    raise TimeoutError("Viewer frame never matched the host oracle")
                time.sleep(0.2)
            if escape:
                # F6 focuses the viewer slot; Escape must then close its window (input
                # and surface, as on init's [5]) while the process waits for init.
                control.command("send-key", {"keys": [{"type": "qcode", "data": "f6"}], "hold-time": 1})
                while (snapshots(serial(directory / "serial.txt"), "COMPOSITOR") or [{}])[-1].get("FOCUSED") != 1:
                    if process.poll() is not None or time.monotonic() >= deadline:
                        raise TimeoutError("F6 did not focus the viewer slot")
                    time.sleep(0.2)
                control.command("send-key", {"keys": [{"type": "qcode", "data": "esc"}], "hold-time": 1})
                path = directory / "escaped.ppm"
                while True:
                    path.unlink(missing_ok=True)
                    control.command("screendump", {"filename": str(path)})
                    if crop(private_path(path, regular=True).read_bytes(), CALCULATOR_BODY) != oracle:
                        break
                    if process.poll() is not None or time.monotonic() >= deadline:
                        raise TimeoutError("Escape left the viewer image on screen")
                    time.sleep(0.2)
                if numbers(serial(directory / "serial.txt"), "WINDOW:EXIT_SLOT"):
                    raise ValueError("A slot exited before F10")
                report["escape_frame_sha256"] = sha256(path)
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
        report["error"] = f"{type(error).__name__}: {error}"
    finally:
        if process is not None and process.poll() is None:
            try:
                process.wait(timeout=0.25)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait(timeout=5)
        if process is not None:
            report["raw_qemu_exit"] = process.returncode
        if control is not None:
            control.close()
        report["duration_s"] = time.monotonic() - start
        publish_json(directory / "result.json", report)
        publish_json(BUILD / "image-viewer-report.json", report)
    print(json.dumps({k: report.get(k) for k in ("passed", "raw_qemu_exit", "readonly_bytes", "error", "run_directory")}), flush=True)
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--smoke", action="store_true", required=True, help="Open, draw, compare, F10")
    parser.add_argument("--escape", action="store_true", help="Focus the viewer, press Escape; require the image to leave the slot")
    parser.add_argument("--timeout", type=int, default=900)
    parser.add_argument("--bios-rom", type=Path, default=Path("/usr/share/seabios/bios-256k.bin"))
    parser.add_argument("--vga-rom", type=Path, default=Path("/usr/share/seabios/vgabios-stdvga.bin"))
    args = parser.parse_args()
    raise SystemExit(0 if run(timeout=args.timeout, bios_rom=args.bios_rom, vga_rom=args.vga_rom, escape=args.escape)["passed"] else 1)
