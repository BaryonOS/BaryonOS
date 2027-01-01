#!/usr/bin/env python3
"""A table goes from Files to Sheets in the product image (kernel feature native-window-session-net).

Everything is done with the keyboard. One disk goes through four starts:

* a table is typed in Files, gets a name that ends in .csv and is opened in Sheets from the menu.
  A cell is changed there and saved after resizing: the disk holds the new table and still has the older version;
* after a cold start the same table is opened again and Sheets shows the same cells. With a changed
  cell the window does not close before the person answers, and a shutdown is refused without ending
  Files; after a save the window closes. Files then says
  that Sheets is closed, gives no right to it and keeps its list;
* a second table is made in Files. With a changed cell of the first one in Sheets, Files opens the second:
  the first is saved without a key in Sheets, and then the second is on the screen.

In three more starts the computer is switched off or restarted with something unsaved. After "Cancel" every
app is still in the taskbar. After "Save" in Sheets, "Save" in Files and "Discard changes" in Files it
goes on without a second request, and the disk holds what the answer says.

With kernel feature test-window-session-net-recovery the input source faults while a changed cell is
not saved. The new display shows the same cells, and they are saved from there. In three more starts the
storage service faults: with unsaved text in Files, with an unsaved cell in Sheets, and during the first
disk write of a save. The text and the cell are saved as if nothing happened. After the broken save the
disk holds the old version or the whole new one, and Files says which.

With --ask Sheets asks for a table itself (ADR-APP-QUESTIONS-20261224) on the product image. Nothing is
given by Escape, by keys without a pause, by a key that stays down, by "Later", by a lock or by the
person who leaves the list. The document shown, and then another one from the list, are given after a
quiet second; each is changed and saved. After three questions without a document the next one does not come.
On the recovery image the display and then the storage service stop while the question is open. Built with
BARYON_OS_TEST_ASKING=1, Sheets asks and forges every answer on each turn: nothing comes of that.

The status line of Files is compared with stored fingerprints (1280x720, English). Sheets is compared
with its own screen from before. A protected file, pointer input and other languages and sizes are outside this gate."""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import shutil
import time
import uuid

from common import BUILD, environment, sha256, source_hash
from run_fpu import private_path, publish_json
import run_window_files_projects as files
import run_window_session_net as net
import volume_disk as v

FEATURE = "native-window-session-net"
FAULT = "test-window-session-net-recovery"
# Process 5, the input source, faults once at tick 7000 (70 s).
# Process 2 is the storage service.
FAULTS = {"fault": "5 1 7000 1", "storage-files": "2 1 5000 1", "storage-sheets": "2 1 7000 1",
          "storage-save": "2 5 5000 1", "closed": "2 1 4000 1", "reopened": "2 1 7000 1",
          "ask-display": "5 1 9000 1", "ask-storage": "2 1 9000 1"}
CELLS = (104, 218, 424, 430)  # the cells of Sheets, without its title
BAR = (0, 690, 1050, 718)  # the taskbar with its apps, without the clock
FIRST_FILE = (70, 244, 96, 266)  # the symbol of the first file; empty while Files loads its list
SAYS = {
    "opened in sheets": "4b1ce860bfcecd6f",  # Opened in Spreadsheets.
    "sheets closed": "17066aecd94fca8f",  # Spreadsheets is closed. Restart to use it.
}
files.SAYS.update(SAYS)
FIRST, SECOND, THIRD, FOURTH = (b"a,b\n%d,2" % n for n in (1, 7, 8, 9))
OTHER = 1, b"meer.csv", b"c,d\n3,4"


