#!/usr/bin/env python3
"""B04 TEST policy ingress, native: the `policy-ingress-test` loader takes its
signer table from a root-signed `\\policy.bin` on the ESP (synthetic TEST
root), refuses a policy below the stored policy floor and fails closed on a
missing, altered or unsigned envelope.

One chained variable store: `accept-v1` (policy v1 = {TEST}) boots a
TEST-signed slot and raises the policy floor to 1; `rotate-v2` (policy v2 =
{TEST revoked, TEST-next}) boots a TEST-next-signed slot and raises it to 2.
Every refusal case starts from a copy of the rotate-v2 store and must leave
the slot store and both floor variables unchanged with no handover. Exception:
`revoked-first` starts from the accept-v1 store, the moment v2 first arrives;
the authenticated newer policy raises the policy floor to 2 even though its
revocation leaves no bootable slot, and `replay-v1` then starts from that
store to prove the old v1 envelope is refused as a rollback. The same
TEST-signed slot that boots under v1 is the positive control for both revoked
cases.
Public TEST keys only; QEMU/TCG only; no TPM."""
from __future__ import annotations
import argparse
from datetime import datetime, timezone
import shutil
import sys
import time
import uuid
from common import BUILD, ROOT, TARGET, environment, firmware, save_json, source_hash
import run_product_boot as rpb
import run_update as ru
import update_disk as disk

OUT = BUILD / "run" / "policy-ingress"
TIMEOUT = 300
LOADER = "policy-ingress-test"
POLICY_FLOOR_NAME = "NieuwOsPolicyFloor\0".encode("utf-16-le")
SIGNATURES = 64 + 3309  # Ed25519 + ML-DSA-65 envelope tail
EMPTY_B = "BOOT:SLOT:B:REJECTED:FORMAT"
POLICIES = {"v1": ("TEST", 1), "v2": ("TEST:revoked,TEST-next", 2)}
MANIFESTS = {"old": "TEST", "next": "TEST-next"}


def accepted(version: int, floor: int, image_floor: int) -> tuple[str, ...]:
    raised = (f"BOOT:POLICY:FLOOR_RAISED:{version}",) if version > floor else ()
    return (f"BOOT:POLICY:VERSION:{version}", f"BOOT:POLICY:FLOOR:{floor}", *raised, f"BOOT:FLOOR:{image_floor}")


# policy: ESP envelope (None = absent); mutate: host change to the envelope;
# slot: which signed manifest is in slot A; after: expected (image, policy)
# floors afterwards; lines: exact loader lines; boots: healthy kernel runs;
# start: whose resulting variable store a refusal starts from (default rotate-v2).
CASES = {
    "accept-v1": dict(policy="v1", mutate=None, slot="old", after=(1, 1), boots=True,
                      lines=(*accepted(1, 0, 0), EMPTY_B, "BOOT:SLOT:A:VERSION:1")),
    "rotate-v2": dict(policy="v2", mutate=None, slot="next", after=(1, 2), boots=True,
                      lines=(*accepted(2, 1, 1), EMPTY_B, "BOOT:SLOT:A:VERSION:1")),
    "revoked-first": dict(policy="v2", mutate=None, slot="old", after=(1, 2), boots=False, start="accept-v1",
                          lines=(*accepted(2, 1, 1), "BOOT:SLOT:A:REJECTED:KEY_REVOKED", EMPTY_B,
                                 "BOOT:FAIL:NO_VALID_SLOT")),
    # The revocation stays in force after the refused boot: v1 is now a rollback.
    "replay-v1": dict(policy="v1", mutate=None, slot="old", after=(1, 2), boots=False, start="revoked-first",
                      lines=("BOOT:POLICY:VERSION:1", "BOOT:POLICY:FLOOR:2", "BOOT:FAIL:POLICY_ROLLBACK")),
    "revoked": dict(policy="v2", mutate=None, slot="old", after=(1, 2), boots=False,
                    lines=(*accepted(2, 2, 1), "BOOT:SLOT:A:REJECTED:KEY_REVOKED", EMPTY_B,
                           "BOOT:FAIL:NO_VALID_SLOT")),
    "rollback": dict(policy="v1", mutate=None, slot="old", after=(1, 2), boots=False,
                     lines=("BOOT:POLICY:VERSION:1", "BOOT:POLICY:FLOOR:2", "BOOT:FAIL:POLICY_ROLLBACK")),
    "missing": dict(policy=None, mutate=None, slot="next", after=(1, 2), boots=False,
                    lines=("BOOT:FAIL:POLICY_MISSING",)),
    "altered": dict(policy="v2", mutate="flip", slot="next", after=(1, 2), boots=False,
                    lines=("BOOT:POLICY:REJECTED:SIGNATURE", "BOOT:FAIL:POLICY_INVALID")),
    "unsigned": dict(policy="v2", mutate="zero-signatures", slot="next", after=(1, 2), boots=False,
                     lines=("BOOT:POLICY:REJECTED:SIGNATURE", "BOOT:FAIL:POLICY_INVALID")),
    "oversize": dict(policy="v2", mutate="append", slot="next", after=(1, 2), boots=False,
                     lines=("BOOT:POLICY:REJECTED:FORMAT", "BOOT:FAIL:POLICY_INVALID")),
}
SEQUENCE = ("accept-v1", "rotate-v2")
# Refusal cases whose end state another refusal starts from.
CHAINED = ("revoked-first",)


