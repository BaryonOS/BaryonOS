#!/usr/bin/env python3
"""Run one planned recovery-time series of the network service or the display.
It records only facts.

PLAN and RUNS have the format of recovery_report.py, which judges the result.
Give each case its own plan, so that a series that ends early leaves complete cases.
First build `test-window-session-net-recovery` and let
`run_window_session_net.py --case service-fault` pass: the series repeats the QEMU
command of that report with another fault, on a fresh disk and fresh firmware variables.

  injection  "exit" or "invalid-instruction", or the same with "-repeated" for a fault
             in every replacement (expected "limited"); the network service only
             "hang" is a loop. It is recorded but nothing is replaced yet, so such a run
             ends as "stopped" with its detection time.
             "none", for component "system" and expected "undisturbed": no fault for QUIET_S;
             T0 is the ready session and T1 any fault, hang or replacement that is reported;
             such a report before the ready session ends the run as "stopped", "early-report"
  load       "idle", "processor" (the calculator app loops from tick LOAD_TICK) or "loop-SLOT"
             (the process in slot 0 to 9 does; not one that the fault replaces). A run in which
             the loop did not start first ends as "stopped", "no-load"
  T0..T3     host monotonic time at which these serial lines arrive: RECOVERY:T0,
             WINDOW:FAULT_SLOT or EXIT_SLOT, then for the network SERVICE:RESTART_SLOT and
             the new NIC record, for the display PRESENTATION_RETIRED and the ready report
             (WINDOW:INITMASK:255) that follows RESTART_GENERATION
  T4         network: the line of the new lease, which stands for the first correct answer;
             no client request is made. Display: the menu is on the screen again after its
             key, equal to a capture before the fault except for SAME of the pixels (clock and settings notice)
  cause      of a recovered run: "repeated-replacement", or "other-fault" for a report about
             a process that got no fault

Other tasks and saves are not checked, so tasks are 0 of 0 and lost_confirmed is null.
With more than one core group, the seed fixes neither which runs overlap nor which
cores a run gets, and a run line cannot record them.
"""
from __future__ import annotations

import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import queue
import random
import re
import selectors
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time

from common import BUILD, sha256_bytes
import network_slirp_oracle as slirp
from run_network_dhcp import require_user_namespace
import run_window_session_net as net
import volume_disk

SLOTS = {"network": 8, "display": 4, "system": None}
KINDS = {"exit": 0, "invalid-instruction": 1, "hang": 2}
# Before the fault: start plus the latest injection tick. After it: ten times the 5 s target.
START_S, RECOVERY_S = 90, 50
TICKS = (1000, 3000)
QUIET_S = 60
# Before every fault. A loop in an app takes all the processor time that the kernel gives it.
LOAD_TICK = 900
LOADS = {"idle": [], "processor": [f"7 2 {LOAD_TICK} 1"],
         **{f"loop-{slot}": [f"{slot} 2 {LOAD_TICK} 1"] for slot in range(10)}}
REPORTS = (b"WINDOW:FAULT_SLOT", b"WINDOW:EXIT_SLOT", b"SERVICE:SILENT")
FAILURE = net.FAILURE
MENU = "meta_l"
# Share of the pixels that may differ: above the clock and the settings notice (0.13 %),
# which may come and go with the display.
# shortcut: T4 can be early by the last 10 of the 800 tiles of the menu; compare the
# clock and the notice apart when that matters.
SAME = 0.003
# A picture that is still being drawn changes within this time.
STILL_S = 0.5


def loops(case: dict) -> set[int]:
    """The slots of the processes that loop as the load."""
    return {int(load.split()[0]) for load in LOADS[case["load"]]}


def fault(seed: int, case: dict, run: int) -> str:
    """The fw_cfg fault plan; the moment follows from the seed, the case and the run alone."""
    injection, plans = case["injection"], LOADS[case["load"]]
    if injection == "none":
        return ";".join(plans)
    repeated = injection.endswith("-repeated")
    kind = KINDS[injection.removesuffix("-repeated")]
    tick = random.Random(f"{seed}/{case['case']}/{run}").randint(*TICKS)
    return ";".join([*plans, f"{SLOTS[case['component']]} {kind} {tick} {9 if repeated else 1}"])


