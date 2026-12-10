#!/usr/bin/env python3
"""FR-R02 broker baseline markers in native network-service serial.

Pure parser shared by the strict runners of every `native-net-service` build
(tools/run_network_service.py, tools/run_network_dhcp.py). Contract:
docs/implementation/NET-BROKER-BASELINE-MARKER.md, sections "Markers" and
"Verdict". The kernel prints, inside the body between `NETSVC:MANIFEST:PASS`
and the clean ending:

- BASE once, first in the body: `NETSVC:BASELINE:HANDLES:<20 digits>` then
  `NETSVC:BASELINE:SOCKETS:<20 digits>`;
- one AFTER pair (`NETSVC:AFTER:HANDLES`, `NETSVC:AFTER:SOCKETS`) directly
  after every client exit record while the service lives, that is before the
  service's own snapshot; none after it;
- for a designated client only, exactly one verdict line right after its exit
  record (and its AFTER pair, if the service still lived).

The parser never trusts the verdict line: it recomputes it from the printed
values. An unreadable engine record prints u64::MAX handles and always fails.
"""
from __future__ import annotations
import re

UNREADABLE = (1 << 64) - 1
PASS = "NETSVC:BASELINE:PASS"
MISSING, LATE_AFTER, LEAK = ("NETSVC:FAIL:BASELINE_" + name for name in ("MISSING", "LATE_AFTER", "LEAK"))
VERDICTS = (PASS, MISSING, LATE_AFTER, LEAK)
FAMILY = ("NETSVC:BASELINE", "NETSVC:AFTER", "NETSVC:FAIL:BASELINE")
PAIR = re.compile(r"NETSVC:(BASELINE|AFTER):(HANDLES|SOCKETS):([0-9]{20})")
# A client exit record ends with its exit tick; POLICY prints none, so its
# record ends with its last snapshot word (offset 552; the runners accept the
# offset with or without zero padding).
EXIT = re.compile(r"NETSVC:(APP_A|APP_B|HELPER|AI)_EXIT_TICKS:[0-9]{20}|NETSVC:(POLICY):0*552:[0-9]{20}")
SERVICE = "NETSVC:SERVICE:"


def exit_role(line):
    match = EXIT.fullmatch(line)
    return match and (match.group(1) or match.group(2))


def parse(body, designated=None, expect=PASS):
    """Validate and remove the baseline lines from body.

    body: the serial lines between NETSVC:MANIFEST:PASS and the clean ending.
    designated: None (diagnostic mode: no verdict line may appear) or the
    exit role (APP_A, APP_B, HELPER, POLICY) whose verdict the run judges.
    expect: the verdict the designated run must end with (PASS, or LEAK for the
    slice 4 leaking client).
    Returns (rest, baseline): rest is body without baseline lines, in order;
    baseline is {"base": {...}, "after": [{"follows", "handles", "sockets"}],
    "verdict": None or the verdict line}. Raises ValueError otherwise.
    """
    if designated is not None and designated not in ("APP_A", "APP_B", "HELPER", "POLICY"):
        raise ValueError("Unknown designated baseline client")
    rest, base, after, verdict = [], None, [], None
    service_dead, pending, last = False, None, None  # last: (end index, role) of the latest exit or pair
    i = 0
    while i < len(body):
        line = body[i]
        if not line.startswith(FAMILY):
            if pending is not None:
                raise ValueError("Missing AFTER pair after a client exit: " + pending)
            role = exit_role(line)
            if role and not service_dead:
                pending = role
            if role:
                last = (i, role)
            service_dead = service_dead or line.startswith(SERVICE)
            rest.append(line)
            i += 1
            continue
        match = PAIR.fullmatch(line)
        if match and match.group(2) == "HANDLES":
            kind = match.group(1)
            second = PAIR.fullmatch(body[i + 1]) if i + 1 < len(body) else None
            if second is None or second.group(1, 2) != (kind, "SOCKETS"):
                raise ValueError("Baseline HANDLES line without its SOCKETS half")
            counts = {"handles": int(match.group(3)), "sockets": int(second.group(3))}
            if counts["handles"] == UNREADABLE:
                raise ValueError("Unreadable engine record in a baseline sample")
            if kind == "BASELINE":
                if base is not None or rest or i != 0:
                    raise ValueError("Duplicate or late BASE pair")
                base = counts
            else:
                if base is None or service_dead or pending is None or last != (i - 1, pending):
                    raise ValueError("AFTER pair without BASE, after service exit or away from a client exit")
                after.append(dict(follows=pending, **counts))
                last, pending = (i + 1, pending), None
            i += 2
            continue
        if match:
            raise ValueError("Baseline SOCKETS line without its HANDLES half")
        if line not in VERDICTS:
            raise ValueError("Unknown baseline evidence: " + line)
        if designated is None:
            raise ValueError("Baseline verdict in a diagnostic profile")
        if pending is not None:
            raise ValueError("Missing AFTER pair before the baseline verdict")
        if verdict is not None or last != (i - 1, designated):
            raise ValueError("Duplicate or misplaced baseline verdict")
        verdict = line
        i += 1
    if pending is not None:
        raise ValueError("Missing AFTER pair after a client exit: " + pending)
    if base is None:
        raise ValueError("Missing BASE pair")
    baseline = {"base": base, "after": after, "verdict": verdict}
    if designated is not None:
        judge(baseline, designated, expect)
    return rest, baseline


def judge(baseline, designated, expect=PASS):
    """Recompute the designated verdict; only an agreeing expected verdict returns."""
    if baseline["verdict"] is None:
        raise ValueError("Designated client produced no baseline verdict")
    sample = [a for a in baseline["after"] if a["follows"] == designated]
    if not sample:
        expected = MISSING
    else:
        expected = PASS if {k: sample[0][k] for k in ("handles", "sockets")} == baseline["base"] else LEAK
    # The runner cannot see word 528, so LATE_AFTER is consistent with any
    # non-missing sample, but it is only ever a failure.
    printed = baseline["verdict"]
    if printed != expected and not (printed == LATE_AFTER and expected != MISSING):
        raise ValueError(f"Printed baseline verdict {printed} disagrees with recomputed {expected}")
    if printed != expect:
        raise ValueError("Designated baseline verdict failed: " + printed)
