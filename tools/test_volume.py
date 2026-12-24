#!/usr/bin/env python3
"""Complete M6e/S06 gate: host tests, then fifty-five real QEMU invocations, each after its parent.

normal -> cold read-only recover (same image) -> S09 archive export into a
disjoint range of that image (volume mounted read-only) -> restore of only that
range on a fresh image, the same range with one damaged byte refused, and a
restore into a domain that already holds conflicting names and collections,
and an export into a target too small for the archive that must fail cleanly,
and the D6(a) ustar user export of that archive, read back with Python tarfile;
S09 test-only second disk at 00:06.0: export to it (disk 0 unchanged), an
absent and a too-small archive disk, a cold restore from that disk alone, the
wrong disk granted, and a power cut during an export over the older archive
followed by a cold verify that must report Corrupt;
reset-data (red control: the disk is reset between a write and its flush, the
upload must not be called saved, and the next one succeeds; the same for a
new name after a read); cut-data (real kill) -> cold
recover; cut-table (real kill) -> cold recover; cut-txn (real kill inside a
multi-object transaction) -> cold recover; corrupt image and foreign data refused;
S09 L2: install (INSTALL_COLLECTION, then INSTALL of one object with three
fixture versions, into never-used slots) -> cold read-only install-recover;
install-cut (real kill inside the INSTALL_COMMIT table write) -> cold
recover-cut, which must find the object never-used or fully installed;
S09 phase 3 on the device-1 disk: l2-export (writable source step, then a
v2 export) -> cold L2 restore without the source disk, a corrupt archive
refused, and the restored domain after a cold boot refusing a second restore;
l2-restore-cut (real kill inside an INSTALL_COMMIT of that restore) -> cold
recover-l2-cut, which must find every planned object fully installed or
never-used, exactly the commits before the cut, and refuse a second restore.
S09 O13 (N38), each on a fresh image with a fresh disk 1 of canaries:
o13-latch (a labelled, injected WRITE device error must latch the broker and
leave disk 1 untouched) and o13-latch-0x44 (syscall 0x44 calls and disk-1
WRITEs must match the expected event sequence; disk 1 holds only the
admitted WRITEs); o13-offline (reset failure and offline refusals latch before
holder death) and o13-kill (preparation failure followed by holder death with
a published, uncompleted WRITE).
S09 K5 on a fresh image with a fresh, read-only disk 1 of canaries: k5 (a
disk-1 READ admitted and completed while a disk-0 WRITE is held, disk-0
progress while a disk-1 READ is held until its timeout, and no disk-1
request admitted between that timeout and the acknowledged reset).
Every stage is bound to one frozen source fingerprint. The host test inputs
under tests/ fall outside that fingerprint, so they are frozen separately and
re-checked before the verdict.
S09 R5 on a blank disk-1 destination scope: dest-format, its red control,
the revoke and closed facility-loss boots, and dest-grant-once (N32: no grant
on the destination scope after both dest exits) with its red twin, and
dest-export (the export stage's archive sealed into a destination entry
through the S09-DESTINATION-SERVICE.md 4.3 grant) with its red twin;
dest-export-tail (the same export, then UNBIND and revoke of the portal's lane
with the portal's own refusal probes), dest-export-badseal (red control of the
real SEAL verifier: an altered upload refused, the catalog unchanged) and
dest-export-2 (a second export into the destination dest-export left), a cold restore
of entry 2 without the source (dest-restore), and a second boot of the same
image with damage to a copy of that entry (dest-corrupt, N7 portal refusal).
A separate VERIFY lane checks intact and damaged media without volume access.
N15 fills a copy of the destination almost to capacity, requires Full at APPEND
and cold-verifies the previous backup without access to the source volume.
Only the final summary with passed=true counts as a green gate.
"""
from __future__ import annotations
from concurrent.futures import ThreadPoolExecutor
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
from common import BUILD, ROOT, save_json, source_hash
from evidence_paths import host_check_report
from build import build
from run_volume import FEATURE, run_volume