class Points:
    """Turns timed serial lines of one start into the points and the outcome."""

    def __init__(self, component: str = "network", load: set[int] = frozenset()):
        self.slot, self.display = SLOTS[component], component == "display"
        # The loops that did not start yet, and the slots that may be reported.
        self.missing, self.known = set(load), {self.slot, *load}
        self.times: dict[str, int] = {}
        self.outcome = None
        self.cause = None
        self.ready = False
        self.replacements = 0

    def line(self, text: bytes, now: int) -> None:
        match = re.fullmatch(rb"([A-Z0-9:_]+):(\d+)\r?\n", text)
        if match is None or self.outcome:
            return
        name, value = match[1], int(match[2])
        if name == b"WINDOW:INITMASK" and value == 255:
            self.ready = True
            if self.slot is None:
                self.times.setdefault("T0", now)
            elif self.display and self.replacements:
                self.times.setdefault("T3", now)
        # A report about a process that got no fault, or a replacement of another part.
        other = (name in REPORTS and value not in self.known
                 or name == b"SERVICE:RESTART_SLOT" and value != self.slot
                 or name == b"WINDOW:RESTART_GENERATION" and not self.display)
        if name == b"RECOVERY:T0" and value != self.slot:
            self.missing.discard(value)
        elif name == b"RECOVERY:T0":
            self.times.setdefault("T0", now)
            if self.missing:
                self.outcome, self.cause = "stopped", "no-load"
        elif other and self.slot is not None:
            self.cause = "other-fault"
        elif other and "T0" not in self.times:
            self.outcome, self.cause = "stopped", "early-report"
        elif other:
            self.times.setdefault("T1", now)
        elif "T0" not in self.times:
            return
        elif name in REPORTS and value == self.slot:
            self.times.setdefault("T1", now)
        elif self.display:
            if name == b"WINDOW:PRESENTATION_RETIRED":
                self.times.setdefault("T2", now)
            elif name == b"WINDOW:RESTART_GENERATION" and "T2" in self.times:
                self.ready = False
                self.times.pop("T3", None)
                # Last: the screen thread waits for the T3 that follows this number.
                self.replacements += 1
        elif name == b"SERVICE:RESTART_SLOT" and value == self.slot:
            self.times.setdefault("T2", now)
            self.replacements += 1
            self.times.pop("T3", None)
        elif name == b"SERVICE:LIMIT" and value == self.slot:
            self.times.pop("T3", None)
            self.outcome = "limited"
        elif name == b"NET:STATUS:NIC" and value == 1 and "T2" in self.times:
            self.times.setdefault("T3", now)
        elif name == b"NET:STATUS:LEASES" and value > 0 and "T3" in self.times:
            self.times["T4"] = now
            self.outcome = "recovered"


def same(one: bytes, other: bytes) -> bool:
    """Whether at most SAME of the pixels differ between two P6 captures."""
    if len(one) != len(other) or one[:15] != other[:15] or not one.startswith(b"P6\n"):
        return False
    width, height = map(int, one.split(b"\n", 2)[1].split())
    row, left = width * 3, int(SAME * width * height)
    for at in range(len(one) - row * height, len(one), row):
        a, b = one[at:at + row], other[at:at + row]
        if a != b:
            left -= sum(a[i:i + 3] != b[i:i + 3] for i in range(0, row, 3))
            if left < 0:
                return False
    return True


