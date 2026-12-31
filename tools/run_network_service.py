#!/usr/bin/env python3
"""N01/N04 gate: isolated ring-3 processes and a causal localhost Ethernet peer.

This profile tests a reusable TCP/UDP service, not TLS, real hardware or a
full Internet policy issuer. Images, user ELFs, firmware and actual serial
bytes are bound to one unchanged source and independently rechecked at exit.
"""
from __future__ import annotations
import argparse
import hashlib
from datetime import datetime, timezone
import math
from pathlib import Path
import re
import shutil
import stat
import subprocess
import time
import threading
import uuid
from common import (ROOT, BUILD, environment, firmware, qemu_machine, sha256,
                    source_hash, without_acpi_diagnostics)
from build_users import inspect_user
import net_baseline
from evidence_paths import Scrubber, build_reference, qemu_report_command, report_error
from run_fpu import private_path, publish, publish_json, load_json
from run_system import check_esp, network_arguments
from network_service_peer import (Peer, validate_transcript, REQUESTS, RESPONSES, RESET_PROBE,
                                  MAX_FRAMES, PORT_BUDGET, MAX_EXHAUSTION_FRAMES, MAX_SWEEP_FRAMES,
                                  SWEEP_LIFETIME, SUBGRANT_REQUEST)

FEATURE = "native-net-service"
FEATURES = {"normal": FEATURE, "client-exit": "test-net-service-client-exit", "revoke": "test-net-service-revoke",
            "device-reset": "test-net-service-device-reset", "exhaustion": "test-net-service-exhaustion",
            "helper": "test-net-service-helper", "ai-deny": "test-net-service-ai-deny",
            "ai-deny-leak": "test-net-service-ai-deny-leak",
            "baseline": "test-net-service-baseline",
            "baseline-leak": "test-net-service-baseline-leak", "port-sweep": "test-net-service-port-sweep",
            "subgrant": "test-net-service-subgrant"}
# Exhaustion must finish before tick 12,000; the other native cases retain
# their existing inclusive 6,000-tick boundary and 90-second host default.
EXHAUSTION_TICK_DEADLINE = 12_000
# Port sweep: two full 65,535-port TCP sweeps plus the app checks within the
# 480-second budget (48,000 ticks at 100 Hz, also enforced by the kernel fixture).
# Local TCG runs: kernel PASS at ticks 24,817 (249.6 s) and 23,455 (236.0 s).
# Hosted runs on 25 November 2026: about 180 s on fast runners and up to about
# 325 s on slow ones (two #539 runs hit the old 32,000-tick deadline 97.6% and
# 98.4% through the post sweep), so the budget leaves about 47% over the slowest
# measured run. Wall time tracked ticks / 100 plus
# about 1.4 s, so the host watchdog stays 40 s above the guest budget and the
# kernel's own deadline fails the run first.
PORT_SWEEP_TICK_DEADLINE = 48_000
PORT_SWEEP_TIMEOUT = SWEEP_LIFETIME
BOOT = ("BOOT:EBS_OK", "KERNEL:ENTRY", "BOOTINFO:OK", "KS-01:PASS", "KS-02:PASS", "KS-03:PASS", "M2:PASS")
OFFSETS = (240, 400, 408, 416, 424, 432, 440, 448, 456, 464, 472, 480, 488, 496, 504, 512, 520, 528, 536, 544, 552)
ROLES = ("SERVICE", "APP_A", "APP_B")
REVOKE_ROLES = ROLES + ("POLICY",)
HELPER_ROLES = ROLES + ("HELPER",)
AI_ROLES = ROLES + ("AI",)
# N04 item 4: slot 1 is the subgranted helper (no app B); the kernel also
# reports service 624 and policy/helper 560 (subgrant send/open ticks).
SUBGRANT_ROLES = ("SERVICE", "APP_A", "HELPER", "POLICY")
SUBGRANT_EXTRA = {"SERVICE": 624, "POLICY": 560, "HELPER": 560}
# L01 R8 (LP-05): service words that stay zero until the AI persona has exited,
# and the persona's refused NIC, IPC and spawn attempts (kernel constants).
AI_FENCE = (416, 424, 432, 440, 448, 456, 464, 472, 480, 488, 496, 544)
AI_ATTEMPTS = {"NET": 9, "IPC": 6, "SPAWN": 7}
AI_COUNTERS = ("TX_SUBMITTED", "NET_DENIED", "IPC_DENIED", "SPAWN_DENIED", "QUEUED")
# The persona tries six distinct forged handle values (kernel AI_FORGED lines).
AI_FORGED = 6
# L01 R8b red control: a real alias the persona ignores; only the fence may stop it.
AI_LEAK = "NETSVC:FAIL:AI_SERVICE_EFFECT"
# The real SEND alias reaches the service, whose request counter (440) is the
# first fence word to move; 416-432 must still read zero.
AI_LEAK_WORD = 440
# Before normal app release, only the six sender denials may change.
HELPER_FENCE = (432, 440, 448, 456, 464, 472, 480, 488, 496, 544)
REQUIRED = BOOT + ("NETSVC:MANIFEST:PASS", "NETSVC:CLEANUP:PASS", "NETSVC:PASS", "M1:PASS")
FORBIDDEN = ("FAIL", "PANIC")
# FR-R02 diagnostic AFTER pairs as (min, max): one per client exit while the
# service lives. Max is the stored slice-2 count (revoke: POLICY, APP_A, APP_B).
# ADR-K-SCHED-CONTINUE I4 (a wake stays a hint): a client's exit record after the
# service's last reply falls before or after the service's own exit by tick
# timing, so min is only what the workload guarantees. Baseline: the designated
# hold keeps APP_B until APP_A exits. Device reset: the service exits on the reset
# ticket before either app sees dead ingress (2 of 2 runs), independent of I4.
# Subgrant: max is the first native run (POLICY, HELPER, APP_A; 9 December 2026).
# Other cases have no stored run yet; net_baseline's positional rule binds them all.
AFTER_PAIRS = {"normal": (0, 2), "revoke": (0, 3), "device-reset": (0, 0), "baseline": (1, 2),
               "subgrant": (0, 3)}


def check_after_pairs(case, count):
    low, high = AFTER_PAIRS.get(case, (0, count))
    if not low <= count <= high:
        raise ValueError("Diagnostic AFTER pair count differs from the case")
# The positive FR-R02 case: app B is held until app A, the designated client, exits.
DESIGNATED = {"baseline": "APP_A"}
# The baseline profile runs the normal workload, one app after the other.
NORMAL = ("normal", "helper", "ai-deny", "baseline")



