use baryon_format::*;
use chacha20poly1305::{
    aead::{Aead, KeyInit},
    ChaCha20Poly1305, Nonce,
};
use std::{
    io::Read,
    mem::{align_of, size_of},
};
#[repr(align(64))]
struct Aligned([u8; MAX_BYTES]);
fn write<'a>(out: &'a mut [u8], parts: &[Part<'_>]) -> &'a [u8] {
    Writer::write(out, Profile::PublicBase, 1, parts).unwrap()
}
fn seal() -> (ChaCha20Poly1305, Vec<u8>) {
    let mut random = std::fs::File::open("/dev/urandom").unwrap();
    let mut key = Zeroizing::new([0u8; 32]);
    random.read_exact(&mut *key).unwrap();
    let cipher = ChaCha20Poly1305::new_from_slice(&key[..]).unwrap();
    let mut n = [0; 12];
    random.read_exact(&mut n).unwrap();
    let mut stored = n.to_vec();
    stored.extend(
        cipher
            .encrypt(&Nonce::from(n), b"Fixed private example".as_ref())
            .unwrap(),
    );
    (cipher, stored)
}
struct Local(ChaCha20Poly1305);
impl Decryptable for Local {
    fn open_into(&mut self, ordinal: u32, sealed: &[u8], out: &mut [u8]) -> Result<usize, Error> {
        if ordinal != 2 || sealed.len() <= 28 {
            return Err(Error::Denied);
        }
        let nonce: [u8; 12] = sealed[..12].try_into().unwrap();
        let data = Zeroizing::new(
            self.0
                .decrypt(&Nonce::from(nonce), &sealed[12..])
                .map_err(|_| Error::Denied)?,
        );
        out.get_mut(..data.len())
            .ok_or(Error::Bounds)?
            .copy_from_slice(&data);
        Ok(data.len())
    }
}
#[test]
fn exact_layout() {
    for pair in [
        (size_of::<SuperHeader>(), align_of::<SuperHeader>()),
        (size_of::<ChunkDirectory>(), align_of::<ChunkDirectory>()),
        (size_of::<ChunkEntry>(), align_of::<ChunkEntry>()),
    ] {
        assert_eq!(pair, (64, 64))
    }
    let mut dst = Aligned([0; MAX_BYTES]);
    let raw = write(
        &mut dst.0,
        &[Part::new(ChunkType::BasePayload, b"Count: 26 units.\n")],
    );
    let r = Reader::open(raw).unwrap();
    assert_eq!(r.aligned_entries().unwrap().len(), 1);
    assert_eq!(r.base().unwrap().as_ptr(), raw[192..].as_ptr());
    let mut other = Aligned([0; MAX_BYTES]);
    other.0[1..=raw.len()].copy_from_slice(raw);
    let r = Reader::open(&other.0[1..=raw.len()]).unwrap();
    assert!(r.aligned_entries().is_none());
    assert_eq!(r.base().unwrap(), "Count: 26 units.\n");
}
#[test]
fn minimal_round_trip() {
    let mut a = [0u8; 512];
    let mut b = [255; 512];
    let parts = [Part::new(ChunkType::BasePayload, "Café\n".as_bytes())];
    let one = write(&mut a, &parts);
    let two = write(&mut b, &parts);
    assert_eq!(one, two);
    assert_eq!(Reader::open(one).unwrap().base().unwrap(), "Café\n");
    let mut tiny = [0xaa; 192];
    assert_eq!(
        Writer::write(&mut tiny, Profile::PublicBase, 0, &parts),
        Err(Error::Bounds)
    );
    assert_eq!(tiny, [0xaa; 192]);
    for data in [&b""[..], &[255], &[0x1b]] {
        assert!(Writer::write(&mut tiny, Profile::PublicBase, 1, &[Part { id: 1, data }]).is_err());
        assert_eq!(tiny, [0xaa; 192]);
    }
}
#[test]
fn mixed_round_trip() {
    let (cipher, encrypted) = seal();
    let mut dst = Aligned([0; MAX_BYTES]);
    let reference = blake3::hash(b"approved image");
    let parts = [
        Part::new(ChunkType::BasePayload, b"Field briefing\n"),
        Part::new(ChunkType::CdcHistory, b"proposal 2"),
        Part::new(ChunkType::ZeroTrustCrypto, &encrypted),
        Part::new(ChunkType::HolographicParity, b"parity fixture"),
        Part::new(ChunkType::SemanticIndex, &[1, 2, 3, 4]),
        Part::new(ChunkType::MetabolicHints, b"sequential"),
        Part::new(ChunkType::LivePointer, reference.as_bytes()),
        Part::new(ChunkType::Dataset, b"count\n26\n"),
        Part::new(ChunkType::Layout, b"page 1"),
        Part {
            id: 0x7fff,
            data: b"optional",
        },
    ];
    let raw = write(&mut dst.0, &parts);
    let r = Reader::open(raw).unwrap();
    assert_eq!(r.count(), 10);
    assert_eq!(r.schema(), 1);
    assert_eq!(r.base().unwrap(), "Field briefing\n");
    let mut input = raw[..128 + 64 * r.count()].to_vec();
    input[32..64].fill(0);
    assert_eq!(blake3::hash(&input).as_bytes(), &raw[32..64]);
    for (i, p) in parts.iter().enumerate() {
        let q = r.part(i).unwrap();
        assert_eq!((p.id, p.data), (q.id, q.data));
        assert_eq!((q.data.as_ptr() as usize) % 64, 0);
        assert_eq!(
            &raw[160 + i * 64..192 + i * 64],
            blake3::hash(q.data).as_bytes()
        );
    }
    let mut key = Local(cipher);
    let ok = with_plaintext::<64, _>(&mut key, 2, r.part(2).unwrap().data, |s| {
        s == b"Fixed private example"
    });
    assert_eq!(ok, Ok(true));
    assert_eq!(
        with_plaintext::<64, _>(&mut key, 1, &encrypted, |_| ()),
        Err(Error::Denied)
    );
    assert!(r.part(usize::MAX).is_err());
    let mut copy = [0u8; 2048];
    let same: Vec<_> = (0..r.count()).map(|i| r.part(i).unwrap()).collect();
    assert_eq!(write(&mut copy, &same), raw);
}
#[test]
fn locked_no_plaintext() {
    let (_, bytes) = seal();
    let mut out = [0u8; 512];
    let raw = Writer::write(
        &mut out,
        Profile::Locked,
        0,
        &[Part {
            id: 3,
            data: &bytes,
        }],
    )
    .unwrap();
    assert_eq!(Reader::open(raw).unwrap().base(), Err(Error::Locked));
    assert!(Writer::write(
        &mut out,
        Profile::Locked,
        0,
        &[Part {
            id: 1,
            data: b"preview"
        }]
    )
    .is_err());
}
fn recalc(b: &mut [u8]) {
    b[32..64].fill(0);
    let hash = blake3::hash(&b[..256]);
    b[32..64].copy_from_slice(hash.as_bytes());
}
#[test]
fn reject_invalid() {
    let mut dst = [0; 512];
    let raw = write(
        &mut dst,
        &[
            Part { id: 1, data: b"hi" },
            Part {
                id: 0x4484,
                data: b"extra",
            },
        ],
    );
    for i in 0..raw.len() {
        assert!(Reader::open(&raw[..i]).is_err())
    }
    for i in 0..raw.len() {
        let mut bad = raw.to_vec();
        bad[i] ^= 1;
        assert!(Reader::open(&bad).is_err(), "mutation at {i}");
    }
    for (i, value) in [
        (0, 0),
        (8, 9),
        (10, 9),
        (12, 4),
        (28, 1),
        (72, 255),
        (76, 1),
        (192, 1),
        (194, 1),
        (196, 0),
        (200, 0),
        (208, 0),
        (258, 1),
    ] {
        let mut bad = raw.to_vec();
        bad[i] = value;
        if i == 192 {
            bad[193] = 0;
        }
        recalc(&mut bad);
        assert!(Reader::open(&bad).is_err(), "field {i}");
    }
    for i in [136, 144, 200, 208] {
        let mut bad = raw.to_vec();
        bad[i..i + 8].fill(255);
        recalc(&mut bad);
        assert!(Reader::open(&bad).is_err());
    }
    let mut bad = raw.to_vec();
    bad[320] ^= 1;
    let selected = Reader::indexed(&bad).unwrap();
    assert_eq!(selected.base(), Ok("hi"));
    assert!(matches!(
        selected.part(1),
        Err(Error::Integrity {
            entry_index: 1,
            chunk_type: 0x4484
        })
    ));
    assert!(Reader::open(&bad).is_err());
}
#[test]
fn scope_and_stale_reference() {
    struct Authorised([u8; 32]);
    impl LivePointer for Authorised {
        fn approved_revision(&self, digest: &[u8; 32]) -> Result<u64, Error> {
            if digest == &self.0 {
                Ok(7)
            } else {
                Err(Error::Denied)
            }
        }
    }
    let local = Authorised(*blake3::hash(b"v7").as_bytes());
    assert_eq!(
        local.approved_revision(blake3::hash(b"v8").as_bytes()),
        Err(Error::Denied)
    );
    assert_eq!(
        local.approved_revision(blake3::hash(b"v7").as_bytes()),
        Ok(7)
    );
}

#[test]
fn editions_reopen() {
    let plain = include_bytes!("../fixtures/editions/count.byuf");
    let mixed = include_bytes!("../fixtures/editions/briefing.byuf");
    let private = include_bytes!("../fixtures/editions/locked.byuf");
    let minimal = Reader::open(plain).unwrap();
    let r = Reader::open(mixed).unwrap();
    assert_eq!(r.base(), minimal.base());
    assert_eq!(r.count(), 9);
    for i in 0..7 {
        assert_eq!(r.part(i).unwrap().id, (i + 1) as u16);
    }
    assert_eq!(r.part(6).unwrap().data, blake3::hash(plain).as_bytes());
    assert_eq!(Reader::open(private).unwrap().base(), Err(Error::Locked));
    let table = r.part(7).unwrap().data;
    assert_eq!(table, b"0012001400260002");
    let parity = r.part(3).unwrap().data;
    for lost in 0..4 {
        let mut block = parity.to_vec();
        for (i, p) in table.as_chunks::<4>().0.iter().enumerate() {
            if i != lost {
                for j in 0..4 {
                    block[j] ^= p[j];
                }
            }
        }
        assert_eq!(block, &table[lost * 4..lost * 4 + 4]);
    }
    assert!(ChunkType::from_id(0xfefe).is_none());
    assert_eq!(EXTENSION, "byuf");
}

#[test]
fn data_only_boundary() {
    let mut dst = [0; 512];
    let mut parts = [
        Part::new(ChunkType::BasePayload, b"notice"),
        Part {
            id: 0x1000,
            data: b"extra",
        },
    ];
    let raw = write(&mut dst, &parts);
    for magic in [b"BYKF\0\x01\0\0", b"\x7fELF\x02\x01\x01\0"] {
        let mut other = raw.to_vec();
        other[..8].copy_from_slice(magic);
        recalc(&mut other);
        let error = Reader::indexed(&other).err().unwrap();
        println!("prefix {:02x?} -> {error:?}", &magic[..4]);
        assert_eq!(error, Error::InvalidMagic);
        assert!(matches!(
            Reader::open(&other[..64]),
            Err(Error::InvalidMagic)
        ));
    }
    for id in [0x1001_u16, 0x1002, 0x1003, 0x8000, 0x8484, 0xc001, 0xffff] {
        let mut other = raw.to_vec();
        other[192..194].copy_from_slice(&id.to_le_bytes());
        recalc(&mut other);
        let error = Reader::indexed(&other).err().unwrap();
        println!("optional type {id:#06x} -> {error:?}");
        assert_eq!(
            error,
            Error::ForbiddenChunkType {
                entry_index: 1,
                chunk_type: id
            }
        );
        let mut out = [0xaa; 512];
        parts[1].id = id;
        assert_eq!(
            Writer::write(&mut out, Profile::PublicBase, 1, &parts),
            Err(error)
        );
        assert_eq!(out, [0xaa; 512]);
        other[256] = 0xff;
        assert_eq!(Reader::open(&other).err(), Some(error));
    }
    assert!(matches!(Reader::indexed(&raw[..7]), Err(Error::Bounds)));
    for (offset, expected) in [
        (8, Error::UnsupportedVersion { major: 0, minor: 0 }),
        (64, Error::InvalidMagic),
        (32, Error::HeaderChecksumMismatch),
    ] {
        let mut bad = raw.to_vec();
        bad[offset] ^= 1;
        let error = Reader::indexed(&bad).err().unwrap();
        println!("modified byte {offset} -> {error:?}");
        assert_eq!(error, expected);
    }
}

#[test]
fn directory_before_payload() {
    let mut dst = [0; MAX_BYTES];
    let parts = [
        Part::new(ChunkType::BasePayload, b"ok"),
        Part {
            id: 0x1004,
            data: b"data",
        },
    ];
    let mut raw = write(&mut dst, &parts).to_vec();
    let entry_index = 1;
    let chunk_type = 0x1004;
    raw[256] = 0xff;
    assert_eq!(
        Reader::indexed(&raw).err(),
        Some(Error::Integrity {
            entry_index: 0,
            chunk_type: 1
        })
    );
    let digest = blake3::hash(&raw[256..258]);
    raw[160..192].copy_from_slice(digest.as_bytes());
    recalc(&mut raw);
    assert_eq!(
        Reader::indexed(&raw).err(),
        Some(Error::InvalidEntry {
            entry_index: 0,
            chunk_type: 1
        })
    );
    for (field, value, expected) in [
        (
            200,
            256_u64,
            Error::OutOfOrderOrOverlap {
                entry_index,
                chunk_type,
            },
        ),
        (
            200,
            319,
            Error::MisalignedChunk {
                entry_index,
                chunk_type,
            },
        ),
        (
            200,
            128,
            Error::ChunkOutOfBounds {
                entry_index,
                chunk_type,
            },
        ),
        (
            208,
            u64::MAX,
            Error::ChunkOutOfBounds {
                entry_index,
                chunk_type,
            },
        ),
        (
            208,
            5,
            Error::ChunkOutOfBounds {
                entry_index,
                chunk_type,
            },
        ),
    ] {
        let mut bad = raw.clone();
        bad[field..field + 8].copy_from_slice(&value.to_le_bytes());
        recalc(&mut bad);
        let error = Reader::open(&bad).err().unwrap();
        println!("entry {entry_index} field {field} value {value} -> {error:?}");
        assert_eq!(error, expected);
    }
    for id in [0u16, 8, 0xfff] {
        raw[192..194].copy_from_slice(&id.to_le_bytes());
        recalc(&mut raw);
        assert_eq!(
            Reader::indexed(&raw).err(),
            Some(Error::UnknownCoreType {
                entry_index,
                chunk_type: id
            })
        );
    }
    let mut many = [const {
        Part {
            id: 0x1004,
            data: b"x",
        }
    }; 64];
    many[0] = Part::new(ChunkType::BasePayload, b"ok");
    let mut full = write(&mut dst, &many).to_vec();
    assert_eq!(Reader::open(&full).unwrap().count(), 64);
    let last = 128 + 63 * 64;
    full[last..last + 2].copy_from_slice(&0x8000_u16.to_le_bytes());
    full[32..64].fill(0);
    let hash = blake3::hash(&full[..last + 64]);
    full[32..64].copy_from_slice(hash.as_bytes());
    full[last + 64] = 0xff;
    let error = Reader::open(&full).err().unwrap();
    println!("full directory -> {error:?}");
    assert_eq!(
        error,
        Error::ForbiddenChunkType {
            entry_index: 63,
            chunk_type: 0x8000
        }
    );
}
