#!/usr/bin/env python3
"""B03 PCR 13 revival probe, part 2: HAUTH read via PolicyAuthorize (replay).

Feasibility probe, not acceptance evidence. A fresh standalone swtpm (no QEMU)
receives raw TPM 2.0 command bytes; no tpm2-tools. A test NV index models
HAUTH with the attributes of COLD-FRESHNESS-ANCHOR.md (OWNERWRITE | POLICYREAD
| WRITEALL | NO_DA, 64 bytes) but authPolicy = PolicyAuthorize(K_hauth name,
empty policyRef) followed by PolicyCommandCode(NV_Read). K_hauth is a
disposable ECC P-256 TEST key generated in
memory for this run; its private part is never written anywhere. An approval
is K_hauth's ECDSA signature over aHash = H(approvedPolicy || policyRef) with
approvedPolicy = PolicyPCR({SHA-256: 4, 13}, H(P4 || 0^32)), computed
host-side with hashlib.

Every case is one simulated boot: Shutdown, swtpm CMD_INIT (power cycle),
Startup(CLEAR), replay of the PCR 4 extends observed in part 1 (all banks),
then the loader's read flow: LoadExternal(K public, owner hierarchy),
VerifySignature -> ticket, StartAuthSession(policy), PolicyPCR(4, 13),
PolicyAuthorize, PolicyCommandCode(NV_Read), NV_Read with that session.
Each refused case is preceded by its positive twin built by the same function.

Usage: python3 -B hauth_policy.py <workdir> <pcr4-events.json>
Writes transcript-hauth.txt into the caller's current directory.
"""
import hashlib
import json
import os
import pathlib
import shutil
import socket
import struct
import subprocess
import sys
import time

from cryptography.hazmat.primitives import hashes
from cryptography.hazmat.primitives.asymmetric import ec, utils

H = lambda b: hashlib.sha256(b).digest()
Z32 = bytes(32)

# Constants (TPM 2.0 Library Part 2)
ST_NO_SESSIONS, ST_SESSIONS = 0x8001, 0x8002
RH_OWNER, RH_NULL, RS_PW = 0x40000001, 0x40000007, 0x40000009
ALG = dict(sha1=0x0004, sha256=0x000B, sha384=0x000C, sha512=0x000D)
ALG_NULL, ALG_ECC, ALG_ECDSA, ECC_NIST_P256 = 0x0010, 0x0023, 0x0018, 0x0003
SE_POLICY, SU_CLEAR = 0x01, 0x0000
CC = dict(NV_DefineSpace=0x12A, NV_Write=0x137, NV_Read=0x14E, NV_ReadPublic=0x169, Startup=0x144,
          Shutdown=0x145, LoadExternal=0x167, PolicyAuthorize=0x16A, PolicyCommandCode=0x16C,
          FlushContext=0x165, StartAuthSession=0x176, VerifySignature=0x177, GetCapability=0x17A,
          PCR_Read=0x17E, PolicyPCR=0x17F, PCR_Extend=0x182, PolicyGetDigest=0x189)
OWNERWRITE, WRITEALL, POLICYREAD, NO_DA = 1 << 1, 1 << 12, 1 << 19, 1 << 25
ATTR_HAUTH = OWNERWRITE | POLICYREAD | WRITEALL | NO_DA
assert ATTR_HAUTH == 0x02081002  # ATTR_HAUTH of crates/update-core/src/trial_tpm.rs
TEST_HAUTH = 0x0100B3A0          # free test handle; the product HAUTH is 0x0100B304
# Public, fixed TEST content (not a secret): stands in for ownerAuth || lockoutAuth.
PATTERN = H(b"B03-PCR13-PROBE-TEST-HAUTH-0") + H(b"B03-PCR13-PROBE-TEST-HAUTH-1")
OPEN_EVENT = b"BARYON-TRIAL-OPEN-V1"
POLICY_LOADER_READ = bytes.fromhex("339de5436134b5c65b80a51f1efae32ed9d89f664bf5e132551e35c7ad82ae82")

OUT = []


def log(line=""):
    print(line)
    OUT.append(line)


def b2(data):
    return struct.pack(">H", len(data)) + data


