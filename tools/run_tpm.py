#!/usr/bin/env python3
"""Real kernel CRB MMIO over a disposable local swtpm. The loader-hauth case
writes TEST hierarchy auth and NV (M1-HAUTH) into that disposable state only;
loader-hauth-no-rng checks that the loader halts after the CLOSED extend, and the
pre-seeded cases (tools/tpm_seed.py) that it halts, repairs or reads a moved DA
counter on a prepared state. Only the boots that pin MODE:PROVISION run the TEST
enrollment loader; every other HAUTH boot runs the verify-only loader, which halts
TPM_UNENROLLED on a never-provisioned or cleared TPM (REL-05 §7.9)."""
from __future__ import annotations

import argparse
import hashlib
from contextlib import contextmanager, suppress
import json
import os
from pathlib import Path
import re
import shutil
import socket
import subprocess
import threading
import time
import uuid

from build import build
from common import BUILD, LOCAL, ROOT, environment, save_json, sha256, source_hash
from evidence_paths import build_reference
import run_ipc_wait
from run import run_guest
import tpm_seed

# Pre-seeded M1-HAUTH cases: (boot before which tools/tpm_seed.py prepares the state, seed).
DA_CUT = "loader-hauth-da-cut"
SEED = {DA_CUT: (0, "da-cut"),
        "loader-hauth-squat": (0, "squat"), "loader-hauth-foreign-owner": (0, "foreign-owner"),
        "loader-hauth-owner-squat": (0, "owner-squat"), "loader-hauth-unbound": (1, "unbound"),
        "loader-hauth-cut": (0, "cut"), "loader-hauth-owner-squat-empty": (0, "owner-squat-empty"),
        "loader-hauth-da-counted": (0, "da-counted"), "loader-hauth-lockout-cut": (0, "lockout-cut"),
        "loader-hauth-foreign-lockout": (0, "foreign-lockout"),
        "loader-hauth-foreign-planted": (0, "foreign-planted"),
        **{f"loader-hauth-cut-{seed}": (0, seed) for seed in ("hauth-defined", "hauth-written", "lrec-written")},
        # REL-05 §7.9: a never-provisioned TPM, and a TPM2_Clear after a provisioning boot.
        "loader-hauth-unenrolled": (0, "fresh"), "loader-hauth-cleared": (1, "clear"),
        "anchor-read": (0, "anchor-seeded"), "anchor-unseeded": (0, "anchor-unseeded"),
        "anchor-extend": (0, "anchor-seeded"), "anchor-conflict": (0, "anchor-moved"),
        "anchor-ambiguous": (0, "anchor-seeded"), "anchor-revoke": (0, "anchor-seeded")}
ANCHOR_READ_CASES = {"anchor-read": 0, "anchor-unseeded": 1}
ANCHOR_EXTEND_CASES = {"anchor-extend": 0, "anchor-conflict": 3}
# The injected timeout, a naive retry that conflicts (3) and one fresh read.
ANCHOR_AMBIGUOUS_CASES = {"anchor-ambiguous": 3}
# The caller's handle closes before NV_Extend: the ticket is never delivered (5,
# a probe-level result) and the chain does not move.
ANCHOR_REVOKE_CASES = {"anchor-revoke": 5}
ANCHOR_CASES = (ANCHOR_READ_CASES | ANCHOR_EXTEND_CASES | ANCHOR_AMBIGUOUS_CASES
                | ANCHOR_REVOKE_CASES)
ANCHOR_SERVED = {"anchor-ambiguous": 3}
ANCHOR_UNKNOWN = "TPMCRB:ANCHOR_EXTEND_UNKNOWN"
ANCHOR_REVOKED = "TPMCRB:ANCHOR_REVOKED"
# Seeded power cuts that the loader repairs by provisioning again (MODE:PROVISION on boot 0).
CUTS = ("loader-hauth-cut-hauth-defined", "loader-hauth-cut-hauth-written", "loader-hauth-cut",
        "loader-hauth-cut-lrec-written")
FEATURES = {"normal": "native-tpm-crb", "absent": "test-tpm-crb-absent",
            "loader-probe": "native-tpm-crb", "loader-rng": "native-tpm-crb",
            "loader-hauth": "native-tpm-crb", "loader-hauth-no-rng": "native-tpm-crb",
            **dict.fromkeys(SEED, "native-tpm-crb"),
            **dict.fromkeys(ANCHOR_READ_CASES, "native-tpm-s7-anchor"),
            **dict.fromkeys(ANCHOR_EXTEND_CASES, "test-tpm-s7-anchor-extend"),
            **dict.fromkeys(ANCHOR_AMBIGUOUS_CASES, "test-tpm-s7-anchor-ambiguous"),
            **dict.fromkeys(ANCHOR_REVOKE_CASES, "test-tpm-s7-anchor-revoke")}
# B03 REL-05 S6 step 1: firmware TCG2/RNG before EBS, then the normal kernel case.
# loader-hauth (M1-HAUTH BOUND, TEST): the probe, then provisioning on boot 0 and
# verification on boot 1 of the same swtpm state.
LOADER = {"loader-probe": "tpm-loader-probe-test", "loader-rng": "tpm-loader-probe-test",
          **dict.fromkeys(("loader-hauth", "loader-hauth-no-rng",
                           *(case for case in SEED if case not in ANCHOR_CASES)),
                          "tpm-hauth-provision-test")}
