#!/usr/bin/env python3
"""QEMU runner of the first look at one disk (kernel feature native-nvme-look).

That kernel has no hold for physical disks, so the trials show what it does not do:
- the disk image stays the same, byte for byte, and QEMU logs no write to it (`blklogwrites`);
- QEMU's own trace of the controller names no command but Identify and Get Features, and no queue for reads or writes;
- a computer that is not the one of the setting is left before the first write to a PCI register;
- the last line, read back from the picture, says how it ended, and the kernel halts there.
The report lists every write to PCI configuration space after the first line, by function and register.

The processor has no hypervisor bit, as a physical one. Emulated devices and synthetic images only: this shows
the rules of the kernel and nothing about a physical disk, a firmware that keeps USB or a real IOMMU.
"""
from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import time
import uuid

from common import BUILD, ROOT, environment, firmware, save_json, sha256, source_hash
from evidence_paths import qemu_report_command
from inventory_screen import screen_text
from run import intel_iommu
from run_graphics import open_paused_qmp
from run_nvme import table
from run_virtio_snd import fixture_machine, stage_firmware

FEATURE = "native-nvme-look"
TITLE = "BARYON OS FIRST LOOK AT THE DISK"
ENDS = {True: "COMPLETE. THIS PROGRAM SENT NO WRITE COMMAND. TAKE A PHOTO, THEN HOLD THE POWER BUTTON.",
        False: "STOPPED. THIS PROGRAM SENT NO WRITE COMMAND. TAKE A PHOTO, THEN HOLD THE POWER BUTTON."}
PORT, BUS = "30:1b36000c/00:1b360010/48:1b36000d", "--:--------/20:1b360010/48:1b36000d"
# A port that cannot check the numbers in requests.
NO_CHECK = PORT.replace("1b36000c", "80863420")
DISK_BYTES = 64 << 20
COMPLETE = "LOOK:COMPLETE"
# Case: the setting, the feature, bytes per sector, and the last line.
CASES = {
    "port-512": (PORT, FEATURE, 512, COMPLETE),
    "port-4096": (PORT, FEATURE, 4096, COMPLETE),
    "bus-512": (BUS, FEATURE, 512, COMPLETE),
    "bus-4096": (BUS, FEATURE, 4096, COMPLETE),
    # USB stands still, so the disk goes on alone.
    "no-check": (NO_CHECK, FEATURE, 512, COMPLETE),
    # What step 1 refuses.
    "two-disks": (PORT, FEATURE, 512, "LOOK:STOPPED:STEP=1:NVME_ROUTE"),
    "no-disk": (PORT, FEATURE, 512, "LOOK:STOPPED:STEP=1:NVME_ROUTE"),
    "two-usb": (PORT, FEATURE, 512, "LOOK:STOPPED:STEP=1:OTHER_COMPUTER"),
    "no-shield": (PORT, FEATURE, 512, "LOOK:STOPPED:STEP=1:NVME_ISOLATION"),
    # One part of the setting differs: the maker of the port, the kind of disk, the place of USB.
    "other-port": (PORT.replace("000c", "000d", 1), FEATURE, 512, "LOOK:STOPPED:STEP=1:OTHER_COMPUTER"),
    "other-disk": (PORT.replace("0010", "0011"), FEATURE, 512, "LOOK:STOPPED:STEP=1:OTHER_COMPUTER"),
    "other-usb": (PORT.replace("/48", "/50"), FEATURE, 512, "LOOK:STOPPED:STEP=1:OTHER_COMPUTER"),
    # Without a screen nobody could see how it ends.
    "no-picture": (PORT, FEATURE, 512, "LOOK:STOPPED:STEP=1:PICTURE"),
    # The disk cannot fetch its first question; and it does not say that it stopped. Both go on to step 9.
    "no-answer": (PORT, "test-look-no-answer", 512, "LOOK:STOPPED:STEP=7:NVME_START"),
    "no-stop": (PORT, "test-look-no-stop", 512, "LOOK:STOPPED:STEP=8:NVME_START_TIME"),
}
PCI_WRITE = re.compile(r"pci_cfg_write (\S+) (\S+) @(0x[0-9a-f]+) <- (0x[0-9a-f]+)")
ADMIN = re.compile(r"pci_nvme_admin_cmd .*?opc(?:ode)? 0x([0-9a-f]+)")


