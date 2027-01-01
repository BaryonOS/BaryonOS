#!/usr/bin/env python3
"""B03-P2: independent loader/ring-3 authentication of immutable TEST vectors.

This is a cryptographic probe, not a policy transition or native bundle ingress. The
regular signed image boots with an empty inbox. The slot image must remain
byte-identical, except for the one write to the last sector of the policy inbox that the
service may do and the broker must count. The ordinary
signed loader may advance its existing image floor in disposable OVMF variables.
The unchanged eighteen-stage tools/test_update.py gate remains required separately.
"""
from __future__ import annotations

import argparse
from datetime import datetime, timezone
from pathlib import Path
import shutil
import subprocess
import time
import uuid

from build import build
from common import BUILD, ROOT, TARGET, environment, firmware, save_json, sha256, source_hash
from evidence_paths import Scrubber, build_reference, qemu_report_command, report_error
import run_update
import update_disk as disk

CASE_NAMES = (
    "policy-authentic", "binding-image-authentic", "successor-authentic",
    "policy-ed-tampered", "policy-pq-tampered", "policy-target", "policy-truncated",
    "policy-length", "policy-root", "root-ed-role", "root-pq-role", "successor-lineage",
    "binding-ed-tampered", "binding-pq-tampered", "binding-policy-digest",
    "binding-manifest-digest", "binding-target", "binding-truncated", "image-digest",
    "image-floor", "signer-revoked", "signer-premature", "signer-expired",
    "policy-trailing", "policy-domain-confusion", "binding-domain-confusion",
    "anchor-round-trip", "anchor-cas", "anchor-stale-predecessor",
    "anchor-readback-predecessor", "anchor-readback-successor", "anchor-torn",
    "anchor-conflict", "anchor-floor-rollback",
)
CASE_COUNT = 34
EXPECTED_MASK = 17_179_869_183
FIXTURES = ROOT / "crates/update-core/src/policy_envelope/probe-fixtures"
LOADER_MARKERS = (
    f"BOOT:POLICY_PROBE:COUNT:{CASE_COUNT}",
    f"BOOT:POLICY_PROBE:MASK:{EXPECTED_MASK}",
    "BOOT:POLICY_PROBE:PASS",
)
SERVICE_MARKERS = (
    f"UPDATE:POLICY_PROBE:COUNT:{CASE_COUNT:020d}",
    f"UPDATE:POLICY_PROBE:MASK:{EXPECTED_MASK:020d}",
    f"UPDATE:POLICY_PROBE:BEHIND_GRANT:{5:020d}",  # The refusal of the sector behind the policy inbox.
    "UPDATE:POLICY_PROBE:PASS",
)
EXPECTED_MARKERS = (
    *LOADER_MARKERS, "BOOT:FLOOR:0", "BOOT:SLOT:B:REJECTED:FORMAT",
    "BOOT:SLOT:A:VERSION:1", "BOOT:SIGNED:OK", *run_update.BOOT,
    "UPDATE:MANIFEST:PASS", *SERVICE_MARKERS, "UPDATE:READY",
    "UPDATE:NO_BUNDLE", "UPDATE:RESOURCES:PASS", "UPDATE:PASS", "M1:PASS",
)
EXPECTED_NUMBERS = {
    "POLICY_PROBE:COUNT": CASE_COUNT, "POLICY_PROBE:MASK": EXPECTED_MASK, "POLICY_PROBE:BEHIND_GRANT": 5,
    "IMAGE_VERSION": 1, "CURRENT_VERSION": 1, "RESULT": 4,
    "HEADER_ACTIVE": 0, "HEADER_GENERATION": 1, "ACTIVE_VERSION": 1,
    "RUNNING_SLOT": 0, "INBOX_VERSION": 0, "INBOX_REJECT": 0,
    "INSTALLED_VERSION": 0, "COPIED_SECTORS": 0,
    "SERVICE_WRITES": 1, "SERVICE_FLUSHES": 0, "BROKER:WRITES": 1,
    "BROKER:FLUSHES": 0, "BROKER:HEADER_WRITES": 0, "BROKER:OTHER_WRITES": 1,
}


