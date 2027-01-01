//! The TPM 2.0 policy digests of the O2 objects (ADR items 1, 2 and 4),
//! computed on the host. Each step is `PolicyUpdate` of the TPM 2.0 Library,
//! Part 3, over SHA-256. A wrong digest here fails closed in the TPM.
use super::records::NAME_BYTES;
use super::{pcr_digest, policy_ref, sha256, DIGEST_BYTES};

type Digest = [u8; DIGEST_BYTES];

const POLICY_NV: [u8; 4] = 0x149u32.to_be_bytes();
const POLICY_SECRET: [u8; 4] = 0x151u32.to_be_bytes();
const POLICY_AUTHORIZE: [u8; 4] = 0x16Au32.to_be_bytes();
const POLICY_AUTH_VALUE: [u8; 4] = 0x16Bu32.to_be_bytes();
const POLICY_COMMAND_CODE: [u8; 4] = 0x16Cu32.to_be_bytes();
const POLICY_PCR: [u8; 4] = 0x17Fu32.to_be_bytes();
/// `NV_Increment`; the measurement of a TPM has an ordinary index, and `NV_Write`.
const NV_INCREMENT: [u8; 4] = if cfg!(feature = "measure-index") {
    0x137u32
} else {
    0x134
}
.to_be_bytes();
const NV_TYPE: u8 = if cfg!(feature = "measure-index") {
    0
} else {
    0x10
};
/// `TPML_PCR_SELECTION`: one SHA-256 bank, PCR 7 and PCR 13.
const PCRS: [u8; 10] = [0, 0, 0, 1, 0x00, 0x0B, 3, 0x80, 0x20, 0];
/// Offset 0 and `TPM_EO_UNSIGNED_LE`.
const AT_MOST: [u8; 4] = [0, 0, 0, 9];
const EMPTY: Digest = [0; DIGEST_BYTES];

/// `approvedPolicy`: this trust state, while the epoch is at most `bound`.
pub fn approved(pcr7: &Digest, pcr13: &Digest, epoch: &[u8; NAME_BYTES], bound: u64) -> Digest {
    let state = sha256(&[&EMPTY, &POLICY_PCR, &PCRS, &pcr_digest(pcr7, pcr13)]);
    let operand = sha256(&[&bound.to_be_bytes(), &AT_MOST]);
    sha256(&[&state, &POLICY_NV, &operand, epoch])
}

/// `authPolicy` of the sealed object: any state that the PAK approved for this
/// blob generation, and the authValue.
pub fn sealed(pak: &[u8; NAME_BYTES], generation: u32) -> Digest {
    let key = sha256(&[&EMPTY, &POLICY_AUTHORIZE, pak]);
    let approval = sha256(&[&key, &policy_ref(generation)]);
    sha256(&[&approval, &POLICY_AUTH_VALUE])
}

/// `authPolicy` of the share of the security keys: any state that the PAK approved for this
/// share, and nothing else.
pub fn share(pak: &[u8; NAME_BYTES], id: &super::keys::ShareId) -> Digest {
    let key = sha256(&[&EMPTY, &POLICY_AUTHORIZE, pak]);
    sha256(&[&key, &super::keys::policy_ref(id)])
}

/// Write policy of the epoch index: the EAO's authValue, `NV_Increment` only.
pub fn epoch_write(eao: &[u8; NAME_BYTES]) -> Digest {
    let secret = sha256(&[&sha256(&[&EMPTY, &POLICY_SECRET, eao])]);
    sha256(&[&secret, &POLICY_COMMAND_CODE, &NV_INCREMENT])
}

/// The Name of an epoch index after its first increment: a counter of 8 bytes that only
/// the policy `write` moves (`TPMS_NV_PUBLIC`; attributes as in `EPOCH_ATTRIBUTES` of the
/// driver, with `TPMA_NV_WRITTEN`).
pub fn epoch_name(index: u32, write: &Digest) -> [u8; NAME_BYTES] {
    let mut area = [0; 46];
    area[..4].copy_from_slice(&index.to_be_bytes());
    area[4..12].copy_from_slice(&[0, 0x0B, 0x22, 0x04, 0, 0x08 | NV_TYPE, 0, 32]);
    area[12..44].copy_from_slice(write);
    area[45] = 8;
    name(&area)
}

/// The SHA-256 name of a marshalled `TPMT_PUBLIC`.
pub fn name(public: &[u8]) -> [u8; NAME_BYTES] {
    let mut out = [0; NAME_BYTES];
    out[1] = 0x0B;
    out[2..].copy_from_slice(&sha256(&[public]));
    out
}