BOOTS = {"loader-hauth-da-counted": 2, DA_CUT: 2, "loader-hauth": 2, "loader-hauth-unbound": 2, "loader-hauth-owner-squat-empty": 2,
         "loader-hauth-lockout-cut": 2, "loader-hauth-cleared": 2, **dict.fromkeys(CUTS, 2)}
# Cases whose non-halt boots must provision or verify exactly like loader-hauth (or as REPAIRED).
PROVISIONED = (DA_CUT, "loader-hauth", "loader-hauth-unbound", "loader-hauth-owner-squat-empty",
               "loader-hauth-da-counted", "loader-hauth-lockout-cut", "loader-hauth-cleared", *CUTS)
# The only case whose seed leaves a nonzero DA lockout counter; every other reads 0.
DA_SEEDED = ("loader-hauth-da-counted",)
PROVISION, EXISTING = "LOADER-HAUTH:MODE:PROVISION", "LOADER-HAUTH:MODE:EXISTING"
SET, KEPT = "LOADER-HAUTH:LOCKOUT:SET", "LOADER-HAUTH:LOCKOUT:KEPT"
# HAUTH DA parameters (maxTries 32, recoveryTime 600 s, lockoutRecovery 86400 s) are
# verified before lockout is reported, and kept unwritten when already set.
DA_SET, DA_KEPT = "LOADER-HAUTH:DAPARAMS:SET", "LOADER-HAUTH:DAPARAMS:KEPT"
CLOSED = "LOADER-HAUTH:HALT:PCR13:CLOSED"
# REL-05 §7.9, section 10.1: without ownerAuth a cleared TPM is indistinguishable from a
# never-provisioned one, so the verify-only loader halts both without a write.
UNENROLLED = ("LOADER-HAUTH:FAIL:TPM_UNENROLLED:0000000000000000", "LOADER-HAUTH:RECOVERY:REQUIRED")
# Halt boots, (case, boot) -> (TPMA_PERMANENT ownerAuthSet | lockoutAuthSet, the loader lines
# after BEGIN and PERMANENT): the loader extends CLOSED, then stops before the kernel.
HALT = {("loader-hauth-no-rng", 0): (0, (PROVISION, CLOSED, "LOADER-HAUTH:FAIL:RNG_ABSENT:0000000000000000")),
        # C21 platform squat: the owner undefine of a PLATFORMCREATE HAUTH is refused.
        ("loader-hauth-squat", 0): (0, (PROVISION, CLOSED, "LOADER-HAUTH:FAIL:TPM_RC:0000000000000149")),
        # Foreign ownerAuth, nothing provisioned: NV_ReadPublic(HAUTH) is TPM_RC_HANDLE on handle 1.
        ("loader-hauth-foreign-owner", 0): (1, (EXISTING, CLOSED, "LOADER-HAUTH:FAIL:TPM_RC:000000000000018b")),
        # Owner squat kept by a foreign ownerAuth: the HAUTH Name check refuses it.
        ("loader-hauth-owner-squat", 0): (1, (EXISTING, CLOSED, "LOADER-HAUTH:FAIL:PUBLIC:000000000100b304")),
        ("loader-hauth-unbound", 1): (5, (EXISTING, CLOSED, "LOADER-HAUTH:FAIL:UNBOUND:0000000000000000")),
        # Planted HAUTH and BOUND LREC under a foreign ownerAuth: PolicySecret(owner) refuses HAUTH[:32].
        ("loader-hauth-foreign-planted", 0): (1, (EXISTING, CLOSED, "LOADER-HAUTH:FAIL:OWNER_MISMATCH:0000000000000000")),
        ("loader-hauth-foreign-lockout", 0): (5, (EXISTING, "LOADER-HAUTH:BOUND", CLOSED,
                                                  "LOADER-HAUTH:FAIL:DA_UNVERIFIED:0000000000000000")),
        ("loader-hauth-unenrolled", 0): (0, (CLOSED, *UNENROLLED)),
        ("loader-hauth-cleared", 1): (0, (CLOSED, *UNENROLLED))}
HALT_EXIT = 35  # loader serial::exit(0x11), as tools/test.py pins for M1:FAIL
# U25: the TEST profile has no firmware RNG; `loader-rng` and the HAUTH cases add a virtio-rng device.
LOADER_RNG = {"loader-probe": "ABSENT", "loader-rng": "PASS", "loader-hauth": "PASS",
              "loader-hauth-no-rng": "ABSENT", **dict.fromkeys(SEED, "PASS")}
LOADER_MARKERS = ("LOADER-TPM:TCG2:PRESENT", "LOADER-TPM:PCR13:ZERO", "LOADER-TPM:PASS")
# Provisioned boots: (mode, lockout step, TPMA_PERMANENT ownerAuthSet | lockoutAuthSet).
HAUTH_MODE = ((PROVISION, SET, 0), (EXISTING, KEPT, 5))
# The seeded cut between the ownerAuth and lockoutAuth changes: the loader only sets lockoutAuth.
REPAIRED = {(DA_CUT, 0): (EXISTING, SET, 1), ("loader-hauth-lockout-cut", 0): (EXISTING, SET, 1)}


def hauth_mode(case, boot):
    return REPAIRED.get((case, boot), HAUTH_MODE[boot])


VERIFY = "tpm-hauth-verify-test"


def loader(case, boot=0):
    """M1-HAUTH: the enrollment loader (TEST stand-in for S3b) runs only on the boots that pin
    PROVISION; every other HAUTH boot runs the verify-only loader (REL-05 §7.9)."""
    if LOADER.get(case) != "tpm-hauth-provision-test":
        return LOADER.get(case)
    halt = HALT.get((case, boot))
    return LOADER[case] if (halt[1][0] if halt else hauth_mode(case, boot)[0]) == PROVISION else VERIFY