def qemu_arguments(case: str, qemu: str, rel: str, machine: str) -> list[str]:
    setting, _, sector, _ = CASES[case]
    args = [qemu, "-machine", f"{machine},accel=tcg", "-cpu", "max,vendor=GenuineIntel,-hypervisor", "-m", "512M",
            "-smp", "1", "-nodefaults", "-no-user-config", "-display", "none", "-monitor", "none", "-serial", "stdio",
            "-no-reboot", "-nic", "none", "-S", "-qmp", f"unix:{rel}/qmp.sock,server=on,wait=off",
            # Only so that a write to this port ends QEMU and fails the case.
            "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
            "-drive", f"if=pflash,format=raw,unit=0,readonly=on,file={rel}/OVMF_CODE.fd",
            "-drive", f"if=pflash,format=raw,unit=1,file={rel}/OVMF_VARS.fd",
            "-drive", f"if=none,id=boot,format=raw,readonly=on,file=fat:{rel}/esp",
            "-device", "virtio-blk-pci,drive=boot,bootindex=0,addr=0x3",
            "-trace", "pci_cfg_write", "-trace", "pci_nvme_*",
            "-device", "qemu-xhci,id=xhci,addr=0x9,p2=2,p3=0", "-device", "usb-kbd,bus=xhci.0,port=1,usb_version=1"]
    if case != "no-shield":
        args += ["-device", intel_iommu()]
    if case != "no-picture":
        args += ["-device", "VGA,addr=0x2"]
    if case == "two-usb":
        args += ["-device", "qemu-xhci,addr=0xb"]
    where = "addr=0x4"
    if setting != BUS:
        kind = "ioh3420" if case == "no-check" else "pcie-root-port"
        args += ["-device", f"{kind},id=above,chassis=1,addr=0x6"]
        where = "bus=above"
    # Another port, which the kernel closes.
    args += ["-device", "pcie-root-port,id=other,chassis=5,addr=0x8", "-device", "edu,bus=other"]
    if case == "no-disk":
        return args
    for name in ("disk", "second")[:1 + (case == "two-disks")]:
        args += ["-blockdev", json.dumps({
            "driver": "blklogwrites", "node-name": name, "log-sector-size": 512,
            "file": {"driver": "file", "filename": f"{rel}/{name}.img"},
            "log": {"driver": "file", "filename": f"{rel}/{name}.log"}})]
        # A place in the boot order makes the firmware start the controller.
        args += ["-device", f"nvme,serial=synthetic,drive={name},bootindex={1 + (name != 'disk')},"
                            f"{where if name == 'disk' else 'addr=0x5'},"
                            f"logical_block_size={sector},physical_block_size={sector}"]
    return args


def build(setting: str, feature: str) -> None:
    target = BUILD / "look-target.txt"
    manifest = BUILD / "manifest.json"
    if (manifest.is_file() and target.is_file() and target.read_text() == f"{setting} {feature}"
            and json.loads(manifest.read_text()).get("source_sha256") == source_hash()):
        return
    target.unlink(missing_ok=True)
    subprocess.run([sys.executable, "-B", str(ROOT / "tools/build.py"), "--kernel-feature", feature], check=True,
                   stdout=subprocess.DEVNULL, env=os.environ | {"BARYON_LOOK_TARGET": setting})
    target.write_text(f"{setting} {feature}")
    shutil.copyfile(BUILD / "esp/kernel.elf", BUILD / f"look-kernel-{setting.encode().hex()}-{feature}.elf")


def same_code() -> bool:
    """Two builds with another setting differ in the 24 bytes of that setting only."""
    kernels = [BUILD / f"look-kernel-{setting.encode().hex()}-{FEATURE}.elf" for setting in (PORT, BUS)]
    first, second = (kernel.read_bytes() for kernel in kernels)
    places = [at for at, pair in enumerate(zip(first, second)) if pair[0] != pair[1]]
    same = len(first) == len(second) and bool(places) and places[-1] - places[0] < 24
    print(f"Look same-code: passed={same} {len(places)} bytes differ, from {places[:1]} to {places[-1:]}")
    return same


def check(case: str, output: str, shown: tuple | None) -> tuple[dict, list[str]]:
    """The checks of one run, and what the kernel wrote to PCI configuration space."""
    _, _, sector, last = CASES[case]
    done = last == COMPLETE
    # QEMU may write its trace in the middle of a line of the kernel. It belongs behind that line.
    output = re.sub(r"^(?!pci_)(.+?)((?:pci_.*\n)+)(.*\n)", r"\1\3\2", output, flags=re.M)
    before, _, ours = output.partition("STEP 1: ")
    lines = [line for line in ours.replace("\r", "").splitlines() if not line.startswith("pci_")]
    writes = PCI_WRITE.findall(ours)
    # The disk itself, by the name that QEMU gives to the device.
    admin = {int(opcode, 16) for opcode in ADMIN.findall(ours)}
    checks = {
        "kernel_started_once": output.count("STEP 1: ") == 1 and bool(before),
        "last_line": last in lines and not any("FAIL" in line for line in lines),
        "only_questions": admin <= {6, 10} and bool(admin) == (done or "no-stop" == case),
        "no_queue_for_data": not re.search(r"pci_nvme_(create_[sc]q|io_cmd|rw|read|write|flush|dsm|format)\b", ours),
        "every_step_named": [int(n) for n in re.findall(r"^STEP (\d): ", output, re.M)]
                            == list(range(1, 2 if "STEP=1" in last else 10)),
    }
    if "STEP=1" in last:
        checks["nothing_written"] = not writes
    if done:
        checks["facts"] = f"SECTOR SIZE IN BYTES: {sector}" in lines and "SIZE IN GB: 0" in lines
        answer = "NO" if case == "no-check" or case.startswith("bus") else "YES"
        checks["port_answer"] = f"THE PORT CHECKS: {answer}" in lines
    if case != "no-picture":
        checks["screen_end"] = (shown is not None and shown[0][1] == ENDS[done] and shown[1][-1] == last)
    return checks, [f"{name} {place} {at}" for name, place, at, _ in writes]


