#!/usr/bin/env python3
"""TEST (#1717, step 2): one kernel word decides whether `window-entry` or the desktop has the
screen and the keyboard. Build first: tools/build.py --kernel-feature test-window-session-console.
Virtual machine only, synthetic keys, no account and no sign-in."""
from __future__ import annotations
import argparse
import json
import re
import shutil
import subprocess
import sys
import time
import uuid
from concurrent.futures import ThreadPoolExecutor
from functools import partial
from pathlib import Path

from common import BUILD, environment, firmware, qemu_accel, qemu_machine, sha256, source_hash
from run_fpu import load_json, private_path, publish_json
from run_graphics import QmpPipe, ppm
from run import SESSION_XHCI_SLOT, intel_iommu_args
from run_system import check_esp
import volume_disk

FEATURE = "test-window-session-console"
# The keys that stand for a password, as numbers of `PhysicalKey` and as scan codes of set 1 and
# set 2, and as a USB keyboard sends them. In a queue they stand a fixed distance apart, with the releases between them.
WORD = {"b": (47, 0x30, 0x32, 5), "a": (29, 0x1e, 0x1c, 4), "r": (18, 0x13, 0x2d, 21), "y": (20, 0x15, 0x35, 28), "o": (23, 0x18, 0x44, 18), "k": (36, 0x25, 0x42, 14)}
APART = sorted({many * slot for slot in (1, 2, 3, 4, 6, 8, 10, 12, 16, 20, 24, 32, 40, 48, 56, 64, 320) for many in (1, 2)})
# One key as it travels: from the input source to the policy, and from there to the console.
# A USB keyboard uses the second form.
SAMPLE = re.compile(rb"INP1\x01\0(?:\x02\0.{16}.{8}[\x25\x42]\0{7}|\x03\0.{16}\x01\x0e[\0\x01]\0)", re.S)
REPLY = re.compile(rb"INP1\x01\0.\x80.{32}\x01[\x01-\x04]\x24", re.S)
# The clock on the lock page may differ.
SAME = 0.02
TRIED = re.compile(rb"TRIEDALL(.{8})", re.S)
FAILED = re.compile(rb"^(?:[A-Z0-9_:]*FAIL|PANIC)[^\n]*", re.M)


