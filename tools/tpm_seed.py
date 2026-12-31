"""Pre-seeded disposable swtpm states for the M1-HAUTH and S7 anchor cases of run_tpm.py and the
enrolled cases of run_product_boot.py (TEST only).

Raw TPM 2.0 commands over a short-lived swtpm `--server` socket on a state
directory under the build tree, while PCR 13 is at its reset value (the
boot-path position of threat T5, out of scope until B04). No command or
response bytes are printed or stored: the foreign ownerAuth, the scratch
authValue and the HAUTH secret of the lockout cut are fresh TEST values that
are discarded; the anchor seed extends the public golden-vector genesis event. `observe` reads back only public
facts.
"""
from __future__ import annotations

from contextlib import contextmanager
import hashlib
import os
from pathlib import Path
import socket
import struct
import subprocess
import time

HAUTH, LREC = 0x0100B304, 0x0100B305
TRIAL, CONFIRM, FLOOR, GEN = 0x0100B300, 0x0100B301, 0x0100B302, 0x0100B303
# LoaderRecord BOUND (crates/update-core/src/trial.rs): magic, 40 zero bytes, SHA-256(HAUTH)[:16].
LREC_MAGIC, LREC_BINDING_LEN = b"BOSLRC01", 16
# TEST scratch index for the DA seed; defined and undefined within that seed.
SCRATCH = 0x0100B3DA
RH_LOCKOUT = 0x4000000A
RH_OWNER, RH_NULL, RS_PW, RH_PLATFORM = 0x40000001, 0x40000007, 0x40000009, 0x4000000C
RH_ENDORSEMENT = 0x4000000B
CC = {"NV_UndefineSpace": 0x122, "HierarchyChangeAuth": 0x129, "NV_DefineSpace": 0x12A,
      "NV_Write": 0x137, "NV_Read": 0x14E, "NV_ReadPublic": 0x169, "PolicyCommandCode": 0x16C,
      "StartAuthSession": 0x176, "GetCapability": 0x17A, "PolicyPCR": 0x17F, "Clear": 0x126,
      "NV_Extend": 0x136, "DictionaryAttackParameters": 0x13A, "CreatePrimary": 0x131,
      "NV_Increment": 0x134, "EvictControl": 0x120, "ReadPublic": 0x173, "PolicySecret": 0x151, "PCR_Extend": 0x182,
      "Shutdown": 0x145}
