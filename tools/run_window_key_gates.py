#!/usr/bin/env python3
"""The two gates of an unlock (kernel feature test-window-session-key-gates).

One start. The kernel acts as init and as the sign-in service, without a TPM, and works
with the real Key Service and the real project service (window_key_gates.rs). One run also
starts an ended app again (window_reopen.rs) and reports the time of that start, which has
the interrupts off. Every refusal is a check in the kernel, which stops the machine when
one fails."""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import re
import shutil
import uuid

from common import BUILD, environment, sha256, source_hash
from product_serial import normalise_serial
from run_fpu import load_json, private_path, publish_json
import run_window_session_net as net
import volume_disk as v

FEATURE = "test-window-session-key-gates"
RUNS = 25


def check(_case, serial: bytes, _evidence) -> tuple[bool, str | None]:
    """Every unlock in order, one opening for each that reached Gate 2, then the last line."""
    serial = normalise_serial(serial)
    failed = net.FAILURE.search(serial)
    if failed:
        return False, serial[failed.start():].splitlines()[0].decode(errors="replace")
    runs = [int(n) for n in re.findall(rb"WINDOW:GATES:RUN:([0-9]+)", serial)]
    opened = len(re.findall(rb"KEYS:OPEN:[0-9]+", serial))
    # Runs 1 to 20 without 3, and run 23.
    good = runs == list(range(RUNS)) and opened == 20 and b"WINDOW:GATES:PASS" in serial
    if good and b"WINDOW:STACK_ERASED:SLOT:" not in serial:
        return False, "the kernel did not check the stack of the Key Service"
    return good, None if good else f"runs {runs}, opened {opened}"


def boot_evidence(run: dict) -> dict:
    """Only known milestones and host observations, without guest payloads or the harness stop code."""
    lines = set(normalise_serial(run["serial"]).splitlines())
    markers = ("BOOT:EBS_OK", "KERNEL:ENTRY", "WINDOW:MANIFEST:PASS",
               "WINDOW:INIT:SNAPSHOT:BEGIN", "WINDOW:GATES:PASS")
    return dict(markers=[marker for marker in markers if marker.encode() in lines],
                alive_before_stop=run["alive"], settle_completed=run["settle_completed"],
                duration_s=run["duration_s"], qemu_exit=None if run["alive"] else run["returncode"])


def staged_artifacts(directory: Path) -> dict[str, str]:
    """Hash only the validated private boot inputs used by file=fat:esp."""
    directory = private_path(directory)
    snapshot = private_path(directory / "build-manifest.json", regular=True)
    net.check_esp(directory / "esp", load_json(snapshot))
    return {name: sha256(directory / name) for name in
            ("build-manifest.json", "esp/kernel.elf", "esp/EFI/BOOT/BOOTX64.EFI")}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--timeout", type=int, default=180)
    args = parser.parse_args()
    manifest = load_json(private_path(BUILD / "manifest.json", regular=True))
    if manifest.get("kernel_feature") != FEATURE or manifest.get("source_sha256") != source_hash():
        raise SystemExit(f"Build {FEATURE} from this source first")
    net.check_esp(BUILD / "esp", manifest)
    env = environment()
    qemu = Path(shutil.which("qemu-system-x86_64", path=env["PATH"]) or "missing")
    directory = private_path(BUILD / "run" / ("window-key-gates-" + uuid.uuid4().hex))
    directory.mkdir(parents=True)
    publish_json(directory / "build-manifest.json", manifest)
    snapshot_sha256 = sha256(private_path(directory / "build-manifest.json", regular=True))
    net.stage(directory, args.bios_rom, args.vga_rom)
    v.create_image(directory / "volume.img", "empty", v.VOLUME_SECTORS_V5)
    artifacts = staged_artifacts(directory)
    if artifacts["build-manifest.json"] != snapshot_sha256:
        raise ValueError("staged build manifest changed before launch")
    command = [*net.guest_command(qemu), "-nic", "none"]
    run = net.stopped_boot("key-gates", command, directory, env, args.timeout, check)
    passed, error = check(None, run["serial"], None)
    error = run["control_error"] or error
    if not error and not run["alive"]:
        error = f"QEMU ended by itself ({run['returncode']})"
    if not error and not run["settle_completed"]:
        error = "QEMU did not complete the live settle interval"
    try:
        unchanged = staged_artifacts(directory) == artifacts
    except (OSError, ValueError, KeyError, TypeError):
        unchanged = False
    if not unchanged and not error:
        error = "staged boot artifacts changed"
    report = dict(schema_version=1, boot=boot_evidence(run), passed=passed and not error, feature=FEATURE, error=error,
                  source_sha256=manifest["source_sha256"], staged_artifacts=artifacts, staged_unchanged=unchanged,
                  scope=__doc__.split("\n\n", 1)[1])
    parts = re.findall(rb"WINDOW:GATES:APP_US:([A-Z]+):([0-9]+)", normalise_serial(run["serial"]))
    report["app_start_us"] = {name.decode(): int(us) for name, us in parts}
    publish_json(BUILD / f"{FEATURE}-report.json", report)
    print(json.dumps({"passed": report["passed"], "error": error, "app_start_us": report["app_start_us"],
                      "boot": report["boot"], "run": directory.name}))
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