RC_NAMES = {0x000: "TPM_RC_SUCCESS", 0x100: "TPM_RC_INITIALIZE", 0x12F: "TPM_RC_AUTH_UNAVAILABLE",
            0x124: "TPM_RC_POLICY_CC", 0x128: "TPM_RC_PCR_CHANGED", 0x149: "TPM_RC_NV_AUTHORIZATION",
            0x082: "TPM_RC_ATTRIBUTES", 0x083: "TPM_RC_HASH", 0x084: "TPM_RC_VALUE", 0x085: "TPM_RC_HIERARCHY",
            0x08B: "TPM_RC_HANDLE", 0x08E: "TPM_RC_AUTH_FAIL", 0x08F: "TPM_RC_NONCE", 0x095: "TPM_RC_SIZE",
            0x09B: "TPM_RC_SIGNATURE", 0x09D: "TPM_RC_POLICY_FAIL", 0x0A0: "TPM_RC_TICKET", 0x0A2: "TPM_RC_BAD_AUTH"}


def decode_rc(rc):
    if rc == 0:
        return "TPM_RC_SUCCESS"
    if rc & 0x80:  # format 1
        base = (rc & 0x3F) | 0x80
        n = (rc >> 8) & 0xF
        where = "parameter" if rc & 0x40 else ("session" if n & 0x8 else "handle")
        idx = n if rc & 0x40 else (n & 0x7)
        return f"{RC_NAMES.get(base, hex(base))} ({where} {idx})"
    return RC_NAMES.get(rc & 0xFFF, hex(rc))