class Desktop(files.Desktop):
    def up(self) -> None:
        started = time.monotonic()
        self.until("desktop", lambda: b"WINDOW:SETTINGS:SHOWN:" in self.serial())
        self.until("files", lambda: files.fingerprint(self.frame(), files.HEADING) == files.DOCUMENTS)
        self.pace = max(1.0, (time.monotonic() - started) / 10)

    def edge(self, key: str, down: bool) -> None:
        self.control.command("input-send-event", {"events": [
            {"type": "key", "data": {"down": down, "key": {"type": "qcode", "data": key}}}]})
        time.sleep(0.2)

    def window(self, tabs: int) -> None:
        """Alt+Tab: Files, Calculator, Photos, Sheets, Diagnostics."""
        self.edge("alt", True)
        for _ in range(tabs):
            self.edge("tab", True)
            self.edge("tab", False)
        self.edge("alt", False)

    def open(self, name: str, starts: int) -> None:
        """Search finds the app that ended and starts it, as the start with this number."""
        for keys in (("f3",), name, ("ret",)):
            self.keys(*keys)
            self.settle()
        self.until(f"a new {name}", lambda: self.serial().count(b"WINDOW:APP_START_PID:") == starts)
        self.settle()  # it comes to the front

    def cells(self) -> bytes:
        # Use one capture for the cells, title buttons and Files heading.
        self.last = self.frame()
        return files.lit(self.last, CELLS)

    def settled(self, what: str, test) -> bytes:
        """The cells once they stay the same for a tenth of the time of a start and `test`
        accepts them: a slow machine stops for seconds between two parts of one screen."""
        since, before = time.monotonic(), None

        def look():
            nonlocal since, before
            time.sleep(0.5)
            now = self.cells()
            if now != before:
                since, before = time.monotonic(), now
            return now if time.monotonic() - since >= self.pace and any(now) and test(now) else None
        return self.until(what, look)

    def open_in_sheets(self, says: str) -> None:
        self.keys("shift+f10", "down", "ret")
        self.says(says)

    def disk(self, *second: tuple) -> list[tuple[int, bytes, bytes]]:
        """Revision, name and bytes of each version of the first document, newest first.
        Of the other documents there is only the one with the versions `second`."""
        image = private_path(self.directory / "volume.img", regular=True).read_bytes()
        volume, found = files.entries(image)

        def versions(entry) -> list[tuple[int, bytes, bytes]]:
            return [(e["revision"], e["name"], bytes(v.content(volume, e)))
                    for e in (entry["current"], *entry["history"]) if e["revision"]]
        others = [versions(entry) for entry in found[1:v.PER_DOMAIN] if entry["present"]]
        files.expect("other documents", others, [list(second)] if second else [])
        return versions(found[0])

    def saved(self, *texts: bytes, second: tuple = (), newest: int = 0) -> None:
        name = b"cijfers.csv"
        newest = newest or len(texts)
        wanted = [(newest - at, name, text) for at, text in enumerate(texts)]

        def look():
            try:
                return self.disk(*second) == wanted
            except ValueError:  # read while the guest writes
                return False
        self.until(f"revision {newest} on the disk", look)

    def question(self) -> None:
        """Files asks what to do with its unsaved text."""
        self.until("the question of Files",
                   lambda: files.fingerprint(self.frame(), files.STATUS) != files.SAYS["unsaved"])
        self.settle()

    def ends(self, how: bytes) -> bytes:
        """The computer switches off or restarts by itself; returns the disk."""
        while self.process.poll() is None:
            if time.monotonic() >= self.deadline:
                raise ValueError(f"the computer stayed on, without {how.decode()}")
            time.sleep(0.3)
        serial = net.normalise_serial((self.directory / "serial.txt").read_bytes())
        if found := net.FAILURE.search(serial):
            raise ValueError(f"the serial log reports {found.group().decode(errors='replace')}")
        files.expect("the end", [line for line in serial.split(b"\n")
                                 if line in (b"WINDOW:CLEANUP:PASS", b"POWER:S5:WRITE", b"POWER:RESET:WRITE")],
                     [b"WINDOW:CLEANUP:PASS", how])
        self.record_step(how.decode())
        self.__exit__()
        return private_path(self.directory / "volume.img", regular=True).read_bytes()

    def stop(self) -> bytes:
        if found := net.FAILURE.search(self.serial()):
            raise ValueError(f"the serial log reports {found.group().decode(errors='replace')}")
        self.__exit__()
        return private_path(self.directory / "volume.img", regular=True).read_bytes()


def write(d: Desktop) -> None:
    """Type a table in Files and save it."""
    d.up()
    d.keys("ret")
    d.says("unsaved")
    d.keys("a", "comma", "b", "ret", "1", "comma", "2", "f2")
    d.settle()  # the field for the name
    d.keys("ctrl+a", *"cijfers", "dot", *"csv", "ret", "ctrl+s")
    d.says("saved")
    d.saved(FIRST)


