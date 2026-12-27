#!/usr/bin/env python3
"""VM-FR machine-shape probe for FR-R01/FR-R04 (R-owned, slice 1).

Boots the default build on the planned integrated release profile `VM-FR` of
docs/FULL-TEST-RELEASE.md: pc-q35-8.2, Nehalem-v1, one vCPU/TCG, 8 GiB RAM, a
disposable sparse 32 GiB system disk, virtio-blk/rng/net/snd and TPM 2.0 CRB on
a fresh swtpm state. It passes only on the M1 markers and raw exit 33.
`--memory-mib 2048` runs the same shape at 2 GiB, the smallest size the >=2 GiB
gate case (B condition 4 on #939) needs and one that fits a hosted runner.

This is not an acceptance run: the profile is not frozen, the GOP mode and layout
checks are not exercised and the default build is not the product image. The
network backend is QEMU user mode with restrict=on, so the guest has no egress.
"""
from __future__ import annotations

import argparse
import shutil
import subprocess
import sys
import uuid

from common import BUILD, ROOT, environment, firmware, save_json, sha256, tpm_args
from evidence_paths import qemu_report_command
from run import is_success
from run_tpm import backend

MACHINE = "pc-q35-8.2"
CPU = "Nehalem-v1"
MEMORY_MIB = 8 << 10
MEMORY_CHOICES = (2 << 10, MEMORY_MIB)  # fail closed on any other size; the gate pins both
SYSTEM_DISK_BYTES = 32 << 30
TIMEOUT_S = 180


def qemu_args(
    qemu: str, run_rel: str, tpm_socket_rel: str, memory_mib: int = MEMORY_MIB, *, installer: bool = False,
    full_hd: bool = False,
) -> list[str]:
    if full_hd and not installer:
        raise ValueError("the VM-FR boot smoke keeps the reference display")
    if installer:
        from run_installer_kernel import medium_device

        console = ["-serial", f"file:{run_rel}/serial.txt", "-qmp", "stdio"]
        boot = ["-drive", f"if=none,id=medium,format=raw,file={run_rel}/medium.img",
                *medium_device("usb", "0x9", "NOS-MEDIUM")]
    else:
        console = ["-serial", "stdio"]
        boot = ["-drive", f"if=virtio,index=0,format=raw,readonly=on,file=fat:{run_rel}/esp"]
    return [
        qemu, "-machine", MACHINE, "-accel", "tcg,thread=single", "-cpu", CPU, "-smp", "1",
        "-m", f"{memory_mib}M", "-nodefaults", "-display", "none", "-monitor", "none",
        *console, "-no-reboot",
        "-drive", f"if=pflash,unit=0,format=raw,readonly=on,file={run_rel}/OVMF_CODE.fd",
        "-drive", f"if=pflash,unit=1,format=raw,file={run_rel}/OVMF_VARS.fd",
        *boot,
        "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
        # VM-FR is defined at 1280x720 (FULL-TEST-RELEASE.md). A product build
        # in BUILD/esp would pick 1920x1080 at 16 MiB; 4 MiB offers at most
        # 1280x720 (#1209 slice 1).
        "-device", "VGA,vgamem_mb=16" if full_hd else "VGA,vgamem_mb=4",
        "-drive", f"if=none,id=system,format=raw,file={run_rel}/system.img",
        "-device", "virtio-blk-pci,drive=system,addr=0x5,disable-legacy=on,serial=NOS-VMFR-SYSTEM",
        "-object", "rng-random,id=rng0,filename=/dev/urandom",
        "-device", "virtio-rng-pci,rng=rng0,addr=0x6,disable-legacy=on,max-bytes=1048576,period=1000",
        "-netdev", "user,id=net0,restrict=on",
        "-device", "virtio-net-pci,netdev=net0,addr=0x7,disable-legacy=on",
        "-audiodev", "none,id=snd0",
        "-device", "virtio-sound-pci,audiodev=snd0,addr=0x8",
        *tpm_args(ROOT / tpm_socket_rel, ROOT),
    ]


def create_system_disk(path) -> None:
    with open(path, "xb") as disk:  # never reuse or attach an existing file
        disk.truncate(SYSTEM_DISK_BYTES)


def verdict(returncode, stdout: str, timed_out: bool) -> tuple[bool, str | None]:
    if is_success(returncode, stdout, timed_out):
        return True, None
    if timed_out:
        return False, "timeout"
    failures = [line for line in stdout.splitlines() if ":FAIL" in line]
    return False, failures[0] if failures else f"exit {returncode}"


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--memory-mib", type=int, choices=MEMORY_CHOICES, default=MEMORY_MIB)
    memory_mib = parser.parse_args(argv).memory_mib
    if not BUILD.resolve().is_relative_to(ROOT.resolve()):
        raise ValueError("NOS_BUILD_DIR must be inside the checkout for QEMU runs")
    env = environment()
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if not qemu:
        raise RuntimeError("qemu-system-x86_64 not found")
    code, variables = firmware()
    run_dir = BUILD / "run" / f"vm-fr-{uuid.uuid4().hex[:10]}"
    run_dir.mkdir(parents=True)
    shutil.copytree((BUILD / "esp").resolve(strict=True), run_dir / "esp")
    shutil.copy2(code, run_dir / "OVMF_CODE.fd")
    shutil.copy2(variables, run_dir / "OVMF_VARS.fd")
    create_system_disk(run_dir / "system.img")
    report = {"profile": "VM-FR machine-shape probe (not frozen, not acceptance)",
              "machine": MACHINE, "cpu": CPU, "memory_mib": memory_mib,
              "system_disk_bytes": SYSTEM_DISK_BYTES,
              "qemu": subprocess.check_output([qemu, "--version"], env=env, text=True).strip(),
              "artifacts": {p.relative_to(run_dir).as_posix(): sha256(p)
                            for p in sorted((run_dir / "esp").rglob("*")) if p.is_file()}}
    report["artifacts"]["OVMF_CODE.fd"] = sha256(run_dir / "OVMF_CODE.fd")
    report["artifacts"]["OVMF_VARS.fd"] = sha256(run_dir / "OVMF_VARS.fd")
    run_rel = run_dir.relative_to(ROOT).as_posix()
    with backend(report) as control:
        args = qemu_args(qemu, run_rel, control.relative_to(ROOT).as_posix(), memory_mib)
        report["command"] = qemu_report_command(args)
        try:
            result = subprocess.run(args, cwd=ROOT, env=env, capture_output=True, timeout=TIMEOUT_S)
            rc, out, err, timed_out = result.returncode, result.stdout, result.stderr, False
        except subprocess.TimeoutExpired as exc:
            rc, out, err, timed_out = None, exc.stdout or b"", exc.stderr or b"", True
    (run_dir / "serial.txt").write_bytes(out)
    (run_dir / "stderr.txt").write_bytes(err)
    passed, failure = verdict(rc, out.decode("utf-8", "replace"), timed_out)
    report.update({"returncode": rc, "timed_out": timed_out, "pass": passed, "failure": failure,
                   "serial": f"{run_rel}/serial.txt"})
    save_json(run_dir / "report.json", report)
    print(f"VM-FR probe {'PASS' if passed else 'FAIL'}: raw={rc} failure={failure} "
          f"report={run_rel}/report.json")
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