# Where the loader keeps the RSA endorsement key unless something else is there.
RSA_EK = 0x81010001
# TPM_PT_PERMANENT and TPM_PT_LOCKOUT_COUNTER, as the loader reads them.
PT_PERMANENT, PT_LOCKOUT_COUNTER = 0x200, 0x20E
# TPM_RC_AUTH_FAIL on session 1: a wrong authValue on a DA-protected entity.
RC_AUTH_FAIL = 0x98E
# TPM_RC_RETRY: the command did not run; resend it. libtpms 0.9 (swtpm 0.7.3 of the packages,
# USE_DA_USED) answers the first DA-checked authorization after Startup this way once.
RC_RETRY, RETRIES = 0x922, 3
# TPMA_NV (Part 2, 13.4) and the frozen templates of crates/update-core/src/trial_tpm.rs.
OWNERWRITE, AUTHWRITE, POLICYWRITE, WRITEALL = 1 << 1, 1 << 2, 1 << 3, 1 << 12
AUTHREAD, POLICYREAD, NO_DA, WRITTEN, PLATFORMCREATE = 1 << 18, 1 << 19, 1 << 25, 1 << 29, 1 << 30
ATTR_HAUTH = OWNERWRITE | POLICYREAD | WRITEALL | NO_DA
ATTR_LREC = POLICYWRITE | WRITEALL | AUTHREAD | NO_DA
POLICY_READ = bytes.fromhex("339de5436134b5c65b80a51f1efae32ed9d89f664bf5e132551e35c7ad82ae82")
POLICY_WRITE = bytes.fromhex("088d4acf1b7ad7d6a53a44d97668736524219be4e7148b45be4dcc3d00462816")
PCR13 = struct.pack(">IHB3s", 1, 0x000B, 3, b"\x00\x20\x00")
# The update indices of trial_tpm.rs: GEN is a counter, CONFIRM is written only by a trial kernel (PCR 13 = OPEN).
TPM_NT_COUNTER = 1 << 4
ATTR_GEN = TPM_NT_COUNTER | POLICYWRITE | AUTHREAD | NO_DA
POLICY_CONFIRM = bytes.fromhex("3388962f1cf962f3b6397ea05edaa3161e98bf935ae15f1248f19ef2efb33129")
POLICY_INCREMENT = bytes.fromhex("e4f2860805e292f3712a85c063722fb7ad6f475889cef9c59667aba424db1bd1")
# Cold-freshness anchor domain 0: anchor_domain(0) of trial_tpm.rs (TPM_NT_EXTEND, empty authValue, no policy).
ANCHOR0, TPM_NT_EXTEND = 0x0100B310, 4 << 4
ATTR_ANCHOR = TPM_NT_EXTEND | AUTHWRITE | AUTHREAD | NO_DA
# Golden vectors of COLD-FRESHNESS-ANCHOR.md (ENROLL 11^32, nonce 22^32, domain 0). The genesis chain assumes the
# first NV_Extend hashes 32 zero bytes with the event (U21); the anchor-seeded seed checks that on the TPM.
_INSTANCE = hashlib.sha256(b"BARYON-ANCHOR-INSTANCE-V1" + b"\x11" * 32 + b"\x00" + b"\x22" * 32).digest()
GENESIS_EVENT = hashlib.sha256(b"BARYON-ANCHOR-GENESIS-V1" + b"\x00" + _INSTANCE).digest()
GENESIS_CHAIN = hashlib.sha256(bytes(32) + GENESIS_EVENT).digest()
# The fixed TEST store digest sent by the opt-in ring-3 0xB1 probe. The domain
# byte is part of E(D), not a caller-selected TPM index or raw digest write.
ANCHOR_STORE = bytes([0x33]) * 32
ANCHOR_EVENT = hashlib.sha256(b"BARYON-ANCHOR-EXT-V1" + b"\x00" + ANCHOR_STORE).digest()
ANCHOR_NEXT = hashlib.sha256(GENESIS_CHAIN + ANCHOR_EVENT).digest()


def b2(data):
    return struct.pack(">H", len(data)) + data


def nv_public(index, attributes, policy=b"", size=64):
    """TPMS_NV_PUBLIC as NV_DefineSpace takes it and an index Name hashes it."""
    return struct.pack(">IHI", index, 0x000B, attributes) + b2(policy) + struct.pack(">H", size)


def nv_name(*public):
    """nameAlg || SHA-256(TPMS_NV_PUBLIC); it covers the current attributes, WRITTEN included."""
    return struct.pack(">H", 0x000B) + hashlib.sha256(nv_public(*public)).digest()


def password(secret=b""):
    area = struct.pack(">I", RS_PW) + b2(b"") + b"\x00" + b2(secret)
    return struct.pack(">I", len(area)) + area


# One reply of the emulator, normally far below a second. A stalled hosted runner once passed the earlier 5 or 10 s.
REPLY_SECONDS = 30


