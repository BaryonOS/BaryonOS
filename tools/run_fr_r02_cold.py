#!/usr/bin/env python3
"""FR-R02 cold-start series on the packaged product bundle (R).

Extracts the candidate's Windows-QEMU ZIP, verifies it against its manifest and
boots it repeatedly under KVM with the bundle launcher's own machine arguments
and one persistent state. Every boot is judged against the frozen budget file
(docs/verification/fr-r02-budget-20261209/BUDGET.json); the first failing boot
ends the series. Resource logs are host-side only; the guest readout follows K's
contract. The report binds the verdict to the exact ZIP and source commit only.
"""
from __future__ import annotations

import argparse
import json
import math
import os
from pathlib import Path
import re
import shutil
import subprocess
import time
import uuid
import zipfile

from common import BUILD, ROOT, environment, save_json, sha256
from run_graphics import Qmp, ppm
import volume_disk

READY = re.compile(rb"^WINDOW:INITMASK:0*31\r?$", re.M)
FAILURES = (b"WINDOW:FAIL:", b"PANIC", b":FAIL", b"\0")
TOKEN = re.compile(r'"([^"$`]*)"|(\$acceleratorArgument)')
# K, 9 Dec: the product shutdown (Afsluiten, CONTROL [9]) is F10; the kernel has no power-button path.
STOP = {"key": ("send-key", {"keys": [{"type": "qcode", "data": "f10"}]}), "quit": ("quit", None)}


def nearest_rank(values: list[float], percent: int) -> float:
    ordered = sorted(values)
    return ordered[max(0, math.ceil(percent / 100 * len(ordered)) - 1)]


def launcher_args(script: str, serial: str, qmp_socket: str) -> list[str]:
    """The launcher's QEMU arguments with only accel, display and serial replaced."""
    block = script.split("$arguments = @(", 1)[1].split("\n    )", 1)[0]
    args = []
    for line in block.splitlines():
        line = line.strip().rstrip(",")
        if not line:
            continue
        found = TOKEN.findall(line)
        if ", ".join(f'"{a}"' if a else b for a, b in found) != line:
            raise ValueError(f"launcher argument line not understood: {line!r}")
        args += ["kvm" if b else a for a, b in found]
    for flag, value in {"-accel": "kvm", "-display": "none", "-serial": f"file:{serial}"}.items():
        if args.count(flag) != 1:
            raise ValueError(f"launcher must pass {flag} exactly once")
        args[args.index(flag) + 1] = value
    return args + ["-qmp", f"unix:{qmp_socket},server=on,wait=off"]


def core_busy(cores: list[int]) -> tuple[int, int]:
    busy = total = 0
    for line in Path("/proc/stat").read_text().splitlines():
        name, *fields = line.split()
        if name.startswith("cpu") and name[3:].isdigit() and int(name[3:]) in cores:
            ticks = list(map(int, fields[:8]))
            total += sum(ticks)
            busy += sum(ticks) - ticks[3] - ticks[4]
    return busy, total


def process_usage(pid: int) -> dict:
    status = dict(line.split(":", 1) for line in Path(f"/proc/{pid}/status").read_text().splitlines())
    fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    return {"vm_rss_kib": int(status["VmRSS"].split()[0]), "vm_hwm_kib": int(status["VmHWM"].split()[0]),
            "cpu_ticks": int(fields[11]) + int(fields[12])}


