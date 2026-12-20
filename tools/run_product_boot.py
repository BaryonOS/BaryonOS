#!/usr/bin/env python3
"""B03 P1 native cases (ADR-B03-PRODUCT-TPM-20261217): the product trial
loader (`product-boot-test`) classifies the TPM, decides with
`update_core::trial::product_step` and boots only the slot at the UEFI floor.
Recovery slots arrive with P2, so every restricted row halts.

One disposable QEMU boot per case, on a freshly packed slot store. The floor-1
variable store is seeded by a real boot of the TEST loader (`signed-boot-test`)
on slot A v1; `nvram-reset` keeps the fresh template. Each case passes only on
the exact ordered loader/kernel markers and the raw exit, plus three no-write
oracles: the store bytes, the floor-variable records in OVMF_VARS and, where a
swtpm is attached, the `tpm_seed.observe` NV facts before and after.
Public TEST keys only; QEMU/TCG only."""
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
import run_tpm
import run_update as ru
import tpm_seed
import update_disk as disk

OUT = BUILD / "run" / "product-boot"
TIMEOUT = 300
PREFIXES = ("BOOT:", "KERNEL:", "BOOTINFO:", "M1:")
FLOOR_NAME = "NieuwOsMinVersion\0".encode("utf-16-le")
FLOOR_GUID = uuid.UUID("50402e54-a387-47bc-8f75-dcd79cd0a603").bytes_le
VAR_HEADER = 60  # edk2 AUTHENTICATED_VARIABLE_HEADER
VAR_ADDED = 0x3F
EMPTY_B = "BOOT:SLOT:B:REJECTED:FORMAT"
SEED = ("BOOT:FLOOR:0", EMPTY_B, "BOOT:SLOT:A:VERSION:1")
FLOOR_1 = ("BOOT:FLOOR:1", "BOOT:MODE:KNOWN_GOOD", "BOOT:SLOT:A:VERSION:1")
# loader: which ESP; slots: packed regions (k2 is a test-panic kernel, a
# signed but broken release); active: header hint; mutate: host tampering;
# floor: seeded floor (None = fresh template); tpm: attach a swtpm; lines:
# exact loader lines; boots: whether the healthy v1 kernel must run.
CASES = {
    "absent": dict(loader="product", slots=("a",), active="A", mutate=[], floor=1, tpm=False,
                   lines=(EMPTY_B, "BOOT:TPM:ABSENT", *FLOOR_1), boots=True),
    "regression-20261125": dict(loader="product", slots=("a", "b"), active="B", mutate=[], floor=1, tpm=False,
                                lines=("BOOT:TPM:ABSENT", "BOOT:TRIAL:REFUSED:2", *FLOOR_1), boots=True),
    "floor-slot-lost": dict(loader="product", slots=("a", "b"), active="A", mutate=[("flip_image", "A", 1000)],
                            floor=1, tpm=False,
                            lines=("BOOT:SLOT:A:REJECTED:DIGEST", "BOOT:TPM:ABSENT", "BOOT:FAIL:NO_VALID_SLOT",
                                   "BOOT:RECOVERY:REQUIRED"), boots=False),
    "nvram-reset": dict(loader="product", slots=("a",), active="A", mutate=[], floor=None, tpm=False,
                        lines=(EMPTY_B, "BOOT:TPM:ABSENT", "BOOT:FAIL:UEFI_FLOOR_MISSING",
                               "BOOT:RECOVERY:REQUIRED"), boots=False),
    "extend-fail": dict(loader="fault", slots=("a",), active="A", mutate=[], floor=1, tpm=True,
                        lines=(EMPTY_B, "BOOT:TPM:FAULT", *FLOOR_1, "BOOT:FAIL:TPM_EXTEND"), boots=False),
    "unenrolled": dict(loader="product", slots=("a",), active="A", mutate=[], floor=1, tpm=True,
                       lines=(EMPTY_B, "BOOT:FAIL:TPM_UNENROLLED", "BOOT:RECOVERY:REQUIRED"), boots=False),
}
LOADERS = {"test": "signed-boot-test", "product": "product-boot-test", "fault": "product-tpm-fault-test"}


def expected_lines(lines, boots: bool) -> list[str]:
    return [*lines, "BOOT:SIGNED:OK", *ru.BOOT, "M1:PASS"] if boots else list(lines)