def make(d: Desktop) -> bytes:
    """The same, and open it in Sheets; returns its cells."""
    write(d)
    d.open_in_sheets("opened in sheets")  # Sheets comes to the front by itself
    return d.settled("the table in Sheets", lambda _: True)


def works(start, *, reopen: bool = False) -> None:
    with start("make", None) as d:
        opened = make(d)
        d.keys("down", "7", "ret")
        edited = d.settled("the unsaved edit", lambda now: now != opened)
        # The right-hand title buttons move with the edge. Require both the
        # resize and the same unsaved cells before sending Save on the new binding.
        buttons = (316, 126, 450, 168)
        original = files.fingerprint(d.last, buttons)
        d.keys("alt+f8", "right", "ret")
        d.settled("wider with the edit", lambda now: now == edited
                  and files.fingerprint(d.last, buttons) != original)
        d.keys("alt+f8", "left", "ret")
        d.settled("restored with the edit", lambda now: now == edited
                  and files.fingerprint(d.last, buttons) == original)
        d.keys("ctrl+s")
        d.saved(SECOND, FIRST)
        d.keys("up", "up")
        # A saved disk can precede the next frame. The old A2 selection already
        # differs from the original table, but a cold open starts at A1.
        changed = d.settled("the changed table", lambda now: now not in (opened, edited))
        made = image = d.stop()
    with start("again", image) as d:
        d.up()
        d.until("the file in the list", lambda: any(files.lit(d.frame(), FIRST_FILE)))
        # Enter in the empty search opens the first file without walking the toolbar.
        d.keys("ctrl+f", "ret")
        d.says("opened")
        d.open_in_sheets("opened in sheets")
        d.settled("the same cells after a cold start", lambda now: now == changed)
        d.keys("down", "8", "ret")
        unsaved = d.settled("an unsaved cell", lambda now: now != changed)
        d.keys("alt+f4")
        question = d.settled("a question before closing", lambda now: now not in (unsaved, changed))
        d.keys("esc")
        d.settled("the unsaved cell again", lambda now: now == unsaved)
        d.keys("f10")  # shut down: Files comes to the front, and Sheets when it refuses
        d.settled("the same question after a refused shutdown", lambda now: now == question)
        d.keys("esc")
        d.settled("the unsaved cell after it", lambda now: now == unsaved)
        d.keys("ctrl+s")
        d.saved(THIRD, SECOND, FIRST)
        d.keys("alt+f4")
        d.settled("Sheets is closed", lambda now: now != unsaved
                  and files.fingerprint(d.last, files.HEADING) == files.DOCUMENTS)
        d.keys("ctrl+f", "ret")
        d.says("opened")
        d.open_in_sheets("sheets closed")
        d.saved(THIRD, SECOND, FIRST)
        if reopen:
            d.open("sheets", 1)  # without a table
            d.window(2)  # back to Files
            d.open_in_sheets("opened in sheets")
            d.settled("the table in the new process", lambda _: True)
            d.keys("down", "9", "ret", "ctrl+s")
            d.saved(FOURTH, THIRD, SECOND, newest=4)
            d.keys("alt+f4")
            d.settle()
            d.keys("alt+f4")
            d.open("files", 2)
            d.until("the file in the new list", lambda: any(files.lit(d.frame(), FIRST_FILE)))
            d.keys("tab", "tab", "tab", "tab", "ret")
            d.says("opened")
            d.keys("5", "ctrl+s")
            d.saved(b"5" + FOURTH, FOURTH, THIRD, newest=5)
            d.stop()
            return
        image = d.stop()
    with start("a second table", image) as d:
        d.up()
        d.keys("ret")
        d.says("unsaved")
        d.keys("c", "comma", "d", "ret", "3", "comma", "4", "f2")
        d.settle()
        d.keys("ctrl+a", *"meer", "dot", *"csv", "ret", "ctrl+s")
        d.says("saved")
        d.saved(THIRD, SECOND, FIRST, second=(OTHER,))
        typed = d.settled("the second table in Files", lambda _: True)
        d.open_in_sheets("opened in sheets")
        other = d.settled("the second table alone", lambda now: now not in (typed, changed))
        image = d.stop()
    with start("both", image) as d:
        d.up()
        d.until("the files in the list", lambda: any(files.lit(d.frame(), FIRST_FILE)))
        d.keys("tab", "tab", "tab", "tab", "ret")
        d.says("opened")
        d.open_in_sheets("opened in sheets")
        opened = d.settled("the first table", lambda _: True)
        d.keys("down", "7", "ret")
        changed = d.settled("an unsaved cell", lambda now: now != opened)
        d.window(2)
        d.keys("tab", "tab", "tab", "tab", "tab", "ret")
        d.says("opened")
        d.open_in_sheets("opened in sheets")
        d.saved(SECOND, THIRD, SECOND, second=(OTHER,), newest=4)
        d.settled("the second table", lambda now: now == other)
        d.stop()
    switches_off(start, made)


