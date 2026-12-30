#!/usr/bin/env python3
"""Start the desktop on a machine whose timer chip gives no interrupts (#2287).

Build one of two images first. In `test-window-session-net-second-clock` the kernel sends itself a
false interrupt after each tick and reports its time every ten seconds; this tool compares that with
the clock of the host. The product image, `native-window-session-net`, must only open the desktop. It
takes the second clock only on a processor whose counter runs at a constant rate, and QEMU has that
only with KVM."""
from __future__ import annotations

import argparse
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import re
import shutil
import subprocess
import time
import uuid

from common import BUILD, qemu_accel, sha256, source_hash
from run_fpu import load_json, private_path, publish_json
import run_window_session_net as net
import volume_disk

PRODUCT, TEST = "native-window-session-net", "test-window-session-net-second-clock"
# What the machine leaves out, and whether the registers of the timer are processor registers.
CASES = {"no-timer": (",pit=off", "-x2apic"), "no-controller": (",pic=off", "-x2apic"),
         "neither": (",pit=off,pic=off", "+x2apic")}
# The start of USB waits for the firmware, so it needs a clock too.
USB = ["-device", "intel-iommu,intremap=off", "-device", "qemu-xhci,id=usb,bus=pcie.0,addr=0x1c",
       "-device", "usb-kbd,bus=usb.0"]
KEYBOARD = b"USB:READY\n"
READY = b"WINDOW:INITMASK:00000000000000000255\n"
STARTED = b"CLOCK:SECOND\n"
TIME = re.compile(rb"^TEST:SECOND_CLOCK:(\d{20}):(\d{20})$", re.MULTILINE)
TICKS_PER_S = 100
# The runner sees a report only when it looks; a busy host can delay that.
LATE_S = 0.3
WRONG = 0.01


def command_for(case: str, qemu: Path) -> list[str]:
    command = net.guest_command(qemu)
    machine, registers = CASES[case]
    if qemu_accel() == "kvm" and "pic=off" in machine:
        # Otherwise KVM brings its own controller, whatever QEMU leaves out.
        machine += ",kernel-irqchip=split"
    command[command.index("-machine") + 1] += machine
    # KVM shows the constant rate only on request, because such a machine cannot move to another host.
    cpu = f"host,migratable=no,+invtsc,{registers}" if qemu_accel() == "kvm" else f"qemu64,{registers}"
    command[command.index("-cpu") + 1] = cpu
    return [*command, "-nic", "none", *USB]


def evaluate(serial: bytes, seen: list[tuple[float, int, int]], reports: int) -> str | None:
    """The first difference from a desktop on the second clock, or None. `seen` holds for each
    report the time of the host, the ticks and the wakes without a tick."""
    failure = net.FAILURE.search(serial)
    if failure:
        return f"failure record {failure.group()}"
    if serial.count(STARTED) != 1:
        return "the second clock did not start once"
    if READY not in serial:
        return "the desktop did not open"
    if KEYBOARD not in serial:
        return "the USB keyboard does not work"
    if len(seen) < reports:
        return f"{len(seen)} reports of the time, expected {reports}"
    if not reports:
        return None
    (began, first, few), (ended, last, many) = seen[0], seen[-1]
    kernel, host = (last - first) / TICKS_PER_S, ended - began
    if abs(kernel - host) > host * WRONG + LATE_S:
        return f"the kernel counted {kernel:.2f} s in {host:.2f} s"
    # Each tick was followed by a false interrupt; two that come together are one wake.
    if (many - few) * 10 < (last - first) * 9:
        return f"{many - few} false interrupts in {last - first} ticks"
    return None


def run(case: str, seconds: int, timeout: int, bios_rom: Path, vga_rom: Path) -> dict:
    private_path(BUILD)
    frozen = source_hash()
    manifest = load_json(private_path(BUILD / "manifest.json", regular=True))
    feature = manifest.get("kernel_feature")
    if feature not in (PRODUCT, TEST) or manifest.get("source_sha256") != frozen:
        raise ValueError(f"Build {PRODUCT} or {TEST} from this source first")
    reports = max(2, seconds // 10 + 1) if feature == TEST else 0
    env = net.environment()
    qemu = Path(shutil.which("qemu-system-x86_64", path=env["PATH"]) or "missing")
    directory = private_path(BUILD / "run" / f"second-clock-{uuid.uuid4().hex}")
    directory.mkdir(parents=True)
    net.stage(directory, bios_rom, vga_rom)
    volume_disk.create_image(directory / "volume.img", "empty", volume_disk.scope_for(feature))
    command = command_for(case, qemu)
    log = directory / "serial.txt"
    seen: list[tuple[float, int, int]] = []
    start, serial = time.monotonic(), b""
    with (directory / "stderr.txt").open("xb") as stderr:
        process = subprocess.Popen(command, cwd=directory, env=env, stdin=subprocess.DEVNULL,
                                   stdout=subprocess.DEVNULL, stderr=stderr)
        try:
            while process.poll() is None and time.monotonic() - start < timeout:
                serial = net.normalise_serial(log.read_bytes()) if log.exists() else b""
                now = time.monotonic() - start
                seen += [(now, int(ticks), int(false)) for ticks, false in TIME.findall(serial)[len(seen):]]
                if READY in serial and KEYBOARD in serial and len(seen) >= reports:
                    break
                time.sleep(0.02 if seconds < 600 else 0.1)
        finally:
            if process.poll() is None:
                process.kill()
            process.wait()
    error = evaluate(serial, seen, reports)
    report = dict(schema_version=1, passed=error is None, error=error, case=case, feature=feature,
                  accel=qemu_accel(), reports=[seen[0], seen[-1]] if seen else [],
                  scope="disposable data disk; no hardware", source_sha256=frozen, qemu_sha256=sha256(qemu),
                  command=[qemu.name, *command[1:]], run_directory=net.build_reference(directory, BUILD),
                  duration_s=round(time.monotonic() - start, 3))
    publish_json(BUILD / f"second-clock-{'product-' if feature == PRODUCT else ''}{case}.json", report)
    print(json.dumps({key: report[key] for key in ("case", "feature", "accel", "passed", "error", "reports",
                                                   "duration_s")}), flush=True)
    return report


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--timeout", type=int, default=240)
    parser.add_argument("--seconds", type=int, default=20, help="how long to compare the clocks")
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--case", choices=tuple(CASES), action="append", help="default: every case, together")
    args = parser.parse_args()
    timeout = args.timeout + args.seconds
    with ThreadPoolExecutor(len(CASES)) as pool:
        reports = list(pool.map(lambda case: run(case, args.seconds, timeout, args.bios_rom, args.vga_rom),
                                args.case or CASES))
    return 0 if all(report["passed"] for report in reports) else 1


if __name__ == "__main__":
    raise SystemExit(main())