class Machine:
    def __init__(self, directory: Path, bios: Path, vga: Path, timeout: int, usb: bool):
        self.directory, self.deadline = directory, time.monotonic() + timeout
        directory.mkdir(parents=True)
        shutil.copytree(BUILD / "esp", directory / "esp")
        code, variables = firmware()
        for source, name in ((code, "OVMF_CODE.fd"), (variables, "OVMF_VARS.fd"), (bios, "bios-256k.bin"), (vga, "VGA.rom")):
            shutil.copyfile(source, directory / name)
        volume_disk.create_image(directory / "volume.img", "empty")
        environ = environment()
        qemu = shutil.which("qemu-system-x86_64", path=environ["PATH"])
        self.command = [
            qemu, "-L", ".", "-machine", qemu_machine(), "-accel", qemu_accel(), "-cpu", "qemu64", "-smp", "1", "-m", "256M",
            "-nodefaults", "-display", "none", "-monitor", "none", "-serial", "file:serial.txt", "-nic", "none", "-no-reboot",
            "-device", "VGA,vgamem_mb=16,romfile=VGA.rom", "-qmp", "stdio", "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
            "-drive", "if=pflash,unit=0,format=raw,readonly=on,file=OVMF_CODE.fd",
            "-drive", "if=pflash,unit=1,format=raw,file=OVMF_VARS.fd",
            "-drive", "if=virtio,index=0,format=raw,readonly=on,file=fat:esp",
            "-object", "rng-random,id=rng0,filename=/dev/urandom",
            "-device", "virtio-rng-pci,rng=rng0,id=rng,addr=0x6,disable-legacy=on,max-bytes=1048576,period=1000",
            "-drive", "if=none,id=volume,format=raw,cache=writeback,file=volume.img",
            "-device", "virtio-blk-pci,drive=volume,id=volblk,addr=0x5,disable-legacy=on,num-queues=1,queue-size=8,serial=NOS-SYSTEM-TEST"]
        self.usb = usb
        if usb:
            self.command += [*intel_iommu_args(), "-device", f"qemu-xhci,id=xhci,bus=pcie.0,addr={SESSION_XHCI_SLOT:#x},p2=2,p3=0",
                             "-device", "usb-kbd,id=keyboard,bus=xhci.0,port=1,usb_version=1"]
        self.process = subprocess.Popen(self.command, cwd=directory, env=environ, stdin=subprocess.PIPE,
                                        stdout=subprocess.PIPE, stderr=(directory / "qemu.txt").open("wb"))
        self.qmp = QmpPipe(self.process, self.deadline)
        # `late`: this case makes a change take too long.
        self.seen, self.late = 0, False
        # The lock page of the first turn.
        self.first = None

    def serial(self) -> bytes:
        path = self.directory / "serial.txt"
        return path.read_bytes() if path.exists() else b""

    def wait(self, pattern: bytes, what: str, seconds: int = 60, ever: bool = False) -> None:
        """The next line that matches, after the one before, or `ever` one."""
        limit = min(self.deadline, time.monotonic() + seconds)
        while True:
            raw = self.serial()
            if failed := FAILED.search(raw) or not self.late and re.search(rb"^CONSOLE:OVERDUE[^\n]*", raw, re.M):
                raise ValueError(f"{what}: {failed[0].decode(errors='replace')}")
            if found := re.compile(pattern, re.M).search(raw, 0 if ever else self.seen):
                self.seen = self.seen if ever else found.end()
                return
            if self.process.poll() is not None or time.monotonic() > limit:
                raise ValueError(f"{what}: did not come")
            time.sleep(0.05)

    def keys(self, *names: str, down: bool | None = None) -> None:
        for name in names:
            for state in (True, False) if down is None else (down,):
                self.qmp.command("input-send-event", {"events": [
                    {"type": "key", "data": {"down": state, "key": {"type": "qcode", "data": name}}}]})
                time.sleep(0.08)

    def picture(self, name: str) -> tuple[int, int, bytes]:
        path = self.directory / f"{name}.ppm"
        self.qmp.command("screendump", {"filename": str(path)})
        return ppm(path.read_bytes())

    def until(self, name: str, right, seconds: int = 60, still: float = 0.4) -> tuple:
        """A picture that is right and that did not change for `still` seconds."""
        limit = min(self.deadline, time.monotonic() + seconds)
        last, since = None, 0.0
        while True:
            now = self.picture(name)
            if not right(now) or last is None or difference(last, now):
                last, since = now, time.monotonic()
            elif time.monotonic() - since >= still:
                return now
            if time.monotonic() > limit:
                raise ValueError(f"{name}: the picture is not right")
            time.sleep(0.1)

    def memory(self) -> bytes:
        path = self.directory / "memory.bin"
        self.qmp.command("stop")
        self.qmp.command("pmemsave", {"val": 0, "size": 256 << 20, "filename": str(path)})
        self.qmp.command("cont")
        raw = path.read_bytes()
        path.unlink()
        return raw


def typed(raw: bytes) -> dict:
    """Where the typed word is in all memory: whole, and its last key in both messages."""
    words = {}
    for code, name in enumerate(("keys", "set1", "set2", "usb")):
        codes = [re.escape(bytes((key[code],))) for key in WORD.values()]
        words[name] = [apart for apart in APART if re.search((b".{%d}" % (apart - 1)).join(codes), raw, re.S)]
    letters = [bytes((ord(letter),)) for letter in WORD]
    words["text"] = [apart for apart in (1, 2, 4) if re.search((b".{%d}" % (apart - 1)).join(letters), raw, re.S)]
    return words | {"samples": len(SAMPLE.findall(raw)), "replies": len(REPLY.findall(raw))}


def tried(raw: bytes) -> list[int]:
    """How often each side tried everything without a turn. The name also stands in the programs."""
    counts = (int.from_bytes(match[1], "little") for match in TRIED.finditer(raw))
    return sorted(count for count in counts if count < 1 << 32)


