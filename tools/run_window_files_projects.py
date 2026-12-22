#!/usr/bin/env python3
"""The real Files app with protected files (kernel feature test-window-session-projects-files).

Files is driven over QMP with the keyboard only. One disk goes through these starts:

* two protected files are made and saved; no text of either occurs on the disk;
* after a cold start the first shows the same text again, is changed and is saved as revision 2;
* with that file damaged, only that file reports it and the other one still opens;
* with a damaged key state Files says that protected files are unavailable, leaves them unchanged
  and still saves an ordinary document.

With kernel feature test-window-session-projects-files-end the service faults after it has the text
of a first save and before it stores it. The text must stay on screen, no protected file may exist,
and after that an ordinary document must still be saved.

What the screen says is compared with stored fingerprints of the status line (English, 1280x720).
A shown text is compared with the screen on which it was typed. Power cuts are in
run_window_projects.py; pointer input, other languages and sizes, and hardware are outside this gate."""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import time
import uuid

from common import BUILD, environment, sha256, source_hash
from run_fpu import private_path, publish, publish_json
import run_materiaal_preview as preview
import run_window_projects as projects
import run_window_session_net as net
import volume_disk as v

FEATURE = "test-window-session-projects-files"
FAULT = FEATURE + "-end"
FIRST, SECOND = 24, 25
STATUS = (50, 574, 880, 602)  # x0, y0, x1, y1 of the status line
TEXT = (60, 344, 880, 372)  # the first line of the editor
# Fingerprints of the light pixels in STATUS.
SAYS = {
    "unsaved": "bca558e5d96a7b87",  # Unsaved changes.
    "saved": "2d2b28417c444f01",  # Saved to this device.
    "opened": "4198b367fd78741d",  # Document opened.
    "damaged": "4e486fbd5307b07c",  # This protected file is damaged. It was not opened.
    "unavailable": "9b4ae300f87bafce",  # Protected files are unavailable. Other files still work.
    "lost": "23da9ad43668f2f2",  # The unavailable message, under the editor.
}
HEADING = (54, 172, 284, 204)
DOCUMENTS = "0e34a68286132fea"  # Files, the heading of ordinary documents.
PROTECTED = "?"  # Protected, the heading of protected files.


def lit(frame: bytes, box: tuple[int, int, int, int]) -> bytes:
    """One byte for each pixel in `box`: whether it is text rather than background."""
    width, height, pixels = preview.ppm(frame)
    if (width, height) != (1280, 720):
        raise ValueError(f"unexpected mode {width}x{height}")
    x0, y0, x1, y1 = box
    return bytes(max(pixels[(y * width + x) * 3:(y * width + x) * 3 + 3]) > 120
                 for y in range(y0, y1) for x in range(x0, x1))


def fingerprint(frame: bytes, box) -> str:
    return hashlib.sha256(lit(frame, box)).hexdigest()[:16]