class Tpm:
    def __init__(self, path):
        self.sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.sock.settimeout(REPLY_SECONDS)
        try:
            self.sock.connect(str(path))
        except OSError:
            self.sock.close()
            raise

    def read(self, size):
        data = b""
        while len(data) < size:
            chunk = self.sock.recv(size - len(data))
            if not chunk:
                raise RuntimeError("swtpm closed the command socket")
            data += chunk
        return data

    def cmd(self, cc, handles=b"", auth=None, params=b""):
        """Response code and response bytes of one command."""
        body = handles + (auth or b"") + params
        for _ in range(RETRIES):
            self.sock.sendall(struct.pack(">HII", 0x8002 if auth else 0x8001, 10 + len(body), CC[cc]) + body)
            try:
                head = self.read(10)
            except TimeoutError:
                raise TimeoutError(f"swtpm gave no reply to {cc} in {REPLY_SECONDS} s") from None
            size, rc = struct.unpack(">I", head[2:6])[0], struct.unpack(">I", head[6:10])[0]
            if not 10 <= size <= 4096:
                raise RuntimeError("Invalid swtpm response size")
            response = head + self.read(size - 10)
            if rc != RC_RETRY:
                break
        return rc, response

    def ok(self, cc, *args, **kwargs):
        rc, response = self.cmd(cc, *args, **kwargs)
        if rc:
            raise RuntimeError(f"Seed command {cc} failed with TPM_RC 0x{rc:03X}")
        return response

    def define(self, hierarchy, index, attributes, policy=b"", size=64, auth=b""):
        self.ok("NV_DefineSpace", struct.pack(">I", hierarchy), password(),
                b2(auth) + b2(nv_public(index, attributes, policy, size)))

    def public(self, index):
        """(attributes, Name) of a defined index, or the TPM_RC of NV_ReadPublic."""
        rc, r = self.cmd("NV_ReadPublic", struct.pack(">I", index))
        if rc:
            return rc
        size = struct.unpack(">H", r[10:12])[0]
        attributes = struct.unpack(">I", r[18:22])[0]  # size, nvIndex, nameAlg, attributes
        name = r[12 + size:]
        return attributes, name[2:2 + struct.unpack(">H", name[:2])[0]]

    def property(self, pt):
        """One TPM_CAP_TPM_PROPERTIES value."""
        r = self.ok("GetCapability", params=struct.pack(">III", 6, pt, 1))
        if struct.unpack(">I", r[-8:-4])[0] != pt:
            raise RuntimeError(f"GetCapability did not return property 0x{pt:X}")
        return struct.unpack(">I", r[-4:])[0]

    def lrec(self):
        return self.value(LREC)

    def anchor(self):
        """The 32-byte chain value of ANCHOR0, read with its own empty authValue (AUTHREAD)."""
        r = self.ok("NV_Read", struct.pack(">II", ANCHOR0, ANCHOR0), password(), struct.pack(">HH", 32, 0))
        return r[16:48]

    def loader_nv(self, cc, index, params=b""):
        """A loader-only policy command on an index: PolicyPCR(13 = 0) + PolicyCommandCode(cc)."""
        r = self.ok("StartAuthSession", struct.pack(">II", RH_NULL, RH_NULL), None,
                    b2(os.urandom(16)) + b2(b"") + b"\x01" + struct.pack(">HH", 0x0010, 0x000B))
        session = struct.pack(">I", struct.unpack(">I", r[10:14])[0])
        self.ok("PolicyPCR", session, None, b2(b"") + PCR13)
        self.ok("PolicyCommandCode", session, None, struct.pack(">I", CC[cc]))
        auth = session + b2(b"") + b"\x00" + b2(b"")
        self.ok(cc, struct.pack(">II", index, index), struct.pack(">I", len(auth)) + auth, params)

    def write_record(self, index, data):
        self.loader_nv("NV_Write", index, b2(data) + struct.pack(">H", 0))

    def value(self, index, size=64):
        """The bytes of a written AUTHREAD index with an empty authValue."""
        r = self.ok("NV_Read", struct.pack(">II", index, index), password(), struct.pack(">HH", size, 0))
        return r[16:16 + size]

    def endorsement(self, template):
        """The public area of the endorsement key of this template, or the TPM_RC."""
        rc, r = self.cmd("CreatePrimary", struct.pack(">I", RH_ENDORSEMENT), password(),
                         b2(bytes(4)) + b2(template) + b2(b"") + struct.pack(">I", 0))
        return rc or r[20:20 + int.from_bytes(r[18:20])]

    def sha256_ek_name(self, curve):
        """Name of the endorsement key with SHA-256: RSA-2048 (template L-1 of the same profile), or
        P-384 with `curve` (L-2 with that curve). A TPM_RC when the TPM refuses the template."""
        def sha(*parts):
            return hashlib.sha256(b"".join(parts)).digest()
        policy = sha(sha(bytes(32), struct.pack(">II", CC["PolicySecret"], RH_ENDORSEMENT)))
        kind = (struct.pack(">3H", 0x0010, 0x0004, 0x0010) + b2(b"") * 2 if curve
                else struct.pack(">HHI", 0x0010, 2048, 0) + b2(bytes(256)))
        area = self.endorsement(struct.pack(">HHI", 0x0023 if curve else 0x0001, 0x000B, 0x000300B2)
                                + b2(policy) + struct.pack(">3H", 0x0006, 128, 0x0043) + kind)
        return area if isinstance(area, int) else struct.pack(">H", 0x000B) + sha(area) + bytes([curve]) + bytes(15)

    def rsa_ek_name(self):
        return self.sha256_ek_name(False)

    def ek_name(self):
        """Name of the ECC P-384 endorsement key (TCG EK Credential Profile 2.5, template H-3),
        computed here from the public area and the policy rules of B.6, apart from the Rust code.
        Of a TPM that refuses it, the one with SHA-256, and else the RSA one."""
        def sha(*parts):
            return hashlib.sha384(b"".join(parts)).digest()
        zero = bytes(48)
        # PolicySecret(endorsement) with an empty policyRef, or the policy that index 0x01C07F02 holds.
        policy_a = sha(sha(zero, struct.pack(">II", CC["PolicySecret"], RH_ENDORSEMENT)))
        index = struct.pack(">IHI", 0x01C07F02, 0x000C, 0x220F1008) + b2(policy_a) + struct.pack(">H", 50)
        policy_c = sha(zero, struct.pack(">IH", 0x192, 0x000C), sha(index))
        policy = sha(zero, struct.pack(">I", 0x171), policy_a, policy_c)
        template = (struct.pack(">HHI", 0x0023, 0x000C, 0x000300F2) + b2(policy)
                    + struct.pack(">6H", 0x0006, 256, 0x0043, 0x0010, 0x0004, 0x0010) + b2(b"") * 2)
        area = self.endorsement(template)
        # A TPM_RC for parameter 2, which is the template.
        if isinstance(area, int) and area & 0xFC0 == 0x2C0:
            name = self.sha256_ek_name(True)
            return self.rsa_ek_name() if isinstance(name, int) and name & 0xFC0 == 0x2C0 else name
        return struct.pack(">H", 0x000C) + sha(area)


