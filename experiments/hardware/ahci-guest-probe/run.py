"""Opt-in native M6 AHCI fixture; only fresh synthetic disks are accepted."""
from __future__ import annotations

import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time
import uuid

from common import ROOT, BUILD, environment, firmware, qemu_machine, save_json, sha256, source_hash
from evidence_paths import qemu_report_command
from m6_disk import create_volume
from run_graphics import Qmp
from run_m6 import BOOT, FAILURES, execute

SIZE = 8 * 1024 * 1024
POSITIVE = ("AHCI:GUEST:ABSENT", "AHCI:GUEST:READY", "AHCI:GUEST:IDENTIFY",
            "AHCI:GUEST:READ", "AHCI:GUEST:WRITE_FLUSH_READBACK",
            "AHCI:GUEST:QUIESCED", "AHCI:GUEST:PASS", "M1:PASS")
NEGATIVE = ("AHCI:GUEST:REFUSED:PREEXISTING",)
HBA = {"driver": "ich9-ahci", "id": "ahci-test-hba", "bus": "ahci-test-bus", "addr": "1"}
DISK = {"driver": "ide-hd", "id": "ahci-test-device", "drive": "ahci-test-disk",
        "bus": "ahci-test-hba.0"}


def initial_disk():
    return bytes((i * 37 ^ (i >> 9)) & 255 for i in range(SIZE))


def disk_matches(before, after, preexisting):
    if len(before) != SIZE or len(after) != SIZE:
        return False
    if preexisting:
        return before == after
    start = 8 * 512
    pattern = bytes((0xa5 ^ (i * 13)) & 255 for i in range(512))
    return (after[:start] == before[:start] and after[start:start+512] == pattern
            and after[start+512:] == before[start+512:])


def guest_pass(rc, out, timed_out, preexisting):
    expected = BOOT + (NEGATIVE if preexisting else POSITIVE)
    controlled = tuple(line for line in out.splitlines()
                       if line.startswith(("BOOT:EBS_", "KERNEL:ENTRY", "BOOTINFO:",
                                           "AHCI:", "M1:", "M6")))
    return (not timed_out and rc == (35 if preexisting else 33) and controlled == expected
            and not any(marker in out for marker in FAILURES))


class FreshHba:
    """The CPU stays paused across creation of the previously absent function."""
    def __init__(self, path):
        self.path = path
        self.markers = []
        self.trace = []
        self.attached = False

    def __call__(self, line, process, deadline):
        if line not in POSITIVE[:2]:
            return
        self.markers.append(line)
        if self.markers != list(POSITIVE[:len(self.markers)]):
            raise ValueError("AHCI absence/ready markers are not unique and ordered")
        if line != "AHCI:GUEST:READY":
            return
        if sys.platform != "linux" or not Path("/proc/self/fd").is_dir():
            raise RuntimeError("AHCI guest fixture requires Linux procfs socket paths")
        directory_fd = os.open(self.path.parent, os.O_RDONLY | os.O_DIRECTORY)
        try:
            # Linux resolves the held directory without the AF_UNIX pathname limit.
            control = Qmp(Path(f"/proc/self/fd/{directory_fd}") / self.path.name, deadline, process)
        finally:
            os.close(directory_fd)
        try:
            control.command("stop")
            status = control.command("query-status")
            if status.get("running") is not False or status.get("status") != "paused":
                raise ValueError("AHCI hotplug requires a verified paused VM")
            control.command("device_add", HBA)
            control.command("device_add", DISK)
            control.command("cont")
            self.attached = True
        finally:
            self.trace = control.trace
            control.close()


