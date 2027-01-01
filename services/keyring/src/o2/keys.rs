//! `O2KEYS01`: how security keys open an account beside its password. One object for each
//! side of the A/B sets ([`super::side`] names its digest), at most one volume block.
//!
//! Every slot has two layers. The outer one is under the share `T`, which only this TPM
//! gives, and only to an approved start. It hides which keys there are, and with a new `T`
//! every other key goes on without being present. The inner one is under the answer of the
//! key itself and gives `U`. So neither the computer nor the key opens anything alone.
//!
//! Layout ([`KEYS_BYTES`], every field at a fixed place): magic ‖ account u64 LE ‖ id of the share 16 ‖
//! public area ‖ length of the private area u16 LE ‖ private area ‖ [`APPROVALS_MAX`]
//! signatures ‖ [`SLOTS`] slots. What a field does not use is zero. An empty slot is sealed
//! too, so the disk does not show how many keys there are.

use super::records::{Blob, Name, APPROVALS_MAX, NAME_MAX, PRIVATE_MAX};
use super::{hkdf, sha256, O2Error, DIGEST_BYTES};
use crate::{Drbg, KEY_BYTES, NONCE_BYTES, TAG_BYTES};
use chacha20poly1305::{
    aead::{inout::InOutBuf, AeadInOut, KeyInit},
    Tag, XChaCha20Poly1305, XNonce,
};
use zeroize::Zeroizing;

pub const MAGIC: &[u8; 8] = b"O2KEYS01";
pub const SLOTS: usize = 4;
pub const SHARE_ID: usize = 16;
/// The public area of a sealed object: `SEALED_PUBLIC` of the TPM driver.
pub const SHARE_PUBLIC: usize = 78;
/// The longest credential id that a key can have here.
pub const CREDENTIAL_MAX: usize = 255;
/// A P-256 point, x ‖ y.
pub const POINT: usize = 64;
const SEALED: usize = NONCE_BYTES + TAG_BYTES;
/// `U` under the answer of one key.
pub const INNER: usize = SEALED + KEY_BYTES;
const TEXT: usize = 1 + CREDENTIAL_MAX + POINT + 32 + 1 + NAME_MAX + 32 + INNER;
pub const SLOT: usize = SEALED + TEXT;
const PRIVATE_AT: usize = MAGIC.len() + 8 + SHARE_ID + SHARE_PUBLIC;
const MACS_AT: usize = PRIVATE_AT + 2 + PRIVATE_MAX;
const SLOTS_AT: usize = MACS_AT + APPROVALS_MAX * DIGEST_BYTES;
pub const KEYS_BYTES: usize = SLOTS_AT + SLOTS * SLOT;
const _: () = assert!(KEYS_BYTES <= 4096);

const WRAP_INFO: &[u8] = b"baryon-key-wrap-v1";
const SLOT_INFO: &[u8] = b"baryon-key-slot-v1";
const OPENED_INFO: &[u8] = b"baryon-key-opened-v1";
const POLICY_REF: &[u8; 11] = b"baryon-o2-k";

/// Names one `T`. Fresh random bytes and no number: a recovery leaves no record of the keys,
/// a number would then start again, and a new approval would fit an old share.
pub type ShareId = [u8; SHARE_ID];

/// `policyRef` of the share, never equal to the one of a password.
pub fn policy_ref(share: &ShareId) -> [u8; POLICY_REF.len() + SHARE_ID] {
    let mut out = [0; POLICY_REF.len() + SHARE_ID];
    out[..POLICY_REF.len()].copy_from_slice(POLICY_REF);
    out[POLICY_REF.len()..].copy_from_slice(share);
    out
}

/// What the PAK signs to approve a state for the share, as [`super::a_hash`] for the password.
pub fn a_hash(approved_policy: &[u8; DIGEST_BYTES], share: &ShareId) -> [u8; DIGEST_BYTES] {
    sha256(&[approved_policy, &policy_ref(share)])
}

/// One registered key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub credential: Blob<CREDENTIAL_MAX>,
    pub point: [u8; POINT],
    pub salt: [u8; 32],
    pub name: Name,
    /// [`opened`] once this key opened the account after a restart, or zeros.
    pub opened: [u8; 32],
    pub inner: [u8; INNER],
}

/// The record as it is stored. Unauthenticated, like the other records: the AEAD of the
/// slots and the TPM decide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keys {
    pub account: u64,
    pub share: ShareId,
    pub public: [u8; SHARE_PUBLIC],
    pub private: Blob<PRIVATE_MAX>,
    /// For the entries of `O2APPR02` of the same set, in their order; zeros after the last.
    pub macs: [[u8; DIGEST_BYTES]; APPROVALS_MAX],
    pub slots: [[u8; SLOT]; SLOTS],
}

