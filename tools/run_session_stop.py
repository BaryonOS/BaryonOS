#!/usr/bin/env python3
"""Shut down the product session from the keyboard while its data disk is absent or refuses writes,
or its random-number device is absent (then with a firmware table over 64 KiB). Also: without the timer chip the start stops with a text.

Without one of these devices the first request stops the session. After a refused write the first one shows
a warning and the second one goes on. The kernel reports the refused write, so no gate can take
such a stop for a clean one."""
from __future__ import annotations

import argparse
import hashlib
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
from run_graphics import ppm
from run_net_link import LinkControl
from run_settings import MOTION_KEYS
import run_window_session_net as net
import volume_disk

DRIVE = "if=none,id=volume,format=raw,cache=writeback,file=volume.img"
REFUSING = ("if=none,id=volume,format=raw,cache=writeback,werror=report,rerror=report,file.driver=blkdebug,"
            "file.image.driver=file,file.image.filename=volume.img,"
            "file.inject-error.0.event=write_aio,file.inject-error.0.errno=5")
RANDOM = "rng-random,id=rng0,filename=/dev/urandom"
# How often F10 is needed, at least when that is more than once, and the failure records that a passing run must contain.
CASES = {"no-disk": (1, []), "no-random": (1, []), "write-fail": (2, [b"WINDOW:FAIL:DISK_REQUEST"]),
         "no-clock": (0, [b"M1:FAIL:NO_CLOCK_TICK"])}
# The picture of `require_tick` in kernel/src/m2/m3.rs. After a change of its text: look at screen.ppm first.
NO_CLOCK_TEXT = "8c978ebff6517b5a92bfce9e8689c8b3efb6d9275ac48e8452595224da4d4833"
# The picture of `stop_screen::power_off` before the write. After a change of its text: look at screen.ppm first.
LAST_PAGE = "5f3061c335f4b8930dd3ff130107ff08765be22e84107b795648a7cbff402666"
# Room for processors, memory and bridges makes the DSDT of QEMU larger than 64 KiB, as on many
# physical computers. A kernel that could not read such a table stayed on.
LARGE_TABLE = ["-smp", "1,maxcpus=255", "-m", "256M,slots=255,maxmem=32G",
               *(item for n in range(3) for item in ("-device", f"pci-bridge,id=wide{n},chassis_nr={n + 9},addr={n + 9}"))]
READY = b"WINDOW:INITMASK:00000000000000000255\n"
STOPS = b"WINDOW:EXIT_SLOT:"
SHOWN = re.compile(rb"^WINDOW:SETTINGS:SHOWN:", re.MULTILINE)
# The warning counts as read after it was on the screen for a second. A slow computer can need
# longer to draw it, so F10 is then pressed again.
READ_S = 5


def command_for(case: str, qemu: Path) -> list[str]:
    command = net.guest_command(qemu)
    if case == "no-clock":
        # The first restart pauses the machine, so the text is still there for the picture.
        command[command.index("-machine") + 1] += ",pit=off"
        at = command.index("isa-debug-exit,iobase=0xf4,iosize=0x04")
        del command[at - 1:at + 1]
        return [*command, "-no-shutdown", "-nic", "none", "-qmp", "unix:qmp.sock,server=on,wait=off"]
    at = command.index(RANDOM if case == "no-random" else DRIVE)
    if case == "no-disk":
        # The machine pauses instead of turning off, so the last picture is still there.
        command.append("-no-shutdown")
    if case == "no-random":
        command += LARGE_TABLE
    if case != "write-fail":
        del command[at - 1:at + 3]
    else:
        command[at] = REFUSING
    return [*command, "-nic", "none", "-qmp", "unix:qmp.sock,server=on,wait=off"]


def dsdt_size(memory: bytes) -> int:
    """The size of the largest DSDT with a right checksum; firmware leaves other copies of its name."""
    sizes = [0]
    for found in re.finditer(b"DSDT", memory):
        table = memory[found.start():found.start() + int.from_bytes(memory[found.end():found.end() + 4], "little")]
        if len(table) >= 36 and sum(table) % 256 == 0:
            sizes.append(len(table))
    return max(sizes)