def squat(tpm):
    """C21: a PLATFORMCREATE HAUTH (empty platformAuth before firmware) that owner undefine cannot remove."""
    tpm.define(RH_PLATFORM, HAUTH, PLATFORMCREATE | AUTHWRITE | AUTHREAD | NO_DA)


def foreign_owner(tpm):
    """ownerAuth set by someone else before the first provisioning; no HAUTH or LREC."""
    tpm.ok("HierarchyChangeAuth", struct.pack(">I", RH_OWNER), password(), b2(os.urandom(32)))


def foreign_endorsement(tpm):
    """An endorsement password of someone else: no endorsement key without it."""
    tpm.ok("HierarchyChangeAuth", struct.pack(">I", RH_ENDORSEMENT), password(), b2(os.urandom(32)))


def owner_squat_empty(tpm):
    """Probe S1 squat: an owner AUTHREAD | AUTHWRITE HAUTH under the empty ownerAuth."""
    tpm.define(RH_OWNER, HAUTH, AUTHWRITE | AUTHREAD | NO_DA)


def owner_squat(tpm):
    """The probe S1 squat, then a foreign ownerAuth that keeps it."""
    owner_squat_empty(tpm)
    foreign_owner(tpm)


def da_counted(tpm):
    """One DA-counted failure: a wrong (empty) authValue on a DA-protected scratch index, then
    the index is removed again, so only TPM_PT_LOCKOUT_COUNTER differs from a fresh state."""
    before = tpm.property(PT_LOCKOUT_COUNTER)
    tpm.define(RH_OWNER, SCRATCH, AUTHWRITE | AUTHREAD, size=8, auth=os.urandom(16))
    rc, _ = tpm.cmd("NV_Read", struct.pack(">II", SCRATCH, SCRATCH), password(), struct.pack(">HH", 8, 0))
    if rc != RC_AUTH_FAIL or tpm.property(PT_LOCKOUT_COUNTER) != before + 1:
        raise RuntimeError(f"The scratch failure was not DA-counted (TPM_RC 0x{rc:03X})")
    tpm.ok("NV_UndefineSpace", struct.pack(">II", RH_OWNER, SCRATCH), password())


