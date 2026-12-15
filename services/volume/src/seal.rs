//! FR-B02V record sealing for the volume service (R2-S, #610).
//!
//! Every object revision gets a fresh DEK from KEY1 RANDOM. Its content is
//! sealed chunk by chunk with `keyring_core::volume`, the DEK is wrapped by
//! SEAL_RECORD on the volume's own KEY1 endpoint, and only the 88-byte
//! `DekBlob` is stored. Reads unwrap the DEK through UNSEAL_RECORD and release
//! plaintext only after every chunk verified. The volume keeps no DEK cache, so
//! the O5 freeze has nothing to scrub here; while the Key Service is locked the
//! unwrap fails and the read is refused (fail closed).
//!
//! Every buffer that carries a DEK in plaintext (RANDOM reply, wrap request,
//! unwrap reply) is wiped before this module returns.

use crate::{Status, CHUNK, MAX_CHUNKS};
use keyring_core::random::clear_bytes;
use keyring_core::records::RecordKind;
use keyring_core::volume::{
    self as vol, Chunk, DekBlob, RevisionId, SealingDek, DEK_BYTES, RECORD_OVERHEAD,
};
use keyring_core::wire::{self, Header};

pub use keyring_core::volume::DEK_BLOB;

/// Plaintext bytes per sealed 4 KiB chunk: the record adds nonce and tag.
pub const PAYLOAD: usize = CHUNK - RECORD_OVERHEAD;
/// Largest sealed object revision (16 chunks of `PAYLOAD`).
pub const MAX_SEALED_LENGTH: usize = MAX_CHUNKS * PAYLOAD;

/// One 256-byte KEY1 request and its reply. Natively this is VOLUME SEND
/// (word 96) and RECEIVE (word 136) on the volume's own endpoint; host tests
/// use a fake. The transport neither keeps nor logs either buffer.
pub trait Key1 {
    fn exchange(
        &mut self,
        request: &[u8; wire::SIZE],
        reply: &mut [u8; wire::SIZE],
    ) -> Result<(), Status>;
}

/// Non-zero, increasing KEY1 request IDs for one live ingress domain.
/// Keep a single issuer for the domain, including across volume restarts.
pub struct Requests(u64);

impl Requests {
    /// Start a fresh domain with no previous requests.
    pub const fn new() -> Self {
        Self::after(0)
    }

    /// Resume from the trusted issuer's high-water mark, including requests
    /// whose replies were lost. Never restart at zero for a surviving domain.
    pub const fn after(last_issued: u64) -> Self {
        Self(last_issued)
    }

    /// Capture at handoff after the previous issuer has stopped sending.
    pub const fn last_issued(&self) -> u64 {
        self.0
    }

    fn next(&mut self) -> Result<u64, Status> {
        self.0 = self.0.checked_add(1).ok_or(Status::Full)?;
        Ok(self.0)
    }
}

impl Default for Requests {
    fn default() -> Self {
        Self::new()
    }
}

fn key1_status(code: i32) -> Status {
    // Locked or not yet started: refused until unlock, never plaintext.
    if code == keyring_core::Status::NotReady.code() {
        Status::Busy
    } else {
        Status::Access
    }
}

fn status(error: vol::Error) -> Status {
    match error {
        vol::Error::Invalid => Status::Invalid,
        vol::Error::Key1(refused) => key1_status(refused.code()),
        vol::Error::Reply => Status::Protocol,
        vol::Error::Authentication => Status::Corrupt,
        vol::Error::Exhausted => Status::Full,
        vol::Error::Buffer => Status::Range,
    }
}

/// Send `request`, wipe it (a wrap request carries the DEK), return its header.
/// On any error `reply` is wiped too: a transport may have written a RANDOM or
/// UNSEAL reply carrying a plaintext DEK before it failed.
fn exchange(
    key1: &mut impl Key1,
    request: &mut [u8; wire::SIZE],
    reply: &mut [u8; wire::SIZE],
) -> Result<Header, Status> {
    let header = Header::decode(request);
    let result = key1.exchange(request, reply);
    clear_bytes(request);
    match (result, header) {
        (Ok(()), Some(header)) => Ok(header),
        (result, _) => {
            clear_bytes(reply);
            Err(result.err().unwrap_or(Status::Invalid))
        }
    }
}

