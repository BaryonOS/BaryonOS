#!/usr/bin/env python3
"""FR-L04: the L02 qsim job inside the product window session, disposable media only.

Boots native-window-session-qsim, waits until the job has ended and the
kernel has observed the session's init and compositor still scheduled after
it, then shuts the session down with F10. Acceptance needs the window
session's own cleanup markers, the unchanged L02 job markers and raw QEMU
exit 33. Serial markers are observations, not pixel or UI acceptance.
"""
from __future__ import annotations
import argparse
from pathlib import Path
import shutil
import stat
import subprocess
import time
import uuid

from common import BUILD, environment, firmware, qemu_accel, qemu_machine, sha256, source_hash
from build_users import inspect_user
from run_fpu import private_path, publish, publish_json, load_json
from run_graphics import QmpPipe
from run_system import check_esp, check_image
import run_qsim_job
import run_window_session as window
import volume_disk

FEATURE = "native-window-session-qsim"
JOB_CASES = run_qsim_job.CASES
JOB_END = ("QSIMJOB:CLEANUP:PASS", "QSIMJOB:PASS", "QSIMJOB:SESSION:ALIVE")
SESSION_END = ("WINDOW:CLEANUP:PASS", "WINDOW:CASE:PASS", "M1:PASS")
SERVICES_READY = "WINDOW:INITMASK:00000000000000000031"
# A job-only failure, a lost job process or any session fault/restart fails the case.
FORBIDDEN = ("FAIL", "PANIC", "QSIMJOB:LEFT_SLOT:", "WINDOW:FAULT_SLOT:", "WINDOW:RESTART_GENERATION:")
JOB_TIMEOUT_TICKS = 4000
SERIAL_LIMIT = 4 * 1024 * 1024


def validate_serial(text: str) -> dict:
    """Check marker order and job evidence of one complete run; raise on any gap."""
    for word in FORBIDDEN:
        if word in text:
            raise ValueError(f"Forbidden marker: {word}")
    lines = text.splitlines()

    def single(marker: str) -> int:
        found = [i for i, line in enumerate(lines) if line == marker]
        if len(found) != 1:
            raise ValueError(f"Marker must occur exactly once: {marker}")
        return found[0]

    def field(label: str) -> tuple[int, int]:
        found = [(i, line) for i, line in enumerate(lines) if line.startswith(label)]
        if len(found) != 1:
            raise ValueError(f"Field must occur exactly once: {label}")
        return found[0][0], run_qsim_job.number(found[0][1], label)

    order = [single("WINDOW:MANIFEST:PASS"), single("QSIMJOB:MANIFEST:PASS")]
    labels = ("QSIMJOB:SERVICE_PID:", "QSIMJOB:CLIENT_PID:", "QSIMJOB:SERVICE_MAX_WORK:",
              "QSIMJOB:SERVICE_PEAK_ARENA:", "QSIMJOB:JOB_TICKS:")
    positions, values = zip(*(field(label) for label in labels))
    if list(positions) != list(range(positions[0], positions[0] + len(labels))):
        raise ValueError("Job evidence fields are not one contiguous block")
    cases = [single(marker) for marker in JOB_CASES]
    if cases != list(range(positions[-1] + 1, positions[-1] + 1 + len(JOB_CASES))):
        raise ValueError("Missing/reordered qsim job cases")
    frames_at, cleanup_frames = field("QSIMJOB:CLEANUP_FRAMES:")
    alive_at, alive_ticks = field("QSIMJOB:SESSION_ALIVE_TICKS:")
    end = [single(marker) for marker in JOB_END]
    if cases[-1] + 1 != frames_at or frames_at + 1 != end[0] or end[1] != end[0] + 1 or alive_at + 1 != end[2]:
        raise ValueError("Missing qsim job cleanup/alive sequence")
    order += [positions[0], cases[0], frames_at, *end]
    if tuple(lines[-len(SESSION_END):]) != SESSION_END:
        raise ValueError("Session did not end with its own cleanup markers")
    # Exactly one session end: job lines after an earlier end cannot hide.
    order.append(single(SESSION_END[0]))
    if order != sorted(order):
        raise ValueError("Job ended after the session or before its manifest")
    if SERVICES_READY not in lines[:order[-1]]:
        raise ValueError("Session services never became ready")
    service, client, max_work, peak_arena, job_ticks = values
    # Window roles take PIDs 1..8; the job service and caller are spawned next.
    if (service, client) != (9, 10):
        raise ValueError("Unexpected job process identities")
    if min(max_work, peak_arena, job_ticks, cleanup_frames, alive_ticks) == 0:
        raise ValueError("Missing runtime/resource evidence")
    if peak_arena > 65536 or job_ticks >= JOB_TIMEOUT_TICKS:
        raise ValueError("Job quota or deadline exceeded")
    return {"service_pid": service, "client_pid": client, "max_work": max_work,
            "peak_arena": peak_arena, "job_ticks": job_ticks, "cleanup_frames": cleanup_frames,
            "session_alive_ticks": alive_ticks}


