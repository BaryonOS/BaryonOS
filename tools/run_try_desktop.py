#!/usr/bin/env python3
"""The start that tries the desktop and changes nothing on the computer (#667).

`native-window-session-try` starts from a USB stick on a machine with an IOMMU, a USB
keyboard, a TPM and four disks: the stick, an NVMe disk behind a root port, a SATA disk
and a virtio disk in the slot where the installed product finds its own. The guest may
write to all of them. A document is typed and saved over USB, and after the power cut

* every disk equals its copy from before the start, and QEMU counted no write, flush or
  discard on any of them, and no read on the three internal disks;
* the UEFI variables are byte for byte those that the firmware alone leaves: it writes a
  counter and its list of devices at each start, also when the stick holds no program;
* the TPM has the same records, indexes and persistent keys.

The machine starts twice, and in the second start the saved document of the first is gone.
The control starts the ordinary product image on the same machine and must fail the
comparison, or the comparison proves nothing.

`--usb-off` does the same with `native-window-session-try-keyboard`, which never starts USB. The
first start has a keyboard outside USB, which must save the document. The second has only the USB
keyboard, and must say that no keyboard works. QEMU's trace must show no start of the USB
controller after that of the firmware. Disposable images only, no network device."""
from __future__ import annotations
import argparse
import re
import shutil
import struct
import sys
import time
from pathlib import Path

from common import BUILD, environment, firmware, save_json, sha256, sha256_bytes, source_hash
from evidence_paths import build_reference, qemu_report_command, report_error
from hw_inventory_image import product_image
from run import intel_iommu_args
import run_tpm
import run_window_session_net as net
import tpm_seed
import volume_disk

TRY, PRODUCT = "native-window-session-try", "native-window-session-net"
USB_OFF = f"{TRY}-keyboard"
FIRMWARE = "firmware only"
OUT = BUILD / "run/try-desktop"
STICK, INTERNAL = "stick", ("nvme", "sata", "volume")
SHOWN = re.compile(rb"^WINDOW:SETTINGS:SHOWN:0*[1-9]\d*\r?$", re.M)
SAVED = [b"COUNT:%020d" % 1, b"OBJECT:%020d" % 0, b"LENGTH:%020d" % 5]
COUNTERS = ("rd_operations", "wr_operations", "flush_operations", "unmap_operations")


class Typed(net.RelinkFault):
    """Open a new document, type five letters and save it, all on the USB keyboard."""
    KEYS = [["ret"], ["h"], ["e"], ["l"], ["l"], ["o"], ["ctrl", "s"]]
    typing = True

    def picture(self, name: str) -> bytes:
        self.qmp.command("screendump", {"filename": name})
        return (self.run_dir / name).read_bytes()

    def __call__(self, serial, process):
        if SHOWN.search(serial) is None or len(self.actions) > len(self.KEYS):
            return
        if self.qmp is None:
            self.qmp, self.directory = self.connect(self.run_dir, process, self.deadline)
        if self.typing and len(self.actions) < len(self.KEYS):
            # Files takes a key once its page stands still.
            before, same = None, 0
            while same < 2:
                if time.monotonic() > self.deadline:
                    raise ValueError("the screen keeps changing")
                time.sleep(1)
                shown = self.picture("screen.ppm")
                before, same = shown, same + 1 if shown == before else 0
            keys = self.KEYS[len(self.actions)]
            self.qmp.command("send-key", {"keys": [{"type": "qcode", "data": key} for key in keys], "hold-time": 80})
            self.actions.append(dict(keys=keys))
        elif not self.typing or saved(serial):
            time.sleep(5)
            self.picture("end.ppm")
            stats = self.qmp.command("query-blockstats")
            self.actions = [*self.actions, *[None] * (len(self.KEYS) - len(self.actions)),
                            {entry["device"]: {name: entry["stats"][name] for name in COUNTERS}
                             for entry in stats if entry.get("device")}]

    def done(self) -> dict | None:
        return self.actions[-1] if len(self.actions) > len(self.KEYS) else None


class Watched(Typed):
    """The control only starts: its USB stays off beside an NVMe disk behind a bridge (U10)."""
    typing = False


class Idle(net.RelinkFault):
    """No program of ours runs. The firmware gets more time than it needs to find that out."""
    SECONDS = 40

    def __call__(self, serial, process):
        if not self.actions and time.monotonic() - self.started > self.SECONDS:
            self.actions = [None] * (len(Typed.KEYS) + 1)


def saved(serial: bytes) -> bool:
    return re.findall(rb"^SAVE:ACK:(\S+?)\r?$", serial, re.M) == SAVED