def policy_steps(case, boot):
    _, lockout, _ = hauth_mode(case, boot)
    if lockout == KEPT:
        return DA_KEPT, KEPT
    return (DA_KEPT if case == DA_CUT else DA_SET), SET


def hauth_markers(case, boot):
    mode, _, _ = hauth_mode(case, boot)
    return ("LOADER-HAUTH:BEGIN", mode, "LOADER-HAUTH:BOUND", *policy_steps(case, boot), "LOADER-HAUTH:PCR13:CLOSED",
            "LOADER-HAUTH:EVENTLOG:CLOSED", "LOADER-HAUTH:READ:REFUSED", "LOADER-HAUTH:OWNER:REFUSED",
            "LOADER-HAUTH:RESIDUE:NONE", "LOADER-HAUTH:PASS")


# PCR 13 after the loader's CLOSED extend, per firmware bank bit: H(0^n || H(event)).
EVENT_CLOSED = b"BARYON-TRIAL-CLOSED-V1"
PCR_BANKS = ((0x0004, 0x1, "sha1"), (0x000B, 0x2, "sha256"), (0x000C, 0x4, "sha384"),
             (0x000D, 0x8, "sha512"))


def closed_banks(mask):
    """The loader's PCR13:BANK lines for a firmware bank mask; inactive banks are not read."""
    lines = []
    for alg, bit, name in PCR_BANKS:
        value = "INACTIVE"
        if mask & bit:
            size = hashlib.new(name).digest_size
            value = hashlib.new(name, bytes(size) + hashlib.new(name, EVENT_CLOSED).digest()).hexdigest()
        lines.append(f"LOADER-HAUTH:PCR13:BANK:{alg:016x}:{value}")
    return lines


def closed_events(mask):
    """The loader's EVENTLOG:DIGEST lines: the firmware log's last entry holds H(CLOSED)
    for exactly the active banks, in bank order, so replaying it gives closed_banks."""
    return [f"LOADER-HAUTH:EVENTLOG:DIGEST:{alg:016x}:{hashlib.new(name, EVENT_CLOSED).hexdigest()}"
            for alg, bit, name in PCR_BANKS if mask & bit]


COMMON = ("M2:PASS", "TPMCRB:BOUNDS:PASS", "TPMCRB:MAPPING:PASS",
          "IPCWAIT:MANIFEST:PASS", "IPCWAIT:REVOKED_FULL_QUEUE:PASS")


def markers(case, boot=0):
    if (case, boot) in HALT:
        return LOADER_MARKERS + ("LOADER-HAUTH:BEGIN",) + HALT[case, boot][1]
    final = ("TPMCRB:ABSENT:PASS",) if case == "absent" else ("TPMCRB:RELEASED:PASS", "TPMCRB:PASS")
    hauth = hauth_markers(case, boot) if case in PROVISIONED else ()
    # ANCHOR_UNKNOWN is counted in evaluate(): it interleaves with IPCWAIT markers.
    anchor = ((f"TPMCRB:ANCHOR_SERVED:{ANCHOR_SERVED.get(case, 1):020d}",)
              if case in ANCHOR_CASES else ())
    # run.is_success matches in serial order: the loader prints before EBS.
    return ((LOADER_MARKERS if case in LOADER else ()) + hauth + COMMON + anchor + final
            + run_ipc_wait.MARKERS[3:])