class Screen(threading.Thread):
    """Captures the open menu before the fault and waits for the same picture after it."""

    def __init__(self, directory: Path, process: subprocess.Popen, points: Points, end: float):
        super().__init__(daemon=True)
        self.directory, self.process, self.points, self.end = directory, process, points, end
        self.found: int | None = None
        self.cause = None
        # Set by the run when it is over; the thread never asks the process itself.
        self.stopped = threading.Event()

    def capture(self) -> bytes:
        path = self.directory / "screen.ppm"
        self.qmp.command("screendump", {"filename": path.name})
        return path.read_bytes()

    def key(self, name: str) -> None:
        self.qmp.command("send-key", {"keys": [{"type": "qcode", "data": name}], "hold-time": 30})

    def run(self) -> None:
        descriptor = None
        try:
            self.qmp, descriptor = net.LinkControl._connect(self.directory, self.process, self.end)
            self.measure()
        except Exception as error:  # recorded as the cause of this run
            if not self.stopped.is_set():
                self.cause = "screen-" + type(error).__name__.lower()
        finally:
            if descriptor is not None:
                if self.found is None:
                    try:
                        # No picture rather than an old one.
                        (self.directory / "screen.ppm").unlink(missing_ok=True)
                        self.capture()
                    except Exception:  # the run keeps its own cause
                        pass
                self.qmp.close()
                os.close(descriptor)

    def until(self, done, pause: float) -> None:
        """Waits for `done()`. A run that is over ends the thread, without a cause."""
        while not done():
            if self.stopped.is_set():
                raise InterruptedError
            time.sleep(pause)

    def still(self, old: bytes = b"") -> bytes:
        """The first picture other than `old` that STILL_S does not change; any one after the fault."""
        last = self.capture()
        while True:
            if self.stopped.wait(STILL_S):
                raise InterruptedError
            now = self.capture()
            if "T0" in self.points.times or now == last and not same(old, now):
                return now
            last = now

    def measure(self) -> None:
        self.until(lambda: self.points.ready, 0.05)
        before = self.still()
        self.key(MENU)
        menu = self.still(before)
        self.key("esc")
        if "T0" in self.points.times:
            self.cause = "no-reference"
            return
        pressed = 0
        while not self.stopped.is_set():
            if pressed != self.points.replacements or not pressed:
                self.until(lambda: "T3" in self.points.times, 0.002)
                pressed = self.points.replacements
                # Once per display, because the key also closes the menu. A lost key ends as a timeout.
                self.key(MENU)
            # Captures without a pause double the time the guest needs to draw the menu.
            time.sleep(0.05)
            if same(menu, self.capture()):
                self.found = time.monotonic_ns()
                return


def physical(cores: list[int], topology: Path = Path("/sys/devices/system/cpu")) -> list[int]:
    """These cores and the other threads of the same physical cores, which share their speed."""
    found = set(cores)
    for core in cores:
        for part in (topology / f"cpu{core}/topology/thread_siblings_list").read_text().split(","):
            low, _, high = part.partition("-")
            found |= set(range(int(low), int(high or low) + 1))
    return sorted(found)


def busy(cores: list[int]) -> int:
    """Busy clock ticks of these cores since the host started."""
    wanted = {f"cpu{core}" for core in cores}
    rows = [line.split() for line in Path("/proc/stat").read_text().splitlines()]
    return sum(sum(map(int, r[1:9])) - int(r[4]) - int(r[5]) for r in rows if r[0] in wanted)