def unbound(tpm):
    """After a real provisioning boot: one flipped binding byte of a well-formed LREC."""
    record = bytearray(tpm.lrec())
    record[48] ^= 0x01
    tpm.write_record(LREC, bytes(record))


# Power cuts after each step of the loader's provisioning sequence, in order.
def hauth_defined(tpm):
    """Power cut after defining HAUTH: an unwritten HAUTH, no LREC, no hierarchy auth."""
    tpm.define(RH_OWNER, HAUTH, ATTR_HAUTH, POLICY_READ)


def hauth_written(tpm, secret=None):
    """Power cut after writing HAUTH: a written HAUTH, no LREC, no hierarchy auth."""
    hauth_defined(tpm)
    tpm.ok("NV_Write", struct.pack(">II", RH_OWNER, HAUTH), password(),
           b2(secret or os.urandom(64)) + struct.pack(">H", 0))


def cut(tpm, secret=None):
    """Power cut after defining LREC: written HAUTH leftover, unwritten LREC, no hierarchy auth."""
    hauth_written(tpm, secret)
    tpm.define(RH_OWNER, LREC, ATTR_LREC, POLICY_WRITE)


def lrec_written(tpm, secret=None):
    """Power cut after writing LREC: HAUTH and a BOUND LREC, ownerAuth still empty."""
    secret = secret or os.urandom(64)
    cut(tpm, secret)
    tpm.write_record(LREC, LREC_MAGIC + bytes(40) + hashlib.sha256(secret).digest()[:LREC_BINDING_LEN])


def foreign_planted(tpm):
    """A foreign owner plants HAUTH and a matching BOUND LREC under an ownerAuth that is not
    HAUTH[:32]: the loader must halt OWNER_MISMATCH before BOUND and any lockoutAuth change."""
    lrec_written(tpm)
    foreign_owner(tpm)


def lockout_cut(tpm):
    """Power cut between the ownerAuth and lockoutAuth changes of a provisioning boot: HAUTH and
    a BOUND LREC written, ownerAuth = HAUTH[:32], lockoutAuth still empty."""
    secret = os.urandom(64)
    lrec_written(tpm, secret)
    tpm.ok("HierarchyChangeAuth", struct.pack(">I", RH_OWNER), password(), b2(secret[:32]))


def set_test_policy(tpm, policy):
    """Only for a fresh fixture before lockout authority is provisioned."""
    tpm.ok("DictionaryAttackParameters", struct.pack(">I", RH_LOCKOUT), password(),
           struct.pack(">III", *policy))
    if tuple(tpm.property(pt) for pt in (0x20F, 0x210, 0x211)) != policy:
        raise RuntimeError("DA policy readback differs before lockoutAuth change")


def few_attempts(tpm):
    """A TPM that locks out after two failures and takes one attempt again after two hours."""
    set_test_policy(tpm, (2, 7200, 86400))


# maxTries, recoveryTime, lockoutRecovery. Off: nothing counts. Wide: one too many. None: always locked.
LIMITS = {"limits-off": (32, 0, 86400), "limits-wide": (33, 600, 86400), "limits-short": (32, 599, 86400),
          "limits-none": (0, 600, 86400)}


def locked_out(tpm):
    """Good limits, and the one attempt that they allow is used."""
    set_test_policy(tpm, (1, 1_000_000, 1_000_000))
    da_counted(tpm)
    if not tpm.property(PT_PERMANENT) & 1 << 9:
        raise RuntimeError("the TPM is not locked out")


def da_cut(tpm):
    """Power loss after policy readback and before the lockoutAuth change."""
    lockout_cut(tpm)
    set_test_policy(tpm, (32, 600, 86400))


def foreign_lockout(tpm):
    """Independent lockout authority with a verified nonmatching recovery interval."""
    lockout_cut(tpm)
    # Do not depend on the emulator's initial policy. Only the interval differs.
    set_test_policy(tpm, (32, 601, 86400))
    tpm.ok("HierarchyChangeAuth", struct.pack(">I", RH_LOCKOUT), password(), b2(os.urandom(32)))