def evaluate(stdout, case, boot=0):
    if case not in FEATURES or not 0 <= boot < BOOTS.get(case, 1):
        raise ValueError("Unknown native TPM case")
    if (case, boot) in HALT:
        return halted(stdout, case, boot)
    result = run_ipc_wait.evaluate(stdout)
    for marker in markers(case, boot):
        if stdout.splitlines().count(marker) != 1:
            raise ValueError(f"Expected exactly one {marker}")
    if case in PROVISIONED:
        mode, _, bits = hauth_mode(case, boot)
        lines = stdout.splitlines()
        first, second = policy_steps(case, boot)
        if not lines.index("LOADER-HAUTH:BOUND") < lines.index(first) < lines.index(second) < lines.index("LOADER-HAUTH:PCR13:CLOSED"):
            raise ValueError("HAUTH policy and lockout steps out of order")
        if ({PROVISION, EXISTING, SET, KEPT, DA_SET, DA_KEPT} - {mode, first, second}) & set(lines):
            raise ValueError("HAUTH boot mode does not match the swtpm state")
        permanent = re.findall(r"^LOADER-HAUTH:PERMANENT:([0-9a-f]{16})$", stdout, re.M)
        if len(permanent) != 1 or (int(permanent[0], 16) & 0x5) != bits:
            raise ValueError("Invalid HAUTH ownerAuth/lockoutAuth state")
        result["HAUTH_PERMANENT"] = int(permanent[0], 16)
        # The refused owner command must leave the DA lockout counter (0x20E) unchanged.
        da = re.findall(r"^LOADER-HAUTH:DA:([0-9a-f]{16}):([0-9a-f]{16})$", stdout, re.M)
        if (len(da) != 1 or len(re.findall(r"^LOADER-HAUTH:DA:", stdout, re.M)) != 1
                or da[0][0] != da[0][1] or "LOADER-HAUTH:HALT:" in stdout
                or (int(da[0][0], 16) != 0) != (case in DA_SEEDED)):
            raise ValueError("Invalid HAUTH lockout-counter observation")
        result["HAUTH_DA_COUNTER"] = int(da[0][0], 16)
    elif "LOADER-HAUTH:" in stdout:
        raise ValueError("HAUTH loader output outside the loader-hauth case")
    if case in LOADER:
        result.update(loader_observations(stdout))
        if result["LOADER_RNG"] != LOADER_RNG[case]:
            raise ValueError(f"Loader RNG must be {LOADER_RNG[case]} in {case}")
        banks = re.findall(r"^LOADER-HAUTH:PCR13:BANK:.*$", stdout, re.M)
        if banks != (closed_banks(result["LOADER_BANKS"]) if case in PROVISIONED else []):
            raise ValueError("PCR 13 banks do not all hold the CLOSED value")
        events = re.findall(r"^LOADER-HAUTH:EVENTLOG:DIGEST:.*$", stdout, re.M)
        if events != (closed_events(result["LOADER_BANKS"]) if case in PROVISIONED else []):
            raise ValueError("The event log does not hold one CLOSED digest per active bank")
        case = "normal"
    elif "LOADER-TPM:" in stdout:
        raise ValueError("Loader TPM probe output in a kernel-only case")
    for name in ("WRITES", "BOUNDS_REJECTED", "QUARANTINED", "FAMILY"):
        values = re.findall(rf"^TPMCRB:{name}:([0-9]{{20}})$", stdout, re.M)
        expected = 0 if case == "absent" and name == "FAMILY" else 1
        if len(values) != expected:
            raise ValueError(f"Invalid native TPM {name} observation")
        if values:
            result[name] = int(values[0])
    if result["BOUNDS_REJECTED"] != 7:
        raise ValueError("Adapter bounds were not fully exercised")
    anchor_results = re.findall(r"^TPMCRB:ANCHOR_RESULT:([0-9]{20})$", stdout, re.M)
    served = re.findall(r"^TPMCRB:ANCHOR_SERVED:([0-9]{20})$", stdout, re.M)
    if case in ANCHOR_CASES:
        if (sorted(int(value) for value in anchor_results) != sorted([ANCHOR_CASES[case], 3])
                or served != [f"{ANCHOR_SERVED.get(case, 1):020d}"]):
            raise ValueError("Invalid S7 anchor completion or ungranted-caller result")
        if stdout.splitlines().count(ANCHOR_UNKNOWN) != int(case in ANCHOR_AMBIGUOUS_CASES):
            raise ValueError("An unknown NV_Extend outcome outside the fault-injected case")
        if stdout.splitlines().count(ANCHOR_REVOKED) != int(case in ANCHOR_REVOKE_CASES):
            raise ValueError("An injected revocation outside the revocation case")
        result["ANCHOR_RESULT"] = ANCHOR_CASES[case]
        result["ANCHOR_SERVED"] = ANCHOR_SERVED.get(case, 1)
    elif anchor_results or served or ANCHOR_UNKNOWN in stdout or ANCHOR_REVOKED in stdout:
        raise ValueError("S7 anchor evidence in a non-S7 profile")
    if case != "absent":
        if result["FAMILY"] != 0x322E3000 or result["WRITES"] == 0 or result["QUARANTINED"] != 0:
            raise ValueError("No completed TPM2 property query and release")
        if "TPMCRB:ABSENT:PASS" in stdout:
            raise ValueError("Absent TPM cannot approve the normal case")
    elif result["WRITES"] != 0 or result["QUARANTINED"] != 1 or "TPMCRB:PASS" in stdout:
        raise ValueError("Missing TPM must be quarantined without any hardware write")
    return result


def halted(stdout, case, boot):
    lines = stdout.splitlines()
    permanent = re.findall(r"^LOADER-HAUTH:PERMANENT:([0-9a-f]{16})$", stdout, re.M)
    bits, steps = HALT[case, boot]
    expected = ["LOADER-HAUTH:BEGIN", *(f"LOADER-HAUTH:PERMANENT:{value}" for value in permanent[:1]),
                *steps]
    if (len(permanent) != 1 or int(permanent[0], 16) & 0x5 != bits
            or [line for line in lines if line.startswith("LOADER-HAUTH:")] != expected):
        raise ValueError("The loader must halt at exactly the expected HAUTH step")
    if any(line.startswith(("KERNEL:", "M1:PASS", "M2:", "TPMCRB:", "IPCWAIT:")) for line in lines):
        raise ValueError("The kernel ran after a loader halt")
    result = loader_observations(stdout)
    if result["LOADER_RNG"] != LOADER_RNG[case]:
        raise ValueError(f"Loader RNG must be {LOADER_RNG[case]} in {case}")
    result["HAUTH_PERMANENT"] = int(permanent[0], 16)
    return result


def check_state(case, boot, entry):
    """Public swtpm state (tpm_seed.observe) around a pre-seeded case's boot."""
    seeded, after = entry.get("seeded"), entry["after"]
    if (case, boot) in HALT:
        if after != seeded:
            raise ValueError("The loader changed the seeded TPM state before halting")
        return
    if seeded is None:
        return
    if case in ANCHOR_CASES:
        expected = seeded
        if case in ("anchor-extend", "anchor-ambiguous"):
            expected = seeded | {"anchor": seeded["anchor"] | {
                "sha256": hashlib.sha256(tpm_seed.ANCHOR_NEXT).hexdigest()}}
        if after != expected:
            raise ValueError("The S7 anchor changed outside the one expected chain step")
        return
    # A repair sets lockoutAuth only: same HAUTH and LREC, no re-provisioning.
    if (case, boot) in REPAIRED and after != seeded | {"permanent": seeded["permanent"] | 0x4}:
        raise ValueError("The loader changed more than lockoutAuth on the cut state")
    # Re-provisioning ends with a freshly written LREC, never the seeded one.
    if hauth_mode(case, boot)[0] == PROVISION and after["lrec"].get("sha256") in (None, seeded["lrec"].get("sha256")):
        raise ValueError("The loader did not replace the seeded loader record")


