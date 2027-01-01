#!/usr/bin/env python3
"""The real Files app with protected files (kernel feature test-window-session-projects-files).

Files is driven over QMP with the keyboard only. One disk goes through these starts. After the new name
each row of starts has its own copy of the disk, and three rows run at the same time:

* two protected files are made and saved; no text of either occurs on the disk;
* after a cold start the first shows the same text again, is changed and is saved as revision 2;
* it gets a new name: one that is too long is refused with a message, the next one is saved as
  revision 3 and is in the list after a cold start. The volume only has a neutral name for each
  protected file, and no name that was typed occurs on the disk;
* a search for a piece of the text of the second file finds and opens it, one for other words finds
  nothing, and with the first file damaged the same search finds the second and names the damage;
* its older version is shown. The shell asks the user before it comes back: after a refusal nothing
  has changed, after an allowance the older text is saved as revision 4;
* with that file damaged, it is listed under its neutral name and only that file reports the damage.
  Three refusals to bring its older version back end the questions: the fourth request and an export
  of the other file are refused without one, that file still opens, and the disk stays the same;
* on the same damaged disk an allowance brings the older version back, the damaged one stays in the
  history, and an export that is allowed saves an ordinary document with the text of the other file;
* with a damaged key state Files says that protected files are unavailable, leaves them unchanged
  and still saves an ordinary document;
* on a computer without a random device whose TPM is slow after the start, Files says at once that
  protected files are unavailable. Without a restart the keys then come, a new protected file is
  saved, and the network has an address;
* the time zone is changed in Settings, undone and changed again: the clock shows its
  hour, also after a restart;
* the language is changed in Settings while a changed text is open. Files says in Dutch that it is
  not saved, the text is the same, and it is saved. The next start is in Dutch and shows that text;
* "Keys one at a time" is turned on in Settings. Ctrl and then S saves, the screen names Ctrl in
  between, and after the next start it works again;
* with a damaged sector in the newest copy of the volume's table Files opens the state before it,
  says that the last saved change may be missing, and changes nothing on the disk except that
  the damaged copy is made invalid for good. The bar at the top says it too, for somebody who
  does not open Files.

With kernel feature test-window-session-projects-files-end the service faults when the text of
a first save is in its queue and before it stores it. The text must stay on screen, no protected
file may exist, and after that an ordinary document must still be saved. Then the disk
takes no more writes during another save: Files says that the save is uncertain, and leaving asks
first and says so too.

With kernel feature test-window-session-projects-files-shell the kernel disturbs four questions, in
the name of the process that could do the same:

* the first leaves the screen while the service still waits, both endpoints between the shell and
  the service are full, and the shell seems to allow another question. A setting still changes, and
  opening Settings withdraws the question;
* the shell allows the first once more while the second is on the screen, and ends: the second is
  refused, and nothing changed;
* the new shell asks the third, and the older text comes back;
* the service ends while the fourth is on the screen: it disappears by itself and exports nothing.

With kernel feature test-window-session-projects-files-closed the service closes, during a question,
the handle that gives a new shell its link, and the shell ends. The desktop comes back, that question
and an export are refused without a dialog, and the file and a setting can still be saved.

What the screen says is compared with stored fingerprints of the status line (1280x720; English, and
Dutch after the change of language).
A shown text is compared with the screen on which it was typed. Power cuts are in
run_window_projects.py; pointer input, other languages and sizes, and hardware are outside this gate."""
from __future__ import annotations

import argparse
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess
import time
import uuid

from common import BUILD, environment, sha256, source_hash, tpm_args
from capture_graphics import encode_png
from run_fpu import private_path, publish, publish_json
import run_disk_layouts
import run_materiaal_preview as preview
import run_settings
import run_tpm
import run_window_projects as projects
import run_window_session_net as net
from run_window_sign_in import relay
import volume_disk as v

