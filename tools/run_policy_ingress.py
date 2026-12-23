#!/usr/bin/env python3
"""B04 TEST policy ingress, native: the `policy-ingress-test` loader takes its
signer table from a root-signed `\\policy.bin` on the ESP (synthetic TEST
root) and decides it against the stored policy anchor `BaryonOsPolicyAnchor`
(version + body digest): without an anchor only the pinned bootstrap policy
v1; an older version, a same-version different body, or a newer version that
is not a `validate_successor` transition from the anchored predecessor
(`\\policy-prev.bin`) is refused. The chosen image must be bound to the
policy (`\\bind-a.bin`, `verify_bound_image`).

One chained variable store: `accept-v1` (policy v1 = {TEST}) boots a
TEST-signed slot and anchors v1; `rotate-v2` (policy v2 = {TEST revoked,
TEST-next}, predecessor v1) boots a TEST-next-signed slot and anchors v2.
A verified bootstrap or newer policy is anchored on sight, before any slot is
tried. Every refusal case starts from a copy of the rotate-v2 store and must
leave the slot store and every floor and anchor variable unchanged with no
handover. Exceptions: `revoked-first` starts from the accept-v1 store, the
moment v2 first arrives; v2 is anchored even though its revocation leaves no
bootable slot, and `replay-v1` then starts from that store to prove the old v1
envelope is refused as a rollback. `broken-lineage` starts from the accept-v1
store and `bootstrap-v2` from the empty template. The same TEST-signed slot
that boots under v1 is the positive control for both revoked cases.
Public TEST keys only; QEMU/TCG only; no TPM."""
from __future__ import annotations
import argparse
from datetime import datetime, timezone
import shutil
import struct
import sys
import time
import uuid
from common import BUILD, ROOT, TARGET, environment, firmware, save_json, source_hash
from evidence_paths import build_reference, qemu_report_command, report_error
import run_product_boot as rpb
import run_update as ru
import update_disk as disk

OUT = BUILD / "run" / "policy-ingress"
TIMEOUT = 300
LOADER = "policy-ingress-test"
POLICY_ANCHOR_NAME = "BaryonOsPolicyAnchor\0".encode("utf-16-le")
SIGNATURES = 64 + 3309  # Ed25519 + ML-DSA-65 envelope tail
MAX_FILE_SIZE = 32 * 1024 * 1024  # elf_loader_core::MAX_FILE_SIZE, the loader's file buffer
RUNTIME_ACCESS = 0x4  # EFI_VARIABLE_RUNTIME_ACCESS
EMPTY_B = "BOOT:SLOT:B:REJECTED:FORMAT"
# name: (signers, version, predecessor policy). v1 is the loader's pinned
# bootstrap policy; v2-alt is a second, validly signed version-2 body; v2-broken
# names v1-alt instead of v1 as its predecessor.
POLICIES = {"v1": ("TEST", 1, None), "v2": ("TEST:revoked,TEST-next", 2, "v1"),
            "v2-alt": ("TEST-next", 2, "v1"), "v1-alt": ("TEST-next", 1, None),
            "v2-broken": ("TEST:revoked,TEST-next", 2, "v1-alt"),
            "v3-restore": ("TEST,TEST-next", 3, "v2")}  # un-revokes the TEST pair v2 revoked
MANIFESTS = {"old": "TEST", "next": "TEST-next"}
BINDINGS = ("old-v1", "old-v2", "next-v1", "next-v2")  # <manifest>-<policy>


def accepted(version: int, floor: int, image_floor: int) -> tuple[str, ...]:
    raised = (f"BOOT:POLICY:FLOOR_RAISED:{version}",) if version > floor else ()
    return (f"BOOT:POLICY:VERSION:{version}", f"BOOT:POLICY:FLOOR:{floor}", *raised, f"BOOT:FLOOR:{image_floor}")


