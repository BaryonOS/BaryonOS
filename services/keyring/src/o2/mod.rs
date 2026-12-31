//! O2 host core, first slice (ADR-O2-RECOVERY-20261210, PR #1060): the
//! derivations, the session rule for hardware profiles, the domain-2 record
//! formats ([`records`]), the sealed epoch secret ([`epoch`]), the
//! recovery-key codec ([`rk`]) and the recovery protector ([`recovery`]).
//! Second slice: the A/B slot sets of item 6 ([`sets`]), their stored form
//! ([`side`]) and the counter rules of item 4 ([`transition`]).
//!
//! Not yet: TPM commands and the trust-state check. Host tests prove the
//! model, not a native run.

pub mod epoch;
pub mod policy;
pub mod records;
pub mod recovery;
pub mod rk;
pub mod sets;
pub mod side;
pub mod transition;

use hkdf_protected::Hkdf;
use sha2_kdf::{Digest, Sha256};
use zeroize::Zeroizing;

pub const DIGEST_BYTES: usize = 32;
/// `"baryon-o2-u"` ‖ blob generation u32 LE.
pub const POLICY_REF_BYTES: usize = 15;

const PAK_INFO: &[u8] = b"baryon-o2-pak-v1";
const EPOCH_INFO: &[u8] = b"baryon-o2-epoch-v1";
const MARK_PREFIX: &[u8] = b"baryon-o2-mark-v1";
const AUTH_INFO: &[u8] = b"baryon-o2-authvalue-v1";
const PAD_INFO: &[u8] = b"baryon-o2-seal-pad-v1";
const POLICY_REF: &[u8; 11] = b"baryon-o2-u";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum O2Error {
    /// Wrong length, magic, field range or trailing bytes; nothing decoded.
    Format,
    /// The AEAD tag did not verify (wrong key or altered record); no plaintext.
    Auth,
    /// A well-formed record that belongs to another account; nothing decoded.
    Account,
    /// A password session on a hardware profile (ADR item 8, #1070).
    PasswordSession,
    /// An empty user secret; O2 never seals without user authentication.
    EmptySecret,
    /// No usable slot set (ADR item 6): recovery follows.
    NoSet,
    /// Refused with no state change: the freeze of ADR item 6, or an item-4
    /// step whose precondition on the approvals and the counter does not hold
    /// (a pending transition must complete or be abandoned first). Only
    /// `raise_counter` can have done a part of its increments.
    Busy,
    /// A side that a newer release stored; nothing decoded. It can be the only
    /// complete set, so AUTH never overwrites or deletes a side on this error.
    Newer,
}

/// Where the TPM protector runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    /// swtpm under QEMU, labelled TEST.
    TestVtpm,
    /// Any physical TPM 2.0.
    Hardware,
}

/// The session that carries the sealed object's, the PAK's or the EAO's
/// authValue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Session {
    /// `PolicyPassword`: the authValue crosses the TPM interface in clear.
    Password,
    /// A salted HMAC session (tpmKey = SRK).
    SaltedHmac,
}

/// A hardware profile refuses a password session for every use of the sealed
/// object's, the PAK's or the EAO's authValue (`Unseal`, `Sign`,
/// `PolicySecret`): in clear on the bus, the PAK authValue would let an
/// observer sign approvals and the EAO authValue would let one advance the
/// counter. Only the TEST vTPM may use one.
pub fn check_session(profile: Profile, session: Session) -> Result<(), O2Error> {
    match (profile, session) {
        (Profile::Hardware, Session::Password) => Err(O2Error::PasswordSession),
        _ => Ok(()),
    }
}

/// PAK authValue: `HKDF(salt = enrolment salt, IKM = U, info =
/// "baryon-o2-pak-v1" ‖ account u64 LE)`. Only a holder of `U` can sign.
pub fn pak_auth(enrol_salt: &[u8; 32], u: &[u8; 32], account: u64) -> Zeroizing<[u8; 32]> {
    hkdf(enrol_salt, u, PAK_INFO, &account.to_le_bytes())
}