class Desktop:
    """One start of a disk; every step waits for the screen, never for a guessed time."""

    def __init__(self, directory: Path, image: bytes, args, qemu: Path, env: dict):
        directory.mkdir(parents=True)
        net.stage(directory, args.bios_rom, args.vga_rom)
        publish(directory / "volume.img", image)
        self.directory, self.deadline, self.steps = directory, time.monotonic() + args.timeout, []
        self.stderr = (directory / "stderr.txt").open("xb")
        self.process = subprocess.Popen([*net.guest_command(qemu), "-nic", "none", "-qmp", "stdio"], cwd=directory,
                                        env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=self.stderr,
                                        bufsize=0)
        self.control = preview.QmpPipe(self.process, self.deadline)

    def __enter__(self):
        return self

    def __exit__(self, *_):
        if self.process.poll() is None:
            self.process.terminate()
            try:
                self.process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()
        self.stderr.close()

    def serial(self) -> bytes:
        if self.process.poll() is not None or time.monotonic() >= self.deadline:
            raise ValueError("the desktop stopped or did not answer in time")
        path = self.directory / "serial.txt"
        return path.read_bytes() if path.exists() else b""

    def until(self, what: str, test):
        while not (found := test()):
            self.serial()
            time.sleep(0.3)
        self.steps.append(what)
        return found

    def keys(self, *codes: str) -> None:
        for code in codes:
            self.serial()
            self.control.command("send-key", {"keys": [{"type": "qcode", "data": key} for key in code.split("+")],
                                              "hold-time": 30})
            time.sleep(0.2)

    def type(self, text: str) -> None:
        self.keys(*("spc" if char == " " else char for char in text))

    def frame(self) -> bytes:
        """The screen now. Only the last screen of each step stays in the run directory."""
        path = self.directory / f"screen-{len(self.steps):02}.ppm"
        self.control.command("screendump", {"filename": path.name})
        return private_path(path, regular=True).read_bytes()

    def says(self, name: str) -> bytes:
        """Wait until the status line reads `name`; returns that screen."""
        def look():
            self.last = self.frame()
            return self.last if fingerprint(self.last, STATUS) == SAYS[name] else None
        return self.until(name, look)

    def opens(self, text: bytes) -> None:
        """Open the focused file; its first line must be `text`."""
        self.keys("ret")
        self.says("opened")
        self.keys("end")  # the caret hides part of a letter elsewhere
        self.until("the same text", lambda: line(self.frame()) == text)

    def ready(self, serving: int) -> None:
        def look():
            seen = projects.outcome(self.serial())
            try:
                projects.desktop(self.serial())
            except ValueError:
                return False
            return seen["serving"] == [serving]
        self.until("desktop", look)

    def protected(self) -> None:
        """From the start: open the choice of lists and take protected files."""
        self.keys("tab", "tab", "tab", "ret", "tab", "tab", "ret")
        self.until("protected files", lambda: fingerprint(self.frame(), HEADING) == PROTECTED)

    def new(self, text: str) -> None:
        self.keys("ret")
        self.says("unsaved")
        self.type(text)

    def ordinary(self, text: str) -> None:
        """From the choice of lists on protected files: make and save an ordinary document."""
        self.keys("ret", "shift+tab", "shift+tab", "ret")
        self.until("documents", lambda: fingerprint(self.frame(), HEADING) == DOCUMENTS)
        self.keys("shift+tab", "shift+tab", "shift+tab")
        self.new(text)
        self.keys("ctrl+s")
        self.says("saved")

    def stop(self) -> bytes:
        """The disk after the guest was stopped; every process must have survived until then."""
        serial = self.serial()
        if net.FAILURE.search(serial):
            raise ValueError("the serial log reports a failure")
        self.outcome = projects.outcome(serial)
        self.__exit__()
        return private_path(self.directory / "volume.img", regular=True).read_bytes()


def line(frame: bytes) -> bytes:
    """The first line of the editor without the caret, a column that is lit from top to bottom."""
    x0, y0, x1, y1 = TEXT
    width, found = x1 - x0, lit(frame, TEXT)
    columns = [found[x::width] for x in range(width)]
    text = [b"\0" * len(c) if sum(c) >= 20 else c for c in columns]
    if not any(map(any, text)):
        return b""
    return b"".join(text)


def absent(image: bytes, *texts: str) -> None:
    for text in texts:
        if any(word.encode() in image for word in (text, *text.split())):
            raise ValueError(f"{text!r} is readable on the disk")


def stored(image: bytes) -> list[bytes]:
    """The stored bytes of the key state and both protected files."""
    base = v.FIRST * v.SECTOR
    volume = image[base:base + projects.SCOPE * v.SECTOR]
    entries = v.choose(volume, allow_v5=True)["entries"]
    return [bytes(v.content(volume, entries[index]["current"])) for index in (projects.KEYS, FIRST, SECOND)]


def expect(name: str, got, wanted) -> None:
    if got != wanted:
        raise ValueError(f"{name}: {got}, expected {wanted}")


