#!/usr/bin/env python3
"""A person closes an app and opens it again (#1758), in the product image and with the keyboard.

With kernel feature native-window-session-net, for Calculator, Photos, Diagnostics, Sheets and Files in turn:

* the window closes, search opens the app again, and it shows what it showed before;
* the new Calculator takes keys, and the other apps keep their process;
* after two rounds the machine has as many processes and handles, and no more pages in use.

With kernel feature test-window-session-net-recovery the input source faults after Calculator was opened
again and closed. The new display opens it, and it can close and open once more. Then Calculator faults;
its stopped window comes to the front and opens it again with Enter, and the new Calculator takes keys.

With --keep-open, Calculator stays open across display replacement and takes new input without a restart.

A locked session, pointer input and other languages and sizes are outside this gate."""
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
import run_idle_rounds as rounds
import run_materiaal_preview as preview
import run_materiaal_cold as cold
import run_window_session_net as net
from run_window_sheets import FAULT
import volume_disk as v

FEATURE = "native-window-session-net"
START = re.compile(rb"^WINDOW:APP_START_PID:(\d+)\r?\n", re.M)
REPLACED = b"WINDOW:RECOVERIES:00000000000000000001"
APPS = ("calculator", "photos", "diagnostics", "sheets", "files")
CLOCK = 300  # pixels that the clock may change
# Process 5, the input source, faults at 50 s; process 7, Calculator, at 150 s, after the rest of the case.
FAULTS = ("-fw_cfg", "name=opt/baryonos/fault,string=5 1 5000 1;7 1 15000 1")
STRUCK = b"RECOVERY:T0:"


def changed(one: bytes, other: bytes) -> int:
    """Pixels that a person can see change; shadows in another order round one level apart."""
    before, after = (preview.ppm(screen)[2] for screen in (one, other))
    far = [abs(a - b) > 8 for a, b in zip(before, after)]
    return sum(map(any, zip(*[iter(far)] * 3)))


class Desktop(rounds.Worked):
    def ready(self, serving: int = 1) -> None:
        self.until("desktop", lambda: cold.product_ready(self.serial(), viewer=True))
        self.settle()

    def starts(self) -> int:
        return len(START.findall(self.serial()))

    def choose(self, name: str) -> None:
        """Search finds the app by its name; Enter shows it or starts it."""
        self.keys("f3")
        self.settle()
        self.keys(*name)
        self.settle()
        self.keys("ret")

    def work(self, name: str) -> bytes:
        """The screen with this app in front, and a number in Calculator."""
        self.settle()
        if name == "calculator":
            self.keys("esc", "7", "8")
            self.settle()
        return self.last

    def again(self, name: str) -> None:
        """Close the app in front and open it again."""
        shown, before = self.work(name), self.starts()
        self.does(f"{name} closes", ("alt+f4",))
        self.choose(name)
        self.until(f"{name} starts", lambda: self.starts() == before + 1)
        self.settle()
        fresh = self.last
        if (other := changed(shown, self.work(name))) >= CLOCK:
            (self.directory / "before.ppm").write_bytes(shown)
            (self.directory / "after.ppm").write_bytes(self.last)
            raise ValueError(f"{name} shows something else after its new start: {other} pixels")
        if name == "calculator" and changed(fresh, self.last) < CLOCK:
            raise ValueError("the new Calculator takes no keys")


def works(d: Desktop, report: dict) -> None:
    d.ready()
    before = d.idle()
    for _ in range(2):
        for name in APPS:
            d.choose(name)
            d.again(name)
    now = d.idle()
    report["before"], report["after"] = before, now
    if sorted(before["handles"].values()) != sorted(now["handles"].values()) or now["used"] > before["used"]:
        raise ValueError("the machine needs more after the apps were opened again")
    if len(before["handles"].keys() - now["handles"].keys()) != len(APPS):
        raise ValueError("another process ended as well")