QUESTION = (380, 70, 900, 420)  # where the system asks, above the windows
LINE = (380, 2, 900, 58)  # what stays above Files while the person looks there


def guest(d: Desktop) -> None:
    """From the lock past the choice of a profile and its page to the same desktop."""
    for _ in range(3):
        d.keys("ret")
        d.settle()


def asks(start) -> None:
    with start("make", None) as d:
        write(d)
        image = d.stop()
    with start("a second table", image) as d:
        d.up()
        d.keys("ret")
        d.says("unsaved")
        d.keys("c", "comma", "d", "ret", "3", "comma", "4", "f2")
        d.settle()
        d.keys("ctrl+a", *"meer", "dot", *"csv", "ret", "ctrl+s")
        d.says("saved")
        d.saved(FIRST, second=(OTHER,))
        image = d.stop()
    with start("ask", image) as d:
        d.up()
        d.window(3)
        d.settle()

        def part(box) -> str:
            d.settle()
            return files.fingerprint(d.last, box)
        empty = part(QUESTION)

        def closed(what: str) -> None:
            files.expect(what, part(QUESTION), empty)
            d.record_step(what)

        def asked(*keys: str) -> str:
            d.keys(*keys)
            shown = part(QUESTION)
            if shown == empty:
                raise ValueError(f"no question after {keys}")
            d.record_step("a question")
            return shown
        # The key stays down and repeats: it opens the question, and answers nothing.
        d.edge("ret", True)
        d.settle()
        first = part(QUESTION)
        d.edge("ret", False)
        files.expect("the question after a held key", part(QUESTION), first)
        d.keys("esc")
        closed("nothing after Escape")
        files.expect("the same question", asked("ret"), first)
        d.keys("tab", "tab", "ret")
        early = part(QUESTION)
        if early in (first, empty):
            raise ValueError("keys without a pause answered the question")
        d.keys("ret")  # a second later, and the newest table is the second one
        opened = d.settled("the table given", lambda _: True)
        d.keys("down", "7", "ret", "ctrl+s")
        d.settled("the change in it", lambda now: now != opened)
        d.until("its second version on the disk", lambda: second(d) == (2, b"meer.csv", b"c,d\n7,4"))
        before = part(QUESTION)
        empty = before
        # "Later" leaves a message, and that asks again.
        asked("ctrl+o")
        d.keys("shift+tab", "ret")
        closed("nothing after Later")
        d.keys("meta_l+l")
        d.settle()
        guest(d)
        d.until("the desktop with the reminder kept", lambda: part(QUESTION) == empty)
        d.keys("alt+n")
        d.settle()
        asked("ret")
        # A lock ends it, and the desktop comes back without it.
        d.keys("meta_l+l")
        d.settle()
        guest(d)
        d.until("the desktop after the lock", lambda: part(QUESTION) == empty)
        above = part(LINE)  # it also tells that the clipboard is cleared
        # Another table, from the list of Files. Enter stays down into the list, and chooses nothing there.
        shown = asked("ctrl+o")
        d.keys("tab", "tab", "tab")
        d.settle()
        d.edge("ret", True)
        d.settle()
        d.edge("ret", False)
        if part(LINE) == above:
            raise ValueError("no line above Files")
        d.record_step("the list")
        d.keys("esc")
        if part(QUESTION) != shown:
            raise ValueError("Escape in the list did not go back to the question")
        d.record_step("back to the question")
        d.keys("tab", "tab", "tab")
        d.settle()
        d.keys("ret")
        d.settle()
        d.keys("ctrl+f", "ret")  # the first file of the list
        d.settle()
        # The same file once more gives it. Not with Ctrl+F: that reads the rows again and ends a choice.
        d.keys("ret")
        d.until("Sheets in front without the line", lambda: part(LINE) == above)
        opened = d.settled("the other table given", lambda _: True)
        d.keys("down", "7", "ret", "ctrl+s")
        d.settled("the change in the other table", lambda now: now != opened)
        d.saved(SECOND, FIRST, second=((2, b"meer.csv", b"c,d\n7,4"), OTHER))
        # Three questions without a document: the fourth does not come.
        empty = part(QUESTION)
        for _ in range(3):
            asked("ctrl+o")
            d.keys("esc")
            closed("nothing")
        d.keys("ctrl+o")
        closed("no fourth question")
        d.stop()