def anchor_seeded(tpm):
    """ANCHOR0 defined as anchor_domain(0) and extended once with the golden genesis event; checked on the TPM
    against the golden genesis chain and the WRITTEN Name without printing either."""
    tpm.define(RH_OWNER, ANCHOR0, ATTR_ANCHOR, size=32)
    tpm.ok("NV_Extend", struct.pack(">II", ANCHOR0, ANCHOR0), password(), b2(GENESIS_EVENT))
    written = ATTR_ANCHOR | WRITTEN
    if tpm.anchor() != GENESIS_CHAIN or tpm.public(ANCHOR0) != (written, nv_name(ANCHOR0, written, b"", 32)):
        raise RuntimeError("The anchor seed does not hold the golden genesis chain")


def anchor_moved(tpm):
    """A previously advanced domain-0 chain for the stale-expected refusal."""
    anchor_seeded(tpm)
    tpm.ok("NV_Extend", struct.pack(">II", ANCHOR0, ANCHOR0), password(), b2(ANCHOR_EVENT))
    if tpm.anchor() != ANCHOR_NEXT:
        raise RuntimeError("The moved anchor seed did not match the TEST chain")


def fresh(tpm):
    """No change: a never-provisioned TPM, recorded for the state check."""


def confirm(tpm, digest):
    """What a healthy trial kernel writes: CONFIRM for the pending TRIAL record, with PCR 13 at OPEN."""
    trial = tpm.value(TRIAL)
    if trial[8] != 1:
        raise ValueError("no trial is pending")
    tpm.ok("PCR_Extend", struct.pack(">I", 13), password(),
           struct.pack(">IH", 1, 0x000B) + hashlib.sha256(b"BARYON-TRIAL-OPEN-V1").digest())
    tpm.write_record(CONFIRM, b"NOSCNF01" + bytes((1, trial[9])) + trial[12:14] + struct.pack("<I", 0x50415353)
                     + trial[16:32] + digest)


def clear(tpm):
    """TPM2_Clear through the platform hierarchy (empty platformAuth before firmware): ownerAuth,
    lockoutAuth and the owner indices go; TPM2_Clear leaves the endorsement seed (not read here)."""
    tpm.ok("Clear", struct.pack(">I", RH_PLATFORM), password())


def update_provisioned(tpm):
    """The update indices as REL-05 section 10.3 provisions them: floor 1, no trial, generation 1."""
    tpm.define(RH_OWNER, TRIAL, ATTR_LREC, POLICY_WRITE)
    tpm.define(RH_OWNER, CONFIRM, ATTR_LREC, POLICY_CONFIRM)
    tpm.define(RH_OWNER, FLOOR, ATTR_LREC, POLICY_WRITE)
    tpm.define(RH_OWNER, GEN, ATTR_GEN, POLICY_INCREMENT, size=8)
    tpm.write_record(TRIAL, b"BOSTRL01" + bytes(56))
    tpm.write_record(FLOOR, b"BOSFLR01" + struct.pack("<QQQ", 0, 1, 0) + bytes(32))
    tpm.loader_nv("NV_Increment", GEN)


PROBE = 0x0100B328  # The first of the five numbers of an installation medium.


def probe_taken(tpm):
    """An index of somebody else at a number that an installation medium uses for a moment."""
    tpm.define(RH_OWNER, PROBE + 2, AUTHWRITE | AUTHREAD | NO_DA)


def trial_taken(tpm):
    """An index of somebody else at the number of TRIAL."""
    tpm.define(RH_OWNER, TRIAL, AUTHWRITE | AUTHREAD | NO_DA)


def nv_full(tpm):
    """Room for two more indices like TRIAL, and not for a third."""
    index = 0x01C10000
    for size in (1024, 64):
        while True:
            try:
                tpm.define(RH_OWNER, index, ATTR_LREC, POLICY_WRITE, size)
            except RuntimeError as error:
                if "0x14B" not in str(error):  # TPM_RC_NV_SPACE
                    raise
                break
            index += 1
    for used in (index - 1, index - 2):
        tpm.ok("NV_UndefineSpace", struct.pack(">II", RH_OWNER, used), password())


