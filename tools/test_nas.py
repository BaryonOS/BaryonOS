#!/usr/bin/env python3
"""Local NAS normal/cold, interrupt/repair, offline/resume, revoke-window and volume-fault acceptance using real guest IPC and an independent disk oracle."""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time
import uuid

from build import build
from common import ROOT, BUILD, environment, firmware, qemu_machine, save_json, sha256, source_hash
from evidence_paths import Scrubber, qemu_report_command
from run_fpu import BOOT, private_path
from run_system import check_esp, check_image
import volume_disk

sys.path.insert(0, str(ROOT / "services/nas/native-probe"))
sys.path.insert(0, str(ROOT / "services/nas/native-probe/tests"))
from disk_oracle import (check_image as check_nas_disk, check_interrupted_image, check_resume_image,
                         check_revoke_window_image, check_volume_fault_image, VOLUME_FAULT_ORACLE,
                         check_invite_refusal_image)
import replay_handoff

FEATURES = {"normal": "native-system-nas-probe", "recover": "test-system-nas-recover",
            "interrupt": "test-system-nas-interrupt", "repair": "test-system-nas-repair",
            "offline": "test-system-nas-offline", "resume": "test-system-nas-resume",
            "revoke_interrupt": "test-system-nas-revoke-interrupt",
            "revoke_repair": "test-system-nas-revoke-repair",
            # P04 box 5: a TEST-only volume-service Io at revoke's PURGE or
            # COMMIT on the offline image, then a cold boot on the result that
            # reuses an existing stage: revoke repair, or offline resume.
            "fault_purge": "test-system-nas-fault-purge",
            "fault_purge_repair": "test-system-nas-revoke-repair",
            "fault_commit": "test-system-nas-fault-commit",
            "fault_commit_resume": "test-system-nas-resume",
            # P04 box 1: read-only cold boots on the normal image whose
            # administrator is unbound, Locked, or another FIXTURE user.
            "admin_unbound": "test-system-nas-admin-unbound",
            "admin_locked": "test-system-nas-admin-locked",
            "recover_other_user": "test-system-nas-recover-other-user",
            # P04 box 2 (LP-21): the normal flow on a new disk plus the
            # read-only screen in the administrator session, or unbound.
            "overview": "test-system-nas-overview",
            "overview_unbound": "test-system-nas-overview-unbound",
            # R41/FR-P01-S1: native invitation refusals on a new disk (forged
            # nonce, wrong ingress, replay, and the product 6000-tick expiry).
            "invite_refusal": "test-system-nas-invite-refusal",
            # P02 step 3b (a2): the normal flow on a new disk plus one
            # kernel-injected administrator SEND on the guest's shared KEY1
            # RECV; the guest must drop its message as an unknown sender.
            "key1_spoof": "test-system-nas-key1-spoof"}
# Cases that reuse another stage's kernel feature print that stage's markers.
STAGE_OF = {"fault_purge_repair": "revoke_repair", "fault_commit_resume": "resume"}
# Stages that boot their parent's disk read-only and must leave it unchanged.
READ_ONLY = ("recover", "admin_unbound", "admin_locked", "recover_other_user")
# P04 box 1: only the NAS's ingress refusal counts as a denied right there.
REFUSAL = ("admin_unbound", "admin_locked", "recover_other_user")
# P04 box 2: the stages with the screen role in slot 4.
SCREEN = ("overview", "overview_unbound")
# The only stages whose nas-volume must carry the TEST-only volume fault.
VOLUME_FAULT = ("fault_purge", "fault_commit")
# Each non-root stage boots on its passing same-source parent's exact disk.
# P04-T1 interrupt/repair, P02-T3 offline/resume and the P04 revoke window
# use no token handoff.
NO_HANDOFF = ("interrupt", "repair", "offline", "resume", "revoke_interrupt", "revoke_repair",
              "fault_purge", "fault_purge_repair", "fault_commit", "fault_commit_resume",
              *REFUSAL, *SCREEN, "invite_refusal", "key1_spoof")
PARENTS = {"recover": "normal", "repair": "interrupt", "resume": "offline",
           "revoke_repair": "revoke_interrupt", "fault_purge": "offline",
           "fault_purge_repair": "fault_purge", "fault_commit": "offline",
           "fault_commit_resume": "fault_commit", "admin_unbound": "normal",
           "admin_locked": "normal", "recover_other_user": "normal"}
# Expected (ok, error) RPC replies for administrator, NAS and guest. Cold: the
# exact-token COMMIT replay adds one Stale reply at NAS and guest. Interrupt
# (P04-T1, LP-25): the NAS dies before answering evict. Repair: no replay.
COUNTS = {"normal": [(16, 1), (27, 7), (11, 6)], "recover": [(4, 0), (4, 5), (0, 5)],
          "interrupt": [(2, 0), (6, 2), (4, 2)], "repair": [(4, 0), (4, 3), (0, 3)],
          "offline": [(3, 0), (8, 2), (5, 2)], "resume": [(3, 0), (15, 2), (12, 2)],
          # Revoke window: the NAS dies before answering revoke; the repair
          # boot's Evict then writes. Same request counts as interrupt/repair.
          "revoke_interrupt": [(2, 0), (6, 2), (4, 2)], "revoke_repair": [(4, 0), (4, 3), (0, 3)],
          # Volume fault: admin UsageAt, then Revoke Unknown, Usage and
          # Shutdown ReopenRequired; the guest's two Denied probes come first.
          "fault_purge": [(1, 3), (1, 5), (0, 2)], "fault_commit": [(1, 3), (1, 5), (0, 2)]}