def asks_during_faults(start) -> None:
    """The display or the storage service stops while the question is open: it ends and gives nothing."""
    for case, mark in (("ask-display", b"WINDOW:RECOVERIES:00000000000000000001"), ("ask-storage", NEW_SERVICE)):
        with start(case, None) as d:
            write(d)
            d.window(3)
            d.settle()
            empty = files.fingerprint(d.last, QUESTION)
            d.keys("ret")
            d.settle()
            if files.fingerprint(d.last, QUESTION) == empty or mark in d.serial():
                raise ValueError("no question before the service stops")
            d.until("a new service", lambda: mark in d.serial())
            if case == "ask-display":
                d.window(3)  # a new display starts with Files in front
            d.until("no question after it", lambda: files.fingerprint(d.frame(), QUESTION) == empty)
            d.settle()
            d.keys("ret")  # an old "give this one" would open the table; this asks again
            d.settle()
            if files.fingerprint(d.last, QUESTION) == empty:
                raise ValueError("no new question after the service started again")
            d.keys("esc")
            d.until("the window of Sheets, still empty", lambda: files.fingerprint(d.frame(), QUESTION) == empty)
            d.saved(FIRST)
            d.stop()


def forges(start) -> None:
    """Sheets asks and sends every answer itself on each turn. Only a press in it brings the question,
    and only the person answers that."""
    with start("forged", None) as d:
        write(d)

        def part() -> str:
            d.settle()
            return files.fingerprint(d.last, QUESTION)

        def nothing(what: str, seconds: int = 6) -> None:
            until = time.monotonic() + seconds  # longer than a press counts
            while time.monotonic() < until:
                files.expect(what, files.fingerprint(d.frame(), QUESTION), empty)
            d.record_step(what)
        empty = part()
        d.keys("down", "up")
        nothing("no question for an app behind Files")
        d.window(3)
        d.settle()
        empty = part()
        nothing("no question without a press in it")
        d.keys("meta_l+l")
        d.settle()
        locked = files.fingerprint(d.last, QUESTION)
        d.keys("down", "up")
        d.settle()
        files.expect("the lock", files.fingerprint(d.last, QUESTION), locked)
        guest(d)
        d.until("the desktop after the lock", lambda: files.fingerprint(d.frame(), QUESTION) == empty)
        nothing("no question after a lock")
        for _ in range(3):
            d.keys("down")  # the sign that this app asks: a key that asks for nothing brings the question
            shown = part()
            if shown == empty:
                raise ValueError("this app does not ask by itself")
            until = time.monotonic() + 6
            while time.monotonic() < until:
                files.expect("the question during its answers", files.fingerprint(d.frame(), QUESTION), shown)
            d.record_step("the question stays")
            d.keys("esc")
            files.expect("nothing given", part(), empty)
        d.keys("down")
        nothing("no question in the pause")
        d.keys("alt+f4")
        d.settle()
        d.open("sheets", 1)
        d.keys("down")
        d.settle()
        empty = files.fingerprint(d.last, QUESTION)
        d.keys("down")
        nothing("no question from its next process in the pause")
        d.saved(FIRST)
        d.stop()


def second(d: Desktop):
    """Revision, name and bytes of the second document, or nothing while the guest writes."""
    image = private_path(d.directory / "volume.img", regular=True).read_bytes()
    try:
        volume, found = files.entries(image)
        entry = found[1]["current"]
        return entry["revision"], entry["name"], bytes(v.content(volume, entry))
    except ValueError:
        return None