def mutate(envelope: bytes, change: str | None) -> bytes:
    data = bytearray(envelope)
    if change == "flip":
        data[60] ^= 1  # inside the signed predecessor digest: structure stays valid
    elif change == "zero-signatures":
        data[-SIGNATURES:] = bytes(SIGNATURES)
    elif change == "append":
        data += b"\0"
    elif change is not None:
        raise ValueError(change)
    return bytes(data)


def prepare(env) -> None:
    from build import build
    if OUT.exists():
        shutil.rmtree(OUT)
    OUT.mkdir(parents=True)
    manifest = build(LOADER, None, "policy-ingress")
    if manifest["loader_feature"] != LOADER:
        raise ValueError("unexpected build profile")
    shutil.copytree(BUILD / "esp", OUT / "esp")
    if (OUT / "esp/kernel.elf").exists():
        raise ValueError("a signed loader ESP holds an unsigned kernel")
    shutil.copy2(TARGET / "x86_64-unknown-none/release/os-kernel", OUT / "k1.elf")
    keys = str(ROOT / "tools/update-keys")
    for name, label in MANIFESTS.items():
        ru.update_tool(env, "sign", "--keys", keys, "--label", label, "--image", str(OUT / "k1.elf"),
                       "--version", "1", "--out", str(OUT / f"m-{name}.bin"))
    for name, (signers, version) in POLICIES.items():
        ru.update_tool(env, "policy-test", "--keys", keys, "--signers", signers, "--version", str(version),
                       "--out", str(OUT / f"policy-{name}.bin"))


def floors(variables: bytes) -> tuple[int | None, int | None]:
    return rpb.live_floor(variables), rpb.live_floor(variables, POLICY_FLOOR_NAME)


def records(variables: bytes) -> list:
    return [[[s, a, d.hex()] for s, a, d in rpb.floor_records(variables, name)]
            for name in (rpb.FLOOR_NAME, POLICY_FLOOR_NAME)]


