//! FR-B02V volume records under per-object DEKs (B02-SECURE-RECORDS.md).
//! The volume service seals its own records with a fresh data-encryption key
//! per object revision; KEY1 only wraps and unwraps that 32-byte DEK through
//! SEAL_RECORD/UNSEAL_RECORD. Separate sealing and opening types keep an
//! unwrapped DEK from sealing a new revision. Replay of an older revision's
//! ciphertext needs the separate rollback anchor and is not detected here.

use chacha20poly1305::{
    aead::{inout::InOutBuf, AeadInOut, KeyInit},
    Tag, XChaCha20Poly1305, XNonce,
};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::{
    records::{RecordContext, RecordKind},
    wire, Status, NONCE_BYTES, TAG_BYTES,
};

pub const DEK_BYTES: usize = 32;
/// nonce[24] | ciphertext[32] | tag[16], as SEAL_RECORD returns it.
pub const SEALED_DEK: usize = NONCE_BYTES + DEK_BYTES + TAG_BYTES;
/// "NOSDEK01" | version u16 | suite u16 | key index u8 | zero[3] | sealed[72].
pub const DEK_BLOB: usize = 16 + SEALED_DEK;
pub const AAD_BYTES: usize = 64;
pub const RECORD_OVERHEAD: usize = NONCE_BYTES + TAG_BYTES;
pub const DEK_WRAP_SCHEMA: u16 = 0xDE01;
/// Reserved for the DEK wrap context; never a data chunk index.
pub const DEK_WRAP_CHUNK: u32 = u32::MAX;

/// Volume records use only the system key domains, never the project domains.
const RECORD_DOMAINS: u8 = 2;
const VERSION: u16 = 1;
const SUITE: u16 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Invalid,
    /// The Key Service refused the request with this status.
    Key1(Status),
    /// The KEY1 reply does not answer this request canonically.
    Reply,
    Authentication,
    /// The per-DEK seal counter is used up; a new revision needs a fresh DEK.
    Exhausted,
    Buffer,
}

/// One object revision of one volume. Object ID 0 holds volume-level records.
/// `domain` is the KEY1 domain endpoint that wraps this revision's DEK.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RevisionId {
    pub volume: [u8; 16],
    pub domain: u8,
    pub object: u64,
    pub revision: u64,
}

/// Position of one record inside an object revision and kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chunk {
    pub kind: RecordKind,
    pub schema: u16,
    pub index: u32,
    pub length: u32,
    pub total: u64,
}

/// NOSVOL01: the canonical 64-byte little-endian record AAD. The key index is
/// deliberately absent, so rewrapping a DEK never re-encrypts its records.
pub fn aad(id: &RevisionId, chunk: &Chunk) -> Result<[u8; AAD_BYTES], Error> {
    if chunk.index == DEK_WRAP_CHUNK || chunk.schema == 0 || u64::from(chunk.length) > chunk.total {
        return Err(Error::Invalid);
    }
    let mut out = [0u8; AAD_BYTES];
    out[..8].copy_from_slice(b"NOSVOL01");
    out[8..10].copy_from_slice(&VERSION.to_le_bytes());
    out[10..12].copy_from_slice(&SUITE.to_le_bytes());
    out[12] = chunk.kind as u8;
    out[14..16].copy_from_slice(&chunk.schema.to_le_bytes());
    out[16..32].copy_from_slice(&id.volume);
    out[32..40].copy_from_slice(&id.object.to_le_bytes());
    out[40..48].copy_from_slice(&id.revision.to_le_bytes());
    out[48..52].copy_from_slice(&chunk.index.to_le_bytes());
    out[52..56].copy_from_slice(&chunk.length.to_le_bytes());
    out[56..64].copy_from_slice(&chunk.total.to_le_bytes());
    Ok(out)
}

fn nonce(counter: u64) -> [u8; NONCE_BYTES] {
    let mut out = [0u8; NONCE_BYTES];
    out[..8].copy_from_slice(&counter.to_le_bytes());
    out
}

fn wrap_context(id: &RevisionId) -> RecordContext {
    RecordContext {
        volume: id.volume,
        domain: id.domain,
        object: id.object,
        revision: id.revision,
        chunk: DEK_WRAP_CHUNK,
        length: DEK_BYTES as u16,
        kind: RecordKind::ObjectMetadata,
        schema: DEK_WRAP_SCHEMA,
    }
}

/// A fresh DEK for exactly one revision. It seals and can be wrapped, but
/// never opens, so a read path cannot reuse a nonce sequence.
pub struct SealingDek {
    id: RevisionId,
    dek: [u8; DEK_BYTES],
    counter: u64,
}

impl SealingDek {
    /// `bytes` must come from KEY1 RANDOM. The caller's buffer is wiped on success and error.
    pub fn from_random(id: RevisionId, bytes: &mut [u8; DEK_BYTES]) -> Result<Self, Error> {
        if id.domain >= RECORD_DOMAINS || bytes.iter().all(|byte| *byte == 0) {
            bytes.zeroize();
            return Err(Error::Invalid);
        }
        let sealing = Self {
            id,
            dek: *bytes,
            counter: 0,
        };
        bytes.zeroize();
        Ok(sealing)
    }