TEST_INPUTS = "test_volume_*.py"
HOST = [
    ["cargo", "+1.100.0", "test", "--locked", "-p", "volume-core"],
    ["cargo", "+1.100.0", "test", "--locked", "--manifest-path", "sdk/Cargo.toml", "-p", "nieuw-os-sdk-runtime"],
    [sys.executable, "-B", "-m", "unittest", "discover", "-s", "tests", "-p", TEST_INPUTS],
]
# One exhaustive test dominates the host checks. Optimise them, but keep test assertions and overflow checks.
HOST_PROFILE = {"CARGO_PROFILE_TEST_OPT_LEVEL": "3", "CARGO_PROFILE_TEST_DEBUG_ASSERTIONS": "true",
                "CARGO_PROFILE_TEST_OVERFLOW_CHECKS": "true"}


def test_inputs() -> dict[str, str]:
    """SHA-256 of every file unittest discovery can load for the gate: the
    matching test modules at any depth plus every package __init__.py, since
    discovery also descends into packages under tests/."""
    tests = ROOT / "tests"
    paths = set(tests.rglob(TEST_INPUTS)) | set(tests.rglob("__init__.py"))
    return {path.relative_to(ROOT).as_posix(): hashlib.sha256(path.read_bytes()).hexdigest()
            for path in sorted(paths)}


PLAN = [("normal", None), ("recover", "normal"), ("archive-export", "recover"),
        ("archive-restore", "archive-export"), ("archive-corrupt", "archive-export"),
        ("archive-conflict", "archive-export"), ("archive-full", "archive-export"),
        ("archive-ustar", "archive-export"),
        ("archive-disk-export", "archive-export"), ("archive-disk-absent", "archive-export"),
        ("archive-disk-small", "archive-export"), ("archive-disk-restore", "archive-disk-export"),
        ("archive-disk-wrong", "archive-disk-export"), ("archive-disk-cut", "archive-disk-export"),
        ("archive-disk-verify", "archive-disk-cut"),
        ("reset-data", None),
        ("cut-data", None), ("recover-cut", "cut-data"), ("cut-table", None),
        ("recover-cut", "cut-table"), ("cut-txn", None), ("recover-cut", "cut-txn"), ("corrupt", None),
        ("foreign", None),
        ("install", None), ("install-recover", "install"), ("install-cut", None),
        ("recover-cut", "install-cut"),
        ("l2-export", "archive-export"), ("l2-restore", "l2-export"), ("l2-corrupt", "l2-export"),
        ("l2-used", "l2-restore"), ("l2-restore-cut", "l2-export"), ("recover-l2-cut", "l2-restore-cut"),
        ("o13-latch", None), ("o13-latch-0x44", None),
        ("o13-offline", None), ("o13-kill", None), ("k5", None),
        # S09 R5 step 4: FORMAT of the disk-1 destination scope (S09-R5-DEST-FORMAT.md).
        ("dest-format", None),
        # Red control (K reservation): D1 bypassed; must end with raw 35, never green.
        ("dest-format-red", None),
        # TEST-only facility loss: read-only INFO, with kernel-owned endpoint evidence.
        ("dest-format-revoke", None), ("dest-format-closed", None),
        # N32: no grant on the destination scope after both dest exits, and its red twin.
        ("dest-grant-once", None), ("dest-grant-once-red", None),
        # S09 R5 dest-export: the export stage's archive through the 4.3 grant
        # into a sealed destination entry, and its red twin (4.1/4.2 exception
        # widened to the dialog).
        ("dest-export", "archive-export"), ("dest-export-red", None),
        # Its tail (UNBIND, revoke, ring-3 refusal probes), the SEAL verifier's
        # red control, and a second export into the same destination (spec 7).
        ("dest-export-tail", "archive-export"), ("dest-export-badseal", "archive-export"),
        ("dest-export-2", "dest-export"), ("dest-restore", "dest-export-2"),
        ("dest-corrupt", "dest-export-2"),
        ("dest-verify", "dest-export-2"), ("dest-verify-corrupt", "dest-export-2"),
        ("dest-full", "dest-export-2"), ("dest-full-verify", "dest-full")]


