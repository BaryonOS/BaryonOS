#!/usr/bin/env python3
"""FR-N01 Friday-candidate boot smoke: the product window session with the
resident ring-3 network service (kernel feature native-window-session-net).

QEMU user networking (libslirp, IPv6 off) is the DHCP server and router. The
harness re-executes itself as PID 1 of a private user, network and mount
namespace that holds only loopback, so nothing the guest sends can leave the
host; libslirp runs with restrict=off only because restrict=on omits the
router and DNS options from its DHCP replies. The gate is the kernel's
read-only NET:STATUS record carrying the libslirp lease (10.0.2.15/24 via
10.0.2.2) while the window session is up. The product session has no scripted end, so the runner stops QEMU after
the markers: this is a boot smoke with kernel markers, not an exit-33 gate,
an app network path, internet reachability or physical-hardware evidence.
"""
from __future__ import annotations
import argparse
import json
from pathlib import Path
import os
import re
import shutil
import socket
import stat
import subprocess
import sys
import time
import uuid

from common import BUILD, environment, firmware, qemu_accel, qemu_machine, sha256, source_hash
from run_fpu import private_path, publish, publish_json, load_json
from run_system import check_esp, check_image
import volume_disk
from network_slirp_oracle import namespace_ids
from run_network_dhcp import require_user_namespace

# The -release profile (R, C4) folds green product features onto -net; nothing else is accepted.
FEATURES = ("native-window-session-net", "native-window-session-release")
LOADER = "desktop-mode"
SERIAL_LIMIT = 4 * 1024 * 1024
# libslirp defaults: 10.0.2.0/24, router 10.0.2.2, first lease 10.0.2.15.
EXPECTED = {"NIC": 1, "IPV4": 0x0A00020F, "GATEWAY": 0x0A000202, "PREFIX": 24, "LEASES": 1, "WITHDRAWALS": 0}
NETWORK = ["-fw_cfg", "name=opt/org.tianocore/VirtioNetSupport,string=no",
           "-fw_cfg", "name=opt/org.tianocore/IPv4Support,string=no",
           "-fw_cfg", "name=opt/org.tianocore/IPv6Support,string=no",
           "-netdev", "user,id=net0,restrict=off,ipv6=off",
           "-device", "virtio-net-pci,netdev=net0,id=net,addr=0x7,disable-legacy=on,mac=02:00:00:00:00:07,romfile="]
# Any subsystem failure marker (WINDOW, NET, KEYRING, M1, M5, ...), not only the network ones (B C1).
FAILURE = re.compile(rb"\b[A-Z][A-Z0-9_]*:FAIL\b[:A-Z0-9_]*|PANIC|panicked")
# After the first lease record the session must keep running this long, failure-free (B C1).
SETTLE_S = 5.0


def records(serial: bytes) -> list[dict[str, int]]:
    """Every complete NET:STATUS record, in order."""
    found = []
    for block in re.findall(rb"NET:STATUS:BEGIN\n(.*?)NET:STATUS:END\n", serial, re.S):
        fields = dict(re.findall(rb"NET:STATUS:([A-Z0-9_]+):(\d+)\n", block))
        found.append({k.decode(): int(v) for k, v in fields.items()})
    return found


def evaluate(serial: bytes) -> tuple[bool, str | None]:
    """Pass only with both manifests, no failure marker and the expected lease."""
    failure = FAILURE.search(serial)
    if failure:
        return False, failure.group().decode(errors="replace")
    if b"WINDOW:MANIFEST:PASS\n" not in serial or b"NET:MANIFEST:PASS\n" not in serial:
        return False, "missing manifest marker"
    leased = [r for r in records(serial) if r.get("LEASES", 0) > 0]
    if not leased:
        return False, "no lease record"
    if leased[0] != EXPECTED:
        return False, f"unexpected lease record {leased[0]}"
    return True, None


def mismatches(manifest: dict, frozen: str) -> list[str]:
    feature = [] if manifest.get("kernel_feature") in FEATURES else ["kernel_feature"]
    return feature + [name for name, expected in (("loader_feature", LOADER), ("source_sha256", frozen),
                                                  ("source_fingerprint_version", 3)) if manifest.get(name) != expected]


def validate_build(frozen: str) -> dict:
    manifest = load_json(private_path(BUILD / "manifest.json", regular=True))
    mismatched = mismatches(manifest, frozen)
    if mismatched:
        raise ValueError(f"Build {' or '.join(FEATURES)} from this source first; "
                         f"differing fields: {', '.join(mismatched)}")
    check_esp(BUILD / "esp", manifest)
    service = private_path(BUILD / "users/network-service/network-service.elf", regular=True)
    kernel = private_path(BUILD / "esp/kernel.elf", regular=True).read_bytes()
    if service.read_bytes() not in kernel:
        raise ValueError("The network service ELF is not embedded in this kernel")
    return manifest


def require_isolation(parent_namespaces: list[str]) -> None:
    """Refuse unless this is PID 1 of fresh namespaces whose only link is loopback."""
    if (os.getpid() != 1 or any(current == parent for current, parent in
                                zip(namespace_ids(), parent_namespaces, strict=True))
            or [name for _, name in socket.if_nameindex()] != ["lo"]):
        raise RuntimeError("the window network smoke must run inside its private loopback-only namespace")


