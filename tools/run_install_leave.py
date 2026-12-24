#!/usr/bin/env python3
"""Leave the installation plan with "Not now, shut down": nothing was written.

The medium starts beside an empty disk. A person leaves the plan at once (`plan`) or after
the choice of the disk (`chosen`), with the keyboard. The computer must turn itself off, no
write right may be given, and medium and disk keep every byte with a write counter of zero.
The firmware variables must equal those of a start in which nobody touches a key (`waits`).

This needs the installer start of the product: without it the loader says NO_INSTALLER.
These starts have no TPM, so they say nothing about its state. First run
`tools/run_signed_desktop.py --case release` on the same source: this uses its images.
QEMU evidence only.
"""
from __future__ import annotations
import argparse
import json
import shutil
import sys
import uuid
from pathlib import Path

from common import environment, save_json, source_hash
from evidence_paths import report_error
from install_disk import SIZE, digest
import install_disk
import run_disk_layouts as layouts
import run_product_boot as rpb

DRIVES = [("medium", 9, 0, None), ("target", layouts.VOLUME_SLOT, None, None)]
# The keys after each mark. Tab goes from no focus over: choose a drive, install when one is chosen, not now.
CASES = {
    "waits": (),
    "plan": ((b"INSTALLER:START", ("tab", "tab", "ret")),),
    "chosen": ((b"INSTALLER:START", ("tab", "ret")), (b"INSTALLER:TARGET", ("tab", "ret")),
               (b"INSTALLER:TARGET", ("tab", "tab", "ret"))),
}
OFF = "POWER:S5:WRITE"


def verdict(case: str, lines: list[str], changed: list[str], written: list[str]) -> list[str]:
    """What is wrong with one start."""
    wrong = [f"{name} {what}" for what, names in (("changed", changed), ("was written", written)) for name in names]
    marks = [line for line in lines if line.startswith("INSTALLER:")]
    if marks[:1] != ["INSTALLER:START"]:
        wrong.append("no installer")
    if any(mark.startswith(("INSTALLER:WRITE_RIGHT", "INSTALLER:DONE", "INSTALLER:STOPPED")) for mark in marks):
        wrong.append("an installation began")
    if (OFF in lines) != bool(CASES[case]):
        wrong.append("turned itself off" if OFF in lines else "did not turn itself off")
    return wrong


def start(case: str, directory: Path, roms: tuple[Path, Path], qemu: str, timeout: int) -> dict:
    layouts.prepare(directory, roms)
    install_disk.write(directory / "medium.img", layouts.store_image(), layouts.boot_image(), SIZE, medium=True)
    with (directory / "target.img").open("xb") as file:
        file.truncate(SIZE)
    images = {name: directory / f"{name}.img" for name, *_ in DRIVES}
    before = {name: digest(path) for name, path in images.items()}
    with layouts.started(directory, 0, DRIVES, qemu, timeout) as machine:
        machine.until(lambda: b"INSTALLER:START" in machine.kernel())
        machine.pause(5)
        for mark, keys in CASES[case]:
            machine.until(lambda: mark in machine.kernel())
            machine.pause(2)
            for key in keys:
                machine.keys(key)
        if CASES[case]:
            machine.until(lambda: OFF.encode() in machine.kernel())
        machine.pause(3)  # Time for a late write.
        written = layouts.written(machine, DRIVES)
        layouts.quit_now(machine)
        lines = machine.kernel().replace(b"\r", b"").decode("ascii", "replace").splitlines()
    changed = [name for name, path in images.items() if digest(path) != before[name]]
    wrong = verdict(case, lines, changed, written)
    if wrong:
        raise ValueError(f"{case}: {'; '.join(wrong)}")
    return dict(variables=digest(directory / "OVMF_VARS.fd"), sha256=before)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--timeout", type=int, default=300)
    args = parser.parse_args()
    frozen = source_hash()
    qemu = shutil.which("qemu-system-x86_64", path=environment()["PATH"])
    if not qemu:
        raise RuntimeError("qemu-system-x86_64 not found")
    report = dict(schema_version=1, source_sha256=frozen, passed=False, starts={})
    try:
        release = json.loads((rpb.OUT / "desktop-release.json").read_text(encoding="utf-8"))
        if release["passed"] is not True or release["source_sha256"] != frozen:
            raise ValueError("no passed release case of this source")
        for case in CASES:
            directory = rpb.OUT / f"install-leave-{case}-{uuid.uuid4().hex[:8]}"
            directory.mkdir(parents=True)
            report["starts"][case] = start(case, directory, (args.bios_rom, args.vga_rom), qemu, args.timeout)
        if len({each["variables"] for each in report["starts"].values()}) != 1:
            raise ValueError("the firmware variables differ from a start without a choice")
        report["passed"] = source_hash() == frozen
    except Exception as error:
        report["error"] = report_error(error)
    save_json(rpb.OUT / "install-leave.json", report)
    print(f"install leave: passed={report['passed']} {report.get('error', '')}", flush=True)
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    sys.exit(main())