def start(case: dict, run: int, seed: int, base: dict, cores: list[int], logs: Path) -> dict:
    with tempfile.TemporaryDirectory(prefix="recovery-", dir=BUILD / "run") as name:
        directory = Path(name)
        shutil.copytree(base["directory"] / "esp", directory / "esp")
        for rom in ("OVMF_CODE.fd", "bios-256k.bin", "VGA.rom"):
            shutil.copyfile(base["directory"] / rom, directory / rom)
        shutil.copyfile(net.firmware()[1], directory / "OVMF_VARS.fd")
        volume_disk.create_image(directory / "volume.img", "empty", volume_disk.scope_for(base["feature"]))
        command = ["taskset", "-c", ",".join(map(str, cores)), *base["command"]]
        command[command.index("file:serial.txt")] = "stdio"
        plan = fault(seed, case, run)
        at = base["fault"] + 2
        command[at:at + 2] = ["-fw_cfg", "name=opt/baryonos/fault,string=" + plan] if plan else []
        points, log, rest = Points(case["component"], loops(case)), bytearray(), b""
        screen = None
        cause = None
        if points.display:
            command += ["-qmp", "unix:qmp.sock,server=on,wait=off"]
        measured = physical(cores)
        before, began = busy(measured), time.monotonic()
        with (directory / "stderr.txt").open("wb") as stderr:
            process = subprocess.Popen(command, cwd=directory, env=net.environment(), stdin=subprocess.DEVNULL,
                                       stdout=subprocess.PIPE, stderr=stderr)
            if points.display:
                # The latest end of the run, and time for the last picture.
                screen = Screen(directory, process, points, began + START_S + RECOVERY_S + 5)
                screen.start()
            try:
                with selectors.DefaultSelector() as selector:
                    selector.register(process.stdout, selectors.EVENT_READ)
                    while points.outcome is None:
                        t0 = points.times.get("T0")
                        quiet = case["component"] == "system"
                        end = began + START_S if t0 is None else t0 / 1e9 + (QUIET_S if quiet else RECOVERY_S)
                        if time.monotonic() >= end and quiet and t0:
                            if points.missing:
                                cause = "no-load"
                            else:
                                points.outcome = "undisturbed"
                            break
                        if time.monotonic() >= end:
                            cause = "no-fault" if t0 is None else "timeout"
                            break
                        if screen and screen.found:
                            points.times["T4"] = screen.found
                            points.outcome = "recovered"
                            break
                        if screen and screen.cause:
                            cause = screen.cause
                            break
                        if not selector.select(max(0, min(end - time.monotonic(), 0.02 if screen else end))):
                            continue
                        data = os.read(process.stdout.fileno(), 65536)
                        now = time.monotonic_ns()
                        if not data:
                            cause = "ended"
                            break
                        log += data
                        *lines, rest = (rest + data).splitlines(keepends=True)
                        if rest.endswith(b"\n"):
                            lines, rest = [*lines, rest], b""
                        for line in lines:
                            points.line(line, now)
                        if FAILURE.search(b"".join(lines)):
                            points.outcome, cause = None, "kernel-failure"
                            break
                total = busy(measured) - before
                cause = cause or points.cause
            finally:
                if screen:
                    # The thread ends before the process is collected, so only this run waits for it.
                    screen.stopped.set()
                    screen.join(2)
                usage = None
                try:
                    # Not Popen.kill(): it collects an ended child and drops its resource numbers.
                    if process.returncode is None:
                        os.kill(process.pid, signal.SIGKILL)
                    # Processor time of this child alone; /proc here shows the process numbers of the host.
                    _, status, usage = os.wait4(process.pid, 0)
                    process.returncode = os.waitstatus_to_exitcode(status)
                except (ChildProcessError, ProcessLookupError):  # the QMP client collected it
                    process.wait()
                process.stdout.close()
                if (screen and not screen.is_alive() and points.outcome is None
                        and (directory / "screen.ppm").exists()):
                    # The last picture shows why a display run got no T4.
                    shutil.copyfile(directory / "screen.ppm", logs / f"{case['case']}-{run}.ppm")
    second = os.sysconf("SC_CLK_TCK")
    elapsed = (time.monotonic() - began) * second * len(cores)
    # Without the numbers, foreign_load is an upper bound: the machine's own time counts too.
    own = (usage.ru_utime + usage.ru_stime) * second if usage else 0
    if cause is None and points.replacements > 1 and points.outcome == "recovered":
        cause = "repeated-replacement"
    return record(case, run, logs, bytes(log), points.outcome or "stopped", points.times, cause,
                  round(min(1, max(0, total - own) / elapsed), 6))


def record(case: dict, run: int, logs: Path, log: bytes, outcome: str, times: dict, cause: str | None,
           foreign: float) -> dict:
    (logs / f"{case['case']}-{run}.txt").write_bytes(log)
    return {"case": case["case"], "run": run, "outcome": outcome, "times": times, "cause": cause,
            "lost_confirmed": None, "tasks_ok": 0, "tasks_total": 0, "foreign_load": foreign,
            "log_sha256": sha256_bytes(log)}


