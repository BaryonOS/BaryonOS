//! B02 R2 contract (FR-B02V in docs/implementation/B02-SECURE-RECORDS.md):
//! known-answer vectors for volume records under a per-object DEK, and the
//! DEK wrap through the existing KEY1 SEAL_RECORD/UNSEAL_RECORD wire.
//! The encoders below are the contract's independent reference; the tests also
//! check that `keyring_core::volume` reproduces every vector byte for byte.
use chacha20poly1305::{
    aead::{inout::InOutBuf, AeadInOut, KeyInit},
    Tag, XChaCha20Poly1305,
};
use keyring_core::{
    records::{RecordContext, RecordKind},
    volume::{self, DekBlob, Error, OpeningDek, RevisionId, SealedDek, SealingDek},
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
    assert_eq!(volume::aad(&id(CHUNK0), &api(CHUNK0)), Ok(aad(CHUNK0)));
    assert_eq!(
        (volume::DEK_WRAP_SCHEMA, volume::DEK_WRAP_CHUNK),
        (DEK_WRAP_SCHEMA, DEK_WRAP_CHUNK)
    );
    assert_eq!(
        (volume::DEK_BYTES, volume::SEALED_DEK),
        (DEK_BYTES, SEALED_DEK)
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
    // The crate API: a fresh DEK seals with counters 0 and 1, as the vectors do.
    let mut sealing = SealingDek::from_random(id(CHUNK0), &mut dek()).unwrap();
    let mut out = [0u8; 26 + volume::RECORD_OVERHEAD];
    let n = sealing.seal(&api(CHUNK0), TEXT, &mut out).unwrap();
    assert_eq!(&out[..n], &seal(&dek(), 0, CHUNK0, TEXT)[..]);
    let n = sealing.seal(&api(name), b"Plan", &mut out).unwrap();
    assert_eq!(&out[..n], &seal(&dek(), 1, name, b"Plan")[..]);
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

fn raw(
    service: &mut Service,
    source: &mut TestEntropy,
    domain: usize,
    req: &[u8; wire::SIZE],
) -> [u8; wire::SIZE] {
    let header = Header::decode(req).unwrap();
    wire::dispatch_record(
        service,
        source,
        domain,
        &header,
        &req[wire::HEADER..wire::HEADER + usize::from(header.length)],
    )
}

fn call(
    service: &mut Service,
    source: &mut TestEntropy,
    domain: usize,
    req: &[u8; wire::SIZE],
) -> (Header, Vec<u8>) {
    let reply = raw(service, source, domain, req);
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

// ---- R2-H: the same contract through `keyring_core::volume` ----

fn id(c: Chunk) -> RevisionId {
    RevisionId {
        volume: VOLUME,
        domain: 0,
        object: c.object,
        revision: c.revision,
    }
}

fn api(c: Chunk) -> volume::Chunk {
    volume::Chunk {
        kind: RecordKind::from_code(c.kind).unwrap(),
        schema: c.schema,
        index: c.index,
        length: c.length,
        total: c.total,
    }
}

fn started() -> (Service, TestEntropy) {
    let mut service = Service::new();
    let mut source = TestEntropy(0);
    service.start(&mut source).unwrap();
    service.generate(0, &mut source).unwrap();
    service.generate(1, &mut source).unwrap();
    (service, source)
}

/// Wrap `key` for `rev` and unwrap it again through the real domain-0 KEY1 dispatch.
fn opening(
    service: &mut Service,
    source: &mut TestEntropy,
    rev: RevisionId,
    mut key: [u8; DEK_BYTES],
) -> OpeningDek {
    let request = SealingDek::from_random(rev, &mut key)
        .unwrap()
        .wrap_request(1, 0)
        .unwrap();
    let reply = raw(service, source, 0, &request);
    let sealed = volume::parse_wrap_reply(&Header::decode(&request[..]).unwrap(), &reply).unwrap();
    let request = volume::unwrap_request(&rev, &sealed, 2, 0).unwrap();
    let reply = raw(service, source, 0, &request);
    volume::parse_unwrap_reply(rev, &Header::decode(&request).unwrap(), &reply).unwrap()
}

/// Open into a pre-filled buffer and require it to be fully wiped on refusal.
fn refused(
    dek: &OpeningDek,
    kind: RecordKind,
    schema: u16,
    records: &[&[u8]],
    capacity: usize,
) -> Result<usize, Error> {
    let mut out = vec![0xaa; capacity];
    let result = dek.open_object(kind, schema, records, &mut out);
    assert!(result.is_err());
    assert!(out.iter().all(|byte| *byte == 0), "output not wiped");
    result
}

#[test]
fn api_refuses_every_binding_and_tamper_and_wipes_the_output() {
    let (mut service, mut source) = started();
    let record = seal(&dek(), 0, CHUNK0, TEXT);
    let r: &[u8] = &record;
    let content = RecordKind::Content;
    let good = opening(&mut service, &mut source, id(CHUNK0), dek());
    let mut out = [0xaa; 64];
    assert_eq!(good.open_object(content, 1, &[r], &mut out), Ok(26));
    assert_eq!(&out[..26], TEXT);

    let mut flipped = record.clone();
    flipped[30] ^= 1;
    let mut wrong = dek();
    wrong[0] ^= 1;
    let wrong = opening(&mut service, &mut source, id(CHUNK0), wrong);
    let object = opening(
        &mut service,
        &mut source,
        id(Chunk {
            object: 8,
            ..CHUNK0
        }),
        dek(),
    );
    let revision = opening(
        &mut service,
        &mut source,
        id(Chunk {
            revision: 2,
            ..CHUNK0
        }),
        dek(),
    );
    let auth = Err(Error::Authentication);
    assert_eq!(
        refused(&good, content, 1, &[&flipped], 64),
        auth,
        "bit flip"
    );
    assert_eq!(refused(&wrong, content, 1, &[r], 64), auth, "wrong DEK");
    assert_eq!(refused(&object, content, 1, &[r], 64), auth, "object");
    assert_eq!(refused(&revision, content, 1, &[r], 64), auth, "revision");
    assert_eq!(refused(&good, RecordKind::Name, 1, &[r], 64), auth, "kind");
    assert_eq!(refused(&good, content, 2, &[r], 64), auth, "schema");
    assert_eq!(
        refused(&good, content, 1, &[r, r], 64),
        auth,
        "total length"
    );
    assert_eq!(
        refused(&good, content, 1, &[&r[..r.len() - 1]], 64),
        auth,
        "truncation"
    );
    let invalid = Err(Error::Invalid);
    assert_eq!(refused(&good, content, 0, &[r], 64), invalid, "schema 0");
    assert_eq!(refused(&good, content, 1, &[], 64), invalid, "no chunks");
    assert_eq!(
        refused(&good, content, 1, &[&r[..39]], 64),
        invalid,
        "short"
    );
    assert_eq!(
        refused(&good, content, 1, &[r], 25),
        Err(Error::Buffer),
        "small output"
    );
}

#[test]
fn api_chunks_open_only_complete_and_in_index_order() {
    let (mut service, mut source) = started();
    let rev = id(CHUNK0);
    let mut sealing = SealingDek::from_random(rev, &mut dek()).unwrap();
    let parts: [&[u8]; 3] = [b"Baryon OS ", b"volume ", b"record v1"];
    let mut records = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        let chunk = volume::Chunk {
            index: index as u32,
            length: part.len() as u32,
            ..api(CHUNK0)
        };
        let mut out = vec![0; part.len() + volume::RECORD_OVERHEAD];
        assert_eq!(sealing.seal(&chunk, part, &mut out), Ok(out.len()));
        // The nonce is the per-DEK seal counter.
        assert_eq!(out[..24], nonce(index as u64));
        records.push(out);
    }
    let [a, b, c] = [&records[0][..], &records[1][..], &records[2][..]];
    let reader = opening(&mut service, &mut source, rev, dek());
    let content = RecordKind::Content;
    let mut out = [0xaa; 32];
    assert_eq!(reader.open_object(content, 1, &[a, b, c], &mut out), Ok(26));
    assert_eq!(&out[..26], TEXT);

    let auth = Err(Error::Authentication);
    assert_eq!(refused(&reader, content, 1, &[b, a, c], 32), auth, "swap");
    assert_eq!(refused(&reader, content, 1, &[a, b], 32), auth, "missing");
    assert_eq!(
        refused(&reader, content, 1, &[a, b, c, c], 64),
        auth,
        "extra"
    );
    let mut last = records[2].clone();
    last[30] ^= 1;
    // The earlier chunks verify and decrypt first; their plaintext is wiped too.
    assert_eq!(
        refused(&reader, content, 1, &[a, b, &last], 32),
        auth,
        "late"
    );
}

#[test]
fn api_seal_refusals_consume_no_counter() {
    let rev = id(CHUNK0);
    let mut zero = [0u8; DEK_BYTES];
    assert!(matches!(
        SealingDek::from_random(rev, &mut zero),
        Err(Error::Invalid)
    ));
    let mut invalid = dek();
    assert!(matches!(
        SealingDek::from_random(RevisionId { domain: 2, ..rev }, &mut invalid),
        Err(Error::Invalid)
    ));
    assert_eq!(invalid, zero);
    let mut valid = dek();
    let mut sealing = SealingDek::from_random(rev, &mut valid).unwrap();
    assert_eq!(valid, zero);
    let mut out = [0x55; 26 + volume::RECORD_OVERHEAD];
    let chunk = api(CHUNK0);
    for (what, c, text, size, expected) in [
        ("length", chunk, &TEXT[..25], out.len(), Error::Invalid),
        ("buffer", chunk, TEXT, out.len() - 1, Error::Buffer),
        (
            "reserved index",
            volume::Chunk {
                index: u32::MAX,
                ..chunk
            },
            TEXT,
            out.len(),
            Error::Invalid,
        ),
        (
            "schema 0",
            volume::Chunk { schema: 0, ..chunk },
            TEXT,
            out.len(),
            Error::Invalid,
        ),
        (
            "length above total",
            volume::Chunk { total: 25, ..chunk },
            TEXT,
            out.len(),
            Error::Invalid,
        ),
    ] {
        assert_eq!(
            sealing.seal(&c, text, &mut out[..size]),
            Err(expected),
            "{what}"
        );
        assert!(
            out.iter().all(|byte| *byte == 0x55),
            "{what}: output changed"
        );
    }
    // Still counter 0: the first accepted seal reproduces the known answer.
    let n = sealing.seal(&chunk, TEXT, &mut out).unwrap();
    assert_eq!(&out[..n], &seal(&dek(), 0, CHUNK0, TEXT)[..]);
}

#[test]
fn api_dek_blob_round_trip_and_refusals() {
    let blob = DekBlob {
        key_index: 5,
        sealed: SealedDek::from_bytes(core::array::from_fn(|i| i as u8)),
    };
    let bytes = blob.encode();
    assert_eq!(bytes.len(), volume::DEK_BLOB);
    assert_eq!(hex(&bytes[..16]), "4e4f5344454b30310100010005000000");
    assert_eq!(&bytes[16..], blob.sealed.as_bytes());
    assert_eq!(DekBlob::decode(&bytes), Ok(blob));
    assert_eq!(DekBlob::decode(&bytes[..87]), Err(Error::Invalid), "short");
    assert_eq!(
        DekBlob::decode(&[&bytes[..], &[0]].concat()),
        Err(Error::Invalid),
        "long"
    );
    for at in [0, 7, 8, 9, 10, 11, 13, 14, 15] {
        let mut bad = bytes;
        bad[at] ^= 1;
        assert_eq!(DekBlob::decode(&bad), Err(Error::Invalid), "byte {at}");
    }
}

#[test]
fn api_dek_wrap_uses_the_reference_wire_and_refuses_bad_replies() {
    let (mut service, mut source) = started();
    let rev = id(CHUNK0);
    let sealing = SealingDek::from_random(rev, &mut dek()).unwrap();
    let request = sealing.wrap_request(1, 0).unwrap();
    fn require_wipe_on_drop(_: &impl zeroize::ZeroizeOnDrop) {}
    require_wipe_on_drop(&request);
    assert!(
        *request
            == wire::record_request(wire::SEAL_RECORD, 0, 1, wrap_context(7, 3), &dek()).unwrap()
    );
    let header = Header::decode(&request[..]).unwrap();
    let reply = raw(&mut service, &mut source, 0, &request);
    let sealed = volume::parse_wrap_reply(&header, &reply).unwrap();

    let edited = |at: usize, value: u8| {
        let mut bytes = reply;
        bytes[at] = value;
        bytes
    };
    let body = &reply[wire::HEADER..wire::HEADER + SEALED_DEK];
    let refusals = [
        (
            "request id",
            Header {
                request: 9,
                ..header
            },
            reply,
        ),
        (
            "request op",
            Header {
                op: wire::UNSEAL_RECORD,
                ..header
            },
            reply,
        ),
        ("no reply bit", header, edited(0, wire::SEAL_RECORD)),
        (
            "other op",
            header,
            edited(0, wire::UNSEAL_RECORD | wire::REPLY),
        ),
        ("key index", header, edited(1, 1)),
        ("non-canonical", header, edited(wire::SIZE - 1, 1)),
        (
            "short",
            header,
            wire::reply(&header, Status::Ok, &body[..SEALED_DEK - 1]),
        ),
        (
            "long",
            header,
            wire::reply(&header, Status::Ok, &[body, &[0]].concat()),
        ),
        (
            "refusal with a body",
            header,
            wire::message(
                Header {
                    op: header.op | wire::REPLY,
                    length: SEALED_DEK as u16,
                    status: Status::Auth.code(),
                    ..header
                },
                body,
            )
            .unwrap(),
        ),
    ];
    for (what, request, reply) in refusals {
        assert_eq!(
            volume::parse_wrap_reply(&request, &reply),
            Err(Error::Reply),
            "{what}"
        );
    }
    assert_eq!(
        volume::parse_wrap_reply(&header, &wire::reply(&header, Status::Revoked, &[])),
        Err(Error::Key1(Status::Revoked))
    );

    let unwrap = volume::unwrap_request(&rev, &sealed, 2, 0).unwrap();
    assert_eq!(
        unwrap,
        wire::record_request(
            wire::UNSEAL_RECORD,
            0,
            2,
            wrap_context(7, 3),
            sealed.as_bytes()
        )
        .unwrap()
    );
    let unwrap_header = Header::decode(&unwrap).unwrap();
    assert_eq!(unwrap_header.length, 64 + 72);
    let unwrap_reply = raw(&mut service, &mut source, 0, &unwrap);
    let reader = volume::parse_unwrap_reply(rev, &unwrap_header, &unwrap_reply).unwrap();
    let record = seal(&dek(), 0, CHUNK0, TEXT);
    let mut out = [0u8; 26];
    assert_eq!(
        reader.open_object(RecordKind::Content, 1, &[&record], &mut out),
        Ok(26)
    );
    assert_eq!(&out, TEXT);

    let unwrap_err = |rev, request: &Header, reply: &[u8; wire::SIZE]| {
        volume::parse_unwrap_reply(rev, request, reply).err()
    };
    assert_eq!(
        unwrap_err(rev, &header, &reply),
        Some(Error::Reply),
        "wrap reply"
    );
    let empty_key = wire::reply(&unwrap_header, Status::Ok, &[0; DEK_BYTES]);
    assert_eq!(
        unwrap_err(rev, &unwrap_header, &empty_key),
        Some(Error::Reply),
        "zero DEK"
    );
    let long_body = &unwrap_reply[wire::HEADER..wire::HEADER + DEK_BYTES + 1];
    assert_eq!(
        unwrap_err(
            rev,
            &unwrap_header,
            &wire::reply(&unwrap_header, Status::Ok, long_body)
        ),
        Some(Error::Reply),
        "length"
    );
    // KEY1 authenticates object and revision, and refuses another domain endpoint.
    for (other, domain, request_id) in [
        (RevisionId { object: 8, ..rev }, 0, 3),
        (RevisionId { revision: 4, ..rev }, 0, 4),
        (RevisionId { domain: 1, ..rev }, 1, 5),
    ] {
        let request = volume::unwrap_request(&other, &sealed, request_id, 0).unwrap();
        let reply = raw(&mut service, &mut source, domain, &request);
        assert_eq!(
            unwrap_err(other, &Header::decode(&request).unwrap(), &reply),
            Some(Error::Key1(Status::Auth)),
            "{other:?}"
        );
    }
}