def evaluate(lines, boots: bool, stdout: str, rc, timed_out: bool) -> list[str]:
    """Exact ordered markers and raw exit: 33 after a healthy kernel, 35 for a
    loader halt (the exact list already excludes KERNEL:ENTRY)."""
    kept = [line for line in stdout.splitlines() if line.startswith(PREFIXES)]
    if kept != expected_lines(lines, boots):
        raise ValueError(f"marker sequence mismatch: {kept}")
    if timed_out or rc != (33 if boots else 35):
        raise ValueError(f"raw exit {rc}, timeout {timed_out}")
    return kept


def floor_records(variables: bytes, name: bytes = FLOOR_NAME) -> list[tuple[int, int, bytes]]:
    """(state, attributes, data) of every record of the floor variable `name`
    (default NieuwOsMinVersion), deleted ones included, so an unchanged list
    proves no floor write at all."""
    records, index = [], variables.find(name)
    while index >= 0:
        start = index - VAR_HEADER
        if start >= 0 and variables[start:start + 2] == b"\xaa\x55":
            attributes, = struct.unpack_from("<I", variables, start + 4)
            name_size, data_size = struct.unpack_from("<II", variables, start + 36)
            if name_size == len(name) and variables[start + 44:start + 60] == FLOOR_GUID:
                records.append((variables[start + 2], attributes, variables[index + name_size:index + name_size + data_size]))
        index = variables.find(name, index + 1)
    return records


def live_floor(variables: bytes, name: bytes = FLOOR_NAME) -> int | None:
    live = [data for state, _, data in floor_records(variables, name) if state == VAR_ADDED]
    if len(live) > 1:
        raise ValueError("more than one live floor record")
    return int.from_bytes(live[0], "little") if live else None


def prepare(env) -> None:
    """Every loader with a healthy M1 kernel (v1); a test-panic kernel (v2)."""
    from build import build
    if OUT.exists():
        shutil.rmtree(OUT)
    OUT.mkdir(parents=True)
    for name, feature in LOADERS.items():
        manifest = build(feature, None, f"product-boot-{name}")
        if manifest["loader_feature"] != feature:
            raise ValueError("unexpected build profile")
        shutil.copytree(BUILD / "esp", OUT / f"esp-{name}")
        if (OUT / f"esp-{name}/kernel.elf").exists():
            raise ValueError("a signed loader ESP holds an unsigned kernel")
        if name == "product":
            shutil.copy2(TARGET / "x86_64-unknown-none/release/os-kernel", OUT / "k1.elf")
    build("product-boot-test", "test-panic", "product-boot-k2")
    shutil.copy2(TARGET / "x86_64-unknown-none/release/os-kernel", OUT / "k2.elf")
    for version in (1, 2):
        ru.update_tool(env, "sign", "--keys", str(ROOT / "tools/update-keys"), "--label", "TEST",
                       "--image", str(OUT / f"k{version}.elf"), "--version", str(version),
                       "--out", str(OUT / f"m{version}.bin"))


def pack(env, path, slots, active) -> None:
    args = ["pack", "--out", str(path), "--active", active, "--generation", "1"]
    for slot in slots:
        version = 1 if slot == "a" else 2
        args += [f"--slot-{slot}-manifest", str(OUT / f"m{version}.bin"),
                 f"--slot-{slot}-image", str(OUT / f"k{version}.elf")]
    ru.update_tool(env, *args)


def boot(name, loader, state_dir, qemu, env, tpm_control=None):
    run_dir = OUT / "run" / f"{name}-{uuid.uuid4().hex[:8]}"
    run_dir.mkdir(parents=True)
    shutil.copytree(OUT / f"esp-{loader}", run_dir / "esp")
    shutil.copy2(firmware()[0], run_dir / "OVMF_CODE.fd")
    args = ru.qemu_command(qemu, run_dir, state_dir)
    if tpm_control is not None:
        args += ["-chardev", f"socket,id=tpmsock,path={tpm_control.relative_to(ROOT).as_posix()}",
                 "-tpmdev", "emulator,id=tpm0,chardev=tpmsock", "-device", "tpm-crb,tpmdev=tpm0"]
    start = time.monotonic()
    rc, out, err, timed_out, _, _ = ru.execute(args, env, timeout=TIMEOUT)
    (run_dir / "serial.txt").write_text(out, encoding="utf-8")
    return dict(command=qemu_report_command(args), raw_qemu_exit=rc, timed_out=timed_out,
                duration_s=time.monotonic() - start,
                run_directory=run_dir.relative_to(ROOT).as_posix(), stdout=out, stderr=err)