def difference(one: tuple, other: tuple) -> float:
    """The part of the pixels that differs."""
    (_, _, a), (_, _, b) = one, other
    return sum(a[i:i + 3] != b[i:i + 3] for i in range(0, len(a), 3 * 97)) / (len(a) / (3 * 97))


def page(picture: tuple) -> bool:
    """Something is drawn from the top to the bottom, with light text on it."""
    _, height, pixels = picture
    row = len(pixels) // height
    light = len(pixels.translate(None, bytes(range(151))))
    return light > 1000 and all(any(pixels[y * row:][:row]) for y in range(0, height, 8))


def taskbar(picture: tuple) -> bool:
    """The clock and the buttons in the lower right corner, where no page before a session has anything."""
    width, height, pixels = picture
    rows = (pixels[y * width * 3:][width * 3 // 2:width * 3] for y in range(height - 36, height))
    return sum(byte > 150 for row in rows for byte in row) > 200


def desktop(picture: tuple) -> bool:
    """With what Files drew in its window on the left, also while the desktop had no turn."""
    width, height, pixels = picture
    rows = (pixels[y * width * 3:][60:width] for y in range(height // 8, height // 2))
    return page(picture) and taskbar(picture) and sum(byte > 150 for row in rows for byte in row) > 1000


NOTHING = {"text": [], "keys": [], "set1": [], "set2": [], "usb": [], "samples": 0, "replies": 0}


def sign_in(machine: Machine) -> None:
    """Lock page, list of accounts, and the page of the guest."""
    machine.keys("ret", "ret", "ret")
    machine.wait(rb"^CONSOLE:DESKTOP:", "the desktop's turn")


def lock(machine: Machine) -> None:
    machine.keys("ctrl", "alt", "delete", down=True)
    machine.wait(rb"^CONSOLE:ATTENTION$", "Ctrl+Alt+Delete")
    machine.keys("delete", "alt", "ctrl", down=False)


def at_entry(machine: Machine) -> None:
    machine.wait(rb"^CONSOLE:READY:", "the turn of ENTRY")
    machine.until("entry", lambda now: page(now) and not taskbar(now) and (machine.first is None or difference(machine.first, now) < SAME))
    machine.first = machine.first or machine.picture("first")
    if machine.usb:
        machine.wait(rb"^USB:READY", "the USB keyboard", ever=True)


def at_desktop(machine: Machine) -> None:
    machine.wait(rb"^CONSOLE:READY:", "the turn of the desktop")
    machine.until("desktop", desktop)


def turns(machine: Machine, report: dict) -> None:
    """Sign-in page, desktop, and back with Ctrl+Alt+Delete. The word is gone from all memory."""
    at_entry(machine)
    machine.keys(*WORD)
    before = machine.memory()
    report["at_entry"], report["tried_at_entry"] = typed(before), tried(before)
    # The control: ENTRY itself still has them, and nobody else.
    if report["at_entry"] != {"text": [], "keys": [1], "set1": [], "set2": [], "usb": [], "samples": 1, "replies": 1}:
        raise ValueError("the search of memory while ENTRY has the word")
    machine.wait(rb"^WINDOW:INIT_STARTED:0*1$", "the start of init", ever=True)
    sign_in(machine)
    at_desktop(machine)
    after = machine.memory()
    report["at_desktop"], report["tried_at_desktop"] = typed(after), tried(after)
    if report["at_desktop"] != NOTHING:
        raise ValueError("the word outlives the turn of ENTRY")
    if len(report["tried_at_desktop"]) != 2 or not all(report["tried_at_desktop"]):
        raise ValueError("the two sides did not both try without a turn")
    lock(machine)
    at_entry(machine)


# The order of `PARTIES` and of the points in window_console.rs.
PARTIES = {"source": 5, "policy": 6, "desktop": 4, "entry": 8}
POINTS = ("begin", "half", "ready", "turn")
PLANS = [(side, point, party) for side in ("desktop", "entry") for point in POINTS for party in PARTIES]


def ends(machine: Machine, report: dict, first: int) -> None:
    """Every program of the screen group ends at every point of a change, in both directions.
    The console is at a new ENTRY then, no session is open, and the word is gone. Init gives up at the fourth end, so a machine
    takes three."""
    at_entry(machine)
    machine.wait(rb"^WINDOW:INIT_STARTED:0*1$", "the start of init", ever=True)
    report["done"] = []
    for number, (side, point, party) in list(enumerate(PLANS))[first:first + 3]:
        name = f"{party} at {point} of the change to {side}"
        report["plan"] = name
        machine.keys(*["k"] * number, "f1", *WORD)
        sign_in(machine)
        if side == "entry":
            at_desktop(machine)
            lock(machine)
        machine.wait(rb"^CONSOLE:END:0*%d$" % PARTIES[party], name)
        machine.wait(rb"^CONSOLE:ENTRY:", name)
        again(machine, name)
        report["done"].append(name)
    del report["plan"]


def late(machine: Machine, report: dict, first: int) -> None:
    """One of the two input processes does not answer a change in time, in one direction. The
    group is replaced, and the console is at ENTRY."""
    machine.late = True
    at_entry(machine)
    machine.wait(rb"^WINDOW:INIT_STARTED:0*1$", "the start of init", ever=True)
    for number in (first, first + 2):
        report["change_to"] = "entry" if number & 2 else "desktop"
        machine.keys(*["k"] * (len(PLANS) + number), "f1", *WORD)
        sign_in(machine)
        if number & 2:
            at_desktop(machine)
            lock(machine)
        machine.wait(rb"^CONSOLE:OVERDUE:", "the late change")
        machine.wait(rb"^CONSOLE:ENTRY:", "the console at ENTRY")
        again(machine, "a late answer")


def again(machine: Machine, name: str) -> None:
    """After an end: the word is gone, and the new group signs in and locks."""
    at_entry(machine)
    if typed(machine.memory()) != NOTHING:
        raise ValueError(f"{name}: the word stayed in memory")
    sign_in(machine)
    at_desktop(machine)
    lock(machine)
    at_entry(machine)


PAIRS = [(one, other) for one in PARTIES for other in PARTIES]


def pairs(machine: Machine, report: dict, first: int) -> None:
    """A second program of the group ends as soon as the first did, before the new group. The
    desktop is never the second: the kernel ends it with the first."""
    at_entry(machine)
    machine.wait(rb"^WINDOW:INIT_STARTED:0*1$", "the start of init", ever=True)
    report["done"] = []
    for number, (one, other) in [pair for pair in enumerate(PAIRS) if pair[1][0] != pair[1][1] and pair[1][1] != "desktop"][first:first + 3]:
        machine.keys(*["k"] * (len(PLANS) + 4 + number), "f1", *WORD)
        sign_in(machine)
        machine.wait(rb"^CONSOLE:END:0*%d$" % PARTIES[one], one)
        machine.wait(rb"^CONSOLE:END:0*%d$" % PARTIES[other], f"{other} after {one}")
        again(machine, f"{one} and {other}")
        report["done"].append(f"{one} and {other}")


def key_count(raw: bytes) -> int:
    """How many keys ENTRY got in this turn, from its startup page. Freed pages are zero."""
    found = [match.start() - 32 for match in re.finditer(b"NOSENTR1", raw) if match.start() % 4096 == 32]
    if len(found) != 1:
        raise ValueError(f"{len(found)} startup pages of ENTRY")
    return int.from_bytes(raw[found[0] + 408:][:8], "little")


def held(machine: Machine, report: dict) -> None:
    """A key that is held during a change does nothing for the other side, until it goes up."""
    at_entry(machine)
    machine.wait(rb"^WINDOW:INIT_STARTED:0*1$", "the start of init", ever=True)
    machine.keys("meta_l", down=True)
    sign_in(machine)
    at_desktop(machine)
    before = machine.until("held-before", desktop, still=5)
    machine.keys("meta_l", down=True)
    machine.keys("a")
    machine.keys("meta_l", down=False)
    time.sleep(2)
    report["menu_from_held_key"] = difference(before, machine.picture("held-after"))
    # The control: the same two keys, pressed in this turn, open the menu.
    machine.keys("meta_l", down=True)
    machine.keys("a")
    machine.keys("meta_l", down=False)
    menu = machine.until("menu", lambda picture: difference(before, picture) >= 0.05, still=2)
    report["menu"] = difference(before, menu)
    if report["menu_from_held_key"] > 0.02:
        raise ValueError("the desktop and a key that was held at ENTRY")
    machine.keys("k", down=True)
    lock(machine)
    at_entry(machine)
    machine.keys("k", "k", "k", down=True)
    report["from_held_key"] = key_count(machine.memory())
    machine.keys("k", down=False)
    machine.keys("k")
    report["after_release"] = key_count(machine.memory())
    if (report["from_held_key"], report["after_release"]) != (0, 1):
        raise ValueError("ENTRY and a key that was held at the desktop")


def unplugged(machine: Machine, report: dict) -> None:
    """A USB keyboard goes away with a key held during the change. The word typed on it leaves
    nothing behind either."""
    turns(machine, report)
    sign_in(machine)
    at_desktop(machine)
    machine.keys("k", down=True)
    machine.keys("ctrl", "alt", "delete", down=True)
    machine.qmp.command("device_del", {"id": "keyboard"})
    machine.wait(rb"^CONSOLE:ATTENTION$", "Ctrl+Alt+Delete")
    at_entry(machine)
    time.sleep(2)
    report["from_unplugged"] = key_count(machine.memory())
    # QEMU now gives the keys to the PS/2 keyboard.
    machine.keys("k")
    report["after_unplugging"] = key_count(machine.memory())
    if (report["from_unplugged"], report["after_unplugging"]) != (0, 1):
        raise ValueError("ENTRY and a keyboard that went away with a key held")
    sign_in(machine)
    at_desktop(machine)


CASES = {"turns": turns, "late-source": partial(late, first=0), "late-policy": partial(late, first=1), "held": held, "usb-held": held, "usb-unplugged": unplugged} | {f"ends-{first}": partial(ends, first=first) for first in range(0, len(PLANS), 3)} | {
    f"pairs-{first}": partial(pairs, first=first) for first in range(0, 9, 3)}


def run(case: str, bios: Path, vga: Path, timeout: int) -> dict:
    manifest = load_json(private_path(BUILD / "manifest.json", regular=True))
    if manifest.get("kernel_feature") != FEATURE or manifest.get("source_sha256") != source_hash():
        raise ValueError(f"Build the unchanged {FEATURE} first")
    check_esp(BUILD / "esp", manifest)
    directory = private_path(BUILD / "run" / ("console-" + uuid.uuid4().hex))
    report = {"case": case, "passed": False, "manifest": manifest, "directory": str(directory.relative_to(BUILD))}
    machine = Machine(directory, bios, vga, timeout, case.startswith("usb"))
    report["command"] = machine.command
    try:
        CASES[case](machine, report)
        if failed := FAILED.search(machine.serial()):
            raise ValueError(failed[0].decode(errors="replace"))
        report["passed"] = True
    except Exception as error:  # The report keeps the reason; the exit code says it failed.
        report["error"] = str(error)
    finally:
        machine.process.kill()
        machine.process.wait()
        machine.qmp.close()
        report["serial_sha256"] = sha256(directory / "serial.txt")
        publish_json(directory / "result.json", report)
    return report


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--case", choices=CASES, action="append")
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--timeout", type=int, default=300)
    parser.add_argument("--jobs", type=int, default=1, help="cases at the same time")
    args = parser.parse_args()
    with ThreadPoolExecutor(args.jobs) as pool:
        reports = list(pool.map(lambda case: run(case, args.bios_rom, args.vga_rom, args.timeout), args.case or CASES))
    for report in reports:
        print(json.dumps({key: value for key, value in report.items() if key not in ("manifest", "command")}))
    return 0 if all(report["passed"] for report in reports) else 1


if __name__ == "__main__":
    sys.exit(main())
