#!/usr/bin/env python3
"""Run the A03 task-grant broker with and without the fixture grant.

Cases `volume`/`volume-denied` (A03-T2c-2) run the broker as sole client of a
read-only volume domain 0 over a fresh `seeded-read` image attached writable;
the image must be byte-identical to a fresh seed afterwards. Case `fault`
(A03-T2c-3) ends the owner by a ring-3 #UD; its grants must still be retired.
Case `volume-session-observe` (A03 slice K, #536) is the `volume` flow plus the
session probes, judged by the kernel from its own call log.
Case `volume-ks1` (A03 KS, #536) is the sign-out case: a labelled TEST session
service in slot 5 retires the owner's session; the kernel judges the exact
per-slot session-call counts, which this runner asserts line by line. Case
`volume-ks3` is the lock and unlock case on the same TEST service. Case
`volume-ks4` switches to the peer session and back; both READs are denied.
Case `volume-ks5` denies a user-2 helper's forged owner claim before volume
access, while its two D1 handle negatives remain under the helper slot.
Expected-red cases (raw 35, B I5/I1a): `volume-ks-i5` ends the ready issuer by
a real exit; `volume-ks-i5-fault` ends it by #UD after the same cue and must
show no exit witness; `volume-ks-i1a-forged` forges the injector's captured
volume PID to the issuer's and must fail closed before any injected call."""
from __future__ import annotations
import argparse
import hashlib
import json
import re
import tempfile
from pathlib import Path
from common import BUILD, save_json, source_hash, with_acpi_markers, without_acpi_diagnostics
from run import run_guest
import volume_disk

BOOT = ("BOOT:EBS_OK", "KERNEL:ENTRY", "BOOTINFO:OK", "KS-01:PASS", "KS-02:PASS", "KS-03:PASS", "M2:PASS")
NORMAL = ("TASKGRANT:OWNER_READ:PASS", "TASKGRANT:OWNER_LIMITS:PASS",
          "TASKGRANT:HELPER_DENIED:PASS", "TASKGRANT:CLOSE_REVOKES:PASS",
          "TASKGRANT:FORGED_RETIRE_DENIED:PASS", "TASKGRANT:EXIT_RETIRES:PASS")
DENIED = ("TASKGRANT:DENIED:PASS", "TASKGRANT:HELPER_DENIED:PASS")
END = ("TASKGRANT:CLEANUP:PASS", "TASKGRANT:PASS", "M1:PASS")
VOLUME_START = ("TASKGRANT:VOLUME_READ_ONLY:PASS", "TASKGRANT:NO_VOLUME_HANDLE:PASS")
VOLUME_NORMAL = ("TASKGRANT:VOLUME_READ_OK:PASS", "TASKGRANT:OWNER_READ:PASS",
                 "TASKGRANT:OWNER_LIMITS:PASS", "TASKGRANT:UNKNOWN_OBJECT_DENIED:PASS",
                 "TASKGRANT:FORGED_ACTOR_DENIED:PASS", "TASKGRANT:HELPER_DENIED:PASS",
                 "TASKGRANT:CLOSE_REVOKES:PASS", "TASKGRANT:FORGED_RETIRE_DENIED:PASS",
                 "TASKGRANT:EXIT_RETIRES:PASS")
FEATURES = {"normal": "native-task-grant", "denied": "test-task-grant-denied",
            "fault": "test-task-grant-fault",
            "volume": "native-task-grant-volume", "volume-denied": "test-task-grant-volume-denied",
            "volume-session-observe": "test-task-grant-volume-session-observe",
            "volume-ask": "test-task-grant-volume-ask",
            "volume-ask-denied": "test-task-grant-volume-ask-denied",
            "volume-ask-timeout": "test-task-grant-volume-ask-timeout",
            "volume-ask-unowned": "test-task-grant-volume-ask-unowned",
            "volume-helper-same-session": "test-task-grant-volume-helper-same-session",
            "volume-ask-helper-same-session": "test-task-grant-volume-ask-helper-same-session",
            "volume-ks1": "test-task-grant-volume-ks1",
            "volume-ks1-n5b": "test-task-grant-volume-ks1-n5b",
            "volume-ks1-n15": "test-task-grant-volume-ks1-n15",
            "volume-ks3": "test-task-grant-volume-ks3",
            "volume-ks4": "test-task-grant-volume-ks4",
            "volume-ks5": "test-task-grant-volume-ks5",
            "volume-ks-i5": "test-task-grant-volume-ks-i5",
            "volume-ks-i5-fault": "test-task-grant-volume-ks-i5-fault",
            "volume-ks-i1a-forged": "test-task-grant-volume-ks-i1a-forged"}
