#!/usr/bin/env python3
"""TEST profile `test-security-key`: the kernel call for a security key and the key service, in a
disposable virtual machine with simulated keys. No physical key and no product image."""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import threading
import time

from build import build
from common import BUILD, ROOT, environment, save_json, sha256, source_hash
from run import SESSION_XHCI_SLOT, firmware, intel_iommu, qemu_accel, qemu_machine
from run_graphics import QmpPipe
from simulated_security_key import KEY_REPORT, Kind, SimulatedKey

FEATURE = "test-security-key"
SIMULATOR = ROOT / "tools/security-key-simulator"
EMPTY, OPENING, READY, WORKING, TOUCH, DONE, REFUSED, BROKEN = range(8)
NO_CREDENTIALS = 0x2e
USAGES = {"a": 4, "b": 5, "k": 0x0e, "n": 0x11}


class Session:
    def __init__(self, process, log: Path, deadline: float):
        self.process, self.log, self.deadline, self.seen = process, log, deadline, 0
        self.control = QmpPipe(process, deadline)
        self.control.command("cont")

    def lines(self) -> list[str]:
        text = self.log.read_text(errors="replace") if self.log.exists() else ""
        return text.replace("\r", "").split("\n")[:-1]

    def wait(self, pattern: str, seconds: float = 40) -> re.Match:
        """The next line that matches, after the last one that was waited for."""
        end = min(self.deadline, time.monotonic() + seconds)
        while True:
            lines = self.lines()
            for at in range(self.seen, len(lines)):
                if "FAIL" in lines[at]:
                    raise ValueError(f"The kernel stopped: {lines[at - 3:at + 1]}")
                if match := re.fullmatch(pattern, lines[at]):
                    self.seen = at + 1
                    return match
            if self.process.poll() is not None or time.monotonic() > end:
                raise ValueError(f"No {pattern!r} after line {self.seen}: {lines[self.seen:][-12:]}")
            time.sleep(0.02)

    def absent(self, pattern: str, since: int) -> None:
        if found := [line for line in self.lines()[since:] if re.fullmatch(pattern, line)]:
            raise ValueError(f"Not expected: {found}")

    def end(self) -> None:
        if self.process.poll() is not None or time.monotonic() > self.deadline:
            raise ValueError("The machine stopped, or it took too long")
        self.absent(".*FAIL.*", 0)

    def view(self, state: int, seconds: float = 40) -> tuple[int, int, int]:
        """Waits until the client sees this state: the key, the length of the answer, the code."""
        value = int(self.wait(rf"KEYTEST:VIEW:([0-9a-f]{{14}}{state:02x})", seconds)[1], 16)
        return value >> 32, value >> 16 & 0xffff, value >> 8 & 0xff

    def type(self, key: str) -> None:
        self.control.command("send-key", {"keys": [{"type": "qcode", "data": key}], "hold-time": 60})

    def typed(self, usage: int, source: int = 0) -> None:
        for down in (1, 0):
            self.wait(rf"KEYTEST:INPUT:0{{8}}01{usage:02x}{down:02x}{source:02x}", 10)

    def questions(self) -> int:
        """The key opens and answers the three questions of the client."""
        key, _, _ = self.view(READY)
        if self.view(DONE)[1:] == (0, 0) or self.view(DONE)[1] < 65:
            raise ValueError("An answer is too short")
        if self.view(REFUSED)[2] != NO_CREDENTIALS:
            raise ValueError("The key does not refuse an unknown credential")
        return key