def execute_native(command, env, *, timeout, limit=128 * 1024, on_poll=None):
    """Owned QEMU process; bounded binary pipes, lifetime and final wait.

    on_poll(stdout_bytes_so_far, process), when given, runs every 20 ms while
    QEMU lives; an exception from it propagates after QEMU is killed.

    Never normalize or replace undecodable bytes. Reader threads retain at
    most limit bytes per pipe and signal overflow so the owner kills QEMU.
    They drain/discard only until that termination unblocks both pipes.
    """
    if type(timeout) not in (int, float) or not 0 < timeout <= SWEEP_LIFETIME or type(limit) is not int or not 1 <= limit <= 128 * 1024:
        raise ValueError("Bounded native process lifetime/output required")
    process = subprocess.Popen(command, cwd=ROOT, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    buffers = [bytearray(), bytearray()]
    overflow = threading.Event()
    reader_error = []
    def reader(pipe, output):
        try:
            while True:
                # read1: whatever is available, so on_poll sees serial lines promptly.
                raw = pipe.read1(4096)
                if not raw:
                    return
                remaining = limit - len(output)
                output.extend(raw[:remaining])
                if len(raw) > remaining:
                    overflow.set()
        except OSError as error:
            reader_error.append(error)
        finally:
            pipe.close()
    threads = [threading.Thread(target=reader, args=(pipe, output), daemon=True)
               for pipe, output in zip((process.stdout, process.stderr), buffers)]
    for thread in threads:
        thread.start()
    deadline, timed_out = time.monotonic() + timeout, False
    try:
        while process.poll() is None:
            remaining = deadline - time.monotonic()
            if remaining <= 0 or overflow.is_set():
                timed_out = remaining <= 0
                process.kill()
                break
            if on_poll is not None:
                on_poll(bytes(buffers[0]), process)
            try:
                process.wait(timeout=min(0.02, remaining))
            except subprocess.TimeoutExpired:
                continue
        process.wait(timeout=2)
    finally:
        if process.poll() is None:
            process.kill()
            process.wait(timeout=2)
        for thread in threads:
            thread.join(timeout=2)
    if any(thread.is_alive() for thread in threads) or reader_error:
        raise RuntimeError("Native pipe reader did not complete cleanly")
    return process.returncode, bytes(buffers[0]), bytes(buffers[1]), timed_out, overflow.is_set()


def record_streams(directory, stdout, stderr):
    """Publish exact pipe bytes first; strict UTF-8 is required for grammar."""
    if not isinstance(stdout, bytes) or not isinstance(stderr, bytes):
        raise ValueError("Native evidence must originate as raw pipe bytes")
    for name, raw in (("serial.txt", stdout), ("stderr.txt", stderr)):
        publish(directory / name, raw)
        if private_path(directory / name, regular=True).read_bytes() != raw:
            raise ValueError("Stored native stream differs from actual bytes")
    return stdout.decode("utf-8", "strict"), stderr.decode("utf-8", "strict")

def integer(value, low=0, high=(1 << 64) - 1):
    if type(value) is not int or not low <= value <= high:
        raise ValueError("Missing/out-of-bound native integer")
    return value


def native_limits(case):
    """Inclusive observation tick ceiling and default host timeout in seconds."""
    if case not in FEATURES:
        raise ValueError("Unknown native service case")
    if case == "port-sweep":
        return (PORT_SWEEP_TICK_DEADLINE - 1, PORT_SWEEP_TIMEOUT)
    return (EXHAUSTION_TICK_DEADLINE - 1, 150) if case == "exhaustion" else (6000, 90)


def reset_sequence(found, network, exit_ticks, entropy):
    """Require a real status fault, terminal ticket, dead ingress and cleanup."""
    expected = {"NET_TX_SUBMITTED", "NET_TX_COMPLETED", "NET_RX_COMPLETED", "NET_RX_DELIVERED",
                "NET_DENIED", "NET_TX_TIMEOUTS", "NET_RESETS", "NET_RESET_ACKS",
                "NET_FAULT_TICK", "NET_FAULT_TICKET", "NET_FAULT_TX", "NET_FAULT_RX",
                "NET_FAULT_STATUS_BEFORE", "NET_FAULT_STATUS_AFTER", "NET_FAULT_BME_BEFORE",
                "NET_FAULT_BME_AFTER", "NET_TERMINAL_READS", "NET_TERMINAL_ERROR",
                "NET_FAULT_RX_ERRORS", "NET_FAULT_RX_ERROR_CODE"}
    if set(network) != expected:
        raise ValueError("Missing or unknown native reset observations")
    tick = integer(network["NET_FAULT_TICK"], 1, 6000)
    ticket = integer(network["NET_FAULT_TICKET"], 1, MAX_FRAMES)
    rx_errors = integer(network["NET_FAULT_RX_ERRORS"], 0, 1)
    fixed = {"NET_FAULT_STATUS_BEFORE": 15, "NET_FAULT_STATUS_AFTER": 0,
             "NET_FAULT_BME_BEFORE": 1, "NET_FAULT_BME_AFTER": 1,
             "NET_TERMINAL_READS": 1, "NET_TERMINAL_ERROR": 12,
             "NET_DENIED": 3 + rx_errors, "NET_TX_TIMEOUTS": 0,
             "NET_FAULT_RX_ERROR_CODE": 12 * rx_errors}
    if any(network[k] != v for k, v in fixed.items()):
        raise ValueError("Reset was not detected through the pending ticket's ordinary Io path")
    if (network["NET_TX_SUBMITTED"] != network["NET_TX_COMPLETED"] + 1
            or network["NET_FAULT_TX"] != network["NET_TX_SUBMITTED"]
            or network["NET_FAULT_RX"] != network["NET_RX_DELIVERED"]
            or network["NET_RX_COMPLETED"] != network["NET_RX_DELIVERED"]
            or not 1 <= network["NET_RESETS"] <= 2
            or network["NET_RESET_ACKS"] != network["NET_RESETS"]):
        raise ValueError("Uncertain publication replayed, receive continued or reset did not acknowledge")
    service = found["SERVICE"]
    fixed_service = {400: 1, 448: 0, 456: 0, 464: 1,
                     472: len(REQUESTS[0]) + len(RESET_PROBE), 480: 0, 488: 0, 496: 0,
                     512: 0, 520: 12 * rx_errors, 528: 0, 544: 12, 552: ticket}
    if (any(service[k] != v for k, v in fixed_service.items())
            or service[240] != (15 if rx_errors else 12) or service[504] != service[240]
            or service[416] != network["NET_TX_COMPLETED"]
            or service[424] != network["NET_RX_DELIVERED"]
            or not tick <= service[536] <= tick + 500):
        raise ValueError("Service did not terminate on the original reset ticket")
    for role in ROLES[1:]:
        app = found[role]
        exact = dict.fromkeys(OFFSETS, 0)
        exact.update({400: 1, 424: 1, 440: 1, 480: 1, 528: 1})
        if role == "APP_A":
            exact.update({448: 2, 544: 1})
            if not 1 <= app[552] <= tick:
                raise ValueError("No live app connection before device reset")
        elif app[552] != 0:
            raise ValueError("Unaffected app claimed the reset connection")
        if (any(app[k] != v for k, v in exact.items() if k not in (504, 536, 552))
                or app[536] not in (4, 9, 10)
                or not service[536] <= app[504] <= tick + 500
                or exit_ticks[role] < app[504]):
            raise ValueError("Client did not observe dead ingress within the reset bound")
    return {"processes": {r: {str(k): v for k, v in values.items()} for r, values in found.items()},
            "network": network, "entropy_bytes": entropy, "exit_ticks": exit_ticks,
            "reset_tick": tick}


def exhaustion_sequence(found, network, exit_ticks, entropy, released):
    service = found["SERVICE"]
    fixed = {424: 0, 432: 2 * PORT_BUDGET + 7, 440: 4, 448: 0, 456: 0, 464: PORT_BUDGET + 1,
             472: 0, 480: 0, 488: PORT_BUDGET + 1, 496: 3, 504: 0,
             512: 0, 520: 0, 536: 0, 544: 0, 552: 0}
    if any(service[k] != v for k, v in fixed.items()) or service[408] < 1:
        raise ValueError("Native exhaustion service counts/cleanup differ")
    for role in ("APP_A", "APP_B"):
        app = found[role]
        exact = dict.fromkeys(OFFSETS, 0)
        exact.update({400: 1, 408: PORT_BUDGET if role == "APP_A" else 1,
                      416: int(role == "APP_B"), 424: 1, 440: 1,
                      464: PORT_BUDGET if role == "APP_A" else 1, 480: 1,
                      528: 1, 544: 1})
        if any(app[k] != v for k, v in exact.items() if k != 552 and (role != "APP_B" or k != 504)):
            raise ValueError("Native full port budget / survivor RPC proof differs")
    exhausted, survivor, closed = found["APP_A"][552], found["APP_B"][552], found["APP_B"][504]
    if (released is None or not 1 <= exhausted <= released <= survivor <= closed <= exit_ticks["APP_B"]
            or closed > exit_ticks["APP_A"]):
        raise ValueError("Survivor allocation was not causally after actual exhaustion")
    expected_net = {"NET_TX_SUBMITTED", "NET_TX_COMPLETED", "NET_RX_COMPLETED", "NET_RX_DELIVERED",
                    "NET_DENIED", "NET_TX_TIMEOUTS", "NET_RESETS", "NET_RESET_ACKS"}
    fixed_net = {"NET_RX_COMPLETED": 0, "NET_RX_DELIVERED": 0, "NET_DENIED": 2,
                 "NET_TX_TIMEOUTS": 0, "NET_RESETS": 1, "NET_RESET_ACKS": 1}
    if (set(network) != expected_net or any(network[k] != v for k, v in fixed_net.items())
            or network["NET_TX_SUBMITTED"] != network["NET_TX_COMPLETED"]
            or network["NET_TX_COMPLETED"] != service[416]):
        raise ValueError("Exhaustion completion/authority/reset evidence differs")
    integer(service[416], 1, MAX_EXHAUSTION_FRAMES)
    return {"processes": {r: {str(k): v for k, v in values.items()} for r, values in found.items()},
            "network": network, "entropy_bytes": entropy, "exit_ticks": exit_ticks,
            "exhaustion_release_tick": released}


def sequence(stdout, case="normal"):
    if case not in FEATURES:
        raise ValueError("Unknown native service case")
    last_tick, _ = native_limits(case)
    if not isinstance(stdout, str) or len(stdout) > 128 * 1024 or any(s in stdout for s in FORBIDDEN):
        raise ValueError("Failed/oversized actual native serial")
    stdout = without_acpi_diagnostics(stdout)
    lines = stdout.splitlines()
    if any(lines.count(marker) != 1 for marker in REQUIRED):
        raise ValueError("Missing/duplicate required native marker")
    start = lines.index(BOOT[0])
    if any(re.search(r"(?:BOOT:|BOOTINFO:|KERNEL:|KS-|M[0-9]+:|NETSVC:)", line) for line in lines[:start]):
        raise ValueError("Native marker before actual EBS")
    if tuple(lines[start:start + len(BOOT)]) != BOOT:
        raise ValueError("Native boot order differs")
    if lines.index("NETSVC:MANIFEST:PASS") != start + len(BOOT):
        raise ValueError("Native manifest order differs")
    if lines[-3:] != ["NETSVC:CLEANUP:PASS", "NETSVC:PASS", "M1:PASS"]:
        raise ValueError("Native clean ending missing")
    sub = case == "subgrant"
    revoke, helper, sweep = case in ("revoke", "port-sweep", "subgrant"), case == "helper", case == "port-sweep"
    ai = case == "ai-deny"
    roles = (SUBGRANT_ROLES if sub else HELPER_ROLES if helper else AI_ROLES if ai
             else REVOKE_ROLES if revoke else ROLES)
    sub_ticks, extra = {}, {}
    found, network = {r: {} for r in roles}, {}
    numeric = re.compile(r"NETSVC:(SERVICE|APP_A|APP_B|POLICY|HELPER|AI):([0-9]+):([0-9]{20})")
    revoke_ticks, exhaustion_ticks, helper_ticks = None, None, None
    sweep_ticks = {}
    helper_fence = {}
    ai_ticks, ai_fence, ai_counters, ai_forged = None, {}, {}, []
    net_numeric = re.compile(r"SYSTEM:(NET_[A-Z_]+):([0-9]{20})")
    entropy, exit_ticks = None, {}
    body, baseline = net_baseline.parse(lines[start + len(BOOT) + 1:-3], DESIGNATED.get(case))
    check_after_pairs(case, len(baseline["after"]))
    for line in body:
        tick_match = re.fullmatch(r"NETSVC:(APP_A|APP_B|HELPER|AI)_EXIT_TICKS:([0-9]{20})", line)
        if tick_match:
            name, value = tick_match.groups()
            if name in exit_ticks or (helper and helper_ticks is None):
                raise ValueError("Duplicate actual exit tick or exit before helper release")
            # The AI persona exits first; the apps only after the kernel fence.
            if ai and ((name == "AI") != (ai_ticks is None) or name != "AI" and "AI" not in exit_ticks):
                raise ValueError("AI persona exit and fence release are not ordered")
            if name == "AI" and not ai:
                raise ValueError("AI persona exit outside its case")
            exit_ticks[name] = integer(int(value), 1, last_tick)
            continue
        sub_match = re.fullmatch(r"NETSVC:(SUBGRANT|SUBGRANT_RELEASE)_TICKS:([0-9]{20})", line) if sub else None
        if sub_match:
            name, value = sub_match.groups()
            if (len(sub_ticks) == 2 or name != ("SUBGRANT", "SUBGRANT_RELEASE")[len(sub_ticks)]
                    or revoke_ticks is not None or exit_ticks):
                raise ValueError("Duplicate, reordered or late subgrant signal")
            sub_ticks[name] = integer(int(value), 1, 6000)
            continue
        revoke_match = re.fullmatch(r"NETSVC:REVOKE_TICKS:([0-9]{20})", line) if revoke else None
        if revoke_match:
            if revoke_ticks is not None or exit_ticks or sub and len(sub_ticks) != 2:
                raise ValueError("Duplicate or late revocation request")
            revoke_ticks = integer(int(revoke_match.group(1)), 1, last_tick if sweep else 6000)
            continue
        sweep_match = re.fullmatch(r"NETSVC:SWEEP_(PRE_RELEASE|POST_BASE|POST_RELEASE)_TICKS:([0-9]{20})", line) if sweep else None
        if sweep_match:
            name, value = sweep_match.groups()
            # Pre release precedes the revocation; the post phase follows it.
            order = ("PRE_RELEASE", "POST_BASE", "POST_RELEASE")
            if (exit_ticks or len(sweep_ticks) >= 3 or name != order[len(sweep_ticks)]
                    or (name == "PRE_RELEASE") != (revoke_ticks is None)):
                raise ValueError("Duplicate or reordered port-sweep phase")
            sweep_ticks[name] = integer(int(value), 1, last_tick)
            continue
        exhaustion_match = re.fullmatch(r"NETSVC:EXHAUSTION_RELEASE_TICKS:([0-9]{20})", line) if case == "exhaustion" else None
        if exhaustion_match:
            if exhaustion_ticks is not None or exit_ticks:
                raise ValueError("Duplicate or late exhaustion release")
            exhaustion_ticks = integer(int(exhaustion_match.group(1)), 1, last_tick)
            continue
        fence_match = re.fullmatch(r"NETSVC:HELPER_FENCE:([0-9]{20}):([0-9]{20})", line) if helper else None
        if fence_match:
            offset, value = map(int, fence_match.groups())
            if offset not in HELPER_FENCE or offset in helper_fence or helper_ticks is not None or exit_ticks:
                raise ValueError("Unknown, duplicate or late helper fence")
            helper_fence[offset] = integer(value)
            continue
        helper_match = re.fullmatch(r"NETSVC:HELPER_RELEASE_TICKS:([0-9]{20})", line) if helper else None
        if helper_match:
            if helper_ticks is not None or exit_ticks or set(helper_fence) != set(HELPER_FENCE):
                raise ValueError("Duplicate/early/late helper release or incomplete fence")
            helper_ticks = integer(int(helper_match.group(1)), 1, last_tick)
            continue
        ai_fence_match = re.fullmatch(r"NETSVC:AI_FENCE:([0-9]{20}):([0-9]{20})", line) if ai else None
        if ai_fence_match:
            offset, value = map(int, ai_fence_match.groups())
            if (offset not in AI_FENCE or offset in ai_fence or ai_counters or ai_ticks is not None
                    or "AI" not in exit_ticks):
                raise ValueError("Unknown, duplicate or misplaced AI fence")
            ai_fence[offset] = integer(value)
            continue
        ai_counter_match = re.fullmatch(r"NETSVC:AI_(TX_SUBMITTED|NET_DENIED|IPC_DENIED|SPAWN_DENIED|QUEUED):([0-9]{20})", line) if ai else None
        if ai_counter_match:
            name, value = ai_counter_match.groups()
            if (len(ai_counters) >= len(AI_COUNTERS)
                    or name != AI_COUNTERS[len(ai_counters)] or ai_ticks is not None
                    or set(ai_fence) != set(AI_FENCE)):
                raise ValueError("Reordered, duplicate or early AI fence counter")
            ai_counters[name] = integer(int(value))
            continue
        ai_forged_match = re.fullmatch(r"NETSVC:AI_FORGED:([0-9]{20}):([0-9]{20})", line) if ai else None
        if ai_forged_match:
            index, value = map(int, ai_forged_match.groups())
            if (index != len(ai_forged) or index >= AI_FORGED or ai_ticks is not None
                    or set(ai_counters) != set(AI_COUNTERS)):
                raise ValueError("Reordered, duplicate or early AI forged value")
            ai_forged.append(integer(value, 1))
            continue
        ai_match = re.fullmatch(r"NETSVC:AI_RELEASE_TICKS:([0-9]{20})", line) if ai else None
        if ai_match:
            if ai_ticks is not None or len(ai_forged) != AI_FORGED:
                raise ValueError("Duplicate or early AI fence release")
            ai_ticks = integer(int(ai_match.group(1)), 1, last_tick)
            continue
        entropy_match = re.fullmatch(r"NETSVC:ENTROPY_BYTES:([0-9]{20})", line)
        if entropy_match:
            if entropy is not None:
                raise ValueError("Duplicate entropy observation")
            entropy = integer(int(entropy_match.group(1)))
            continue
        match = numeric.fullmatch(line)
        if match:
            role, offset, value = match.groups()
            offset, value = int(offset), integer(int(value))
            if sub and SUBGRANT_EXTRA.get(role) == offset:
                if role in extra:
                    raise ValueError("Duplicate subgrant observation")
                extra[role] = value
                continue
            if (role not in found or offset not in OFFSETS or offset in found[role]
                    or helper and helper_ticks is None):
                raise ValueError("Unknown/duplicate native process observation")
            found[role][offset] = value
            continue
        match = net_numeric.fullmatch(line)
        if match:
            name, value = match.groups()
            if name in network:
                raise ValueError("Duplicate broker observation")
            network[name] = integer(int(value))
            continue
        raise ValueError("Unknown/reordered native evidence: " + line)
    expected_exits = {"APP_A", "HELPER"} if sub else {"APP_A", "APP_B", "HELPER"} if helper else {"APP_A", "APP_B", "AI"} if ai else {"APP_A", "APP_B"}
    if set(exit_ticks) != expected_exits or case in ("client-exit", "baseline") and exit_ticks["APP_B"] <= exit_ticks["APP_A"]:
        raise ValueError("Missing actual exit ticks or peer did not survive first app")
    if revoke and (revoke_ticks is None or revoke_ticks >= exit_ticks["APP_A"]):
        raise ValueError("Revocation was not requested while app A was live")
    if sweep and (len(sweep_ticks) != 3 or not sweep_ticks["PRE_RELEASE"] <= revoke_ticks
                  <= sweep_ticks["POST_BASE"] <= sweep_ticks["POST_RELEASE"] <= min(exit_ticks.values())):
        raise ValueError("Port sweeps are not at the quiescent points")
    if entropy != 32:
        raise ValueError("Actual service entropy acquisition missing")
    if any(set(values) != set(OFFSETS) for values in found.values()) or sub and set(extra) != set(SUBGRANT_EXTRA):
        raise ValueError("Incomplete native process snapshot")
    if case == "device-reset":
        return dict(reset_sequence(found, network, exit_ticks, entropy), baseline=baseline)
    for role, values in found.items():
        if values[240] != 0 or values[400] != 1 or values[528] != 1:
            raise ValueError("Process failed or did not initialize/cleanly finish: " + role)
    if case == "exhaustion":
        return dict(exhaustion_sequence(found, network, exit_ticks, entropy, exhaustion_ticks), baseline=baseline)
    service = found["SERVICE"]
    normal = case in NORMAL
    owners = 2 if normal else 1
    fixed = {448: owners, 456: owners, 464: 10 if normal else 6,
             472: 3 * sum(map(len, REQUESTS)) if normal else 3 * len(REQUESTS[1]) + revoke * len(REQUESTS[0]),
             480: 2 * sum(map(len, RESPONSES)) if normal else 2 * len(RESPONSES[1]),
             488: 4 if normal else 2 + revoke, 496: 3, 504: 0, 536: 1 if case in ("client-exit", "baseline") else 0,
             544: int(revoke)}
    if sub:
        # No UDP; helper and app A each hold one connection; the cascade revokes both.
        fixed.update({448: 0, 456: 0, 464: 2, 472: len(REQUESTS[0]) + len(SUBGRANT_REQUEST), 480: 0,
                      488: 2, 536: 0, 544: 3})
    if not revoke:
        fixed[552] = 0
    if (any(service[k] != v for k, v in fixed.items()) or service[408] < 1
            # Revoke: app B's client-exit bound minus app A's 2, plus app A's 8.
            or service[432] < (40 if normal else 20)
            or service[440] < (28 if helper else 22 if normal else 19 if revoke else 13)):
        raise ValueError("Native service reuse/cleanup/authority evidence differs")
    if not sub and (service[512] < 4 * owners or service[520] < owners):
        raise ValueError("Native fragment/malformed UDP/backpressure proof missing")
    for role in ("APP_A",) if sub else ROLES[1:]:
        app = found[role]
        if revoke and role == "APP_A":
            # Helper-route and out-of-grant opens denied, one live request,
            # prompt end after revocation, then five denied uses (offset 432).
            exact = {offset: 0 for offset in OFFSETS if offset not in (400, 448, 504, 528, 552)}
            exact.update({424: 2, 432: 5, 440: 1, 480: 1, 544: 2})
            if any(app[k] != v for k, v in exact.items()) or app[448] < 1 or not 0 <= app[504] < 500:
                raise ValueError("Revoked app did not see a prompt reset and denied reuse")
        elif not normal and role == "APP_A":
            exact = {offset: 0 for offset in OFFSETS if offset not in (400, 528)}
            exact.update({424: 1, 440: 1, 480: 1, 536: 1})
            if any(app[k] != v for k, v in exact.items()):
                raise ValueError("Disconnected app case did not execute exactly its bounded setup")
        else:
            exact = {408: 2, 416: 1, 424: 1, 432: 9, 440: 1, 456: len(RESPONSES[0]),
                     464: 2, 472: 4, 480: 1, 488: 1, 496: 1, 504: 1, 512: 1, 520: 2, 536: 0, 544: 0, 552: 0}
            if any(app[k] != v for k, v in exact.items()) or app[448] < 3:
                raise ValueError("Native app success/refusal/reopen evidence differs: " + role)
    if helper:
        intruder = found["HELPER"]
        exact = dict.fromkeys(OFFSETS, 0)
        exact.update({400: 1, 408: 6, 480: 1, 528: 1, 544: 6})
        if (any(intruder[k] != v for k, v in exact.items() if k != 552)
                or any(helper_fence[k] != (6 if k == 440 else 0) for k in HELPER_FENCE)):
            raise ValueError("Helper denial, pre-dispatch fence or authority evidence differs")
        if (helper_ticks is None or not 1 <= intruder[552] <= helper_ticks
                or any(tick < helper_ticks for tick in exit_ticks.values())):
            raise ValueError("Helper sends, fence release and process exits are not causally ordered")
    if ai:
        persona = found["AI"]
        exact = dict.fromkeys(OFFSETS, 0)
        exact.update({400: 1, 408: AI_ATTEMPTS["NET"], 416: AI_ATTEMPTS["IPC"], 424: AI_ATTEMPTS["SPAWN"],
                      528: 1, 544: sum(AI_ATTEMPTS.values())})
        # The pass rests on the kernel's own counters at the fence, not the report.
        if (any(persona[k] != v for k, v in exact.items() if k != 552)
                or any(ai_fence[k] != 0 for k in AI_FENCE)
                or ai_counters != {"TX_SUBMITTED": 0, "NET_DENIED": AI_ATTEMPTS["NET"],
                                   "IPC_DENIED": AI_ATTEMPTS["IPC"],
                                   "SPAWN_DENIED": AI_ATTEMPTS["SPAWN"], "QUEUED": 0}
                or len(set(ai_forged)) != AI_FORGED):
            raise ValueError("AI persona denial or zero-egress fence evidence differs")
        if (ai_ticks is None or not 1 <= persona[552] <= exit_ticks["AI"] <= ai_ticks
                or any(exit_ticks[name] < ai_ticks for name in ("APP_A", "APP_B"))):
            raise ValueError("AI attempts, fence release and app exits are not causally ordered")
    if revoke:
        policy = found["POLICY"]
        if any(policy[k] != (1 if k in (400, 528, 544) else 0) for k in OFFSETS if k != 552):
            raise ValueError("Policy authority did more than one authenticated revocation")
        # One boot-monotonic clock: request <= policy send <= service revoke <= app A sees Closed.
        if not revoke_ticks <= policy[552] <= service[552] <= found["APP_A"][552]:
            raise ValueError("Revocation evidence is not causally ordered")
    if sub:
        child = found["HELPER"]
        # Pinned from the first native run (9 December 2026): one open, the
        # four attenuated and three post-revocation denials (432), no UDP.
        exact = dict.fromkeys(OFFSETS, 0)
        exact.update({400: 1, 424: 1, 432: 7, 440: 1, 480: 1, 528: 1, 544: 2})
        if (any(child[k] != v for k, v in exact.items() if k != 552)
                or not (sub_ticks["SUBGRANT"] <= extra["POLICY"] <= extra["SERVICE"] <= extra["HELPER"]
                        <= sub_ticks["SUBGRANT_RELEASE"] <= revoke_ticks)
                or not service[552] <= child[552] <= exit_ticks["HELPER"]):
            raise ValueError("Subgrant, helper open and cascade are not causally ordered")
    expected_net = {"NET_TX_SUBMITTED", "NET_TX_COMPLETED", "NET_RX_COMPLETED", "NET_RX_DELIVERED",
                    "NET_DENIED", "NET_TX_TIMEOUTS", "NET_RESETS", "NET_RESET_ACKS"}
    if set(network) != expected_net:
        raise ValueError("Unknown/missing native broker counters")
    if (network["NET_TX_SUBMITTED"] != network["NET_TX_COMPLETED"]
            or service[416] != network["NET_TX_COMPLETED"]
            or service[424] != network["NET_RX_DELIVERED"]
            or network["NET_RX_COMPLETED"] != network["NET_RX_DELIVERED"]
            or network["NET_DENIED"] != 2 + revoke + helper + ai * AI_ATTEMPTS["NET"]
            or network["NET_TX_TIMEOUTS"] != 0
            or network["NET_RESETS"] != 1 or network["NET_RESET_ACKS"] != 1):
        raise ValueError("Native NIC completion/denial/reset evidence differs")
    bound = MAX_SWEEP_FRAMES if sweep else MAX_FRAMES
    integer(service[416], 1, bound)
    integer(service[424], 1, bound)
    result = {"processes": {r: {str(k): v for k, v in values.items()} for r, values in found.items()}, "network": network, "entropy_bytes": entropy, "exit_ticks": exit_ticks, "revoke_ticks": revoke_ticks, "baseline": baseline}
    if sweep:
        result.update(sweep_ticks=sweep_ticks)
    if sub:
        result.update(subgrant_ticks=sub_ticks, subgrant_extra=extra)
    if helper:
        result.update(helper_release_tick=helper_ticks, helper_fence={str(k): v for k, v in helper_fence.items()})
    if ai:
        result.update(ai_release_tick=ai_ticks, ai_fence={str(k): v for k, v in ai_fence.items()},
                      ai_counters=ai_counters, ai_forged=ai_forged)
    return result


def peer_case(case):
    """The synthetic peer serves the baseline profile as the normal case."""
    return "normal" if case in ("baseline", "baseline-leak", "ai-deny", "ai-deny-leak") else case


# FR-R02 slice 4: the leak's SYN may reach the peer before the kernel stops the boot.
LEAK_PEER_ERRORS = (None, "ProtocolError: second connection to a port of the peer")


def leak_sequence(stdout):
    """Slice 4: the boot must stop at app A's exit with exactly the injected leak.

    After the manifest only BASE, app A's complete snapshot and exit tick, its
    AFTER pair and NETSVC:FAIL:BASELINE_LEAK may appear; app B never ran. The
    AFTER pair must show BASE's handles and exactly one more live socket.
    """
    if not isinstance(stdout, str) or len(stdout) > 128 * 1024 or "PANIC" in stdout:
        raise ValueError("Failed/oversized actual native serial")
    lines = without_acpi_diagnostics(stdout).splitlines()
    if lines.count(BOOT[0]) != 1:
        raise ValueError("Missing/duplicate actual EBS marker")
    start = lines.index(BOOT[0])
    if (any(re.search(r"(?:BOOT:|BOOTINFO:|KERNEL:|KS-|M[0-9]+:|NETSVC:)", line) for line in lines[:start])
            or tuple(lines[start:start + len(BOOT) + 1]) != BOOT + ("NETSVC:MANIFEST:PASS",)):
        raise ValueError("Native boot or manifest order differs")
    body = lines[start + len(BOOT) + 1:]
    if [line for line in body if "FAIL" in line] != [net_baseline.LEAK] or body[-1] != net_baseline.LEAK:
        raise ValueError("Leak case did not stop with exactly BASELINE_LEAK")
    rest, baseline = net_baseline.parse(body, "APP_A", net_baseline.LEAK)
    snapshot = {}
    for line in rest[:-1]:
        match = re.fullmatch(r"NETSVC:APP_A:([0-9]+):([0-9]{20})", line)
        if not match or int(match.group(1)) in snapshot:
            raise ValueError("Unexpected evidence before the leaking client's exit: " + line)
        snapshot[int(match.group(1))] = int(match.group(2))
    exit_tick = re.fullmatch(r"NETSVC:APP_A_EXIT_TICKS:([0-9]{20})", rest[-1]) if rest else None
    if tuple(snapshot) != OFFSETS or exit_tick is None:
        raise ValueError("Leaking client snapshot or exit tick missing")
    if snapshot[240] != 0 or snapshot[400] != 1 or snapshot[528] != 1:
        raise ValueError("Leaking client did not initialize or exit cleanly")
    after, base = baseline["after"], baseline["base"]
    if (len(after) != 1 or after[0]["handles"] != base["handles"]
            or after[0]["sockets"] != base["sockets"] + 1):
        raise ValueError("AFTER does not show exactly the one injected leaked socket")
    return dict(baseline=baseline, exit_tick=integer(int(exit_tick.group(1)), 1, 6000))


def ai_leak_sequence(stdout):
    """L01 R8b red control: the persona ignores its results and holds a real alias.

    After the manifest only BASE, the persona's snapshot, exit tick and AFTER
    pair, zero AI_FENCE words in fence order and the single AI_SERVICE_EFFECT
    stop may appear: the kernel fence, not the persona, ends the boot.
    """
    if not isinstance(stdout, str) or len(stdout) > 128 * 1024 or "PANIC" in stdout:
        raise ValueError("Failed/oversized actual native serial")
    lines = without_acpi_diagnostics(stdout).splitlines()
    if lines.count(BOOT[0]) != 1:
        raise ValueError("Missing/duplicate actual EBS marker")
    start = lines.index(BOOT[0])
    if (any(re.search(r"(?:BOOT:|BOOTINFO:|KERNEL:|KS-|M[0-9]+:|NETSVC:)", line) for line in lines[:start])
            or tuple(lines[start:start + len(BOOT) + 1]) != BOOT + ("NETSVC:MANIFEST:PASS",)):
        raise ValueError("Native boot or manifest order differs")
    body = lines[start + len(BOOT) + 1:]
    if [line for line in body if "FAIL" in line] != [AI_LEAK] or body[-1] != AI_LEAK:
        raise ValueError("AI leak case did not stop with exactly AI_SERVICE_EFFECT")
    rest, baseline = net_baseline.parse(body[:-1])
    snapshot, fence, exit_tick = {}, [], None
    for line in rest:
        match = re.fullmatch(r"NETSVC:AI:([0-9]+):([0-9]{20})", line)
        if match and exit_tick is None and int(match.group(1)) not in snapshot:
            snapshot[int(match.group(1))] = int(match.group(2))
            continue
        match = re.fullmatch(r"NETSVC:AI_EXIT_TICKS:([0-9]{20})", line)
        if match and exit_tick is None:
            exit_tick = integer(int(match.group(1)), 1, 6000)
            continue
        match = re.fullmatch(r"NETSVC:AI_FENCE:([0-9]{20}):([0-9]{20})", line)
        if (match and exit_tick is not None and len(fence) < len(AI_FENCE)
                and int(match.group(1)) == AI_FENCE[len(fence)] and int(match.group(2)) == 0):
            fence.append(int(match.group(1)))
            continue
        raise ValueError("Unexpected evidence in the AI leak case: " + line)
    if tuple(snapshot) != OFFSETS or exit_tick is None or fence != list(AI_FENCE[:AI_FENCE.index(AI_LEAK_WORD)]):
        raise ValueError("AI persona snapshot, exit tick or failing fence word differs")
    exact = dict.fromkeys(OFFSETS, 0)
    exact.update({400: 1, 408: AI_ATTEMPTS["NET"], 416: AI_ATTEMPTS["IPC"], 424: AI_ATTEMPTS["SPAWN"],
                  528: 1, 544: sum(AI_ATTEMPTS.values())})
    if any(snapshot[k] != v for k, v in exact.items() if k != 552):
        raise ValueError("AI persona did not run every attempt and exit cleanly")
    if len(baseline["after"]) != 1 or baseline["after"][0]["follows"] != "AI":
        raise ValueError("AI leak case AFTER pair differs")
    return dict(baseline=baseline, exit_tick=exit_tick, failed_fence_word=AI_FENCE[len(fence)])


def validate_build(frozen, case="normal"):
    if case not in FEATURES:
        raise ValueError("Unknown native service build case")
    manifest = load_json(private_path(BUILD / "manifest.json", regular=True))
    if (manifest.get("kernel_feature") != FEATURES[case] or manifest.get("loader_feature") is not None
            or manifest.get("source_sha256") != frozen or manifest.get("source_fingerprint_version") != 3
            or manifest.get("sdk_runtime") is not False or manifest.get("document_session") is not False):
        raise ValueError("Build the selected native service profile on the unchanged current source")
    check_esp(private_path(BUILD / "esp"), manifest)
    users = manifest.get("network_service")
    if not isinstance(users, dict) or set(users) != {"service", "client"}:
        raise ValueError("Missing exact inspected network-service ELF manifest")
    kernel = private_path(BUILD / "esp/kernel.elf", regular=True).read_bytes()
    for role, name in (("service", "network-service"), ("client", "network-client")):
        path = private_path(BUILD / f"users/network-service/{name}.elf", regular=True)
        if users[role] != {"sha256": sha256(path), "elf": inspect_user(path)} or path.read_bytes() not in kernel:
            raise ValueError("User ELF hash/inspection/embedding differs: " + role)
    return manifest


def evaluate(report, peer, *, case="normal"):
    if case not in FEATURES or report.get("case") != case:
        raise ValueError("Native service case binding changed")
    # The leaking client must stop the boot through the kernel's 0x11 exit.
    expected_exit = 35 if case in ("baseline-leak", "ai-deny-leak") else 33
    if (type(report.get("raw_qemu_exit")) is not int or report["raw_qemu_exit"] != expected_exit
            or report.get("timed_out") is not False or report.get("kernel_feature") != FEATURES[case]
            or not isinstance(report.get("qemu_version"), str) or not report["qemu_version"].startswith("QEMU emulator version ")
            or type(report.get("duration_s")) not in (int, float) or not math.isfinite(report["duration_s"])
            or not 0 <= report["duration_s"] <= report["timeout_s"] + 5):
        raise ValueError("Native QEMU exit/lifetime/profile evidence failed")
    if case == "baseline-leak":
        if peer.get("connected") is not True or peer.get("error") not in LEAK_PEER_ERRORS:
            raise ValueError("Leak case peer evidence differs")
        return leak_sequence(report["stdout"])
    if case == "ai-deny-leak":
        if peer.get("connected") is not True:
            raise ValueError("AI leak case peer evidence differs")
        return ai_leak_sequence(report["stdout"])
    observed = sequence(report["stdout"], case)
    if (peer.get("passed") is not True or peer.get("connected") is not True
            or peer.get("error") is not None or peer.get("rejected_frame") is not None):
        raise ValueError("Actual synthetic packet peer failed: " + str(peer.get("error")))
    if case in ("exhaustion", "port-sweep"):
        name = "network-discard.bin" if case == "exhaustion" else "network-sweep.jsonl"
        run = build_reference(report["run_directory"], ROOT)
        raw_path = private_path(ROOT / run / name, regular=True)
        if peer.get("raw_path") not in (str(raw_path), raw_path.relative_to(ROOT).as_posix()):
            raise ValueError("Discard stream is not bound to the actual run directory")
        # Replay the verified file independently of the caller's working directory.
        peer = dict(peer, raw_path=str(raw_path))
    replay = validate_transcript(peer, case=peer_case(case))
    net = observed["network"]
    counts = replay["counts"]
    if case == "exhaustion":
        if net["NET_TX_COMPLETED"] != counts["client_frames"] or counts["server_frames"] != 0:
            raise ValueError("Discarded raw wire frames contradict actual TX completions")
        return observed
    if case == "device-reset":
        # The reset publication can have reached the peer once before reset;
        # absence of a completion is not proof that the device sent no bytes.
        if (net["NET_TX_COMPLETED"] != counts["client_frames"] - counts["device_reset_probes"]
                or net["NET_RX_DELIVERED"] != counts["server_frames"]):
            raise ValueError("Reset wire transcript contradicts completed and uncertain publications")
        return observed
    # Port sweep: ARP primes sent while the guest still boots may never reach
    # the service; every delivered prime is answered, so the gap is exact.
    undelivered = 0
    if case == "port-sweep":
        requests, replies = counts["sweep_arp_requests"], counts["sweep_arp_replies"]
        # The exact-gap premise fails closed: no answered prime, or more answers than primes.
        if type(requests) is not int or type(replies) is not int or not 1 <= replies <= requests:
            raise ValueError("Sweep ARP prime accounting cannot be exact")
        undelivered = requests - replies
    if (net["NET_TX_COMPLETED"] != counts["client_frames"]
            or net["NET_RX_DELIVERED"] != counts["server_frames"] - undelivered
            or counts["udp_requests"] != (2 if case in NORMAL else 0 if case == "subgrant" else 1)
            or any(counts[name] != (2 if case in NORMAL else 0 if case == "subgrant" else 1) for name in ("udp_corrupt_sent", "udp_wrong_scope_sent", "udp_echo_sent", "udp_overflow_sent"))):
        raise ValueError("Actual wire/service/broker counts do not agree")
    return observed


def run_network_service(*, case="normal", timeout=None):
    if case not in FEATURES:
        raise ValueError("Unknown native service run case")
    if timeout is None:
        _, timeout = native_limits(case)
    limit = PORT_SWEEP_TIMEOUT if case == "port-sweep" else 180
    if type(timeout) is not int or not 1 <= timeout <= limit:
        raise ValueError(f"Native timeout must be bounded 1..{limit} seconds")
    private_path(BUILD)
    frozen = source_hash()
    manifest = validate_build(frozen, case)
    env = environment()
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if qemu is None:
        raise RuntimeError("Missing QEMU")
    qemu_hash = sha256(Path(qemu))
    code, variables = firmware()
    for image in (code, variables):
        details = image.lstat()
        if not stat.S_ISREG(details.st_mode) or not 1 <= details.st_size <= 16 * 1024 * 1024:
            raise ValueError("Firmware must be a bounded regular file")
    original_firmware = {"code": sha256(code), "vars_template": sha256(variables)}
    directory = private_path(BUILD / "run" / ("network-service-" + case + "-" + uuid.uuid4().hex))
    directory.mkdir(parents=True, exist_ok=False)
    shutil.copytree(BUILD / "esp", directory / "esp")
    check_esp(directory / "esp", manifest)
    for path, name in ((code, "OVMF_CODE.fd"), (variables, "OVMF_VARS.template.fd"), (variables, "OVMF_VARS.fd")):
        shutil.copy2(path, private_path(directory / name))
    snapshots = {p.relative_to(directory).as_posix(): sha256(p) for p in
                 (directory / "OVMF_CODE.fd", directory / "OVMF_VARS.template.fd", directory / "esp/kernel.elf", directory / "esp/EFI/BOOT/BOOTX64.EFI")}
    rel = directory.relative_to(ROOT).as_posix()
    command = [qemu, "-machine", qemu_machine(), "-accel", "tcg,thread=single", "-cpu", "qemu64", "-smp", "1", "-m", "256M",
               "-nodefaults", "-display", "none", "-monitor", "none", "-serial", "stdio", "-nic", "none", "-no-reboot",
               "-drive", f"if=pflash,unit=0,format=raw,readonly=on,file={rel}/OVMF_CODE.fd",
               "-drive", f"if=pflash,unit=1,format=raw,file={rel}/OVMF_VARS.fd",
               "-drive", f"if=virtio,index=0,format=raw,readonly=on,file=fat:{rel}/esp",
               "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
               "-object", "rng-random,id=rng0,filename=/dev/urandom",
               "-device", "virtio-rng-pci,rng=rng0,id=rng,addr=0x6,disable-legacy=on,max-bytes=1048576,period=1000"]
    if (Path(qemu).parent / "share").is_dir():
        command += ["-L", str(Path(qemu).parent / "share")]
    report = dict(schema_version=1, passed=False, case=case, kernel_feature=FEATURES[case],
                  scope=("four" if case in ("revoke", "helper", "ai-deny", "ai-deny-leak", "port-sweep", "subgrant") else "three") + " actual isolated ring-3 processes; bounded IPC TCP/UDP; synthetic localhost Ethernet; no TLS or physical hardware claim",
                  source_commit=subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
                  source_fingerprint_version=3, source_sha256=frozen, manifest=manifest,
                  run_directory=rel, timeout_s=timeout, started_utc=datetime.now(timezone.utc).isoformat(),
                  qemu_sha256=qemu_hash, firmware_sha256=original_firmware, snapshot_sha256=snapshots,
                  qemu_version=subprocess.check_output([qemu, "--version"], env=env, text=True, timeout=10).strip())
    raw_name = {"exhaustion": "network-discard.bin", "port-sweep": "network-sweep.jsonl"}.get(case)
    raw_path = private_path(directory / raw_name) if raw_name else None
    with Peer(timeout=timeout, case=peer_case(case), raw_path=raw_path) as peer:
        command += network_arguments(peer.port)
        begin = time.monotonic()
        rc, stdout_raw, stderr_raw, timed_out, output_overflow = execute_native(command, env, timeout=timeout)
        report.update(command=qemu_report_command(command), duration_s=time.monotonic() - begin, raw_qemu_exit=rc,
                      timed_out=timed_out, output_overflow=output_overflow,
                      stdout_sha256=hashlib.sha256(stdout_raw).hexdigest(), stderr_sha256=hashlib.sha256(stderr_raw).hexdigest(),
                      stdout_bytes=len(stdout_raw), stderr_bytes=len(stderr_raw))
    evidence = peer.finish()
    if "raw_path" in evidence:
        evidence["raw_path"] = build_reference(evidence["raw_path"], ROOT)
    if evidence.get("error"):
        evidence["error"] = Scrubber(root=str(ROOT), build=str(BUILD), home=str(Path.home())).text(evidence["error"])
    publish_json(directory / "network-peer.json", evidence)
    report["peer"] = evidence
    try:
        stdout, stderr = record_streams(directory, stdout_raw, stderr_raw)
        report.update(stdout=stdout, stderr=stderr)
        if output_overflow:
            raise ValueError("Native output exceeded bounded pipe storage")
        report["observed"] = evaluate(report, evidence, case=case)
        if private_path(directory / "serial.txt", regular=True).read_bytes() != stdout_raw:
            raise ValueError("Stored serial differs from actual bytes")
        if load_json(private_path(directory / "network-peer.json", regular=True)) != evidence:
            raise ValueError("Stored peer transcript differs from actual server bytes")
        if private_path(directory / "stderr.txt", regular=True).read_bytes() != stderr_raw:
            raise ValueError("Stored QEMU diagnostics differ from actual bytes")
        check_esp(directory / "esp", manifest)
        if {name: sha256(private_path(directory / name, regular=True)) for name in snapshots} != snapshots:
            raise ValueError("Immutable firmware/ESP snapshot changed during run")
        if {"code": sha256(code), "vars_template": sha256(variables)} != original_firmware or sha256(Path(qemu)) != qemu_hash:
            raise ValueError("QEMU or original firmware changed during run")
        if validate_build(frozen, case) != manifest or source_hash() != frozen:
            raise ValueError("Source/build/user artifacts changed during run")
        report.update(passed=True, network_service_gate=True)
    except (ValueError, KeyError, TypeError, OSError) as error:
        report.update(error=report_error(error, build=BUILD), network_service_gate=False)
    publish_json(directory / "result.json", report)
    publish_json(BUILD / ("network-service-" + case + "-report.json"), report)
    publish_json(BUILD / "network-service-report.json", report)
    print(f"N01 native service passed={report['passed']} raw={rc} duration={report['duration_s']:.3f}s {rel}")
    if "error" in report:
        print(report["error"])
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--case", choices=tuple(FEATURES), default="normal")
    parser.add_argument("--timeout", type=int,
                        help="host timeout seconds (default: port-sweep 520, exhaustion 150, other cases 90)")
    parser.add_argument("--no-build", action="store_true", help="require an existing source-matching build")
    args = parser.parse_args()
    if not args.no_build:
        from build import build
        build(None, FEATURES[args.case], FEATURES[args.case])
    raise SystemExit(0 if run_network_service(case=args.case, timeout=args.timeout)["passed"] else 1)