COUNTS["fault_purge_repair"] = COUNTS["revoke_repair"]
COUNTS["fault_commit_resume"] = COUNTS["resume"]
# One administrator UsageAt: never answered when unbound or Locked, a Denied
# reply for another user's Active session.
COUNTS.update(admin_unbound=[(0, 0), (0, 0), (0, 0)], admin_locked=[(0, 0), (0, 0), (0, 0)],
              recover_other_user=[(0, 1), (0, 1), (0, 0)])
# P04 box 2, then the screen: 4 UsageAt (2 rows, 2 NotFound), 13 Denied
# ingress refusals (RB1), 2 UsageAt and 1 Usage equal to the first rows. The
# unbound screen's one request gets no reply; the NAS counts the refusal.
COUNTS.update(overview=[(16, 1), (32, 22), (11, 6), (5, 15)],
              overview_unbound=[(16, 1), (27, 7), (11, 6), (0, 0)])
# R41/FR-P01-S1, derived from the probe script (as in the kernel arm): admin
# 3 Invite, 11 UsageAt, the S5 Revoke of offer C, Shutdown, and one Denied
# wrong-ingress Accept; guest one Accept, and Denied UsageAt, Revoke, forged
# nonce, S4's A invitation on B's namespace, S5's Accept and Open of the
# withdrawn C, replay, S4's NotFound unknown namespace, then Expired.
COUNTS["invite_refusal"] = [(16, 1), (17, 10), (1, 9)]
# The spoof message never reaches the NAS, so the normal counts hold.
COUNTS["key1_spoof"] = COUNTS["normal"]
# Wall-clock QEMU bound per stage. The invite-refusal guest waits out the
# 6000-tick product lifetime (about 60 s at 100 Hz) inside the kernel's
# 20,000-tick stage limit, so it gets an explicit margin (B condition 3).
TIMEOUT = {"invite_refusal": 360}
DEFAULT_TIMEOUT = 240
# #110 private handoff. Token bytes only ever exist in files inside a private
# 0700 directory outside the checkout; reports, serial and CI artifacts carry
# at most their SHA-256 (provenance binding, not a credential).
REPLAY_MAGIC = b"BOSRPL01"
REPLAY_PORT = "0x4f8"
REPLAY_FW_CFG = "opt/baryon-os/nas-replay"
CAPTURE_STAGE = "normal-after-stage"
# Upper bound for reading a possibly malformed normal-guest capture.
CAPTURE_LIMIT = 4096
# Token leak check (#119). Both 40-byte tokens of the pair (session =
# pair[:40], pending upload = pair[40:]) are searched separately as every
# contiguous 16-byte window, raw and as case-insensitive hex, in the exact
# QEMU stdout (COM1 serial) and stderr bytes before any decoding or write to
# the run directory. A full token always contains its windows. Real tokens
# are boot(32 random bytes, shared by session and upload) || le64(serial)
# (services/nas/native-core encode_token), so every window carries at least
# 64 random bits: an accidental match in n output bytes has probability of
# order n * 100 / 2**64, so clean runs do not fail by chance, while any copy
# of 16 or more contiguous token bytes (half a token, a truncated print) is
# caught. Because of the shared prefix, a session-only leak can also report
# an upload label and vice versa. A capture that is not exactly one
# MAGIC + 80-byte frame is treated as wholly secret: every 16-byte window of
# all captured bytes is searched (fail closed on misframing; an empty capture
# exported nothing and stays debuggable). Not detected: shorter fragments and
# other encodings (base64, decimal, separated hex, UTF-16).
TOKEN_BYTES = 40
LEAK_WINDOW = 16


def private_handoff_dir() -> Path:
    directory = Path(tempfile.mkdtemp(prefix="nos-nas-replay-"))
    try:
        directory.chmod(0o700)
        resolved, root = directory.resolve(strict=True), ROOT.resolve(strict=True)
        if resolved == root or root in resolved.parents:
            raise ValueError("NAS replay handoff directory must be outside the checkout")
    except BaseException:
        shutil.rmtree(directory, ignore_errors=True)
        raise
    return resolved


def new_private_file(path: Path) -> None:
    descriptor = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | getattr(os, "O_NOFOLLOW", 0), 0o600)
    os.close(descriptor)