def seed(env, qemu, template) -> bytes:
    """Floor 1 from a real TEST-loader boot of slot A v1 (it raises the floor)."""
    state_dir = OUT / "state" / "seed"
    state_dir.mkdir(parents=True)
    pack(env, state_dir / "store.img", ("a",), "A")
    shutil.copy2(template, state_dir / "OVMF_VARS.fd")
    result = boot("seed", "test", state_dir, qemu, env)
    evaluate(SEED, True, result["stdout"], result["raw_qemu_exit"], result["timed_out"])
    variables = (state_dir / "OVMF_VARS.fd").read_bytes()
    if live_floor(variables) != 1:
        raise ValueError(f"seed left floor {live_floor(variables)}, expected 1")
    return variables


def run_case(name, env, qemu, template, seeded, frozen) -> dict:
    case = CASES[name]
    state_dir = OUT / "state" / name
    state_dir.mkdir(parents=True)
    pack(env, state_dir / "store.img", case["slots"], case["active"])
    store = bytearray((state_dir / "store.img").read_bytes())
    ru.mutate(store, case["mutate"])
    (state_dir / "store.img").write_bytes(store)
    vars_path = state_dir / "OVMF_VARS.fd"
    if case["floor"] is None:
        shutil.copy2(template, vars_path)
    else:
        vars_path.write_bytes(seeded)
    vars_before = vars_path.read_bytes()
    report = dict(schema_version=1, case=name, loader=LOADERS[case["loader"]], started_utc=datetime.now(
        timezone.utc).isoformat(), source_sha256=frozen, expected=expected_lines(case["lines"], case["boots"]),
        floor_records_before=[[s, a, d.hex()] for s, a, d in floor_records(vars_before)], passed=False)
    try:
        if case["tpm"]:
            directory = run_tpm.fresh_state()
            report["tpm_before"] = tpm_seed.snapshot(*run_tpm.swtpm(), directory)
            with run_tpm.backend(report, directory) as control:
                report.update(boot(name, case["loader"], state_dir, qemu, env, control))
            report["tpm_after"] = tpm_seed.snapshot(*run_tpm.swtpm(), directory)
        else:
            report.update(boot(name, case["loader"], state_dir, qemu, env))
        after, vars_after = (state_dir / "store.img").read_bytes(), vars_path.read_bytes()
        report.update(store_sha256=disk.sha256(after), store_unchanged=after == bytes(store),
                      floor_records_after=[[s, a, d.hex()] for s, a, d in floor_records(vars_after)])
        report["markers"] = evaluate(case["lines"], case["boots"], report["stdout"], report["raw_qemu_exit"],
                                     report["timed_out"])
        if not report["store_unchanged"]:
            raise ValueError("the slot store changed")
        if floor_records(vars_after) != floor_records(vars_before):
            raise ValueError("the floor variable changed")
        if live_floor(vars_after) != case["floor"]:
            raise ValueError(f"live floor {live_floor(vars_after)}, expected {case['floor']}")
        if case["tpm"] and report["tpm_after"] != report["tpm_before"]:
            raise ValueError("TPM NV facts changed")
        report["passed"] = source_hash() == frozen
    except Exception as error:
        report["error"] = report_error(error)
    path = OUT / f"{name}.json"
    save_json(path, report)
    print(f"B03-P1 {name}: passed={report['passed']} raw={report.get('raw_qemu_exit')} {build_reference(path, ROOT)}")
    if "error" in report:
        print(report["error"])
    return report


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--case", action="append", choices=sorted(CASES), help="default: every case")
    args = parser.parse_args()
    if not OUT.is_relative_to(ROOT):
        # shortcut: run_update.qemu_command passes repository-relative paths; extend it if external builds are needed
        raise SystemExit("error: NOS_BUILD_DIR must lie inside the repository for this runner")
    frozen, env = source_hash(), environment()
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if not qemu:
        raise RuntimeError("qemu-system-x86_64 not found")
    template = firmware()[1]
    if floor_records(template.read_bytes()):
        raise ValueError("the OVMF variable template already holds a floor")
    results, restore_error = [], None
    try:
        prepare(env)
        seeded = seed(env, qemu, template)
        results = [run_case(name, env, qemu, template, seeded, frozen) for name in args.case or CASES]
    finally:
        from build import build
        try:
            build()  # restore the normal artifacts, as tools/test.py does
        except Exception as exc:
            restore_error = exc
            print(f"error: restoring normal artifacts failed: {report_error(exc)}", file=sys.stderr)
    if restore_error is not None:
        return 2
    return 0 if results and all(report["passed"] for report in results) else 1


if __name__ == "__main__":
    raise SystemExit(main())
