#!/usr/bin/env python3
"""The product desktop started from a signed slot (ADR-B03-RECOVERY-SLOTS-20261222).

`signed-desktop-test` puts the product boot decision in front of the
`native-window-session-net` image: no unsigned kernel is on the EFI partition,
and the desktop comes from release slot A or, when that slot is damaged, from a
recovery slot. The verdict on the running desktop is that of
`run_window_session_net.py --case no-nic`. The TEST recovery image is the same
desktop under the recovery role, not a restricted recovery environment. TEST
keys and disposable images only; no network device, no TPM."""
from __future__ import annotations
import argparse
import shutil
import sys
from pathlib import Path

from common import BUILD, TARGET, environment, firmware, save_json, source_hash
from evidence_paths import build_reference, qemu_report_command, report_error
import run_product_boot as rpb
import run_window_session_net as net
import update_disk as disk
import volume_disk

FEATURE = "native-window-session-net"
VOLUME_DEVICE = ("virtio-blk-pci,drive=volume,id=volblk,addr=0x5,disable-legacy=on,num-queues=1,queue-size=8,"
                 "serial=NOS-SYSTEM-TEST")
SIGNED = b"BOOT:SIGNED:OK\n"
CASES = {
    "release": (None, [*rpb.CASES["absent"]["lines"]]),
    "recovery": ("flip_image", [rpb.LOST_A, rpb.EMPTY_B, rpb.EMPTY_R1, "BOOT:TPM:ABSENT", "BOOT:FAIL:NO_VALID_SLOT",
                                "BOOT:MODE:RECOVERY:SLOT:0:VERSION:2"]),
}


def split(serial: bytes) -> tuple[list[str], bytes]:
    """The loader's decision lines and the output of the system it started."""
    decision, found, rest = serial.partition(SIGNED)
    return ([line for line in decision.decode("ascii", "replace").splitlines() if line.startswith("BOOT:")],
            rest if found else b"")


def verdict(serial: bytes, lines: list[str]) -> tuple[bool, str | None]:
    decision, desktop = split(serial)
    if decision != lines:
        return False, f"loader lines {decision}"
    return net.evaluate_product("no-nic", desktop, feature=FEATURE)


def run_case(name: str, env: dict, qemu: str, variables: bytes, roms: tuple, timeout: int, frozen: str) -> dict:
    mutation, lines = CASES[name]
    directory = rpb.OUT / f"desktop-{name}"
    directory.mkdir()
    shutil.copytree(rpb.OUT / "esp-desktop", directory / "esp")
    for source, target in zip((firmware()[0], *roms), ("OVMF_CODE.fd", "bios-256k.bin", "VGA.rom")):
        shutil.copyfile(source, directory / target)
    (directory / "OVMF_VARS.fd").write_bytes(variables)
    volume_disk.create_image(directory / "volume.img", "empty", volume_disk.scope_for(FEATURE))
    rpb.pack(env, directory / "store.img", ("a",), "A")
    store = bytearray((directory / "store.img").read_bytes())
    rpb.place(store, "A", "d1")
    rpb.place(store, "recovery-0", "d2")
    if mutation:
        rpb.ru.mutate(store, [(mutation, "A", 1000)])
    (directory / "store.img").write_bytes(store)
    # An explicit boot order makes the firmware connect the boot disk only; the loader connects the rest.
    esp = (["-drive", "if=none,id=esp,format=raw,readonly=on,file=fat:esp",
            "-device", "virtio-blk-pci,drive=esp,bootindex=0"] if name == "recovery"
           else ["-drive", "if=virtio,index=0,format=raw,readonly=on,file=fat:esp"])
    command = [qemu, "-L", ".", *net.machine_args("default"), "-nodefaults", "-display", "none", "-monitor", "none",
               "-serial", "file:serial.txt", "-no-reboot", "-nic", "none",
               # Leaves the first slot to the ESP, as in the seed boot: OVMF 2024.02 tries its shell before a moved disk.
               "-device", "VGA,vgamem_mb=4,romfile=VGA.rom,addr=0x2", "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
               "-drive", "if=pflash,unit=0,format=raw,readonly=on,file=OVMF_CODE.fd",
               "-drive", "if=pflash,unit=1,format=raw,file=OVMF_VARS.fd",
               *esp,
               "-object", "rng-random,id=rng0,filename=/dev/urandom",
               "-device", "virtio-rng-pci,rng=rng0,id=rng,addr=0x6,disable-legacy=on,max-bytes=1048576,period=1000",
               "-drive", "if=none,id=volume,format=raw,cache=writeback,file=volume.img",
               "-device", VOLUME_DEVICE,
               "-drive", "if=none,id=store,format=raw,cache=writeback,file=store.img",
               "-device", "virtio-blk-pci,drive=store,id=storeblk,addr=0x9"]
    report = dict(schema_version=1, case=name, source_sha256=frozen, expected=lines, passed=False,
                  command=qemu_report_command(command), run_directory=build_reference(directory, BUILD))
    try:
        boot = net.stopped_boot("no-nic", command, directory, env, timeout,
                                lambda _case, serial, _evidence: verdict(serial, lines),
                                # The loader names the lost release slots with BOOT:FAIL before it starts recovery;
                                # a loader that halts ends QEMU itself.
                                lambda serial: net.FAILURE.search(split(serial)[1]))
        report.update(loader=split(boot["serial"])[0], raw_qemu_exit=boot["returncode"], duration_s=boot["duration_s"])
        passed, error = verdict(boot["serial"], lines)
        if not passed or boot["control_error"] or not (boot["alive"] and boot["settle_completed"]):
            raise ValueError(error or boot["control_error"] or "the desktop ended before it settled")
        if (directory / "store.img").read_bytes() != store:
            raise ValueError("the update store changed")
        if rpb.floor_records((directory / "OVMF_VARS.fd").read_bytes()) != rpb.floor_records(variables):
            raise ValueError("the version floor changed")
        report["passed"] = source_hash() == frozen
    except Exception as error:
        report["error"] = report_error(error)
    save_json(rpb.OUT / f"desktop-{name}.json", report)
    print(f"signed desktop {name}: passed={report['passed']} {report.get('error', '')}")
    return report


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--timeout", type=int, default=240)
    args = parser.parse_args()
    from build import SIGNED_DESKTOP_LOADER, build
    frozen, env = source_hash(), environment()
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if not qemu:
        raise RuntimeError("qemu-system-x86_64 not found")
    try:
        rpb.prepare(env)
        variables = rpb.seed(env, qemu, firmware()[1])
        build(SIGNED_DESKTOP_LOADER, FEATURE, "signed-desktop")
        shutil.copytree(BUILD / "esp", rpb.OUT / "esp-desktop")
        if (rpb.OUT / "esp-desktop/kernel.elf").exists():
            raise ValueError("the signed desktop ESP holds an unsigned kernel")
        for name, version, role in (("d1", 1, "release"), ("d2", 2, "recovery")):
            shutil.copy2(TARGET / "x86_64-unknown-none/release/os-kernel", rpb.OUT / f"{name}.elf")
            rpb.sign(env, name, version, role)
        print(f"desktop image: {(rpb.OUT / 'd1.elf').stat().st_size} bytes, slot: {disk.MAX_IMAGE_LEN} bytes")
        reports = [run_case(name, env, qemu, variables, (args.bios_rom, args.vga_rom), args.timeout, frozen)
                   for name in CASES]
    finally:
        build()  # restore the normal artifacts, as tools/test.py does
    return 0 if all(report["passed"] for report in reports) else 1


if __name__ == "__main__":
    sys.exit(main())