def loader_observations(stdout):
    """Facts the probe loader printed; RNG presence is recorded, not required (U25)."""
    found = {}
    for name, pattern in (("BANKS", "[0-9a-f]{16}"), ("PERMANENT", "[0-9a-f]{16}"),
                          ("RNG", "PASS|ABSENT")):
        values = re.findall(rf"^LOADER-TPM:{name}:({pattern})$", stdout, re.M)
        if len(values) != 1 or len(re.findall(rf"^LOADER-TPM:{name}:", stdout, re.M)) != 1:
            raise ValueError(f"Invalid loader TPM {name} observation")
        found[f"LOADER_{name}"] = values[0] if name == "RNG" else int(values[0], 16)
    if not found["LOADER_BANKS"] & 0x2:
        raise ValueError("Loader TPM probe needs an active SHA-256 bank")
    return found


def swtpm(base_env=None):
    """The swtpm binary (documented local prefix, else PATH) and its environment."""
    prefix = LOCAL / "swtpm-native"
    # A matrix reuses the environment it checked before starting its workers.
    env = environment() if base_env is None else base_env.copy()
    # Another build, such as one without P-384 (docs/contracts/TPM2-CRB.md).
    chosen = env.get("BARYON_SWTPM")
    binary = Path(chosen or prefix / "usr/bin/swtpm")
    if chosen and not binary.is_file():
        raise RuntimeError("BARYON_SWTPM names no file")
    if not binary.is_file():
        found = shutil.which("swtpm", path=env["PATH"])
        if not found:
            raise RuntimeError("swtpm missing: install the test tool or restore the documented local prefix")
        binary = Path(found).resolve(strict=True)
    libraries = [prefix / "usr/lib/x86_64-linux-gnu/swtpm",
                 prefix / "usr/lib/x86_64-linux-gnu", prefix / "usr/lib"]
    env["LD_LIBRARY_PATH"] = os.pathsep.join(
        [str(p) for p in libraries if p.is_dir()]
        + ([env["LD_LIBRARY_PATH"]] if env.get("LD_LIBRARY_PATH") else [])
    )
    return binary, env


def fresh_state():
    if not BUILD.resolve().is_relative_to(ROOT.resolve()):
        raise ValueError("TPM state must be generated inside the checkout")
    directory = BUILD / "tpm" / uuid.uuid4().hex[:10]
    directory.mkdir(parents=True)
    (directory / "state").mkdir(mode=0o700)
    return directory


def fresh_snapshot():
    """Only the disposable comparison state may be removed."""
    directory = fresh_state()
    try:
        return tpm_seed.snapshot(*swtpm(), directory)
    finally:
        shutil.rmtree(directory)


def awake(directory, done):
    """For the whole start, the kernel too: QEMU 11.2.0 can lose the wake-up after a TPM command; any QMP command wakes it (#1792).

    Limit: so no trial shows a start without this help."""
    # Through the open directory, because the whole path can be too long for a socket.
    place = os.open(directory, os.O_PATH | os.O_DIRECTORY)
    while not done.wait(1):
        try:
            with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as qmp:
                qmp.settimeout(5)
                qmp.connect(f"/proc/self/fd/{place}/wake.sock")
                qmp.sendall(b'{"execute":"qmp_capabilities"}\n')
                while not done.wait(1):
                    qmp.sendall(b'{"execute":"query-status"}\n')
                    if not qmp.recv(1 << 16):
                        break
        except OSError:
            pass  # No QEMU yet, or it ended.
    os.close(place)


class BadRandom:
    """Spoils what the TPM answers to TPM2_GetRandom, between QEMU and swtpm. All else stays."""
    COMMAND = (0x17b).to_bytes(4, "big")
    KINDS = ("refused", "empty", "repeated", "halfway")

    def __init__(self, kind: str):
        if kind not in self.KINDS:
            raise ValueError(f"unknown fault {kind}")
        self.kind, self.asked, self.spoiled, self.good = kind, False, 0, 0

    def request(self, data: bytes) -> bytes:
        self.asked = data[6:10] == self.COMMAND
        return data

    def answer(self, data: bytes) -> bytes:
        if not self.asked:
            return data
        self.asked = False
        if self.kind == "halfway" and self.good == 0:
            self.good = 1
            return data
        self.good = 0
        self.spoiled += 1
        if self.kind == "repeated":
            return data[:12] + b"\x5a" * len(data[12:])
        code, body = (0, bytes(2)) if self.kind == "empty" else (0x101, b"")  # TPM_RC_FAILURE
        return b"\x80\x01" + (10 + len(body)).to_bytes(4, "big") + code.to_bytes(4, "big") + body


