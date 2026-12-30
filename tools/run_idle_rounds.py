#!/usr/bin/env python3
"""Look for slow leaks: the idle desktop must need as much after every round of work as before it.

One start of the product image does the same work again and again: a document is opened, changed,
saved and closed, the calculator adds up, every window comes to the front, search, the menu and the
session page open and close, and the theme changes three times, back to where it was. When the screen
stands still, the lines that the kernel prints every ten seconds are compared with those of the
round before:

- the same processes, none ended or replaced;
- the same number of handles in each of them;
- no more memory in use.

One page or one handle more is enough to fail, and so is a round without its save or its three themes.
These lines do not show a leak inside the memory that a process already has, or in the fixed tables of
the kernel when no handle belongs to it. This is one start in an emulator without faults; it is no
endurance series (#1629) and no measurement of speed.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import re
import shutil
import time
import uuid

from build import environment, source_hash
from common import BUILD, sha256
from run_fpu import private_path, publish_json
import run_materiaal_cold as cold
import run_materiaal_preview as preview
from run_window_files_projects import Desktop
import run_window_session_net as net
import volume_disk as v

FEATURE = "native-window-session-net"
# Ticks : free pages : pages in use : slot : process : processor ticks : handles.
LINE = re.compile(rb"^RES:(\d+):(\d+):(\d+):(\d+):(\d+):(\d+):(\d+)\r?\n", re.M)


def samples(serial: bytes) -> list[dict]:
    """The kernel's complete samples, oldest first. The last one can still be growing."""
    found: dict[int, dict] = {}
    for ticks, _, used, _, process, busy, handles in (map(int, line) for line in LINE.findall(serial)):
        sample = found.setdefault(ticks, dict(ticks=ticks, used=used, handles={}, busy={}))
        if process in sample["handles"] or sample["used"] != used:
            raise ValueError(f"two samples with one time: {ticks}")
        sample["handles"][process], sample["busy"][process] = handles, busy
    ordered = list(found.values())
    if [sample["ticks"] for sample in ordered] != sorted(found):
        raise ValueError("the samples are not in order")
    return ordered[:-1]


def compare(first: dict, now: dict) -> list[str]:
    """What the idle desktop needs more, or has lost, since `first`, the round before."""
    wrong = []
    if first["handles"].keys() != now["handles"].keys():
        wrong.append(f"other processes: {sorted(first['handles'].keys() ^ now['handles'].keys())}")
    wrong += [f"process {process} has {now['handles'][process]} handles, not {count}"
              for process, count in first["handles"].items()
              if process in now["handles"] and now["handles"][process] != count]
    if now["used"] > first["used"]:
        wrong.append(f"{now['used'] - first['used']} more pages in use")
    return wrong


def worked(serial: bytes) -> tuple[int, list[bytes]]:
    """How many saves the storage confirmed, and every setting that the desktop has shown."""
    return (len(re.findall(rb"^SAVE:ACK:COUNT:\d+\r?\n", serial, re.M)),
            re.findall(rb"^WINDOW:SETTINGS:SHOWN:(\d+)\r?\n", serial, re.M))


def missing(before: tuple[int, list[bytes]], now: tuple[int, list[bytes]]) -> list[str]:
    """The work of one round that the screen may have refused."""
    saves, shown = now[0] - before[0], now[1][len(before[1]):]
    wrong = [f"{saves} saves, not 1"] if saves != 1 else []
    if len(shown) != 3 or len(set(shown)) != 3:
        wrong.append(f"{len(shown)} themes of which {len(set(shown))} different, not 3")
    return wrong


def changed(one: bytes, other: bytes) -> int:
    """How many pixels are not the same."""
    (_, _, before), (_, _, after) = preview.ppm(one), preview.ppm(other)
    return sum(a != b for a, b in zip(zip(*[iter(before)] * 3), zip(*[iter(after)] * 3)))


# A key that shows in the app. Photos without a picture has none, and Spreadsheets does not sleep. An app that
# sleeps through its wake message answers half a second later on average; with KVM the median was 150 ms.
APPS = (("the calculator", "7"), ("Photos", None), ("Spreadsheets", None), ("Diagnostics", "tab"))
ANSWER_MS = 400
# From the desktop to the choice of theme, which is the first control of Accessibility.
THEME = (*net.run_settings.MOTION_KEYS[:-2], "ret", "esc")
# Escape would end Photos, so only the calculator and the pages of the desktop get it.
BEGIN = (("a new document", ("ret",)), ("its text", tuple("notes")), ("it is saved", ("ctrl+s",)),
         ("it is closed", ("esc",)))
# Each step shows on the screen, and a round ends on the desktop that it began with.
WORK = (
    ("the document opens", ("tab", "tab", "tab", "tab", "ret")), ("a letter more", ("end", "a")),
    ("it is saved", ("ctrl+s",)), ("it is closed", ("esc",)),
    ("the calculator", ("alt+tab",)), ("a sum", ("7", "8", "ret")), ("the sum is cleared", ("esc",)),
    ("Photos", ("alt+tab",)), ("Spreadsheets", ("alt+tab",)), ("Diagnostics", ("alt+tab",)), ("Files", ("alt+tab",)),
    ("search opens", ("f3",)), ("search finds", tuple("files")), ("search closes", ("esc",)),
    ("the menu opens", ("meta_l+a",)), ("the menu closes", ("esc",)),
    ("the session page opens", ("compose",)), ("the session page closes", ("esc",)),
    *((f"theme {number}", THEME) for number in (1, 2, 3)),
)


