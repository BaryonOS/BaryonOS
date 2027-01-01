#!/usr/bin/env python3
"""H06-T3 native HW-INV inventory in QEMU, checked against independent oracles.

Boots the paired native-hw-inventory kernel and hw-inventory loader. The kernel
reports `HWINV:` markers and then halts without the isa-debug-exit port, so the
runner waits for HWINV:PASS, confirms QEMU is still running (no exit path was
taken), reads QEMU's own PCI view through QMP `query-pci` and quits.

Oracles per case: the CPUID vendor and hypervisor bit the runner configured,
the presence of the emulated VT-d unit (DMAR with one DRHD) and the kernel's
own ACPI marker, the TPM2 table that the runner gave (a table only, no TPM), and set equality of the PCI functions with `query-pci`
(address, vendor, device, class, subclass). The converted inventory must agree
with the log under `hw_evidence.pci_log_problem` and must be rejected by
`hw_evidence` as a virtual capture. QEMU evidence only; not physical hardware.

H06-T5 terminal fixtures boot the `plain` configuration with one injected
failure each (kernel panic, M2 kernel exception, HWINV:FAIL, missing kernel
file). Each must print its markers, be recognised as a protocol failure and
leave QEMU running: no terminal path may write the isa-debug-exit port.

H06-T6 case `image` boots the `plain` configuration from the removable-media
raw GPT/FAT32 image (tools/hw_inventory_image.py) on the same virtio-blk slot
instead of the virtual FAT directory, with the same oracles; the image SHA-256
must equal the recorded value before and after the run.

Cases `screen` and `screen-only` have a display (issue 2286). The text is read back from
the pixels of a screendump. In `screen` it must be the serial log; in `screen-only` the
serial port never gets ready and the picture is the only output. Every fixture that
reports a failure must also show it: the kernel in the picture, the loader through the
firmware, whose console is also the serial port here.
"""
from __future__ import annotations

import argparse
import json
import re
import os
from pathlib import Path
import shutil
import struct
import subprocess
import time
import uuid

from common import ROOT, BUILD, environment, firmware, qemu_machine, save_json, sha256, source_hash
from evidence_paths import qemu_report_command, report_error
from hw_evidence import HWINV_DETAIL, EvidenceError, _inventory, pci_log_problem
from hw_inventory_image import write_image
from hw_inventory import FAILURES, InventoryLogError, hwinv_lines, inventory_from_log
from inventory_screen import screen_text
from run import intel_iommu
from run_graphics import open_paused_qmp as open_qmp, run_reference

# A command/response buffer where many computers have it, and not where QEMU puts its own TPM.
TPM_TABLE = bytes(4) + (0x1_FD21_0040).to_bytes(8, "little") + (7).to_bytes(4, "little")
# An AMD unit at 00:00.2 for every device, and memory that the firmware keeps for the devices 01:00.0 to 01:00.7.
AMD_TABLE = (bytes((0, 0x28, 0, 0)) + bytes(8) + struct.pack("<BBHHHQHHI", 0x10, 0, 28, 2, 0x40, 0xFED80000, 0, 0, 0) + bytes((1, 0, 0, 0))
             + struct.pack("<BBHHHQQQ", 0x22, 7, 32, 0x100, 0x107, 0, 0x1000, 0x1000))
