//! The epoch secret `E` in `O2SEAL05` (ADR item 1, EAO): XChaCha20-Poly1305
//! under `HKDF-SHA256(salt = enrolment salt, IKM = U, info =
//! "baryon-o2-epoch-wrap-v1" ‖ account u64 LE)`. A rotation of `U` re-seals
//! `E` under `U'` and keeps the EAO, so its name and the counter stay valid.
//!
//! Layout ([`SEALED_E_BYTES`]): nonce 24 ‖ ciphertext 32 ‖ tag 16. AAD: the Name
//! of the epoch index, which has its number in it. So nobody without `U` can make the records
//! name another counter, and with that another TPM. The key is bound to the account by its
//! HKDF info, and the set digest in `O2STATE03` covers the whole record.

use super::{hkdf, records::NAME_BYTES, O2Error};
use crate::{Drbg, KEY_BYTES, NONCE_BYTES, TAG_BYTES};
use chacha20poly1305::{
    aead::{inout::InOutBuf, AeadInOut, KeyInit},
    Tag, XChaCha20Poly1305, XNonce,
};
use zeroize::Zeroizing;

pub const SEALED_E_BYTES: usize = NONCE_BYTES + KEY_BYTES + TAG_BYTES;
const INFO: &[u8] = b"baryon-o2-epoch-wrap-v1";

/// Seals `e` under `U`. The nonce comes from the Key Service DRBG.
pub fn seal(
    enrol_salt: &[u8; 32],
    u: &[u8; KEY_BYTES],
    account: u64,
    epoch_name: &[u8; NAME_BYTES],
    e: &[u8; KEY_BYTES],
    drbg: &mut Drbg,
) -> [u8; SEALED_E_BYTES] {
    let mut out = [0u8; SEALED_E_BYTES];
    let (nonce, body) = out.split_at_mut(NONCE_BYTES);
    drbg.fill(nonce);
    let (text, tag) = body.split_at_mut(KEY_BYTES);
    text.copy_from_slice(e);
    let nonce: &XNonce = (&*nonce).try_into().expect("24 bytes");
    let sealed = cipher(enrol_salt, u, account)
        .encrypt_inout_detached(nonce, epoch_name, InOutBuf::from(text))
        .expect("a 32-byte message is within the XChaCha20-Poly1305 limit");
    tag.copy_from_slice(&sealed);
    out
}

/// Returns `E` only when the tag verifies under the key derived from `U`,
/// the enrolment salt and `account`, for this epoch index; no plaintext byte is released otherwise.
pub fn open(
    sealed: &[u8; SEALED_E_BYTES],
    enrol_salt: &[u8; 32],
    u: &[u8; KEY_BYTES],
    account: u64,
    epoch_name: &[u8; NAME_BYTES],
) -> Result<Zeroizing<[u8; KEY_BYTES]>, O2Error> {
    let (nonce, body) = sealed.split_at(NONCE_BYTES);
    let (text, tag) = body.split_at(KEY_BYTES);
    let mut e = Zeroizing::new([0u8; KEY_BYTES]);
    e.copy_from_slice(text);
    let nonce: &XNonce = nonce.try_into().map_err(|_| O2Error::Format)?;
    let tag: &Tag = tag.try_into().map_err(|_| O2Error::Format)?;
    match cipher(enrol_salt, u, account).decrypt_inout_detached(
        nonce,
        epoch_name,
        InOutBuf::from(&mut e[..]),
        tag,
    ) {
        Ok(()) => Ok(e),
        Err(_) => Err(O2Error::Auth),
    }
}

fn cipher(enrol_salt: &[u8; 32], u: &[u8; KEY_BYTES], account: u64) -> XChaCha20Poly1305 {
    XChaCha20Poly1305::new((&*hkdf(enrol_salt, u, INFO, &account.to_le_bytes())).into())
}