/// EAO authValue: `HKDF(salt = enrolment salt, IKM = E, info =
/// "baryon-o2-epoch-v1" ‖ account u64 LE)`. It authorises only the
/// `PolicySecret` of EPOCH_ADVANCE (ADR item 1).
pub fn eao_auth(enrol_salt: &[u8; 32], e: &[u8; 32], account: u64) -> Zeroizing<[u8; 32]> {
    hkdf(enrol_salt, e, EPOCH_INFO, &account.to_le_bytes())
}

/// Sealed-object authValue: `HKDF(salt, IKM = user secret, info =
/// "baryon-o2-authvalue-v1" ‖ account u64 LE)`. Guessing resistance comes from
/// the TPM's dictionary-attack lockout (`noDA` clear), not from this KDF.
pub fn seal_auth(
    salt: &[u8; 32],
    user_secret: &[u8],
    account: u64,
) -> Result<Zeroizing<[u8; 32]>, O2Error> {
    if user_secret.is_empty() {
        return Err(O2Error::EmptySecret);
    }
    Ok(hkdf(salt, user_secret, AUTH_INFO, &account.to_le_bytes()))
}

/// Masks `U` in place for the sealed object, and a second time takes the mask off:
/// XOR with `HKDF(salt, IKM = user secret, info = "baryon-o2-seal-pad-v1" ‖
/// account u64 LE)`. So `U` itself never goes to the TPM, and a recorded
/// enrolment gives it only to someone who also has the user secret. Every sealed
/// object needs a `salt` of its own: two values under one pad reveal their XOR.
pub fn mask(
    u: &mut [u8; 32],
    salt: &[u8; 32],
    user_secret: &[u8],
    account: u64,
) -> Result<(), O2Error> {
    if user_secret.is_empty() {
        return Err(O2Error::EmptySecret);
    }
    let pad = hkdf(salt, user_secret, PAD_INFO, &account.to_le_bytes());
    u.iter_mut().zip(pad.iter()).for_each(|(u, p)| *u ^= p);
    Ok(())
}

pub fn policy_ref(generation: u32) -> [u8; POLICY_REF_BYTES] {
    let mut out = [0u8; POLICY_REF_BYTES];
    out[..POLICY_REF.len()].copy_from_slice(POLICY_REF);
    out[POLICY_REF.len()..].copy_from_slice(&generation.to_le_bytes());
    out
}

/// The digest the PAK signs for `TPM2_PolicyAuthorize`:
/// `aHash = SHA-256(approvedPolicy ‖ policyRef)`.
pub fn a_hash(approved_policy: &[u8; DIGEST_BYTES], generation: u32) -> [u8; DIGEST_BYTES] {
    sha256(&[approved_policy, &policy_ref(generation)])
}

/// The digest the PAK signs for the high-water mark (ADR item 3.5):
/// `SHA-256("baryon-o2-mark-v1" ‖ account u64 LE ‖ tss_seq u64 LE ‖ TSS digest
/// ‖ c_m u64 LE)`. The prefix and the longer input keep it apart from every
/// [`a_hash`]. The signature is checked only by the typed `MARK_VERIFY`
/// kernel request on this boot's PAK handle, never on the host.
pub fn mark_hash(
    account: u64,
    tss_seq: u64,
    tss_digest: &[u8; DIGEST_BYTES],
    c_m: u64,
) -> [u8; DIGEST_BYTES] {
    sha256(&[
        MARK_PREFIX,
        &account.to_le_bytes(),
        &tss_seq.to_le_bytes(),
        tss_digest,
        &c_m.to_le_bytes(),
    ])
}

/// `PolicyPCR` digest over the SHA-256 bank selection {7, 13}.
pub fn pcr_digest(pcr7: &[u8; DIGEST_BYTES], pcr13: &[u8; DIGEST_BYTES]) -> [u8; DIGEST_BYTES] {
    sha256(&[pcr7, pcr13])
}

pub(crate) fn sha256(parts: &[&[u8]]) -> [u8; DIGEST_BYTES] {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update(part);
    }
    hash.finalize().into()
}

pub(crate) fn hkdf(salt: &[u8], ikm: &[u8], label: &[u8], tail: &[u8]) -> Zeroizing<[u8; 32]> {
    let mut out = Zeroizing::new([0u8; 32]);
    Hkdf::<Sha256>::new(Some(salt), ikm)
        .expand_multi_info(&[label, tail], &mut out[..])
        .expect("32 bytes is a valid HKDF output length");
    out
}
