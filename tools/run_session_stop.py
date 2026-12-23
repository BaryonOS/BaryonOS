#!/usr/bin/env python3
"""Shut down the product session from the keyboard while its data disk is absent or refuses writes.

After a refused write the first request shows a notice and the second one goes on. The kernel
reports the refused write, so no gate can take such a stop for a clean one."""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import time
import uuid

from common import BUILD, sha256, source_hash
from run_fpu import private_path, publish_json
from run_net_link import LinkControl
from run_settings import MOTION_KEYS
import run_window_session_net as net
import volume_disk

DRIVE = "if=none,id=volume,format=raw,cache=writeback,file=volume.img"
REFUSING = ("if=none,id=volume,format=raw,cache=writeback,werror=report,rerror=report,file.driver=blkdebug,"
            "file.image.driver=file,file.image.filename=volume.img,"
            "file.inject-error.0.event=write_aio,file.inject-error.0.errno=5")
# The failure records that a passing run must contain.
CASES = {"no-disk": [], "write-fail": [b"WINDOW:FAIL:DISK_REQUEST"]}
READY = b"WINDOW:INITMASK:00000000000000000031\n"
SHOWN = re.compile(rb"^WINDOW:SETTINGS:SHOWN:", re.MULTILINE)
RETRY_S = 10


def command_for(case: str, qemu: Path) -> list[str]:
    command = net.guest_command(qemu)
    at = command.index(DRIVE)
    if case == "no-disk":
        del command[at - 1:at + 3]
    else:
        command[at] = REFUSING
    return [*command, "-nic", "none", "-qmp", "unix:qmp.sock,server=on,wait=off"]


def evaluate(case: str, serial: bytes, raw_exit: int | None, requests: int) -> str | None:
    """The first difference from an ordered stop, or None."""
    failures = [found.group() for found in net.FAILURE.finditer(serial)]
    if failures != CASES[case]:
        return f"failure records {failures}, expected {CASES[case]}"
    lines = serial.split(b"\n")
    if raw_exit != 0 or lines.count(b"WINDOW:CLEANUP:PASS") != 1 or lines.count(b"POWER:S5:WRITE") != 1:
        return f"no ordered power-off after {requests} requests (raw QEMU exit {raw_exit})"
    if case == "write-fail" and requests < 2:
        return "the session stopped without showing that a change may be lost"
    return None


def drive(case: str, directory: Path, process, deadline: float) -> int:
    """Press the keys of the case; return how often F10 was needed."""
    def serial() -> bytes:
        path = directory / "serial.txt"
        return net.normalise_serial(path.read_bytes()) if path.exists() else b""

    def wait(condition, until: float) -> bool:
        while not condition():
            if process.poll() is not None or time.monotonic() >= until:
                return False
            time.sleep(0.25)
        return True

    def press(key: str) -> None:
        qmp.command("send-key", {"keys": [{"type": "qcode", "data": key}], "hold-time": 30})
        time.sleep(0.2)

    qmp, private = LinkControl._connect(directory, process, deadline)
    try:
        if not wait(lambda: READY in serial(), deadline):
            raise RuntimeError("the session did not become ready")
        if case == "write-fail":
            # The desktop shows the stored settings once, and again when the change is refused.
            for count, keys in ((2, MOTION_KEYS), (3, ("esc",))):
                if not wait(lambda: len(SHOWN.findall(serial())) >= count, deadline):
                    raise RuntimeError("the refused change was not shown")
                for key in keys:
                    press(key)
        requests = 0
        while process.poll() is None and time.monotonic() < deadline:
            press("f10")
            requests += 1
            wait(lambda: False, min(deadline, time.monotonic() + RETRY_S))
        return requests
    finally:
        qmp.close()
        os.close(private)


def run(case: str, timeout: int, bios_rom: Path, vga_rom: Path) -> dict:
    private_path(BUILD)
    frozen = source_hash()
    feature = net.validate_build(frozen)["kernel_feature"]
    env = net.environment()
    qemu = Path(shutil.which("qemu-system-x86_64", path=env["PATH"]) or "missing")
    directory = private_path(BUILD / "run" / f"session-stop-{uuid.uuid4().hex}")
    directory.mkdir(parents=True)
    net.stage(directory, bios_rom, vga_rom)
    volume_disk.create_image(directory / "volume.img", "empty", volume_disk.scope_for(feature))
    command = command_for(case, qemu)
    start, requests, error = time.monotonic(), 0, None
    with (directory / "stderr.txt").open("xb") as stderr:
        process = subprocess.Popen(command, cwd=directory, env=env, stdin=subprocess.DEVNULL,
                                   stdout=subprocess.DEVNULL, stderr=stderr)
        try:
            requests = drive(case, directory, process, start + timeout)
        except (OSError, RuntimeError, ValueError) as problem:
            error = net.report_error(problem, build=BUILD)
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()
                error = error or "the machine still ran at the end"
    serial = net.normalise_serial((directory / "serial.txt").read_bytes())
    error = error or evaluate(case, serial, process.returncode, requests)
    report = dict(schema_version=1, passed=error is None, error=error, case=case, feature=feature, requests=requests,
                  scope="product image, disposable data disk, keyboard input over QMP; no hardware",
                  source_sha256=frozen, qemu_sha256=sha256(qemu), command=[qemu.name, *command[1:]],
                  run_directory=net.build_reference(directory, BUILD), raw_qemu_exit=process.returncode,
                  duration_s=round(time.monotonic() - start, 3))
    publish_json(BUILD / f"session-stop-{case}.json", report)
    print(json.dumps({key: report[key] for key in ("case", "passed", "error", "requests", "raw_qemu_exit",
                                                   "duration_s")}), flush=True)
    return report


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--timeout", type=int, default=240)
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--case", choices=tuple(CASES), action="append", help="default: every case")
    args = parser.parse_args()
    reports = [run(case, args.timeout, args.bios_rom, args.vga_rom) for case in args.case or CASES]
    return 0 if all(report["passed"] for report in reports) else 1


if __name__ == "__main__":
    raise SystemExit(main())