def evaluate(stdout: str, rc, timed_out: bool, killed: bool, running: bool) -> dict[str, int]:
    """Require both complete phase-ordered reports and the actual native handover."""
    if not isinstance(stdout, str) or rc != 33 or timed_out or killed or running:
        raise ValueError("probe did not exit normally after the native kernel completed")
    lines = stdout.splitlines()
    if [line for line in lines if "POLICY_PROBE" in line] != [*LOADER_MARKERS, *SERVICE_MARKERS]:
        raise ValueError("missing, partial, duplicate or forged probe report")
    controlled = [line for line in lines if (not run_update.NUMBER.fullmatch(line)
                                             or line.startswith("UPDATE:POLICY_PROBE:"))
                  and (line.startswith(run_update.CONTROLLED_PREFIXES)
                       or line.startswith("UPDATE:POLICY_PROBE:"))]
    if controlled != list(EXPECTED_MARKERS):
        raise ValueError("probe/boot/service marker order mismatch")
    if any(marker in line for line in lines for marker in run_update.FAILURES):
        raise ValueError("native failure marker present")
    numbers = run_update.numbers(stdout)
    for key, expected in EXPECTED_NUMBERS.items():
        if numbers.get(key) != expected:
            raise ValueError(f"{key}: expected {expected}, found {numbers.get(key)}")
    if not 0 <= numbers.get("TICKS", -1) < 60_000:
        raise ValueError("missing or exhausted tick budget")
    return numbers


def written(store: bytes) -> bytes:
    """The store after the one write of the probe."""
    last = (disk.POLICY_INBOX + disk.POLICY_SECTORS - 1) * disk.SECTOR
    return store[:last] + b"\x5a" * disk.SECTOR + store[last + disk.SECTOR:]


def check_store(before: bytes, after: bytes, manifest: bytes, image: bytes) -> dict:
    if after != written(before):
        raise ValueError("the probe changed another byte than the last sector of the policy inbox")
    oracle = disk.analyse(after)
    if oracle["header"] != {"active": 0, "generation": 1}:
        raise ValueError("probe slot header differs from the explicit fixture")
    if not disk.manifest_region_is(after, "A", manifest) or not disk.image_region_is(after, "A", image):
        raise ValueError("slot A differs from the source-bound probe kernel")
    if any(disk.region(before, disk.SLOT_B_MANIFEST, (disk.HEADER_COPY - disk.SLOT_B_MANIFEST) * disk.SECTOR)):
        raise ValueError("probe requires an empty slot B and inbox")
    return oracle


def validate_build(manifest: dict, frozen: str) -> None:
    if (manifest.get("loader_feature") != "signed-policy-probe-test"
            or manifest.get("kernel_feature") != "native-update-policy-probe"
            or manifest.get("source_sha256") != frozen
            or manifest.get("update", {}).get("image_version") != 1):
        raise ValueError("probe requires its exact loader/service/kernel profile and source")


def fixture_hashes() -> dict[str, str]:
    return {path.name: sha256(path) for path in sorted(FIXTURES.iterdir()) if path.is_file()}


def save_report(run_dir: Path, report: dict) -> dict:
    scrubber = Scrubber(root=str(ROOT), build=str(BUILD), home=str(Path.home()))
    report = dict(report, run_directory=build_reference(run_dir, BUILD),
                  command=qemu_report_command(report["command"]), stderr=scrubber.text(report["stderr"]))
    save_json(run_dir / "result.json", report)
    save_json(BUILD / "policy-envelopes-summary.json", report)
    return report