/// Fresh DEK bytes from KEY1 RANDOM, checked against the request.
fn random_dek(
    key1: &mut impl Key1,
    requests: &mut Requests,
    id: RevisionId,
) -> Result<SealingDek, Status> {
    let mut request =
        wire::random_request(requests.next()?, DEK_BYTES).map_err(|_| Status::Invalid)?;
    let mut prefix = [0u8; wire::RANDOM_PREFIX];
    prefix.copy_from_slice(&request[wire::HEADER..wire::HEADER + wire::RANDOM_PREFIX]);
    let mut reply = [0u8; wire::SIZE];
    let sent = exchange(key1, &mut request, &mut reply)?;
    let result = random_reply(&sent, &prefix, &mut reply, id);
    clear_bytes(&mut reply);
    result
}

fn random_reply(
    sent: &Header,
    prefix: &[u8; wire::RANDOM_PREFIX],
    reply: &mut [u8; wire::SIZE],
    id: RevisionId,
) -> Result<SealingDek, Status> {
    let header = Header::decode(reply).ok_or(Status::Protocol)?;
    if header.op != wire::RANDOM | wire::REPLY || header.request != sent.request {
        return Err(Status::Protocol);
    }
    if header.status != keyring_core::Status::Ok.code() {
        return Err(if header.length == 0 {
            key1_status(header.status)
        } else {
            Status::Protocol
        });
    }
    let body = &mut reply[wire::HEADER..];
    if usize::from(header.length) != wire::RANDOM_PREFIX + DEK_BYTES
        || body[..wire::RANDOM_PREFIX] != prefix[..]
    {
        return Err(Status::Protocol);
    }
    let bytes = &mut body[wire::RANDOM_PREFIX..wire::RANDOM_PREFIX + DEK_BYTES];
    SealingDek::from_random(id, bytes.try_into().map_err(|_| Status::Protocol)?).map_err(status)
}

/// Chunks a sealed revision of `length` plaintext bytes occupies.
pub const fn sealed_chunks(length: usize) -> usize {
    // Even empty content must bind the revision and kind to a nonce and tag.
    if length == 0 {
        1
    } else {
        length.div_ceil(PAYLOAD)
    }
}

fn chunk(kind: RecordKind, schema: u16, index: usize, total: usize) -> Chunk {
    Chunk {
        kind,
        schema,
        index: index as u32,
        length: (total - index * PAYLOAD).min(PAYLOAD) as u32,
        total: total as u64,
    }
}

/// What one sealed object revision is: its identity, wrapping key and record type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub id: RevisionId,
    pub key_index: u8,
    pub kind: RecordKind,
    pub schema: u16,
}

/// Seal one revision into at least `sealed_chunks(plaintext.len()) * CHUNK`
/// bytes, including one full slot for empty input. Each slot contains the
/// chunk's plaintext length plus 40 bytes of overhead, padded with zeros
/// to `CHUNK` bytes. Returns the DEK blob to store with the revision.
/// On any error `out` is wiped and nothing is stored.
pub fn seal_object(
    key1: &mut impl Key1,
    requests: &mut Requests,
    target: &Target,
    plaintext: &[u8],
    out: &mut [u8],
) -> Result<DekBlob, Status> {
    let result = seal_into(key1, requests, target, plaintext, out);
    if result.is_err() {
        clear_bytes(out);
    }
    result
}

fn seal_into(
    key1: &mut impl Key1,
    requests: &mut Requests,
    target: &Target,
    plaintext: &[u8],
    out: &mut [u8],
) -> Result<DekBlob, Status> {
    let chunks = sealed_chunks(plaintext.len());
    if plaintext.len() > MAX_SEALED_LENGTH || out.len() < chunks * CHUNK {
        return Err(Status::Range);
    }
    let mut dek = random_dek(key1, requests, target.id)?;
    for index in 0..chunks {
        let c = chunk(target.kind, target.schema, index, plaintext.len());
        let start = index * PAYLOAD;
        let slot = &mut out[index * CHUNK..(index + 1) * CHUNK];
        slot.fill(0);
        dek.seal(&c, &plaintext[start..start + c.length as usize], slot)
            .map_err(status)?;
    }
    let mut request = dek
        .wrap_request(requests.next()?, target.key_index)
        .map_err(status)?;
    drop(dek);
    let mut reply = [0u8; wire::SIZE];
    let sent = exchange(key1, &mut request, &mut reply)?;
    let sealed = vol::parse_wrap_reply(&sent, &reply).map_err(status);
    clear_bytes(&mut reply);
    Ok(DekBlob {
        key_index: target.key_index,
        sealed: sealed?,
    })
}

