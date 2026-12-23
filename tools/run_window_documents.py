#!/usr/bin/env python3
"""Rights of document apps in the desktop (kernel feature test-window-session-documents).

One fixture runs in the place of Files and of two document apps, over the links that the
product gets. It makes every check itself and stops at the first that fails. One start shows:

* an app reads and saves the one document that Files opened in it, and nothing else; it
  cannot give, renew or end a right, close the volume, or send a capability;
* its access is gone after Files ends the right, and after Files opens another document in it;
* while it fills its queue without a pause, Files saves, init ends the right of the second
  app, which never reported ready to init and ended in the middle of a save, and init closes
  the volume, all within a bound;
* the disk holds exactly the saved versions.

Not covered: a restart of an app or of the volume service, which no image can do yet."""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import re
import shutil
import time
import uuid

from common import BUILD, environment, sha256, source_hash
from product_serial import normalise_serial
from run_fpu import private_path, publish, publish_json
import run_window_session_net as net
import volume_disk as v

FEATURE = "test-window-session-documents"
SCOPE = v.scope_for(FEATURE)
LINE = re.compile(rb"^WINDOW:DOCUMENTS:([A-Z_]+):([0-9]{20})$", re.M)
# The second app has place 2 in the list of apps; init reports ended rights as bits.
END = {"FILES": 5, "FIRST": 4, "SECOND": 2, "FILES_FAILED": 0, "FIRST_FAILED": 0, "SECOND_FAILED": 0,
       "RIGHTS_ENDED": 1 << 2, "CLOSE": 1}
# 100 Hz ticks. Init waits at most 200 for one answer; its two questions together must fit in that.
INIT_BOUND, SAVE_BOUND = 200, 1000
# The queue of an endpoint holds 16 messages, so the app found no place again and again.
FLOOD = 100


def result(serial: bytes) -> dict[str, int]:
    """The last value of every report line."""
    return {name.decode(): int(value) for name, value in LINE.findall(normalise_serial(serial))}


def verdict(serial: bytes) -> str | None:
    """What is wrong or still missing, or None."""
    seen = result(serial)
    if missing := {name: seen.get(name) for name, value in END.items() if seen.get(name) != value}:
        return f"not reached: {missing}"
    if not 0 < seen["SENT"] or seen["FULL"] < FLOOD:
        return f"the queue was not kept full: {seen['SENT']} sent, {seen['FULL']} refused"
    if seen["INIT_TICKS"] > INIT_BOUND or seen["SAVE_TICKS"] > SAVE_BOUND:
        return f"too slow: init {seen['INIT_TICKS']}, save {seen['SAVE_TICKS']} ticks"
    if seen["DROPPED_SAVES"] != 1:
        return f"{seen['DROPPED_SAVES']} unfinished saves dropped, expected 1"
    if normalise_serial(serial).count(b"WINDOW:VOLUME:CLOSED\n") != 1:
        return "the volume did not close once"
    return None


def documents(image: bytes) -> dict[int, list[tuple[int, int]]]:
    """(revision, length) of every retained version; `analyse` compares the content."""
    # Domain 2 holds the settings and the incidents, which are no fixtures.
    state = v.analyse(image, frozenset(range(16, 24)), SCOPE)["objects"]
    return {entry["object"]: [(item["content_revision"], item["length"]) for item in entry["versions"]]
            for entry in state[:16] if entry["present"]}


SAVED = {0: [(3, 5000), (2, 5000), (1, 5000)], 1: [(1, 300)], 2: [(1, 700)]}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--timeout", type=int, default=120)
    args = parser.parse_args()
    manifest = json.loads(private_path(BUILD / "manifest.json", regular=True).read_text())
    if manifest.get("kernel_feature") != FEATURE or manifest.get("source_sha256") != source_hash():
        raise ValueError(f"Build {FEATURE} from this source first")
    net.check_esp(BUILD / "esp", manifest)
    env = environment()
    qemu = Path(shutil.which("qemu-system-x86_64", path=env["PATH"]) or "missing")
    path = BUILD / f"{FEATURE}-report.json"
    path.unlink(missing_ok=True)  # a failed run must not leave an older pass behind
    directory = private_path(BUILD / "run" / ("window-documents-" + uuid.uuid4().hex))
    directory.mkdir(parents=True)
    net.stage(directory, args.bios_rom, args.vga_rom)
    publish(directory / "volume.img", v.empty_image_bytes(SCOPE))
    started = time.monotonic()

    def check(_case, serial, _evidence):
        healthy, error = net.evaluate_product("no-nic", serial, feature=FEATURE)
        error = None if healthy else error or "no running desktop"
        return not (error := error or verdict(serial)), error

    def stopped(serial):
        return net.FAILURE.search(serial) or any(
            value for name, value in result(serial).items() if name.endswith("_FAILED"))

    run = net.stopped_boot("documents", [*net.guest_command(qemu), "-nic", "none"], directory, env,
                           args.timeout, check, failure=stopped)
    _, error = check(None, run["serial"], None)
    error = run["control_error"] or error
    if not error and not (run["alive"] and run["settle_completed"]):
        error = f"QEMU ended by itself ({run['returncode']})"
    if not error:
        try:
            if (found := documents(private_path(directory / "volume.img", regular=True).read_bytes())) != SAVED:
                error = f"the disk holds {found}"
        except ValueError as problem:
            error = str(problem)
    publish_json(path, dict(schema_version=1, passed=not error, feature=FEATURE, error=error,
                            source_sha256=manifest["source_sha256"], qemu_sha256=sha256(qemu),
                            scope=__doc__.split("\n\n", 1)[1], result=result(run["serial"]),
                            directory=directory.name, duration_s=round(time.monotonic() - started, 1)))
    print(json.dumps({"passed": not error, "error": error, "result": result(run["serial"])}), flush=True)
    return 1 if error else 0


if __name__ == "__main__":
    raise SystemExit(main())
