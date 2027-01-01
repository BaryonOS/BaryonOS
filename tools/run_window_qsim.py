#!/usr/bin/env python3
"""FR-L04: run two local reference jobs through the native launcher.

Uses disposable media with no external NIC. Verify both L02 runs and guest
LOCK/S5 cleanup. Retain the launcher and result frames for visual review.
"""
from __future__ import annotations
import argparse
from pathlib import Path
import shutil
import stat
import subprocess
import time
import uuid

from common import BUILD, ROOT, environment, firmware, qemu_accel, qemu_machine, sha256, source_hash
from build_users import inspect_user
from evidence_paths import report_error
from run_fpu import private_path, publish, publish_json, load_json
from run_graphics import QmpPipe, ppm
from run_system import check_esp, check_image
import run_qsim_job
import run_window_session as window
import run_window_session_net as net
import volume_disk

FEATURE = "native-window-session-qsim"
# Setup exceptions can contain private paths. Only expose fixed guidance.
SETUP_HINTS = {
    "directory": "Check the writable run directory",
    "source": "Check the source tree and its fingerprint inputs",
    "build": f"Rebuild the unchanged {FEATURE} profile",
    "environment": "Check the QEMU environment",
    "qemu": "Check that qemu-system-x86_64 is on PATH",
    "firmware": "Check the OVMF code and variable template",
    "esp": "Check the staged EFI system partition against the build",
    "rom": "Check the BIOS and VGA ROM inputs",
    "volume": "Check creation of the disposable volume",
    "command": "Check the selected machine and accelerator",
    "launch": "Check QEMU execution permissions and launch prerequisites",
}
SERVICES_READY = "WINDOW:INITMASK:00000000000000000255"
SETTINGS_SHOWN = "WINDOW:SETTINGS:SHOWN:"  # Zero until the desktop shows what the service answered.
FORBIDDEN = ("FAIL", "PANIC", "WINDOW:FAULT_SLOT:", "WINDOW:RESTART_GENERATION:")
SERIAL_LIMIT = 4 * 1024 * 1024
FIELDS = ("DESKTOP", "SERVICE_CASES", "REPLIES", "REQUESTS", "MAX_WORK", "CANCELLATIONS",
          "DEADLINES", "COMPLETED", "PEAK_ARENA", "CALLER_CASES", "JOB_TICKS")


def validate_serial(text: str, status: int) -> list[dict]:
    window.check_keylock_shutdown(text.encode(), status, apps=True)
    if any(word in text for word in FORBIDDEN):
        raise ValueError("Guest failure during simulator run")
    lines = text.splitlines()
    positions = [i for i, line in enumerate(lines) if line.startswith("QSIMJOB:")]
    markers = [lines[i] for i in positions]
    if (len(markers) != 6 + 2 * len(FIELDS) or markers[0] != "QSIMJOB:MANIFEST:PASS"
            or markers[-1] != "QSIMJOB:CLEANUP:PASS"):
        raise ValueError("Missing or repeated local job evidence")
    if not (positions[2] < lines.index(SERVICES_READY) < positions[3]
            < positions[-3] < lines.index("SYSTEM:LOCK:LOCKED")
            < positions[-2] < positions[-1] < lines.index("WINDOW:CLEANUP:PASS")):
        raise ValueError("Jobs or cleanup outside the live desktop")
    # The eight roles, NET and three extra apps occupy PIDs 1 through 12.
    if (run_qsim_job.number(markers[1], "QSIMJOB:SERVICE_PID:") != 13
            or run_qsim_job.number(markers[2], "QSIMJOB:CLIENT_PID:") != 14
            or run_qsim_job.number(markers[-3], "QSIMJOB:SESSION_ALIVE_TICKS:") == 0
            or run_qsim_job.number(markers[-2], "QSIMJOB:CLEANUP_FRAMES:") == 0):
        raise ValueError("Missing simulator identity, session liveness or cleanup evidence")
    runs = []
    for case in range(2):
        at = 3 + case * len(FIELDS)
        counts = {name: run_qsim_job.number(markers[at + i], f"QSIMJOB:{name}:")
                  for i, name in enumerate(FIELDS)}
        if (counts["DESKTOP"] != case + 1 or counts["SERVICE_CASES"] != 15 or counts["CALLER_CASES"] != 15
                or counts["REQUESTS"] != 7 or counts["REPLIES"] != 7 or counts["COMPLETED"] != 2
                or counts["CANCELLATIONS"] != 1 or counts["DEADLINES"] != 1
                or not 0 < counts["JOB_TICKS"] < 4000
                or not 0 < counts["MAX_WORK"] <= 1_048_576 or not 0 < counts["PEAK_ARENA"] <= 65536):
            raise ValueError("Unexpected job identity, reference cases or resource evidence")
        runs.append(counts)
    return runs