class Worked(Desktop):
    def serial(self) -> bytes:
        serial = super().serial()
        if failure := net.FAILURE.search(serial):
            raise ValueError(f"the serial log reports a failure: {failure[0].decode(errors='replace').strip()}")
        return serial

    def does(self, what: str, codes: tuple[str, ...]) -> None:
        """Send keys and wait until the screen shows something else and stands still."""
        before = self.last
        self.keys(*codes)

        def look():
            self.last = self.frame()
            return changed(before, self.last) >= 300  # more than the clock
        self.until(what, look)
        self.settle()

    def answers(self, key: str) -> list[int]:
        """Milliseconds from a key to a changed picture, for nine presses in the window in front. An app that
        sleeps through a lost wake message answers only when its own second is over."""
        spent = []
        for turn in range(9):
            time.sleep(0.3 + turn * 0.07)  # not in step with that second
            before, begin = self.frame(), time.monotonic()
            self.control.command("send-key", {"keys": [{"type": "qcode", "data": key}], "hold-time": 20})
            while changed(before, self.frame()) < 40:
                self.serial()
                if time.monotonic() - begin > 10:
                    raise ValueError(f"{key} changes nothing on the screen")
            spent.append(round(1000 * (time.monotonic() - begin)))
        self.settle()
        return spent

    def idle(self) -> dict:
        """A sample that began at least one whole sample after the screen stood still."""
        self.settle()
        seen = len(samples(self.serial()))
        return self.until("a sample", lambda: samples(self.serial())[seen + 1:])[0]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--rounds", type=int, default=10)
    parser.add_argument("--timeout", type=int, help="seconds; the default grows with the rounds")
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("at least one round")
    args.timeout = args.timeout or 600 * (args.rounds + 1)  # a round took 5.5 minutes on four slow cores
    manifest = json.loads(private_path(BUILD / "manifest.json", regular=True).read_text())
    if manifest.get("kernel_feature") != FEATURE or manifest.get("source_sha256") != source_hash():
        raise SystemExit(f"Build {FEATURE} from this source first")
    net.check_esp(BUILD / "esp", manifest)
    env = environment()
    qemu = Path(shutil.which("qemu-system-x86_64", path=env["PATH"]) or "missing")
    path = BUILD / "idle-rounds-report.json"
    path.unlink(missing_ok=True)  # a failed run must not leave an older pass behind
    root = private_path(BUILD / "run" / ("idle-rounds-" + uuid.uuid4().hex))
    root.mkdir(parents=True)
    v.create_image(root / "blank.img", "empty", v.VOLUME_SECTORS_V5)
    report = dict(schema_version=1, passed=False, feature=FEATURE, source_sha256=manifest["source_sha256"],
                  qemu_sha256=sha256(qemu), scope=__doc__.split("\n\n", 1)[1], rounds=[], answers_ms={}, error=None)
    try:
        with Worked(root / "desktop", (root / "blank.img").read_bytes(), args, qemu, env) as desktop:
            desktop.until("desktop", lambda: cold.product_ready(desktop.serial(), viewer=True))
            desktop.settle()
            for what, codes in BEGIN:
                desktop.does(what, codes)
            last = report["before"] = desktop.idle()
            for number in range(1, args.rounds + 1):
                before = worked(desktop.serial())
                for what, codes in WORK:
                    desktop.does(f"round {number}: {what}", codes)
                now = desktop.idle()
                wrong = compare(last, now) + missing(before, worked(desktop.serial()))
                report["rounds"].append(dict(round=number, wrong=wrong, **now))
                if wrong:
                    raise ValueError(f"after round {number}: {'; '.join(wrong)}")
                last = now
            # Files is in front, and Alt+Tab brings the others there in this order.
            for name, key in APPS:
                desktop.does(name, ("alt+tab",))
                if key is None:
                    continue
                spent = report["answers_ms"][name] = desktop.answers(key)
                # Without acceleration one frame alone can take that long.
                if env.get("NOS_QEMU_ACCEL") == "kvm" and sorted(spent)[len(spent) // 2] > ANSWER_MS:
                    raise ValueError(f"{name} answers late: {spent} ms")
        report["passed"] = True
        for screen in root.glob("desktop/screen-*.ppm"):  # 600 MB in ten rounds; only a failure needs them
            screen.unlink()
    except (OSError, RuntimeError, ValueError) as error:
        report["error"] = f"{error}"
    publish_json(path, report)
    shown = {key: report[key] for key in ("passed", "error", "answers_ms")}
    print(json.dumps(shown | dict(rounds=len(report["rounds"])), indent=1))
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    # Measurement branch only: this run replaces the rounds and is never merged.
    import subprocess, sys
    args = sys.argv[1:]
    roms = [args[i + k] for i, a in enumerate(args) if a in ("--bios-rom", "--vga-rom") for k in (0, 1)]
    raise SystemExit(subprocess.call([sys.executable, "-B", str(Path(__file__).with_name("idle_measure.py")), *roms]))