def validate_build(frozen: str) -> dict:
    manifest = load_json(private_path(BUILD / "manifest.json", regular=True))
    if (manifest.get("kernel_feature"), manifest.get("loader_feature"), manifest.get("source_sha256"),
            manifest.get("source_fingerprint_version")) != (FEATURE, "desktop-mode", frozen, 3):
        raise ValueError(f"Build the unchanged {FEATURE} profile first")
    check_esp(BUILD / "esp", manifest)
    kernel = private_path(BUILD / "esp/kernel.elf", regular=True).read_bytes()
    apps = manifest.get("materiaal", {}).get("apps", [])
    if {a["name"] for a in apps} != window.NAMES or len(apps) != len(window.NAMES):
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


def run(*, timeout: int, bios_rom: Path, vga_rom: Path) -> dict:
    private_path(BUILD)
    # A run that fails before it publishes must not leave an older pass in place.
    private_path(BUILD / "native-window-qsim-result.json").unlink(missing_ok=True)
    frozen = source_hash()
    manifest = validate_build(frozen)
    env = environment()
    qemu = Path(shutil.which("qemu-system-x86_64", path=env["PATH"]) or "missing")
    code, variables = firmware()
    directory = private_path(BUILD / "run" / ("window-qsim-" + uuid.uuid4().hex))
    directory.mkdir(parents=True)
    shutil.copytree(BUILD / "esp", directory / "esp")
    check_esp(directory / "esp", manifest)
    for original, name, limit in ((code, "OVMF_CODE.fd", 16 << 20), (variables, "OVMF_VARS.fd", 16 << 20),
                                  (bios_rom, "bios-256k.bin", 1 << 20), (vga_rom, "VGA.rom", 1 << 20)):
        info = original.lstat()
        if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or not 0 < info.st_size <= limit:
            raise ValueError("Invalid external firmware/ROM")
        publish(directory / name, original.read_bytes())
    # A fresh disposable volume image; never a host disk.
    volume_disk.create_image(directory / "volume.img", "empty")
    check_image(directory / "volume.img")
    # The same machine and device contract as run_window_session.py.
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
    report = {"schema_version": 1, "passed": False, "kernel_feature": FEATURE, "source_sha256": frozen,
              "source_fingerprint_version": 3, "command": command, "run_directory": str(directory),
              "scope": "FR-L04 L02 qsim job (reference circuits, cancel, work budget, cleanup) as two extra "
                       "ring-3 processes in the product window session; session alive after the job and "
                       "its own F10 cleanup. No UI launcher, pixel or physical-hardware claim."}
    start = time.monotonic()
    deadline = start + timeout
    process = None
    try:
        with (directory / "stderr.txt").open("xb") as stderr:
            process = subprocess.Popen(command, cwd=directory, env=env, stdin=subprocess.PIPE,
                                       stdout=subprocess.PIPE, stderr=stderr, bufsize=0)
            control = QmpPipe(process, deadline)
            while True:
                text = serial(directory / "serial.txt", live=True)
                if any(word in text for word in FORBIDDEN):
                    raise ValueError("Failure marker before shutdown")
                lines = text.splitlines()
                if "QSIMJOB:SESSION:ALIVE" in lines and SERVICES_READY in lines:
                    break
                if process.poll() is not None or time.monotonic() >= deadline:
                    raise TimeoutError("Job end or session liveness not observed")
                time.sleep(0.05)
            report["alive_observed_s"] = time.monotonic() - start
            # F10 is the session's own shutdown route; init then ends the session.
            control.command("send-key", {"keys": [{"type": "qcode", "data": "f10"}], "hold-time": 1})
            process.wait(timeout=max(0.1, deadline - time.monotonic()))
        report["raw_qemu_exit"] = process.returncode
        text = serial(directory / "serial.txt")
        if process.returncode != 33:
            raise ValueError("Raw QEMU exit is not 33")
        report["observed"] = validate_serial(text)
        if source_hash() != frozen or validate_build(frozen) != manifest:
            raise ValueError("Source/build changed during run")
        report["passed"] = True
    except Exception as error:
        report["error"] = f"{type(error).__name__}: {error}"
    finally:
        if process is not None and process.poll() is None:
            process.kill()
            process.wait()
        report["seconds"] = time.monotonic() - start
        publish_json(directory / "result.json", report)
        publish_json(BUILD / "native-window-qsim-result.json", report)
    print(f"Native window-session qsim accepted={report['passed']}")
    if "error" in report:
        print(report["error"])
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