NEW_SERVICE = b"SERVICE:RESTART_EPOCH:%020d" % 2


def next_service(d: Desktop) -> None:
    if NEW_SERVICE in d.serial():
        raise ValueError("the storage service failed before the expected change")
    d.until("a new storage service", lambda: NEW_SERVICE in d.serial())


def files_recovery(start, case: str) -> None:
    with start(case, None) as d:
        if case in ("closed", "reopened"):
            d.up()
            d.keys("alt+f4")
            d.until("Files leaves the screen", lambda: files.fingerprint(d.frame(), files.HEADING) != files.DOCUMENTS)
            if case == "closed":
                next_service(d)
            d.open("files", 1)
        write(d)
        d.keys("3")
        d.says("unsaved")
        if case != "closed":
            next_service(d)
        d.saved(FIRST)
        d.keys("ctrl+s")
        d.says("saved")
        d.saved(FIRST + b"3", FIRST)
        d.stop()


def faults(start) -> None:
    with start("fault", None) as d:
        opened = make(d)
        d.keys("down", "7", "ret")
        changed = d.settled("an unsaved cell", lambda now: now != opened)
        if b"WINDOW:RECOVERIES:00000000000000000001" in d.serial():
            raise ValueError("the display failed before the cell was changed")
        d.until("a new display", lambda: b"WINDOW:RECOVERIES:00000000000000000001" in d.serial())
        d.window(3)  # a new display starts with Files in front
        d.settled("the same cells on it", lambda now: now == changed)
        d.saved(FIRST)
        d.keys("ctrl+s")
        d.saved(SECOND, FIRST)
        d.stop()
    files_recovery(start, "storage-files")
    with start("storage-sheets", None) as d:
        opened = make(d)
        d.keys("down", "7", "ret")
        changed = d.settled("an unsaved cell", lambda now: now != opened)
        next_service(d)
        d.settled("the same cells after it", lambda now: now == changed)
        # Files gives the right again by itself, and Sheets is still in front.
        time.sleep(2)
        d.keys("ctrl+s")
        d.saved(SECOND, FIRST)
        d.stop()
    with start("storage-save", None) as d:
        write(d)
        d.keys("3")
        d.says("unsaved")
        d.until("the time of the failure", lambda: b"RES:5000:" in d.serial())
        if NEW_SERVICE in d.serial():
            raise ValueError("the storage service failed before the save")
        d.keys("ctrl+s")  # its first write to the disk ends the service
        d.until("a new storage service", lambda: NEW_SERVICE in d.serial())
        draft = FIRST + b"3"
        old, whole = [(1, b"cijfers.csv", FIRST)], [(2, b"cijfers.csv", draft), (1, b"cijfers.csv", FIRST)]

        def look():
            shown = files.fingerprint(d.frame(), files.STATUS)
            return next((says for says in ("unsaved", "opened", "saved") if shown == files.SAYS[says]), None)
        time.sleep(2)
        says = d.until("an answer about the save", look)
        found = d.disk()  # refuses a table or a text that is not whole
        files.expect("the disk, when Files says " + says, found, old if says == "unsaved" else whole)
        d.record_step("Files says " + says)
        if says == "unsaved":
            d.keys("ctrl+s")
        d.saved(draft, FIRST)
        d.stop()


def documents(image: bytes) -> list[bytes]:
    volume, found = files.entries(image)
    return [bytes(v.content(volume, entry["current"])) for entry in found[:v.PER_DOMAIN] if entry["present"]]


