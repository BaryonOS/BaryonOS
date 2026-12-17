#!/usr/bin/env python3
"""Run the A03 session principal TEST fixture (K1c) in disposable QEMU.

Boots the image built by `tools/build.py --kernel-feature test-session-principal`
(contract: docs/implementation/A03-SESSION-KERNEL-FIXTURE.md). PASS needs raw
QEMU exit 33, SESSION:MANIFEST:PASS, SESSION:RETIRE:KILLED=1 and
SESSION:PRINCIPAL:PASS each exactly once and in that order, and no
SESSION:FAIL: line. The assist and census cases also need SESSION:ASSIST:PASS
or SESSION:CENSUS:PASS once, between RETIRE and PRINCIPAL. Single CPU; not SMP, GUI, sign-in or release acceptance."""
from __future__ import annotations

import argparse
import json
import re

from common import BUILD, save_json, source_hash
from run import run_guest

FEATURE = "test-session-principal"
# U04 S3b: "assist" adds one ASSIST_READ grant and checks 0xD5 assist_of; in
# "normal" the probe requires 0xD5 to answer ENOSYS.
# "census" adds a second SESSION_OBSERVE holder: every valid 0xD5 query must
# then answer Access.
CASES = {"normal": FEATURE, "assist": "test-session-assist", "census": "test-session-assist-census"}
MARKERS = ("SESSION:MANIFEST:PASS", "SESSION:RETIRE:KILLED=1", "SESSION:PRINCIPAL:PASS")
ASSIST = "SESSION:ASSIST:PASS"
CENSUS = "SESSION:CENSUS:PASS"
CASE_MARKER = {"assist": ASSIST, "census": CENSUS}


def case_markers(case: str) -> tuple[str, ...]:
    """The ordered markers one case must print exactly once."""
    extra = CASE_MARKER.get(case)
    return MARKERS[:2] + (extra,) + MARKERS[2:] if extra else MARKERS
FAIL = "SESSION:FAIL:"
FORBIDDEN = (FAIL, "PANIC", "M3:FAIL:")
EXPECTED_EXIT = 33
SHA256 = re.compile(r"[0-9a-f]{64}")


def session_lines(stdout: object) -> list[str]:
    """The fixture's own serial evidence, kept in the report on any verdict."""
    if not isinstance(stdout, str):
        return []
    return [line for line in stdout.splitlines() if line.startswith("SESSION:")]


def evaluate(stdout: object, raw_exit: object, case: str = "normal") -> list[str]:
    """Pure verdict on one guest transcript; raises ValueError on refusal."""
    if not isinstance(stdout, str):
        raise ValueError("malformed native serial output")
    if type(raw_exit) is not int or raw_exit != EXPECTED_EXIT:
        raise ValueError(f"raw QEMU exit {raw_exit!r}, expected {EXPECTED_EXIT}")
    for marker in FORBIDDEN:
        if marker in stdout:
            raise ValueError(f"forbidden serial marker {marker}")
    lines = stdout.splitlines()
    positions = []
    markers = case_markers(case)
    for other, marker in CASE_MARKER.items():
        if case != other and marker in lines:
            raise ValueError(f"unexpected {marker} outside the {other} case")
    for marker in markers:
        count = lines.count(marker)
        if count != 1:
            raise ValueError(f"expected exactly one {marker}, found {count}")
        positions.append(lines.index(marker))
    if positions != sorted(positions):
        raise ValueError("session markers are out of order")
    return session_lines(stdout)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--case", choices=tuple(CASES), required=True)
    args = parser.parse_args(argv)
    feature = CASES[args.case]
    frozen = source_hash()
    report = {
        "schema_version": 1,
        "case": args.case,
        "feature": feature,
        "source_fingerprint_version": 3,
        "source_sha256": frozen,
        "scope": "A03 session principal TEST fixture: four CPL3 processes, single CPU; "
                 "not SMP, GUI, sign-in or release acceptance",
        "passed": False,
        "error": "run did not complete",
    }
    out = BUILD / f"session-principal-{args.case}.json"
    # Replace any earlier success before the guest can fail to start.
    save_json(out, report)
    try:
        manifest = json.loads((BUILD / "manifest.json").read_text(encoding="utf-8"))
        if manifest.get("kernel_feature") != feature or manifest.get("source_sha256") != frozen:
            raise ValueError(f"build the current {feature} profile first")
        probe = manifest.get("session_principal")
        if not isinstance(probe, dict) or not SHA256.fullmatch(str(probe.get("app_sha256"))):
            raise ValueError("manifest lacks the session-probe artifact")
        guest = run_guest(
            f"session-principal-{args.case}",
            esp=BUILD / "esp",
            timeout=60,
            required_markers=("M2:PASS",) + case_markers(args.case),
            expected_exit=EXPECTED_EXIT,
            forbidden_markers=FORBIDDEN,
            expected_kernel_sha256=manifest["kernel"]["sha256"],
            expected_loader_sha256=manifest["loader"]["sha256"],
        )
        report["guest"] = guest
        report["session_lines"] = session_lines(guest.get("stdout"))
        evaluate(guest.get("stdout"), guest.get("raw_qemu_exit"), args.case)
        if guest.get("passed") is not True:
            raise ValueError("guest expectation failed; inspect retained serial/stderr")
        if source_hash() != frozen:
            raise ValueError("source changed during the session principal run")
        report["passed"] = True
        del report["error"]
    except Exception as error:
        report["error"] = f"{type(error).__name__}: {error}"
    save_json(out, report)
    print(f"Native session principal {args.case} accepted={report['passed']}")
    if "error" in report:
        print(report["error"])
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