def main() -> int:
    frozen = source_hash()
    tests = test_inputs()
    # Bind the content hash to a git commit (CI: the checked-out PR or queue SHA).
    commit = subprocess.run(["git", "rev-parse", "HEAD"], cwd=ROOT, capture_output=True, text=True).stdout.strip()
    shutil.rmtree(BUILD / "volume-images", ignore_errors=True)
    summary = {"schema_version": 1, "source_fingerprint_version": 3, "source_sha256": frozen,
               "source_commit": commit or None, "test_inputs": tests, "status": "running", "passed": False, "host": [], "stages": []}
    path = BUILD / "volume-gate.json"
    save_json(path, summary)
    for command in HOST:
        result = subprocess.run(command, cwd=ROOT, env={**os.environ, **HOST_PROFILE},
                                capture_output=True, text=True)
        summary["host"].append(host_check_report(result))
        if result.returncode != 0:
            summary["status"] = "failed"
            save_json(path, summary)
            print(f"host check failed: {' '.join(command)}")
            return 1
    # Builds share one output directory, so they stay in order here; every stage runs from its own copy of the image.
    # A stage waits for its parent, and one that changes its parent's directory in place is that parent's only child
    # (tests/test_volume_l2_native.py). Three single-threaded machines leave a hosted runner one CPU for the builds.
    def stage(case, image, parent):
        return run_volume(case, parent and Path(parent.result()["volume_directory"]), built=image)[0]

    def failed(future):
        return future.done() and (future.exception() is not None or not future.result()["passed"])

    def record():
        """Report every finished stage in plan order, also when a build or another stage breaks off the gate."""
        summary["stages"] = []
        for (case, parent), future in zip(PLAN, futures):
            if not future.done() or future.cancelled() or future.exception() is not None:
                continue
            report = future.result()
            summary["stages"].append({"case": case, "parent": parent, "passed": report["passed"],
                                      "kernel_feature": report["kernel_feature"],
                                      "red_control": report.get("red_control", False),
                                      "kernel_sha256": report["kernel_sha256"],
                                      "loader_sha256": report["loader_sha256"],
                                      "ring3_sha256": report["ring3_sha256"],
                                      "run_directory": report["run_directory"],
                                      "volume_identity": report["volume_identity"],
                                      "before_sha256": report["before_sha256"],
                                      "after_sha256": report["after_sha256"],
                                      "archive_after_sha256": report.get("archive_after_sha256"),
                                      "raw_qemu_exit": report["raw_qemu_exit"],
                                      "duration_s": report["duration_s"],
                                      "error": report.get("error")})
        save_json(path, summary)

    futures, latest, images = [], {}, {}
    pool = ThreadPoolExecutor(3)
    try:
        for case, parent in PLAN:
            feature = FEATURE[case]
            if feature not in images:
                build(None, feature, feature)
                images[feature] = BUILD / "volume-images" / feature
                shutil.copytree(BUILD / "esp", images[feature] / "esp")
                shutil.copy2(BUILD / "manifest.json", images[feature])
            latest[case] = pool.submit(stage, case, images[feature], latest[parent] if parent else None)
            futures.append(latest[case])
            record()
            if any(map(failed, futures)):
                break
        for future in futures:
            if not future.result()["passed"]:
                summary["status"] = "failed"
                return 1
    finally:
        pool.shutdown(cancel_futures=True)
        record()
    # Leave the ordinary M1 image in place like the other gates. The verdict
    # is written only after that build, so a failing build never leaves a
    # passing summary behind.
    try:
        build()
    except Exception:
        summary["status"] = "failed"
        save_json(path, summary)
        raise
    complete = [(stage["case"], stage["parent"], stage["passed"]) for stage in summary["stages"]] == [
        (case, parent, True) for case, parent in PLAN]
    summary.update(status="completed", passed=complete and source_hash() == frozen and test_inputs() == tests)
    save_json(path, summary)
    print(f"M6e gate passed={summary['passed']} stages={len(summary['stages'])}")
    return 0 if summary["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