/// Open one sealed revision of `length` plaintext bytes stored as chunk slots
/// in `records` (`i * CHUNK`). The blob's key index wins over `target`'s.
/// Plaintext reaches `out` only after every chunk verified; on any error `out`
/// is wiped.
pub fn open_object(
    key1: &mut impl Key1,
    requests: &mut Requests,
    target: &Target,
    blob: &[u8],
    length: usize,
    records: &[u8],
    out: &mut [u8],
) -> Result<usize, Status> {
    let result = open_into(key1, requests, target, blob, length, records, out);
    if result.is_err() {
        clear_bytes(out);
    }
    result
}

fn open_into(
    key1: &mut impl Key1,
    requests: &mut Requests,
    target: &Target,
    blob: &[u8],
    length: usize,
    records: &[u8],
    out: &mut [u8],
) -> Result<usize, Status> {
    let chunks = sealed_chunks(length);
    if length > MAX_SEALED_LENGTH || records.len() < chunks * CHUNK || out.len() < length {
        return Err(Status::Range);
    }
    let blob = DekBlob::decode(blob).map_err(status)?;
    let mut request =
        vol::unwrap_request(&target.id, &blob.sealed, requests.next()?, blob.key_index)
            .map_err(status)?;
    let mut reply = [0u8; wire::SIZE];
    let sent = exchange(key1, &mut request, &mut reply)?;
    let opening = vol::parse_unwrap_reply(target.id, &sent, &reply);
    clear_bytes(&mut reply);
    let opening = opening.map_err(status)?;
    let mut slices: [&[u8]; MAX_CHUNKS] = [&[]; MAX_CHUNKS];
    for (index, slice) in slices.iter_mut().enumerate().take(chunks) {
        let size =
            chunk(target.kind, target.schema, index, length).length as usize + RECORD_OVERHEAD;
        *slice = &records[index * CHUNK..index * CHUNK + size];
    }
    opening
        .open_object(
            target.kind,
            target.schema,
            &slices[..chunks],
            &mut out[..length],
        )
        .map_err(status)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes a DEK-like reply, then fails, as a broken transport might.
    struct Leaky(Result<(), Status>);
    impl Key1 for Leaky {
        fn exchange(
            &mut self,
            _request: &[u8; wire::SIZE],
            reply: &mut [u8; wire::SIZE],
        ) -> Result<(), Status> {
            reply.fill(0xA5);
            self.0
        }
    }

    #[test]
    fn exchange_wipes_request_and_reply_on_every_error() {
        let valid = wire::random_request(1, DEK_BYTES).unwrap();
        // Transport error after writing a reply.
        let (mut request, mut reply) = (valid, [0u8; wire::SIZE]);
        assert_eq!(
            exchange(&mut Leaky(Err(Status::Timeout)), &mut request, &mut reply),
            Err(Status::Timeout)
        );
        assert!(request.iter().chain(reply.iter()).all(|b| *b == 0));
        // Transport success but an undecodable request header.
        let (mut request, mut reply) = ([0xFFu8; wire::SIZE], [0u8; wire::SIZE]);
        assert_eq!(
            exchange(&mut Leaky(Ok(())), &mut request, &mut reply),
            Err(Status::Invalid)
        );
        assert!(request.iter().chain(reply.iter()).all(|b| *b == 0));
        // Success keeps the reply for the parser; the request is still wiped.
        let (mut request, mut reply) = (valid, [0u8; wire::SIZE]);
        assert!(exchange(&mut Leaky(Ok(())), &mut request, &mut reply).is_ok());
        assert!(request.iter().all(|b| *b == 0) && reply.iter().all(|b| *b == 0xA5));
    }
}
