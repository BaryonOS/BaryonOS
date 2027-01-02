#!/usr/bin/env python3
"""One day of use on the installed system, after `run_installer_service.py --account`.

Works on a copy of the installed disk with its firmware and disposable TEST TPM.
First start: with unsaved text one request to shut down asks a question; after Save the
computer goes off and the text is stored. Second start: sign in, add to a document, see its versions, enlarge the text, lock with
Search, unlock and shut down. Third start: the document and the text size are still there
and the disk does not change. Keyboard only. A QEMU trial with a TEST account, no hardware evidence."""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import re
import shutil
import sys

import run_installer_service as installer
import run_kept_text as kept
import run_settings as settings
from run_session_stop import desktop_open

layouts = installer.layouts
LOCKED = b"SYSTEM:LOCK:LOCKED"
SHOWN = re.compile(rb"^WINDOW:SETTINGS:SHOWN:(\d{20})\r?$", re.M)
FILES, EDITOR, QUESTION, VERSIONS = 1, 2, 3, 6  # Screens of the Files advisory.
FIRST, OLD, NEW = b"baryonx", b"baryonx off", b"baryonx off day"


def restore_focused(picture: bytes) -> bool:
    """Endurance fixture, 1280x720 at 100%. Screen 11 alone can be hidden."""
    from run_graphics import ppm

    width, height, pixels = ppm(picture)
    if (width, height) != (1280, 720):
        return False
    # Full-width Restore focus ring and Discard edge. Never sample document text.
    for y in (365, 366, 369, 415, 416, 421):
        start = (y * width + 100) * 3
        color = (255, 122, 110) if y == 421 else (238, 241, 248)
        if pixels[start:start + 640 * 3] != bytes(color) * 640:
            return False
    return True


def shown(raw: bytes) -> list[int]:
    return [int(word) for word in SHOWN.findall(raw)]


def text_size(raw: bytes) -> int | None:
    """Percentage of the settings that the desktop shows now, or None before the first report."""
    words = shown(raw)
    return int.from_bytes(words[-1].to_bytes(8, "little")[2:4], "little") if words and words[-1] else None


class Day:
    def __init__(self, machine: layouts.Machine, parts: list[str], screen: int = FILES):
        self.machine, self.parts = machine, parts
        machine.until(lambda: layouts.cold.product_ready(machine.kernel(), viewer=True))
        machine.pause(5)
        # The lock screen reports nothing while it loads the accounts; hosted machines can be five times slower.
        self.enter(15)
        self.enter(6)
        self.password()
        installer.open_account_files(machine, welcome=False)
        self.meet(screen)
        if screen == kept.QUESTION:
            installer.wait_account_frame(machine, restore_focused)
        self.done("sign in")

    def meet(self, screen: int) -> None:
        """Files has started, for the first time or again."""
        first = self.machine.wait_files(screen)
        self.identity = first["PID"], first["BINDING_EPOCH"]
        self.generation = first["PRESENTED_GENERATION"]

    def done(self, part: str) -> None:
        raw = self.machine.kernel()
        if b":FAIL" in raw or b"PANIC" in raw:
            raise ValueError(f"{part}: the system reported a failure")
        self.parts.append(part)
        print(f"day: {part}", flush=True)

    def enter(self, seconds: float) -> None:
        self.machine.keys("ret")
        self.machine.pause(seconds)

    def type(self, text: str) -> None:
        for char in text:
            self.machine.keys("spc" if char == " " else char.lower())

    def password(self) -> None:
        import run_window_sign_in as auth
        self.type(auth.SECRET)
        self.machine.keys("ret")
        self.machine.until(self.desktop_visible)
        self.machine.pause(3)  # Files takes keys a moment after the desktop shows.

    def desktop_visible(self) -> bool:
        path = self.machine.serial.parent / "look.ppm"
        self.machine.control.command("screendump", {"filename": path.name})
        return desktop_open(path.read_bytes())

    def screen(self, number: int) -> None:
        state = self.machine.wait_files(number, identity=self.identity, after_generation=self.generation)
        self.generation = state["PRESENTED_GENERATION"]

    def open_document(self) -> None:
        self.machine.keys("ctrl", "f")
        self.machine.keys("down")
        self.machine.pause(1)
        self.enter(0)
        self.screen(EDITOR)

    def close_document(self) -> None:
        self.machine.keys("esc")
        self.screen(FILES)

    def add(self) -> None:
        self.open_document()
        self.machine.keys("end")
        self.type(NEW[len(OLD):].decode())
        self.machine.pause(1)
        if layouts.cold.product_acks(self.machine.kernel()):
            raise ValueError("the desktop acknowledged a save before Ctrl+S")
        self.machine.keys("ctrl", "s")
        self.machine.until(lambda: layouts.cold.product_acks(self.machine.kernel()))
        self.machine.pause(1)
        self.close_document()
        self.done("save a document")

    def versions(self) -> None:
        self.open_document()
        self.machine.keys("alt", "h")
        self.screen(VERSIONS)
        # Escape from the versions shows the document first.
        self.machine.keys("esc")
        self.screen(EDITOR)
        self.close_document()
        self.done("see versions")

    def enlarge(self, *sizes: int) -> None:
        for key in (*settings.STICKY_KEYS[:-1], "tab"):
            self.machine.keys(key)
        self.machine.pause(1)
        for size in sizes:
            self.machine.keys("ret")
            self.machine.until(lambda: text_size(self.machine.kernel()) == size)
            self.machine.pause(1)
        self.machine.keys("esc")
        self.machine.pause(1)
        self.done(f"text size {sizes[-1]} %")

    def lock(self) -> None:
        locked = self.machine.kernel().count(LOCKED)
        self.machine.keys("f3")
        self.type("lock")
        self.machine.pause(1)
        self.enter(2)
        if self.machine.kernel().count(LOCKED) == locked:
            self.enter(2)  # Search opens Session first, with Lock as its first action.
        self.machine.until(lambda: self.machine.kernel().count(LOCKED) == locked + 1)
        self.machine.pause(1)
        if self.desktop_visible():
            raise ValueError("the desktop is still visible after the lock")
        self.done("lock")

    def shut_down(self, saves: int) -> None:
        machine = self.machine
        acks = [dict(count=1, object=0, length=len(NEW))] if saves else []
        if layouts.cold.product_acks(machine.kernel(), final=True) != acks:
            raise ValueError("unexpected save acknowledgements")
        self.power_off()

    def power_off(self) -> None:
        machine = self.machine
        machine.keys("f10")
        self.off()

    def answer(self) -> None:
        self.open_document()
        self.machine.keys("end")
        self.type(OLD[len(FIRST):].decode())
        self.machine.pause(3)  # Files also keeps the unsaved text on the disk.
        self.machine.keys("f10")
        self.screen(QUESTION)
        self.machine.keys("esc")
        self.screen(EDITOR)
        self.machine.keys("f10")
        self.screen(QUESTION)
        for key in ("tab", "tab", "ret"):
            self.machine.keys(key)
        self.done("save when the question comes")
        self.off()

    def off(self) -> None:
        machine = self.machine
        machine.until(lambda: b"POWER:S5:WRITE" in machine.kernel() or b":FAIL" in machine.kernel())
        machine.pause(1)
        raw = machine.lines()
        if (machine.control.command("query-status")["status"] != "shutdown" or b"WINDOW:CASE:PASS" not in raw
                or not installer.disk_ready(raw, False, target="nvme")):
            raise ValueError("the installed desktop did not shut down cleanly")
        self.done("shut down")
        layouts.quit_now(machine)


