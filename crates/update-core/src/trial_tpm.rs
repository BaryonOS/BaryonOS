//! REL-05 TPM constants (B03-REL05 step S2, ADR-B03-REL05-TPM-20261125).
//!
//! Frozen values from `docs/implementation/B03-REL05-TRIAL-BOOT-TPM.md`
//! section 6.1 and `docs/implementation/COLD-FRESHNESS-ANCHOR.md`: the phase
//! PCR, its extend events, the NV handles, the NV attributes and the
//! `authPolicy` digests. Loader and kernel compare against these literals and
//! compute no hash at run time. `tests/trial_tpm_constants.rs` is the host tool:
//! it recomputes every digest with `sha2` and fails on any drift. Native
//! acceptance by swtpm is step S5.

/// Phase PCR (non-resettable; 16 and 23 are resettable from locality 0).
pub const PCR_PHASE: u32 = 13;

/// Event data the loader passes to `HashLogExtendEvent` (U2: the firmware
/// hashes it, so the PCR receives `SHA-256(event)`).
pub const EVENT_OPEN: &[u8] = b"BARYON-TRIAL-OPEN-V1";
pub const EVENT_CLOSED: &[u8] = b"BARYON-TRIAL-CLOSED-V1";
pub const EVENT_SEAL: &[u8] = b"BARYON-TRIAL-SEAL-V1";
/// Every start of a recovery image. An approval that names `CLOSED` or `OPEN` does
/// not open there.
pub const EVENT_RECOVERY: &[u8] = b"BARYON-RECOVERY-V1";
/// The start of the installer from its medium, for the same reason.
pub const EVENT_INSTALL: &[u8] = b"BARYON-INSTALL-V1";

/// `SHA-256(EVENT_*)`, the digest extended into `PCR_PHASE`.
pub const DIGEST_OPEN: [u8; 32] =
    h("9171e0beb82964796fce198ea6be3082542e47ac93413b260ca738025b10587e");
pub const DIGEST_CLOSED: [u8; 32] =
    h("045f890d159cf579eac941ebf1a97ed642a3c1a1867effeaa417079b1a5221b2");
pub const DIGEST_SEAL: [u8; 32] =
    h("cc801f70ad6aa65b1f619d2fe3f5dc94734e2436fca944e9cb97d2adf51776b3");

/// `PCR_PHASE` at loader start (all zero).
pub const PCR_ZERO: [u8; 32] = [0; 32];
/// The TPM in which PCR 13 must hold an exact value after the extend of a recovery
/// start. `None` without a TPM, or when something extended PCR 13 before. A read
/// that failed says neither, so it stays an error.
pub fn untouched<T, E>(before: Result<Option<(T, [u8; 32])>, E>) -> Result<Option<T>, E> {
    Ok(before?.and_then(|(tpm, pcr13)| (pcr13 == PCR_ZERO).then_some(tpm)))
}
/// `P_OPEN = SHA-256(0³² ‖ DIGEST_OPEN)`: the only value under which `CONFIRM`
/// is writable.
pub const P_OPEN: [u8; 32] = h("501c196abc9e732ec3471edd882639bf7368b168fd5580b67547f4dc1a3696c0");
/// `SHA-256(0³² ‖ DIGEST_CLOSED)`: phase value after a non-trial handover.
pub const P_CLOSED: [u8; 32] =
    h("6c3bbe55b4efb9b75ad347f6c2e1d14a23235dfda8027599614e8ef0faae57a2");
/// `SHA-256(0³² ‖ SHA-256(EVENT_RECOVERY))`.
pub const P_RECOVERY: [u8; 32] =
    h("cbaae22fe0882317abaf4617c37bc316267449f90600372b3e2ccfa5ed6adc49");
/// `SHA-256(0³² ‖ SHA-256(EVENT_INSTALL))`.
pub const P_INSTALL: [u8; 32] =
    h("f8ad36f6c32c8a0884a6099b5b3ee2be52e38bea7649e7583ee012cbee33f2de");