def changed(before: dict, after: dict, counters: dict) -> list[str]:
    """Every difference that the computer kept, and every request that reached one of its disks."""
    found = [name for name in before if before[name] != after[name]]
    for disk in (STICK, *INTERNAL):
        wrote = [name for name in COUNTERS if counters[disk][name] and (disk != STICK or name != "rd_operations")]
        found += [f"{disk}:{name}" for name in wrote]
    return found


def tpm_facts(binary, env, state: Path) -> dict:
    """The records of BaryonOS, and every NV index and persistent key of anyone."""
    with tpm_seed.server(binary, env, state) as tpm:
        handles = {}
        for first in (0x01000000, 0x81000000):
            reply = tpm.ok("GetCapability", params=struct.pack(">III", 1, first, 64))
            if reply[10]:
                raise ValueError("the TPM has more handles than one reply holds")
            found = struct.unpack(f">{(len(reply) - 19) // 4}I", reply[19:])
            handles[f"{first:#x}"] = [handle for handle in found if handle >> 24 == first >> 24]
        names = {f"{index:#x}": [str(part) if isinstance(part, int) else part.hex() for part in tpm.public(index)]
                 for index in handles["0x1000000"]}
        return dict(records=tpm_seed.observe(tpm), handles=handles, names=names)


def machine(directory: Path, variables: bytes, qemu: str, roms: tuple, control: Path, usb: bool = True) -> list[str]:
    for source, target in zip((firmware()[0], *roms), ("OVMF_CODE.fd", "bios-256k.bin", "VGA.rom")):
        shutil.copyfile(source, directory / target)
    (directory / "OVMF_VARS.fd").write_bytes(variables)
    base = net.machine_args("default")
    if usb:
        base[base.index("-machine") + 1] += ",i8042=off"
    # As on a computer: no processor there names a hypervisor.
    base[base.index("-cpu") + 1] += ",-hypervisor"
    drive = "if=none,format=raw,cache=writeback,discard=unmap,id={0},file={0}.img"
    return [qemu, "-L", ".", *base, "-nodefaults", "-display", "none", "-monitor", "none",
            "-serial", "file:serial.txt", "-no-reboot", "-nic", "none", "-qmp", "unix:qmp.sock,server=on,wait=off",
            "-device", "VGA,vgamem_mb=16,romfile=VGA.rom,addr=0x2",
            "-drive", "if=pflash,unit=0,format=raw,readonly=on,file=OVMF_CODE.fd",
            "-drive", "if=pflash,unit=1,format=raw,file=OVMF_VARS.fd",
            *intel_iommu_args(), "-device", "qemu-xhci,id=xhci,addr=0xa", *(["-device", "usb-kbd,bus=xhci.0"] if usb else []),
            "-D", "trace.txt", "-trace", "usb_xhci_run", "-trace", "usb_xhci_stop",
            "-drive", drive.format(STICK), "-device", f"usb-storage,bus=xhci.0,drive={STICK},bootindex=0",
            "-drive", drive.format("nvme"), "-device", "pcie-root-port,id=rp,addr=0x3,chassis=1",
            "-device", "nvme,drive=nvme,serial=NOS-TRY-NVME,bus=rp",
            "-drive", drive.format("sata"), "-device", "ide-hd,drive=sata,bus=ide.0",
            "-drive", drive.format("volume"),
            "-device", "virtio-blk-pci,drive=volume,addr=0x5,disable-legacy=on,num-queues=1,queue-size=8,"
                       "serial=NOS-SYSTEM-TEST",
            *net.tpm_args(control, directory)]