def load_base(plan: dict) -> dict:
    """The passed single run of this exact kernel, whose command is repeated."""
    manifest = net.validate_build(net.source_hash(), "service-fault")
    if manifest["kernel"]["sha256"] != plan["kernel_sha256"]:
        raise ValueError("the plan is for another kernel")
    report = json.loads((BUILD / net.report_name("service-fault")).read_text(encoding="utf-8"))
    if report["passed"] is not True or report["source_sha256"] != manifest["source_sha256"]:
        raise ValueError("run_window_session_net.py --case service-fault must pass on this build first")
    if ("kvm" in report["command"]) != (plan["hardware_class"] == "vm-kvm") or plan["hardware_class"] == "physical":
        raise ValueError("the plan is for another hardware class")
    fault_at = next(i for i, arg in enumerate(report["command"]) if arg.startswith("name=opt/baryonos/fault,"))
    return {"command": report["command"], "fault": fault_at, "feature": report["feature"],
            "directory": BUILD / report["run_directory"]}


def check_cases(plan: dict) -> None:
    for case in plan["cases"]:
        injection = case["injection"]
        repeated = injection.endswith("-repeated")
        quiet = case["component"] == "system"
        known = injection == "none" if quiet else injection.removesuffix("-repeated") in KINDS
        if (case["component"] not in SLOTS or not known or case["load"] not in LOADS or case["storage_check"]
                or repeated and (case["component"] == "display" or injection == "hang-repeated")
                or case["expected"] != ("undisturbed" if quiet else "limited" if repeated else "recovered")):
            raise ValueError(f"this runner cannot perform case {case['case']}")
        if loops(case) & ({4, 5, 6} if case["component"] == "display" else {SLOTS[case["component"]]}):
            raise ValueError(f"case {case['case']}: load {case['load']} loops a process that the fault replaces")


def series(plan_path: Path, runs_path: Path, cores: list[int], per_run: int) -> None:
    raw = plan_path.read_bytes()
    plan = json.loads(raw)
    check_cases(plan)
    base = load_base(plan)
    logs = runs_path.with_suffix(".logs")
    logs.mkdir()
    todo = [(case, run) for case in plan["cases"] for run in range(1, case["runs"] + 1)]
    # Mixed order, so that a slow change of the host does not fall on one case.
    random.Random(plan["seed"]).shuffle(todo)
    groups: queue.SimpleQueue = queue.SimpleQueue()
    count = len(cores) // per_run
    for i in range(count):
        groups.put(cores[i * per_run:(i + 1) * per_run])

    def one(item):
        group = groups.get()
        try:
            return start(item[0], item[1], plan["seed"], base, group, logs)
        except Exception as error:  # a run that the host could not do is a result too
            return record(item[0], item[1], logs, b"", "stopped", {}, "host-" + type(error).__name__.lower(), 1)
        finally:
            groups.put(group)

    with runs_path.open("x", encoding="utf-8") as out, ThreadPoolExecutor(count) as pool:
        out.write(json.dumps({"format": "recovery-runs", "version": 1, "plan_sha256": sha256_bytes(raw)}) + "\n")
        for result in pool.map(one, todo):
            out.write(json.dumps(result) + "\n")
            out.flush()


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("plan", type=Path)
    parser.add_argument("runs", type=Path,
                        help="new file; raw logs and the last picture of a failed display run go to a directory beside it")
    parser.add_argument("--cores", type=lambda t: [int(c) for c in t.split(",")], required=True,
                        help="host cores for the series, such as 8,9,10,11; with more than one group, "
                             "the cores of a run are neither fixed by the seed nor recorded")
    parser.add_argument("--cores-per-run", type=int, default=2)
    parser.add_argument("--inside", nargs="+", help=argparse.SUPPRESS)
    args = parser.parse_args()
    if not 0 < args.cores_per_run <= len(args.cores) or len(set(args.cores)) != len(args.cores):
        parser.error("too few or repeated cores")
    if args.inside:
        net.require_isolation(args.inside)
        series(args.plan, args.runs, args.cores, args.cores_per_run)
        return 0
    require_user_namespace()
    return subprocess.run(["unshare", "--user", "--map-root-user", "--net", "--mount", "--propagation", "private",
                           "--pid", "--fork", "--kill-child", "--", sys.executable, "-B", str(Path(__file__).resolve()),
                           str(args.plan.resolve()), str(args.runs.resolve()), "--cores",
                           ",".join(map(str, args.cores)), "--cores-per-run", str(args.cores_per_run),
                           "--inside", *slirp.namespace_ids()], check=False).returncode


if __name__ == "__main__":
    raise SystemExit(main())