def evaluate_no_clock(serial: bytes, picture: bytes) -> str | None:
    failures = [found.group() for found in net.FAILURE.finditer(serial)]
    if failures != CASES["no-clock"][1]:
        return f"failure records {failures}, expected {CASES['no-clock'][1]}"
    if b"WINDOW:INIT_PID:" in serial:
        return "a process started without a clock"
    text = hashlib.sha256(ppm(picture)[2]).hexdigest()
    return None if text == NO_CLOCK_TEXT else f"another picture on the screen: {text}"


def evaluate(case: str, serial: bytes, raw_exit: int | None, requests: int) -> str | None:
    """The first difference from an ordered stop, or None."""
    needed, records = CASES[case]
    failures = [found.group() for found in net.FAILURE.finditer(serial)]
    if failures != records:
        return f"failure records {failures}, expected {records}"
    lines = serial.split(b"\n")
    if lines.count(b"SYSTEM:LOCK:LOCKED") != 1:
        return "the keys were not erased once before the stop"
    if raw_exit != 0 or lines.count(b"WINDOW:CLEANUP:PASS") != 1 or lines.count(b"POWER:S5:WRITE") != 1:
        return f"no ordered power-off after {requests} requests (raw QEMU exit {raw_exit})"
    if not lines.index(b"SYSTEM:LOCK:LOCKED") < lines.index(b"WINDOW:CLEANUP:PASS") < lines.index(b"POWER:S5:WRITE"):
        return "the keys were not erased before the cleanup and the power-off"
    if requests < needed or requests > needed == 1:
        return f"the session stopped after {requests} requests, expected {needed}"
    return None


def desktop_open(picture: bytes) -> bool:
    """The middle of the taskbar shows text; before the desktop opens, nothing is there."""
    width, height, pixels = ppm(picture)
    return any(max(pixels[(row * width + width * 2 // 5) * 3:(row * width + width // 2) * 3]) > 150
               for row in range(height * 95 // 100, height * 99 // 100))


def drive(case: str, directory: Path, process, deadline: float) -> int:
    """Press the keys of the case; return how often F10 was pressed before the session stopped."""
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

    def desktop() -> bool:
        path = directory / "screen.ppm"
        qmp.command("screendump", {"filename": path.name})
        return desktop_open(path.read_bytes())

    qmp, private = LinkControl._connect(directory, process, deadline)
    try:
        if case == "no-clock":
            if not wait(lambda: b"SESSION:RESTART\n" in serial(), deadline):
                raise RuntimeError("the start did not stop")
            qmp.command("screendump", {"filename": "screen.ppm"})
            return 0
        if not wait(lambda: READY in serial() and desktop(), deadline):
            raise RuntimeError("the desktop did not open")
        if case == "write-fail":
            # The desktop shows the stored settings once, and again when the change is refused.
            for count, keys in ((2, MOTION_KEYS), (3, ("esc",))):
                if not wait(lambda: len(SHOWN.findall(serial())) >= count, deadline):
                    raise RuntimeError("the refused change was not shown")
                for key in keys:
                    net.press_drawn(qmp, directory, key)
        if case == "no-random":
            qmp.command("pmemsave", {"val": 0, "size": 256 << 20, "filename": "memory.bin"})
            size = dsdt_size((directory / "memory.bin").read_bytes())
            (directory / "memory.bin").unlink()
            if size <= 64 << 10:
                raise RuntimeError(f"the DSDT has only {size} bytes")
        once, request = CASES[case][0] == 1, 0
        while time.monotonic() < deadline and process.poll() is None:
            press("f10")
            request += 1
            if wait(lambda: STOPS in serial(), deadline if once else time.monotonic() + READ_S):
                break
        if case == "no-disk" and wait(
                lambda: qmp.command("query-status")["status"] == "shutdown", deadline):
            qmp.command("screendump", {"filename": "screen.ppm"})
            qmp.command("quit")
        wait(lambda: False, deadline)
        return request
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
                if case != "no-clock":
                    error = error or "the machine still ran at the end"
    serial = net.normalise_serial((directory / "serial.txt").read_bytes())
    if case == "no-clock":
        error = error or evaluate_no_clock(serial, (directory / "screen.ppm").read_bytes())
    else:
        error = error or evaluate(case, serial, process.returncode, requests)
        if case == "no-disk" and not error:
            text = hashlib.sha256(ppm((directory / "screen.ppm").read_bytes())[2]).hexdigest()
            error = None if text == LAST_PAGE else f"another last picture on the screen: {text}"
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
