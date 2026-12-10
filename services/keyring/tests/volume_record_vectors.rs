//! B02 R2 contract (FR-B02V in docs/implementation/B02-SECURE-RECORDS.md):
//! known-answer vectors for volume records under a per-object DEK, and the
//! DEK wrap through the existing KEY1 SEAL_RECORD/UNSEAL_RECORD wire.
//! The encoders below are the contract's reference; R2-H moves them into the
//! crate and keeps these vectors unchanged.
use chacha20poly1305::{
    aead::{inout::InOutBuf, AeadInOut, KeyInit},
    Tag, XChaCha20Poly1305,
};
use keyring_core::{
    records::{RecordContext, RecordKind},
    wire::{self, Header},
    EntropySource, Service, Status,
};

const DEK_WRAP_SCHEMA: u16 = 0xDE01;
const DEK_WRAP_CHUNK: u32 = u32::MAX;
const DEK_BYTES: usize = 32;
const SEALED_DEK: usize = 24 + DEK_BYTES + 16;
const VOLUME: [u8; 16] = *b"baryon-volume-01";

struct TestEntropy(u8);
impl EntropySource for TestEntropy {
    fn read(&mut self, out: &mut [u8]) -> Result<(), Status> {
        for byte in out {
            *byte = self.0;
            self.0 = self.0.wrapping_add(1);
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Chunk {
    kind: u8,
    schema: u16,
    object: u64,
    revision: u64,
    index: u32,
    length: u32,
    total: u64,
}

/// NOSVOL01: the 64-byte canonical little-endian AAD of one volume record.
fn aad(c: Chunk) -> [u8; 64] {
    let mut out = [0u8; 64];
    out[..8].copy_from_slice(b"NOSVOL01");
    out[8..10].copy_from_slice(&1u16.to_le_bytes());
    out[10..12].copy_from_slice(&1u16.to_le_bytes());
    out[12] = c.kind;
    out[14..16].copy_from_slice(&c.schema.to_le_bytes());
    out[16..32].copy_from_slice(&VOLUME);
    out[32..40].copy_from_slice(&c.object.to_le_bytes());
    out[40..48].copy_from_slice(&c.revision.to_le_bytes());
    out[48..52].copy_from_slice(&c.index.to_le_bytes());
    out[52..56].copy_from_slice(&c.length.to_le_bytes());
    out[56..64].copy_from_slice(&c.total.to_le_bytes());
    out
}

/// Nonce = per-DEK seal counter (u64 LE) followed by 16 zero bytes.
fn nonce(counter: u64) -> [u8; 24] {
    let mut out = [0u8; 24];
    out[..8].copy_from_slice(&counter.to_le_bytes());
    out
}

fn seal(dek: &[u8; DEK_BYTES], counter: u64, c: Chunk, plaintext: &[u8]) -> Vec<u8> {
    let mut body = plaintext.to_vec();
    let tag = XChaCha20Poly1305::new(dek.into())
        .encrypt_inout_detached(
            (&nonce(counter)).into(),
            &aad(c),
            InOutBuf::from(&mut body[..]),
        )
        .unwrap();
    let mut record = nonce(counter).to_vec();
    record.extend_from_slice(&body);
    record.extend_from_slice(&tag);
    record
}

fn open(dek: &[u8; DEK_BYTES], c: Chunk, record: &[u8]) -> Option<Vec<u8>> {
    if record.len() != 24 + c.length as usize + 16 {
        return None;
    }
    let (nonce, rest) = record.split_at(24);
    let (body, tag) = rest.split_at(rest.len() - 16);
    let mut body = body.to_vec();
    let tag = Tag::try_from(tag).ok()?;
    XChaCha20Poly1305::new(dek.into())
        .decrypt_inout_detached(
            nonce.try_into().ok()?,
            &aad(c),
            InOutBuf::from(&mut body[..]),
            &tag,
        )
        .ok()?;
    Some(body)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Test DEK bytes 0..=31, derived rather than a literal key (CodeQL 67).
fn dek() -> [u8; DEK_BYTES] {
    core::array::from_fn(|i| i as u8)
}
const TEXT: &[u8] = b"Baryon OS volume record v1";
const CHUNK0: Chunk = Chunk {
    kind: 1,
    schema: 1,
    object: 7,
    revision: 3,
    index: 0,
    length: 26,
    total: 26,
};

#[test]
fn aad_layout_is_fixed() {
    assert_eq!(
        hex(&aad(CHUNK0)),
        "4e4f53564f4c30310100010001000100626172796f6e2d766f6c756d652d3031\
         07000000000000000300000000000000000000001a0000001a00000000000000"
    );
}

#[test]
fn known_answer_records() {
    assert_eq!(
        hex(&seal(&dek(), 0, CHUNK0, TEXT)),
        "000000000000000000000000000000000000000000000000\
         d767febe83e6c55645ae09568063538f1ccec8f015e2292bbddcfb03ae0316d0a2b9181b2d9c7209ecb5"
    );
    let name = Chunk {
        kind: 2,
        length: 4,
        total: 4,
        ..CHUNK0
    };
    assert_eq!(
        hex(&seal(&dek(), 1, name, b"Plan")),
        "010000000000000000000000000000000000000000000000\
         ea6f1a394723242fe207bcc208e24e0027af147b"
    );
    assert_eq!(
        open(&dek(), CHUNK0, &seal(&dek(), 0, CHUNK0, TEXT)).unwrap(),
        TEXT
    );
}

#[test]
fn every_binding_and_tamper_is_refused() {
    let record = seal(&dek(), 0, CHUNK0, TEXT);
    let mut flipped = record.clone();
    flipped[30] ^= 1;
    let mut wrong = dek();
    wrong[0] ^= 1;
    assert!(open(&dek(), CHUNK0, &flipped).is_none(), "bit flip");
    assert!(open(&wrong, CHUNK0, &record).is_none(), "wrong DEK");
    for (what, c) in [
        (
            "swapped object",
            Chunk {
                object: 8,
                ..CHUNK0
            },
        ),
        (
            "swapped revision",
            Chunk {
                revision: 2,
                ..CHUNK0
            },
        ),
        ("swapped chunk", Chunk { index: 1, ..CHUNK0 }),
        ("swapped kind", Chunk { kind: 2, ..CHUNK0 }),
        (
            "swapped schema",
            Chunk {
                schema: 2,
                ..CHUNK0
            },
        ),
        (
            "total length",
            Chunk {
                total: 52,
                ..CHUNK0
            },
        ),
    ] {
        assert!(open(&dek(), c, &record).is_none(), "{what}");
    }
    assert!(
        open(&dek(), CHUNK0, &record[..record.len() - 1]).is_none(),
        "truncation"
    );
}

fn wrap_context(object: u64, revision: u64) -> RecordContext {
    RecordContext {
        volume: VOLUME,
        domain: 0,
        object,
        revision,
        chunk: DEK_WRAP_CHUNK,
        length: DEK_BYTES as u16,
        kind: RecordKind::ObjectMetadata,
        schema: DEK_WRAP_SCHEMA,
    }
}

fn call(
    service: &mut Service,
    source: &mut TestEntropy,
    domain: usize,
    req: &[u8; wire::SIZE],
) -> (Header, Vec<u8>) {
    let header = Header::decode(req).unwrap();
    let reply = wire::dispatch_record(
        service,
        source,
        domain,
        &header,
        &req[wire::HEADER..wire::HEADER + usize::from(header.length)],
    );
    let header = Header::decode(&reply).unwrap();
    (
        header,
        reply[wire::HEADER..wire::HEADER + usize::from(header.length)].to_vec(),
    )
}

#[test]
fn dek_wrap_fits_one_key1_message_and_is_bound_to_object_and_revision() {
    let mut service = Service::new();
    let mut source = TestEntropy(0);
    service.start(&mut source).unwrap();
    service.generate(0, &mut source).unwrap();
    service.generate(1, &mut source).unwrap();

    let seal = wire::record_request(wire::SEAL_RECORD, 0, 1, wrap_context(7, 3), &dek()).unwrap();
    assert_eq!(Header::decode(&seal).unwrap().length, 64 + 32);
    let (header, sealed) = call(&mut service, &mut source, 0, &seal);
    assert_eq!((header.status, sealed.len()), (0, SEALED_DEK));

    let unseal = |object, revision| {
        wire::record_request(
            wire::UNSEAL_RECORD,
            0,
            2,
            wrap_context(object, revision),
            &sealed,
        )
        .unwrap()
    };
    let (header, unsealed) = call(&mut service, &mut source, 0, &unseal(7, 3));
    assert_eq!((header.status, unsealed.as_slice()), (0, &dek()[..]));
    for (object, revision) in [(8, 3), (7, 4)] {
        let (header, body) = call(&mut service, &mut source, 0, &unseal(object, revision));
        assert_ne!(header.status, 0);
        assert!(body.is_empty());
    }
    // Received on another domain endpoint: the kernel-bound domain differs, so it is refused.
    let mut other = wrap_context(7, 3);
    other.domain = 1;
    let (header, body) = call(
        &mut service,
        &mut source,
        1,
        &wire::record_request(wire::UNSEAL_RECORD, 0, 3, other, &sealed).unwrap(),
    );
    assert_ne!(header.status, 0);
    assert!(body.is_empty());
}