def validate_build(frozen: str) -> dict:
    manifest = load_json(private_path(BUILD / "manifest.json", regular=True))
    if (manifest.get("kernel_feature"), manifest.get("loader_feature"), manifest.get("source_sha256"),
            manifest.get("source_fingerprint_version")) != (FEATURE, "desktop-mode", frozen, 3):
        raise ValueError(f"Build the unchanged {FEATURE} profile first")
    check_esp(BUILD / "esp", manifest)
    kernel = private_path(BUILD / "esp/kernel.elf", regular=True).read_bytes()
    desktop = manifest.get("materiaal", {})
    service = private_path(BUILD / "users/network-service/network-service.elf", regular=True)
    if ("network_client" in desktop
            or desktop.get("network_service") != {"sha256": sha256(service), "elf": inspect_user(service)}
            or service.read_bytes() not in kernel):
        raise ValueError("Wrong network service identity or embedding for the simulator desktop")
    apps = desktop.get("apps", [])
    names = window.NAMES | {"installer-service", "image-viewer-app", "table-editor-app", "diagnostics-help-app"}
    if {a["name"] for a in apps} != names or len(apps) != len(names):
        raise ValueError("Wrong native app set")
    for app in apps:
        path = private_path(BUILD / "users/materiaal" / (app["name"] + ".elf"), regular=True)
        if app != {"name": app["name"], "sha256": sha256(path), "elf": inspect_user(path)} or path.read_bytes() not in kernel:
            raise ValueError("Native app identity/embedding differs")
    job = private_path(BUILD / "users/qsim-job/qsim-job-native.elf", regular=True)
    artifact = load_json(private_path(BUILD / "users/qsim-job/build-report.json", regular=True))
    if (artifact.get("passed") is not True or artifact.get("source_sha256") != run_qsim_job.builder().sources()
            or sha256(job) != artifact.get("binary_sha256") or job.read_bytes() not in kernel):
        raise ValueError("Selected qsim job ELF is not the gated artifact bound into the kernel")
    return manifest


def serial(path: Path, *, live: bool = False) -> str:
    if not path.exists():
        return ""
    path = private_path(path, regular=True)
    if path.stat().st_size > SERIAL_LIMIT:
        raise ValueError("Oversized native serial")
    data = path.read_bytes()
    try:
        return data.decode("utf-8", "strict")
    except UnicodeDecodeError as error:
        # While QEMU still writes, a poll may end inside one character: drop only
        # that truncated tail. Invalid bytes, and the final read, stay strict.
        if not live or error.end != len(data) or error.reason != "unexpected end of data":
            raise
        return data[:error.start].decode("utf-8", "strict")


def settled(sample, deadline: float, pause: float = 1.0) -> bytes:
    """Sample until two consecutive samples are equal; a row that keeps changing is an error."""
    previous = sample()
    while time.monotonic() < deadline:
        time.sleep(pause)
        current = sample()
        if current == previous:
            return current
        previous = current
    raise TimeoutError("Result pixels kept changing")