    /// Write nonce | ciphertext | tag to `out`. A refused seal consumes no
    /// counter value and leaves `out` unchanged.
    pub fn seal(
        &mut self,
        chunk: &Chunk,
        plaintext: &[u8],
        out: &mut [u8],
    ) -> Result<usize, Error> {
        let aad = aad(&self.id, chunk)?;
        if u32::try_from(plaintext.len()) != Ok(chunk.length) {
            return Err(Error::Invalid);
        }
        let end = NONCE_BYTES + plaintext.len();
        let record = out.get_mut(..end + TAG_BYTES).ok_or(Error::Buffer)?;
        // The stored counter never reaches u64::MAX, so it cannot wrap into a reused nonce.
        if self.counter >= u64::MAX - 1 {
            return Err(Error::Exhausted);
        }
        let nonce = nonce(self.counter);
        self.counter += 1;
        record[..NONCE_BYTES].copy_from_slice(&nonce);
        record[NONCE_BYTES..end].copy_from_slice(plaintext);
        match XChaCha20Poly1305::new((&self.dek).into()).encrypt_inout_detached(
            (&nonce).into(),
            &aad,
            InOutBuf::from(&mut record[NONCE_BYTES..end]),
        ) {
            Ok(tag) => {
                record[end..].copy_from_slice(&tag);
                Ok(end + TAG_BYTES)
            }
            Err(_) => {
                record.zeroize();
                Err(Error::Invalid)
            }
        }
    }

    /// SEAL_RECORD carries the plaintext DEK. Wipe immediately after exchange.
    /// The guard also wipes the request if the caller returns before sending.
    pub fn wrap_request(
        &self,
        request_id: u64,
        key_index: u8,
    ) -> Result<Zeroizing<[u8; wire::SIZE]>, Error> {
        wire::record_request(
            wire::SEAL_RECORD,
            key_index,
            request_id,
            wrap_context(&self.id),
            &self.dek,
        )
        .map(Zeroizing::new)
        .map_err(Error::Key1)
    }
}

impl Drop for SealingDek {
    fn drop(&mut self) {
        self.dek.zeroize();
    }
}
impl ZeroizeOnDrop for SealingDek {}

/// A DEK wrapped by KEY1 for one revision: opaque ciphertext, not a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SealedDek([u8; SEALED_DEK]);

impl SealedDek {
    pub const fn as_bytes(&self) -> &[u8; SEALED_DEK] {
        &self.0
    }
    pub const fn from_bytes(bytes: [u8; SEALED_DEK]) -> Self {
        Self(bytes)
    }
}

/// Body of a canonical OK reply to `request`; KEY1 refusals carry no body.
fn reply_body<'a>(
    op: u8,
    request: &wire::Header,
    reply: &'a [u8; wire::SIZE],
    length: usize,
) -> Result<&'a [u8], Error> {
    let header = wire::Header::decode(reply).ok_or(Error::Reply)?;
    if request.op != op
        || header.op != op | wire::REPLY
        || header.index != request.index
        || header.request != request.request
    {
        return Err(Error::Reply);
    }
    if header.status != Status::Ok.code() {
        return Err(if header.length == 0 {
            Error::Key1(Status::from_code(header.status))
        } else {
            Error::Reply
        });
    }
    if usize::from(header.length) != length {
        return Err(Error::Reply);
    }
    Ok(&reply[wire::HEADER..wire::HEADER + length])
}

pub fn parse_wrap_reply(
    request: &wire::Header,
    reply: &[u8; wire::SIZE],
) -> Result<SealedDek, Error> {
    let body = reply_body(wire::SEAL_RECORD, request, reply, SEALED_DEK)?;
    Ok(SealedDek(body.try_into().map_err(|_| Error::Reply)?))
}

/// UNSEAL_RECORD request for the DEK of `id`, with the same context as the wrap.
pub fn unwrap_request(
    id: &RevisionId,
    sealed: &SealedDek,
    request_id: u64,
    key_index: u8,
) -> Result<[u8; wire::SIZE], Error> {
    wire::record_request(
        wire::UNSEAL_RECORD,
        key_index,
        request_id,
        wrap_context(id),
        sealed.as_bytes(),
    )
    .map_err(Error::Key1)
}

/// `id` must be the revision named in the matching `unwrap_request`. The reply
/// holds the DEK in plaintext, so the caller wipes it after this call.
pub fn parse_unwrap_reply(
    id: RevisionId,
    request: &wire::Header,
    reply: &[u8; wire::SIZE],
) -> Result<OpeningDek, Error> {
    let body = reply_body(wire::UNSEAL_RECORD, request, reply, DEK_BYTES)?;
    // An all-zero key cannot be produced by SealingDek::from_random.
    if body.iter().all(|byte| *byte == 0) {
        return Err(Error::Reply);
    }
    Ok(OpeningDek {
        id,
        dek: body.try_into().map_err(|_| Error::Reply)?,
    })
}