def nv_four(tpm):
    """Room for the four indices of a registration, and not for the counter of a first account."""
    index = 0x01C10000
    four = [(ATTR_LREC, 64)] * 3 + [(ATTR_GEN, 8)]
    for attributes, size in four:
        tpm.define(RH_OWNER, index, attributes, POLICY_WRITE, size)
        index += 1
    for attributes, size in ((ATTR_LREC, 1024), (ATTR_LREC, 64), (ATTR_GEN, 8)):
        while True:
            try:
                tpm.define(RH_OWNER, index, attributes, POLICY_WRITE, size)
            except RuntimeError as error:
                if "0x14B" not in str(error):  # TPM_RC_NV_SPACE
                    raise
                break
            index += 1
    for used in range(0x01C10000, 0x01C10000 + len(four)):
        tpm.ok("NV_UndefineSpace", struct.pack(">II", RH_OWNER, used), password())


def update_cleared(tpm):
    """A provisioned TPM after TPM2_Clear: the same endorsement key, no update indices."""
    update_provisioned(tpm)
    clear(tpm)


SEEDS = {**{name: lambda tpm, policy=policy: set_test_policy(tpm, policy) for name, policy in LIMITS.items()},
         **{"provisioned-" + name: lambda tpm, policy=policy: (update_provisioned(tpm), set_test_policy(tpm, policy))
            for name, policy in LIMITS.items()},
         "locked-out": locked_out, "provisioned-locked-out": lambda tpm: (update_provisioned(tpm), locked_out(tpm)),
         "update-provisioned": update_provisioned, "update-cleared": update_cleared,
         "probe-taken": probe_taken, "trial-taken": trial_taken, "nv-full": nv_full, "nv-four": nv_four,
         "squat": squat, "foreign-owner": foreign_owner, "foreign-endorsement": foreign_endorsement, "owner-squat": owner_squat,
         "owner-squat-empty": owner_squat_empty, "da-counted": da_counted,
         "unbound": unbound, "hauth-defined": hauth_defined, "hauth-written": hauth_written,
         "cut": cut, "lrec-written": lrec_written, "lockout-cut": lockout_cut, "few-attempts": few_attempts, "da-cut": da_cut,
         "foreign-planted": foreign_planted, "foreign-lockout": foreign_lockout,
         "fresh": fresh, "clear": clear,
         # The anchor TEST cases: genesis, absent index, or one prior advance.
         "anchor-seeded": anchor_seeded, "anchor-unseeded": fresh,
         "anchor-moved": anchor_moved}


def observe(tpm):
    """Public facts only: PERMANENT, the DA lockout counter, the HAUTH, LREC, ANCHOR0 and update index
    public areas, digests of the LREC and ANCHOR records, and the public update records and counters in full."""
    facts = {"permanent": tpm.property(PT_PERMANENT),
             "lockout_counter": tpm.property(PT_LOCKOUT_COUNTER)}
    for label, index in (("hauth", HAUTH), ("lrec", LREC), ("anchor", ANCHOR0)):
        public = tpm.public(index)
        facts[label] = ({"rc": public} if isinstance(public, int)
                        else {"attributes": public[0], "name": public[1].hex()})
    if facts["lrec"].get("attributes", 0) & WRITTEN:
        facts["lrec"]["sha256"] = hashlib.sha256(tpm.lrec()).hexdigest()
    if facts["anchor"].get("attributes", 0) & WRITTEN:
        facts["anchor"]["sha256"] = hashlib.sha256(tpm.anchor()).hexdigest()
    for label, index in (("trial", TRIAL), ("confirm", CONFIRM), ("floor", FLOOR), ("gen", GEN)):
        public = tpm.public(index)
        if not isinstance(public, int):
            facts[label] = {"attributes": public[0], "name": public[1].hex()}
            if public[0] & WRITTEN:
                facts[label]["value"] = tpm.value(index, 8 if index == GEN else 64).hex()
    return facts


START_SECONDS = 5


def shutdown(control: Path):
    """Stop a swtpm through its control channel; CMD_SHUTDOWN stores the NV state."""
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as stop:
        stop.settimeout(REPLY_SECONDS)
        try:
            stop.connect(str(control))
            stop.sendall(struct.pack(">I", 3))
            stop.recv(4)
        except TimeoutError:
            raise TimeoutError(f"swtpm did not accept its shutdown in {REPLY_SECONDS} s") from None


