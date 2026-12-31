#!/usr/bin/env python3
"""A-FMT-1 native image-viewer smoke in the window-session app slot.

Boots the window-session probe built with NOS_FORMAT_APP=image-viewer, waits
for the kernel's app-slot snapshot plus the compositor's matching frame,
compares the picture above the buttons with an independent host oracle of the decoded
fixture and shuts down with F10. With --escape it first focuses the viewer (F6),
turns the picture (R), mirrors it (H), then turns it with the Rotate button
(Shift+Tab, Enter). It compares each result with the oracle, then
presses Escape and requires an actual clean process exit before F10.
--recovery-after-close first recovers the live viewer, then closes it and recovers
the remaining desktop again, using the existing probe F12 fault facility. A final
Materiaal save is independently decoded from the stopped disk. This bounded
fixture is separate from product, portal, installation and accessibility acceptance.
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
from evidence_paths import build_reference, report_error
from run_fpu import private_path, publish, publish_json, load_json
from run_system import check_esp, check_image
from run_window_session import CALCULATOR_BODY, InputTimedQmp, crop, numbers, serial, snapshots
from soak_check import soak_check
import volume_disk

FEATURE = "native-window-session-probe"
ELF = BUILD / "users/format-app/image-viewer-app.elf"
# Reference RGBA8 of the fixture the app embeds (alpha.png), kept by the codec.
FIXTURE = ROOT / "services/image-codec/fixtures/alpha.png.rgba"
FIXTURE_SIZE = (128, 96)
# The picture stands above one row of buttons, 52 pixels high.
PICTURE_BODY = (*CALCULATOR_BODY[:3], CALCULATOR_BODY[3] - 52)
BUTTONS_BODY = (CALCULATOR_BODY[0], CALCULATOR_BODY[1] + PICTURE_BODY[3], CALCULATOR_BODY[2], 52)
# Independent RGB expectation for Orbital dark COLOR_SURFACE_PANEL.
BACKGROUND = (0x0D, 0x10, 0x20)
READONLY_BUDGET = 512 * 1024
END = b"WINDOW:CLEANUP:PASS\nWINDOW:CASE:PASS\nM1:PASS\n"
RECOVERY_TEXT = b"alive"


def clean_viewer_exit(raw: bytes, pid: int) -> bool:
    """Before F10, only the original viewer may have exited, with code zero."""
    columns = [numbers(raw, "WINDOW:EXIT_" + field) for field in ("SLOT", "PID", "CODE")]
    if not columns[0] or len({len(column) for column in columns}) != 1:
        return False  # A serial read may split the kernel's three-line record.
    if list(zip(*columns)) != [(7, pid, 0)]:
        raise ValueError("Unexpected process exit before session shutdown")
    return True


def recovered_state(raw: bytes, previous: dict, generation: int, *, viewer_live: bool) -> dict | None:
    """Require completed init recovery, fresh compositor and preserved app identities."""
    recoveries = numbers(raw, "WINDOW:RECOVERIES")
    if not recoveries or recoveries[-1] != generation - 1:
        return None
    faults = generation - 1
    if (numbers(raw, "WINDOW:FAULT_SLOT") != [4] * faults
            or numbers(raw, "WINDOW:FAULT_VECTOR") != [6] * faults
            or numbers(raw, "WINDOW:RESTART_GENERATION") != list(range(2, generation + 1))):
        raise ValueError("Recovery is not the requested compositor fault sequence")
    current = {}
    for role in ("MATERIAL", "CALCULATOR", "COMPOSITOR"):
        records = snapshots(raw, role)
        if not records:
            return None
        current[role] = records[-1]
    comp, material, viewer = (current[role] for role in ("COMPOSITOR", "MATERIAL", "CALCULATOR"))
    if comp["GENERATION"] != generation or material["SERVICE_GENERATION"] != generation:
        return None
    if (comp["PID"] in {previous[role]["PID"] for role in previous}
            or material["PID"] != previous["MATERIAL"]["PID"]
            or viewer["PID"] != previous["CALCULATOR"]["PID"]):
        raise ValueError("Recovery changed an app identity or reused a compositor identity")
    for role in ("MATERIAL", "CALCULATOR") if viewer_live else ("MATERIAL",):
        app = current[role]
        if app["SERVICE_GENERATION"] != generation or comp[role] != app["GEN"]:
            return None
        if any(app[field] == previous[role][field] for field in ("SURFACE_EPOCH", "INPUT_EPOCH")):
            raise ValueError("Recovery retained an old presentation epoch")
    if not viewer_live:
        if not clean_viewer_exit(raw, previous["CALCULATOR"]["PID"]):
            return None
        if viewer["SERVICE_GENERATION"] >= generation or comp["CALCULATOR"] != 0:
            raise ValueError("Ended viewer was reconstructed during group recovery")
    return current


def verify_recovery_disk(raw: bytes, previous: dict) -> dict:
    state = soak_check(raw, previous, [{"object": 0, "length": len(RECOVERY_TEXT),
                                        "content_sum": volume_disk.fnv(RECOVERY_TEXT)}])
    item = state["objects"][0]
    if (state["generation"] != 1 or item["revision"] != 1
            or bytes.fromhex(item["versions"][0]["content_hex"]) != RECOVERY_TEXT):
        raise ValueError("Surviving app did not persist the exact post-recovery input")
    return state


def turned_and_mirrored(rgba: bytes, size: tuple) -> list:
    """The picture turned right, then that one mirrored left to right, each with its size."""
    width, height = size
    rows = [[rgba[at:at + 4] for at in range(y * width * 4, (y + 1) * width * 4, 4)] for y in range(height)]
    right = [row[::-1] for row in zip(*rows)]
    mirrored = [row[::-1] for row in right]
    return [(b"".join(map(b"".join, picture)), (height, width)) for picture in (right, mirrored)]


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


def _run(*, timeout: int, bios_rom: Path, vga_rom: Path, escape: bool = False,
         recovery_after_close: bool = False) -> dict:
    if not 30 <= timeout <= 1800:
        raise ValueError("Timeout must be bounded 30..1800 seconds")
    private_path(BUILD)
    frozen = source_hash()
    manifest = validate_build(frozen)
    oracle = expected_body(FIXTURE.read_bytes(), FIXTURE_SIZE, PICTURE_BODY, BACKGROUND)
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
    initial_disk = soak_check((directory / "volume.img").read_bytes(), None, [])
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
                  kernel_feature=FEATURE, escape=escape, recovery_after_close=recovery_after_close,
                  app=app["name"], app_sha256=app["sha256"],
                  readonly_bytes=readonly_bytes(app["elf"]), readonly_budget=READONLY_BUDGET,
                  body=list(PICTURE_BODY), oracle_sha256=sha256(FIXTURE),
                  run_directory=build_reference(directory, BUILD),
                  command=[qemu.name, *command[1:]], qemu_sha256=sha256(qemu),
                  scope="Embedded fixture decoded and drawn by the ring-3 viewer in the calculator app slot; "
                        "no portal/object READ, storage, input-behaviour, recovery or accessibility claim.")
    if recovery_after_close:
        report["scope"] = ("Native probe: live viewer pause/rebind, Escape clean process exit, "
                           "compositor recovery with an ended slot, surviving Materiaal edit/save, "
                           "stopped-disk bytes and clean shutdown. No product, portal or accessibility acceptance.")
    start = time.monotonic()
    deadline = start + timeout
    process = control = None
    try:
        with (directory / "stderr.txt").open("xb") as stderr:
            process = subprocess.Popen(command, cwd=directory, env=env, stdin=subprocess.PIPE,
                                       stdout=subprocess.PIPE, stderr=stderr, bufsize=0)
            control = InputTimedQmp(process, deadline)

            def wait_for(label, predicate):
                while process.poll() is None and time.monotonic() < deadline:
                    result = predicate(serial(directory / "serial.txt"))
                    if result and time.monotonic() < deadline:
                        return result
                    time.sleep(0.1)
                raise TimeoutError(label)

            def key(*keys):
                control.command("send-key", {"keys": [{"type": "qcode", "data": k} for k in keys],
                                             "hold-time": 1})

            def shot(name):
                path = directory / (name + ".ppm")
                path.unlink(missing_ok=True)
                control.command("screendump", {"filename": path.name})
                return path, private_path(path, regular=True).read_bytes()

            while True:
                raw = serial(directory / "serial.txt")
                views = snapshots(raw, "CALCULATOR")  # Kernel labels the slot, here the viewer.
                comp = snapshots(raw, "COMPOSITOR")
                if views and comp and views[-1]["FRAMES"] >= 1 and comp[-1]["CALCULATOR"] == views[-1]["GEN"]:
                    path = directory / "viewer.ppm"
                    control.command("screendump", {"filename": path.name})
                    image = private_path(path, regular=True).read_bytes()
                    if crop(image, PICTURE_BODY) == oracle:
                        row = crop(image, BUTTONS_BODY)
                        if len({row[at:at + 3] for at in range(0, len(row), 3)}) < 8:
                            raise ValueError("The buttons below the picture are missing")
                        report.update(app_snapshot=views[-1], compositor_snapshot=comp[-1],
                                      frame_sha256=sha256(path), frame_seconds=time.monotonic() - start)
                        break
                if process.poll() is not None or time.monotonic() >= deadline:
                    raise TimeoutError("Viewer frame never matched the host oracle")
                time.sleep(0.2)
            def initial_state(raw):
                states = {role: snapshots(raw, role)
                          for role in ("MATERIAL", "CALCULATOR", "COMPOSITOR")}
                if not all(states.values()) or 31 not in numbers(raw, "WINDOW:INITMASK"):
                    return None
                current = {role: records[-1] for role, records in states.items()}
                comp = current["COMPOSITOR"]
                return (current if all(comp[role] == current[role]["GEN"]
                                       for role in ("MATERIAL", "CALCULATOR")) else None)

            initial = wait_for("Initial app frames did not complete before interaction", initial_state)
            previous = initial
            if recovery_after_close:
                key("f12")
                previous = wait_for("Live viewer never rebound to the replacement compositor",
                                    lambda raw: recovered_state(raw, initial, 2, viewer_live=True))

                def rebound_frame(_raw):
                    path, image = shot("viewer-rebound")
                    return path if crop(image, PICTURE_BODY) == oracle else None

                path = wait_for("Rebound viewer frame differs from its original image", rebound_frame)
                report.update(live_recovery=previous, rebound_frame_sha256=sha256(path))
            if escape:
                # F6 focuses the viewer; Escape ends the app, which init observes
                # through its existing typed process handle. No host kill is used.
                key("f6")
                while (snapshots(serial(directory / "serial.txt"), "COMPOSITOR") or [{}])[-1].get("FOCUSED") != 1:
                    if process.poll() is not None or time.monotonic() >= deadline:
                        raise TimeoutError("F6 did not focus the viewer slot")
                    time.sleep(0.2)
                changed = turned_and_mirrored(FIXTURE.read_bytes(), FIXTURE_SIZE)
                changed.append(turned_and_mirrored(*changed[-1])[0])
                for press, (rgba, size) in zip(("r", "h", "rotate_button"), changed, strict=True):
                    wanted = expected_body(rgba, size, PICTURE_BODY, BACKGROUND)
                    if wanted == oracle:
                        raise ValueError(f"Key {press} would show the same picture")

                    def turned_frame(_raw):
                        path, image = shot("viewer-" + press)
                        return path if crop(image, PICTURE_BODY) == wanted else None

                    if press == "rotate_button":
                        # Fit is already active. Reverse Tab skips it and focuses Rotate.
                        key("shift", "tab")
                        key("ret")
                    else:
                        key(press)
                    path = wait_for(f"Key {press} did not show the expected picture", turned_frame)
                    report[f"key_{press}_frame_sha256"] = sha256(path)
                    oracle = wanted
                key("esc")
                wait_for("Escape did not end the original viewer process cleanly",
                         lambda raw: clean_viewer_exit(raw, initial["CALCULATOR"]["PID"]))
                path = directory / "escaped.ppm"
                while True:
                    path.unlink(missing_ok=True)
                    control.command("screendump", {"filename": path.name})
                    if crop(private_path(path, regular=True).read_bytes(), PICTURE_BODY) != oracle:
                        break
                    if process.poll() is not None or time.monotonic() >= deadline:
                        raise TimeoutError("Escape left the viewer image on screen")
                    time.sleep(0.2)
                report["escape_frame_sha256"] = sha256(path)
            if recovery_after_close:
                key("f12")
                ended = wait_for("Compositor recovery failed with an already ended viewer",
                                 lambda raw: recovered_state(raw, previous, 3, viewer_live=False))
                report["ended_recovery"] = ended
                path, image = shot("viewer-stays-closed")
                if crop(image, PICTURE_BODY) == oracle:
                    raise ValueError("Recovered desktop repainted the closed viewer")
                report["ended_frame_sha256"] = sha256(path)
                # The remaining app must still handle real input and a native save.
                key("ret")
                for byte in RECOVERY_TEXT.decode("ascii"):
                    key(byte)
                key("ctrl", "s")

                def saved(raw):
                    material = (snapshots(raw, "MATERIAL") or [{}])[-1]
                    comp = (snapshots(raw, "COMPOSITOR") or [{}])[-1]
                    return (material if material.get("SERVICE_GENERATION") == 3
                            and material.get("PID") == initial["MATERIAL"]["PID"]
                            and material.get("SAVE_ACKS") == 1 and material.get("DIRTY") == 0
                            and material.get("SAVED_BYTES") == len(RECOVERY_TEXT)
                            and material.get("SAVED_SUM") == volume_disk.fnv(RECOVERY_TEXT)
                            and comp.get("GENERATION") == 3 and comp.get("MATERIAL") == material.get("GEN")
                            else None)

                report["surviving_app_save"] = wait_for("Materiaal did not save after viewer-close recovery", saved)
                path, _ = shot("surviving-app-saved")
                report["saved_frame_sha256"] = sha256(path)
            key("f10")
            process.wait(timeout=max(0.1, deadline - time.monotonic()))
            raw = serial(directory / "serial.txt")
            report["raw_qemu_exit"] = process.returncode
            if process.returncode != 33 or not raw.endswith(END):
                raise ValueError("Missing actual cleanup/normal exit")
            expected_faults = [4, 4] if recovery_after_close else []
            expected_restarts = [2] if recovery_after_close else [0]
            if (numbers(raw, "WINDOW:FAULT_SLOT") != expected_faults
                    or numbers(raw, "WINDOW:RESTARTS") != expected_restarts):
                raise ValueError("Unexpected fault or restart")
            if (numbers(raw, "WINDOW:LIVE_PROCESSES") != [0]
                    or numbers(raw, "WINDOW:LIVE_HANDLES") != [0]):
                raise ValueError("Session shutdown leaked processes or handles")
            if recovery_after_close:
                report["disk"] = verify_recovery_disk((directory / "volume.img").read_bytes(), initial_disk)
                report["disk_sha256"] = sha256(directory / "volume.img")
            if source_hash() != frozen or validate_build(frozen) != manifest:
                raise ValueError("Source or build changed during the run")
            report.update(passed=True, markers=[m.decode() for m in END.split()],
                          serial_sha256=sha256(directory / "serial.txt"))
    except Exception as error:
        report["error"] = report_error(error, build=BUILD)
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
            publish_json(directory / "qmp.json", control.trace)
            report["qmp_sha256"] = sha256(directory / "qmp.json")
            control.close()
        report["duration_s"] = time.monotonic() - start
        publish_json(directory / "result.json", report)
        publish_json(BUILD / "image-viewer-report.json", report)
    print(json.dumps({k: report.get(k) for k in ("passed", "raw_qemu_exit", "readonly_bytes", "error", "run_directory")}), flush=True)
    return report


def run(*, timeout: int, bios_rom: Path, vga_rom: Path, escape: bool = False,
        recovery_after_close: bool = False) -> dict:
    """Setup failures must replace an old top-level green report as well."""
    try:
        return _run(timeout=timeout, bios_rom=bios_rom, vga_rom=vga_rom,
                    escape=escape or recovery_after_close, recovery_after_close=recovery_after_close)
    except Exception as error:
        report = {"schema_version": 1, "passed": False, "smoke": True,
                  "raw_qemu_exit": None, "stage": "setup-or-reporting",
                  "error": report_error(error, build=BUILD)}
        publish_json(BUILD / "image-viewer-report.json", report)
        print(json.dumps(report), flush=True)
        return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--smoke", action="store_true", required=True, help="Open, draw, compare, F10")
    parser.add_argument("--escape", action="store_true", help="Focus the viewer, press Escape; require the image to leave the slot")
    parser.add_argument("--recovery-after-close", action="store_true",
                        help="Recover the live viewer, then Escape and recover the surviving desktop; includes --escape")
    parser.add_argument("--timeout", type=int, default=900)
    parser.add_argument("--bios-rom", type=Path, default=Path("/usr/share/seabios/bios-256k.bin"))
    parser.add_argument("--vga-rom", type=Path, default=Path("/usr/share/seabios/vgabios-stdvga.bin"))
    args = parser.parse_args()
    raise SystemExit(0 if run(timeout=args.timeout, bios_rom=args.bios_rom, vga_rom=args.vga_rom,
                             escape=args.escape, recovery_after_close=args.recovery_after_close)["passed"] else 1)