def run(*, timeout: int, bios_rom: Path, vga_rom: Path) -> dict:
    private_path(BUILD).mkdir(parents=True, exist_ok=True)
    latest = private_path(BUILD / "native-window-qsim-result.json")
    latest.unlink(missing_ok=True)
    report = {"schema_version": 1, "passed": False, "kernel_feature": FEATURE,
              "source_fingerprint_version": 3,
              "scope": "Two local L02 jobs from the five-app session. No external NIC or physical QPU."}
    start = time.monotonic()
    process = control = directory = None
    stage = "directory"
    try:
        attempt = private_path(BUILD / "run" / ("window-qsim-" + uuid.uuid4().hex))
        attempt.mkdir(parents=True)
        directory = attempt
        # The window-session proof locator resolves this path from the checkout.
        report["run_directory"] = directory.relative_to(ROOT).as_posix()
        stage = "source"
        frozen = source_hash()
        report["source_sha256"] = frozen
        stage = "build"
        manifest = validate_build(frozen)
        stage = "environment"
        env = environment()
        stage = "qemu"
        qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
        if qemu is None:
            raise FileNotFoundError("qemu-system-x86_64")
        stage = "firmware"
        code, variables = firmware()
        stage = "esp"
        shutil.copytree(BUILD / "esp", directory / "esp")
        check_esp(directory / "esp", manifest)
        stage = "rom"
        for original, name, limit in ((code, "OVMF_CODE.fd", 16 << 20), (variables, "OVMF_VARS.fd", 16 << 20),
                                      (bios_rom, "bios-256k.bin", 1 << 20), (vga_rom, "VGA.rom", 1 << 20)):
            info = original.lstat()
            if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or not 0 < info.st_size <= limit:
                raise ValueError("Invalid external firmware/ROM")
            publish(directory / name, original.read_bytes())
        stage = "volume"
        # A fresh disposable volume image; never a host disk.
        volume_disk.create_image(directory / "volume.img", "empty", volume_disk.scope_for(FEATURE))
        check_image(directory / "volume.img")
        stage = "command"
        # The same machine and device contract as run_window_session.py.
        command = [str(qemu), "-L", ".", "-machine", qemu_machine(), "-accel", qemu_accel(), "-cpu", "qemu64", "-smp", "1", "-m", "256M",
                   "-nodefaults", "-display", "none", "-monitor", "none", "-serial", "file:serial.txt", "-nic", "none", "-no-reboot",
                   "-device", "VGA,vgamem_mb=16,romfile=VGA.rom", "-qmp", "stdio",
                   "-drive", "if=pflash,unit=0,format=raw,readonly=on,file=OVMF_CODE.fd",
                   "-drive", "if=pflash,unit=1,format=raw,file=OVMF_VARS.fd",
                   "-drive", "if=virtio,index=0,format=raw,readonly=on,file=fat:esp",
                   "-object", "rng-random,id=rng0,filename=/dev/urandom", "-device", "virtio-rng-pci,rng=rng0,id=rng,addr=0x6,disable-legacy=on,max-bytes=1048576,period=1000",
                   "-drive", "if=none,id=volume,format=raw,cache=writeback,file=volume.img",
                   "-device", "virtio-blk-pci,drive=volume,id=volblk,addr=0x5,disable-legacy=on,num-queues=1,queue-size=8,serial=NOS-SYSTEM-TEST"]
        report["command"] = [Path(qemu).name, *command[1:]]
        stage = "launch"
        deadline = time.monotonic() + timeout
        with (directory / "stderr.txt").open("xb") as stderr:
            process = subprocess.Popen(command, cwd=directory, env=env, stdin=subprocess.PIPE,
                                       stdout=subprocess.PIPE, stderr=stderr, bufsize=0)
            stage = "guest"
            control = QmpPipe(process, deadline)

            def wait_for(marker: str, report: bool = False):
                while True:
                    # Sample exit before reading: a marker written just before exit is still seen.
                    done = process.poll() is not None or time.monotonic() >= deadline
                    text = serial(directory / "serial.txt", live=True)
                    if any(word in text for word in FORBIDDEN):
                        raise ValueError("Guest reported a failure")
                    lines = text.splitlines()
                    if (any(line.startswith(marker) and line[len(marker):].strip("0") for line in lines)
                            if report else marker in lines):
                        return text
                    if done:
                        raise TimeoutError(f"Missing {marker}")
                    time.sleep(0.1)

            def key(chord: str):
                control.command("send-key", {"keys": [{"type": "qcode", "data": one} for one in chord.split("+")],
                                             "hold-time": 80})

            def screen() -> bytes:
                control.command("screendump", {"filename": "screen.ppm"})
                return private_path(directory / "screen.ppm", regular=True).read_bytes()

            def capture(name: str):
                path = directory / (name + ".ppm")
                control.command("screendump", {"filename": path.name})
                width, height, pixels = ppm(private_path(path, regular=True).read_bytes())
                if (width, height) != (1280, 720):
                    raise ValueError("Unexpected display geometry")
                report[name] = sha256(path)
                # The launcher hint and result occupy the same row, away from clocks.
                return b"".join(pixels[(y * width + 220) * 3:(y * width + 710) * 3] for y in range(150, 189))

            wait_for(SERVICES_READY)
            # The services are ready before the desktop is drawn, and a slow machine stops for
            # seconds between two parts of one screen.
            wait_for(SETTINGS_SHOWN, report=True)
            settled(screen, deadline, pause=2.5)
            for chord in ("meta_l+a", *["down"] * 5):
                net.press_drawn(control, directory, chord)
            before = settled(lambda: capture("selected"), deadline)
            if "QSIMJOB:DESKTOP:" in serial(directory / "serial.txt", live=True):
                raise ValueError("Result before the first user action")
            results = []
            for number in (1, 2):
                key("ret")
                wait_for(f"QSIMJOB:DESKTOP:{number:020d}")
                # The guest prints this marker only after the desktop has drawn the result.
                results.append(settled(lambda: capture(f"result-{number}"), deadline))
            if results[0] == before or results[0] != results[1]:
                raise ValueError("Missing or inconsistent repeated result pixels")
            net.press_drawn(control, directory, "esc")
            key("f10")
            process.wait(timeout=max(0.1, deadline - time.monotonic()))
        report["raw_qemu_exit"] = process.returncode
        report["observed"] = validate_serial(serial(directory / "serial.txt"), process.returncode)
        if source_hash() != frozen or validate_build(frozen) != manifest:
            raise ValueError("Source/build changed during run")
        report["passed"] = True
    except Exception as error:
        report["error_stage"] = stage
        if stage == "guest":
            report["error"] = report_error(error, build=BUILD)
        else:
            detail = SETUP_HINTS.get(stage, "Check the setup prerequisites")
            report["error"] = f"{type(error).__name__}: {detail}"
    finally:
        if control is not None:
            control.close()
        if process is not None and process.poll() is None:
            process.kill()
            process.wait()
        report["seconds"] = time.monotonic() - start
        if directory is not None:
            publish_json(directory / "result.json", report)
        publish_json(latest, report)
    print(f"Native window-session qsim accepted={report['passed']}")
    if "error" in report:
        print(report["error_stage"], report["error"])
    return report


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--timeout", type=int, default=600)
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    args = parser.parse_args()
    if not 0 < args.timeout <= window.MAX_TIMEOUT_BY_SCALE[1]:
        raise SystemExit("Timeout outside the window-session harness bound")
    return 0 if run(timeout=args.timeout, bios_rom=args.bios_rom, vga_rom=args.vga_rom)["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