/// An unwrapped DEK. It only opens records; writing always takes a fresh DEK.
pub struct OpeningDek {
    id: RevisionId,
    dek: [u8; DEK_BYTES],
}

impl OpeningDek {
    /// Open chunks 0..n of one object revision and kind, given in index order.
    /// Returns the total plaintext length only after every chunk verified; on
    /// any failure all of `out` is wiped.
    pub fn open_object(
        &self,
        kind: RecordKind,
        schema: u16,
        records: &[&[u8]],
        out: &mut [u8],
    ) -> Result<usize, Error> {
        let result = self.open_into(kind, schema, records, out);
        if result.is_err() {
            out.zeroize();
        }
        result
    }

    fn open_into(
        &self,
        kind: RecordKind,
        schema: u16,
        records: &[&[u8]],
        out: &mut [u8],
    ) -> Result<usize, Error> {
        if records.is_empty() {
            return Err(Error::Invalid);
        }
        let mut total = 0u64;
        for record in records {
            let length = record
                .len()
                .checked_sub(RECORD_OVERHEAD)
                .ok_or(Error::Invalid)?;
            let length = u32::try_from(length).map_err(|_| Error::Invalid)?;
            total = total.checked_add(u64::from(length)).ok_or(Error::Invalid)?;
        }
        let size = usize::try_from(total).map_err(|_| Error::Buffer)?;
        if out.len() < size {
            return Err(Error::Buffer);
        }
        let cipher = XChaCha20Poly1305::new((&self.dek).into());
        let mut at = 0;
        for (index, record) in records.iter().enumerate() {
            let length = record.len() - RECORD_OVERHEAD;
            let chunk = Chunk {
                kind,
                schema,
                index: u32::try_from(index).map_err(|_| Error::Invalid)?,
                length: u32::try_from(length).map_err(|_| Error::Invalid)?,
                total,
            };
            let aad = aad(&self.id, &chunk)?;
            let (nonce, rest) = record.split_at(NONCE_BYTES);
            let (body, tag) = rest.split_at(length);
            let nonce: &XNonce = nonce.try_into().map_err(|_| Error::Invalid)?;
            let tag: &Tag = tag.try_into().map_err(|_| Error::Invalid)?;
            let plain = &mut out[at..at + length];
            plain.copy_from_slice(body);
            cipher
                .decrypt_inout_detached(nonce, &aad, InOutBuf::from(plain), tag)
                .map_err(|_| Error::Authentication)?;
            at += length;
        }
        Ok(size)
    }
}

impl Drop for OpeningDek {
    fn drop(&mut self) {
        self.dek.zeroize();
    }
}
impl ZeroizeOnDrop for OpeningDek {}

/// The per-revision DEK record a volume stores beside its object records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DekBlob {
    pub key_index: u8,
    pub sealed: SealedDek,
}

impl DekBlob {
    pub fn encode(&self) -> [u8; DEK_BLOB] {
        let mut out = [0u8; DEK_BLOB];
        out[..8].copy_from_slice(b"NOSDEK01");
        out[8..10].copy_from_slice(&VERSION.to_le_bytes());
        out[10..12].copy_from_slice(&SUITE.to_le_bytes());
        out[12] = self.key_index;
        out[16..].copy_from_slice(self.sealed.as_bytes());
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() != DEK_BLOB
            || &bytes[..8] != b"NOSDEK01"
            || bytes[8..10] != VERSION.to_le_bytes()
            || bytes[10..12] != SUITE.to_le_bytes()
            || bytes[13..16].iter().any(|byte| *byte != 0)
        {
            return Err(Error::Invalid);
        }
        Ok(Self {
            key_index: bytes[12],
            sealed: SealedDek(bytes[16..].try_into().map_err(|_| Error::Invalid)?),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2^64 seals are not reachable through the public API, so the boundary is set directly.
    #[test]
    fn seal_counter_stops_before_u64_max() {
        let id = RevisionId {
            volume: [1; 16],
            domain: 0,
            object: 1,
            revision: 1,
        };
        let mut sealing =
            SealingDek::from_random(id, &mut core::array::from_fn(|i| i as u8)).unwrap();
        sealing.counter = u64::MAX - 2;
        let chunk = Chunk {
            kind: RecordKind::Content,
            schema: 1,
            index: 0,
            length: 1,
            total: 1,
        };
        let mut out = [0u8; 1 + RECORD_OVERHEAD];
        assert_eq!(sealing.seal(&chunk, b"x", &mut out), Ok(out.len()));
        assert_eq!(out[..8], (u64::MAX - 2).to_le_bytes());
        let before = out;
        assert_eq!(sealing.seal(&chunk, b"x", &mut out), Err(Error::Exhausted));
        assert_eq!(out, before);
        assert_eq!(sealing.counter, u64::MAX - 1);
    }
}
