#!/usr/bin/env python3
"""FR-R02 cold-start series on the packaged product bundle (R).

Refuses any ZIP but the recorded candidate digest, requires its manifest to hash
every extracted file and boots it repeatedly under KVM with the bundle launcher's
own allowlisted, bundle-confined machine arguments, one persistent state and the
launcher's firmware-store housekeeping (VarStore.ps1, #1072) before each boot.
Every boot is judged against the frozen budget file
(docs/verification/fr-r02-budget-20261209/BUDGET.json); the first failing boot
ends the series. Resource logs are host-side only; the guest readout follows K's
contract. The report binds the verdict to the exact ZIP and source commit only.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
from pathlib import Path, PurePosixPath
import re
import shutil
import subprocess
import time
import uuid
import zipfile

from common import BUILD, ROOT, environment, save_json, sha256
from run_graphics import Qmp, ppm
from run_materiaal_cold import LEGACY_SEABIOS, OVMF_ONLY, PRODUCT_LOADERS, VGA_DEVICE, bundle_firmware
import volume_disk
from run_window_session import check_keylock_shutdown
from run_window_session_net import NETWORK, apps_ready

APPS = "native-window-session-apps"
NET = "native-window-session-net"
PLAIN = "native-window-session"
BUDGET = ROOT / "docs/verification/fr-r02-budget-20261209/BUDGET.json"


FAILURES = (b"WINDOW:FAIL:", b"PANIC", b":FAIL", b"\0")
TOKEN = re.compile(r'"([^"$`]*)"|(\$acceleratorArgument)')
# K, 9 Dec: the product shutdown (Afsluiten, CONTROL [9]) is F10; the kernel has no power-button path.
STOP = {"key": ("send-key", {"keys": [{"type": "qcode", "data": "f10"}]}), "quit": ("quit", None)}
# The launcher's QEMU options (#1087). Only these keys may name a file, and only inside the bundle.
OPTIONS = {"-L", "-machine", "-accel", "-cpu", "-smp", "-m", "-display", "-monitor", "-serial", "-nic",
           "-device", "-object", "-drive"}
FLAGS = {"-nodefaults", "-no-reboot"}
PATH_KEYS = {"file", "romfile"}
REPLACED = {"-accel", "-display", "-serial"}
# Pin the base array independently of the bundle. Network profiles append
# the reviewed NETWORK array only after the launcher itself has matched.
PINNED_VALUES = {
    "-nic": {"none"},
    "-object": {"rng-builtin,id=rng0"},
    "-device": {
        VGA_DEVICE[OVMF_ONLY],
        "virtio-rng-pci,rng=rng0,id=rng,addr=0x6,disable-legacy=on,max-bytes=1048576,period=1000",
        "virtio-blk-pci,drive=volume,id=volblk,addr=0x5,disable-legacy=on,num-queues=1,queue-size=8,serial=NOS-SYSTEM-TEST",
    },
}


# The reviewed network launcher of the last SeaBIOS-format bundle (Start-BaryonOS.ps1 at 3324e9a6c).
# Pre-change candidates such as C6 carry it; it is evaluated locally and never shipped again.
LEGACY_LAUNCHER_SHA256 = "5287befcb67838dde132b9b6c38a1356adeff4c2c1ea1787af24d37ca3dacd0d"


def pinned_values(firmware: str) -> dict[str, set[str]]:
    """The base pins with the VGA device of the bundle's own firmware format."""
    if firmware not in VGA_DEVICE:
        raise ValueError("unknown bundle firmware format")
    devices = (PINNED_VALUES["-device"] - {VGA_DEVICE[OVMF_ONLY]}) | {VGA_DEVICE[firmware]}
    return {**PINNED_VALUES, "-device": devices}