def run_case(preexisting, *, timeout=60):
    runner_source_before = sha256(Path(__file__))
    if not 0 < timeout <= 60:
        raise ValueError("Invalid bounded M6a run")
    BUILD.resolve().relative_to(ROOT.resolve())
    directory = BUILD / "run" / f"ahci-guest-{'preexisting' if preexisting else 'fresh'}-{uuid.uuid4().hex[:10]}"
    directory.mkdir(parents=True)
    esp = (BUILD / "esp").resolve(strict=True)
    esp.relative_to(BUILD.resolve())
    shutil.copytree(esp, directory / "esp")
    manifest = json.loads((BUILD / "manifest.json").read_text(encoding="utf-8"))
    source = source_hash()
    if (manifest.get("kernel_feature") != "test-m6a-ahci-guest"
            or manifest.get("loader_feature") is not None
            or manifest["source_sha256"] != source
            or manifest["kernel"]["sha256"] != sha256(directory / "esp/kernel.elf")
            or manifest["loader"]["sha256"] != sha256(directory / "esp/EFI/BOOT/BOOTX64.EFI")):
        raise ValueError("Build the exact AHCI guest case on current source first")
    save_json(directory / "build-manifest.json", manifest)
    code, variables = firmware()
    for src, name in ((code, "OVMF_CODE.fd"), (variables, "OVMF_VARS.template.fd"), (variables, "OVMF_VARS.fd")):
        shutil.copy2(src, directory / name)
    before = initial_disk()
    image = directory / "test-disk.img"
    image.write_bytes(before)
    (directory / "test-disk.before.img").write_bytes(before)
    # Keep ordinary M6 Runtime initialization on its own guarded synthetic volume.
    runtime_volume = create_volume("ahci-guest-runtime")
    runtime_image = runtime_volume.guard()
    env = environment()
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if not qemu:
        raise RuntimeError("Missing QEMU")
    rel = directory.relative_to(ROOT).as_posix()
    socket = directory / "qmp.sock"
    args = [qemu, "-machine", qemu_machine(), "-accel", "tcg,thread=single", "-cpu", "qemu64",
            "-smp", "1", "-m", "256M", "-nodefaults", "-display", "none", "-monitor", "none",
            "-serial", "stdio", "-nic", "none", "-no-reboot",
            "-qmp", f"unix:{rel}/qmp.sock,server=on,wait=off",
            "-drive", f"if=pflash,unit=0,format=raw,readonly=on,file={rel}/OVMF_CODE.fd",
            "-drive", f"if=pflash,unit=1,format=raw,file={rel}/OVMF_VARS.fd",
            "-drive", f"if=virtio,index=0,format=raw,readonly=on,file=fat:{rel}/esp",
            "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
            "-device", "pci-bridge,id=ahci-test-bus,bus=pcie.0,addr=0x6,chassis_nr=6,mem-reserve=1M",
            "-drive", f"if=none,id=m6-test,format=raw,cache=writeback,file={runtime_image.relative_to(ROOT).as_posix()}",
            "-device", "virtio-blk-pci,drive=m6-test,id=m6blk,addr=0x5,disable-legacy=on,num-queues=1,queue-size=8,serial=NOS-M6A-TEST",
            "-drive", f"if=none,id=ahci-test-disk,format=raw,cache=writeback,file={rel}/test-disk.img"]
    if preexisting:
        args += ["-device", "ich9-ahci,id=ahci-test-hba,bus=ahci-test-bus,addr=1",
                 "-device", "ide-hd,id=ahci-test-device,drive=ahci-test-disk,bus=ahci-test-hba.0"]
    if (Path(qemu).parent / "share").is_dir():
        args += ["-L", str(Path(qemu).parent / "share")]
    observer = None if preexisting else FreshHba(socket)
    started = time.monotonic()
    error = None
    try:
        rc, out, err, timed_out, _ = execute(args, env, timeout=timeout,
                                            capture_directory=directory, observer=observer)
    except Exception as failure:
        error = f"{type(failure).__name__}: {failure}"
        rc, timed_out = None, False
        out = (directory / "serial.txt").read_text(encoding="utf-8", errors="replace") if (directory / "serial.txt").exists() else ""
        err = (directory / "stderr.txt").read_text(encoding="utf-8", errors="replace") if (directory / "stderr.txt").exists() else ""
    runner_source_after = sha256(Path(__file__))
    source_after = source_hash()
    source_unchanged = runner_source_before == runner_source_after and source == source_after
    after = image.read_bytes()
    oracle = disk_matches(before, after, preexisting)
    handoff = preexisting or observer.attached
    report = {"preexisting": preexisting, "passed": source_unchanged and error is None and handoff and oracle
              and guest_pass(rc, out, timed_out, preexisting), "raw_qemu_exit": rc,
              "timeout_s": timeout, "timed_out": timed_out, "duration_s": time.monotonic()-started,
              "disk_oracle_passed": oracle, "fresh_hba_created": bool(observer and observer.attached),
              "qmp_trace": observer.trace if observer else [], "error": error,
              "runtime_volume_path": runtime_image.relative_to(BUILD).as_posix(),
              "runtime_volume_sha256": sha256(runtime_volume.guard()),
              "source_sha256": source, "source_sha256_after": source_after,
              "runner_source_sha256_before": runner_source_before,
              "runner_source_sha256_after": runner_source_after, "source_unchanged": source_unchanged,
              "command": qemu_report_command(args),
              "qemu_version": subprocess.check_output([qemu, "--version"], env=env, text=True).strip(),
              "stdout": out, "stderr": err, "run_directory": directory.relative_to(BUILD).as_posix()}
    report["artifact_sha256"] = {p.relative_to(directory).as_posix(): sha256(p)
                                 for p in directory.rglob("*") if p.is_file() and p != socket}
    save_json(directory / "result.json", report)
    print(out, end="")
    print(err, end="")
    print(f"AHCI guest preexisting={preexisting}; raw={rc}; passed={report['passed']}; {directory}")
    return report


def run(*, timeout=60):
    # Both cases own separate disks/firmware. A refusal must not mutate even one byte.
    cases = [run_case(False, timeout=timeout), run_case(True, timeout=timeout)]
    return {"passed": all(case["passed"] for case in cases), "cases": cases}