class SlowRandom(BadRandom):
    """A TPM that is slow after the start: until `done` it answers every request for random bytes
    that it is still testing itself. After that it gives what swtpm gives."""

    def __init__(self):
        super().__init__("refused")
        self.first, self.done, self.given = None, False, 0

    def answer(self, data: bytes) -> bytes:
        if not self.asked:
            return data
        self.asked, self.first = False, self.first or time.monotonic()
        if self.done:
            self.given += 1
            return data
        self.spoiled += 1
        return bytes.fromhex("80010000000a0000090a")  # TPM_RC_TESTING


class SlowExtend(BadRandom):
    """A TPM that needs `SECONDS` for an extend of PCR 13, which the loader and the kernel use. The profile gives it
    750 ms; the kernel allows every command 2 s (#2372)."""
    COMMAND = bytes.fromhex("000001820000000d")
    SECONDS = 1.0

    def __init__(self):
        super().__init__("refused")

    def request(self, data: bytes) -> bytes:
        self.asked = data[6:14] == self.COMMAND
        return data

    def answer(self, data: bytes) -> bytes:
        if self.asked:
            self.asked, self.spoiled = False, self.spoiled + 1
            time.sleep(self.SECONDS)
        return data


class SlowCommands(BadRandom):
    """A TPM that answers every command just inside the limit of one command, while `slow`. An operation of AUTH has
    10 s for all its commands together, so it ends too early (docs/contracts/TPM2-CRB.md)."""
    SECONDS = 1.9

    def __init__(self):
        super().__init__("refused")
        self.slow = False

    def request(self, data: bytes) -> bytes:
        if self.slow:
            self.spoiled += 1
            time.sleep(self.SECONDS)
        return data

    def answer(self, data: bytes) -> bytes:
        return data


def commands(log: str):
    """The commands in a swtpm log of level 20."""
    for block in re.findall(r"SWTPM_IO_Read: length \d+\n((?: [0-9A-F]{2})+ ?\n(?:(?: [0-9A-F]{2})+ ?\n)*)", log):
        yield bytes.fromhex("".join(block.split()))


def exposed(log: str) -> list[str]:
    """What someone on the connection between the guest and its TPM could read of an account:
    an authValue in a password session, a secret parameter that is not encrypted, or a session
    whose key everybody can compute.
    Without a created and an unsealed object the log proves nothing."""
    create, unseal, faults, seen = 0x153, 0x15e, [], set()
    for command in commands(log):
        code = int.from_bytes(command[6:10])
        if code == 0x18c:
            faults.append("PolicyPassword, so a password in a policy session")
        if code == 0x176 and command[10:14] == bytes.fromhex("40000007"):
            # Without a salt everybody can compute the key. A policy session that only collects
            # policies (type 1, no symmetric algorithm) needs none.
            at = 18 + 2 + int.from_bytes(command[18:20])
            at += 2 + int.from_bytes(command[at:at + 2])
            if command[at:at + 3] != bytes.fromhex("010010"):
                faults.append("a session without a salt")
        # A password session has an empty nonce, so its authValue stands right after it.
        for session in re.finditer(rb"\x40\x00\x00\x09\x00\x00.(..)", command, re.DOTALL):
            if session[1] != bytes(2):
                faults.append(f"a password in command {code:#x}")
        if code in (create, unseal):
            seen.add(code)
            nonce = 22 + int.from_bytes(command[22:24]) + 2
            wanted = 0x20 if code == create else 0x40
            if command[18] != 2 and command[18] != 3 or not command[nonce] & wanted:
                faults.append(f"command {code:#x} without encryption")
    return faults or [f"no command {code:#x}" for code in (create, unseal) if code not in seen]


class OlderTpm(BadRandom):
    """Someone between the computer and its TPM says that it has no P-384 (`hidden`), so that the loader takes the
    RSA key, and also gives that key a modulus that can be factored (`weak`). Or a TPM that has no SHA-384
    (`sha384`)."""
    KINDS = ("hidden", "weak", "sha384")
    MODULUS = bytes.fromhex((ROOT / "crates/tpm-session/tests/rsa.txt").read_text().split()[2])

    def request(self, data: bytes) -> bytes:
        self.asked = data[35:39] if data[6:10] == (0x131).to_bytes(4) else None
        # An unknown hash: the TPM must not make and keep a key of which the computer never hears.
        return data[:37] + b"\xff\xff" + data[39:] if self.refused() else data

    def refused(self) -> bool:
        kind = self.asked or b""
        return kind[:2] == b"\0\x23" and (self.kind != "sha384" or kind[2:] == b"\0\x0c")

    def answer(self, data: bytes) -> bytes:
        kind, refused, self.asked = (self.asked or b"")[:2], self.refused(), None
        if refused:
            self.spoiled += 1
            return bytes.fromhex("80010000000a000002e6")  # TPM_RC_CURVE for the template
        # Handle, parameterSize, and the public area up to its modulus.
        start = 14 + 4 + 2 + 58
        if kind == b"\x00\x01" and self.kind == "weak" and data[6:10] == bytes(4):
            self.good += 1
            return data[:start] + self.MODULUS + data[start + 256:]
        return data