# A03 KS (#536; B I1a-I1d, A c7389340632): exact kernel counts per slot and call
# 0xD0-0xD4, then the NoSys answers; slot 2 is kernel-injected, slot 4 not run.
KS_NEGATIVE = "0,0,1,1,1"
KS_INJECTED_IDENTITY = "TASKGRANT:KS_INJECTED_IDENTITY:PASS"
KS1 = (f"TASKGRANT:KS_CALLS:0:2,2,1,1,1:{KS_NEGATIVE}",
       f"TASKGRANT:KS_CALLS:1:{KS_NEGATIVE}:{KS_NEGATIVE}",
       "TASKGRANT:KS_CALLS:2:0,0,0,0,0:0,0,0,0,0",
       f"TASKGRANT:KS_CALLS:3:{KS_NEGATIVE}:{KS_NEGATIVE}",
       "TASKGRANT:KS_CALLS:5:0,0,0,0,1:0,0,0,0,0",
       f"TASKGRANT:KS_INJECTED:2:{KS_NEGATIVE}:{KS_NEGATIVE}",
       "TASKGRANT:KS1_SIGN_OUT:PASS", "TASKGRANT:KS_ISSUER_GATE:PASS",
       "TASKGRANT:KS_ISSUER_HOLDER:PASS", "TASKGRANT:KS_INJECTED_NEGATIVE:PASS",
       "TASKGRANT:KS_DIALOG_NEGATIVE:NOT_RUN:SLOT4_NEVER_SPAWNED")
# KS3 lock and unlock: exactly 6 broker session calls (A c7389340632) and the
# service's two 0xD3 calls.
KS3 = (f"TASKGRANT:KS_CALLS:0:3,3,1,1,1:{KS_NEGATIVE}", *KS1[1:4],
       "TASKGRANT:KS_CALLS:5:0,0,0,2,0:0,0,0,0,0", KS1[5],
       "TASKGRANT:KS3_LOCK_UNLOCK:PASS", *KS1[7:])
# KS4: setup 1, (a) session_of + sweep 2, (b) session_of 1; the
# service's K1/K2/K2 and K2/K1 transitions make five 0xD3 calls.
KS4 = (f"TASKGRANT:KS_CALLS:0:3,1,1,1,1:{KS_NEGATIVE}", *KS1[1:4],
       "TASKGRANT:KS_CALLS:5:0,0,0,5,0:0,0,0,0,0", KS1[5],
       "TASKGRANT:N8A_SWITCH:PASS", "TASKGRANT:N8B_RETURN:PASS",
       "TASKGRANT:KS4_SWITCH:PASS", *KS1[7:])
# KS5: setup 1 + helper session_of 1 + sweep query 1. The helper's two
# D1 calls fail at handle validation and do not test stale-key rejection.
KS5 = (f"TASKGRANT:KS_CALLS:0:2,1,1,1,1:{KS_NEGATIVE}", *KS1[1:3],
       f"TASKGRANT:KS_CALLS:3:0,2,1,1,1:{KS_NEGATIVE}",
       "TASKGRANT:KS_CALLS:5:0,0,0,0,0:0,0,0,0,0", KS1[5],
       "TASKGRANT:KS5_QUERY_NEGATIVES:PASS", "TASKGRANT:KS5_FORGED_IDENTITY:PASS",
       *KS1[7:])
# N5B keeps KS1(a) and adds one queued capless owner READ before retirement.
# Its post-retirement denial adds one D0 and no D1; the service still retires once.
N5B = (f"TASKGRANT:KS_CALLS:0:3,2,1,1,1:{KS_NEGATIVE}", *KS1[1:6],
       KS1[6], "TASKGRANT:N5B_QUEUED_DENIED:PASS", *KS1[7:])