CASES = {
    # No VT-d unit, hypervisor bit cleared, AMD vendor string.
    "plain": dict(cpu="qemu64,vendor=AuthenticAMD,-hypervisor", vendor="AuthenticAMD", hypervisor="0",
                  # QEMU has no ownership register.
                  devices=["-device", "qemu-xhci,addr=0x9"], dmar="HWINV:ACPI:DMAR=ABSENT:DRHD=0", tpm="HWINV:ACPI:TPM2=ABSENT", interrupts="HWINV:ACPI:INTERRUPTS=NO_UNIT",
                  details=(r"IOMMU:00:01\.0:TABLE", r"BAR:00:01\.0:0:.*", r"LEGACY:00:09\.0:(?:ABSENT|UNCLEAR)"),
                  acpi="ACPI:UNAVAILABLE:NO_DMAR"),
    # One VT-d unit, hypervisor bit set, Intel vendor string, and an xHCI
    # function behind a PCIe root port (bus 1, bridge header type 1).
    "iommu": dict(cpu="qemu64,vendor=GenuineIntel", vendor="GenuineIntel", hypervisor="1",
                  devices=["-device", intel_iommu(),
                           "-device", "pcie-root-port,id=rp1,bus=pcie.0,chassis=1,addr=0x6",
                           "-device", "qemu-xhci,id=inv-xhci,bus=rp1",
                           # A disk behind a port of its own.
                           "-device", "pcie-root-port,id=rp2,bus=pcie.0,chassis=2,addr=0x7",
                           "-blockdev", "driver=null-co,node-name=empty,size=16777216,read-zeroes=on",
                           "-device", "nvme,serial=none,drive=empty,bus=rp2",
                           # Firmware tables that take over hotplug hide what a slot says of itself.
                           "-global", "ICH9-LPC.acpi-pci-hotplug-with-bridge-support=off",
                           "-acpitable", "sig=TPM2,rev=4,data=tpm2.bin"],
                  # The disk: its port with a full slot and the checks off, its IOMMU, MSI-X and registers.
                  details=(r"UNIT:0:CAP=.*", r"UNIT:0:ECAP=.*", r"DMAR:024:.*", r"PORT:00:07\.0:020200:14:1",
                           r"ERRORS:00:07\.0:....:....:0000", r"ACS:00:07\.0:....:0000", r"IOMMU:01:00\.0:OK", r"CFG:02:00\.0:00:....0[0-9a-f]{2}7",
                           r"IOMMU:02:00\.0:OK", r"MSIX:02:00\.0:....:00002000:00003000", r"BAR:02:00\.0:0:[0-9a-f]{7}4",
                           # Only a controller on bus 0 is asked.
                           r"LEGACY:01:00\.0:UNCLEAR"),
                  tpm="HWINV:ACPI:TPM2=7:00000001fd210040", interrupts="HWINV:ACPI:INTERRUPTS=CLOSABLE",
                  dmar="HWINV:ACPI:DMAR=PRESENT:DRHD=1", acpi="ACPI:DISCOVERY:MCFG_DMAR"),
}
CASES["amd"] = CASES["plain"] | dict(
    devices=["-acpitable", "sig=IVRS,rev=2,data=ivrs.bin"], details=(r"IVRS:024:00280000.*", r"IVRS:048:010000002207200000010701", r"IVRS:054:.*"))
CASES["image"] = CASES["plain"]  # same machine; only the boot medium differs
DISPLAY = ["-device", "VGA,id=picture"]
CASES["screen"] = CASES["iommu"] | dict(devices=[*CASES["iommu"]["devices"], *DISPLAY])
# Its IOMMU has no table for interrupts.
CASES["screen-only"] = CASES["screen"] | dict(
    interrupts="HWINV:ACPI:INTERRUPTS=HARDWARE",
    devices=["-device", intel_iommu(interrupts=False), *CASES["iommu"]["devices"][2:], *DISPLAY[:-1], "VGA,id=picture,xres=1920,yres=1080",
             # As many functions as a real computer has, and an empty slot.
             *(part for slot in range(8, 24) for part in ("-device", f"pcie-root-port,chassis={slot},addr={slot:#x}")),
             # The line status register of COM1 always reads zero: the port never gets ready.
             "-chardev", "null,id=stuck", "-device", "isa-debugcon,iobase=0x3fd,readback=0,chardev=stuck"],
    serial="none")
