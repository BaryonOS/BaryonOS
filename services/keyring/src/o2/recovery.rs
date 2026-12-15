//! Recovery protector `O2RCV01` (ADR item 5): `U` sealed with
//! XChaCha20-Poly1305 under `HKDF-SHA256(salt, IKM = RK, info =
//! "baryon-o2-recovery-v1" ‖ account u64 LE ‖ recovery-key ID u64 LE)`, with
//! the record header as AAD. It is offline-checkable by design, which is
//! acceptable only because `RK` has 128 bits of entropy.
//!
//! Layout (127 bytes): `"O2RCV01"` ‖ account u64 ‖ recovery-key ID u64 ‖
//! salt 32 ‖ nonce 24 ‖ ciphertext 32 ‖ tag 16. The two-second wait after a
//! failed attempt belongs to the recovery environment, not to this function.

use super::rk::RecoveryKey;
use super::{hkdf, O2Error};
use crate::{Drbg, KEY_BYTES, NONCE_BYTES, TAG_BYTES};
use chacha20poly1305::{
    aead::{inout::InOutBuf, AeadInOut, KeyInit},
    Tag, XChaCha20Poly1305, XNonce,
};
use zeroize::Zeroizing;

pub const MAGIC: &[u8; 7] = b"O2RCV01";
const HEADER: usize = MAGIC.len() + 8 + 8 + 32;
pub const RCV_BYTES: usize = HEADER + NONCE_BYTES + KEY_BYTES + TAG_BYTES;
const INFO: &[u8] = b"baryon-o2-recovery-v1";

/// Seals `u` for `account` under `rk`. Salt and nonce come from the Key
/// Service DRBG; the recovery-key ID is public and shown with the key.
pub fn seal(
    account: u64,
    rk_id: u64,
    rk: &RecoveryKey,
    u: &[u8; KEY_BYTES],
    drbg: &mut Drbg,
) -> [u8; RCV_BYTES] {
    let mut out = [0u8; RCV_BYTES];
    out[..MAGIC.len()].copy_from_slice(MAGIC);
    out[7..15].copy_from_slice(&account.to_le_bytes());
    out[15..23].copy_from_slice(&rk_id.to_le_bytes());
    drbg.fill(&mut out[23..HEADER + NONCE_BYTES]);
    let (head, body) = out.split_at_mut(HEADER);
    let (nonce, body) = body.split_at_mut(NONCE_BYTES);
    let (text, tag) = body.split_at_mut(KEY_BYTES);
    text.copy_from_slice(u);
    let nonce: &XNonce = (&*nonce).try_into().expect("24 bytes");
    let cipher = XChaCha20Poly1305::new((&*key(head, rk)).into());
    let sealed = cipher
        .encrypt_inout_detached(nonce, head, InOutBuf::from(text))
        .expect("a 32-byte message is within the XChaCha20-Poly1305 limit");
    tag.copy_from_slice(&sealed);
    out
}

/// The public recovery-key ID of a well-formed record, for display.
pub fn rk_id(record: &[u8]) -> Result<u64, O2Error> {
    let record: &[u8; RCV_BYTES] = record.try_into().map_err(|_| O2Error::Format)?;
    if &record[..MAGIC.len()] != MAGIC {
        return Err(O2Error::Format);
    }
    Ok(u64::from_le_bytes(
        record[15..23].try_into().expect("8 bytes"),
    ))
}

/// Returns `U` only when the record belongs to `account` and the tag
/// verifies under `rk`; no plaintext byte is released otherwise.
pub fn open(
    record: &[u8],
    account: u64,
    rk: &RecoveryKey,
) -> Result<Zeroizing<[u8; KEY_BYTES]>, O2Error> {
    rk_id(record)?;
    if record[7..15] != account.to_le_bytes() {
        return Err(O2Error::Account);
    }
    let (head, body) = record.split_at(HEADER);
    let (nonce, body) = body.split_at(NONCE_BYTES);
    let (text, tag) = body.split_at(KEY_BYTES);
    let mut u = Zeroizing::new([0u8; KEY_BYTES]);
    u.copy_from_slice(text);
    let nonce: &XNonce = nonce.try_into().map_err(|_| O2Error::Format)?;
    let tag: &Tag = tag.try_into().map_err(|_| O2Error::Format)?;
    let cipher = XChaCha20Poly1305::new((&*key(head, rk)).into());
    match cipher.decrypt_inout_detached(nonce, head, InOutBuf::from(&mut u[..]), tag) {
        Ok(()) => Ok(u),
        Err(_) => Err(O2Error::Auth),
    }
}

/// `head` is magic ‖ account ‖ recovery-key ID ‖ salt.
fn key(head: &[u8], rk: &RecoveryKey) -> Zeroizing<[u8; 32]> {
    hkdf(&head[23..HEADER], rk.bytes(), INFO, &head[7..23])
}