# N15: owner exits normally after (a); the service retires the now-empty
# K1 (zero kills) and immediately reopens manifest user 1 with generation +1.
N15 = (KS1[0], *KS1[1:4],
       "TASKGRANT:KS_CALLS:5:0,0,1,0,1:0,0,0,0,0", KS1[5],
       "TASKGRANT:N15_EMPTY_RETIRE:PASS", *KS1[7:])
KS_CASES = {"volume-ks1": (KS1, "TASKGRANT:CASE:VOLUME_KS1:PASS"),
            "volume-ks1-n5b": (N5B, "TASKGRANT:CASE:VOLUME_KS1_N5B:PASS"),
            "volume-ks1-n15": (N15, "TASKGRANT:CASE:VOLUME_KS1_N15:PASS"),
            "volume-ks3": (KS3, "TASKGRANT:CASE:VOLUME_KS3:PASS"),
            "volume-ks4": (KS4, "TASKGRANT:CASE:VOLUME_KS4:PASS"),
            "volume-ks5": (KS5, "TASKGRANT:CASE:VOLUME_KS5:PASS")}
# B I5: an issuer exit or fault before the case ends is terminal (raw 35).
KS_ISSUER_ENDED = "TASKGRANT:FAIL:KS_ISSUER_ENDED"
I5_READY = "TASKGRANT:KS_I5_ISSUER_READY:PASS"
I5_EXIT = "TASKGRANT:KS_I5_ISSUER_EXIT:OBSERVED"
I5_CASE = "volume-ks-i5"
I5_REQUIRED = BOOT + (KS_INJECTED_IDENTITY,) + VOLUME_START + ("TASKGRANT:MANIFEST:PASS",
                                     I5_READY, I5_EXIT, KS_ISSUER_ENDED)
# B I5 fault mutant: the same READY and cue, then only the fault path's
# terminal failure; the exit witness must be absent.
I5_FAULT_CASE = "volume-ks-i5-fault"
I5_FAULT_REQUIRED = I5_REQUIRED[:-2] + (KS_ISSUER_ENDED,)
# B I1a mutant: the forged captured PID fails the identity recheck before any
# injected 0xD2-0xD4 call, so nothing follows the boot prefix.
KS_IDENTITY_FAIL = "TASKGRANT:FAIL:KS_INJECTED_IDENTITY"
I1A_FORGED_CASE = "volume-ks-i1a-forged"
I1A_FORGED_REQUIRED = BOOT + (KS_IDENTITY_FAIL,)
# Expected-red cases: exact sequence, the one permitted failure, report labels.
NEGATIVE = {
    I5_CASE: (I5_REQUIRED, KS_ISSUER_ENDED,
              {"guest_outcome": "issuer_ended", "issuer_end_path": "exit"}),
    I5_FAULT_CASE: (I5_FAULT_REQUIRED, KS_ISSUER_ENDED,
                    {"guest_outcome": "issuer_ended", "issuer_end_path": "fault"}),
    I1A_FORGED_CASE: (I1A_FORGED_REQUIRED, KS_IDENTITY_FAIL,
                      {"guest_outcome": "identity_refused", "mutant": "forged_volume_pid"}),
}
# Each of these appears exactly as often as in the selected sequence.
NEGATIVE_MARKERS = (I5_READY, I5_EXIT, KS_ISSUER_ENDED, KS_INJECTED_IDENTITY, KS_IDENTITY_FAIL)
# Only the K case may print these; the other volume cases must not.
PROBE = ("TASKGRANT:SESSION_BOOTSTRAP:PASS", "TASKGRANT:SESSION_OF:PASS",
         "TASKGRANT:SESSION_N2:PASS", "TASKGRANT:SESSION_N3:PASS",
         "TASKGRANT:SESSION_ISSUE_ABSENT:PASS")
ASK_ROUTE = "TASKGRANT:ASK_ROUTE:PASS"
N7_ASK = "TASKGRANT:N7_OTHER_USER_ASK:PASS"
# N7a (B1): no recorded domain owner; exclusive to volume-ask-unowned.
N7A = "TASKGRANT:N7A_UNOWNED_DENIED:PASS"
# N9: the helper shares the owner's session; exclusive to volume-helper-same-session.
N9 = "TASKGRANT:N9_SAME_SESSION_HELPER_DENIED:PASS"
# N9 ask (B n1): the same-session helper's ask is prompted under its own PID.
N9_ASK = "TASKGRANT:N9_ASK_HELPER_PROMPTED:PASS"
# Both N9 cases print the owner-live word at the helper's exit.
N9_CASES = ("volume-helper-same-session", "volume-ask-helper-same-session")
# Its helper reads on its own grant, so the two helper-denial claims are absent.
VOLUME_ASK_SAME = tuple(m for m in VOLUME_NORMAL if m not in ("TASKGRANT:FORGED_ACTOR_DENIED:PASS",
                                                             "TASKGRANT:HELPER_DENIED:PASS"))