def run(source: Path, directory: Path, report: dict, env: dict, qemu: str, timeout: int) -> None:
    directory.mkdir()
    for name in ("OVMF_CODE.fd", "OVMF_VARS.fd", "bios-256k.bin", "VGA.rom"):
        shutil.copyfile(source / name, directory / name)
    disk = directory / "target.img"
    installer.clone_disk(source / "target.img", disk)
    state = installer.run_tpm.fresh_state()
    shutil.copytree(source / "tpm-state", state / "state", dirs_exist_ok=True)
    data = tuple(report["data"])
    outside = layouts.volume_baseline(disk, data)
    devices = ["-drive", "if=none,id=target,format=raw,cache=writeback,file=target.img",
               *installer.target_device("nvme", False), *installer.tpm_args(state / "ctrl.sock", directory)]

    def start(number: int):
        return layouts.started(directory, number, (), qemu, timeout, devices=devices, memory=installer.medium.MEMORY, base_env=env)

    with installer.run_tpm.backend({}, state, base_env=env), start(1) as machine:
        Day(machine, report["stop_start"]).answer()
    previous = json.loads((source / "document.json").read_text())
    previous = layouts.stored(disk, data, outside, previous, OLD)
    report["stop_start"].append("check the disk")

    with installer.run_tpm.backend({}, state, base_env=env), start(2) as machine:
        day = Day(machine, report["first_start"])
        day.add()
        day.versions()
        day.lock()
        day.enter(10)
        day.enter(6)
        day.password()
        # Settings opens only when the desktop is really back.
        day.enlarge(125, 150, 200)
        day.shut_down(saves=1)
    # Text, retained versions and every byte outside the volume. The two private settings
    # records may change, so they are not part of the comparison.
    layouts.stored(disk, data, outside, previous, NEW)
    report["first_start"].append("check the disk")

    held = installer.install_disk.digest(disk)
    with installer.run_tpm.backend({}, state, base_env=env), start(3) as machine:
        day = Day(machine, report["second_start"])
        if text_size(machine.kernel()) != 200:
            raise ValueError("the text size was not kept")
        day.done("text size kept")
        day.open_document()
        day.close_document()
        day.versions()
        day.shut_down(saves=0)
    if installer.install_disk.digest(disk) != held:
        raise ValueError("reading changed the disk")
    report["second_start"].append("check the disk")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--timeout", type=int, default=600, help="Seconds for each of the three starts.")
    args = parser.parse_args()
    out, frozen, env = installer.medium.OUT, installer.source_hash(), installer.environment()
    account = json.loads((out / "account.json").read_text())
    if not account["passed"] or account["source_sha256"] != frozen or account["target"] != "nvme":
        raise ValueError("no passed NVMe account installation of this source")
    source = max(out.glob("service-*/empty/document.json"), key=lambda path: path.stat().st_mtime_ns).parent
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if not qemu:
        raise RuntimeError("qemu-system-x86_64 not found")
    report = dict(schema_version=1, source_sha256=frozen, data=account["disk"]["data"],
                  stop_start=[], first_start=[], second_start=[], passed=False)
    try:
        run(source, source.parent / "day", report, env, qemu, args.timeout)
        report["passed"] = installer.source_hash() == frozen
    except Exception as error:
        report["error"] = installer.report_error(error)
    installer.save_json(out / "day.json", report)
    print(f"installed day: passed={report['passed']} {report.get('error', '')}", flush=True)
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    sys.exit(main())