# policy: ESP envelope (None = absent); mutate: host change to the envelope;
# prev: ESP predecessor envelope; slot: which signed manifest is in slot A;
# binding: slot A binding (default <slot>-<policy>, None = absent);
# prev_mutate/binding_mutate: host change to those files; after:
# expected (image floor, anchored policy version) afterwards; lines: exact
# loader lines; boots: healthy kernel runs; start: whose resulting variable
# store a refusal starts from (default rotate-v2, "template" = empty);
# runtime: variable whose live record gets runtime access before the boot.
CASES = {
    "accept-v1": dict(policy="v1", mutate=None, slot="old", after=(1, 1), boots=True,
                      lines=(*accepted(1, 0, 0), EMPTY_B, "BOOT:SLOT:A:VERSION:1")),
    "rotate-v2": dict(policy="v2", prev="v1", mutate=None, slot="next", after=(1, 2), boots=True,
                      lines=(*accepted(2, 1, 1), EMPTY_B, "BOOT:SLOT:A:VERSION:1")),
    "revoked-first": dict(policy="v2", prev="v1", mutate=None, slot="old", after=(1, 2), boots=False,
                          start="accept-v1",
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
    "trailing-byte": dict(policy="v2", mutate="append", slot="next", after=(1, 2), boots=False,
                     lines=("BOOT:POLICY:REJECTED:FORMAT", "BOOT:FAIL:POLICY_INVALID")),
    "equivocation": dict(policy="v2-alt", mutate=None, slot="next", after=(1, 2), boots=False,
                         lines=("BOOT:POLICY:VERSION:2", "BOOT:POLICY:FLOOR:2", "BOOT:FAIL:POLICY_EQUIVOCATION")),
    "broken-lineage": dict(policy="v2-broken", prev="v1", mutate=None, slot="next", after=(1, 1), boots=False,
                           start="accept-v1",
                           lines=("BOOT:POLICY:VERSION:2", "BOOT:POLICY:FLOOR:1", "BOOT:POLICY:LINEAGE:SUCCESSOR",
                                  "BOOT:FAIL:POLICY_LINEAGE")),
    "bootstrap-v2": dict(policy="v2", prev="v1", mutate=None, slot="next", after=(None, None), boots=False,
                         start="template",
                         lines=("BOOT:POLICY:VERSION:2", "BOOT:POLICY:FLOOR:0", "BOOT:FAIL:POLICY_BOOTSTRAP")),
    "unbound": dict(policy="v2", mutate=None, slot="next", binding=None, after=(1, 2), boots=False,
                    lines=(*accepted(2, 2, 1), "BOOT:SLOT:A:REJECTED:UNBOUND", EMPTY_B, "BOOT:FAIL:NO_VALID_SLOT")),
    "stale-binding": dict(policy="v2", mutate=None, slot="next", binding="next-v1", after=(1, 2), boots=False,
                          lines=(*accepted(2, 2, 1), "BOOT:SLOT:A:REJECTED:BINDING:BINDING", EMPTY_B,
                                 "BOOT:FAIL:NO_VALID_SLOT")),
    "exceeds-buffer": dict(policy="v2", mutate="exceed-buffer", slot="next", after=(1, 2), boots=False,
                           lines=("BOOT:FAIL:POLICY_READ",)),
    "anchor-runtime": dict(policy="v2", mutate=None, slot="next", runtime=POLICY_ANCHOR_NAME, after=(1, 2),
                           boots=False, lines=("BOOT:FAIL:POLICY_ANCHOR_ATTRIBUTES",)),
    "floor-runtime": dict(policy="v2", mutate=None, slot="next", runtime=rpb.FLOOR_NAME, after=(1, 2), boots=False,
                          lines=("BOOT:FAIL:FLOOR_ATTRIBUTES",)),
    # The untrusted floor stops the boot before a newer policy can be anchored.
    "floor-runtime-newer": dict(policy="v2", prev="v1", mutate=None, slot="next", runtime=rpb.FLOOR_NAME,
                                after=(1, 1), boots=False, start="accept-v1", lines=("BOOT:FAIL:FLOOR_ATTRIBUTES",)),
    # A root-signed v3 naming v2 that drops v2's TEST tombstone is refused.
    "restore-revoked": dict(policy="v3-restore", prev="v2", mutate=None, slot="old", after=(1, 2), boots=False,
                            lines=("BOOT:POLICY:VERSION:3", "BOOT:POLICY:FLOOR:2", "BOOT:POLICY:LINEAGE:REVOCATION",
                                   "BOOT:FAIL:POLICY_LINEAGE")),
    # A self-consistent foreign chain: v2-broken does succeed v1-alt, but v1-alt
    # is not the anchored policy.
    "foreign-lineage": dict(policy="v2-broken", prev="v1-alt", mutate=None, slot="next", after=(1, 1), boots=False,
                            start="accept-v1",
                            lines=("BOOT:POLICY:VERSION:2", "BOOT:POLICY:FLOOR:1", "BOOT:POLICY:LINEAGE:ANCHOR",
                                   "BOOT:FAIL:POLICY_LINEAGE")),
    # A newer policy over an anchor needs the anchored predecessor on the ESP.
    "prev-missing": dict(policy="v2", mutate=None, slot="next", after=(1, 1), boots=False, start="accept-v1",
                         lines=("BOOT:POLICY:VERSION:2", "BOOT:POLICY:FLOOR:1", "BOOT:POLICY:LINEAGE:MISSING",
                                "BOOT:FAIL:POLICY_LINEAGE")),
    "prev-oversized": dict(policy="v2", prev="v1", prev_mutate="exceed-buffer", mutate=None, slot="next",
                           after=(1, 1), boots=False, start="accept-v1",
                           lines=("BOOT:POLICY:VERSION:2", "BOOT:POLICY:FLOOR:1", "BOOT:POLICY:LINEAGE:READ",
                                  "BOOT:FAIL:POLICY_LINEAGE")),
    # A binding of the wrong length is zeroed and refused as FORMAT, never trusted.
    "bind-oversized": dict(policy="v2", mutate=None, slot="next", binding_mutate="append", after=(1, 2), boots=False,
                           lines=(*accepted(2, 2, 1), "BOOT:SLOT:A:REJECTED:BINDING:FORMAT", EMPTY_B,
                                  "BOOT:FAIL:NO_VALID_SLOT")),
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
    elif change == "exceed-buffer":
        data += bytes(MAX_FILE_SIZE + 1 - len(data))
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
    for name, (signers, version, predecessor) in POLICIES.items():  # predecessors come first
        extra = ("--predecessor", str(OUT / f"policy-{predecessor}.bin")) if predecessor else ()
        ru.update_tool(env, "policy-test", "--keys", keys, "--signers", signers, "--version", str(version),
                       *extra, "--out", str(OUT / f"policy-{name}.bin"))
    for binding in BINDINGS:
        manifest, policy = binding.split("-", 1)
        ru.update_tool(env, "binding-test", "--keys", keys, "--label", MANIFESTS[manifest],
                       "--policy", str(OUT / f"policy-{policy}.bin"), "--manifest", str(OUT / f"m-{manifest}.bin"),
                       "--out", str(OUT / f"bind-{binding}.bin"))


def with_runtime_access(variables: bytes, name: bytes) -> bytes:
    """The store with EFI_VARIABLE_RUNTIME_ACCESS added to the one live record of
    `name` (a floor an OS could rewrite after ExitBootServices)."""
    data, index, changed = bytearray(variables), variables.find(name), 0
    while index >= 0:
        start = index - rpb.VAR_HEADER
        if (start >= 0 and data[start:start + 2] == b"\xaa\x55" and data[start + 2] == rpb.VAR_ADDED
                and struct.unpack_from("<I", data, start + 36)[0] == len(name)
                and data[start + 44:start + 60] == rpb.FLOOR_GUID):
            attributes, = struct.unpack_from("<I", data, start + 4)
            struct.pack_into("<I", data, start + 4, attributes | RUNTIME_ACCESS)
            changed += 1
        index = variables.find(name, index + 1)
    if changed != 1:
        raise ValueError(f"expected one live record to change, found {changed}")
    return bytes(data)


def anchor(variables: bytes) -> tuple[int, str] | None:
    """(policy version, body digest hex) of the live 120-byte policy anchor."""
    live = [data for state, _, data in rpb.floor_records(variables, POLICY_ANCHOR_NAME) if state == rpb.VAR_ADDED]
    if len(live) > 1:
        raise ValueError("more than one live policy anchor record")
    if not live:
        return None
    if len(live[0]) != 120 or live[0][:8] != b"B03ANC01":
        raise ValueError("malformed policy anchor")
    return int.from_bytes(live[0][40:48], "little"), live[0][56:88].hex()


def floors(variables: bytes) -> tuple[int | None, int | None]:
    stored = anchor(variables)
    return rpb.live_floor(variables), stored[0] if stored else None


def records(variables: bytes) -> list:
    return [[[s, a, d.hex()] for s, a, d in rpb.floor_records(variables, name)]
            for name in (rpb.FLOOR_NAME, POLICY_ANCHOR_NAME)]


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
    if case.get("prev"):
        previous = (OUT / f"policy-{case['prev']}.bin").read_bytes()
        (run_dir / "esp/policy-prev.bin").write_bytes(mutate(previous, case.get("prev_mutate")))
    binding = case.get("binding", f"{case['slot']}-{case['policy']}")
    if binding is not None and (OUT / f"bind-{binding}.bin").exists():
        envelope = (OUT / f"bind-{binding}.bin").read_bytes()
        (run_dir / "esp/bind-a.bin").write_bytes(mutate(envelope, case.get("binding_mutate")))
    shutil.copy2(firmware()[0], run_dir / "OVMF_CODE.fd")
    vars_path = state_dir / "OVMF_VARS.fd"
    if case.get("runtime"):
        vars_before = with_runtime_access(vars_before, case["runtime"])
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
        report.update(command=qemu_report_command(args), raw_qemu_exit=rc, timed_out=timed_out,
                      duration_s=time.monotonic() - start,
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
            raise ValueError("a refused boot wrote a floor or anchor variable")
        if anchor(vars_after) != anchor(vars_before):
            body = (OUT / f"policy-{case['policy']}.bin").read_bytes()[:-SIGNATURES]
            if anchor(vars_after)[1] != disk.sha256(body):
                raise ValueError("the anchored digest is not the accepted policy body")
        report["passed"] = source_hash() == frozen
    except Exception as error:
        report["error"] = report_error(error)
    path = OUT / f"{name}.json"
    save_json(path, report)
    print(f"B04 policy-ingress {name}: passed={report['passed']} raw={report.get('raw_qemu_exit')} "
          f"{build_reference(path, ROOT)}")
    if "error" in report:
        print(report["error"])
    return report, vars_after


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.parse_args()
    if not OUT.is_relative_to(ROOT):
        # shortcut: run_update.qemu_command passes repository-relative paths; extend it if external builds are needed
        raise SystemExit("error: NOS_BUILD_DIR must lie inside the repository for this runner")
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
            states["template"] = template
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
            print(f"error: restoring normal artifacts failed: {report_error(exc)}", file=sys.stderr)
    summary = dict(schema_version=1, source_sha256=frozen, cases=[r["case"] for r in results],
                   passed=len(results) == len(CASES) and all(r["passed"] for r in results))
    save_json(OUT / "summary.json", summary)
    print(f"B04 policy-ingress passed={summary['passed']} cases={len(results)}/{len(CASES)}")
    if restore_error is not None:
        return 2
    return 0 if summary["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