ASK_CASES = ("volume-ask", "volume-ask-denied", "volume-ask-timeout", "volume-ask-unowned",
             "volume-ask-helper-same-session")
# Explicit per volume case: the outcome markers and the case marker.
VOLUME_CASES = {"volume": (VOLUME_NORMAL, "TASKGRANT:CASE:VOLUME:PASS"),
                "volume-denied": (DENIED, "TASKGRANT:CASE:VOLUME_DENIED:PASS"),
                "volume-session-observe": (VOLUME_NORMAL,
                                           "TASKGRANT:CASE:VOLUME_SESSION_OBSERVE:PASS"),
                # A03 slice 1: the owner's grants come from OP_ASK through the
                # TEST dialog stub (allow or explicit deny), not fixture words.
                "volume-ask": (VOLUME_NORMAL + (ASK_ROUTE, N7_ASK), "TASKGRANT:CASE:VOLUME_ASK:PASS"),
                "volume-ask-denied": (DENIED + (ASK_ROUTE, N7_ASK),
                                      "TASKGRANT:CASE:VOLUME_ASK_DENIED:PASS"),
                # D3: the silent stub; the deadline is the labelled TEST value.
                "volume-ask-timeout": (DENIED + (ASK_ROUTE, N7_ASK),
                                       "TASKGRANT:CASE:VOLUME_ASK_TIMEOUT:PASS"),
                # N7a: broker word 472 = 0; both owner routes denied, zero prompts.
                "volume-ask-unowned": (DENIED + (ASK_ROUTE, N7_ASK, N7A),
                                       "TASKGRANT:CASE:VOLUME_ASK_UNOWNED:PASS"),
                # N9: same session and user as the owner, other PID; log unchanged.
                "volume-helper-same-session": (VOLUME_NORMAL + (N9,),
                                               "TASKGRANT:CASE:VOLUME_HELPER_SAME_SESSION:PASS"),
                # N9 ask: one extra prompt for the helper's own PID; its READ and CLOSE are OK.
                "volume-ask-helper-same-session": (VOLUME_ASK_SAME + (ASK_ROUTE, N9_ASK),
                                                   "TASKGRANT:CASE:VOLUME_ASK_HELPER_SAME_SESSION:PASS")}
NUMERIC = re.compile(r"TASKGRANT:[A-Z0-9_]+:[0-9]{20}")
VOLUME_NUMBERS = frozenset(f"TASKGRANT:{label}:" for label in (
    "VOLUME_STARTUP_READ_SECTORS", "VOLUME_READ_SECTORS", "VOLUME_CALLS", "VOLUME_REJECTED",
    "STARTUP_DISK_READS", "DISK_READS"))
KS_NUMBERS = frozenset(f"TASKGRANT:{label}:" for label in ("STARTUP_DISK_READS", "DISK_READS"))
# K case only: the kernel's own count of the broker's serve session calls.
SERVE_CALLS = "TASKGRANT:SESSION_SERVE_CALLS:"
# Timeout case only: the TEST deadline, printed so the evidence labels it.
TEST_DEADLINE = "TASKGRANT:ASK_TEST_DEADLINE_TICKS:"
N7_HELPER_OF = "TASKGRANT:N7_HELPER_SESSION_OF:"
# Ask cases: the dialog path's own count, recorded, not bounded (tick-dependent).
N7_HELPER_DIALOG_OF = "TASKGRANT:N7_HELPER_DIALOG_SESSION_OF:"
# N9 only: 1 when the owner was still live as the helper exited.
N9_OWNER_LIVE = "TASKGRANT:N9_OWNER_LIVE_AT_HELPER_EXIT:"
OWNER = "TASKGRANT:OWNER_COUNTER:"
HELPER = "TASKGRANT:HELPER_COUNTER:"

