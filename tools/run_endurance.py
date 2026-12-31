#!/usr/bin/env python3
"""One run of the endurance series (#1629), on the system that `run_installer_service.py --account` installed.

The series is ten of these runs in a row, each on the disk, firmware and TPM that the run before it left:

- load: sign in, then rounds of the same work without a pause for two hours. Each round changes and saves
  the document, uses every app, search, the menu and three themes, cuts the network, locks the screen, and
  closes every app and opens it again. After each round the idle desktop must have as many processes and
  handles as after the first one, no more memory in use than after any earlier round, and as much free storage;
- cold starts: ten times start, sign in, change and save the document, and stop. In the runs with an even
  number every second stop is a power cut during the save, never the last;
- after each stop the disk is read: the last confirmed text and its earlier versions are there, nothing
  outside the volume changed, and the volume uses no more space than after the stops before. After a clean stop
  both copies of its table must be complete.

A power cut ends QEMU: what the system wrote without a flush stays in the memory of the host. So a missing
flush is not seen here; `run_kept_text.py` is the test for that.

`--prepare` makes the state for run 1. A run changes the state only when it passes, so a run that ended
with its machine starts again from the same state. Nothing here replaces a service or fills the disk.
QEMU with a TEST account, no hardware evidence. A pass on another image than the release says nothing
about the release."""
from __future__ import annotations

import argparse
import json
import math
import os
from pathlib import Path
import random
import re
import shutil
import statistics
import sys
import time

from capture_graphics import encode_png
import run_idle_rounds as rounds
import run_installed_day as day
import run_installer_service as installer
import run_kept_text as kept
import run_reopen_app as reopen
import run_window_session_net as net

layouts, cold = installer.layouts, installer.layouts.cold
FILES = ("OVMF_CODE.fd", "OVMF_VARS.fd", "bios-256k.bin", "VGA.rom", "target.img")
SHORT, LONG = b"baryonx", b"baryonxa"  # The document has one of these two texts.
RUNS = 10
VERSIONS = 3  # The newest and HISTORY of services/volume.
# The installed disk has the slot that the other trials give the network card.
NETWORK = [word.replace("addr=0x7", "addr=0x8") for word in net.NETWORK]
# An app that ended by itself without an error. Any other end stays in the log.
# The compositor (slot 4) keeps a handle where the others keep the failing step, so its step says nothing.
CLOSED = re.compile(rb"^WINDOW:EXIT_SLOT:(?:0*(4)|\d+)\r?\nWINDOW:EXIT_PID:\d+\r?\nWINDOW:EXIT_CODE:0+\r?\n"
                    rb"WINDOW:EXIT_STEP:(?(1)\d+|0+)\r?\n", re.M)
SAVE = re.compile(rb"^SAVE:ACK:COUNT:\d+\r?\nSAVE:ACK:OBJECT:\d+\r?\nSAVE:ACK:LENGTH:\d+\r?\n", re.M)
LEASES, WITHDRAWN = re.compile(rb"^NET:STATUS:LEASES:(\d+)", re.M), re.compile(rb"^NET:STATUS:WITHDRAWALS:(\d+)", re.M)
SHARED = [step for step in rounds.WORK if step[0] not in ("the document opens", "a letter more", "it is saved", "it is closed")]


def other(text: bytes) -> bytes:
    return SHORT if text == LONG else LONG


def last(pattern: re.Pattern, serial: bytes) -> int:
    found = pattern.findall(serial)
    return int(found[-1]) if found else 0


def saved(versions: list[bytes], text: bytes) -> list[bytes]:
    return [text, *versions][:VERSIONS]


def space(path: Path, data: tuple[int, int], *, clean: bool = False, cut_before: bool = True) -> int:
    """Blocks in use in the volume. `clean` needs both copies of the table, and also the older pages if no power
    cut ever left an unfinished change in them."""
    cut = kept.Cut(path, data)
    with cut.file:
        (_, allocated, _, _), _, _ = kept.newest(cut.read, cut.count, roots_needed=2 if clean else 1,
                                                 power_cut=cut_before or not clean)
        return len(allocated)