# ---------------------------------------------------------------- host-side policy constants
def pcr_select(pcrs):
    sel = bytearray(3)
    for p in pcrs:
        sel[p // 8] |= 1 << (p % 8)
    return struct.pack(">IHB", 1, ALG["sha256"], 3) + bytes(sel)


def policy_pcr(prev, pcrs, values):
    return H(prev + struct.pack(">I", CC["PolicyPCR"]) + pcr_select(pcrs) + H(b"".join(values)))


def policy_cc(prev, cc):
    return H(prev + struct.pack(">II", CC["PolicyCommandCode"], CC[cc]))


def policy_authorize(key_name, ref):
    return H(H(Z32 + struct.pack(">I", CC["PolicyAuthorize"]) + key_name) + ref)


def approved_for(p4):
    return policy_pcr(Z32, (4, 13), (p4, Z32))


def ecc_public(key):
    """TPMT_PUBLIC of an ECC P-256 ECDSA/SHA-256 signing key and its Name (nameAlg SHA-256)."""
    n = key.public_key().public_numbers()
    t = struct.pack(">HHI", ALG_ECC, ALG["sha256"], (1 << 18) | (1 << 6)) + b2(b"")  # sign | userWithAuth
    t += struct.pack(">HHHHH", ALG_NULL, ALG_ECDSA, ALG["sha256"], ECC_NIST_P256, ALG_NULL)
    t += b2(n.x.to_bytes(32, "big")) + b2(n.y.to_bytes(32, "big"))
    return t, struct.pack(">H", ALG["sha256"]) + H(t)


def sign(key, digest):
    r, s = utils.decode_dss_signature(key.sign(digest, ec.ECDSA(utils.Prehashed(hashes.SHA256()))))
    return struct.pack(">HH", ALG_ECDSA, ALG["sha256"]) + b2(r.to_bytes(32, "big")) + b2(s.to_bytes(32, "big"))


# ---------------------------------------------------------------- raw TPM transport
def pw_auth():
    a = struct.pack(">I", RS_PW) + b2(b"") + b"\x01" + b2(b"")
    return struct.pack(">I", len(a)) + a


def policy_auth(session):
    a = struct.pack(">I", session) + b2(b"") + b"\x00" + b2(b"")  # continueSession clear, empty hmac
    return struct.pack(">I", len(a)) + a


def recv_exact(sock, size):
    data = b""
    while len(data) < size:
        chunk = sock.recv(size - len(data))
        if not chunk:
            raise ConnectionError("TPM disconnected while reading response")
        data += chunk
    return data


class Tpm:
    def __init__(self, path):
        self.path = path
        self.terse = False  # True: log label and response code only (positive twins repeat case a)
        self.connect()

    def connect(self):
        self.sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.sock.connect(self.path)

    def raw(self, cmd):
        self.sock.sendall(cmd)
        hdr = recv_exact(self.sock, 10)
        size = struct.unpack(">I", hdr[2:6])[0]
        if size < len(hdr):
            raise ValueError(f"invalid TPM response size {size}")
        return hdr + recv_exact(self.sock, size - len(hdr))

    def cmd(self, label, cc, handles=b"", auth=None, params=b"", quiet=False):
        tag = ST_SESSIONS if auth is not None else ST_NO_SESSIONS
        body = handles + (auth or b"") + params
        c = struct.pack(">HII", tag, 10 + len(body), CC[cc]) + body
        r = self.raw(c)
        rc = struct.unpack(">I", r[6:10])[0]
        log(f"== {label}  rc 0x{rc:03X} {decode_rc(rc)}")
        if not (quiet or self.terse):
            log(f"   cmd  {c.hex()}")
            log(f"   resp {r.hex()}")
        return rc, r


def ctrl(path, payload):
    c = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    c.connect(path)
    c.sendall(payload)
    res = c.recv(4)
    c.close()
    return struct.unpack(">I", res)[0]


RESULTS = []


def check(name, ok, detail=""):
    RESULTS.append((name, ok, detail))
    log(f"** CHECK {'PASS' if ok else 'FAIL'}: {name}{f': {detail}' if detail else ''}")


def pcr_read(t, pcr):
    rc, r = t.cmd(f"PCR_Read sha256 PCR{pcr}", "PCR_Read", params=pcr_select((pcr,)), quiet=True)
    log(f"   value {r[-32:].hex()}")
    return r[-32:]


def pcr_extend(t, pcr, digests, label):
    vals = struct.pack(">I", len(digests)) + b"".join(
        struct.pack(">H", ALG[a]) + bytes.fromhex(d) for a, d in sorted(digests.items(), key=lambda x: ALG[x[0]]))
    return t.cmd(f"PCR_Extend {pcr} [{','.join(sorted(digests, key=ALG.get))}] {label}", "PCR_Extend",
                 struct.pack(">I", pcr), pw_auth(), vals, quiet=True)[0]


def reboot(t):
    log("-- reboot: Shutdown(CLEAR), swtpm CMD_INIT, Startup(CLEAR)")
    t.cmd("Shutdown(CLEAR)", "Shutdown", params=struct.pack(">H", SU_CLEAR), quiet=True)
    res = ctrl("ctl.sock", struct.pack(">II", 2, 0))
    log(f"== swtpm CMD_INIT result {res}")
    t.sock.close()
    t.connect()
    t.cmd("Startup(CLEAR)", "Startup", params=struct.pack(">H", SU_CLEAR), quiet=True)


def flush(t, h):
    return t.cmd(f"FlushContext 0x{h:08X}", "FlushContext", params=struct.pack(">I", h), quiet=True)[0]


def load_external(t, key, label):
    pub, name = ecc_public(key)
    rc, r = t.cmd(f"LoadExternal({label} public, owner hierarchy)", "LoadExternal",
                  params=b2(b"") + b2(pub) + struct.pack(">I", RH_OWNER))
    handle = struct.unpack(">I", r[10:14])[0] if rc == 0 else None
    tpm_name = r[16:16 + struct.unpack(">H", r[14:16])[0]] if rc == 0 else None
    return rc, handle, name, tpm_name


def verify_signature(t, handle, digest, sig, label):
    rc, r = t.cmd(f"VerifySignature {label}", "VerifySignature", struct.pack(">I", handle), None,
                  b2(digest) + sig)
    return rc, (r[10:] if rc == 0 else None)


def attempt(t, keys, label, replay, expected_p4, approved, pcr13=False, signer="K_hauth", sig_ref=b"",
            present_approved=None, present_ref=None, command_code=True):
    """One simulated boot plus the loader read flow. Returns (PolicyAuthorize rc, NV_Read rc, data ok)."""
    log(f"\n### {label}")
    reboot(t)
    check(f"{label}: PCR 4 and 13 zero after reboot", pcr_read(t, 4) == Z32 and pcr_read(t, 13) == Z32)
    for ev in replay:
        pcr_extend(t, 4, ev["digests"], ev["label"])
    if pcr13:
        pcr_extend(t, 13, {"sha256": H(OPEN_EVENT).hex()}, "H(BARYON-TRIAL-OPEN-V1)")
    p4 = pcr_read(t, 4)
    pcr_read(t, 13)
    check(f"{label}: PCR 4 after replay == part 1 fold", p4 == expected_p4, p4.hex())
    rc, kh, name, tpm_name = load_external(t, keys[signer], signer)
    check(f"{label}: LoadExternal name == host-computed name", rc == 0 and tpm_name == name, name.hex())
    a_hash = H(approved + sig_ref)
    sig = sign(keys[signer], a_hash)
    log(f"   approval: approvedPolicy {approved.hex()} policyRef {sig_ref!r} signer {signer}")
    rc, ticket = verify_signature(t, kh, a_hash, sig, f"(approval as signed, key {signer})")
    pa = approved if present_approved is None else present_approved
    pr = sig_ref if present_ref is None else present_ref
    if (pa, pr) != (approved, sig_ref):
        rc_alt, _ = verify_signature(t, kh, H(pa + pr), sig, "(altered approvedPolicy/policyRef, same signature)")
        log(f"   INFO altered approval against its signature -> {decode_rc(rc_alt)}")
    if signer != "K_hauth":
        _, kh2, _, _ = load_external(t, keys["K_hauth"], "K_hauth")
        rc_x, _ = verify_signature(t, kh2, a_hash, sig, f"({signer} signature checked with K_hauth)")
        log(f"   INFO {signer} signature under K_hauth -> {decode_rc(rc_x)}")
        flush(t, kh2)
    rc, r = t.cmd("StartAuthSession POLICY unbound unsalted", "StartAuthSession",
                  struct.pack(">II", RH_NULL, RH_NULL), None,
                  b2(b"BaryonPcr13Nonce") + b2(b"") + bytes([SE_POLICY]) + struct.pack(">HH", ALG_NULL, ALG["sha256"]),
                  quiet=True)
    s = struct.unpack(">I", r[10:14])[0]
    t.cmd("PolicyPCR({sha256: 4, 13}), empty pcrDigest", "PolicyPCR", struct.pack(">I", s), None,
          b2(b"") + pcr_select((4, 13)))
    _, r = t.cmd("PolicyGetDigest", "PolicyGetDigest", struct.pack(">I", s), quiet=True)
    log(f"   session digest before PolicyAuthorize {r[12:44].hex()} (== approved for A: {r[12:44] == approved})")
    rc_pa, _ = t.cmd(f"PolicyAuthorize(approvedPolicy {pa.hex()[:16]}.., policyRef {pr!r}, keySign {name.hex()[:16]}..)",
                     "PolicyAuthorize", struct.pack(">I", s), None,
                     b2(pa) + b2(pr) + b2(name) + (ticket or struct.pack(">HI", 0x8022, RH_NULL) + b2(b"")))
    if command_code:
        t.cmd("PolicyCommandCode(NV_Read)", "PolicyCommandCode", struct.pack(">I", s), None,
              struct.pack(">I", CC["NV_Read"]), quiet=True)
    _, r = t.cmd("PolicyGetDigest", "PolicyGetDigest", struct.pack(">I", s), quiet=True)
    log(f"   session digest after PolicyAuthorize{' + PolicyCommandCode' if command_code else ''} {r[12:44].hex()}")
    rc_nv, r = t.cmd(f"NV_Read 0x{TEST_HAUTH:08X} 64 bytes via policy session", "NV_Read",
                     struct.pack(">II", TEST_HAUTH, TEST_HAUTH), policy_auth(s), struct.pack(">HH", 64, 0))
    data_ok = rc_nv == 0 and r[16:80] == PATTERN
    if rc_nv:
        flush(t, s)  # a failed authorisation leaves the session loaded
    flush(t, kh)
    return rc_pa, rc_nv, data_ok


def main(work, events_path):
    events = json.loads(pathlib.Path(events_path).read_text())
    runs = events["runs"]
    fold = {r: bytes.fromhex(runs[r]["pcr4_final_observed"]["sha256"]) for r in ("A1", "B", "BRA")}
    for r in fold:
        assert runs[r]["pcr4_final_observed"] == runs[r]["pcr4_final_predicted"]
    work = os.path.abspath(work)
    shutil.rmtree(work, ignore_errors=True)
    os.makedirs(os.path.join(work, "state"))
    evidence = os.getcwd()
    os.chdir(work)
    keys = {"K_hauth": ec.generate_private_key(ec.SECP256R1()), "K_other": ec.generate_private_key(ec.SECP256R1())}
    sw = subprocess.Popen(["swtpm", "socket", "--tpm2", "--tpmstate", "dir=state",
                           "--server", "type=unixio,path=srv.sock", "--ctrl", "type=unixio,path=ctl.sock",
                           "--flags", "not-need-init,startup-clear", "--log", "file=swtpm-hauth.log"])
    table = []
    try:
        for _ in range(100):
            if os.path.exists("srv.sock"):
                break
            time.sleep(0.05)
        t = Tpm("srv.sock")
        log("# B03 PCR 13 revival probe, part 2: HAUTH read via PolicyAuthorize (replay, standalone swtpm)")
        log("# K_hauth and K_other: disposable ECC P-256 TEST keys generated in memory for this run only;")
        log("# private parts never written. Public areas below (TPMT_PUBLIC hex).")
        for k in keys:
            pub, name = ecc_public(keys[k])
            log(f"# {k} public {pub.hex()}")
            log(f"# {k} name   {name.hex()}")
        name_h = ecc_public(keys["K_hauth"])[1]
        auth_policy = policy_cc(policy_authorize(name_h, b""), "NV_Read")
        approved_a = approved_for(fold["A1"])
        approved_b = approved_for(fold["B"])
        check("host policy code reproduces POLICY_LOADER_READ (PolicyPCR(13=0) + CC_NV_Read)",
              policy_cc(policy_pcr(Z32, (13,), (Z32,)), "NV_Read") == POLICY_LOADER_READ)
        log(f"# P4(A) from part 1 = {fold['A1'].hex()}")
        log(f"# approved policy for A = PolicyPCR({{4,13}}, H(P4(A)||0^32)) = {approved_a.hex()}")
        log(f"# test HAUTH authPolicy = PolicyAuthorize(K_hauth name, empty ref) + CC(NV_Read) = {auth_policy.hex()}")

        log("\n### Setup: define and write test HAUTH")
        pub = struct.pack(">IHI", TEST_HAUTH, ALG["sha256"], ATTR_HAUTH) + b2(auth_policy) + struct.pack(">H", 64)
        rc, _ = t.cmd(f"NV_DefineSpace 0x{TEST_HAUTH:08X} attrs 0x{ATTR_HAUTH:08X}", "NV_DefineSpace",
                      struct.pack(">I", RH_OWNER), pw_auth(), b2(b"") + b2(pub))
        check("define test HAUTH", rc == 0, decode_rc(rc))
        rc, r = t.cmd("NV_ReadPublic", "NV_ReadPublic", struct.pack(">I", TEST_HAUTH))
        attrs = struct.unpack(">I", r[18:22])[0]
        plen = struct.unpack(">H", r[22:24])[0]
        check("NV_ReadPublic attrs and authPolicy == host values",
              attrs == ATTR_HAUTH and r[24:24 + plen] == auth_policy, f"attrs=0x{attrs:08X}")
        rc, _ = t.cmd("NV_Write test pattern (owner password, empty ownerAuth)", "NV_Write",
                      struct.pack(">II", RH_OWNER, TEST_HAUTH), pw_auth(), b2(PATTERN) + struct.pack(">H", 0),
                      quiet=True)
        check("write test pattern (OWNERWRITE)", rc == 0, decode_rc(rc))
        rc, _ = t.cmd("NV_Read with index password (no AUTHREAD)", "NV_Read",
                      struct.pack(">II", TEST_HAUTH, TEST_HAUTH), pw_auth(), struct.pack(">HH", 64, 0))
        check("password read through index refused", rc != 0, decode_rc(rc))
        table.append(("g1", "index password read (no AUTHREAD)", "-", rc, False))
        rc, _ = t.cmd("NV_Read with owner password (no OWNERREAD)", "NV_Read",
                      struct.pack(">II", RH_OWNER, TEST_HAUTH), pw_auth(), struct.pack(">HH", 64, 0))
        check("owner read refused", rc != 0, decode_rc(rc))
        table.append(("g2", "owner password read (no OWNERREAD)", "-", rc, False))

        A, B, BRA = (runs[r]["pcr4"] for r in ("A1", "B", "BRA"))
        twin = dict(replay=A, expected_p4=fold["A1"], approved=approved_a)
        cases = [("a", "A replay, PCR 13 = 0, K_hauth approval for A", {}, True),
                 ("b", "B replay, approval for A", dict(replay=B, expected_p4=fold["B"]), False),
                 ("c", "B_RET-then-A replay, approval for A", dict(replay=BRA, expected_p4=fold["BRA"]), False),
                 ("d", "A replay + PCR 13 extended once, approval for A", dict(pcr13=True), False),
                 ("e", "A replay, approval for A signed by K_other", dict(signer="K_other"), False),
                 ("f1", "B replay, approvedPolicy altered to policy(B), A's ticket",
                  dict(replay=B, expected_p4=fold["B"], present_approved=approved_b), False),
                 ("f2", "A replay, policyRef altered to b'x', A's ticket", dict(present_ref=b"x"), False),
                 ("f3", "A replay, valid K_hauth approval with policyRef b'BARYON-LOADER-TEST-R1'",
                  dict(sig_ref=b"BARYON-LOADER-TEST-R1"), False),
                 ("f4", "A replay, loader omits PolicyCommandCode(NV_Read)",
                  dict(command_code=False), False)]
        for cid, desc, override, expect_ok in cases:
            if cid != "a":
                t.terse = True
                rc_pa, rc_nv, ok = attempt(t, keys, f"({cid}) positive twin: {cases[0][1]}", **twin)
                t.terse = False
                check(f"({cid}) twin: NV_Read succeeds with test pattern", ok, decode_rc(rc_nv))
                table.append((f"{cid}+", "positive twin (= a)", rc_pa, rc_nv, ok))
            rc_pa, rc_nv, ok = attempt(t, keys, f"({cid}) {desc}", **{**twin, **override})
            check(f"({cid}) {desc}: {'read succeeds' if expect_ok else 'read refused'}", ok == expect_ok,
                  f"PolicyAuthorize {decode_rc(rc_pa)}; NV_Read {decode_rc(rc_nv)}")
            table.append((cid, desc, rc_pa, rc_nv, ok))

        log("\n### Leak check: loaded sessions and transient objects")
        for first in (0x02000000, 0x03000000, 0x80000000):
            rc, r = t.cmd(f"GetCapability(HANDLES, 0x{first:08X})", "GetCapability",
                          params=struct.pack(">III", 1, first, 64), quiet=True)
            n = struct.unpack(">I", r[15:19])[0]
            check(f"no handles left in range 0x{first:08X}", rc == 0 and n == 0, f"count={n}")
    finally:
        try:
            ctrl("ctl.sock", struct.pack(">I", 3))
        except OSError as exc:
            log(f"swtpm ctrl shutdown: {exc}")
        sw.wait(timeout=10)
        os.chdir(evidence)

    log("\n# CASE TABLE (id | description | PolicyAuthorize rc | NV_Read rc | test pattern returned)")
    for cid, desc, rc_pa, rc_nv, ok in table:
        pa = rc_pa if isinstance(rc_pa, str) else f"0x{rc_pa:03X} {decode_rc(rc_pa)}"
        log(f"{cid} | {desc} | {pa} | 0x{rc_nv:03X} {decode_rc(rc_nv)} | {ok}")
    log("\n# SUMMARY")
    for name, ok, detail in RESULTS:
        log(f"{'PASS' if ok else 'FAIL'}  {name}{f'  {detail}' if detail else ''}")
    return 0 if all(ok for _, ok, _ in RESULTS) else 1


if __name__ == "__main__":
    rc = main(sys.argv[1], sys.argv[2])
    with open("transcript-hauth.txt", "w") as f:
        f.write("\n".join(OUT) + "\n")
    sys.exit(rc)