def run_case(case: str, timeout: int) -> dict:
    setting, feature, sector, _ = CASES[case]
    build(setting, feature)
    machine, frozen = fixture_machine(), source_hash()
    manifest = json.loads((BUILD / "manifest.json").read_text(encoding="utf-8"))
    if manifest.get("kernel_feature") != feature or manifest.get("source_sha256") != frozen:
        raise ValueError("the build is not of the current source")
    env = environment()
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    run_dir = BUILD / "run" / f"look-{case}-{uuid.uuid4().hex[:10]}"
    run_dir.mkdir(parents=True)
    shutil.copytree(BUILD / "esp", run_dir / "esp")
    code, variables = firmware()
    stage_firmware(run_dir, code, variables)
    before = {}
    for name in ("disk", "second"):
        image = bytearray(DISK_BYTES)
        for at, data in table(DISK_BYTES, sector, b"synthetic-disk-1").items():
            image[at:at + len(data)] = data
        (run_dir / f"{name}.img").write_bytes(image)
        (run_dir / f"{name}.log").write_bytes(b"")
        before[name] = sha256(run_dir / f"{name}.img")
    rel = run_dir.relative_to(ROOT).as_posix()
    args = qemu_arguments(case, qemu, rel, machine)
    start, failure, shown, alive, control = time.monotonic(), None, None, False, None
    deadline = start + timeout
    log = run_dir / "serial-and-trace.txt"
    with log.open("wb") as output:
        process = subprocess.Popen(args, cwd=ROOT, env=env, stdin=subprocess.DEVNULL, stdout=output,
                                   stderr=subprocess.STDOUT)
        try:
            control, _ = open_paused_qmp(run_dir / "qmp.sock", deadline, process)
            control.command("cont")
            while not re.search(rb"LOOK:(COMPLETE|STOPPED:\S+)\r?\n|FAIL", log.read_bytes()):
                if time.monotonic() >= deadline or process.poll() is not None:
                    raise RuntimeError("the look did not come to its end")
                time.sleep(0.2)
            time.sleep(2)  # the picture, and a write to the exit port, which would end QEMU
            alive = process.poll() is None
            if case != "no-picture":
                control.command("screendump", {"filename": f"{rel}/screen.ppm"})
                _, size, _, pixels = (run_dir / "screen.ppm").read_bytes().split(b"\n", 3)
                shown = screen_text(*map(int, size.split()), pixels, TITLE)
            control.command("quit")
            process.wait(timeout=10)
        except Exception as error:  # recorded; the case fails
            failure = f"{type(error).__name__}: {error}"
        finally:
            if process.poll() is None:
                process.kill()
                process.wait(timeout=10)
            if control is not None:
                control.close()
    checks, writes = check(case, log.read_text(encoding="utf-8", errors="replace"), shown)
    checks["halted_without_exit_port"] = alive
    for name, digest in before.items():
        path = run_dir / f"{name}.log"
        checks[f"{name}_unchanged"] = sha256(run_dir / f"{name}.img") == digest
        # The number of logged requests, in the superblock of the log; an unused log stays empty.
        superblock = path.read_bytes()[:28]
        checks[f"{name}_no_request_logged"] = not superblock or int.from_bytes(superblock[16:24], "little") == 0
        (run_dir / f"{name}.img").unlink()
    checks["source_unchanged"] = source_hash() == frozen
    report = dict(case=case, kernel_feature=feature, setting=setting, passed=failure is None and all(checks.values()),
                  checks=checks, error=failure, screen=shown, pci_writes=list(dict.fromkeys(writes)),
                  duration_s=round(time.monotonic() - start, 1), qemu_machine=machine, source_sha256=frozen,
                  kernel_sha256=manifest["kernel"]["sha256"], loader_sha256=manifest["loader"]["sha256"],
                  command=qemu_report_command(args), run_directory=rel,
                  scope="Emulated disk with a synthetic image; no physical disk, firmware or IOMMU")
    save_json(run_dir / "result.json", report)
    save_json(BUILD / f"look-{case}-report.json", report)
    print(f"Look {case}: passed={report['passed']} {report['duration_s']}s {rel}")
    for name in [name for name, passed in checks.items() if not passed] + [failure] * (failure is not None):
        print("  failed:", name)
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--case", choices=CASES, action="append", help="default: every case")
    parser.add_argument("--timeout", type=int, default=180)
    arguments = parser.parse_args()
    # The cases of one build together.
    chosen = sorted(arguments.case or CASES, key=lambda case: CASES[case][:2])
    results = [run_case(case, arguments.timeout) for case in chosen]
    passed = all(result["passed"] for result in results)
    raise SystemExit(0 if (arguments.case or same_code()) and passed else 1)
