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
            "amd-port": "test-xhci-dma-fault"}
# Behind these bridges the kernel does not start the controller.
REFUSED = ("old-bridge", "beside", "amd-port")
AMD = tuple(case for case in FEATURES if case.startswith("amd-"))
BOOT = ("BOOT:EBS_OK", "KERNEL:ENTRY", "BOOTINFO:OK", "KS-01:PASS", "KS-02:PASS")
START = ("XHCI:BEGIN", "XHCI:REGISTERS:REFUSED", "XHCI:PAGING:PASS", "XHCI:DOMAIN:PASS", "XHCI:BUS_MASTER:CONTAINED")
# The two cases with the Intel table use both depths of the page tables.
THREE = ("IOMMU:LEVELS:0000000000000003",)
LEVELS = {"fault": THREE, "readonly": ("IOMMU:LEVELS:0000000000000004",), "port": THREE, "switch": THREE}
END = ("XHCI:GUARD:UNCHANGED", "XHCI:QUIESCE:PASS", "XHCI:PAGES:RETAINED", "XHCI:PASS")


def bridges(case: str) -> tuple[list[str], str]:
    """The devices above the controller, and its own place."""
    port = ["-device", "pcie-root-port,id=above,chassis=1,addr=0x5"]
    if case in ("port", "amd-port"):
        return port, "bus=above"
    if case == "switch":
        return [*port, "-device", "x3130-upstream,id=up,bus=above",
                "-device", "xio3130-downstream,id=down,bus=up,chassis=2"], "bus=down"
    if case == "old-bridge":
        return [*port, "-device", "pcie-pci-bridge,id=old,bus=above"], "bus=old,addr=0x1"
    if case == "beside":
        # Another function of the same device: it has the same way to memory.
        return ([*port, "-device", "virtio-rng-pci,bus=above,addr=0x0.0x1"],
                "bus=above,addr=0x0.0x0,multifunction=on")
    return [], "bus=pcie.0,addr=0x5"


def markers(case: str) -> tuple[str, ...]:
    if case not in FEATURES:
        raise ValueError("Unknown xHCI gate case")
    if case == "no-dmar":
        return ("XHCI:BEGIN", "XHCI:NO_DMAR:BUS_MASTER_BLOCKED", "XHCI:PASS")
    if case in REFUSED:
        return ("XHCI:BEGIN", "XHCI:BRIDGE:BUS_MASTER_BLOCKED", "XHCI:PASS")
    return (*START, "XHCI:DMA_FAULT:WRITE_DENIED", *END)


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
    if tuple(line for line in lines if line.startswith("IOMMU:LEVELS:")) != LEVELS.get(case, ()):
        raise ValueError("Wrong depth of the page tables")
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
