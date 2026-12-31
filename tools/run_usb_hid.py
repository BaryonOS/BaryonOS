#!/usr/bin/env python3
"""USB keyboards and mice on the native kernel in QEMU: input, unplugging, hubs and refusals.

One image serves every case: it shows each change of input on the serial line and stops when
Escape is released. QMP uses private process pipes and one shared deadline. Input comes from
QEMU's documented input-send-event command, never from the PS/2 keyboard.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import subprocess
import time

from common import BUILD, save_json, sha256, source_hash
from run_graphics import QmpPipe

FEATURE = "native-xhci-probe"
BOOT = ("BOOT:EBS_OK", "KERNEL:ENTRY", "BOOTINFO:OK", "KS-01:PASS", "KS-02:PASS")
START = ("XHCI:BEGIN", "XHCI:REGISTERS:REFUSED", "USB:PAGES:0000000000000025", "XHCI:PAGING:PASS", "XHCI:DOMAIN:PASS",
         "XHCI:BUS_MASTER:CONTAINED")
END = ("USB:OFF", "XHCI:GUARD:UNCHANGED", "XHCI:QUIESCE:PASS", "XHCI:PAGES:RETAINED", "XHCI:PASS")
MAX_OUTPUT = 4 * 1024 * 1024
READY, REMOVED = "USB:READY", "USB:REMOVED"
NO_INPUT = "USB:REFUSED:0000000000000001"


def record(kind: int, first: int = 0, second: int = 0) -> str:
    return f"USB:INPUT:{kind << 24 | (first & 255) << 16 | (second & 255) << 8:016x}"


# One step: a QMP command, or None, and the lines that must follow it.
def key(name: str, usage: int, down: bool, *lines: str) -> tuple:
    event = {"type": "key", "data": {"down": down, "key": {"type": "qcode", "data": name}}}
    return "input-send-event", {"events": [event]}, lines or (record(1, usage, down),)


def button(down: bool, *lines: str) -> tuple:
    event = {"type": "btn", "data": {"down": down, "button": "left"}}
    return "input-send-event", {"events": [event]}, lines or (record(2, 0, down),)


def move(x: int, y: int) -> tuple:
    events = [{"type": "rel", "data": {"axis": axis, "value": value}} for axis, value in (("x", x), ("y", y))]
    return "input-send-event", {"events": events}, (record(3, x, y),)


def unplug(device: str, *lines: str) -> tuple:
    return "device_del", {"id": device}, (*lines, REMOVED)


def plug(device: dict, *lines: str) -> tuple:
    return "device_add", device, lines or (READY,)


def _device(driver: str, name: str, port: str, **more) -> dict:
    return {"driver": driver, "id": name, "bus": "xhci.0", "port": port, **more}


KEYBOARD = _device("usb-kbd", "keyboard", "1", usb_version=1)
FAST_KEYBOARD = _device("usb-kbd", "keyboard", "1", usb_version=2)
MOUSE = _device("usb-mouse", "mouse", "2", usb_version=1)
HUB = _device("usb-hub", "hub", "1")
FAR_KEYBOARD = _device("usb-kbd", "far", "1.2", usb_version=1)
# Another device behind the same IOMMU, which writes to memory when the guest asks for it.
NEIGHBOUR = {"driver": "edu", "id": "neighbour", "bus": "pcie.0", "addr": "0x7"}
OTHER_CONTROLLER = {"driver": "qemu-xhci", "id": "other", "bus": "pcie.0", "addr": "0x8"}
TABLET = _device("usb-tablet", "refused", "1", usb_version=1)
STORAGE = _device("usb-storage", "refused", "1", drive="refused-disk")

BOTH = (None, None, (READY, READY))
STOP = (key("esc", 0x29, True), key("esc", 0x29, False, record(1, 0x29), record(4)))
# QEMU still counts the key as held after its keyboard is gone; nothing may arrive.
LET_GO = (key("b", 5, False, ""), button(False, ""))
REPORTS = (BOTH, key("a", 4, True), key("a", 4, False), move(7, -3), button(True), button(False),
           key("shift", 0xe1, True), key("shift", 0xe1, False), *STOP)
REPLUG = (BOTH, *(3 * (
    key("b", 5, True), unplug("keyboard", record(1, 5)), LET_GO[0], plug(KEYBOARD),
    button(True), unplug("mouse", record(2)), LET_GO[1], plug(MOUSE), move(-4, 6))), *STOP)
# The driver begins with the highest port.
REFUSED = ((None, None, (READY, NO_INPUT)), button(True), button(False),
           ("device_del", {"id": "refused"}, ()), plug(KEYBOARD), key("a", 4, True), key("a", 4, False), *STOP)
CASES = {
    "reports": ((KEYBOARD, MOUSE), REPORTS),
    "amd-reports": ((KEYBOARD, MOUSE), REPORTS),
    "amd-port-reports": ((KEYBOARD, MOUSE), REPORTS),
    "fast-keyboard": ((FAST_KEYBOARD, MOUSE), REPORTS),
    "replug": ((KEYBOARD, MOUSE), REPLUG),
    "hub": ((HUB, FAR_KEYBOARD, MOUSE), (
        BOTH, key("a", 4, True), key("a", 4, False), key("b", 5, True),
        unplug("hub", record(1, 5)), LET_GO[0], plug(KEYBOARD), *STOP)),
    "neighbour": ((NEIGHBOUR, OTHER_CONTROLLER, KEYBOARD, MOUSE), (
        BOTH, key("a", 4, True), key("a", 4, False, record(1, 4), "XHCI:NEIGHBOUR:STOPPED"),
        move(7, -3), button(True), button(False), *STOP)),
    "refuse-tablet": ((TABLET, MOUSE), REFUSED),
    "refuse-storage": ((STORAGE, MOUSE), REFUSED),
}

CASES["amd-neighbour"] = CASES["neighbour"]


def start_of(case: str) -> tuple[str, ...]:
    # First without translation: there the write of the other device arrives.
    return (START[0], "XHCI:NEIGHBOUR:WRITES", *START[1:]) if case.endswith("neighbour") else START


def lines_of(case: str) -> tuple[str, ...]:
    """Every USB and xHCI line of the case, in order."""
    if case not in CASES:
        raise ValueError("Unknown USB HID fixture case")
    return (*start_of(case), *(line for step in CASES[case][1] for line in step[2] if line), *END)


def devices(case: str, image: str) -> list[str]:
    """QEMU arguments for the devices that are there from the start."""
    if "," in image:
        raise ValueError("Unexpected USB storage image path")
    args = []
    for device in CASES[case][0]:
        if "drive" in device:
            args += ["-drive", f"if=none,id={device['drive']},format=raw,file={image}"]
        args += ["-device", ",".join([device["driver"], *(f"{name}={value}" for name, value in device.items()
                                                          if name != "driver")])]
    return args


def _output(path: Path) -> bytes:
    if path.stat().st_size > MAX_OUTPUT:
        raise RuntimeError("USB fixture output exceeds its bound")
    return path.read_bytes()


def _wait_lines(process, path: Path, expected: list[str], deadline: float) -> None:
    """Waits until the guest has shown exactly these USB lines."""
    while time.monotonic() < deadline:
        output = _output(path).decode("utf-8", errors="replace")
        if "FAIL" in output or "PANIC" in output or "USB:STOPPED" in output:
            raise RuntimeError("The guest failed before " + expected[-1])
        # The last line may still be incomplete.
        shown = [line for line in output.split("\n")[:-1] if line.startswith(("USB:", "XHCI:"))]
        if shown[:len(expected)] == expected:
            return
        if any(a != b for a, b in zip(shown, expected)):
            raise RuntimeError(f"Expected {expected}, but the guest showed {shown}")
        if process.poll() is not None:
            raise RuntimeError("The guest ended before " + expected[-1])
        time.sleep(min(0.01, max(0, deadline - time.monotonic())))
    raise TimeoutError("USB fixture exceeded shared deadline before " + expected[-1])


def controlled_guest(args: list[str], *, cwd, env, timeout, run_dir, case: str) -> dict:
    """Execute the run.py prepared command and preserve its actual arguments.

    There is no fresh timeout for an individual phase or cleanup. All process
    exits are reaped; errors and timeout cannot leave a private emulator alive.
    """
    lines_of(case)
    if timeout <= 0:
        raise ValueError("USB fixture timeout must be positive")
    run_dir = Path(run_dir)
    stdout_path, stderr_path = run_dir / "usb-stdout.bin", run_dir / "usb-stderr.bin"
    deadline = time.monotonic() + timeout
    process = control = None
    error = None
    timed_out = False
    trace = []
    # The established pipe adapter also runs where AF_UNIX is unavailable. QMP
    # owns stdio; serial bytes are independently captured in this private run.
    serial_path = stdout_path.resolve().relative_to(Path(cwd).resolve()).as_posix()
    if "," in serial_path or args.count("-serial") != 1 or "-qmp" in args:
        raise ValueError("Unexpected prepared serial/QMP command")
    args[args.index("-serial") + 1] = "file:" + serial_path
    args.extend(["-qmp", "stdio"])
    stdout_path.write_bytes(b"")
    with stderr_path.open("wb") as stderr:
        try:
            process = subprocess.Popen(args, cwd=cwd, env=env, stdin=subprocess.PIPE,
                                       stdout=subprocess.PIPE, stderr=stderr)
            control = QmpPipe(process, deadline)
            trace = control.trace
            expected = list(start_of(case))
            for command, arguments, lines in CASES[case][1]:
                if command is not None:
                    control.command(command, arguments)
                expected += [line for line in lines if line]
                if command is None or lines:
                    _wait_lines(process, stdout_path, expected, deadline)
                if not lines or READY in lines:
                    # The guest says nothing when a refused device leaves, and QEMU gives input
                    # to a new device only after the guest asked it for a report.
                    time.sleep(0.5)
            process.wait(timeout=max(0, deadline - time.monotonic()))
        except (TimeoutError, subprocess.TimeoutExpired) as exc:
            timed_out = True
            error = str(exc)
        except Exception as exc:
            error = f"{type(exc).__name__}: {exc}"
        finally:
            if control is not None:
                control.close()
            if process is not None:
                if process.poll() is None:
                    process.kill()
                process.wait()
    output = []
    for path in (stdout_path, stderr_path):
        with path.open("rb") as stream:
            data = stream.read(MAX_OUTPUT + 1)
        if len(data) > MAX_OUTPUT:
            error = error or "USB fixture output exceeds its bound"
        output.append(data[:MAX_OUTPUT])
    return {"returncode": process.returncode if process is not None else None,
            "stdout": output[0], "stderr": output[1], "timed_out": timed_out,
            "trace": trace, "error": error}


def evaluate(case: str, stdout: str, raw_exit: int | None, timed_out: bool) -> dict:
    # Local imports avoid a run.py -> helper -> run.py initialization cycle.
    from run import is_success
    expected = lines_of(case)
    if not is_success(raw_exit, stdout, timed_out, required_markers=BOOT + expected,
                      forbidden_markers=("FAIL", "PANIC")):
        raise ValueError("USB native boot/result/exit assertions failed")
    lines = stdout.splitlines()
    if any(lines.count(marker) != 1 for marker in BOOT):
        raise ValueError("Repeated or absent native boot marker")
    if tuple(line for line in lines if line.startswith(("USB:", "XHCI:"))) != expected:
        raise ValueError("Wrong case, duplicate, unknown or reordered USB evidence")
    if case.startswith("amd-") != ("ACPI:UNAVAILABLE:NO_DMAR" in lines):
        raise ValueError("The case ran with the table of the other IOMMU")
    if lines.count("IOMMU:INTERRUPTS:CLOSED") != (not case.startswith("amd-")):
        raise ValueError("The Intel IOMMU does not refuse interrupts")
    return {"markers": list(expected)}


def run_case(case: str) -> dict:
    from run import run_guest
    lines_of(case)
    destination = BUILD / f"usb-hid-{case}-report.json"
    report = {"schema_version": 1, "case": case, "passed": False,
              "scope": "QEMU devices behind an emulated IOMMU; unplugging is device_del; no physical acceptance"}
    save_json(destination, report)
    try:
        frozen = source_hash()
        manifest_path = BUILD / "manifest.json"
        manifest_hash = sha256(manifest_path)
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
        if (manifest.get("kernel_feature") != FEATURE
                or manifest.get("loader_feature") is not None
                or manifest.get("source_fingerprint_version") != 3
                or manifest.get("source_sha256") != frozen):
            raise ValueError(f"Build the current {FEATURE} profile first")
        report.update(source_sha256=frozen, source_fingerprint_version=3, manifest_sha256=manifest_hash)
        guest = run_guest("usb-hid-" + case, timeout=120, required_markers=BOOT + lines_of(case),
                          forbidden_markers=("FAIL", "PANIC"), usb_hid_case=case,
                          expected_kernel_sha256=manifest["kernel"]["sha256"],
                          expected_loader_sha256=manifest["loader"]["sha256"])
        report["guest"] = guest
        save_json(destination, report)
        report["observed"] = evaluate(case, guest["stdout"], guest["raw_qemu_exit"], guest["timed_out"])
        if (not guest.get("passed") or not guest.get("artifact_binding_passed")
                or guest.get("source_sha256") != frozen or source_hash() != frozen
                or sha256(manifest_path) != manifest_hash):
            raise ValueError("USB source, manifest or executed artifact changed during verification")
        report["passed"] = True
    except Exception as exc:
        report["error"] = f"{type(exc).__name__}: {exc}"
        save_json(destination, report)
        raise
    save_json(destination, report)
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--case", choices=CASES, required=True)
    run_case(parser.parse_args().case)