def start(name: str, feature: str, stick: bytes, variables: bytes, env: dict, qemu: str, roms: tuple, timeout: int,
          report: dict, *, usb: bool = True) -> bytes:
    """One start with fresh disks; returns the UEFI variables that it left."""
    directory = OUT / name
    directory.mkdir()
    (directory / f"{STICK}.img").write_bytes(stick)
    # No partition table and no zeroes: a disk with data that nothing here knows.
    for disk in ("nvme", "sata"):
        (directory / f"{disk}.img").write_bytes(b"".join(b"%s %011d\n" % (disk.encode(), at) for at in range(1 << 20)))
    # The empty volume that the installed product would take and format.
    volume_disk.create_image(directory / "volume.img", "empty", volume_disk.scope_for(PRODUCT))
    binary, tpm_env = run_tpm.swtpm(env)
    state = run_tpm.fresh_state()
    tpm_seed.seed(binary, tpm_env, state, "update-provisioned")

    def facts() -> dict:
        disks = {disk: sha256(directory / f"{disk}.img") for disk in (STICK, *INTERNAL)}
        return dict(disks, tpm=tpm_facts(binary, tpm_env, state),
                    variables=sha256(directory / "OVMF_VARS.fd"))
    entry = report[name] = dict(feature=feature)
    command = machine(directory, variables, qemu, roms, state / "ctrl.sock", usb)
    before = facts()
    hook = {TRY: Typed, PRODUCT: Watched, FIRMWARE: Idle, USB_OFF: Watched if usb else Typed}[feature]
    with run_tpm.backend(entry, state, base_env=env):
        result = net.stopped_boot("try", command, directory, env, timeout,
                                  lambda _case, _serial, evidence: (len(evidence["actions"]) > len(Typed.KEYS), None),
                                  hook=hook)
    after = facts()
    output = result["serial"]
    entry.update(command=qemu_report_command(command), run_directory=build_reference(directory, BUILD),
                 duration_s=result["duration_s"], serial_sha256=sha256_bytes(output), before=before, after=after)
    if result["control_error"] or not result["alive"] or not result["settle_completed"]:
        raise ValueError(f"{name}: {result['control_error'] or 'the desktop did not finish the journey'}")
    if feature == FIRMWARE:
        if b"BOOT:" in output:
            raise ValueError(f"{name}: a loader ran")
        return (directory / "OVMF_VARS.fd").read_bytes()
    entry["counters"] = result["evidence"]["actions"][-1]
    entry["changed"] = changed(before, after, entry["counters"])
    if feature in (TRY, USB_OFF):
        for line in (b"TRY:MEMORY_DISK", b"USB:READY" if feature == TRY else b"USB:KEPT_OFF",
                     *[b"INPUT:SHOWN:0*10a"] * (feature == USB_OFF and usb)):
            if re.search(rb"^" + line, output, re.M) is None:
                raise ValueError(f"{name}: no line {line.decode()}")
        # The new document takes the first place in both starts, so the second start knows nothing of the first.
        if (feature == TRY or not usb) and not saved(output):
            raise ValueError(f"{name}: the document was not saved as the first one")
        events = (directory / "trace.txt").read_text(encoding="ascii").split()
        if feature == USB_OFF and (b"USB:STARTED" in output or events.count("usb_xhci_run") > 1
                                   or events[-1:] != ["usb_xhci_stop"]):
            raise ValueError(f"{name}: USB did not stay off: {events}")
    return (directory / "OVMF_VARS.fd").read_bytes()


def judge(report: dict) -> None:
    first, second, control = (report[name]["changed"] for name in ("first", "second", "control"))
    if {*first, *second} - {"variables"}:
        raise ValueError(f"the start changed the computer: {first}, {second}")
    if not {"volume", "volume:wr_operations"} <= set(control):
        raise ValueError(f"the product image left the same disks alone, so this machine proves nothing: {control}")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--timeout", type=int, default=600)
    parser.add_argument("--usb-off", action="store_true", help="the profile that never starts USB")
    args = parser.parse_args()
    tried = USB_OFF if args.usb_off else TRY
    from build import build
    frozen, env = source_hash(), environment()
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if not qemu:
        raise RuntimeError("qemu-system-x86_64 not found")
    shutil.rmtree(OUT, ignore_errors=True)
    OUT.mkdir(parents=True)
    report = dict(schema_version=1, source_sha256=frozen, passed=False)
    try:
        sticks = {}
        for feature in (PRODUCT, tried):
            build(kernel_feature=feature)
            esp = BUILD / "esp"
            sticks[feature] = product_image((esp / "kernel.elf").read_bytes(), (esp / "EFI/BOOT/BOOTX64.EFI").read_bytes())
        report["image_sha256"] = sha256_bytes(sticks[tried])
        (OUT / ("baryon-os-try-keyboard.img" if args.usb_off else "baryon-os-try.img")).write_bytes(sticks[tried])
        rest = env, qemu, (args.bios_rom, args.vga_rom), args.timeout, report
        # The same stick with a start file that no firmware accepts.
        sticks[FIRMWARE] = product_image((BUILD / "esp/kernel.elf").read_bytes(), b"no program")
        variables = firmware()[1].read_bytes()
        for name in ("first", "second"):
            usb = not args.usb_off or name == "second"
            alone = start(f"{name}-firmware", FIRMWARE, sticks[FIRMWARE], variables, *rest, usb=usb)
            variables = start(name, tried, sticks[tried], variables, *rest, usb=usb)
            if variables != alone:
                raise ValueError(f"{name}: the UEFI variables are not those that the firmware alone leaves")
        start("control", PRODUCT, sticks[PRODUCT], variables, *rest)
        judge(report)
        report["passed"] = source_hash() == frozen
    except Exception as error:
        report["error"] = report_error(error)
    finally:
        build()  # restore the normal artifacts, as tools/test.py does
    save_json(OUT / "report.json", report)
    print(f"try desktop: passed={report['passed']} {report.get('error', '')}")
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    sys.exit(main())
