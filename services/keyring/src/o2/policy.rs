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
const NV_INCREMENT: [u8; 4] = 0x134u32.to_be_bytes();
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

/// Write policy of the epoch index: the EAO's authValue, `NV_Increment` only.
pub fn epoch_write(eao: &[u8; NAME_BYTES]) -> Digest {
    let secret = sha256(&[&sha256(&[&EMPTY, &POLICY_SECRET, eao])]);
    sha256(&[&secret, &POLICY_COMMAND_CODE, &NV_INCREMENT])
}

/// The SHA-256 name of a marshalled `TPMT_PUBLIC`.
pub fn name(public: &[u8]) -> [u8; NAME_BYTES] {
    let mut out = [0; NAME_BYTES];
    out[1] = 0x0B;
    out[2..].copy_from_slice(&sha256(&[public]));
    out
}