def check_disk(path: Path, state: dict, new: bytes | None = None, *, cut: bool = False) -> bool:
    """Compare the stopped disk with the versions in `state`. `new` is a text whose save was not confirmed before
    the power went: it may be there as a document or as kept text. Returns whether the next start asks about
    kept text; it does not when the document already has that text."""
    data = tuple(state["data"])
    if layouts.volume_baseline(path, data) != state["outside"]:
        raise ValueError("a byte outside the volume changed")
    versions, unsaved = kept.image_state(path, data)
    allowed = [state["versions"]] + ([saved(state["versions"], new)] if new else [])
    if list(versions) not in allowed:
        raise ValueError(f"the disk holds {versions}, not one of {allowed}")
    if unsaved is not None and (not cut or unsaved != (new or versions[0])):
        raise ValueError(f"unsaved text is left: {unsaved}")
    state["versions"] = list(versions)
    state["cut"] = state.get("cut", False) or cut
    if not cut:
        blocks = space(path, data, clean=True, cut_before=state["cut"])
        # Until the document has as many earlier versions as the system keeps, it grows.
        if len(versions) == VERSIONS and blocks > state.setdefault("blocks", blocks):
            raise ValueError(f"the volume uses {blocks} blocks, not {state['blocks']}")
    return unsaved not in (None, versions[0])


def without_closed(log: bytes, closed: int, saves: int) -> bytes:
    """The log without the ends of `closed` apps, and without the first `saves` saves: Files that opened again counts
    from one. The readers of the log refuse every other end and count."""
    at = log.rfind(b"WINDOW:EXIT_SLOT:")
    if at >= 0 and log.count(b"\n", at) < 4:
        log = log[:at]  # The kernel is still writing it.
    log, ended = CLOSED.subn(b"", log)
    if ended > closed:
        raise ValueError(f"{ended} apps ended, and {closed} were closed")
    return SAVE.sub(b"", log, count=saves) if saves else log


