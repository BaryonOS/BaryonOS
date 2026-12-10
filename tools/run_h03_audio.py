#!/usr/bin/env python3
"""Run the TEST-only H03-T3b audio ingress profiles (row 2 bootstrap, row 3 IPC, row 4 full receiver, row 5 AUDIO right)."""
from __future__ import annotations
import argparse
import json
from common import BUILD, save_json, source_hash, with_acpi_markers, without_acpi_diagnostics
from run import run_guest

BOOT = ("BOOT:EBS_OK", "KERNEL:ENTRY", "BOOTINFO:OK", "KS-01:PASS", "KS-02:PASS", "KS-03:PASS", "M2:PASS")
FEATURES = {"bootstrap": "test-h03-audio-bootstrap", "ipc": "test-h03-audio-ipc",
            "full": "test-h03-audio-full", "right": "test-h03-audio-right"}
IPC = (
    "H03:IPC:MANIFEST:PASS",
    "H03:IPC:BROKER:PASS",
    "H03:IPC:REFUSE:C0:L0:PASS",
    "H03:IPC:REFUSE:C0:L1:PASS",
    "H03:IPC:REFUSE:C1:L0:PASS",
    "H03:IPC:REFUSE:C1:L1:PASS",
    "H03:IPC:CE2_DERIVED:PASS",
    "H03:IPC:ORDINARY_TRANSFER:PASS",
    "H03:IPC:CE1_CLOSED:PASS",
    "H03:IPC:EXIT_REVOKED:PASS",
    "H03:IPC:CLEANUP:PASS",
    "H03:IPC:PASS",
)
FULL = (
    "H03:IPC:MANIFEST:PASS",
    "H03:IPC:BROKER:PASS",
    "H03:FULL:RECEIVER_TABLE:PASS",
    "H03:FULL:SATURATED:PASS",
    "H03:FULL:REFUSE_ON_FULL:PASS",
    "H03:FULL:CONTROL_PROGRESS:PASS",
    "H03:FULL:OTHER_CLIENT:PASS",
    "H03:FULL:DRAINED:PASS",
    "H03:FULL:RESUMED:PASS",
    "H03:IPC:CLEANUP:PASS",
    "H03:IPC:PASS",
)


# Row 5 issues the AUDIO right during the manifest, before the IPC census.
RIGHT = ("H03:RIGHT:ISSUE_ONCE:PASS",) + IPC[:-2] + (
    "H03:RIGHT:BROKER_STATUS:PASS",
    "H03:RIGHT:CLIENT_REFUSED:PASS",
    "H03:RIGHT:NO_DERIVE:PASS",
    "H03:RIGHT:NO_TRANSFER:PASS",
    "H03:RIGHT:EXIT_ENDED:PASS",
) + IPC[-2:]


def expected(case: str) -> tuple[str, ...]:
    return BOOT + ("H03:BOOTSTRAP:PASS",) + {"ipc": IPC, "full": FULL, "right": RIGHT}.get(case, ())


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--case", choices=tuple(FEATURES), required=True)
    args = parser.parse_args()
    feature = FEATURES[args.case]
    frozen = source_hash()
    manifest = json.loads((BUILD / "manifest.json").read_text())
    if manifest.get("kernel_feature") != feature or manifest.get("source_sha256") != frozen:
        raise ValueError("build the selected current H03 profile first")
    required = expected(args.case)
    guest = run_guest(
        "h03-audio-" + args.case,
        esp=BUILD / "esp",
        timeout=90,
        required_markers=with_acpi_markers(required),
        expected_exit=33,
        forbidden_markers=("FAIL", "PANIC", "DIAG"),
        expected_kernel_sha256=manifest["kernel"]["sha256"],
        expected_loader_sha256=manifest["loader"]["sha256"],
    )
    report = {
        "schema_version": 1,
        "case": args.case,
        "kernel_feature": feature,
        "source_fingerprint_version": 3,
        "source_sha256": frozen,
        "passed": False,
        "guest": guest,
    }
    try:
        if guest.get("passed") is not True or guest.get("raw_qemu_exit") != 33:
            raise ValueError("guest did not pass")
        lines = without_acpi_diagnostics(guest["stdout"]).splitlines()
        # Exact order: every marker once, nothing between or after them.
        if tuple(lines[lines.index(BOOT[0]):]) != required:
            raise ValueError("H03 evidence sequence mismatch")
        if source_hash() != frozen:
            raise ValueError("source changed during H03 run")
        report["passed"] = True
    except Exception as error:
        report["error"] = f"{type(error).__name__}: {error}"
    save_json(BUILD / f"h03-audio-{args.case}.json", report)
    print(f"H03 audio {args.case} accepted={report['passed']}")
    if "error" in report:
        print(report["error"])
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