@contextmanager
def backend(report, directory=None, tpm2=True, *, base_env=None, traffic=False):
    """A swtpm on a fresh private state, or on `directory` from an earlier boot.
    tpm2=False starts a TPM 1.2 device, for the unsupported-family negative case.
    traffic=True keeps every command and answer in `traffic.log`."""
    binary, env = swtpm(base_env)
    if not BUILD.resolve().is_relative_to(ROOT.resolve()):
        raise ValueError("TPM state must be generated inside the checkout")
    if directory is None:
        directory = fresh_state()
    elif not (directory / "state").is_dir() or not directory.resolve().is_relative_to(BUILD.resolve()):
        raise ValueError("Reused TPM state must be an existing state under the build directory")
    control = directory / "ctrl.sock"
    control.unlink(missing_ok=True)  # of an earlier start that was killed: it would look ready
    relative = directory.relative_to(ROOT).as_posix()
    # A swtpm that sends TPM2_Shutdown itself at every reset hides a guest that does
    # not send it: the end of QEMU must stay the power cut that it is on a computer.
    # Both came with swtpm 0.8.0: one without the flag (0.7.3 in CI) never sends the command.
    hides_cuts = tpm2 and "flags-opt-disable-auto-shutdown" in subprocess.check_output(
        [str(binary), "socket", "--tpm2", "--print-capabilities"], env=env, text=True)
    # Each child owns a new private state directory; do not require the optional
    # `lock` flag that the packaged swtpm 0.7.3 does not support.
    command = [str(binary), "socket", *(["--tpm2"] if tpm2 else []), "--tpmstate", f"dir={relative}/state",
               "--ctrl", f"type=unixio,path={relative}/ctrl.sock,mode=0600",
               "--flags", "startup-clear" + (",disable-auto-shutdown" if hides_cuts else ""),
               *(["--log", f"file={relative}/traffic.log,level=20"] if traffic else [])]
    if len(os.fsencode(f"{relative}/ctrl.sock")) > 107:
        raise ValueError("Use a shorter NOS_BUILD_DIR for the bounded Unix socket name")
    report["backend"] = {
        "command": [binary.name, *command[1:]], "binary_sha256": sha256(binary),
        "version": subprocess.check_output([str(binary), "--version"], env=env, text=True).strip(),
        "directory": build_reference(directory, BUILD), "log": build_reference(directory / "backend.log", BUILD),
    }
    done = threading.Event()
    wake = threading.Thread(target=awake, args=(directory, done), daemon=True)
    with (directory / "backend.log").open("ab") as stream:
        process = subprocess.Popen(command, cwd=ROOT, env=env, stdout=stream, stderr=subprocess.STDOUT)
        try:
            deadline = time.monotonic() + 5
            while not control.is_socket():
                if process.poll() is not None:
                    raise RuntimeError(f"swtpm exited during startup; see {relative}/backend.log")
                if time.monotonic() >= deadline:
                    raise RuntimeError("swtpm control socket startup timed out")
                time.sleep(0.01)
            wake.start()
            yield control
        finally:
            done.set()
            if process.poll() is None:
                try:
                    process.terminate()
                except PermissionError:
                    # A host swtpm AppArmor profile may refuse SIGTERM from the caller's
                    # label; the control channel stops it without a signal.
                    tpm_seed.shutdown(control)
            # swtpm 0.10.2 forgets a SIGTERM that comes while it takes the end of QEMU: its main loop sets
            # the flag back, then finds the notice of the signal again and again. Another one ends it.
            for again in range(1, 11):
                try:
                    status = process.wait(timeout=0.5)
                    break
                except subprocess.TimeoutExpired:
                    report["backend"]["signals_repeated"] = again
                    with suppress(PermissionError):
                        process.terminate()
            else:
                process.kill()
                status = process.wait(timeout=5)
            report["backend"]["exit_status"] = status
            report["backend"]["log_sha256"] = sha256(directory / "backend.log")
            if status not in (0, -15):
                raise RuntimeError(f"swtpm failed with exit {status}; see {relative}/backend.log")