/// `P_SEALED = SHA-256(P_OPEN ‖ DIGEST_SEAL)`: phase value after the kernel's
/// `SEAL` in a trial start. Reachable only from `P_OPEN`, and no longer able to
/// write `CONFIRM`.
pub const P_SEALED: [u8; 32] =
    h("4d9ac84b079bcb329de2ef449e6d5f439f0e2a80052277da164417d25a5fb50b");

// TPM 2.0 Part 2 constants used below.
pub const TPM_ALG_SHA256: u16 = 0x000B;
pub const TPM_CC_NV_INCREMENT: u32 = 0x0000_0134;
pub const TPM_CC_NV_WRITE: u32 = 0x0000_0137;
pub const TPM_CC_NV_READ: u32 = 0x0000_014E;
pub const TPM_CC_POLICY_COMMAND_CODE: u32 = 0x0000_016C;
pub const TPM_CC_POLICY_PCR: u32 = 0x0000_017F;
/// `TPML_PCR_SELECTION` {count 1, SHA-256, sizeofSelect 3, PCR 13}.
pub const PCR_SELECTION_PHASE: [u8; 10] = [0, 0, 0, 1, 0x00, 0x0B, 3, 0x00, 0x20, 0x00];

// TPMA_NV bits (Part 2, 13.4).
pub const TPMA_NV_OWNERWRITE: u32 = 1 << 1;
pub const TPMA_NV_AUTHWRITE: u32 = 1 << 2;
pub const TPMA_NV_POLICYWRITE: u32 = 1 << 3;
pub const TPM_NT_COUNTER: u32 = 1 << 4;
/// `TPM_NT_EXTEND` (type field bits 7:4 = 4).
pub const TPM_NT_EXTEND: u32 = 4 << 4;
pub const TPMA_NV_WRITEALL: u32 = 1 << 12;
pub const TPMA_NV_AUTHREAD: u32 = 1 << 18;
pub const TPMA_NV_POLICYREAD: u32 = 1 << 19;
pub const TPMA_NV_NO_DA: u32 = 1 << 25;
/// Set by the TPM after the first write; masked out before comparison.
pub const TPMA_NV_WRITTEN: u32 = 1 << 29;

/// Ordinary, policy-written update records (`TRIAL`, `CONFIRM`, `FLOOR`).
pub const ATTR_UPDATE_ORDINARY: u32 =
    TPMA_NV_POLICYWRITE | TPMA_NV_WRITEALL | TPMA_NV_AUTHREAD | TPMA_NV_NO_DA;
/// Policy-incremented counter `GEN`.
pub const ATTR_UPDATE_COUNTER: u32 =
    TPM_NT_COUNTER | TPMA_NV_POLICYWRITE | TPMA_NV_AUTHREAD | TPMA_NV_NO_DA;
/// Cold-freshness anchor chain (M1 protected slot): one extend index per
/// domain, empty `authValue`, not phase-bound. Protection comes from the hash
/// chain, not from write authority (COLD-FRESHNESS-ANCHOR.md).
pub const ATTR_ANCHOR_CHAIN: u32 =
    TPM_NT_EXTEND | TPMA_NV_AUTHWRITE | TPMA_NV_AUTHREAD | TPMA_NV_NO_DA;

/// Hierarchy-auth store `HAUTH` (M1-HAUTH): written with owner authority,
/// read only through `POLICY_LOADER_READ`. Owner-index undefine needs the
/// ownerAuth it holds.
pub const ATTR_HAUTH: u32 =
    TPMA_NV_OWNERWRITE | TPMA_NV_POLICYREAD | TPMA_NV_WRITEALL | TPMA_NV_NO_DA;

/// `PolicyPCR(13 = 0³²) + PolicyCommandCode(NV_Write)`; shared by `TRIAL`,
/// `FLOOR` and `LREC` (all loader-only, so sharing grants no other writer).
pub const POLICY_LOADER_WRITE: [u8; 32] =
    h("088d4acf1b7ad7d6a53a44d97668736524219be4e7148b45be4dcc3d00462816");
/// `PolicyPCR(13 = P_OPEN) + PolicyCommandCode(NV_Write)` for `CONFIRM`.
pub const POLICY_CONFIRM_WRITE: [u8; 32] =
    h("3388962f1cf962f3b6397ea05edaa3161e98bf935ae15f1248f19ef2efb33129");