def scenario(s: Session, one: SimulatedKey, two: SimulatedKey, passed: list[str]) -> None:
    def done(name: str) -> None:
        passed.append(name)
        print(json.dumps({"case": name}), flush=True)

    s.wait("KEYTEST:DENIED:PASS")
    s.wait("USB:READY")
    done("another process has no call")
    s.type("a")
    s.typed(USAGES["a"])

    start = len(s.lines())
    one.plug()
    s.wait("USB:KEY")
    first = s.questions()
    done("a key opens and answers questions of one and of several packets")

    flood, sent = True, 0

    def pour() -> None:
        nonlocal sent
        while flood:
            sent += one.packet(0x82, bytes(64))
            time.sleep(0.001)
    thread = threading.Thread(target=pour, daemon=True)
    thread.start()
    slowest = 0.0
    for _ in range(10):
        began = time.monotonic()
        s.type("a")
        s.typed(USAGES["a"])
        slowest = max(slowest, time.monotonic() - began)
    flood = False
    thread.join()
    if sent < 100:
        raise ValueError(f"The flood was {sent} packets")
    if slowest > 2:
        raise ValueError(f"A flood slowed the keyboard down: {slowest:.2f} s")
    done("a flood does not stop the keyboard")

    one.pull()
    s.wait("KEYTEST:SERVICE:0+")
    s.view(EMPTY)
    s.absent("USB:(READY|REMOVED|REFUSED.*|STOPPED.*)", start)
    done("a key alone is no input, and it leaves")

    one.plug(hold=True)
    s.wait("USB:KEY")
    second = s.view(OPENING)[0]
    if second <= first:
        raise ValueError("A key number came back")
    s.type("k")
    s.wait("KEYTEST:SERVICE:0+")
    s.wait("USB:KEY")
    one.release()
    if s.questions() != second:
        raise ValueError("The key of the next process is another one")
    done("the process ends with a packet under way")
    one.pull()
    s.wait("KEYTEST:SERVICE:0+")

    one.plug(hold=True)
    s.view(OPENING)
    one.pull()
    s.wait("KEYTEST:SERVICE:0+")
    s.view(EMPTY)
    done("the key leaves with a packet under way")

    one.plug()
    here = s.questions()
    two.plug()
    time.sleep(3)
    s.type("n")
    if int(s.wait("KEYTEST:SERVICE:([0-9]+)")[1]) != here:
        raise ValueError("The next process does not look past this key")
    if s.questions() <= here:
        raise ValueError("The second key has no higher number")
    two.pull()
    s.wait("KEYTEST:SERVICE:0+")
    s.questions()
    one.pull()
    s.wait("KEYTEST:SERVICE:0+")
    done("two keys, one after the other")

    one.plug(Kind(keyboard=True))
    s.wait("USB:READY")
    s.questions()
    one.press(USAGES["b"])
    s.typed(USAGES["b"], source=1)
    s.type("a")
    s.typed(USAGES["a"])
    one.pull()
    s.wait("USB:REMOVED")
    done("a key that types says where it comes from")

    bad = {"other first bytes": Kind(True, KEY_REPORT[:6] + b"\2" + KEY_REPORT[7:]),
           "a short report descriptor": Kind(True, KEY_REPORT[:6]),
           "no report descriptor": Kind(True, None),
           "no answer": Kind(True, silent=True),
           "packets of 32 bytes": Kind(True, size=32),
           "two key interfaces": Kind(True, keys=2)}
    for name, kind in bad.items():
        since = len(s.lines())
        one.plug(kind)
        s.wait("USB:READY", 90)
        one.press(USAGES["b"])
        s.typed(USAGES["b"], source=int(kind.keys == 1 and kind.size == 64))
        one.pull()
        s.wait("USB:REMOVED")
        s.absent("USB:KEY", since)
        done(f"{name}: no key, and its keyboard works")
    since = len(s.lines())
    one.plug(Kind(report=None))
    s.wait("USB:REFUSED:.*", 90)
    one.pull()
    s.absent("USB:KEY", since)
    done("a device that is no key is refused")

    one.plug()
    s.questions()
    since = len(s.lines())
    s.control.command("device_del", {"id": "keyboard"})
    s.wait("USB:REMOVED")
    time.sleep(1)
    s.absent("KEYTEST:SERVICE:.*", since)
    one.pull()
    s.wait("KEYTEST:SERVICE:0+")
    done("the keyboard leaves and the key stays")