class Session(reopen.Desktop):
    """The desktop of the installed system after sign-in."""

    def __init__(self, machine: layouts.Machine, unsaved: bool):
        self.machine, self.process, self.control = machine, machine.process, machine.control
        self.directory, self.deadline = machine.serial.parent, machine.deadline
        self.steps, self.remaining_s, self.closed, self.earlier = [], [], 0, 0
        # The readers of the log take 256 KiB, and two hours give about 2 MiB. They get the start of the system and
        # what came after the last round, without the samples. `forget` has checked what is left out.
        self.raw, self.start, self.checked = machine.kernel, 0, 0
        machine.kernel = self.recent
        self.day = day.Day(machine, [], kept.QUESTION if unsaved else day.FILES)
        if unsaved:
            # Discard: the test knows the text on the disk.
            self.keys("tab", "ret")
            self.day.screen(day.FILES)
        self.settle()
        self.start = self.checked = self.raw().rfind(b"\n") + 1

    def recent(self) -> bytes:
        raw = self.raw()
        return without_closed(net.TimedSerial.samples.sub(b"", raw[:self.start] + raw[self.checked:]), self.closed, self.earlier)

    def forget(self) -> None:
        """Check the log of this round, with the apps that it closed, and leave it out from now on."""
        end = self.raw().rfind(b"\n") + 1
        self.acks()
        self.checked, self.closed, self.earlier = end, 0, 0

    def serial(self) -> bytes:
        if self.process.poll() is not None or time.monotonic() >= self.deadline:
            raise ValueError("the desktop stopped or did not answer in time")
        serial = self.raw()
        if failure := net.FAILURE.search(serial):
            raise ValueError(f"the system reports a failure: {failure[0].decode(errors='replace').strip()}")
        return serial

    def frame(self) -> bytes:
        """Always the same file: two hours of screens do not fit on a disk."""
        self.control.command("screendump", {"filename": "screen.ppm"})
        return (self.directory / "screen.ppm").read_bytes()

    def acks(self) -> list[dict]:
        return cold.product_acks(self.machine.kernel())

    def change(self, text: bytes) -> None:
        self.day.open_document()
        self.keys("end", "a" if text == LONG else "backspace")
        self.settle()

    def press_save(self) -> float:
        """Ctrl+S without the pause of `keys`, so that a power cut can come at any moment of the save."""
        self.control.command("send-key", {"keys": [{"type": "qcode", "data": key} for key in ("ctrl", "s")],
                                          "hold-time": 20})
        return time.monotonic()

    def save(self, text: bytes) -> float:
        """Seconds until the storage confirmed it."""
        before = len(self.acks())
        self.change(text)
        began = self.press_save()
        while len(self.acks()) <= before:  # Without the pause of `until`: a save can take less than that.
            self.serial()
            time.sleep(0.01)
        spent = time.monotonic() - began
        if self.acks()[before:] != [dict(count=before + 1, object=0, length=len(text))]:
            raise ValueError("unexpected save acknowledgement")
        self.settle()
        self.day.close_document()
        self.settle()
        return spent

    def renew(self, name: str) -> None:
        """Close an app and open it again. It forgets what it showed, such as the last sum; `again` allows no difference."""
        self.choose(name)
        self.settle()
        before, self.closed = self.starts(), self.closed + 1
        saves = len(self.acks()) if name == "files" else 0
        self.does(f"{name} closes", ("alt+f4",))
        self.earlier += saves
        self.choose(name)
        self.until(f"{name} starts", lambda: self.starts() == before + 1)
        self.settle()
        if name == "files":
            self.day.meet(day.FILES)
            self.forget()

    def stop(self) -> None:
        self.acks()
        self.closed = math.inf  # The stop ends every process.
        self.day.power_off()
        self.acks()  # No fault during the stop either.

    def cut_network(self) -> None:
        for up, pattern in ((False, WITHDRAWN), (True, LEASES)):
            before = last(pattern, self.serial())
            self.control.command("set_link", {"name": "net0", "up": up})
            self.until(f"network {'back' if up else 'gone'}", lambda: last(pattern, self.serial()) > before)

    def lock(self) -> None:
        self.day.lock()
        self.day.enter(10)
        self.day.enter(6)
        self.day.password()
        self.settle()


def one_round(session: Session, text: bytes) -> tuple[list[str], float]:
    before = rounds.worked(session.serial())
    seconds = session.save(text)
    for what, codes in SHARED:
        session.does(what, codes)
    session.cut_network()
    session.lock()
    wrong = rounds.missing(before, rounds.worked(session.serial()))
    for name in reopen.APPS:  # Files last: the next round starts there.
        session.renew(name)
    return wrong, seconds


def compare(best: dict, now: dict) -> list[str]:
    """What this round needs more than the best round before it. An app that opened again is another process."""
    wrong = []
    if sorted(now["handles"].values()) != sorted(best["handles"].values()):
        wrong.append(f"handles {sorted(now['handles'].values())}, not {sorted(best['handles'].values())}")
    if now["used"] > best["used"]:
        wrong.append(f"{now['used'] - best['used']} more pages in use")
    if None not in (now["blocks"], best["blocks"]) and now["blocks"] > best["blocks"]:
        wrong.append(f"{now['blocks'] - best['blocks']} more blocks of storage in use")
    return wrong


def load(session: Session, state: dict, minutes: float, report: dict) -> None:
    """Rounds without a pause. The first is the warm-up that the others are compared with."""
    end, best = time.monotonic() + minutes * 60, None
    while len(report["rounds"]) < 2 or time.monotonic() < end:
        began, text = time.monotonic(), other(state["versions"][0])
        wrong, seconds = one_round(session, text)
        state["versions"] = saved(state["versions"], text)
        now = session.idle()
        blocks = space(session.directory / "target.img", tuple(state["data"]))
        now["blocks"] = blocks if len(state["versions"]) == VERSIONS else None
        wrong += compare(best or now, now)
        best = dict(now, used=min(now["used"], (best or now)["used"]))
        report["rounds"].append(dict(seconds=round(time.monotonic() - began), save_s=round(seconds, 3), used=now["used"],
                                     blocks=blocks, handles=sum(now["handles"].values()), wrong=wrong))
        print(f"round {len(report['rounds'])}: {report['rounds'][-1]}", flush=True)
        if wrong:
            raise ValueError(f"after round {len(report['rounds'])}: {'; '.join(wrong)}")


