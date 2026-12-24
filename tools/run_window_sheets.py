#!/usr/bin/env python3
"""A table goes from Files to Sheets in the product image (kernel feature native-window-session-net).

Everything is done with the keyboard. One disk goes through four starts:

* a table is typed in Files, gets a name that ends in .csv and is opened in Sheets from the menu.
  A cell is changed there and saved: the disk holds the new table and still has the older version;
* after a cold start the same table is opened again and Sheets shows the same cells. With a changed
  cell the window does not close before the person answers, and a shutdown is refused without ending
  Files; after a save the window closes. Files then says
  that Sheets is closed, gives no right to it and keeps its list;
* a second table is made in Files. With a changed cell of the first one in Sheets, Files opens the second:
  the first is saved without a key in Sheets, and then the second is on the screen.

With kernel feature test-window-session-net-recovery the input source faults while a changed cell is
not saved. The new display shows the same cells, and they are saved from there.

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
# Process 5, the input source, faults once at tick 5000 (50 s).
FAULTS = ("-fw_cfg", "name=opt/baryonos/fault,string=5 1 5000 1")
TOP_ROW = (54, 215, 500, 245)  # Files, the first line below its heading.
LOADING = "52ea6d567aea382e"  # Loading your files...
CELLS = (104, 218, 424, 430)  # the cells of Sheets, without its title
FIRST_FILE = (70, 244, 96, 266)  # the symbol of the first file; empty while Files loads its list
SAYS = {
    "opened in sheets": "4b1ce860bfcecd6f",  # Opened in Spreadsheets.
    "sheets closed": "6aaf95acd20c4249",  # Spreadsheets is closed. Restart to use it.
}
files.SAYS.update(SAYS)
FIRST, SECOND, THIRD = b"a,b\n1,2", b"a,b\n7,2", b"a,b\n8,2"


class Desktop(files.Desktop):
    def up(self) -> None:
        self.until("desktop", lambda: b"WINDOW:SETTINGS:SHOWN:" in self.serial())
        self.until("files", lambda: files.fingerprint(self.frame(), files.HEADING) == files.DOCUMENTS)

        def listed():
            # The first screen comes before the list, and Tab goes to a row only when there is one.
            frame = self.frame()
            top = files.fingerprint(frame, TOP_ROW)
            return top != LOADING and any(files.lit(frame, TOP_ROW)) and any(files.lit(frame, files.STATUS))
        self.until("the list of files", listed)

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

    def cells(self) -> bytes:
        return files.lit(self.frame(), CELLS)

    def settled(self, what: str, test) -> bytes:
        """The cells once two screens in a row are the same and `test` accepts them."""
        def look():
            before = self.cells()
            time.sleep(0.5)
            now = self.cells()
            return now if now == before and any(now) and test(now) else None
        return self.until(what, look)

    def open_in_sheets(self, says: str) -> None:
        self.keys("shift+f10", "down", "ret")
        self.says(says)

    def disk(self, count: int = 1) -> list[tuple[int, bytes, bytes]]:
        """Revision, name and bytes of each version of the first document, newest first."""
        image = private_path(self.directory / "volume.img", regular=True).read_bytes()
        volume, found = files.entries(image)
        others = [entry for entry in found[count:v.PER_DOMAIN] if entry["present"]]
        files.expect("other documents", others, [])
        versions = [found[0]["current"], *found[0]["history"]]
        return [(e["revision"], e["name"], bytes(v.content(volume, e))) for e in versions if e["revision"]]

    def saved(self, *texts: bytes, count: int = 1, newest: int = 0) -> None:
        name = b"cijfers.csv"
        newest = newest or len(texts)
        wanted = [(newest - at, name, text) for at, text in enumerate(texts)]

        def look():
            try:
                return self.disk(count) == wanted
            except ValueError:  # read while the guest writes
                return False
        self.until(f"revision {newest} on the disk", look)

    def stop(self) -> bytes:
        if found := net.FAILURE.search(self.serial()):
            raise ValueError(f"the serial log reports {found.group().decode(errors='replace')}")
        self.__exit__()
        return private_path(self.directory / "volume.img", regular=True).read_bytes()


def make(d: Desktop) -> bytes:
    """Type a table in Files and open it in Sheets; returns its cells."""
    d.up()
    d.keys("ret")
    d.says("unsaved")
    d.keys("a", "comma", "b", "ret", "1", "comma", "2", "f2")
    time.sleep(1)
    d.keys("ctrl+a", *"cijfers", "dot", *"csv", "ret", "ctrl+s")
    d.says("saved")
    d.saved(FIRST)
    d.open_in_sheets("opened in sheets")  # Sheets comes to the front by itself
    return d.settled("the table in Sheets", lambda _: True)


def works(start) -> None:
    with start("make", None) as d:
        opened = make(d)
        d.keys("down", "7", "ret", "ctrl+s")
        d.saved(SECOND, FIRST)
        d.keys("up", "up")
        changed = d.settled("the changed table", lambda now: now != opened)
        image = d.stop()
    with start("again", image) as d:
        d.up()
        d.until("the file in the list", lambda: any(files.lit(d.frame(), FIRST_FILE)))
        d.keys("tab", "tab", "tab", "tab", "ret")
        d.says("opened")
        d.open_in_sheets("opened in sheets")
        d.settled("the same cells after a cold start", lambda now: now == changed)
        d.keys("down", "8", "ret")
        unsaved = d.settled("an unsaved cell", lambda now: now != changed)
        d.keys("alt+f4")
        d.settled("a question before closing", lambda now: now != unsaved)
        d.keys("esc")
        d.settled("the unsaved cell again", lambda now: now == unsaved)
        d.keys("f10")  # shut down: Files comes to the front, and Sheets when it refuses
        time.sleep(3)
        d.settled("the same question after a refused shutdown", lambda now: now not in (unsaved, changed))
        d.keys("esc")
        d.settled("the unsaved cell after it", lambda now: now == unsaved)
        d.keys("ctrl+s")
        d.saved(THIRD, SECOND, FIRST)
        d.keys("alt+f4")
        d.settled("Sheets is closed", lambda now: now != unsaved)
        d.keys("tab", "tab", "tab", "tab", "ret")
        d.says("opened")
        d.open_in_sheets("sheets closed")
        d.saved(THIRD, SECOND, FIRST)
        image = d.stop()
    with start("a second table", image) as d:
        d.up()
        d.keys("ret")
        d.says("unsaved")
        d.keys("c", "comma", "d", "ret", "3", "comma", "4", "f2")
        time.sleep(1)
        d.keys("ctrl+a", *"meer", "dot", *"csv", "ret", "ctrl+s")
        d.says("saved")
        d.saved(THIRD, SECOND, FIRST, count=2)
        image = d.stop()
    with start("both", image) as d:
        d.up()
        d.keys("tab", "tab", "tab", "tab", "ret")
        d.says("opened")
        d.open_in_sheets("opened in sheets")
        d.window(3)
        opened = d.settled("the first table", lambda _: True)
        d.keys("down", "7", "ret")
        changed = d.settled("an unsaved cell", lambda now: now != opened)
        d.window(1)
        d.keys("down", "ret")
        d.says("opened")
        d.open_in_sheets("opened in sheets")
        d.saved(SECOND, THIRD, SECOND, count=2, newest=4)
        d.window(1)
        d.settled("the second table", lambda now: now not in (opened, changed))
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


CASES = {FEATURE: works, FAULT: faults}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--timeout", type=int, default=120, help="seconds per start")
    args = parser.parse_args()
    manifest = json.loads(private_path(BUILD / "manifest.json", regular=True).read_text())
    feature = manifest.get("kernel_feature")
    if feature not in CASES or manifest.get("source_sha256") != source_hash():
        raise SystemExit(f"Build {', '.join(CASES)} from this source first")
    net.check_esp(BUILD / "esp", manifest)
    env = environment()
    qemu = Path(shutil.which("qemu-system-x86_64", path=env["PATH"]) or "missing")
    path = BUILD / f"window-sheets-{feature}-report.json"
    path.unlink(missing_ok=True)  # a failed run must not leave an older pass behind
    root = private_path(BUILD / "run" / ("window-sheets-" + uuid.uuid4().hex))
    root.mkdir(parents=True)
    blank = root / "blank.img"
    v.create_image(blank, "empty", v.VOLUME_SECTORS_V5)
    report = dict(schema_version=1, passed=False, feature=feature, source_sha256=manifest["source_sha256"],
                  qemu_sha256=sha256(qemu), scope=__doc__.split("\n\n", 1)[1], starts={}, error=None)
    started = time.monotonic()
    running = None

    def start(name: str, image: bytes | None) -> Desktop:
        nonlocal running
        running = Desktop(root / name, image if image is not None else blank.read_bytes(), args, qemu, env,
                          FAULTS if feature == FAULT else ())
        report["starts"][name] = running.steps
        return running

    try:
        CASES[feature](start)
        report["passed"] = True
    except (OSError, RuntimeError, ValueError) as error:
        report["error"] = f"{error}"
        if running and getattr(running, "last", None):
            report["status_line"] = files.fingerprint(running.last, files.STATUS)
        report["run_directory"] = str(root.relative_to(BUILD))
    report["duration_s"] = round(time.monotonic() - started, 1)
    publish_json(path, report)
    print(json.dumps({k: v for k, v in report.items() if k != "scope"}, indent=1))
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
