#!/usr/bin/env python3
"""Run the TEST-only H03-T3b audio ingress profiles (row 2 bootstrap, row 3 IPC, row 4 full receiver, row 5 AUDIO right, row 6 PCM)."""
from __future__ import annotations
import argparse
import json
import shutil
import subprocess
import uuid
from common import BUILD, ROOT, environment, firmware, save_json, sha256, source_hash, with_acpi_markers, without_acpi_diagnostics
from run import run_guest
import run_virtio_snd as t3a

BOOT = ("BOOT:EBS_OK", "KERNEL:ENTRY", "BOOTINFO:OK", "KS-01:PASS", "KS-02:PASS", "KS-03:PASS", "M2:PASS")
FEATURES = {"bootstrap": "test-h03-audio-bootstrap", "ipc": "test-h03-audio-ipc",
            "full": "test-h03-audio-full", "right": "test-h03-audio-right",
            "pcm": "test-h03-audio-pcm", "pcm-absent": "test-h03-audio-pcm"}
# Row 6 runs on the T3a device line; "pcm-absent" omits only the device.
T3A_CASE = {"pcm": "normal", "pcm-absent": "no-device"}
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
    # shortcut: the row-6 pcm sequence is derived with the step-7 broker script; until then a pcm run fails closed.
    return BOOT + ("H03:BOOTSTRAP:PASS",) + {"ipc": IPC, "full": FULL, "right": RIGHT}.get(case, ())


def run_pcm(case: str, feature: str, frozen: str, required: tuple[str, ...]) -> dict:
    """Row 6 on the pinned T3a QEMU line (run_virtio_snd.qemu_arguments), argv recorded."""
    machine = t3a.fixture_machine()
    if not BUILD.resolve().is_relative_to(ROOT.resolve()):
        raise ValueError("NOS_BUILD_DIR must be inside the checkout for QEMU runs")
    manifest_path = BUILD / "manifest.json"
    manifest_hash = sha256(manifest_path)
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    env = environment()
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if not qemu:
        raise RuntimeError("qemu-system-x86_64 not found")
    version = subprocess.run([qemu, "--version"], env=env, capture_output=True, text=True,
                             timeout=30, check=True).stdout.strip()
    if not version.startswith(t3a.QEMU_SERIES):
        raise RuntimeError(f"row 6 is pinned to QEMU 8.2 virtio-sound-pci behaviour, found {version!r}")
    run_dir = BUILD / "run" / f"h03-{case}-{uuid.uuid4().hex[:10]}"
    run_dir.mkdir(parents=True)
    shutil.copytree(BUILD / "esp", run_dir / "esp")
    for name, key in (("esp/kernel.elf", "kernel"), ("esp/EFI/BOOT/BOOTX64.EFI", "loader")):
        if sha256(run_dir / name) != manifest[key]["sha256"]:
            raise ValueError(f"snapshotted {name} does not match the build manifest")
    firmware_hashes = t3a.stage_firmware(run_dir, *firmware())
    args = t3a.qemu_arguments(T3A_CASE[case], qemu, t3a.qemu_path(run_dir.relative_to(ROOT).as_posix()), machine)
    rc, out, err, timed_out, stats = t3a.run_bounded(args, env, timeout=90)
    stdout = t3a.bounded(out)
    (run_dir / "serial.txt").write_text(stdout, encoding="utf-8")
    wav = run_dir / "out.wav"
    report = dict(schema_version=1, case=case, kernel_feature=feature, source_fingerprint_version=3,
                  source_sha256=frozen, manifest_sha256=manifest_hash, kernel_sha256=manifest["kernel"]["sha256"],
                  loader_sha256=manifest["loader"]["sha256"], command=args, qemu_version=version,
                  qemu_machine=machine, timed_out=timed_out, raw_qemu_exit=rc, run_directory=str(run_dir),
                  **firmware_hashes, **stats, stdout=stdout, stderr=t3a.bounded(err), passed=False)
    try:
        t3a.check_output_bound(out, err)
        t3a.check_firmware_unchanged(run_dir, firmware_hashes)
        if timed_out or rc != 33:
            raise ValueError(f"guest did not pass: raw exit {rc}, timed out {timed_out}")
        if any(marker in stdout for marker in ("FAIL", "PANIC", "DIAG")):
            raise ValueError("forbidden marker in serial output")
        lines = without_acpi_diagnostics(stdout).splitlines()
        if tuple(lines[lines.index(BOOT[0]):]) != required:
            raise ValueError("H03 evidence sequence mismatch")
        # shortcut: no 0xC1 submit row yet, so no stream may play; step 7 adds the frame check.
        report["audio"] = t3a.check_no_audio(wav)
        if source_hash() != frozen or sha256(manifest_path) != manifest_hash:
            raise ValueError("source or manifest changed during the run")
        report["passed"] = True
    except Exception as error:
        report["error"] = f"{type(error).__name__}: {error}"
    save_json(run_dir / "result.json", report)
    return report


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
    if args.case in T3A_CASE:
        report = run_pcm(args.case, feature, frozen, required)
        save_json(BUILD / f"h03-audio-{args.case}.json", report)
        print(f"H03 audio {args.case} accepted={report['passed']}")
        if "error" in report:
            print(report["error"])
        return 0 if report["passed"] else 1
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