def cold_start(session: Session, text: bytes, cut_after: float | None) -> bool:
    """Save once and stop. With `cut_after` the power goes so many seconds after Ctrl+S; was the save confirmed?"""
    if cut_after is None:
        session.save(text)
        session.stop()
        return True
    session.change(text)
    time.sleep(max(0.0, session.press_save() + cut_after - time.monotonic()))
    confirmed = bool(session.acks())
    session.process.kill()
    session.process.wait()
    return confirmed


def run(directory: Path, state: dict, number: int, minutes: float, starts: int, timeout: int, report: dict,
        env: dict, qemu: str) -> None:
    disk, tpm = directory / "target.img", installer.run_tpm.fresh_state()
    shutil.copytree(directory / "tpm-state", tpm / "state", dirs_exist_ok=True)
    devices = ["-drive", "if=none,id=target,format=raw,cache=writeback,file=target.img",
               *installer.target_device("nvme", False), *installer.tpm_args(tpm / "ctrl.sock", directory), *NETWORK]
    chance = random.Random(number)
    unsaved = False

    def start(index: int, seconds: float):
        return layouts.started(directory, index, (), qemu, round(seconds), devices=devices, base_env=env)

    state["versions"] = [text.encode() for text in state["versions"]]
    with installer.run_tpm.backend({}, tpm, base_env=env), start(0, minutes * 60 + timeout) as machine:
        session = Session(machine, unsaved)
        load(session, state, minutes, report)
        session.stop()
    check_disk(disk, state)
    # Most cuts fall inside the save, on a slow and on a fast machine; the others fall just after it.
    longest = 1.5 * statistics.median(entry["save_s"] for entry in report["rounds"])
    for index in range(1, starts + 1):
        began, new = time.monotonic(), other(state["versions"][0])
        cut_after = chance.uniform(0, longest) if number % 2 == 0 and index % 2 == 1 and index < starts else None
        with installer.run_tpm.backend({}, tpm, base_env=env), start(index, timeout) as machine:
            confirmed = cold_start(Session(machine, unsaved), new, cut_after)
        if confirmed:
            state["versions"] = saved(state["versions"], new)
        unsaved = check_disk(disk, state, None if confirmed else new, cut=cut_after is not None)
        report["starts"].append(dict(seconds=round(time.monotonic() - began), cut_after=cut_after, confirmed=confirmed,
                                     unsaved=unsaved, blocks=space(disk, tuple(state["data"]))))
        print(f"start {index}: {report['starts'][-1]}", flush=True)
    state["versions"] = [text.decode() for text in state["versions"]]
    shutil.rmtree(directory / "tpm-state")
    shutil.copytree(tpm / "state", directory / "tpm-state")
    shutil.rmtree(tpm)


def prepare(directory: Path, frozen: str) -> None:
    out = installer.medium.OUT
    account = json.loads((out / "account.json").read_text())
    if not account["passed"] or account["source_sha256"] != frozen or account["target"] != "nvme":
        raise ValueError("no passed NVMe account installation of this source")
    source = max(out.glob("service-*/empty/document.json"), key=lambda path: path.stat().st_mtime_ns).parent
    directory.mkdir(parents=True)
    for name in FILES[:-1]:
        shutil.copyfile(source / name, directory / name)
    installer.clone_disk(source / "target.img", directory / "target.img")
    shutil.copytree(source / "tpm-state", directory / "tpm-state")
    data = account["disk"]["data"]
    versions = kept.image_state(directory / "target.img", tuple(data))[0]
    save_state(directory, dict(schema_version=1, source_sha256=frozen, run=0, data=data, series=[],
                               versions=[text.decode() for text in versions],
                               outside=layouts.volume_baseline(directory / "target.img", tuple(data))))


