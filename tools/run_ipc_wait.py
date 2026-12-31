#!/usr/bin/env python3
"""Build and run real CPL3 IPC queue/deadline/idle acceptance in disposable QEMU."""
from __future__ import annotations

import argparse
import json
import re

from build import build
from common import BUILD, ROOT, save_json, source_hash
from run import run_guest

FEATURE = "native-ipc-wait"
FAULT = "test-ipc-wait-authority-change"
WAIT = ROOT / "kernel/src/m2/m3/wait.rs"
MARKERS = (
    "M2:PASS",
    "IPCWAIT:MANIFEST:PASS",
    "IPCWAIT:REVOKED_FULL_QUEUE:PASS",
    "IPCWAIT:NATIVE:PASS",
    "IPCWAIT:CLEANUP:PASS",
    "IPCWAIT:PASS",
    "M1:PASS",
)


def evaluate(stdout: str) -> dict[str, int]:
    result = {}
    for name in ("BLOCKED", "WAKE_READY", "WAKE_TIMEOUT", "WAKE_ERROR", "IDLE_IRQS"):
        matches = re.findall(rf"^IPCWAIT:{name}:([0-9]{{20}})$", stdout, re.M)
        if len(matches) != 1:
            raise ValueError(f"expected exactly one native {name} counter")
        result[name] = int(matches[0])
    for name in ("BLOCKED", "WAKE_READY", "WAKE_TIMEOUT", "WAKE_ERROR", "IDLE_IRQS"):
        if result[name] == 0:
            raise ValueError(f"native {name} was not exercised")
    masks = re.findall(r"^IPCWAIT:PHASE_MASK:([0-9]{20})$", stdout, re.M)
    if [int(mask) for mask in masks] != [0x3f, 0x3c]:
        raise ValueError("native role phase coverage is incomplete or duplicated")
    for marker in MARKERS:
        if stdout.splitlines().count(marker) != 1:
            raise ValueError(f"expected exactly one {marker}")
    return result


def run() -> dict:
    destination = BUILD / "ipc-wait-report.json"
    frozen = source_hash()
    report = {
        "schema_version": 1,
        "passed": False,
        "feature": FEATURE,
        "source_sha256": frozen,
        "scope": "two CPL3 processes, bounded queue waits and PIT idle; not GUI or release acceptance",
    }
    save_json(destination, report)
    try:
        manifest = build(None, FEATURE, FEATURE)
        if (manifest.get("kernel_feature") != FEATURE
                or manifest.get("source_sha256") != frozen or source_hash() != frozen):
            raise ValueError("native wait build profile/source changed")
        guest = run_guest(
            FEATURE, required_markers=MARKERS,
            forbidden_markers=("IPCWAIT:FAIL:", "PANIC", "M3:FAIL:"),
            expected_kernel_sha256=manifest["kernel"]["sha256"],
            expected_loader_sha256=manifest["loader"]["sha256"],
        )
        report["guest"] = guest
        if not guest["passed"]:
            raise ValueError("native wait guest failed; inspect retained serial/stderr")
        report["observed"] = evaluate(guest["stdout"])
        if source_hash() != frozen:
            raise ValueError("source changed during native wait execution")
        report["passed"] = True
    except Exception as error:
        report["error"] = f"{type(error).__name__}: {error}"
        save_json(destination, report)
        raise
    save_json(destination, report)
    return report


def comparison_line(source: str) -> int:
    """The line of the assertion that compares the complete state after a wait."""
    found = [number for number, line in enumerate(source.splitlines(), 1)
             if line.strip() == "assert!(" and "IPC wait registration changed authority/queue state"
             in "".join(source.splitlines()[number:number + 3])]
    if len(found) != 1:
        raise ValueError("expected exactly one comparison of the state after a wait")
    return found[0]


def run_fault() -> dict:
    """A wait that changes the state must stop the kernel at the comparison, and nowhere else."""
    line = comparison_line(WAIT.read_text(encoding="utf-8"))
    manifest = build(None, FAULT, FAULT)
    guest = run_guest(
        FAULT, expected_exit=35, forbidden_markers=("IPCWAIT:PASS", "IPCWAIT:NATIVE:PASS"),
        required_markers=("M2:PASS", "IPCWAIT:MANIFEST:PASS", f"M2:PANIC_LINE:{line:010d}", "M1:FAIL:KERNEL_PANIC"),
        expected_kernel_sha256=manifest["kernel"]["sha256"],
        expected_loader_sha256=manifest["loader"]["sha256"])
    report = {"schema_version": 1, "feature": FAULT, "source_sha256": source_hash(),
              "line": line, "guest": guest, "passed": guest["passed"]}
    save_json(BUILD / "ipc-wait-fault-report.json", report)
    if not guest["passed"]:
        raise ValueError("the comparison missed the planted change; inspect retained serial/stderr")
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fault", action="store_true", help="run the build with the planted change")
    print(json.dumps((run_fault if parser.parse_args().fault else run)(), sort_keys=True))