def number(line: str, label: str) -> int:
    match = re.fullmatch(re.escape(label) + r"([0-9]{20})", line)
    if not match:
        raise ValueError(f"malformed numeric evidence: {label}")
    return int(match.group(1))


def verify_negative_guest(case: str, guest: dict) -> None:
    """Accept only the selected deliberate failure, never a guest pass."""
    required, failure, _ = NEGATIVE[case]
    if (guest.get("raw_qemu_exit") != 35 or guest.get("expected_exit") != 35
            or guest.get("timed_out") is not False or guest.get("passed") is not True
            or guest.get("artifact_binding_passed") is not True):
        raise ValueError(f"{case}: expected-red guest outcome or artifact binding mismatch")
    lines = without_acpi_diagnostics(guest.get("stdout", "")).splitlines()
    if any(lines.count(marker) != required.count(marker) for marker in NEGATIVE_MARKERS):
        raise ValueError(f"{case}: ready/exit/failure marker missing, extra or duplicated")
    if any("PANIC" in line or ("FAIL" in line and line != failure) for line in lines):
        raise ValueError(f"{case}: unrelated failure or panic")
    if any(line in ("TASKGRANT:PASS", "M1:PASS")
           or (line.startswith("TASKGRANT:CASE:VOLUME_KS") and line.endswith(":PASS"))
           for line in lines):
        raise ValueError(f"{case}: normal or KS case pass marker")
    if any(NUMERIC.fullmatch(line) for line in lines):
        raise ValueError(f"{case}: unexpected numeric evidence")
    try:
        start = lines.index(BOOT[0])
    except ValueError as error:
        raise ValueError(f"{case}: boot prefix missing") from error
    if any(line.startswith(("BOOT:", "KERNEL:", "BOOTINFO:", "KS-", "M2:",
                            "TASKGRANT:", "M1:")) for line in lines[:start]):
        raise ValueError(f"{case}: marker before boot")
    if tuple(lines[start:]) != required:
        raise ValueError(f"{case}: boot/negative sequence mismatch")


def verify_i5_guest(guest: dict) -> None:
    """Accept only the deliberate issuer-exit failure, never a guest pass."""
    verify_negative_guest(I5_CASE, guest)