impl Keys {
    pub fn encode(&self, out: &mut [u8; KEYS_BYTES]) {
        out.fill(0);
        let private = self.private.as_slice();
        let (head, slots) = out.split_at_mut(SLOTS_AT);
        head[..8].copy_from_slice(MAGIC);
        head[8..16].copy_from_slice(&self.account.to_le_bytes());
        head[16..16 + SHARE_ID].copy_from_slice(&self.share);
        head[16 + SHARE_ID..PRIVATE_AT].copy_from_slice(&self.public);
        head[PRIVATE_AT..][..2].copy_from_slice(&(private.len() as u16).to_le_bytes());
        head[PRIVATE_AT + 2..][..private.len()].copy_from_slice(private);
        head[MACS_AT..].copy_from_slice(self.macs.as_flattened());
        slots.copy_from_slice(self.slots.as_flattened());
    }

    /// The record that `side` names for `account`. Any other bytes mean that the keys cannot
    /// be read, and never that the set is incomplete: the password goes on.
    pub fn decode(data: &[u8], account: u64, digest: &[u8; DIGEST_BYTES]) -> Result<Self, O2Error> {
        let data: &[u8; KEYS_BYTES] = data.try_into().map_err(|_| O2Error::Format)?;
        if data[..8] != MAGIC[..] || sha256(&[data]) != *digest {
            return Err(O2Error::Format);
        }
        let length = usize::from(u16::from_le_bytes(array(&data[PRIVATE_AT..])));
        let private = &data[PRIVATE_AT + 2..MACS_AT];
        let (private, rest) = private.split_at_checked(length).ok_or(O2Error::Format)?;
        if rest.iter().any(|byte| *byte != 0) {
            return Err(O2Error::Format);
        }
        let keys = Self {
            account: u64::from_le_bytes(array(&data[8..])),
            share: array(&data[16..]),
            public: array(&data[16 + SHARE_ID..]),
            private: Blob::new(private)?,
            macs: core::array::from_fn(|i| array(&data[MACS_AT + i * DIGEST_BYTES..])),
            slots: core::array::from_fn(|i| array(&data[SLOTS_AT + i * SLOT..])),
        };
        if keys.account != account {
            return Err(O2Error::Account);
        }
        Ok(keys)
    }
}

/// The digest that the side carries.
pub fn digest(record: &[u8; KEYS_BYTES]) -> [u8; DIGEST_BYTES] {
    sha256(&[record])
}

/// Seals a slot, or an empty one, under the share. It needs no key to be present.
pub fn seal_slot(
    t: &[u8; KEY_BYTES],
    share: &ShareId,
    account: u64,
    number: u8,
    slot: Option<&Slot>,
    drbg: &mut Drbg,
) -> [u8; SLOT] {
    let mut text = Zeroizing::new([0; TEXT]);
    if let Some(slot) = slot {
        let (credential, name) = (slot.credential.as_slice(), slot.name.as_bytes());
        let mut rest = &mut text[..];
        let mut put = |bytes: &[u8], room: usize| {
            let (field, tail) = core::mem::take(&mut rest).split_at_mut(room);
            field[..bytes.len()].copy_from_slice(bytes);
            rest = tail;
        };
        put(&[credential.len() as u8], 1);
        put(credential, CREDENTIAL_MAX);
        put(&slot.point, POINT);
        put(&slot.salt, 32);
        put(&[name.len() as u8], 1);
        put(name, NAME_MAX);
        put(&slot.opened, 32);
        put(&slot.inner, INNER);
    }
    let mut out = [0; SLOT];
    let key = hkdf(share, t, SLOT_INFO, &place(account, number));
    seal(&key, &text[..], drbg, &mut out);
    out
}