def boot(index: int, bundle: Path, qemu: str, script: str, cores: list[int], cold: dict, stop: str,
         env: dict) -> dict:
    serial = f"state/serial-{index:03d}.txt"
    socket_path = bundle.parent / f"q{index}.sock"
    volume = bundle / "state" / "volume.img"
    before = volume.read_bytes()
    record = {"boot": index, "stop": stop, "passed": False}
    busy0, total0 = core_busy(cores)
    start = time.monotonic()
    deadline = start + cold["boot_timeout_s"] + cold["stop"]["stop_timeout_s"] + 10
    with open(bundle / "state" / f"qemu-{index:03d}.log", "xb") as log:
        process = subprocess.Popen(
            ["taskset", "-c", ",".join(map(str, cores)), qemu,
             *launcher_args(script, serial, str(socket_path))],
            cwd=bundle, env=env, stdin=subprocess.DEVNULL, stdout=log, stderr=log)
    control = None
    try:
        control = Qmp(socket_path, deadline, process)
        while True:
            raw = (bundle / serial).read_bytes() if (bundle / serial).exists() else b""
            bad = [m.decode() for m in FAILURES if m in raw]
            if bad:
                raise RuntimeError(f"guest failure marker {bad[0]!r}")
            if READY.search(raw):
                record["ready_s"] = round(time.monotonic() - start, 3)
                break
            if process.poll() is not None or time.monotonic() - start > cold["boot_timeout_s"]:
                raise TimeoutError("no ready marker within boot_timeout_s")
            time.sleep(0.02)
        busy1, total1 = core_busy(cores)
        usage = process_usage(process.pid)
        foreign = (busy1 - busy0 - usage["cpu_ticks"]) / max(1, total1 - total0)
        record.update(usage, foreign_load=round(max(0.0, foreign), 4), loadavg=os.getloadavg())
        frame = bundle / "state" / f"frame-{index:03d}.ppm"
        control.command("screendump", {"filename": str(frame)})
        _, _, pixels = ppm(frame.read_bytes())
        if pixels == pixels[:3] * (len(pixels) // 3):
            raise RuntimeError("ready frame is a single colour")
        record["frame_sha256"] = sha256(frame)
        frame.unlink()  # the hash is the evidence; 100 raw frames add nothing
        stopped = time.monotonic()
        control.command(*STOP[stop])
        record["raw_exit"] = process.wait(timeout=cold["stop"]["stop_timeout_s"])
        record["stop_s"] = round(time.monotonic() - stopped, 3)
        if record["raw_exit"] != 0:
            raise RuntimeError(f"QEMU raw exit {record['raw_exit']}")
        after = volume.read_bytes()
        if after != before:
            raise RuntimeError("volume changed across a cold boot without user input")
        volume_disk.analyse(after)
        if record["foreign_load"] > cold["isolation"]["foreign_load_max"]:
            raise RuntimeError("isolation limit exceeded: series invalid, rerun without the parallel run")
        record["passed"] = True
    except Exception as error:
        record["failure"] = f"{type(error).__name__}: {error}"
    finally:
        if control is not None:
            control.close()
        if process.poll() is None:
            process.kill()
            process.wait(timeout=10)
        socket_path.unlink(missing_ok=True)
        if (bundle / serial).exists():
            record["serial_sha256"] = sha256(bundle / serial)
    return record


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--zip", type=Path, required=True)
    parser.add_argument("--budget", type=Path,
                        default=ROOT / "docs/verification/fr-r02-budget-20261209/BUDGET.json")
    parser.add_argument("--count", type=int)
    parser.add_argument("--cores", required=True, help="comma-separated host cores for this VM only")
    parser.add_argument("--stop", choices=tuple(STOP), required=True,
                        help="key: product shutdown (needs K #1015); quit: host stop when the image has none")
    parser.add_argument("--label", required=True, help="candidate label such as C3; 'dev' marks a non-measured run")
    options = parser.parse_args()
    budget = json.loads(options.budget.read_text("utf-8"))
    cold = budget["cold_starts"]
    count = options.count or cold["count"]
    cores = [int(c) for c in options.cores.split(",")]
    env = environment()
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if not qemu:
        raise RuntimeError("qemu-system-x86_64 not found")
    out = BUILD / "run" / f"fr-r02-cold-{options.label}-{uuid.uuid4().hex[:8]}"
    bundle = out / "bundle"
    bundle.mkdir(parents=True)
    with zipfile.ZipFile(options.zip) as archive:
        archive.extractall(bundle)
    manifest = json.loads((bundle / "manifest.json").read_text("utf-8"))
    for name, entry in manifest["files"].items():
        if sha256(bundle / name) != entry["sha256"]:
            raise ValueError(f"bundle file {name} does not match its manifest")
    (bundle / "state").mkdir()
    shutil.copy2(bundle / "OVMF_VARS.template.fd", bundle / "state" / "OVMF_VARS.fd")
    shutil.copy2(bundle / "volume.empty.img", bundle / "state" / "volume.img")
    script = next(bundle.glob("Start-*.ps1")).read_text("utf-8")
    report = {"label": options.label, "measured": options.label != "dev" and count == cold["count"],
              "zip": options.zip.name, "zip_sha256": sha256(options.zip),
              "budget_sha256": sha256(options.budget), "source_commit": manifest["source_commit"],
              "kernel_feature": manifest["kernel_feature"],
              "qemu": subprocess.check_output([qemu, "--version"], text=True).splitlines()[0],
              "cores": cores, "stop": options.stop, "count": count,
              "command": launcher_args(script, "state/serial-NNN.txt", "<private socket>"),
              "scope": budget["scope"], "boots": []}
    print(f"FR-R02 cold starts {options.label}: {count} boots, report {out / 'report.json'}", flush=True)
    for index in range(1, count + 1):
        record = boot(index, bundle, qemu, script, cores, cold, options.stop, env)
        report["boots"].append(record)
        save_json(out / "report.json", report)
        if not record["passed"]:
            break
    ready = [b["ready_s"] for b in report["boots"] if b["passed"]]
    passed = len(ready) == count and nearest_rank(ready, 95) <= cold["ready_p95_max_s"]
    report.update(passes=len(ready), passed=passed,
                  ready_p50_s=nearest_rank(ready, 50) if ready else None,
                  ready_p95_s=nearest_rank(ready, 95) if ready else None,
                  ready_max_s=max(ready, default=None))
    save_json(out / "report.json", report)
    print(f"FR-R02 cold starts {options.label}: {'PASS' if passed else 'FAIL'} {len(ready)}/{count} "
          f"p50={report['ready_p50_s']} p95={report['ready_p95_s']} measured={report['measured']}")
    return 0 if passed else 1


if __name__ == "__main__":
    raise SystemExit(main())