def works(start, report: dict) -> None:
    with start("make", None) as files:
        files.ready(1)
        files.protected()
        files.keys("shift+tab", "shift+tab", "shift+tab")
        files.new("orchard notes")
        files.keys("ctrl+s")
        first = line(files.says("saved"))
        files.keys("esc")
        files.new("winter plan")
        files.keys("ctrl+s")
        second = line(files.says("saved"))
        if not first or not second or first == second:
            raise ValueError("the editor does not show the typed texts")
        made = files.stop()
    expect("revisions after making", projects.objects(made, SECOND), (1, 1, 1))
    absent(made, "orchard notes", "winter plan")
    with start("reopen", made) as files:
        files.ready(1)
        files.protected()
        files.keys("tab")
        files.opens(first)
        files.type(" moved")
        files.keys("ctrl+s")
        changed = line(files.says("saved"))
        if changed == first:
            raise ValueError("the change is not shown")
        saved = files.stop()
    expect("revisions after the change", projects.objects(saved, SECOND), (1, 2, 1))
    absent(saved, "orchard notes", "winter plan", "moved")
    damaged = projects.edit(saved, FIRST)
    with start("damaged-file", damaged) as files:
        files.ready(1)
        files.protected()
        files.keys("tab", "ret")
        files.says("damaged")
        files.keys("tab")
        files.opens(second)
        expect("disk with a damaged file", files.stop() == damaged, True)
    refused = projects.damaged_disks(saved)["keys-damaged"]
    with start("damaged-keys", refused) as files:
        files.ready(2)
        files.keys("tab", "tab", "tab", "ret", "tab", "tab", "ret")
        files.says("unavailable")
        files.ordinary("plain words")
        image = files.stop()
    expect("revisions with damaged keys", projects.objects(image, SECOND, 0), (1, 2, 1, 1))
    expect("protected bytes with damaged keys", stored(image), stored(refused))


def faults(start, report: dict) -> None:
    with start("fault", None) as files:
        files.ready(1)
        files.protected()
        files.keys("shift+tab", "shift+tab", "shift+tab")
        files.new("orchard notes")
        typed = line(files.frame())
        files.keys("ctrl+s")
        frame = files.says("lost")
        expect("text after the fault", line(frame) == typed and any(typed), True)
        files.until("the service ended", lambda: projects.ENDED in files.serial())
        files.keys("esc", "tab", "ret")  # discard the draft
        files.says("unavailable")
        files.keys("tab", "tab", "tab")
        files.ordinary("plain words")
        image = files.stop()
    expect("objects after the fault", projects.objects(image, 0), (1, 0, 1))
    absent(image, "orchard notes")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--timeout", type=int, default=180, help="seconds per start")
    args = parser.parse_args()
    manifest = json.loads(private_path(BUILD / "manifest.json", regular=True).read_text())
    feature = manifest.get("kernel_feature")
    if feature not in (FEATURE, FAULT) or manifest.get("source_sha256") != source_hash():
        raise SystemExit(f"Build {FEATURE} or {FAULT} from this source first")
    net.check_esp(BUILD / "esp", manifest)
    env = environment()
    qemu = Path(shutil.which("qemu-system-x86_64", path=env["PATH"]) or "missing")
    path = BUILD / f"{feature}-report.json"
    path.unlink(missing_ok=True)  # a failed run must not leave an older pass behind
    root = private_path(BUILD / "run" / ("window-files-projects-" + uuid.uuid4().hex))
    root.mkdir(parents=True)
    blank = root / "blank.img"
    v.create_image(blank, "empty", v.VOLUME_SECTORS_V5)
    report = dict(schema_version=1, passed=False, feature=feature, source_sha256=manifest["source_sha256"],
                  qemu_sha256=sha256(qemu), scope=__doc__.split("\n\n", 1)[1], starts={}, error=None)
    started = time.monotonic()
    running = None

    def start(name: str, image: bytes | None) -> Desktop:
        nonlocal running
        running = Desktop(root / name, image if image is not None else blank.read_bytes(), args, qemu, env)
        report["starts"][name] = running.steps
        return running

    try:
        (faults if feature == FAULT else works)(start, report)
        report["passed"] = True
    except (OSError, RuntimeError, ValueError) as error:
        report["error"] = f"{error}"
        if running and getattr(running, "last", None):
            report["status_line"] = fingerprint(running.last, STATUS)
            report["screen"] = str((running.directory / f"screen-{len(running.steps):02}.ppm").relative_to(BUILD))
    report["duration_s"] = round(time.monotonic() - started, 1)
    publish_json(path, report)
    print(json.dumps({k: report[k] for k in ("feature", "passed", "error", "duration_s", "starts")}, indent=1))
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