/// The key in a slot, or `None` for an empty one. `Auth`: another share, account or slot
/// number, or altered bytes.
pub fn open_slot(
    sealed: &[u8; SLOT],
    t: &[u8; KEY_BYTES],
    share: &ShareId,
    account: u64,
    number: u8,
) -> Result<Option<Slot>, O2Error> {
    let mut text = Zeroizing::new([0; TEXT]);
    let key = hkdf(share, t, SLOT_INFO, &place(account, number));
    open(&key, sealed, &mut text[..])?;
    if text.iter().all(|byte| *byte == 0) {
        return Ok(None);
    }
    let mut rest = &text[..];
    let mut take = |room: usize| {
        let (field, tail) = rest.split_at(room);
        rest = tail;
        field
    };
    /// The used part of a field, when what follows it is zero.
    fn used(field: &[u8], length: u8) -> Result<&[u8], O2Error> {
        let parts = field.split_at_checked(usize::from(length));
        let (used, rest) = parts.ok_or(O2Error::Format)?;
        let clean = rest.iter().all(|byte| *byte == 0);
        clean.then_some(used).ok_or(O2Error::Format)
    }
    let length = take(1)[0];
    let credential = Blob::new(used(take(CREDENTIAL_MAX), length)?)?;
    let (point, salt) = (array(take(POINT)), array(take(32)));
    let length = take(1)[0];
    let name = Name::new(used(take(NAME_MAX), length)?).ok_or(O2Error::Format)?;
    Ok(Some(Slot {
        credential,
        point,
        salt,
        name,
        opened: array(take(32)),
        inner: array(take(INNER)),
    }))
}

/// `U` under the `answer` of the key with this credential. It names no share, so a new share
/// does not need the key.
pub fn wrap(
    answer: &[u8; KEY_BYTES],
    account: u64,
    number: u8,
    credential: &[u8],
    u: &[u8; KEY_BYTES],
    drbg: &mut Drbg,
) -> [u8; INNER] {
    let mut out = [0; INNER];
    seal(
        &inner(answer, account, number, credential),
        u,
        drbg,
        &mut out,
    );
    out
}

/// `U`, only with the answer of this key for this account and slot.
pub fn unwrap(
    sealed: &[u8; INNER],
    answer: &[u8; KEY_BYTES],
    account: u64,
    number: u8,
    credential: &[u8],
) -> Result<Zeroizing<[u8; KEY_BYTES]>, O2Error> {
    let mut u = Zeroizing::new([0; KEY_BYTES]);
    open(
        &inner(answer, account, number, credential),
        sealed,
        &mut u[..],
    )?;
    Ok(u)
}

/// The proof that this key opened this account after a restart. Only a holder of `U` makes
/// or checks it, and it does not need the key.
pub fn opened(u: &[u8; KEY_BYTES], account: u64, number: u8, credential: &[u8]) -> [u8; 32] {
    *hkdf(
        &sha256(&[credential]),
        u,
        OPENED_INFO,
        &place(account, number),
    )
}

fn inner(
    answer: &[u8; KEY_BYTES],
    account: u64,
    number: u8,
    credential: &[u8],
) -> Zeroizing<[u8; KEY_BYTES]> {
    hkdf(
        &sha256(&[credential]),
        answer,
        WRAP_INFO,
        &place(account, number),
    )
}

fn place(account: u64, number: u8) -> [u8; 9] {
    let mut out = [number; 9];
    out[..8].copy_from_slice(&account.to_le_bytes());
    out
}

fn array<const N: usize>(bytes: &[u8]) -> [u8; N] {
    bytes[..N].try_into().expect("fixed layout")
}

/// Nonce ‖ ciphertext ‖ tag. No AAD: the HKDF of each key binds everything around it.
fn seal(key: &[u8; KEY_BYTES], text: &[u8], drbg: &mut Drbg, out: &mut [u8]) {
    let (nonce, body) = out.split_at_mut(NONCE_BYTES);
    drbg.fill(nonce);
    let (body, tag) = body.split_at_mut(text.len());
    body.copy_from_slice(text);
    let nonce: &XNonce = (&*nonce).try_into().expect("24 bytes");
    let sealed = XChaCha20Poly1305::new(key.into())
        .encrypt_inout_detached(nonce, &[], InOutBuf::from(body))
        .expect("a slot is within the XChaCha20-Poly1305 limit");
    tag.copy_from_slice(&sealed);
}

/// `text` is as long as what was sealed. After an error it holds no plaintext.
fn open(key: &[u8; KEY_BYTES], sealed: &[u8], text: &mut [u8]) -> Result<(), O2Error> {
    let (nonce, body) = sealed.split_at(NONCE_BYTES);
    let (body, tag) = body.split_at(text.len());
    text.copy_from_slice(body);
    let nonce: &XNonce = nonce.try_into().map_err(|_| O2Error::Format)?;
    let tag: &Tag = tag.try_into().map_err(|_| O2Error::Format)?;
    XChaCha20Poly1305::new(key.into())
        .decrypt_inout_detached(nonce, &[], InOutBuf::from(text), tag)
        .map_err(|_| O2Error::Auth)
}