def ready(raw: bytes, feature: str) -> bool:
    """Require the final complete init snapshot for the selected profile."""
    if feature not in (PLAIN, NET, APPS):
        raise ValueError("not a supported product profile")
    lines = raw.split(b"\n")[:-1]
    begin, end = b"WINDOW:INIT:SNAPSHOT:BEGIN", b"WINDOW:INIT:SNAPSHOT:END"
    if lines.count(b"KERNEL:ENTRY") != 1 or begin not in lines or lines.index(b"KERNEL:ENTRY") > lines.index(begin):
        return False
    if feature == APPS:
        return apps_ready(raw)
    final = lines[len(lines) - lines[::-1].index(begin):]
    if final.count(end) != 1:
        return False
    masks = [line for line in final[:final.index(end)] if line.startswith(b"WINDOW:INITMASK:")]
    return masks == [b"WINDOW:INITMASK:00000000000000000031"]


def failure_marker(raw: bytes) -> str | None:
    # The product permits a reset. Never count the next kernel as a retry-free boot.
    if raw.splitlines().count(b"KERNEL:ENTRY") > 1:
        return "repeated KERNEL:ENTRY"
    return next((m.decode() for m in FAILURES if m in raw), None)


def confined(path: str) -> bool:
    """A relative path inside the bundle; the launcher's only prefix is fat: for the ESP folder."""
    path = path.removeprefix("fat:")
    parts = PurePosixPath(path).parts
    return bool(parts) and not any(c in path for c in ":\\~") and not path.startswith("/") and ".." not in parts


def check_options(args: list[str], firmware: str = OVMF_ONLY) -> None:
    """Allowlisted options; a value that could name a host path must be a bundle path under a path key."""
    pins = pinned_values(firmware)
    required = {(flag, value) for flag in ("-object", "-device") for value in pins[flag]}
    index = 0
    while index < len(args):
        flag = args[index]
        if flag in FLAGS:
            index += 1
            continue
        if flag not in OPTIONS or index + 1 == len(args):
            raise ValueError(f"launcher option {flag!r} is not allowed")
        value = args[index + 1]
        if flag in pins and value not in pins[flag]:
            raise ValueError(f"unreviewed launcher value for {flag}")
        if flag in ("-object", "-device"):
            if (flag, value) not in required:
                raise ValueError(f"duplicate base launcher entry for {flag}")
            required.remove((flag, value))
        for part in [] if flag in REPLACED else value.split(","):
            key, equals, target = part.partition("=")
            if equals and not re.fullmatch(r"[A-Za-z][A-Za-z0-9_-]*", key):
                raise ValueError(f"invalid launcher key for {flag}")
            if flag == "-drive" and not equals:
                raise ValueError(f"launcher -drive part {part!r} has no key")
            if any(c in (target if equals else key) for c in "/\\:~") or ".." in part:
                if not (equals and key in PATH_KEYS and confined(target)):
                    raise ValueError(f"launcher {flag} {value!r} reaches outside the bundle")
        index += 2
    if required:
        raise ValueError("missing base launcher device or object")


def check_bundle(bundle: Path, manifest: dict) -> str:
    """Every extracted file is a manifest entry with its hash; returns the one launcher script."""
    files = {p.relative_to(bundle).as_posix() for p in bundle.rglob("*") if p.is_file()} - {"manifest.json"}
    if files != set(manifest["files"]):
        raise ValueError(f"bundle files and manifest differ: {sorted(files ^ set(manifest['files']))}")
    for name, entry in manifest["files"].items():
        if sha256(bundle / name) != entry["sha256"]:
            raise ValueError(f"bundle file {name} does not match its manifest")
    launchers = [name for name in files if re.fullmatch(r"Start-[^/]*\.ps1", name)]
    if len(launchers) != 1:
        raise ValueError(f"bundle must hold exactly one Start-*.ps1 launcher, found {sorted(launchers)}")
    return (bundle / launchers[0]).read_text("utf-8")


def tidy_store(pwsh: str, bundle: Path) -> dict:
    """The bundle's own VarStore.ps1 on the persistent store, as its launcher runs it before a start (#1072)."""
    command = (". ./VarStore.ps1; Update-BaryonOSVarStore -Path state/OVMF_VARS.fd "
               "-Template OVMF_VARS.template.fd | ConvertTo-Json -Compress")
    output = subprocess.run([pwsh, "-NoProfile", "-NonInteractive", "-Command", command], cwd=bundle,
                            check=True, capture_output=True, text=True, timeout=120).stdout
    return json.loads(output)


