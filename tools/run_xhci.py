#!/usr/bin/env python3
"""Verify that an IOMMU contains the USB controller, with VT-d and with an AMD IOMMU, and that nothing runs without one."""
from __future__ import annotations

import argparse
import json

from common import BUILD, save_json, sha256, source_hash
from run import is_success, run_guest

FEATURES = {"no-dmar": "test-xhci-no-dmar", "fault": "test-xhci-dma-fault", "readonly": "test-xhci-readonly-fault",
            "amd-fault": "test-xhci-dma-fault", "amd-readonly": "test-xhci-readonly-fault",
            "port": "test-xhci-dma-fault", "switch": "test-xhci-dma-fault",
            "old-bridge": "test-xhci-dma-fault", "beside": "test-xhci-dma-fault",
            "amd-port": "test-xhci-dma-fault", "amd-switch": "test-xhci-dma-fault",
            "amd-old-bridge": "test-xhci-dma-fault"}
# Behind these bridges the kernel does not start the controller.
REFUSED = ("old-bridge", "beside", "amd-old-bridge")
AMD = tuple(case for case in FEATURES if case.startswith("amd-"))
BOOT = ("BOOT:EBS_OK", "KERNEL:ENTRY", "BOOTINFO:OK", "KS-01:PASS", "KS-02:PASS")
START = ("XHCI:BEGIN", "XHCI:REGISTERS:REFUSED", "XHCI:PAGING:PASS", "XHCI:DOMAIN:PASS", "XHCI:BUS_MASTER:CONTAINED")
# The two cases with the Intel table use both depths of the page tables.
CLOSED = "IOMMU:INTERRUPTS:CLOSED"
THREE = (CLOSED, "IOMMU:LEVELS:0000000000000003")
LEVELS = {"fault": THREE, "readonly": (CLOSED, "IOMMU:LEVELS:0000000000000004"), "port": THREE, "switch": THREE}
END = ("XHCI:GUARD:UNCHANGED", "XHCI:QUIESCE:PASS", "XHCI:PAGES:RETAINED", "XHCI:PASS")


def markers(case: str) -> tuple[str, ...]:
    if case not in FEATURES:
        raise ValueError("Unknown xHCI gate case")
    if case == "no-dmar":
        return ("XHCI:BEGIN", "XHCI:NO_DMAR:BUS_MASTER_BLOCKED", "XHCI:PASS")
    if case in REFUSED:
        return ("XHCI:BEGIN", "XHCI:BRIDGE:BUS_MASTER_BLOCKED", "XHCI:PASS")
    # QEMU 11.2 records a fault behind an AMD IOMMU with bus 0, so behind a bridge it is not of the controller.
    fault = "NOT_RECORDED" if case in ("amd-port", "amd-switch") else "WRITE_DENIED"
    return (*START, f"XHCI:DMA_FAULT:{fault}", *END)


def evaluate(case: str, stdout: str, raw_exit: int | None, timed_out: bool) -> dict:
    expected = markers(case)
    if not is_success(raw_exit, stdout, timed_out, required_markers=BOOT + expected,
                      forbidden_markers=("FAIL", "PANIC")):
        raise ValueError("xHCI native boot/result/exit assertions failed")
    lines = stdout.splitlines()
    if any(lines.count(marker) != 1 for marker in BOOT):
        raise ValueError("Repeated or absent native boot marker")
    observed = tuple(line for line in lines if line.startswith("XHCI:"))
    if observed != expected:
        raise ValueError("Wrong case, duplicate, unknown or reordered xHCI evidence")
    if (case not in (*AMD, "no-dmar")) == ("ACPI:UNAVAILABLE:NO_DMAR" in lines):
        raise ValueError("The case ran with the wrong IOMMU table")
    if tuple(line for line in lines if line.startswith(("IOMMU:LEVELS:", "IOMMU:INTERRUPTS:"))) != LEVELS.get(case, ()):
        raise ValueError("Wrong depth of the page tables, or interrupts are not refused")
    # The controller itself reports that it was stopped (error 7 of the driver).
    if (case in ("amd-port", "amd-switch")) != ("USB:STOPPED:0000000000000007" in lines):
        raise ValueError("The controller was not stopped in the expected way")
    return {"markers": list(expected), "dma": case not in (*REFUSED, "no-dmar")}


def run_case(case: str) -> dict:
    destination = BUILD / f"xhci-{case}-report.json"
    destination.unlink(missing_ok=True)
    frozen = source_hash()
    manifest_path = BUILD / "manifest.json"
    manifest_hash = sha256(manifest_path)
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    if (manifest.get("kernel_feature") != FEATURES[case]
            or manifest.get("loader_feature") is not None
            or manifest.get("source_fingerprint_version") != 3
            or manifest.get("source_sha256") != frozen):
        raise ValueError(f"Build the current {FEATURES[case]} profile first")
    report = {"schema_version": 1, "case": case, "passed": False,
              "source_sha256": frozen, "source_fingerprint_version": 3,
              "manifest_sha256": manifest_hash,
              "scope": "QEMU containment of the first event page of the controller; no physical acceptance"}
    save_json(destination, report)
    guest = run_guest("xhci-" + case, timeout=60, required_markers=BOOT + markers(case),
                      forbidden_markers=("FAIL", "PANIC"), xhci_case=case,
                      expected_kernel_sha256=manifest["kernel"]["sha256"],
                      expected_loader_sha256=manifest["loader"]["sha256"])
    report["guest"] = guest
    save_json(destination, report)
    report["observed"] = evaluate(case, guest["stdout"], guest["raw_qemu_exit"], guest["timed_out"])
    if (not guest.get("passed") or not guest.get("artifact_binding_passed")
            or guest.get("source_sha256") != frozen or source_hash() != frozen
            or sha256(manifest_path) != manifest_hash):
        raise ValueError("xHCI source, manifest or executed artifact changed during verification")
    report["passed"] = True
    save_json(destination, report)
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--case", choices=FEATURES, required=True)
    args = parser.parse_args()
    run_case(args.case)