def run(case):
    if case not in FEATURES:
        raise ValueError("Unknown native TPM case")
    frozen = source_hash()
    destination = BUILD / f"tpm-{case}-report.json"
    report = {"schema_version": 1, "passed": False, "case": case,
              "source_fingerprint_version": 3, "source_sha256": frozen,
              "scope": "fixed QEMU CRB MMIO, property query, release, isolation and missing-device refusal; loader-probe adds read-only firmware TCG2 SubmitCommand and EFI_RNG_PROTOCOL presence before EBS, loader-rng the same with a TEST virtio-rng device; loader-hauth adds TEST M1-HAUTH BOUND provisioning (HAUTH, LREC, ownerAuth, lockoutAuth) and the PCR 13 CLOSED extend in a disposable swtpm state, checked against the firmware TCG2 event log, then a second boot on that state; loader-hauth-no-rng halts after that extend without a firmware RNG and never reaches the kernel; the pre-seeded cases prepare the disposable state with raw swtpm commands first (platform HAUTH squat, foreign ownerAuth, owner HAUTH squat under a foreign or the empty ownerAuth, one DA-counted failure on a removed scratch index, independent lockout authority with unpinned DA parameters, flipped LREC binding after a provisioning boot, power cuts after each provisioning step up to the one between the ownerAuth and lockoutAuth changes, a never-provisioned TPM and a TPM2_Clear after a provisioning boot) and record public state before and after; only boots that pin MODE:PROVISION run the TEST enrollment loader, every other HAUTH boot the verify-only loader, which halts TPM_UNENROLLED with RECOVERY:REQUIRED on an unset ownerAuth; no product keys, genesis, ACCEPTED or antirollback"}
    if case in ANCHOR_READ_CASES:
        report["scope"] = ("REL-05 S7 slice 1, TEST-only domain-0 NV_Read through a live ANCHOR "
                           "grant and private completion; seeded genesis or absent index in a "
                           "disposable swtpm, with an ungranted caller and no TPM-state mutation. "
                           "No domain-1 storage, extend, instance, signed enrollment, recovery "
                           "or product acceptance is established.")
    elif case in ANCHOR_EXTEND_CASES:
        report["scope"] = ("REL-05 S7 slice 2, opt-in TEST-only domain-0 compare-and-extend "
                           "over disposable swtpm, with a stale-expected refusal and ungranted "
                           "caller. Only one fixed store digest is exercised; no domain-1 storage, "
                           "instance, signed enrollment, recovery, hardware atomicity or product "
                           "acceptance is established.")
    elif case in ANCHOR_REVOKE_CASES:
        report["scope"] = ("REL-05 S7 slice 4, opt-in TEST-only fault injection: after the "
                           "domain-0 compare read of a submitted extend, the kernel closes the "
                           "caller's ANCHOR handle through the engine's close. The live-authority "
                           "check at the mutation boundary refuses NV_Extend, the ticket is never "
                           "delivered, the closed handle queues nothing new and the chain does "
                           "not move. No holder-initiated close racing the serve loop, "
                           "revocation while queued or after the write, transport cancellation, "
                           "process exit, NV_RATE, budget exhaustion, domain-1 storage or "
                           "product acceptance is established.")
    elif case in ANCHOR_AMBIGUOUS_CASES:
        report["scope"] = ("REL-05 S7 slice 3, opt-in TEST-only fault injection: the first "
                           "domain-0 NV_Extend gets a one-tick kernel deadline, so the CRB "
                           "transport's timeout path discards its response. The kernel reports "
                           "Unavailable without resubmitting, the caller's naive retry conflicts "
                           "and a fresh read shows exactly one chain step. No physical timeout, "
                           "torn NV write, power loss, revocation, NV_RATE, budget exhaustion, "
                           "domain-1 storage or product acceptance is established.")
    save_json(destination, report)
    try:
        report["loader_features"] = [loader(case, boot) for boot in range(BOOTS.get(case, 1))]
        images = {}
        for feature in dict.fromkeys(report["loader_features"]):
            manifest = build(feature, FEATURES[case], feature or FEATURES[case])
            if (manifest["kernel_feature"] != FEATURES[case]
                    or manifest["loader_feature"] != feature
                    or manifest["source_sha256"] != frozen or source_hash() != frozen):
                raise ValueError("TPM build source/profile changed")
            # build() reuses BUILD/esp, so each loader profile keeps its own copy.
            esp = BUILD / "tpm-esp" / (feature or FEATURES[case])
            shutil.rmtree(esp, ignore_errors=True)
            shutil.copytree(BUILD / "esp", esp)
            images[feature] = esp, manifest

        def guest(control=None, boot=0):
            label = f"tpm-{case}" if boot == 0 else f"tpm-{case}-boot{boot}"
            esp, manifest = images[loader(case, boot)]
            report["guest"] = run_guest(
                label, esp=esp, required_markers=markers(case, boot), tpm_socket=control,
                forbidden_markers=("TPMCRB:FAIL:", "IPCWAIT:FAIL:", "PANIC", "M3:FAIL:", "LOADER-TPM:FAIL:")
                + (() if (case, boot) in HALT else ("LOADER-HAUTH:FAIL:",)),
                expected_exit=HALT_EXIT if (case, boot) in HALT else 33,
                expected_kernel_sha256=manifest["kernel"]["sha256"],
                expected_loader_sha256=manifest["loader"]["sha256"],
                virtio_rng=LOADER_RNG.get(case) == "PASS",
            )
            if not report["guest"]["passed"]:
                raise ValueError("Native TPM guest failed; inspect retained serial/stderr")
            report["observed"] = evaluate(report["guest"]["stdout"], case, boot)

        if case == "absent":
            guest()
        elif case in BOOTS or case in SEED:
            directory, report["boots"] = None, []
            for boot in range(BOOTS.get(case, 1)):
                entry = {}
                if SEED.get(case, (None,))[0] == boot:
                    directory = directory or fresh_state()
                    entry["seeded"] = tpm_seed.seed(*swtpm(), directory, SEED[case][1])
                    # §7.9: nothing the loader reads tells a cleared TPM from a new one.
                    if SEED[case][1] == "clear" and entry["seeded"] != fresh_snapshot():
                        raise ValueError("A cleared TPM must look exactly like a never-provisioned one")
                with backend(report, directory) as control:
                    guest(control, boot)
                directory = control.parent
                # Sensitivity: the loader's 0x20E read must show the seeded DA-counted failure.
                if case in DA_SEEDED:
                    seed = entry["seeded"] if boot == 0 else report["boots"][0]["seeded"]
                    if report["observed"]["HAUTH_DA_COUNTER"] != seed["lockout_counter"]:
                        raise ValueError("The loader did not read the seeded DA lockout counter")
                if case in SEED:
                    # Public state after the boot; a halt must leave the seeded state as it was.
                    entry["after"] = tpm_seed.snapshot(*swtpm(), directory)
                    check_state(case, boot, entry)
                report["boots"].append(entry | {key: report.pop(key) for key in ("backend", "guest", "observed")})
        else:
            with backend(report) as control:
                guest(control)
        if source_hash() != frozen:
            raise ValueError("Source changed during native TPM run")
        report["passed"] = True
    except Exception as error:
        report["error"] = f"{type(error).__name__}: {error}"
        save_json(destination, report)
        raise
    save_json(destination, report)
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--case", choices=FEATURES, default="normal")
    args = parser.parse_args()
    print(json.dumps(run(args.case), sort_keys=True))