def run(timeout: float) -> dict:
    frozen = source_hash()
    report = {"schema_version": 1, "passed": False, "feature": FEATURE, "source_sha256": frozen,
              "scope": "simulated keys in QEMU; no physical key, no sign-in, no product image"}
    manifest = build(None, FEATURE, FEATURE)
    if manifest.get("kernel_feature") != FEATURE or manifest.get("source_sha256") != frozen:
        raise ValueError("The build is not of this source")
    env = environment()
    subprocess.run(["cargo", "+1.101.0", "build", "--locked", "--example", "stdio", "--manifest-path",
                    str(SIMULATOR / "Cargo.toml"), "--target-dir", str(BUILD / "security-key-simulator")],
                   env=env, check=True)
    simulator = [str(BUILD / "security-key-simulator/debug/examples/stdio"), "271828"]
    code, variables = firmware()
    passed = report["cases"] = []
    images = BUILD / "run"
    images.mkdir(parents=True, exist_ok=True)
    # A socket path is short, so the sockets do not go into the build directory.
    with (tempfile.TemporaryDirectory(prefix="security-key-", dir=images) as name,
          tempfile.TemporaryDirectory(prefix="key-") as sockets):
        directory = Path(name)
        shutil.copytree(BUILD / "esp", directory / "esp")
        shutil.copy(code, directory / "code.fd")
        shutil.copy(variables, directory / "vars.fd")
        devices = []
        for number in (1, 2):
            devices += ["-chardev", f"socket,id=c{number},path={sockets}/key{number},server=on,wait=off",
                        "-device", f"usb-redir,chardev=c{number},id=key{number},bus=xhci.0,port={number + 1}"]
        command = [shutil.which("qemu-system-x86_64", path=env["PATH"]), "-S", "-machine", qemu_machine(),
                   "-accel", qemu_accel(), "-cpu", "qemu64", "-smp", "1", "-m", "256M", "-nodefaults",
                   "-display", "none", "-monitor", "none", "-serial", "file:serial.txt", "-nic", "none",
                   "-no-reboot", "-qmp", "stdio", "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
                   "-drive", "if=pflash,unit=0,format=raw,readonly=on,file=code.fd",
                   "-drive", "if=pflash,unit=1,format=raw,file=vars.fd",
                   "-drive", "if=virtio,index=0,format=raw,readonly=on,file=fat:esp",
                   "-device", intel_iommu(interrupts=False),
                   "-device", f"qemu-xhci,id=xhci,bus=pcie.0,addr={SESSION_XHCI_SLOT:#x}",
                   "-device", "usb-kbd,id=keyboard,bus=xhci.0,port=1,usb_version=1", *devices]
        report["command"] = command[1:]
        with (directory / "stderr.txt").open("wb") as errors:
            process = subprocess.Popen(command, cwd=directory, env=env, stdin=subprocess.PIPE,
                                       stdout=subprocess.PIPE, stderr=errors)
        keys = []
        try:
            session = Session(process, directory / "serial.txt", time.monotonic() + timeout)
            keys = [SimulatedKey(f"{sockets}/key{number}", simulator) for number in (1, 2)]
            scenario(session, *keys, passed)
            session.end()
            report["passed"] = source_hash() == frozen
        finally:
            for key in keys:
                key.close()
            process.kill()
            process.wait()
            for log in ("serial.txt", "stderr.txt"):
                if (directory / log).exists():
                    shutil.copy(directory / log, BUILD / f"security-key-{log}")
            serial = BUILD / "security-key-serial.txt"
            report["serial_sha256"] = sha256(serial) if serial.exists() else None
            save_json(BUILD / "security-key-report.json", report)
    return report


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--timeout", type=float, default=900)
    report = run(parser.parse_args().timeout)
    print(json.dumps({"passed": report["passed"], "cases": len(report["cases"])}))
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