NO_PICTURE = "This display cannot show the result. Only the serial port gets it."
DONE = "COMPLETE. NOTHING WAS WRITTEN TO A DISK. TAKE A PHOTO, THEN TURN THE COMPUTER OFF."
STOPPED = DONE.replace("COMPLETE", "STOPPED EARLY")
SERIAL_TIMEOUT_ARMED = "HWINV:FIXTURE:SERIAL_TIMEOUT_ARMED"
# Fixture -> (kernel feature of its build, ordered marker prefixes, ESP file to remove).
FIXTURES = {
    "panic": ("test-hwinv-panic", ("BOOTINFO:OK", "M2:PANIC_LINE:", "M1:FAIL:KERNEL_PANIC"), None),
    "m2-fault": ("test-hwinv-m2-fault", ("M2:FAULT:KERNEL_UD:PASS", "M2:FAIL:KERNEL_EXCEPTION"), None),
    "hwinv-fail": ("test-hwinv-fail", ("M2:PASS", "HWINV:BEGIN", "HWINV:FAIL:FIXTURE"), None),
    # H06-T7: after this marker every transmit poll reports busy; the bounded UART wait
    # must then halt silently, so no failure marker can follow and the log stays truncated.
    "serial-timeout": ("test-hwinv-serial-timeout", ("M2:PASS", "HWINV:BEGIN", SERIAL_TIMEOUT_ARMED), None),
    # Loader M1:FAIL before ExitBootServices, on the unmodified production build.
    "missing-kernel": ("native-hw-inventory", ("Stopped before the program began: KERNEL_OPEN", "M1:FAIL:KERNEL_OPEN"),
                       "kernel.elf"),
}
KERNEL_SCREEN = ("panic", "m2-fault", "hwinv-fail")  # fixtures that end with a picture of the kernel
REQUIRED = ("BOOT:EBS_OK", "KERNEL:ENTRY", "BOOTINFO:OK", "M2:PASS", "HWINV:BEGIN", "HWINV:PASS")
# All that the screen may show beside the lines that `hw_inventory.py` parses. People take a
# photo of it, so a new line needs a look at what it tells about the computer.
SCREEN_LINES = re.compile(
    r"BOOT:EBS_OK|KERNEL:ENTRY|BOOTINFO:OK|KS-0[123]:PASS|ACPI:DISCOVERY:[A-Z_]+|"
    r"CPU:(?:INTEL|AMD|OTHER|GUEST|(?:VERSION|MICROCODE):[0-9A-F]{16}|"
    r"(?:NOT_OPEN|CLOSED|MEASURE_NOT_ON|MICROCODE_TOO_OLD|NEEDS_TABLES|LIMIT|UNKNOWN)(?::[A-Z_]+)+)|"
    r"DEVICE-EXECUTION:BLOCKED:[A-Z_]+|M[12]:PASS|HWINV:(BEGIN|PASS)|HWINV:CPUID:VENDOR=[A-Z]{12}:HYPERVISOR=[01]|"
    r"HWINV:SECUREBOOT=(0|1|ABSENT)|HWINV:ACPI:DMAR=[A-Z]+:DRHD=[0-9]+|HWINV:PCI:COUNT=[0-9]+|"
    r"HWINV:ACPI:TPM2=(ABSENT|UNCLEAR|[0-9]+:[0-9A-F]{16})|"
    r"HWINV:ACPI:INTERRUPTS=(CLOSABLE|NO_UNIT|FIRMWARE|HARDWARE|IN_USE|UNUSABLE)|"
    r"HWINV:PCI:0000:[0-9A-F]{2}:[0-9A-F]{2}\.[0-7](:[0-9A-F]{4}){2}(:[0-9A-F]{2}){4}|" + HWINV_DETAIL.pattern, re.IGNORECASE)
TIMEOUT_S = 120  # protocol HW-INV step S4


def qmp_functions(buses: list) -> set[tuple[str, str, str, str, str]]:
    """(address, vendor, device, class, subclass) of every function in a query-pci reply."""
    found = set()

    def walk(devices: list) -> None:
        for entry in devices:
            klass = entry["class_info"]["class"]
            address = f"0000:{entry['bus']:02x}:{entry['slot']:02x}.{entry['function']:x}"
            found.add((address, f"{entry['id']['vendor']:04x}", f"{entry['id']['device']:04x}",
                       f"{klass >> 8:02x}", f"{klass & 0xff:02x}"))
            bridge = entry.get("pci_bridge")
            if bridge is not None:
                walk(bridge.get("devices", []))

    for bus in buses:
        walk(bus["devices"])
    return found