def execute_raw(command, env, *, timeout):
    """Run QEMU once; return (exit, stdout bytes, stderr bytes, timed_out).

    run_volume.execute decodes output as UTF-8 with replacement, which loses
    raw token bytes; the leak check needs the exact bytes."""
    process = subprocess.Popen(command, cwd=ROOT, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    try:
        stdout, stderr = process.communicate(timeout=timeout)
        return process.returncode, stdout, stderr, False
    except subprocess.TimeoutExpired:
        process.kill()
        stdout, stderr = process.communicate()
        return process.returncode, stdout, stderr, True
    finally:
        if process.poll() is None:
            process.kill()
            process.wait()


def read_capture(capture: Path) -> bytes | None:
    """The normal guest's private debugcon bytes; None if unreadable (fail closed)."""
    try:
        return replay_handoff._private_file(capture, ROOT, CAPTURE_LIMIT)
    except replay_handoff.HandoffError:
        return None


def leak_references(captured: bytes) -> list[tuple[str, bytes]]:
    """Secret byte strings to search for, from the normal guest's capture.

    Exactly one MAGIC + 80-byte frame yields the two labelled tokens. Any
    other non-empty capture (double export, junk prefix, wrong magic, short)
    is searched as a whole, so no exported byte escapes the check."""
    body = captured[len(REPLAY_MAGIC):]
    if captured.startswith(REPLAY_MAGIC) and len(body) == 2 * TOKEN_BYTES:
        return pair_references(body)
    return [("capture", captured)] if captured else []


def pair_references(pair: bytes) -> list[tuple[str, bytes]]:
    return [("session", pair[:TOKEN_BYTES]), ("upload", pair[TOKEN_BYTES:2 * TOKEN_BYTES])]


def token_leaks(streams: dict[str, bytes], references: list[tuple[str, bytes]]) -> list[str]:
    """Labels token:stream:form (never bytes) for every leaked 16-byte window."""
    found = set()
    for stream, data in streams.items():
        lowered = data.lower()  # ASCII-only, so hex matching is case-insensitive
        for label, token in references:
            for start in range(len(token) - LEAK_WINDOW + 1):
                window = token[start:start + LEAK_WINDOW]
                if window in data:
                    found.add(f"{label}:{stream}:raw")
                if window.hex().encode("ascii") in lowered:
                    found.add(f"{label}:{stream}:hex")
    return sorted(found)


def archive_output(run: Path, stdout: bytes, stderr: bytes,
                   references: list[tuple[str, bytes]] | None) -> str:
    """Token-check the exact QEMU output, then write serial.txt/stderr.txt.

    On a leak, or without a token reference, both files only get a placeholder
    with the SHA-256 of the original bytes and the run fails."""
    streams = {"serial": stdout, "stderr": stderr}
    findings = ["reference-unavailable"] if references is None else token_leaks(streams, references)
    if findings:
        for name, data in streams.items():
            (run / f"{name}.txt").write_text(
                "REDACTED: NAS replay token check failed for this run's QEMU output; "
                "the original bytes were not written.\n"
                f"stream: {name}\nfindings: {', '.join(findings)}\n"
                f"original_length: {len(data)}\n"
                f"original_sha256: {hashlib.sha256(data).hexdigest()}\n")
        raise ValueError(f"NAS replay token check failed ({', '.join(findings)}); "
                         "serial/stderr redacted")
    serial = stdout.decode("utf-8", "replace")
    (run / "serial.txt").write_text(safe_serial_evidence(serial))
    (run / "stderr.txt").write_text(stderr.decode("utf-8", "replace"))
    return serial


def safe_serial_evidence(serial: str) -> str:
    markers = set(BOOT) | {
        "M1:PASS", "NAS:MANIFEST:PASS", "NAS:REPLAY_EXPORT:PASS",
        "NAS:REPLAY_INPUT:PASS", "NAS:GUEST_OFFLINE:PASS", "NAS:BROKERS:PASS", "NAS:CLEANUP:PASS",
        "NAS:CASE:NORMAL:PASS", "NAS:CASE:RECOVER:PASS", "NAS:PURGE_INTERRUPTED:PASS",
        "NAS:CASE:INTERRUPT:PASS", "NAS:CASE:REPAIR:PASS", "NAS:NAS_OFFLINE:PASS",
        "NAS:CASE:OFFLINE:PASS", "NAS:CASE:RESUME:PASS", "NAS:REVOKE_INTERRUPTED:PASS",
        "NAS:CASE:REVOKE_INTERRUPT:PASS", "NAS:CASE:REVOKE_REPAIR:PASS",
        "NAS:VOLUME_FAULT:PASS", "NAS:CASE:FAULT_PURGE:PASS", "NAS:CASE:FAULT_COMMIT:PASS",
        "NAS:SESSION_BOOTSTRAP:PASS", "NAS:SESSION_TARGET:PASS", "NAS:ADMIN_REFUSED:PASS",
        "NAS:CASE:ADMIN_UNBOUND:PASS", "NAS:CASE:ADMIN_LOCKED:PASS",
        "NAS:CASE:RECOVER_OTHER_USER:PASS", "NAS:OVERVIEW_GRANT:PASS",
        "NAS:SCREEN_REFUSED:PASS", "NAS:SCREEN_DONE:PASS", "NAS:SCREEN_SESSION:PASS",
        "NAS:CASE:OVERVIEW:PASS", "NAS:CASE:OVERVIEW_UNBOUND:PASS",
        "NAS:CASE:INVITE_REFUSAL:PASS", "NAS:KEY_CUSTODY:PASS", "NAS:RECOVERY_PENDING:PASS", "NAS:RECOVERY_OFFLINE:PASS",
        "NAS:INJECT:KEY1_SPOOF:PASS", "NAS:INJECT:KEY1_SPOOF_REVOKED:PASS",
        "NAS:CASE:KEY1_SPOOF:PASS",
    }
    failures = {
        "REPLAY_INPUT_ZERO", "REPLAY_INPUT", "REPLAY_INPUT_IN_NORMAL",
        "MANIFEST_ENGINE", "UNEXPECTED_EXIT", "ROLE_RESULT", "DUPLICATE_EXIT",
        "PROCESS_FAULT", "UNEXPECTED_EVENT", "TIMEOUT", "NAS_READY", "OFFLINE_FLAG",
        "INTERRUPT_RESULT", "ADMIN_EXITED", "ADMIN_NOT_WAITING", "REPAIR_STATE",
        "NAS_EXIT_FLAG", "VOLUME_FAULT_RESULT",
        "SESSION_PID_ORDER", "SESSION_ISSUE", "SESSION_OPEN", "SESSION_BIND", "SESSION_LOCK", "SESSION_ISSUE_CLOSE",
        "SESSION_ISSUE_CLOSED", "SESSION_OBSERVE", "SESSION_BOOTSTRAP", "SESSION_TARGET",
        "ENGINE_CLEANUP", "REFUSAL_EXITED", "SESSION_REFUSAL", "REFUSAL_UNRUN", "CLIENT_AUTHORITY",
        "SCREEN_PID_ORDER", "SCREEN_REGISTER", "OVERVIEW_GRANT", "SCREEN_RESULT",
        "SCREEN_SESSION", "KEY_CUSTODY", "KEY_SERVICE_STATE", "KEY1_DEMUX", "RECOVERY_EXIT_ORDER",
        "SPOOF_REVOKE",
        "DOMAIN0_REFUSAL", "DOMAIN1_SERVED",
    }
    number = re.compile(
        r"NAS:(?:ADMIN_PID|GUEST_PID|ROLE_SLOT|RPC_OK|RPC_ERRORS|RIGHTS_DENIED|"
        r"STACK_TOUCHED|ENTROPY_BYTES|DISK_READS|DISK_WRITES|DISK_FLUSHES|STAGE_TICKS|"
        r"ERROR:SLOT|ERROR:STEP|ERROR:DETAIL|TIMEOUT:SLOT|TIMEOUT:STEP):[0-9]{20}\Z")
    # The block broker's own report of a request that passed its deadline.
    block = re.compile(
        r"BLOCK:TIMEOUT:(?:OP:(?:READ|WRITE|FLUSH|IDENTITY|ZERO)|(?:SECTOR|WAITED_TICKS|AVAILABLE_INDEX|"
        r"USED_INDEX_TAKEN|USED_INDEX_DEVICE|DEVICE_STATUS):[0-9]{20})\Z")
    lines = serial.splitlines()
    safe = [
        line for line in lines
        if line in markers or number.fullmatch(line) or block.fullmatch(line)
        or (line.startswith("NAS:FAIL:") and line[9:] in failures)
    ]
    if len(safe) != len(lines):
        safe.append("NAS:OUTPUT:REDACTED")
    return "\n".join(safe) + ("\n" if safe else "")


def export_handoff(handoff: Path, capture: Path, raw: bytes | None, report: dict) -> dict:
    """Turn the normal VM's private debugcon capture into a bound handoff."""
    if (raw is None or len(raw) != len(REPLAY_MAGIC) + replay_handoff.TOKEN_PAIR_BYTES
            or not raw.startswith(REPLAY_MAGIC)):
        raise ValueError("NAS replay capture is not exactly one framed 80-byte pair")
    payload = raw[len(REPLAY_MAGIC):]
    if not any(payload[:40]) or not any(payload[40:]):
        raise ValueError("NAS replay capture lacks a session or upload")
    payload_path, manifest_path = handoff / "payload.bin", handoff / "manifest.json"
    for path in (payload_path, manifest_path):
        new_private_file(path)
    payload_path.write_bytes(payload)
    manifest = {"schema_version": 1, "source_commit": report["source_commit"],
                "origin_run_id": Path(report["run_directory"]).name, "origin_role": "guest",
                "origin_stage": "normal", "capture_stage": CAPTURE_STAGE, "completed": True,
                "payload_length": len(payload), "payload_sha256": hashlib.sha256(payload).hexdigest()}
    manifest_path.write_text(json.dumps(manifest, sort_keys=True))
    capture.unlink()
    replay_handoff.load_handoff(manifest_path, payload_path, ROOT, report["source_commit"],
                                manifest["origin_run_id"])
    return {"origin_run_id": manifest["origin_run_id"], "payload_sha256": manifest["payload_sha256"],
            "capture_stage": CAPTURE_STAGE}


def check_volume_features(case, report):
    """S condition 2: only the fault stages' nas-volume carries the fault."""
    expected = ["native", *(["test-volume-fault"] if case in VOLUME_FAULT else [])]
    binaries = report.get("binaries", {})
    if (binaries.get("nas-volume", {}).get("features") != expected
            or binaries.get("nas-probe", {}).get("features") != ["native"]):
        raise ValueError(f"NAS {case} ELF feature set differs from its stage")


def check_immutable(run, manifest, platform, code, variables):
    check_esp(run / "esp", manifest)
    if (sha256(run / "OVMF_CODE.fd") != platform["code_sha256"]
            or sha256(code) != platform["code_sha256"]
            or sha256(variables) != platform["vars_template_sha256"]
            or sha256(Path(platform["qemu_path"])) != platform["qemu_sha256"]):
        raise ValueError("NAS immutable execution artifacts changed")


def evaluate(case, serial, raw_exit, timed_out):
    if case not in FEATURES or type(raw_exit) is not int or raw_exit != 33 or timed_out:
        raise ValueError("NAS guest did not complete successfully")
    if any(marker in serial for marker in ("FAIL", "PANIC")):
        raise ValueError("NAS guest failure, including post-success output")
    middle = {"normal": ("NAS:MANIFEST:PASS", "NAS:REPLAY_EXPORT:PASS", "NAS:GUEST_OFFLINE:PASS"),
              "recover": ("NAS:REPLAY_INPUT:PASS", "NAS:MANIFEST:PASS"),
              "interrupt": ("NAS:MANIFEST:PASS", "NAS:PURGE_INTERRUPTED:PASS"),
              "repair": ("NAS:MANIFEST:PASS",),
              "offline": ("NAS:MANIFEST:PASS", "NAS:NAS_OFFLINE:PASS"),
              "resume": ("NAS:MANIFEST:PASS",),
              "revoke_interrupt": ("NAS:MANIFEST:PASS", "NAS:REVOKE_INTERRUPTED:PASS"),
              # P02 step 3b (c): the kernel reaps the waiting recovery principal.
              "revoke_repair": ("NAS:MANIFEST:PASS", "NAS:RECOVERY_PENDING:PASS", "NAS:RECOVERY_OFFLINE:PASS"),
              "fault_purge": ("NAS:MANIFEST:PASS", "NAS:VOLUME_FAULT:PASS"),
              "fault_commit": ("NAS:MANIFEST:PASS", "NAS:VOLUME_FAULT:PASS"),
              **{refusal: ("NAS:MANIFEST:PASS", "NAS:ADMIN_REFUSED:PASS") for refusal in REFUSAL},
              # P04 box 2: the screen reads after the guest exit; only its
              # exit (or reaping) releases the administrator.
              "overview": ("NAS:MANIFEST:PASS", "NAS:GUEST_OFFLINE:PASS", "NAS:SCREEN_DONE:PASS"),
              "overview_unbound": ("NAS:MANIFEST:PASS", "NAS:GUEST_OFFLINE:PASS",
                                   "NAS:SCREEN_REFUSED:PASS", "NAS:SCREEN_DONE:PASS"),
              # R41: no replay export and no GUEST_OFFLINE flag (K condition 3).
              "invite_refusal": ("NAS:MANIFEST:PASS",),
              # (a2): no replay export; the kernel revokes the injected SEND
              # at the administrator's exit, after the guest's.
              "key1_spoof": ("NAS:MANIFEST:PASS", "NAS:GUEST_OFFLINE:PASS",
                             "NAS:INJECT:KEY1_SPOOF_REVOKED:PASS"),
              }[STAGE_OF.get(case, case)]
    # P04 box 1: the session bootstrap closes the manifest; the kernel's own
    # session call log is judged right after the brokers (B5). P04 box 2:
    # the screen's grant is checked before the bootstrap, its session calls
    # before the target check. ADR-P02-GUEST-VOLUME-20261209 item 5(d): the
    # KEY1 custody check runs after every grant, before the bootstrap.
    # (a2) condition 3: the labelled injection precedes the custody check.
    grant = ("NAS:OVERVIEW_GRANT:PASS",) if case in SCREEN else (
        ("NAS:INJECT:KEY1_SPOOF:PASS",) if case == "key1_spoof" else ())
    middle = tuple(marker for line in middle for marker in (
        (*grant, "NAS:KEY_CUSTODY:PASS", "NAS:SESSION_BOOTSTRAP:PASS", line)
        if line == "NAS:MANIFEST:PASS" else (line,)))
    screen = ("NAS:SCREEN_SESSION:PASS",) if case in SCREEN else ()
    expected = (*BOOT, *middle, "NAS:BROKERS:PASS", *screen, "NAS:SESSION_TARGET:PASS",
                "NAS:CLEANUP:PASS", f"NAS:CASE:{STAGE_OF.get(case, case).upper()}:PASS", "M1:PASS")
    controlled = [line for line in serial.splitlines()
                  if line in BOOT or line == "M1:PASS"
                  or line.startswith(("NAS:MANIFEST:", "NAS:BROKERS:", "NAS:CLEANUP:", "NAS:CASE:",
                                      "NAS:REPLAY_", "NAS:GUEST_OFFLINE:", "NAS:PURGE_",
                                      "NAS:NAS_OFFLINE:", "NAS:REVOKE_", "NAS:VOLUME_",
                                      "NAS:SESSION_", "NAS:ADMIN_REFUSED:", "NAS:OVERVIEW_",
                                      "NAS:SCREEN_", "NAS:KEY_", "NAS:RECOVERY_",
                                      "NAS:INJECT:"))]
    if controlled != list(expected):
        raise ValueError("NAS marker sequence differs")
    numbers = []
    for line in serial.splitlines():
        if line.startswith("NAS:") and not line.endswith(":PASS"):
            match = re.fullmatch(r"NAS:([A-Z_]+):([0-9]{20})", line)
            if not match:
                raise ValueError("Malformed NAS evidence")
            numbers.append((match[1], int(match[2])))
    stage_ticks = None
    if case == "invite_refusal":
        # K condition 4: one tick count, right before the case marker.
        if not numbers or numbers[-1][0] != "STAGE_TICKS":
            raise ValueError("Missing NAS stage tick evidence")
        stage_ticks = numbers.pop()[1]
        if not 6000 <= stage_ticks < 20000:
            raise ValueError("NAS stage ticks outside the expiry and timeout bounds")
    slots = (1, 0, 3, 4) if case in SCREEN else (1, 0, 3)
    if (len(numbers) != 6 + 5 * len(slots)
            or [name for name, _ in numbers[:2]] != ["ADMIN_PID", "GUEST_PID"]):
        raise ValueError("Missing or duplicated NAS evidence")
    admin, guest = (value for _, value in numbers[:2])
    if not admin or not guest or admin == guest:
        raise ValueError("Invalid actual caller identities")
    counts = COUNTS[case]
    roles = []
    # Administrator, NAS and guest; the NAS is slot 0 since P04 box 1; the
    # screen is slot 4 in the P04 box 2 stages.
    for index, (slot, (ok, errors)) in enumerate(zip(slots, counts, strict=True)):
        group = numbers[2 + index * 5:7 + index * 5]
        if [name for name, _ in group] != [
                "ROLE_SLOT", "RPC_OK", "RPC_ERRORS", "RIGHTS_DENIED", "STACK_TOUCHED"]:
            raise ValueError("NAS role evidence order differs")
        values = [value for _, value in group]
        denied = int(slot == 0 and case in ("admin_unbound", "admin_locked")) if case in REFUSAL \
            else int(slot == 3 or (slot == 0 and case == "overview_unbound"))
        if values[:4] != [slot, ok, errors, denied] or not 1 <= values[4] <= 65536:
            raise ValueError("NAS role assertion differs")
        roles.append(dict(group))
    broker = dict(numbers[-4:])
    if list(broker) != ["ENTROPY_BYTES", "DISK_READS", "DISK_WRITES", "DISK_FLUSHES"]:
        raise ValueError("NAS broker evidence differs")
    if broker["ENTROPY_BYTES"] <= 0 or broker["DISK_READS"] <= 0:
        raise ValueError("No actual entropy/disk completion")
    writes, flushes = broker["DISK_WRITES"], broker["DISK_FLUSHES"]
    if ((case in READ_ONLY and (writes or flushes))
            or (case not in READ_ONLY and (not writes or not flushes))):
        raise ValueError("Wrong block mode/completions")
    evidence = {"admin_pid": admin, "guest_pid": guest, "roles": roles, "brokers": broker}
    if stage_ticks is not None:
        evidence["stage_ticks"] = stage_ticks
    return evidence


def report_text(text: str, handoff: Path | None) -> str:
    if handoff is not None:
        text = text.replace(str(handoff), "<handoff>")
    return Scrubber(root=str(ROOT), build=str(BUILD), home=str(Path.home())).text(text)


def published_stage(stage: dict, handoff: Path) -> dict:
    # Keep the full executable path in memory for the cold parent's platform check.
    command = [arg.replace(str(handoff), "<handoff>") for arg in qemu_report_command(stage["command"])]
    return dict(stage, command=command, platform=dict(stage["platform"], qemu_path=command[0]))


def run_case(case, parent=None, handoff=None):
    if handoff is None:
        raise ValueError("NAS runs require the private replay handoff directory")
    feature = FEATURES[case]
    frozen = source_hash()
    manifest = build(None, feature, feature)
    if manifest["source_sha256"] != frozen or not manifest.get("nas_probe"):
        raise ValueError("NAS build changed source or lacks ELF evidence")
    check_volume_features(case, manifest["nas_probe"])
    run = private_path(BUILD / "run" / f"nas-{case}-{uuid.uuid4().hex}")
    run.mkdir(parents=True, exist_ok=False)
    check_esp(BUILD / "esp", manifest)
    shutil.copytree(BUILD / "esp", run / "esp")
    check_esp(run / "esp", manifest)
    code, variables = firmware()
    shutil.copyfile(code, run / "OVMF_CODE.fd")
    shutil.copyfile(variables, run / "OVMF_VARS.fd")
    image = run / "volume.img"
    if case not in PARENTS:
        if parent is not None:
            raise ValueError(f"{case.capitalize()} NAS run must create a new disk")
        volume_disk.create_image(image, "empty")
    else:
        if (parent is None or parent.get("passed") is not True
                or parent.get("case") != PARENTS[case]
                or parent.get("source_sha256") != frozen):
            raise ValueError(f"{case.capitalize()} NAS run requires a passing same-source "
                             f"{PARENTS[case]} parent")
        source = private_path(ROOT / parent["image"], regular=True)
        check_image(source)
        if sha256(source) != parent["after_sha256"]:
            raise ValueError(f"{PARENTS[case].capitalize()} disk bytes changed before {case} run")
        shutil.copyfile(source, image)
    check_image(image)
    before = sha256(image)
    env = environment()
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if not qemu:
        raise RuntimeError("qemu-system-x86_64 not found")
    qemu = str(Path(qemu).resolve(strict=True))
    with Path(qemu).open("rb") as stream:
        if stream.read(4) != b"\x7fELF":
            raise RuntimeError("NAS gate requires the actual QEMU ELF executable in PATH, not a wrapper")
    platform = {
        "machine": qemu_machine(),
        "qemu_path": qemu,
        "qemu_sha256": sha256(Path(qemu)),
        "qemu_version": subprocess.check_output([qemu, "--version"], env=env, text=True).strip(),
        "code_sha256": sha256(code),
        "vars_template_sha256": sha256(variables),
    }
    if parent is not None and parent.get("platform") != platform:
        raise ValueError("Cold NAS platform differs from the frozen normal parent")
    if (sha256(run / "OVMF_CODE.fd") != platform["code_sha256"]
            or sha256(run / "OVMF_VARS.fd") != platform["vars_template_sha256"]):
        raise ValueError("Copied NAS firmware differs from the frozen platform")
    check_immutable(run, manifest, platform, code, variables)
    relative = run.relative_to(ROOT).as_posix()
    readonly = "on" if case in READ_ONLY else "off"
    command = [
        qemu, "-machine", platform["machine"], "-accel", "tcg,thread=single", "-cpu", "qemu64",
        "-smp", "1", "-m", "256M", "-nodefaults", "-display", "none", "-monitor", "none",
        "-serial", "stdio", "-nic", "none", "-no-reboot",
        "-drive", f"if=pflash,unit=0,format=raw,readonly=on,file={relative}/OVMF_CODE.fd",
        "-drive", f"if=pflash,unit=1,format=raw,file={relative}/OVMF_VARS.fd",
        "-drive", f"if=virtio,index=0,format=raw,readonly=on,file=fat:{relative}/esp",
        "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
        "-drive", f"if=none,id=volume,format=raw,cache=writeback,readonly={readonly},file={relative}/volume.img",
        "-device", "virtio-blk-pci,drive=volume,id=volblk,addr=0x5,disable-legacy=on,num-queues=1,queue-size=8",
        "-object", "rng-random,id=rng0,filename=/dev/urandom",
        "-device", "virtio-rng-pci,rng=rng0,id=rng,addr=0x6,disable-legacy=on,max-bytes=1048576,period=1000",
    ]
    capture = cold_input = cold_digest = payload = None
    if case in NO_HANDOFF:
        pass  # No token handoff: neither channel is attached to these VMs.
    elif case == "normal":
        # A new normal run starts a new handoff; nothing from an earlier
        # attempt may be bound to this run's cold child.
        for name in ("normal-capture.bin", "payload.bin", "manifest.json", "cold-input.bin"):
            stale = handoff / name
            if stale.exists():
                stale.chmod(0o600)
                stale.unlink()
        capture = handoff / "normal-capture.bin"
        new_private_file(capture)
        command += ["-chardev", f"file,id=nasreplay,path={capture}",
                    "-device", f"isa-debugcon,iobase={REPLAY_PORT},chardev=nasreplay"]
    else:
        origin = parent.get("replay_handoff") or {}
        bound, payload = replay_handoff.load_handoff(
            handoff / "manifest.json", handoff / "payload.bin", ROOT,
            parent["source_commit"], origin.get("origin_run_id", ""))
        if bound["payload_sha256"] != origin.get("payload_sha256"):
            raise ValueError("NAS replay handoff differs from the normal parent's binding")
        cold_input = handoff / "cold-input.bin"
        cold_digest = replay_handoff.create_cold_input(payload, cold_input, ROOT)
        command += ["-fw_cfg", f"name={REPLAY_FW_CFG},file={cold_input}"]
    report = dict(case=case, passed=False, source_sha256=frozen,
                  source_commit=subprocess.check_output(
                      ["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
                  manifest=manifest, command=command, image=image.relative_to(ROOT).as_posix(),
                  platform=platform, qemu_sha256=platform["qemu_sha256"],
                  qemu_version=platform["qemu_version"],
                  firmware_sha256={"code": sha256(run / "OVMF_CODE.fd"),
                                   "vars_template": sha256(run / "OVMF_VARS.fd")},
                  before_sha256=before, run_directory=relative)
    start = time.monotonic()
    raw, stdout, stderr, timed_out = execute_raw(command, env, timeout=TIMEOUT.get(case, DEFAULT_TIMEOUT))
    report.update(raw_qemu_exit=raw, timed_out=timed_out,
                  duration_s=time.monotonic() - start, after_sha256=sha256(image))
    try:
        # Nothing derived from QEMU output reaches the run directory before
        # this check; the cold reference is the pair bound before launch.
        if case == "normal":
            captured = read_capture(capture)
            reference = None if captured is None else leak_references(captured)
        elif case == "recover":
            captured, reference = None, pair_references(payload)
        else:
            captured, reference = None, []  # No exported token exists to search for.
        serial = archive_output(run, stdout, stderr, reference)
        check_immutable(run, manifest, platform, code, variables)
        evidence = evaluate(case, serial, raw, timed_out)
        if parent and (evidence["admin_pid"], evidence["guest_pid"]) != (
                parent["evidence"]["admin_pid"], parent["evidence"]["guest_pid"]):
            raise ValueError("Cold local caller identities changed")
        if case in ("interrupt", "repair"):
            report["oracle"] = check_interrupted_image(
                image.read_bytes(), evidence["admin_pid"], evidence["guest_pid"], case)
        elif case in ("revoke_interrupt", "revoke_repair"):
            report["oracle"] = check_revoke_window_image(
                image.read_bytes(), evidence["admin_pid"], evidence["guest_pid"], case)
        elif case in VOLUME_FAULT_ORACLE:
            report["oracle"] = check_volume_fault_image(
                image.read_bytes(), evidence["admin_pid"], evidence["guest_pid"], case)
        elif case == "invite_refusal":
            report["oracle"] = check_invite_refusal_image(
                image.read_bytes(), evidence["admin_pid"], evidence["guest_pid"])
        elif case in ("offline", "resume"):
            report["oracle"] = check_resume_image(
                image.read_bytes(), evidence["admin_pid"], evidence["guest_pid"], case)
        else:
            report["oracle"] = check_nas_disk(
                image.read_bytes(), evidence["admin_pid"], evidence["guest_pid"],
                parent["after_sha256"] if parent else None)
        report["evidence"] = evidence
        if case in NO_HANDOFF:
            pass
        elif case == "normal":
            report["replay_handoff"] = export_handoff(handoff, capture, captured, report)
        else:
            replay_handoff.verify_cold_input(cold_input, cold_digest, ROOT)
            report["replay_input"] = {"payload_sha256": cold_digest,
                                      "origin_run_id": parent["replay_handoff"]["origin_run_id"]}
        if source_hash() != frozen:
            raise ValueError("NAS source changed during execution")
        report["passed"] = True
    except (ValueError, replay_handoff.HandoffError) as error:
        report["error"] = report_text(str(error), handoff)
        # Never keep token bytes from a failed run.
        if capture is not None and capture.exists():
            capture.unlink()
    save_json(run / "result.json", published_stage(report, handoff))
    print(f"NAS {case}: passed={report['passed']} raw={raw} {relative}")
    return report


def main():
    frozen = source_hash()
    summary = {"schema_version": 1, "source_sha256": frozen, "passed": False, "stages": []}
    path = private_path(BUILD / "nas-system-gate.json")
    save_json(path, summary)
    handoff = None
    try:
        handoff = private_handoff_dir()
        by_case = {}
        for case in FEATURES:
            stage = run_case(case, by_case.get(PARENTS.get(case)), handoff)
            by_case[case] = stage
            summary["stages"].append(published_stage(stage, handoff))
            save_json(path, summary)
            if stage["passed"] is not True:
                raise ValueError(stage["error"])
        if source_hash() != frozen:
            raise ValueError("Source changed during normal/cold NAS gate")
        summary["passed"] = True
    except (ValueError, RuntimeError, OSError, subprocess.SubprocessError) as error:
        summary["error"] = report_text(f"{type(error).__name__}: {error}", handoff)
    finally:
        # Disposable-VM test handles only; never kept after the gate.
        if handoff is not None:
            shutil.rmtree(handoff, ignore_errors=True)
    save_json(path, summary)
    print(json.dumps({"passed": summary["passed"], "error": summary.get("error"),
                      "report": path.relative_to(ROOT).as_posix()}))
    return 0 if summary["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