@contextmanager
def server(binary, env, directory: Path):
    """A swtpm with a command socket on `directory/state`, fully stopped on exit."""
    command, control = directory / "seed.sock", directory / "seed-ctrl.sock"
    # Fail before starting swtpm: a connect that fails later would leave it running.
    if len(os.fsencode(control)) > 107:
        raise ValueError("Use a shorter state directory for the bounded Unix socket name")
    for path in (command, control):
        path.unlink(missing_ok=True)
    process = subprocess.Popen(
        [str(binary), "socket", "--tpm2", "--tpmstate", "dir=state",
         "--server", "type=unixio,path=seed.sock", "--ctrl", "type=unixio,path=seed-ctrl.sock,mode=0600",
         "--flags", "not-need-init,startup-clear"],
        cwd=directory, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.STDOUT)
    stopped = False
    try:
        deadline = time.monotonic() + START_SECONDS
        while True:
            # The socket file appears at bind(); swtpm accepts a connection only after listen().
            try:
                tpm = Tpm(command)
                break
            except OSError:
                if process.poll() is not None or time.monotonic() >= deadline:
                    raise RuntimeError("Seed swtpm did not start")
                time.sleep(0.01)
        try:
            yield tpm
        except BaseException:
            tpm.sock.close()
            try:
                shutdown(control)
                stopped = True
            except OSError:
                pass  # the caller's error is the one to report; the emulator is stopped below
            raise
        # The stop of this tool is no power cut of the guest. Only a newer swtpm sends it itself.
        tpm.ok("Shutdown", params=bytes(2))
        tpm.sock.close()
        shutdown(control)
        stopped = True
    finally:
        if stopped:
            try:
                # Measured on hosted runners: an accepted shutdown ends the emulator within 0.1 s.
                status = process.wait(timeout=REPLY_SECONDS)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait(timeout=5)
                raise RuntimeError("Seed swtpm did not stop")
            if status != 0:
                raise RuntimeError(f"Seed swtpm exited with {status}")
        else:
            # An error is on its way out and no shutdown was accepted, so no exit follows by itself.
            process.kill()
            process.wait(timeout=5)


def seed(binary, env, directory, name):
    """Apply one seed and return the state it produced, read back on the same server."""
    with server(binary, env, directory) as tpm:
        SEEDS[name](tpm)
        return observe(tpm)


def confirm_trial(binary, env, directory, digest):
    with server(binary, env, directory) as tpm:
        confirm(tpm, digest)


def ek_name(binary, env, directory):
    with server(binary, env, directory) as tpm:
        return tpm.ek_name()


def rsa_ek(binary, env, directory, remove=False):
    """The Name of the RSA endorsement key and whether the TPM keeps it; `remove` takes it away, as another
    system can."""
    with server(binary, env, directory) as tpm:
        name = tpm.rsa_ek_name()
        rc, answer = tpm.cmd("ReadPublic", struct.pack(">I", RSA_EK))
        kept = not rc and b2(name[:34]) in answer
        if remove:
            tpm.ok("EvictControl", struct.pack(">II", RH_OWNER, RSA_EK), password(), struct.pack(">I", RSA_EK))
        return name, kept


def sha256_curve(binary, env, directory):
    """The Name of the P-384 endorsement key with SHA-256, as of a TPM without SHA-384."""
    with server(binary, env, directory) as tpm:
        return tpm.sha256_ek_name(True)


def older(binary, env, directory):
    """The Name of the RSA endorsement key, for a registration of a TPM without P-384. Somebody else's object
    is in the usual place of that key, so that the computer has to use the other one."""
    with server(binary, env, directory) as tpm:
        # A sealed text, not a key.
        template = struct.pack(">HHI", 0x0008, 0x000B, 0x00000052) + b2(b"") + struct.pack(">H", 0x0010) + b2(b"")
        made = tpm.ok("CreatePrimary", struct.pack(">I", RH_OWNER), password(),
                      b2(b2(b"") + b2(b"foreign")) + b2(template) + b2(b"") + struct.pack(">I", 0))
        tpm.ok("EvictControl", struct.pack(">I", RH_OWNER) + made[10:14], password(), struct.pack(">I", RSA_EK))
        return tpm.rsa_ek_name()


def snapshot(binary, env, directory):
    with server(binary, env, directory) as tpm:
        return observe(tpm)