FEATURE = "test-window-session-projects-files"
FAULT = FEATURE + "-end"
SHELL = FEATURE + "-shell"
CLOSED = FEATURE + "-closed"
FIRST, SECOND = 24, 25
STATUS = (50, 574, 880, 602)  # x0, y0, x1, y1 of the status line
TEXT = (60, 344, 880, 372)  # the first line of the editor
BAR = (300, 4, 760, 40)  # the newest message of the system, in the bar at the top
CHANGE_LOST = "c8f20075642f621e"  # The last change may be missing.
PREVIEW = (470, 418, 830, 442)  # the changed line of an older version, beside the current one
# Fingerprints of the light pixels in STATUS.
ASKS = (380, 204, 760, 236)  # the heading of a question
QUESTIONS = {
    "restore": "ddc4087fbb553a68",  # Restore an older version?
    "recover": "a957a33ce860584d",  # Recover a damaged file?
    "export": "3fa7e08657a6bf61",  # Export without protection?
}
ANSWERS = (0, 405, 1280, 706)  # from the first answer to the last line of the screen
UNKNOWN = (60, 310, 880, 338)  # the sentence of the question on closing
UNKNOWN_ASKED = "8d7fda533fc45aeb"  # It is not known whether the last change was stored.
WHOLE = {
    "restore": "71a175d197b04c45",
    "recover": "46fc5d3221f78a8f",
    "export": "2647b11da7a39801",
}
SAYS = {
    "unsaved": "bca558e5d96a7b87",  # Unsaved changes.
    "saved": "2d2b28417c444f01",  # Saved to this device.
    "renamed": "8f9dd9b79e3cf502",  # Renamed. Save to keep the change.
    "too long": "6a36916b2c537fdc",  # This name is too long.
    "opened": "4198b367fd78741d",  # Document opened.
    "damaged": "4e486fbd5307b07c",  # This protected file is damaged. It was not opened.
    "unavailable": "9b4ae300f87bafce",  # Protected files are unavailable. Other files still work.
    "not allowed": "9304c9b7d97e7511",  # Not allowed. Nothing changed.
    "no export": "1f750d0f38763353",  # The same, under the editor.
    "ask later": "7e08614027c2f310",  # Asked too often. Try again in a few minutes.
    "no export now": "8dac61647e4c9b71",  # The same, under the editor.
    "restored": "877245240813114a",  # Earlier content saved as a new revision.
    "change lost": "1414168a596dddef",  # The last saved change may be missing. Check your latest files.
    "not searched": "0755d1a90a06d6da",  # A damaged file was not searched.
    "unsaved nl": "0d83ba599d37346c",  # Niet-opgeslagen wijzigingen.
    "saved nl": "680e8c76a3bc7522",  # Op dit apparaat opgeslagen.
    "opened bg": "1ca9e0d03271d645",  # Документът е отворен.
    "unknown": "eb2e863da0642a14",  # Save uncertain. Text stays open.
    "lost": "23da9ad43668f2f2",  # The unavailable message, under the editor.
}
HEADING = (54, 172, 284, 204)
ROWS = (110, 226, 440, 250)  # the first name in the list
DOCUMENTS = "0e34a68286132fea"  # Files, the heading of ordinary documents.
PROTECTED = "f9cb419c1da2ce53"  # Protected, the heading of protected files.
PROTECTED_NL = "0f80551d73069db4"  # The same heading in Dutch.
OLDER = "26edb64f4d9f8830"  # orchard notes
TYPED = "05f98c7f98e32bce"  # orchard notes, as `line` reads it in the editor
ZONE = re.compile(rb"^WINDOW:SETTINGS:SHOWN:(\d+)\r?$", re.M)
HOURS = (1190, 690, 1206, 712)  # both hour digits, excluding colon and minutes
UTC_HOURS = (1159, 690, 1175, 712)  # the same digits, moved to the left by the name " UTC" after the clock
# shortcut: fixed 1280x720 Inter 100% RTC fixture; update these producer-bound masks if it changes.
UTC_HOUR = "6122ee12b769e78e"  # 09, from the native fixed-RTC capture
ATHENS_HOUR = "47c3cc74740cc841"  # 12, including the summer offset
CLOCK = (1190, 690, 1232, 712)  # hours and minutes
NO_TIME = "904e7b13f0683b95"  # --:--, and without a time no name UTC either
CHIP = (560, 8, 720, 44)  # the keys that stay down, at the top in the middle
FIELD = (524, 176, 547, 200)  # the search text, without the caret
LIST = (110, 226, 440, 350)  # the first two names in the list
FOUND = ("d9d704b7df7f830f", "261bb7d5375f7de8")  # "r p", and only the file with "winter plan" in the list


LIT_CHANNEL = bytes(value > 120 for value in range(256))