def faults(d: Desktop, report: dict) -> None:
    d.ready()
    d.choose("calculator")
    d.again("calculator")
    if not report["keep_open"]:
        d.does("calculator closes", ("alt+f4",))
    if REPLACED in d.serial():
        raise ValueError("the display failed before the app was ready")
    d.until("a new display", lambda: REPLACED in d.serial())
    d.choose("calculator")
    if report["keep_open"]:
        d.settle()
        d.keys("esc")
        d.settle()
        fresh = d.last
        d.keys(*"1234567890")  # two digits alone change fewer pixels than CLOCK
        d.settle()
        if d.starts() != 1 or changed(fresh, d.last) < CLOCK:
            raise ValueError("Calculator restarted or took no keys after display replacement")
        d.steps.append("calculator took keys without restarting")
    else:
        d.until("calculator starts", lambda: d.starts() == 2)
        d.settle()
    d.choose("files")
    d.settle()
    d.keys("tab")  # ends its line about the lost input
    d.choose("calculator")
    d.again("calculator")
    d.settle()
    if d.serial().count(STRUCK) != 1:
        raise ValueError("Calculator failed before the rest of the case was done")
    running = d.last
    d.until("calculator stops", lambda: d.serial().count(STRUCK) == 2)
    d.settle()
    if changed(running, d.last) < CLOCK:
        raise ValueError("nothing on the screen says that Calculator stopped")
    before = d.starts()
    d.does("calculator in front", ("alt+tab",))  # the focus went to another app
    (d.directory / "stopped.ppm").write_bytes(d.last)
    if d.starts() != before:
        raise ValueError("a stopped app started before the person asked for it")
    d.keys("ret")
    d.until("calculator starts", lambda: d.starts() == before + 1)
    d.settle()
    fresh = d.last
    if changed(fresh, d.work("calculator")) < CLOCK:
        raise ValueError("the new Calculator takes no keys")


CASES = {FEATURE: works, FAULT: faults}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--timeout", type=int, default=600)
    parser.add_argument("--keep-open", action="store_true", help="keep Calculator open during display recovery")
    args = parser.parse_args()
    manifest = json.loads(private_path(BUILD / "manifest.json", regular=True).read_text())
    feature = manifest.get("kernel_feature")
    if feature not in CASES or manifest.get("source_sha256") != source_hash():
        raise SystemExit(f"Build {' or '.join(CASES)} from this source first")
    if args.keep_open and feature != FAULT:
        parser.error("--keep-open requires " + FAULT)
    net.check_esp(BUILD / "esp", manifest)
    env = environment()
    qemu = Path(shutil.which("qemu-system-x86_64", path=env["PATH"]) or "missing")
    variant = "-keep-open" if args.keep_open else ""
    path = BUILD / f"reopen-app-{feature}{variant}-report.json"
    path.unlink(missing_ok=True)  # a failed run must not leave an older pass behind
    root = private_path(BUILD / "run" / ("reopen-app-" + uuid.uuid4().hex))
    root.mkdir(parents=True)
    v.create_image(root / "blank.img", "empty", v.VOLUME_SECTORS_V5)
    report = dict(schema_version=1, passed=False, feature=feature, keep_open=args.keep_open,
                  source_sha256=manifest["source_sha256"],
                  qemu_sha256=sha256(qemu), scope=__doc__.split("\n\n", 1)[1], error=None)
    started = time.monotonic()
    try:
        with Desktop(root / "desktop", (root / "blank.img").read_bytes(), args, qemu, env,
                     FAULTS if feature == FAULT else ()) as desktop:
            report["steps"] = desktop.steps
            CASES[feature](desktop, report)
        report["passed"] = True
        for screen in root.glob("desktop/screen-*.ppm"):  # only a failure needs them
            screen.unlink()
    except (OSError, RuntimeError, ValueError) as error:
        report["error"] = f"{error}"
        report["run_directory"] = str(root.relative_to(BUILD))
    report["duration_s"] = round(time.monotonic() - started, 1)
    publish_json(path, report)
    print(json.dumps({key: report[key] for key in ("passed", "error", "duration_s", "steps") if key in report}))
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