def switches_off(start, table: bytes) -> None:
    """One request to switch off or restart is enough, whoever asks a question first."""
    with start("off-sheets", table) as d:
        d.up()
        d.until("the file in the list", lambda: any(files.lit(d.frame(), FIRST_FILE)))
        d.keys("ctrl+f", "ret")
        d.says("opened")
        d.open_in_sheets("opened in sheets")
        opened = d.settled("the table", lambda _: True)
        d.keys("down", "9", "ret")
        unsaved = d.settled("an unsaved cell", lambda now: now != opened)
        d.keys("f10")
        d.settled("the question of Sheets", lambda now: now not in (opened, unsaved))
        d.keys("shift+tab", "ret")
        files.expect("the table", documents(d.ends(b"POWER:S5:WRITE")), [FOURTH])
    with start("off-files", None) as d:
        d.up()
        d.new("abc")
        d.settle()
        bar = files.lit(d.last, BAR)
        d.keys("f10")
        d.question()
        d.keys("esc")
        d.says("unsaved")
        d.settle()
        files.expect("the same apps in the taskbar after Cancel", files.lit(d.last, BAR) == bar, True)
        d.keys("f10")
        d.question()
        d.keys("tab", "tab", "ret")
        image = d.ends(b"POWER:S5:WRITE")
        files.expect("the saved text", documents(image), [b"abc"])
    with start("restart-files", image) as d:
        d.up()
        d.new("def")
        d.keys("compose", "tab", "tab", "tab", "tab", "ret")
        d.question()
        d.keys("tab", "ret")
        files.expect("the disk without the discarded text", documents(d.ends(b"POWER:RESET:WRITE")), [b"abc"])


CASES = {FEATURE: works, FAULT: faults}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--timeout", type=int, default=120, help="seconds per start")
    parser.add_argument("--reopen", action="store_true",
                        help="Check saves after restarting apps, or Files across storage replacement on the recovery image.")
    parser.add_argument("--ask", action="store_true", help="Sheets asks the person for a table (each of the three images has its own trial).")
    args = parser.parse_args()
    manifest = json.loads(private_path(BUILD / "manifest.json", regular=True).read_text())
    feature = manifest.get("kernel_feature")
    forged = '"asking_fixture": true' in json.dumps(manifest)
    if args.ask and args.reopen or forged and not args.ask:
        parser.error("--ask and --reopen are two trials, and the image of BARYON_OS_TEST_ASKING only has --ask")
    if feature not in CASES or manifest.get("source_sha256") != source_hash():
        raise SystemExit(f"Build {', '.join(CASES)} from this source first")
    net.check_esp(BUILD / "esp", manifest)
    env = environment()
    qemu = Path(shutil.which("qemu-system-x86_64", path=env["PATH"]) or "missing")
    variant = "-reopen" if args.reopen else "-ask" if args.ask else ""
    path = BUILD / f"window-sheets-{feature}{variant}-report.json"
    path.unlink(missing_ok=True)  # a failed run must not leave an older pass behind
    root = private_path(BUILD / "run" / ("window-sheets-" + uuid.uuid4().hex))
    root.mkdir(parents=True)
    blank = root / "blank.img"
    v.create_image(blank, "empty", v.VOLUME_SECTORS_V5)
    report = dict(schema_version=1, passed=False, feature=feature, source_sha256=manifest["source_sha256"],
                  qemu_sha256=sha256(qemu), scope=__doc__.split("\n\n", 1)[1], starts={}, remaining_s={}, error=None)
    started = time.monotonic()
    running = None

    def start(name: str, image: bytes | None) -> Desktop:
        nonlocal running
        running = Desktop(root / name, image if image is not None else blank.read_bytes(), args, qemu, env,
                          ("-fw_cfg", "name=opt/baryonos/fault,string=" + FAULTS[name])
                          if name in FAULTS else ())
        report["starts"][name] = running.steps
        report["remaining_s"][name] = running.remaining_s
        return running

    try:
        if args.reopen and feature == FAULT:
            report["scope"] = "Replace storage while Files is closed and while its new process edits a table."
            for case in ("closed", "reopened"):
                files_recovery(start, case)
        elif args.reopen:
            report["scope"] = "Cold reopen, then save from new Sheets and Files processes."
            works(start, reopen=True)
        elif args.ask:
            (forges if forged else asks_during_faults if feature == FAULT else asks)(start)
        else:
            CASES[feature](start)
        report["passed"] = True
    except (OSError, RuntimeError, ValueError) as error:
        report["error"] = f"{error}"
        files.failure_evidence(report, running, root)
        report["run_directory"] = str(root.relative_to(BUILD))
    report["duration_s"] = round(time.monotonic() - started, 1)
    publish_json(path, report)
    print(json.dumps({k: v for k, v in report.items() if k != "scope"}, indent=1))
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