def lit(frame: bytes, box: tuple[int, int, int, int]) -> bytes:
    """One byte for each pixel in `box`: whether it is text rather than background."""
    width, height, pixels = preview.ppm(frame)
    if (width, height) != (1280, 720):
        raise ValueError(f"unexpected mode {width}x{height}")
    x0, y0, x1, y1 = box
    if not (0 <= x0 <= x1 <= width and 0 <= y0 <= y1 <= height):
        raise ValueError("screen region outside the frame")
    rgb = b"".join(pixels[(y * width + x0) * 3:(y * width + x1) * 3] for y in range(y0, y1))
    # Each channel is now 0 or 1. OR all pixels at once, keeping a byte per pixel
    # (including trailing zeroes) for the existing screen fingerprints.
    flags = rgb.translate(LIT_CHANNEL)
    red, green, blue = (int.from_bytes(flags[i::3], "little") for i in range(3))
    return (red | green | blue).to_bytes(len(rgb) // 3, "little")


def fingerprint(frame: bytes, box) -> str:
    return hashlib.sha256(lit(frame, box)).hexdigest()[:16]


def failure_evidence(report, running, root=None):
    """A failed QMP dump can leave a partial PPM. Keep the primary error in the report."""
    if running is None:
        return
    if getattr(running, "last", None):
        try:
            report["status_line"] = fingerprint(running.last, STATUS)
        except ValueError as error:
            report["status_error"] = type(error).__name__
    if root is not None:
        try:
            screens = sorted(running.directory.glob("screen-*.ppm"))
            if screens:
                path = private_path(screens[-1], regular=True)
                publish(root / "failed-screen.png", encode_png(path.read_bytes()))
                report["screen"] = str(path.relative_to(BUILD))
        except (OSError, ValueError) as error:
            report["screen_error"] = type(error).__name__


class Desktop:
    """One start of a disk; every step waits for the screen, never for a guessed time."""

    def __init__(self, directory: Path, image: bytes, args, qemu: Path, env: dict, extra: tuple = (),
                 tpm: Path | None = None):
        directory.mkdir(parents=True)
        net.stage(directory, args.bios_rom, args.vga_rom)
        publish(directory / "volume.img", image)
        self.directory, self.deadline = directory, time.monotonic() + args.timeout
        self.steps, self.remaining_s = [], []
        command = [*net.guest_command(qemu), "-nic", "none", *extra, "-qmp", "stdio"]
        if tpm:
            # A computer: no random device, a TPM and a network.
            net.as_computer(command)
            command += [*tpm_args(tpm, directory), *net.NETWORK]
        with (directory / "stderr.txt").open("xb") as stderr:
            self.process = subprocess.Popen(command, cwd=directory, env=env, stdin=subprocess.PIPE,
                                            stdout=subprocess.PIPE, stderr=stderr, bufsize=0)
        self.control = None
        try:
            self.control = preview.QmpPipe(self.process, self.deadline)
        except BaseException:
            # The caller has no context manager yet if the greeting fails.
            self.__exit__()
            raise

    def __enter__(self):
        return self

    def __exit__(self, _=None, error=None, *__):
        if error:
            error.desktop = self  # for the screen that main keeps
        try:
            if self.process.poll() is None:
                self.process.terminate()
                try:
                    self.process.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    self.process.kill()
                    self.process.wait()
        finally:
            if self.control is not None:
                self.control.close()
                self.control = None
            else:
                self.process.stdin.close()
                self.process.stdout.close()

    def serial(self) -> bytes:
        if self.process.poll() is not None or time.monotonic() >= self.deadline:
            raise ValueError("the desktop stopped or did not answer in time")
        path = self.directory / "serial.txt"
        return path.read_bytes() if path.exists() else b""

    def until(self, what: str, test):
        started = time.monotonic()
        try:
            while not (found := test()):
                self.serial()
                time.sleep(0.3)
        except (TimeoutError, ValueError) as error:
            if type(error) not in (TimeoutError, ValueError):
                raise  # Subclasses such as UnicodeDecodeError require their original arguments.
            # Both runners serialize str(error). Keep incomplete waits out of the passed steps.
            elapsed = time.monotonic() - started
            detail = f"{error} while waiting for {what} ({elapsed:.1f}s waited, {self.deadline - started:.1f}s left at entry)"
            raise type(error)(detail) from error
        self.record_step(what)
        return found

    def record_step(self, what: str) -> None:
        # Keep repeated names in order and retain the original per-boot deadline.
        remaining = self.deadline - time.monotonic()
        if remaining <= 0:
            raise TimeoutError(f"desktop deadline elapsed before confirming {what}")
        self.steps.append(what)
        self.remaining_s.append(round(remaining, 1))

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

    def settle(self) -> None:
        """Wait until the screen stayed the same for 2.5 seconds."""
        self.last, still = self.frame(), time.monotonic()
        while time.monotonic() - still < 2.5:
            self.serial()
            time.sleep(0.3)
            before, self.last = self.last, self.frame()
            if self.last != before:
                still = time.monotonic()

    def asks(self, name: str) -> None:
        def look():
            self.last = self.frame()
            return fingerprint(self.last, ASKS) == QUESTIONS[name]
        self.until(f"question: {name}", look)
        # The question takes no key before all of it is on the screen, and a slow computer
        # shows the heading seconds earlier.
        def whole():
            self.last = self.frame()
            return fingerprint(self.last, ANSWERS) == WHOLE[name]
        self.until("its answers", whole)
        # The compositor paints from where it was and goes on at the top, so another part can
        # be the last one. An allowance counts only a second after that.
        self.settle()

    def allow(self) -> None:
        self.keys("tab", "ret")

    def reports(self, name: str, *values: int) -> None:
        """Wait until `values` are the last ones that the kernel printed for `name`."""
        def look():
            seen = [int(value) for label, value in projects.LINE.findall(projects.normalise_serial(self.serial()))
                    if label.decode() == name]
            return seen[-len(values):] == list(values)
        self.until(f"{name} {values}", look)

    def opens(self, text: bytes, says: str = "opened") -> None:
        """Open the focused file; its first line must be `text`."""
        self.keys("ret")
        self.shows(text, says)

    def shows(self, text: bytes, says: str) -> None:
        self.says(says)
        self.keys("end")  # the caret hides part of a letter elsewhere
        self.until("the same text", lambda: line(self.frame()) == text)

    def ready(self, *serving: int) -> None:
        def look():
            raw = self.serial()
            seen = projects.outcome(raw)
            try:
                projects.desktop(raw)
            except ValueError:
                return False
            return seen["serving"] == list(serving) and run_disk_layouts.files_ready(raw) is not None
        self.until("desktop", look)

    def protected(self) -> None:
        """From the start: open the choice of lists and take protected files."""
        self.keys("tab", "tab", "tab", "ret", "tab", "tab", "ret")
        self.until("protected files", lambda: fingerprint(self.frame(), HEADING) == PROTECTED)
        self.settle()  # the heading comes before the names

    def rows(self) -> bytes:
        return lit(self.frame(), ROWS)

    def search(self, text: str) -> None:
        """Keep `text` short: the search runs at every key, and an app that has 16 key events waiting drops them."""
        self.keys("ctrl+f")
        self.type(text)

    def finds(self) -> None:
        """Search for a part of "winter plan", and send no other key before exactly that file is listed."""
        def look():
            frame = self.frame()
            return (fingerprint(frame, FIELD), fingerprint(frame, LIST)) == FOUND
        self.search("r p")
        self.until("one file found", look)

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
        if re.findall(rb"^LANGUAGE:FIRMWARE:0*(\d+)\r?$", serial, re.M) != [b"%d" % int.from_bytes(b"en", "little")]:
            raise ValueError("the desktop did not get the language of the firmware")
        self.outcome = projects.outcome(serial)
        if self.outcome["admin_held"] != [0]:
            raise ValueError(f"init kept its key management links: {self.outcome['admin_held']}")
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


def typed_line(frame: bytes, known: str) -> bytes | None:
    """The first line of the editor, once it reads the text with the fingerprint `known`."""
    found = line(frame)
    return found if hashlib.sha256(found).hexdigest()[:16] == known else None


def absent(image: bytes, *texts: str) -> None:
    for text in texts:
        # Three letters can occur in encrypted bytes by chance.
        if any(word.encode() in image for word in (text, *text.split()) if len(word) > 3):
            raise ValueError(f"{text!r} is readable on the disk")


def entries(image: bytes) -> tuple[bytes, list[dict]]:
    base = v.FIRST * v.SECTOR
    volume = image[base:base + projects.SCOPE * v.SECTOR]
    return volume, v.choose(volume, allow_v5=True)["entries"]


def stored(image: bytes) -> list[bytes]:
    """The stored bytes of the key state and both protected files."""
    volume, found = entries(image)
    return [bytes(v.content(volume, found[index]["current"])) for index in (projects.KEYS, FIRST, SECOND)]


def neutral(image: bytes) -> None:
    """Every kept version of the protected files has only its place as its name."""
    for index in (FIRST, SECOND):
        entry = entries(image)[1][index]
        names = {version["name"] for version in (entry["current"], *entry["history"])}
        expect(f"names of object {index}", names, {b"protected-%d.byuf" % index})


def expect(name: str, got, wanted) -> None:
    if got != wanted:
        raise ValueError(f"{name}: {got}, expected {wanted}")


def together(*rows) -> None:
    """Run every row, four at a time; the first that failed ends the test after the others."""
    with ThreadPoolExecutor(4) as pool:
        for done in [pool.submit(row) for row in rows]:
            done.result()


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
    absent(made, "orchard notes", "winter plan", "New document")
    neutral(made)
    with start("reopen", made) as files:
        files.ready(1)
        files.protected()
        before = files.rows()
        files.keys("tab")
        files.opens(first)
        files.type(" moved")
        files.keys("ctrl+s")
        changed = line(files.says("saved"))
        if changed == first:
            raise ValueError("the change is not shown")
        files.keys("f2")
        files.type("x" * 28)
        files.keys("ret")
        files.says("too long")
        files.keys("esc", "f2")
        files.type("meadow")
        files.keys("ret")
        files.says("renamed")
        files.keys("ctrl+s")
        files.says("saved")
        saved = files.stop()
    expect("revisions after the change", projects.objects(saved, SECOND), (1, 3, 1))
    expect("older versions", [x["revision"] for x in entries(saved)[1][FIRST]["history"]], [1])
    absent(saved, "orchard notes", "winter plan", "moved", "meadow")
    neutral(saved)
    damaged = projects.edit(saved, FIRST)

    def older_version() -> None:
        with start("renamed", saved) as files:
            files.ready(1)
            files.protected()
            renamed = files.rows()
            files.keys("tab")
            files.opens(changed)
            files.keys("alt+h")
            files.until("the older version", lambda: fingerprint(files.frame(), PREVIEW) == OLDER)
            files.keys("tab", "tab", "ret")
            files.asks("restore")
            files.keys("ret")  # Cancel has the focus.
            files.says("not allowed")
            refused = private_path(files.directory / "volume.img", regular=True).read_bytes()
            expect("disk after a refusal", refused == saved, True)
            files.keys("ret")
            files.asks("restore")
            files.allow()
            files.shows(first, "restored")
            restored = files.stop()
        expect("revisions after the restore", projects.objects(restored, SECOND), (1, 4, 1))
        expect("older versions after it", [x["revision"] for x in entries(restored)[1][FIRST]["history"]], [3, 1])
        absent(restored, "orchard notes", "winter plan", "moved", "meadow")
        neutral(restored)
        with start("damaged-file", damaged) as files:
            files.ready(1)
            files.protected()
            if len({before, renamed, files.rows()}) != 3:
                raise ValueError("the list does not show the new name or the neutral one")
            files.keys("tab")
            for number in range(1, 5):
                files.keys("ret")
                if number < 4:
                    files.asks("recover")
                    files.keys("esc")
                files.reports("PROJECTS:ASKING", number, 0)
                files.says("damaged" if number < 4 else "ask later")
            files.keys("tab")
            files.opens(second)
            files.keys("ctrl+g")  # export
            files.says("no export now")
            expect("disk with a damaged file", files.stop() == damaged, True)

    def recovery() -> None:
        with start("recovered", damaged) as files:
            files.ready(1)
            files.protected()
            files.keys("tab", "ret")
            files.asks("recover")
            files.allow()
            files.shows(first, "restored")
            files.keys("esc", *("tab",) * 5)
            files.opens(second)
            files.keys("ctrl+g")
            files.asks("export")
            files.allow()
            files.shows(second, "saved")
            recovered = files.stop()
        expect("revisions after the recovery", projects.objects(recovered, SECOND, 0), (1, 4, 1, 1))
        volume, found = entries(recovered)
        was, before_it = entries(damaged)
        expect("the damaged version in the history", v.content(volume, found[FIRST]["history"][0]),
               v.content(was, before_it[FIRST]["current"]))
        expect("the exported text", bytes(v.content(volume, found[0]["current"])).strip(), b"winter plan")
        absent(recovered, "orchard notes", "moved", "meadow")

    def search() -> None:
        with start("search", saved) as files:
            files.ready(1)
            files.protected()
            files.search("zeb")
            files.until("no file", lambda: not any(files.rows()))
            files.keys(*("backspace",) * 3)
            files.until("every file again", lambda: any(files.rows()))
            files.finds()
            files.opens(second)  # Enter opens the first file that was found.
            expect("disk after the search", files.stop() == saved, True)

    def damaged_search() -> None:
        with start("damaged-search", damaged) as files:
            files.ready(1)
            files.protected()
            files.finds()
            files.says("not searched")
            files.opens(second)
            expect("disk after a search with a damaged file", files.stop() == damaged, True)

    def damaged_keys() -> None:
        refused = projects.damaged_disks(saved)["keys-damaged"]
        with start("damaged-keys", refused) as files:
            files.ready(2)
            files.keys("tab", "tab", "tab", "ret", "tab", "tab", "ret")
            files.says("unavailable")
            files.ordinary("plain words")
            image = files.stop()
        expect("revisions with damaged keys", projects.objects(image, SECOND, 0), (1, 3, 1, 1))
        expect("protected bytes with damaged keys", stored(image), stored(refused))

    def lost_change() -> None:
        image, newest = bytearray(saved), v.choose(entries(saved)[0], allow_v5=True)["generation"]
        damaged_copy = (v.FIRST + newest % 2 * v.TABLE_SECTORS) * v.SECTOR
        image[damaged_copy + v.SECTOR + 9] ^= 0x40
        expect("generation left", v.choose(entries(image)[0], allow_v5=True)["generation"], newest - 1)
        with start("lost-change", bytes(image)) as files:
            files.ready(1)
            files.says("change lost")
            files.until("the message in the bar", lambda: fingerprint(files.frame(), BAR) == CHANGE_LOST)
            # The start makes the damaged copy invalid for good, and writes nothing else.
            image[damaged_copy + v.TRAILER:damaged_copy + v.SECTOR] = b"\xff" * (v.SECTOR - v.TRAILER)
            expect("disk after a lost change", files.stop() == image, True)

    # Recovery can start immediately. The searches use independent copies of
    # the saved and damaged images, so either can take the next free worker.
    together(older_version, lambda: one_key_at_a_time(start, saved), lambda: language(start, saved),
             recovery, damaged_keys, search, lambda: slow_tpm(start, report), damaged_search, lambda: time_zone(start, saved),
             lambda: default_date(start, saved), lost_change)


SLOW_S = 11  # Longer than the ten seconds in which the services repeat one request.


def slow_tpm(start, report: dict) -> None:
    """Both sources of a computer are required, and the TPM only answers after `SLOW_S` at least."""
    said = report["slow_tpm"] = {}

    @contextmanager
    def slowly(name: str, image: bytes | None):
        """From the first refusal to the list of protected files, without a restart."""
        about, tpm, slow = said.setdefault(name, {}), run_tpm.fresh_state(), run_tpm.SlowRandom()
        with run_tpm.backend(about, tpm) as control, relay(control, slow) as front, \
                start(name, image, tpm=front) as files:
            files.ready()
            files.keys("tab", "tab", "tab", "ret", "tab", "tab", "ret")
            files.says("unavailable")
            files.until("the end of the first requests", lambda: time.monotonic() - slow.first > SLOW_S)
            expect("keys while the TPM is slow", projects.outcome(files.serial())["serving"], [])
            slow.done = True
            files.until("the keys", lambda: projects.outcome(files.serial())["serving"] == [1])
            files.until("an address", lambda: re.search(rb"NET:STATUS:LEASES:0*[1-9]", files.serial()))
            files.keys("f5", "shift+tab")  # Refresh; the button before it is "New document".
            files.until("the message gone", lambda: fingerprint(files.frame(), STATUS) != SAYS["unavailable"])
            files.settle()
            yield files
            serial = (files.directory / "serial.txt").read_bytes()
            net.check_sources(serial, True)
            if b"ENTROPY:TPM:TIMEOUT" not in serial:
                raise ValueError("the TPM was not slow")
            about.update(refused=slow.spoiled, answered=slow.given)

    with slowly("slow-tpm", None) as files:
        files.new("winter plan")
        files.keys("ctrl+s")
        text = line(files.says("saved"))
        made = files.stop()
    expect("revisions after a slow start", projects.objects(made), (1, 1))
    absent(made, "winter plan")
    # The stored keys come back late as well.
    with slowly("slow-tpm-again", made) as files:
        files.finds()
        files.opens(text)
        expect("disk after a slow start", files.stop() == made, True)


def language(start, image: bytes) -> None:
    """Change the language with an unsaved text open; the next start keeps the language, and
    takes one from the language file."""
    with start("language", image) as files:
        files.ready(1)
        files.protected()
        files.keys("tab", "ret")
        files.says("opened")
        files.keys("end")
        files.type(" later")
        text = line(files.says("unsaved"))
        files.keys(*run_settings.LANGUAGE_KEYS, "esc")
        files.says("unsaved nl")
        files.until("the same text", lambda: line(files.frame()) == text)
        files.keys("ctrl+s")
        files.says("saved nl")
        changed = files.stop()
    absent(changed, "later")
    with start("next start", changed) as files:
        files.ready(1)
        files.keys("tab", "tab", "tab", "ret", "tab", "tab", "ret")
        files.until("protected files", lambda: fingerprint(files.frame(), HEADING) == PROTECTED_NL)
        files.keys("tab", "ret")
        files.until("the open document", lambda: fingerprint(files.frame(), HEADING) != PROTECTED_NL)
        files.keys("end")  # the caret hides part of a letter elsewhere
        files.until("the same text", lambda: line(files.frame()) == text)
        # The letters of Bulgarian are in both page tables of the language file.
        files.keys(*run_settings.LANGUAGE_KEYS, "esc")
        files.says("opened bg")
        files.stop()


def default_date(start, image: bytes) -> None:
    """A date that firmware fills in after an empty battery: the chip calls it valid, the desktop shows no time."""
    with start("clock in 2000", image, "-rtc", "base=2000-01-01T09:30:00") as files:
        files.ready(1)
        files.until("no time", lambda: fingerprint(files.frame(), CLOCK) == NO_TIME)
        files.stop()


def time_zone(start, image: bytes) -> None:
    """The clock at the bottom follows the chosen zone, and still does after the next start."""
    def hours(files) -> str | None:
        frame = files.frame()
        # A covered or partial clock must not become the persisted-hour reference.
        places = (UTC_HOURS, UTC_HOUR), (HOURS, ATHENS_HOUR)
        return next((hour for box, hour in places if fingerprint(frame, box) == hour), None)

    def zone(files) -> int | None:
        """The zone in the last record that the service stored and the desktop shows."""
        records = ZONE.findall(files.serial())
        if not records:
            return None
        value = int(records[-1])
        return value >> 9 & 63 | (value >> 33 & 7) << 6

    def confirmed_hour(files, step, number, matches):
        # The clock can still be repainting after the settings record changes.
        previous = None

        def observe():
            nonlocal previous
            current = hours(files)
            if zone(files) != number or current is None or not matches(current):
                previous = None
                return None
            if previous == current:
                return current
            previous = current
            return None

        return files.until(step, observe)

    # Far from a new hour, and in summer: Athens is three hours ahead.
    clock = ("-rtc", "base=2026-07-01T09:30:00")
    with start("time zone", image, *clock) as files:
        files.ready(1)
        files.settle()  # the clock is painted last
        universal = UTC_HOUR
        files.until("universal hour", lambda: hours(files) == universal)
        files.keys(*run_settings.ZONE_KEYS)
        for keys, city, number in (("berlin", "Berlin", 4), (("ret", *"athens"), "Athens", 5)):
            # Enter goes to the first place that was found, and then chooses it.
            files.keys(*keys, "ret", "ret")
            files.until(f"stored: {city}", lambda: zone(files) == number)
        # The row after the clock undoes the last change, and pressed again brings it back.
        for keys, city, number in ((("tab", "tab", "tab", "ret"), "Berlin", 4), (("ret",), "Athens", 5)):
            files.keys(*keys)
            files.until(f"undone: {city}", lambda: zone(files) == number)
        files.keys("esc")  # Settings covers the clock
        files.settle()
        athens = ATHENS_HOUR
        confirmed_hour(files, "the hour of Athens", 5, lambda hour: hour == athens)
        changed = files.stop()
    with start("next start in the zone", changed, *clock) as files:
        files.ready(1)
        confirmed_hour(files, "the hour of Athens again", 5, lambda hour: hour == athens)
        # "No place yet" comes after the field and the button of the on-screen keyboard.
        files.keys(*run_settings.ZONE_KEYS, "tab", "tab", "ret", "esc")
        confirmed_hour(files, "universal time", 0, lambda hour: hour == universal)
        files.stop()


def one_key_at_a_time(start, image: bytes) -> None:
    """Save with Ctrl and then S; the setting is still on after the next start."""
    def saves(files, word: str) -> None:
        files.ready(1)
        files.protected()
        files.keys("tab", "ret")
        files.says("opened")
        files.keys("end")
        files.type(word)
        files.says("unsaved")

    def ctrl_then_s(files) -> None:
        bare = fingerprint(files.frame(), CHIP)
        files.keys("ctrl")
        files.until("Ctrl stays down", lambda: fingerprint(files.frame(), CHIP) != bare)
        files.keys("s")
        files.says("saved")
        files.until("Ctrl is let go", lambda: fingerprint(files.frame(), CHIP) == bare)

    with start("one key at a time", image) as files:
        saves(files, " first")
        files.keys(*run_settings.STICKY_KEYS)
        # A slow machine still has these keys to do: until then the old screen says "unsaved" too.
        files.until("the setting is on", lambda: projects.desktop(files.serial())[-1] >> 56 == 1)  # saved
        files.until("Settings is open", lambda: fingerprint(files.frame(), STATUS) != SAYS["unsaved"])
        files.keys("esc")
        files.says("unsaved")
        ctrl_then_s(files)
        kept = files.stop()
    expect("a new revision", revisions(kept)[1], revisions(image)[1] + 1)
    with start("still one key at a time", kept) as files:
        saves(files, " second")
        ctrl_then_s(files)
        expect("a second revision", revisions(files.stop())[1], revisions(kept)[1] + 1)


def faults(start, report: dict) -> None:
    with start("fault", None) as files:
        files.ready(1)
        files.protected()
        files.keys("shift+tab", "shift+tab", "shift+tab")
        files.new("orchard notes")
        # A slow machine paints the letters late. A lost letter fails at the time limit of the run.
        typed = files.until("the typed text", lambda: typed_line(files.frame(), TYPED))
        files.keys("ctrl+s")
        frame = files.says("lost")
        expect("text after the fault", line(frame) == typed and any(typed), True)
        files.until("the service ended", lambda: projects.ENDED in files.serial())
        files.keys("esc", "tab", "ret")  # discard the draft
        files.says("unavailable")
        files.keys("tab", "tab", "tab")
        files.ordinary("plain words")
        files.type(" more")
        files.says("unsaved")
        # The disk takes no more writes, and the kernel gives up on this one after 5 s.
        files.control.command("block_set_io_throttle", {"device": "volume", "bps": 0, "bps_rd": 0, "bps_wr": 1,
                                                        "iops": 0, "iops_rd": 0, "iops_wr": 0})
        files.keys("ctrl+s")
        files.says("unknown")
        files.keys("esc")
        files.settle()
        expect("the question after an unknown answer", fingerprint(files.last, UNKNOWN), UNKNOWN_ASKED)
        files.keys("ret")  # Cancel has the focus
        files.says("unknown")
        image = files.stop()
    expect("objects after the fault", projects.objects(image, 0), (1, 0, 1))
    absent(image, "orchard notes")


def revisions(image: bytes) -> list[int]:
    """Of the key state, the first protected file and the first document, beside a changed setting."""
    return [entries(image)[1][index]["revision"] for index in (projects.KEYS, FIRST, 0)]


def asked(files) -> bytes:
    """Save a file twice and ask for its older version; returns the older text."""
    files.ready(1)
    files.protected()
    files.keys("shift+tab", "shift+tab", "shift+tab")
    files.new("orchard notes")
    files.keys("ctrl+s")
    first = line(files.says("saved"))
    files.type(" moved")
    files.says("unsaved")
    files.keys("ctrl+s")
    files.says("saved")
    files.keys("alt+h", "tab", "tab", "ret")
    files.asks("restore")
    files.reports("PROJECTS:DISTURBED", 1)
    return first


def closed(start, report: dict) -> None:
    with start("closed", None) as files:
        asked(files)
        files.reports("PROJECTS:NO_QUESTIONS", 2)
        files.reports("RESTART_GENERATION", 2)
        files.says("not allowed")
        files.reports("PROJECTS:ASKING", 1, 0)
        shown = projects.desktop(files.serial())
        files.keys("esc", "ctrl+g")
        files.says("no export")
        files.reports("PROJECTS:ASKING", 1, 0)
        expect("revisions after both", revisions(private_path(files.directory / "volume.img",
                                                              regular=True).read_bytes()), [1, 2, 0])
        files.type(" again")
        files.says("unsaved")
        files.keys("ctrl+s")
        files.says("saved")
        files.keys(*run_settings.MOTION_KEYS)
        files.until("the setting", lambda: projects.desktop(files.serial())[-1] != shown[-1])
        image = files.stop()
    expect("revisions after another save", revisions(image), [1, 3, 0])
    absent(image, "orchard notes", "moved", "again")


def disturbed(start, report: dict) -> None:
    with start("disturbed", None) as files:
        first = asked(files)
        shown = projects.desktop(files.serial())
        files.keys(*run_settings.MOTION_KEYS)
        files.until("the setting", lambda: projects.desktop(files.serial())[-1] != shown[-1])
        files.reports("PROJECTS:ASKING", 0, 1)  # The question was still there.
        files.reports("PROJECTS:ASKING", 1, 0)
        files.keys("esc")
        files.says("not allowed")
        files.keys("ret")
        files.asks("restore")
        # Both endpoints took all that one sender may put there: a place stays free for the
        # other sender, and that of the shell held one message.
        files.reports("PROJECTS:FILLED", 14, 15)
        files.reports("PROJECTS:DISTURBED", 1, 2)
        files.reports("RESTART_GENERATION", 2)
        files.says("not allowed")
        files.reports("PROJECTS:ASKING", 2, 0)
        refused = private_path(files.directory / "volume.img", regular=True).read_bytes()
        expect("revisions after both", revisions(refused), [1, 2, 0])
        files.keys("ret")
        files.asks("restore")
        files.allow()
        files.shows(first, "restored")
        files.keys("ctrl+g")
        files.asks("export")
        files.until("the service ended", lambda: projects.ENDED in files.serial())
        ended = time.monotonic()
        frame = files.says("lost")
        # Files looks whether the service is there; the wait for an answer is 30 s.
        expect("Files saw the end in time", time.monotonic() - ended < 10, True)
        expect("text after the fault", line(frame), first)
        image = files.stop()
    expect("revisions after the restore", revisions(image), [1, 3, 0])
    absent(image, "orchard notes", "moved")


def accelerator_args(command: list[str], expected: str) -> list[str]:
    """Keep only the accelerator argument from the actual QEMU invocation."""
    if command.count("-accel") != 1:
        raise ValueError("expected one QEMU accelerator")
    index = command.index("-accel")
    pair = command[index:index + 2]
    if pair != ["-accel", expected]:
        raise ValueError("unexpected QEMU accelerator")
    return pair


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--timeout", type=int, default=180, help="seconds per start")
    args = parser.parse_args()
    manifest = json.loads(private_path(BUILD / "manifest.json", regular=True).read_text())
    feature = manifest.get("kernel_feature")
    if feature not in CASES or manifest.get("source_sha256") != source_hash():
        raise SystemExit(f"Build {', '.join(CASES)} from this source first")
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
                  qemu_sha256=sha256(qemu), scope=__doc__.split("\n\n", 1)[1],
                  starts={}, remaining_s={}, began_s={}, accelerators={}, error=None)
    started = time.monotonic()

    def start(name: str, image: bytes | None, *extra: str, tpm: Path | None = None) -> Desktop:
        running = Desktop(root / name, image if image is not None else blank.read_bytes(), args, qemu, env, extra, tpm)
        try:
            report["accelerators"][name] = accelerator_args(running.process.args, expected)
        except ValueError:
            running.__exit__()  # The caller has not entered the context yet.
            raise
        report["starts"][name] = running.steps
        report["remaining_s"][name] = running.remaining_s
        report["began_s"][name] = round(time.monotonic() - started, 1)
        return running

    try:
        expected = net.qemu_accel()
        CASES[feature](start, report)
        report["passed"] = True
    except (OSError, RuntimeError, ValueError) as error:
        report["error"] = f"{error}"
        failure_evidence(report, getattr(error, "desktop", None), root)
    report["duration_s"] = round(time.monotonic() - started, 1)
    publish_json(path, report)
    print(json.dumps({k: report[k] for k in ("feature", "passed", "error", "duration_s", "began_s", "starts")}, indent=1))
    return 0 if report["passed"] else 1


CASES = {FEATURE: works, FAULT: faults, SHELL: disturbed, CLOSED: closed}

if __name__ == "__main__":
    raise SystemExit(main())