def evaluate(text: str, case: str, qmp_pci: set | None, alive_at_pass: bool) -> tuple[dict, dict | None, str | None]:
    """Return (checks, inventory, error) for one captured serial log."""
    spec = CASES[case]
    lines = [line for line in text.replace("\r", "").splitlines()]
    checks: dict[str, bool] = {}
    positions = [next((i for i, line in enumerate(lines) if line == marker), -1) for marker in REQUIRED]
    checks["required_markers_in_order"] = -1 not in positions and positions == sorted(positions)
    checks["single_ebs"] = sum("BOOT:EBS_OK" in line for line in lines) == 1
    checks["no_failure_marker"] = not any(marker in line for line in lines for marker in FAILURES)
    checks["kernel_acpi_marker"] = spec["acpi"] in lines
    checks["halted_without_exit_port"] = alive_at_pass
    try:
        inventory = inventory_from_log(text)
    except InventoryLogError as error:
        return checks | {"inventory_converted": False}, None, str(error)
    checks["inventory_converted"] = True
    block = hwinv_lines(text)
    screen = any("VGA" in device for device in spec["devices"])
    checks["loader_names_missing_picture"] = (NO_PICTURE in lines) == (not screen)
    checks["cpuid_matches_configuration"] = block[1] == (
        f"HWINV:CPUID:VENDOR={spec['vendor']}:HYPERVISOR={spec['hypervisor']}")
    # The emulator offers no microcode bit, so no such measure may be called available.
    intel = spec["vendor"] == "GenuineIntel"
    checks["processor_plan_fails_closed"] = (
        ("CPU:INTEL" if intel else "CPU:AMD") in lines and ("CPU:GUEST" in lines) == (spec["hypervisor"] == "1")
        and ("CPU:NEEDS_TABLES:KERNEL_MEMORY" in lines) == intel
        and any(line.startswith("CPU:MICROCODE_TOO_OLD:") and ":BETWEEN_PROGRAMS:" in line for line in lines))
    checks["secure_boot_not_claimed"] = inventory["secure_boot"] in ("disabled", "unknown")
    checks["dmar_matches_configuration"] = block[3] == spec["dmar"]
    checks["tpm_matches_configuration"] = block[4] == spec["tpm"]
    checks["interrupts_match_configuration"] = block[5] == spec["interrupts"]
    checks["details_match_configuration"] = all(
        sum(re.fullmatch("HWINV:" + wanted, line) is not None for line in block) == 1 for wanted in spec["details"])
    # Some firmware leaves the memory decoding of the USB controller off; then the kernel must not read it.
    decoding = {line[10:17] for line in block if line.startswith("HWINV:CFG:") and int(line[-1], 16) & 2}
    checks["usb_registers_read_only_when_decoded"] = all(
        line.endswith(":UNCLEAR") == (line[13:15] != "00" or line[13:20] not in decoding)
        for line in block if line.startswith("HWINV:LEGACY:"))
    checks["log_binding"] = pci_log_problem(lines, inventory["pci"], required=True) is None
    ours = {(f["address"], f["vendor"], f["device"], f["class"], f["subclass"]) for f in inventory["pci"]}
    checks["pci_equals_qmp_query_pci"] = qmp_pci is not None and ours == qmp_pci
    try:
        _inventory(json.dumps(inventory).encode())
        checks["rejected_as_virtual_capture"] = False
    except EvidenceError as error:
        checks["rejected_as_virtual_capture"] = str(error).startswith("virtual capture")
    return checks, inventory, None


def marker_matches(line: str, marker: str) -> bool:
    """A marker ending in ':' carries a value and needs a non-empty suffix; any other marker
    must be the whole line, so `M2:PASSED` or `HWINV:BEGIN_X` never stand in for it."""
    if marker.endswith(":"):
        return line.startswith(marker) and len(line) > len(marker)
    return line == marker