/// `PolicyPCR(13 = 0³²) + PolicyCommandCode(NV_Increment)` for `GEN`.
pub const POLICY_LOADER_INCREMENT: [u8; 32] =
    h("e4f2860805e292f3712a85c063722fb7ad6f475889cef9c59667aba424db1bd1");

/// `PolicyPCR(13 = 0³²) + PolicyCommandCode(NV_Read)` for `HAUTH`: readable
/// in the loader phase only (swtpm: docs/verification/b03-rel05-hauth-probe-20261125).
pub const POLICY_LOADER_READ: [u8; 32] =
    h("339de5436134b5c65b80a51f1efae32ed9d89f664bf5e132551e35c7ad82ae82");

/// Expected NV public area (`TPMS_NV_PUBLIC`, `nameAlg` SHA-256).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NvSpec {
    pub handle: u32,
    pub attributes: u32,
    /// Empty for the anchor indices (`AUTHWRITE` with empty `authValue`).
    pub auth_policy: Option<[u8; 32]>,
    pub size: u16,
}

/// Largest encoded `TPMS_NV_PUBLIC` here: 4 + 2 + 4 + 2 + 32 + 2.
pub const NV_PUBLIC_MAX: usize = 46;

impl NvSpec {
    /// Big-endian `TPMS_NV_PUBLIC` as passed to `NV_DefineSpace` (WRITTEN clear).
    pub fn encode_public(&self) -> ([u8; NV_PUBLIC_MAX], usize) {
        let mut out = [0u8; NV_PUBLIC_MAX];
        out[0..4].copy_from_slice(&self.handle.to_be_bytes());
        out[4..6].copy_from_slice(&TPM_ALG_SHA256.to_be_bytes());
        out[6..10].copy_from_slice(&self.attributes.to_be_bytes());
        let mut at = 10;
        match self.auth_policy {
            Some(p) => {
                out[at..at + 2].copy_from_slice(&32u16.to_be_bytes());
                out[at + 2..at + 34].copy_from_slice(&p);
                at += 34;
            }
            None => {
                out[at..at + 2].copy_from_slice(&0u16.to_be_bytes());
                at += 2;
            }
        }
        out[at..at + 2].copy_from_slice(&self.size.to_be_bytes());
        (out, at + 2)
    }

    /// Fail-closed public-area check after `NV_ReadPublic` (section 6.1):
    /// everything must match except the TPM-owned `WRITTEN` bit.
    pub fn matches(&self, name_alg: u16, attributes: u32, auth_policy: &[u8], size: u16) -> bool {
        let policy_ok = match &self.auth_policy {
            Some(p) => auth_policy == p.as_slice(),
            None => auth_policy.is_empty(),
        };
        name_alg == TPM_ALG_SHA256
            && attributes & !TPMA_NV_WRITTEN == self.attributes
            && policy_ok
            && size == self.size
    }
}

pub const NV_TRIAL: NvSpec = NvSpec {
    handle: 0x0100_B300,
    attributes: ATTR_UPDATE_ORDINARY,
    auth_policy: Some(POLICY_LOADER_WRITE),
    size: 64,
};
pub const NV_CONFIRM: NvSpec = NvSpec {
    handle: 0x0100_B301,
    attributes: ATTR_UPDATE_ORDINARY,
    auth_policy: Some(POLICY_CONFIRM_WRITE),
    size: 64,
};
pub const NV_FLOOR: NvSpec = NvSpec {
    handle: 0x0100_B302,
    attributes: ATTR_UPDATE_ORDINARY,
    auth_policy: Some(POLICY_LOADER_WRITE),
    size: 64,
};
pub const NV_GEN: NvSpec = NvSpec {
    handle: 0x0100_B303,
    attributes: ATTR_UPDATE_COUNTER,
    auth_policy: Some(POLICY_LOADER_INCREMENT),
    size: 8,
};