def run(*, timeout: int = run_update.MAX_TIMEOUT) -> dict:
    if not 0 < timeout <= run_update.MAX_TIMEOUT:
        raise ValueError("invalid bounded native-probe timeout")
    frozen = source_hash()
    env = environment()
    subprocess.run(["cargo", "+1.101.0", "run", "--offline", "--locked", "-q", "-p", "update-core",
                    "--example", "policy_probe_fixtures", "--features",
                    "experimental-policy-test,test-signing-anchors", "--", "--check"],
                   cwd=ROOT, env=env, check=True)
    manifest = build("signed-policy-probe-test", "native-update-policy-probe",
                     "policy-envelope-probe", image_version=1)
    validate_build(manifest, frozen)
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if not qemu:
        raise RuntimeError("qemu-system-x86_64 not found")
    run_dir = BUILD / "run" / f"policy-envelopes-{uuid.uuid4().hex[:10]}"
    run_dir.mkdir(parents=True)
    code, variables = firmware()
    shutil.copytree(BUILD / "esp", run_dir / "esp")
    if (run_dir / "esp/kernel.elf").exists():
        raise ValueError("signed probe ESP unexpectedly contains an unsigned fallback")
    shutil.copy2(code, run_dir / "OVMF_CODE.fd")
    shutil.copy2(variables, run_dir / "OVMF_VARS.fd")
    kernel = TARGET / "x86_64-unknown-none/release/os-kernel"
    if sha256(kernel) != manifest["kernel"]["sha256"]:
        raise ValueError("probe kernel changed after build")
    if sha256(run_dir / "esp/EFI/BOOT/BOOTX64.EFI") != manifest["loader"]["sha256"]:
        raise ValueError("probe loader changed after build")
    shutil.copy2(kernel, run_dir / "kernel.elf")
    signed = run_dir / "manifest.bin"
    run_update.update_tool(env, "sign", "--keys", str(ROOT / "tools/update-keys"), "--label", "TEST",
                           "--image", str(run_dir / "kernel.elf"), "--version", "1", "--out", str(signed))
    store = run_dir / "store.img"
    run_update.update_tool(env, "pack", "--out", str(store), "--active", "A", "--generation", "1",
                           "--slot-a-manifest", str(signed), "--slot-a-image", str(run_dir / "kernel.elf"))
    before = store.read_bytes()
    check_store(before, written(before), signed.read_bytes(), kernel.read_bytes())
    command = run_update.qemu_command(qemu, run_dir, run_dir)
    started = datetime.now(timezone.utc).isoformat()
    start = time.monotonic()
    rc, stdout, stderr, timed_out, killed, running = run_update.execute(command, env, timeout=timeout)
    duration = time.monotonic() - start
    (run_dir / "serial.txt").write_text(stdout, encoding="utf-8")
    (run_dir / "stderr.txt").write_text(stderr, encoding="utf-8")
    after = store.read_bytes()
    report = {
        "schema_version": 1, "profile": "native-update-policy-probe", "source_fingerprint_version": 3,
        "source_sha256": frozen, "started_utc": started, "duration_s": duration,
        "timeout_s": timeout, "raw_qemu_exit": rc, "timed_out": timed_out,
        "host_kill": killed, "running_before_kill": running, "command": command,
        "qemu_version": subprocess.check_output([qemu, "--version"], env=env, text=True).strip(),
        "firmware_code_sha256": sha256(code), "firmware_template_sha256": sha256(variables),
        "vars_after_sha256": sha256(run_dir / "OVMF_VARS.fd"), "build": manifest,
        "fixture_hashes": fixture_hashes(), "cases": list(CASE_NAMES), "expected_mask": EXPECTED_MASK,
        "store_before_sha256": disk.sha256(before), "store_after_sha256": disk.sha256(after),
        "test_inputs": {"tests/test_policy_envelopes.py": sha256(ROOT / "tests/test_policy_envelopes.py")},
        "stdout": stdout, "stderr": stderr, "passed": False,
        "evidence_boundary": "Immutable TEST-vector native authentication only; no policy ingress, commit or rollback-resistance evidence. Existing firmware image floor may advance.",
    }
    try:
        report["evidence"] = evaluate(stdout, rc, timed_out, killed, running)
        report["oracle"] = check_store(before, after, signed.read_bytes(), kernel.read_bytes())
        if source_hash() != frozen:
            raise ValueError("source changed during the probe")
        report["passed"] = True
    except Exception as error:
        report["error"] = report_error(error)
    report = save_report(run_dir, report)
    print(f"B03 policy envelopes: passed={report['passed']} raw={rc} duration={duration:.1f}s {report['run_directory']}")
    if "error" in report:
        print(report["error"])
    return report


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--timeout", type=int, default=run_update.MAX_TIMEOUT)
    args = parser.parse_args()
    return 0 if run(timeout=args.timeout)["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