def save_state(directory: Path, state: dict) -> None:
    state["disk_sha256"] = installer.install_disk.digest(directory / "target.img")
    installer.save_json(directory / "state.json", state)


def load_state(directory: Path, number: int, frozen: str) -> dict:
    """The state that run `number` starts from, and no other."""
    state = json.loads((directory / "state.json").read_text())
    if not 1 <= number <= RUNS or state["run"] != number - 1:
        raise ValueError(f"run {number} cannot start from the state after run {state['run']}")
    if state["source_sha256"] != frozen:
        raise ValueError("the state belongs to another source")
    if installer.install_disk.digest(directory / "target.img") != state["disk_sha256"]:
        raise ValueError("the disk is not the one that the run before left")
    return state


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--state", type=Path, required=True, help="directory that passes from run to run")
    parser.add_argument("--prepare", action="store_true", help="make the state for run 1")
    parser.add_argument("--run", type=int, help=f"1 to {RUNS}")
    parser.add_argument("--minutes", type=float, default=120, help="of rounds; at least two rounds are done")
    parser.add_argument("--starts", type=int, default=10, help="at least one")
    parser.add_argument("--timeout", type=int, default=900, help="seconds for a start, and for the load beside its rounds")
    args = parser.parse_args()
    frozen, env = installer.source_hash(), installer.environment()
    if args.prepare:
        prepare(args.state, frozen)
        return 0
    if args.run is None:
        parser.error("--run or --prepare")
    if args.starts < 1:
        parser.error("--starts must be at least 1")
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if not qemu:
        raise RuntimeError("qemu-system-x86_64 not found")
    state = load_state(args.state, args.run, frozen)
    work = args.state.with_name(f"{args.state.name}-run-{args.run}")
    shutil.rmtree(work, ignore_errors=True)
    shutil.copytree(args.state, work)
    report = dict(schema_version=1, source_sha256=frozen, run=args.run, minutes=args.minutes, wanted_starts=args.starts,
                  whole=args.minutes >= 120 and args.starts >= 10, rounds=[], starts=[], passed=False,
                  attempt=int(os.environ.get("GITHUB_RUN_ATTEMPT", 1)))
    try:
        run(work, state, args.run, args.minutes, args.starts, args.timeout, report, env, qemu)
        if installer.source_hash() != frozen:
            raise ValueError("the source changed during the run")
        report["passed"] = True
        used = [entry["used"] for entry in report["rounds"]]
        state["series"].append(dict(run=args.run, whole=report["whole"], attempt=report["attempt"], rounds=len(used),
                                    used=[used[0], min(used), used[-1]], blocks=report["starts"][-1]["blocks"],
                                    saves_cut=sum(not entry["confirmed"] for entry in report["starts"])))
        report["series"] = state["series"]
        # Only a lost machine allows a repeat; who started it says so for each of these runs.
        attempts = [1, *(entry["attempt"] for entry in state["series"])]
        report["repeated"] = [number for number in range(1, len(attempts)) if attempts[number] > attempts[number - 1]]
        report["series_whole"] = len(state["series"]) == RUNS and all(entry["whole"] for entry in state["series"])
    except Exception as error:
        report["error"] = installer.report_error(error)
        if (screen := work / "screen.ppm").is_file():
            (work / "failed-screen.png").write_bytes(encode_png(screen.read_bytes()))
    installer.save_json(args.state.with_name(f"endurance-{args.run}.json"), report)
    if report["passed"]:
        save_state(work, state | dict(run=args.run))
        for path in [*work.glob("serial-*.txt"), *work.glob("stderr-*.txt"), *work.glob("*.ppm")]:
            path.unlink()
        shutil.rmtree(args.state)
        work.rename(args.state)
    print(f"endurance run {args.run}: passed={report['passed']} {report.get('error', '')}", flush=True)
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    sys.exit(main())