def run(timeout: int, bios_rom: Path, vga_rom: Path, parent_namespaces: list[str]) -> dict:
    require_isolation(parent_namespaces)
    private_path(BUILD)
    frozen = source_hash()
    feature = validate_build(frozen)["kernel_feature"]
    env = environment()
    qemu = Path(shutil.which("qemu-system-x86_64", path=env["PATH"]) or "missing")
    code, variables = firmware()
    directory = private_path(BUILD / "run" / ("window-net-" + uuid.uuid4().hex))
    directory.mkdir(parents=True)
    shutil.copytree(BUILD / "esp", directory / "esp")
    for original, name in ((code, "OVMF_CODE.fd"), (variables, "OVMF_VARS.fd"),
                           (bios_rom, "bios-256k.bin"), (vga_rom, "VGA.rom")):
        info = original.lstat()
        if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or not 0 < info.st_size <= 16 << 20:
            raise ValueError("Invalid external firmware/ROM")
        publish(directory / name, original.read_bytes())
    volume_disk.create_image(directory / "volume.img", "empty")
    check_image(directory / "volume.img")
    command = [str(qemu), "-L", ".", "-machine", qemu_machine(), "-accel", qemu_accel(), "-cpu", "qemu64", "-smp", "1",
               "-m", "256M", "-nodefaults", "-display", "none", "-monitor", "none", "-serial", "file:serial.txt",
               "-no-reboot", "-device", "VGA,vgamem_mb=16,romfile=VGA.rom",
               "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
               "-drive", "if=pflash,unit=0,format=raw,readonly=on,file=OVMF_CODE.fd",
               "-drive", "if=pflash,unit=1,format=raw,file=OVMF_VARS.fd",
               "-drive", "if=virtio,index=0,format=raw,readonly=on,file=fat:esp",
               "-object", "rng-random,id=rng0,filename=/dev/urandom",
               "-device", "virtio-rng-pci,rng=rng0,id=rng,addr=0x6,disable-legacy=on,max-bytes=1048576,period=1000",
               "-drive", "if=none,id=volume,format=raw,cache=writeback,file=volume.img",
               "-device", "virtio-blk-pci,drive=volume,id=volblk,addr=0x5,disable-legacy=on,num-queues=1,queue-size=8,"
                          "serial=NOS-SYSTEM-TEST", *NETWORK]
    report = dict(schema_version=1, passed=False, native_gate=False, feature=feature, source_sha256=frozen,
                  qemu_sha256=sha256(qemu), command=command, run_directory=str(directory), expected=EXPECTED,
                  scope="boot smoke: window session plus resident DHCP service on QEMU user networking "
                        "(libslirp) in a private loopback-only namespace; runner-stopped, no app network path, "
                        "no internet, no hardware",
                  error=None, records=[], raw_qemu_exit=None)
    start = time.monotonic()
    settled = None
    alive = False
    with (directory / "stderr.txt").open("xb") as stderr:
        process = subprocess.Popen(command, cwd=directory, env=env, stdin=subprocess.DEVNULL,
                                   stdout=subprocess.DEVNULL, stderr=stderr)
        try:
            while time.monotonic() - start < timeout and process.poll() is None:
                time.sleep(0.25)
                path = directory / "serial.txt"
                serial = path.read_bytes()[:SERIAL_LIMIT] if path.exists() else b""
                if FAILURE.search(serial):
                    break
                if settled is None and evaluate(serial)[0]:
                    settled = time.monotonic() + SETTLE_S
                if settled is not None and time.monotonic() >= settled:
                    break
        finally:
            # The window session never ends by itself: a QEMU exit means a halt.
            alive = process.poll() is None
            if alive:
                process.terminate()
                try:
                    process.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
    path = directory / "serial.txt"
    serial = path.read_bytes()[:SERIAL_LIMIT] if path.exists() else b""
    passed, error = evaluate(serial)
    if passed and not (alive and settled is not None and time.monotonic() >= settled):
        passed, error = False, f"QEMU exited by itself ({process.returncode}) or the run ended before settling"
    report.update(passed=passed, error=error, records=records(serial), alive_at_stop=alive,
                  raw_qemu_exit=process.returncode, duration_s=round(time.monotonic() - start, 3))
    publish_json(BUILD / "window-session-net-report.json", report)
    print(json.dumps({k: report[k] for k in ("passed", "error", "run_directory", "duration_s")}), flush=True)
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--timeout", type=int, default=240)
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--inside", nargs="+", help=argparse.SUPPRESS)
    args = parser.parse_args()
    if args.inside:
        raise SystemExit(0 if run(args.timeout, args.bios_rom, args.vga_rom, args.inside)["passed"] else 1)
    require_user_namespace()
    # The child is PID 1 of the new namespaces; killing it removes QEMU too.
    command = ["unshare", "--user", "--map-root-user", "--net", "--mount", "--propagation", "private",
               "--pid", "--fork", "--kill-child", "--", sys.executable, "-B", str(Path(__file__).resolve()),
               "--timeout", str(args.timeout), "--bios-rom", str(args.bios_rom.resolve()),
               "--vga-rom", str(args.vga_rom.resolve()), "--inside", *namespace_ids()]
    raise SystemExit(subprocess.run(command, cwd=Path(__file__).parent, timeout=args.timeout + 60,
                                    check=False).returncode)