def evaluate_fixture(text: str, fixture: str, alive: bool) -> dict:
    """Checks for one terminal-fixture log: markers in order, failure seen, no exit port."""
    lines = text.replace("\r", "").splitlines()
    positions = [next((i for i, line in enumerate(lines) if marker_matches(line, marker)), -1)
                 for marker in FIXTURES[fixture][1]]
    # A serial timeout leaves no failure marker: the protocol must reject the truncated block.
    expected = ("log needs exactly one HWINV:BEGIN and one HWINV:PASS" if fixture == "serial-timeout"
                else "log reports ")
    try:
        inventory_from_log(text)
        rejected = False
    except InventoryLogError as error:
        rejected = str(error).startswith(expected)
    checks = {"fixture_markers_in_order": -1 not in positions and positions == sorted(positions),
              "no_hwinv_pass": "HWINV:PASS" not in lines,
              "protocol_failure_recognised": rejected,
              "halted_without_exit_port": alive}
    if fixture == "serial-timeout":
        # Nothing may follow the armed marker: the next write is the one that timed out.
        checks["silent_after_injection"] = lines.count(SERIAL_TIMEOUT_ARMED) == 1 and lines[-1] == SERIAL_TIMEOUT_ARMED
    return checks


def cpu_halted(control) -> bool:
    """HMP `info registers` reports the x86 halt state as `HLT=1`; -smp 1, so one CPU."""
    reply = control.command("human-monitor-command", {"command-line": "info registers"})
    return isinstance(reply, str) and re.search(r"\bHLT=1\b", reply) is not None


def evaluate_screen(shown: tuple | None, text: str, status: str, qmp_pci: set | None, spec: dict) -> dict:
    """Checks for the text read from the screen: `shown` is (header, log), `text` the serial log."""
    if shown is None:
        return {"screen_readable": False}
    header, log = shown
    checks = {"screen_readable": True, "screen_status": header[1:] == [status, ""]}
    if status == DONE:
        checks["screen_shows_known_lines_only"] = all(SCREEN_LINES.fullmatch(line) for line in log)
    lines = text.replace("\r", "").splitlines()
    if lines:
        serial = [line.upper() for line in lines[lines.index("KERNEL:ENTRY"):]] if "KERNEL:ENTRY" in lines else None
        checks["screen_equals_serial_log"] = log == serial
    else:
        checks["screen_markers_in_order"] = [line for line in log if line in REQUIRED] == list(REQUIRED[1:])
        # Nothing else checks this block when the serial log is empty.
        block = log[log.index("HWINV:BEGIN"):] if "HWINV:BEGIN" in log else []
        count = next((place for place, line in enumerate(block) if line.startswith("HWINV:PCI:COUNT=")), 0)
        checks["screen_inventory_complete"] = (
            len(block) > 8 and count > 6
            and block[1] == f"HWINV:CPUID:VENDOR={spec['vendor']}:HYPERVISOR={spec['hypervisor']}".upper()
            and block[2] in ("HWINV:SECUREBOOT=0", "HWINV:SECUREBOOT=ABSENT")
            and block[3] == spec["dmar"] and block[4] == spec["tpm"].upper()
            and block[5] == spec["interrupts"]
            and all(line.startswith("HWINV:PCI:0") for line in block[6:count])
            and block[count] == f"HWINV:PCI:COUNT={count - 6}" and block[-1] == "HWINV:PASS")
    if qmp_pci is not None:
        found = [line.removeprefix("HWINV:PCI:") for line in log if line.startswith("HWINV:PCI:0")]
        wanted = {":".join(function).upper() for function in qmp_pci}
        checks["screen_pci_equals_qmp_query_pci"] = (
            {line.rsplit(":", 2)[0] for line in found} == wanted and len(found) == len(wanted)
            and f"HWINV:PCI:COUNT={len(wanted)}" in log)
    return checks


def read_screen(control, directory: Path, deadline: float) -> tuple | None:
    """The text once the inventory has ended; the last picture stays as evidence."""
    while True:
        control.command("screendump", {"filename": "screen.ppm"})
        magic, size, maximum, pixels = (directory / "screen.ppm").read_bytes().split(b"\n", 3)
        width, height = map(int, size.split())
        if magic != b"P6" or maximum != b"255" or len(pixels) != width * height * 3:
            raise ValueError("Not a complete screendump")
        shown = screen_text(width, height, pixels)
        if (shown is not None and shown[0][1] in (DONE, STOPPED)) or time.monotonic() >= deadline:
            return shown
        time.sleep(0.5)


