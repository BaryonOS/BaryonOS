"""Exercise a bare AArch64 xHCI guest under QEMU TCG."""
import argparse
import os
from pathlib import Path
import stat
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "tools"))
from common import BUILD, save_json
from run_graphics import QmpPipe


MARKERS = (b"OWNED", b"PREPARED", b"READY", b"PRESS", b"RELEASE", b"DETACH",
           b"READY2", b"PRESS2", b"RELEASE2", b"DETACH2",
           b"MOUSE", b"MOVE", b"DOWN", b"UP", b"GONE", b"STOP")


def attachment(via_hub):
    if via_hub:
        return {"bus": "xhci.0", "port": "1.2", "usb_version": 1}
    return {"bus": "xhci.0", "port": "1"}


def exercise(process, control, uart, deadline, *, unplug_held=False, via_hub=False):
    remove_keyboard = b"PRESS" if unplug_held else b"RELEASE"
    remove_mouse = b"DOWN" if unplug_held else b"UP"
    seen = 0
    while time.monotonic() < deadline:
        # Poll before reading so that the final check includes any output after STOP.
        status = process.poll()
        with uart.open("rb") as stream:
            data = stream.read(128)
        if len(data) == 128:
            raise ValueError("Oversized UART trace")
        *lines, partial = data.split(b"\n")
        complete = tuple(line.removesuffix(b"\r") for line in lines)
        if complete != MARKERS[:len(complete)] or len(complete) < seen:
            raise ValueError("Unexpected UART sequence")
        for marker in complete[seen:]:
            seen += 1
            if marker in (b"OWNED", b"PREPARED", b"GONE", b"STOP"):
                continue
            # Removal itself must produce these releases before the detach marker.
            if unplug_held and marker in (b"RELEASE", b"UP"):
                continue
            if seen != len(complete) or partial:
                raise ValueError("Guest advanced before the corresponding QMP command")
            if marker == b"DETACH":
                control.command("device_add", {"driver": "usb-kbd", "id": "keyboard2",
                                               **attachment(via_hub)})
            elif marker == b"DETACH2":
                control.command("device_add", {"driver": "usb-mouse", "id": "mouse",
                                               **attachment(via_hub)})
            elif marker == b"MOUSE":
                control.command("input-send-event", {"events": [
                    {"type": "rel", "data": {"axis": "x", "value": -7}},
                    {"type": "rel", "data": {"axis": "y", "value": 5}},
                ]})
            elif marker == remove_mouse:
                control.command("device_del", {"id": "hub" if via_hub else "mouse"})
            elif marker in (b"MOVE", b"DOWN"):
                button = {"button": "left", "down": marker == b"MOVE"}
                control.command("input-send-event", {"events": [{"type": "btn", "data": button}]})
            elif marker in (remove_keyboard, b"RELEASE2"):
                control.command("device_del", {"id": "keyboard2" if marker == b"RELEASE2" else "keyboard"})
            else:
                key = {"down": marker in (b"READY", b"READY2"),
                       "key": {"type": "qcode", "data": "b" if marker.endswith(b"2") else "a"}}
                control.command("input-send-event", {"events": [{"type": "key", "data": key}]})
        if status is not None:
            if status != 0:
                raise RuntimeError(f"QEMU exited with status {status}")
            if partial or complete != MARKERS:
                raise ValueError("Incomplete UART trace or trailing data")
            return
        time.sleep(0.005)
    raise TimeoutError("ARM64 xHCI trial timed out")


def run(binary, *, unplug_held=False, via_hub=False):
    info = binary.lstat()
    if not stat.S_ISREG(info.st_mode) or not info.st_size:
        raise ValueError("Expected a nonempty regular guest binary")
    root = BUILD / "run"
    root.mkdir(parents=True, exist_ok=True)
    directory = Path(tempfile.mkdtemp(prefix="arm64-xhci-", dir=root))
    print(directory, flush=True)
    location = ",".join(f"{key}={value}" for key, value in attachment(via_hub).items())
    args = [
        "qemu-system-aarch64", "-no-user-config", "-nodefaults",
        "-machine", "virt-10.2", "-accel", "tcg", "-cpu", "cortex-a57",
        "-m", "128M", "-smp", "1", "-nic", "none", "-display", "none",
        "-monitor", "none", "-serial", "file:serial.txt", "-kernel", str(binary.resolve()),
        "-device", "qemu-xhci,id=xhci,bus=pcie.0,addr=03.0,p2=4,p3=4",
    ]
    if via_hub:
        args += ["-device", "usb-hub,id=hub,bus=xhci.0,port=1"]
    args += ["-device", f"usb-kbd,id=keyboard,{location}", "-qmp", "stdio"]
    uart = directory / "serial.txt"
    uart.touch()
    deadline = time.monotonic() + 15
    with (directory / "stderr.txt").open("wb") as err, subprocess.Popen(
        args, cwd=directory, env=dict(os.environ, TMPDIR=str(directory)), bufsize=0,
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=err,
    ) as process:
        control = None
        try:
            control = QmpPipe(process, deadline)
            exercise(process, control, uart, deadline, unplug_held=unplug_held, via_hub=via_hub)
        finally:
            if process.poll() is None:
                process.kill()
            if control is not None:
                control.close()
                save_json(directory / "qmp-trace.json", control.trace)
    print(f"qemu_exit={process.returncode}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--unplug-held", action="store_true",
                        help="Remove the first keyboard and mouse while pressed")
    parser.add_argument("--via-hub", action="store_true",
                        help="Reuse a downstream port and remove the hub with the mouse attached")
    args = parser.parse_args()
    run(args.binary, unplug_held=args.unplug_held, via_hub=args.via_hub)