def run_case(name, env, qemu, vars_before: bytes, frozen) -> tuple[dict, bytes]:
    case = CASES[name]
    state_dir, run_dir = OUT / "state" / name, OUT / "run" / f"{name}-{uuid.uuid4().hex[:8]}"
    state_dir.mkdir(parents=True)
    run_dir.mkdir(parents=True)
    ru.update_tool(env, "pack", "--out", str(state_dir / "store.img"), "--active", "A", "--generation", "1",
                   "--slot-a-manifest", str(OUT / f"m-{case['slot']}.bin"), "--slot-a-image", str(OUT / "k1.elf"))
    store = (state_dir / "store.img").read_bytes()
    shutil.copytree(OUT / "esp", run_dir / "esp")
    if case["policy"] is not None:
        envelope = mutate((OUT / f"policy-{case['policy']}.bin").read_bytes(), case["mutate"])
        (run_dir / "esp/policy.bin").write_bytes(envelope)
    shutil.copy2(firmware()[0], run_dir / "OVMF_CODE.fd")
    vars_path = state_dir / "OVMF_VARS.fd"
    vars_path.write_bytes(vars_before)
    expected = rpb.expected_lines(case["lines"], case["boots"])
    report = dict(schema_version=1, case=name, loader=LOADER, source_sha256=frozen, expected=expected,
                  started_utc=datetime.now(timezone.utc).isoformat(), floor_records_before=records(vars_before),
                  passed=False)
    vars_after = vars_before
    try:
        args = ru.qemu_command(qemu, run_dir, state_dir)
        start = time.monotonic()
        rc, out, err, timed_out, _, _ = ru.execute(args, env, timeout=TIMEOUT)
        (run_dir / "serial.txt").write_text(out, encoding="utf-8")
        report.update(command=args, raw_qemu_exit=rc, timed_out=timed_out, duration_s=time.monotonic() - start,
                      run_directory=run_dir.relative_to(ROOT).as_posix(), stdout=out, stderr=err)
        after, vars_after = (state_dir / "store.img").read_bytes(), vars_path.read_bytes()
        report.update(store_sha256=disk.sha256(after), store_unchanged=after == store,
                      floor_records_after=records(vars_after), floors_after=floors(vars_after))
        report["markers"] = rpb.evaluate(case["lines"], case["boots"], out, rc, timed_out)
        if not report["store_unchanged"]:
            raise ValueError("the slot store changed")
        if floors(vars_after) != case["after"]:
            raise ValueError(f"floors {floors(vars_after)}, expected {case['after']}")
        if not case["boots"] and case["after"] == floors(vars_before) and records(vars_after) != records(vars_before):
            raise ValueError("a refused boot wrote a floor variable")
        report["passed"] = source_hash() == frozen
    except Exception as error:
        report["error"] = f"{type(error).__name__}: {error}"
    save_json(OUT / f"{name}.json", report)
    print(f"B04 policy-ingress {name}: passed={report['passed']} raw={report.get('raw_qemu_exit')} "
          f"{OUT / f'{name}.json'}")
    if "error" in report:
        print(report["error"])
    return report, vars_after


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.parse_args()
    if not OUT.is_relative_to(ROOT):
        # shortcut: run_update.qemu_command passes repository-relative paths; extend it if external builds are needed
        raise SystemExit(f"error: NOS_BUILD_DIR must lie inside the repository for this runner (got {BUILD})")
    frozen, env = source_hash(), environment()
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if not qemu:
        raise RuntimeError("qemu-system-x86_64 not found")
    template = firmware()[1].read_bytes()
    if floors(template) != (None, None):
        raise ValueError("the OVMF variable template already holds a floor")
    results, restore_error = [], None
    try:
        prepare(env)
        variables, states = template, {}
        for name in SEQUENCE:
            report, variables = run_case(name, env, qemu, variables, frozen)
            states[name] = variables
            results.append(report)
            if not report["passed"]:
                break
        else:
            for name, case in CASES.items():
                if name not in SEQUENCE:
                    report, after = run_case(name, env, qemu, states[case.get("start", "rotate-v2")], frozen)
                    if name in CHAINED:
                        states[name] = after
                    results.append(report)
    finally:
        from build import build
        try:
            build()  # restore the normal artifacts, as tools/test.py does
        except Exception as exc:
            restore_error = exc
            print(f"error: restoring normal artifacts failed: {exc}", file=sys.stderr)
    summary = dict(schema_version=1, source_sha256=frozen, cases=[r["case"] for r in results],
                   passed=len(results) == len(CASES) and all(r["passed"] for r in results))
    save_json(OUT / "summary.json", summary)
    print(f"B04 policy-ingress passed={summary['passed']} cases={len(results)}/{len(CASES)}")
    if restore_error is not None:
        return 2
    return 0 if summary["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