def run_case(case: str, *, build_directory: Path = BUILD, run_root: Path | None = None,
             machine: str | None = None) -> dict:
    if case not in CASES and case not in FIXTURES:
        raise ValueError("Unknown HW-INV case")
    feature, _, removed = FIXTURES.get(case, ("native-hw-inventory", (), None))
    machine = qemu_machine(machine)
    build_directory = Path(build_directory).resolve(strict=True)
    run_root = (build_directory / "run") if run_root is None else Path(run_root).resolve()
    frozen = source_hash()
    manifest = json.loads((build_directory / "manifest.json").read_text())
    if (manifest.get("kernel_feature") != feature
            or manifest.get("loader_feature") != "hw-inventory"
            or manifest.get("source_sha256") != frozen):
        raise ValueError(f"Build the paired {feature} profile on the current source first")
    directory = run_root / f"hwinv-{case}-{uuid.uuid4().hex[:10]}"
    if len(os.fsencode(directory / "qmp.sock")) >= 104:
        raise ValueError("Private QMP socket path too long; choose a short --run-root")
    directory.mkdir(parents=True)
    shutil.copytree(build_directory / "esp", directory / "esp")
    if (sha256(directory / "esp/kernel.elf") != manifest["kernel"]["sha256"]
            or sha256(directory / "esp/EFI/BOOT/BOOTX64.EFI") != manifest["loader"]["sha256"]):
        raise ValueError("HW-INV build artifacts changed")
    medium = "fat:esp"
    (directory / "tpm2.bin").write_bytes(TPM_TABLE)
    (directory / "ivrs.bin").write_bytes(AMD_TABLE)
    image = None
    if case == "image":
        image = write_image(build_directory, directory / "hw-inventory.img")
        medium = "hw-inventory.img"
    if removed is not None:
        (directory / "esp" / removed).unlink()
    save_json(directory / "build-manifest.json", manifest)
    code, variables = firmware()
    for source, name in ((code, "OVMF_CODE.fd"), (variables, "OVMF_VARS.fd")):
        shutil.copy2(source, directory / name)
    env = environment()
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if qemu is None:
        raise RuntimeError("Missing QEMU")
    spec = CASES.get(case, CASES["plain"])
    if case in KERNEL_SCREEN or case == "missing-kernel":
        spec = spec | dict(devices=DISPLAY)
    has_screen = case in KERNEL_SCREEN or case.startswith("screen")
    arguments = [qemu, "-machine", machine, "-accel", "tcg,thread=single", "-cpu", spec["cpu"],
                 "-smp", "1", "-m", "256M", "-nodefaults", "-display", "none", "-monitor", "none",
                 "-serial", spec.get("serial", "stdio"), "-nic", "none", "-no-reboot", "-S", *spec["devices"],
                 "-qmp", "unix:qmp.sock,server=on,wait=off",
                 "-drive", "if=pflash,unit=0,format=raw,readonly=on,file=OVMF_CODE.fd",
                 "-drive", "if=pflash,unit=1,format=raw,file=OVMF_VARS.fd",
                 "-drive", f"if=virtio,index=0,format=raw,readonly=on,file={medium}",
                 # Present only so an unexpected exit-port write ends QEMU and fails the case.
                 "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04"]
    start = time.monotonic()
    deadline = start + TIMEOUT_S
    failure = None
    qmp_pci = None
    alive_at_pass = False
    halted = False
    shown = None
    trace: list = []
    rc = None
    qmp_attempts = 0
    with (directory / "serial.txt").open("wb") as stdout, (directory / "stderr.txt").open("wb") as stderr:
        process = subprocess.Popen(arguments, cwd=directory, env=env, stdout=stdout,
                                   stdin=subprocess.DEVNULL, stderr=stderr, bufsize=0)
        control = None
        try:
            control, qmp_attempts = open_qmp(directory / "qmp.sock", deadline, process)
            control.command("cont")  # the guest starts only after a verified QMP bootstrap
            while "serial" not in spec:
                lines = (directory / "serial.txt").read_bytes().decode("utf-8", "replace").splitlines()
                if any(line.rstrip("\r") == "HWINV:PASS" or any(m in line for m in FAILURES) for line in lines):
                    break
                # The serial-timeout fixture ends silently: wait for the vCPU to reach HLT instead.
                if (case == "serial-timeout" and any(line.rstrip("\r") == SERIAL_TIMEOUT_ARMED for line in lines)
                        and cpu_halted(control)):
                    break
                if time.monotonic() >= deadline or process.poll() is not None:
                    raise RuntimeError("HW-INV did not reach HWINV:PASS or a failure marker")
                time.sleep(0.05)
            if has_screen:
                shown = read_screen(control, directory, deadline)
            time.sleep(1.0)  # a halted guest stays up; an exit-port write would end QEMU here
            alive_at_pass = process.poll() is None
            if alive_at_pass:
                if case in CASES:
                    qmp_pci = qmp_functions(control.command("query-pci"))
                else:
                    halted = cpu_halted(control)
                control.command("quit")
            rc = process.wait(timeout=max(0.1, deadline - time.monotonic()))
        except Exception as error:  # recorded in the report; the case fails
            failure = report_error(error, build=run_root)
        finally:
            if process.poll() is None:
                process.kill()
                process.wait(timeout=10)
            rc = process.returncode if rc is None else rc
            if control is not None:
                trace = control.trace
                control.close()
    text = (directory / "serial.txt").read_bytes().decode("utf-8", "replace")
    if "serial" in spec:
        checks, inventory, error = {"serial_stays_silent": not text, "halted_without_exit_port": alive_at_pass}, None, None
    elif case in CASES:
        checks, inventory, error = evaluate(text, case, qmp_pci, alive_at_pass)
    else:
        checks, inventory, error = evaluate_fixture(text, case, alive_at_pass), None, None
        checks["cpu_halted"] = halted  # a terminal path ends in CLI/HLT, not a spin or a reset
    if has_screen:
        checks |= evaluate_screen(shown, text, DONE if case in CASES else STOPPED, qmp_pci, spec)
    checks["source_unchanged"] = source_hash() == frozen
    if image is not None:
        checks["image_unchanged"] = sha256(directory / "hw-inventory.img") == image["image_sha256"]
    checks["clean_exit_after_quit"] = rc == 0  # QMP quit ends QEMU with 0; crash/signal/exit port do not
    if inventory is not None:
        save_json(directory / "inventory.json", inventory)
    save_json(directory / "qmp-trace.json", trace)
    reference = run_reference(directory, build_directory)
    report = dict(
        scope="QEMU HW-INV inventory by the own IF0 kernel; not physical hardware or a hardware record",
        case=case, kernel_feature=feature, image=image, removed_esp_file=removed, passed=failure is None and error is None and all(checks.values()), checks=checks,
        error=failure, inventory_error=error, qmp_pci=sorted(qmp_pci) if qmp_pci is not None else None,
        screen=dict(header=shown[0], log=shown[1]) if shown is not None else None,
        command=qemu_report_command(arguments), machine=machine, raw_qemu_exit=rc,
        qmp_bootstrap_attempts=qmp_attempts, duration_s=time.monotonic() - start,
        source_fingerprint_version=3, source_sha256=frozen,
        base_commit=subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
        qemu_version=subprocess.check_output([qemu, "--version"], env=env, text=True).strip(),
        firmware=dict(code=code.name, code_sha256=sha256(code)), run_directory=reference, stdout=text,
        artifacts={p.relative_to(directory).as_posix(): sha256(p)
                   for p in directory.rglob("*") if p.is_file() and "esp" not in p.parts})
    save_json(directory / "result.json", report)
    save_json(build_directory / f"hw-inventory-{case}-result.json", report)
    print(text, end="")
    print(f"HW-INV {case}: passed={report['passed']} raw={rc}; {reference}")
    for name, ok in checks.items():
        if not ok:
            print("  failed check:", name)
    if failure or error:
        print(" ", failure or error)
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--case", choices=("all", *CASES, *FIXTURES), default="all",
                        help="all = the inventory cases; each fixture needs its own build")
    parser.add_argument("--run-root", type=Path, default=None)
    parser.add_argument("--machine", default=None)
    args = parser.parse_args()
    selected = tuple(CASES) if args.case == "all" else (args.case,)
    reports = [run_case(case, run_root=args.run_root, machine=args.machine) for case in selected]
    raise SystemExit(0 if all(report["passed"] for report in reports) else 1)