def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--case", choices=tuple(FEATURES), required=True)
    args = parser.parse_args()
    feature = FEATURES[args.case]
    volume = args.case.startswith("volume")
    probe = args.case == "volume-session-observe"
    frozen = source_hash()
    report = {
        "schema_version": 1,
        "case": args.case,
        "source_fingerprint_version": 3,
        "source_sha256": frozen,
        "passed": False,
        "error": "run did not complete",
    }
    out = BUILD / f"native-task-grant-{args.case}.json"
    # Replace any earlier success before the guest can fail to start.
    save_json(out, report)
    manifest = json.loads((BUILD / "manifest.json").read_text())
    if manifest.get("kernel_feature") != feature or manifest.get("source_sha256") != frozen:
        raise ValueError("build the selected current task-grant profile first")
    negative = args.case in NEGATIVE
    ks = args.case in KS_CASES
    if negative:
        required = NEGATIVE[args.case][0]
    elif ks:
        cases, case_marker = KS_CASES[args.case]
        required = (BOOT + (KS_INJECTED_IDENTITY,) + VOLUME_START + ("TASKGRANT:MANIFEST:PASS",) + cases
                    + ("TASKGRANT:CLEANUP:PASS", case_marker) + END[1:])
    elif volume:
        cases, case_marker = VOLUME_CASES[args.case]
        required = (BOOT + VOLUME_START + PROBE[:1 if probe else 0] + ("TASKGRANT:MANIFEST:PASS",)
                    + (PROBE[1:4] if probe else ()) + cases
                    + ("TASKGRANT:DENIED_NO_VOLUME_REQUEST:PASS",) + (PROBE[4:] if probe else ())
                    + ("TASKGRANT:CLEANUP:PASS", case_marker) + END[1:])
    else:
        expected_cases = {"normal": NORMAL, "denied": DENIED,
                          "fault": NORMAL + ("TASKGRANT:FAULT_RETIRES:PASS",)}[args.case]
        required = BOOT + ("TASKGRANT:MANIFEST:PASS",) + expected_cases + END
    try:
        guest = run_guest(
            "native-task-grant-" + args.case,
            esp=BUILD / "esp",
            timeout=60,
            required_markers=with_acpi_markers(required),
            expected_exit=35 if negative else 33,
            forbidden_markers=("PANIC", "TASKGRANT:PASS", "M1:PASS") if negative else ("FAIL", "PANIC"),
            expected_kernel_sha256=manifest["kernel"]["sha256"],
            expected_loader_sha256=manifest["loader"]["sha256"],
            volume_variant="seeded-read" if volume else None,
        )
        report["guest"] = guest
        numbers = {}
        if negative:
            verify_negative_guest(args.case, guest)
        else:
            if any(marker in guest.get("stdout", "")
                   for marker in (I5_READY, I5_EXIT, KS_ISSUER_ENDED, KS_IDENTITY_FAIL)):
                raise ValueError("I5 marker in a normal task-grant case")
            if guest.get("passed") is not True or guest.get("raw_qemu_exit") != 33:
                raise ValueError("guest did not pass")
            lines = without_acpi_diagnostics(guest["stdout"]).splitlines()
            start = lines.index(BOOT[0])
            tail = lines[start:]
            for line in tail:
                if NUMERIC.fullmatch(line):
                    label = line[:-20]
                    if label in numbers:
                        raise ValueError(f"duplicate numeric evidence: {label}")
                    numbers[label] = number(line, label)
            structural = tuple(line for line in tail if not NUMERIC.fullmatch(line))
            if not probe and set(PROBE) & set(structural):
                raise ValueError("session probe markers outside volume-session-observe")
            expected_numbers = (KS_NUMBERS if ks else
                                VOLUME_NUMBERS | ({SERVE_CALLS} if probe else set())
                                | ({N7_HELPER_OF, N7_HELPER_DIALOG_OF} if args.case in ASK_CASES else set())
                                | ({TEST_DEADLINE} if args.case == "volume-ask-timeout" else set())
                                | ({N9_OWNER_LIVE} if args.case in N9_CASES else set())
                                if volume else {OWNER, HELPER})
            if set(numbers) != expected_numbers:
                raise ValueError("unexpected numeric evidence labels")
            # The request path queries the helper's binding exactly once per
            # request; the dialog path's re-queries are counted apart (B n1).
            if args.case in ASK_CASES and numbers[N7_HELPER_OF] != 5:
                raise ValueError("N7 helper session_of count mismatch")
            if structural != required:
                raise ValueError("task-grant evidence sequence mismatch")
        if volume:
            # Fresh seeds are byte-identical, so equality proves objects 0/1
            # (and everything else on the disk) were never written.
            with tempfile.TemporaryDirectory(dir=BUILD) as scratch:
                fresh = Path(scratch) / "fresh.img"
                volume_disk.create_image(fresh, "seeded-read")
                fresh_sha = hashlib.sha256(fresh.read_bytes()).hexdigest()
            if not (guest["volume_initial_sha256"] == guest["volume_final_sha256"] == fresh_sha):
                raise ValueError("seeded volume image changed or differs from a fresh seed")
            report.update(numbers=numbers, volume_sha256=fresh_sha)
            if TEST_DEADLINE in numbers:
                if numbers[TEST_DEADLINE] != 300:
                    raise ValueError("unexpected TEST deadline")
                # Labelled: a shortened TEST value, never the 12 000-tick product deadline.
                report.update(test_deadline_ticks=numbers[TEST_DEADLINE], test_deadline_label="TEST")
        else:
            owner_counter = numbers[OWNER]
            helper_counter = numbers[HELPER]
        # Counters are scheduler progress only. Authorization outcomes are
        # proven inside the kernel observer via the broker's exact decision log.
        if source_hash() != frozen:
            raise ValueError("source changed during task-grant run")
        if volume:
            report.update(passed=True)
            if negative:
                report.update(test_kind="expected_negative", **NEGATIVE[args.case][2],
                              criterion_claimed=False)
        else:
            report.update(passed=True, owner_counter=owner_counter, helper_counter=helper_counter)
        del report["error"]
    except Exception as error:
        report["error"] = f"{type(error).__name__}: {error}"
    save_json(out, report)
    print(f"Native task grant {args.case} accepted={report['passed']}")
    if "error" in report:
        print(report["error"])
    return 0 if report["passed"] else 1

if __name__ == "__main__":
    raise SystemExit(main())