/// `ownerAuth ‖ lockoutAuth`, 32 bytes each, from approved entropy (TEST
/// profile only; ADR-B03-REL05-TPM-20261125 amendment M1-HAUTH).
pub const NV_HAUTH: NvSpec = NvSpec {
    handle: 0x0100_B304,
    attributes: ATTR_HAUTH,
    auth_policy: Some(POLICY_LOADER_READ),
    size: 64,
};

/// Loader record `LREC` (U26): binds `HAUTH` and holds the TPM copy of the
/// accepted pair (U13c). Same template as `TRIAL`/`FLOOR`; its contents are
/// not secret, so `AUTHREAD` with an empty `authValue` is kept.
pub const NV_LREC: NvSpec = NvSpec {
    handle: 0x0100_B305,
    attributes: ATTR_UPDATE_ORDINARY,
    auth_policy: Some(POLICY_LOADER_WRITE),
    size: 64,
};

/// Frozen NV Names (`nameAlg ‖ SHA-256(TPMS_NV_PUBLIC)`) that the loader
/// compares with `NV_ReadPublic`; `tests/trial_tpm_constants.rs` recomputes
/// them. `HAUTH` before its write, `HAUTH` and `LREC` after (WRITTEN set).
pub const NAME_HAUTH: [u8; 34] = name(h(
    "8bc449e1e502ccff31629cdf815c711e7ef01c335d2a45695e402373a21fd496",
));
pub const NAME_HAUTH_WRITTEN: [u8; 34] = name(h(
    "bd7dcf06efd2bc90ae362d1a85da21c406bc9b64944632c26e2f6f513f739ce2",
));
pub const NAME_LREC_WRITTEN: [u8; 34] = name(h(
    "282efe987c36f93dc5464cfc70b668f196f74e7bcf62ace9c1a3757ef81f7a60",
));

const fn name(digest: [u8; 32]) -> [u8; 34] {
    let mut out = [0u8; 34];
    let alg = TPM_ALG_SHA256.to_be_bytes();
    out[0] = alg[0];
    out[1] = alg[1];
    let mut i = 0;
    while i < 32 {
        out[2 + i] = digest[i];
        i += 1;
    }
    out
}

/// What an installation medium defines for a moment, at `0x0100B328` to `0x0100B32C`, to
/// learn if the TPM accepts `TRIAL`, `CONFIRM`, `FLOOR`, `GEN` and the epoch counter of a
/// first account, which has the attributes and the size of `GEN` and a policy as long.
/// After the epoch counters of the accounts; these numbers have no other use.
pub const PROBES: [NvSpec; 5] = {
    const fn at(n: u32, spec: NvSpec) -> NvSpec {
        NvSpec {
            handle: 0x0100_B328 + n,
            ..spec
        }
    }
    [
        at(0, NV_TRIAL),
        at(1, NV_CONFIRM),
        at(2, NV_FLOOR),
        at(3, NV_GEN),
        at(4, NV_GEN),
    ]
};

/// Anchor domains 0..=7 (domain 0 = `AnchorDomain::Network`, the only one the
/// kernel exposes in this step).
pub const ANCHOR_DOMAINS: u8 = 8;
pub const ANCHOR_BASE: u32 = 0x0100_B310;

/// Extend-chain spec of anchor domain `d` (handle `ANCHOR_BASE + d`), or `None`
/// outside 0..8. `0x0100B318`–`0x0100B31F` stay unused.
pub const fn anchor_domain(d: u8) -> Option<NvSpec> {
    if d >= ANCHOR_DOMAINS {
        return None;
    }
    Some(NvSpec {
        handle: ANCHOR_BASE + d as u32,
        attributes: ATTR_ANCHOR_CHAIN,
        auth_policy: None,
        size: 32,
    })
}

/// Compile-time hex decoder for the frozen digests.
const fn h(s: &str) -> [u8; 32] {
    const fn nib(c: u8) -> u8 {
        match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            _ => panic!("hex"),
        }
    }
    let b = s.as_bytes();
    assert!(b.len() == 64);
    let mut out = [0u8; 32];
    let mut i = 0;
    while i < 32 {
        out[i] = (nib(b[2 * i]) << 4) | nib(b[2 * i + 1]);
        i += 1;
    }
    out
}