def series_passed(ready: list[float], count: int, cold: dict) -> bool:
    """Only the frozen budget's full count can pass (#1087)."""
    return count == cold["count"] and len(ready) == count and nearest_rank(ready, 95) <= cold["ready_p95_max_s"]


def measured(label: str, count: int, stop: str, cold: dict) -> bool:
    """Evidence needs a named candidate, the frozen count and the product shutdown; quit is a host stop (#1087)."""
    return label in cold["candidates"] and count == cold["count"] and stop == "key"


def nearest_rank(values: list[float], percent: int) -> float:
    ordered = sorted(values)
    return ordered[max(0, math.ceil(percent / 100 * len(ordered)) - 1)]


def launcher_args(script: str, serial: str, qmp_socket: str, feature: str = PLAIN,
                  firmware: str = OVMF_ONLY) -> list[str]:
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
    check_options(args, firmware)
    for flag, value in {"-accel": "kvm", "-display": "none", "-serial": f"file:{serial}"}.items():
        if args.count(flag) != 1:
            raise ValueError(f"launcher must pass {flag} exactly once")
        args[args.index(flag) + 1] = value
    # The PowerShell launcher appends these devices after the base array.
    # Only the reviewed launcher can select a network backend.
    if feature in (NET, APPS):
        reviewed = (script == (ROOT / "tools/windows-qemu/Start-BaryonOS.ps1").read_text("utf-8")
                    if firmware == OVMF_ONLY else
                    hashlib.sha256(script.encode("utf-8")).hexdigest() == LEGACY_LAUNCHER_SHA256)
        if not reviewed:
            raise ValueError("unreviewed network launcher")
        args += NETWORK
    elif feature != PLAIN:
        raise ValueError("unsupported product profile")
    elif 'if ($network)' in script:
        args += ["-nic", "none"]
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
         env: dict, feature: str = PLAIN, firmware: str = OVMF_ONLY) -> dict:
    serial = f"state/serial-{index:03d}.txt"
    socket_path = bundle.parent / f"q{index}.sock"
    volume = bundle / "state" / "volume.img"
    before = volume.read_bytes()
    record = {"boot": index, "stop": stop, "passed": False}
    busy0, total0 = core_busy(cores)
    start = time.monotonic()
    deadline = start + cold["boot_timeout_s"]
    with open(bundle / "state" / f"qemu-{index:03d}.log", "xb") as log:
        process = subprocess.Popen(
            [*(["unshare", "--user", "--map-root-user", "--net", "--"] if feature in (NET, APPS) else []),
             "taskset", "-c", ",".join(map(str, cores)), qemu,
             *launcher_args(script, serial, str(socket_path), feature, firmware)],
            cwd=bundle, env=env, stdin=subprocess.DEVNULL, stdout=log, stderr=log)
    control = None
    try:
        control = Qmp(socket_path, deadline, process)
        while True:
            raw = (bundle / serial).read_bytes() if (bundle / serial).exists() else b""
            if bad := failure_marker(raw):
                raise RuntimeError(f"guest failure marker {bad!r}")
            if (status := process.poll()) is not None:
                record["raw_exit"] = status
                raise RuntimeError(f"QEMU exited before readiness (status {status})")
            if ready(raw, feature):
                elapsed = time.monotonic() - start
                record["ready_s"] = round(elapsed, 3)
                if elapsed > cold["boot_timeout_s"]:
                    raise TimeoutError("ready marker seen only after boot_timeout_s")
                break
            if time.monotonic() - start > cold["boot_timeout_s"]:
                raise TimeoutError("no ready marker within boot_timeout_s")
            time.sleep(0.02)
        busy1, total1 = core_busy(cores)
        usage = process_usage(process.pid)
        foreign = (busy1 - busy0 - usage["cpu_ticks"]) / max(1, total1 - total0)
        record.update(usage, foreign_load=round(max(0.0, foreign), 4), loadavg=os.getloadavg())
        control.deadline = time.monotonic() + 10
        frame = bundle / "state" / f"frame-{index:03d}.ppm"
        control.command("screendump", {"filename": str(frame)})
        _, _, pixels = ppm(frame.read_bytes())
        if pixels == pixels[:3] * (len(pixels) // 3):
            raise RuntimeError("ready frame is a single colour")
        record["frame_sha256"] = sha256(frame)
        frame.unlink()  # the hash is the evidence; 100 raw frames add nothing
        before_stop = (bundle / serial).read_bytes()
        if not ready(before_stop, feature):
            raise RuntimeError("guest lost readiness before the stop request")
        if b"POWER:S5:WRITE" in before_stop.splitlines():
            raise RuntimeError("guest shutdown began before the stop request")
        if feature == APPS and b"SYSTEM:LOCK:LOCKED" in before_stop.splitlines():
            raise RuntimeError("key erasure preceded the stop request")
        stopped = time.monotonic()
        control.deadline = stopped + cold["stop"]["stop_timeout_s"]
        control.command(*STOP[stop])
        remaining = control.deadline - time.monotonic()
        if remaining <= 0:
            raise TimeoutError("stop command exhausted stop_timeout_s")
        record["raw_exit"] = process.wait(timeout=remaining)
        finished = time.monotonic()
        record["stop_s"] = round(finished - stopped, 3)
        if finished > control.deadline:
            raise TimeoutError("guest exceeded stop_timeout_s")
        if record["raw_exit"] != 0:
            raise RuntimeError(f"QEMU raw exit {record['raw_exit']}")
        final = (bundle / serial).read_bytes()
        if bad := failure_marker(final):
            raise RuntimeError(f"guest failure marker {bad!r} after the ready marker")
        if stop == "key" and final.splitlines().count(b"POWER:S5:WRITE") != 1:
            raise RuntimeError("no unique guest S5 shutdown marker after F10")
        if feature == APPS and stop == "key":
            check_keylock_shutdown(final, record["raw_exit"], apps=True)
            record["keylock_shutdown"] = True
        after = volume.read_bytes()
        if after != before:
            raise RuntimeError("volume changed across a cold boot without user input")
        volume_disk.analyse(after, scope=volume_disk.scope_for(feature))
        if record["foreign_load"] > cold["isolation"]["foreign_load_max"]:
            raise RuntimeError("isolation limit exceeded: series invalid, rerun without the parallel run")
        record["passed"] = True
    except Exception as error:
        record["failure"] = f"{type(error).__name__}: {error}"
    finally:
        if control is not None:
            control.close()
        if (status := process.poll()) is not None:
            record.setdefault("raw_exit", status)
        else:
            process.kill()
            process.wait(timeout=10)
        socket_path.unlink(missing_ok=True)
        if (bundle / serial).exists():
            record["serial_sha256"] = sha256(bundle / serial)
    return record


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--zip", type=Path, required=True)
    parser.add_argument("--expected-zip-sha256", required=True,
                        help="the recorded candidate digest; any other ZIP is refused before extraction")
    parser.add_argument("--budget", type=Path,
                        default=BUDGET)
    parser.add_argument("--count", type=int, help="fewer boots for a dev check; such a run never passes")
    parser.add_argument("--cores", required=True, help="comma-separated host cores for this VM only")
    parser.add_argument("--stop", choices=tuple(STOP), required=True,
                        help="key: product shutdown (needs K #1015); quit: host stop, never measured")
    parser.add_argument("--label", required=True, help="candidate label such as C3; 'dev' marks a non-measured run")
    options = parser.parse_args()
    if options.label != "dev" and sha256(options.budget) != sha256(BUDGET):
        parser.error("measured runs require the frozen budget")
    budget = json.loads(options.budget.read_text("utf-8"))
    cold = budget["cold_starts"]
    count = cold["count"] if options.count is None else options.count
    if options.label not in ["dev", *cold["candidates"]] or not 1 <= count <= cold["count"]:
        parser.error("use dev or a frozen candidate label and a positive bounded boot count")
    cores = [int(c) for c in options.cores.split(",")]
    if not set(cores) <= os.sched_getaffinity(0) or len(cores) != len(set(cores)):
        parser.error("select distinct available cores")
    env = environment()
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if not qemu:
        raise RuntimeError("qemu-system-x86_64 not found")
    zip_sha256 = sha256(options.zip)
    if zip_sha256 != options.expected_zip_sha256.lower():
        raise ValueError(f"ZIP sha256 {zip_sha256} is not the expected candidate digest")
    out = BUILD / "run" / f"fr-r02-cold-{options.label}-{uuid.uuid4().hex[:8]}"
    bundle = out / "bundle"
    bundle.mkdir(parents=True)
    with zipfile.ZipFile(options.zip) as archive:
        archive.extractall(bundle)
    manifest = json.loads((bundle / "manifest.json").read_text("utf-8"))
    script = check_bundle(bundle, manifest)
    firmware = bundle_firmware(manifest["files"])
    feature = manifest["kernel_feature"]
    if feature not in (PLAIN, NET, APPS) or manifest.get("loader_feature") not in PRODUCT_LOADERS.get(feature, ("desktop-mode",)):
        raise ValueError("probe or non-product profile")
    session = manifest.get("session", {})
    if feature == APPS and (session.get("app_count"), session.get("initial_processes")) != (5, 12):
        raise ValueError("five-app profile and process inventory differ")
    if feature == APPS and options.label != "dev":
        raise ValueError("the frozen ready mask of 31 does not cover the eight-role profile")
    pwsh = None
    if "Update-BaryonOSVarStore" in script:
        reviewed = ROOT / "tools/windows-qemu/VarStore.ps1"
        if not reviewed.is_file() or sha256(reviewed) != sha256(bundle / "VarStore.ps1"):
            raise ValueError("unreviewed firmware helper")
        pwsh = shutil.which("pwsh", path=env["PATH"])
        if not pwsh:
            raise RuntimeError("the launcher tidies its firmware store with VarStore.ps1; pwsh is required")
    (bundle / "state").mkdir()
    shutil.copy2(bundle / "OVMF_VARS.template.fd", bundle / "state" / "OVMF_VARS.fd")
    shutil.copy2(bundle / "volume.empty.img", bundle / "state" / "volume.img")
    report = {"label": options.label,
              "measured": measured(options.label, count, options.stop, cold),
              "zip": options.zip.name, "zip_sha256": zip_sha256,
              "budget_sha256": sha256(options.budget), "source_commit": manifest["source_commit"],
              "kernel_feature": manifest["kernel_feature"],
              "qemu": subprocess.check_output([qemu, "--version"], text=True).splitlines()[0],
              "cores": cores, "stop": options.stop, "count": count,
              "bundle_firmware": firmware,
              "command": launcher_args(script, "state/serial-NNN.txt", "<private socket>", feature, firmware),
              "private_network_namespace": feature in (NET, APPS),
              "scope": budget["scope"], "boots": []}
    print(f"FR-R02 cold starts {options.label}: {count} boots, report {out / 'report.json'}", flush=True)
    for index in range(1, count + 1):
        record = {"boot": index, "passed": False}
        try:
            if pwsh:
                record["varstore"] = tidy_store(pwsh, bundle)
            record.update(boot(index, bundle, qemu, script, cores, cold, options.stop, env, feature, firmware))
        except Exception as error:
            record["failure"] = f"{type(error).__name__}: {error}"
        report["boots"].append(record)
        save_json(out / "report.json", report)
        if not record["passed"]:
            break
    ready = [b["ready_s"] for b in report["boots"] if b["passed"]]
    passed = report["measured"] and series_passed(ready, count, cold)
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
