//! The transfer file is untrusted, and a sender who holds the key can authenticate
//! malformed content. Neither may cause a panic or silently different content.
use super::*;
use crate::tests::{portable, Ram};

const PARTS: [(u16, &[u8]); 3] = [
    (INDEX, b"dune\tfield notes\n"),
    (TABLE, b"1234"),
    (0x1004, b"other"),
];

/// Small deterministic generator, so that a failure can be reproduced.
struct Rng(u64);
impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// Fully check a file and return every part.
fn load(s: &mut Ram, key: &Secret) -> Result<Vec<Bytes>> {
    let snapshot = Snapshot::open(s, key, None)?;
    let parts: Result<Vec<_>> = PARTS
        .iter()
        .map(|(kind, _)| snapshot.read(s, *kind, 0))
        .collect();
    snapshot.verify(s)?;
    parts
}

#[derive(Clone, Default)]
struct Part {
    kind: u16,
    encoding: u8,
    plain: usize,
    payload: Vec<u8>,
    /// Unused bytes placed before the record.
    gap: usize,
    /// Written into the last byte of the record's final sector.
    pad: u8,
}
fn raw(kind: u16, data: &[u8]) -> Part {
    Part {
        kind,
        plain: data.len(),
        payload: data.to_vec(),
        ..Default::default()
    }
}

/// Write a file as a key holder with a modified writer. Bit flips in the manifest or
/// footer happen before authentication, so all tags, digests and parity are valid.
fn forge(
    parts: &[Part],
    manifest_flip: Option<(usize, u8)>,
    footer_flip: Option<(usize, u8)>,
) -> (Ram, Secret) {
    let psk = Secret::new(hash(b"public fixture for hostile senders"));
    let mut serial = 0u8;
    let mut random = |b: &mut [u8]| {
        serial += 1;
        b.fill(serial);
        Ok(())
    };
    let mut ring = Ring {
        random: Some(&mut random),
        wrapping: root_key(&psk),
        head: None,
    };
    let id = [9; 16];
    let env = ring.wrap_new(&id).unwrap();
    let mut file = vec![0; PAGE];
    file[..8].copy_from_slice(MAGIC);
    file[8..12].copy_from_slice(b"PRV1");
    file[13] = 1;
    file[16..32].copy_from_slice(&id);
    file[32..104].copy_from_slice(&env[0]);
    let header = hash(&file);
    let mut rows = Vec::new();
    for part in parts {
        file.resize(file.len() + part.gap, 0x55);
        let mut r = Row([0; ROW]);
        r.0[..2].copy_from_slice(&part.kind.to_le_bytes());
        r.0[2] = part.encoding;
        r.0[8..12].copy_from_slice(&(part.plain as u32).to_le_bytes());
        r.0[12..16].copy_from_slice(&(part.payload.len() as u32 + 28).to_le_bytes());
        r.0[16] = 1;
        r.0[24..32].copy_from_slice(&(file.len() as u64).to_le_bytes());
        let mut aad = [0; 64];
        aad[..32].copy_from_slice(&header);
        aad[32..].copy_from_slice(&r.0[..32]);
        let key = ring.key(&id, &env, domain(part.kind)).unwrap();
        let mut d = encrypt(&key, &mut ring, &aad, &part.payload, false).unwrap();
        *d.last_mut().unwrap() ^= part.pad;
        r.0[32..].copy_from_slice(&hash(&d));
        file.extend_from_slice(&d);
        rows.push(r);
    }
    let mut m = manifest(&rows);
    if let Some((at, bit)) = manifest_flip {
        m[at] ^= bit;
    }
    let mut f = [0u8; PAGE];
    f[..8].copy_from_slice(b"BYUFCMT1");
    f[8..40].copy_from_slice(&header);
    f[40] = 1;
    f[48..56].copy_from_slice(&P.to_le_bytes());
    f[88..96].copy_from_slice(&(file.len() as u64).to_le_bytes());
    f[96..100].copy_from_slice(&(m.len() as u32 + 28).to_le_bytes());
    if let Some((at, bit)) = footer_flip.filter(|x| x.0 < 104) {
        f[at] ^= bit;
    }
    let key = ring.key(&id, &env, Domain::Metadata).unwrap();
    let d = encrypt(&key, &mut ring, &f[..104], &m, false).unwrap();
    file.extend_from_slice(&d);
    f[104..136].copy_from_slice(&hash(&d));
    f[136..168].copy_from_slice(&hash(&file[PAGE..]));
    if let Some((at, bit)) = footer_flip.filter(|x| x.0 >= 104) {
        f[at] ^= bit;
    }
    file.extend_from_slice(&f);
    let head = Head {
        revision: 1,
        end: file.len() as u64,
        root: hash(&f),
    };
    let mut s = Ram(file);
    Snapshot::seal(&mut s, &psk, &mut ring, head).unwrap();
    (s, psk)
}
fn honest() -> Vec<Part> {
    PARTS.iter().map(|(kind, data)| raw(*kind, data)).collect()
}
/// Read the only part of a forged file.
fn single(part: Part) -> Result<Bytes> {
    let kind = part.kind;
    let (mut s, key) = forge(&[part], None, None);
    let snapshot = Snapshot::open(&mut s, &key, None)?;
    snapshot.verify(&mut s)?;
    snapshot.read(&mut s, kind, 0)
}

#[test]
fn every_changed_byte_is_detected_and_never_returns_other_content() {
    let (source, key) = portable();
    for at in 0..source.0.len() {
        let mut bad = Ram(source.0.clone());
        bad.0[at] ^= 1 << (at % 8);
        // A partial read may ignore unrelated damage, but not return different bytes.
        if let Ok(snapshot) = Snapshot::open(&mut bad, &key, None) {
            for (kind, data) in PARTS {
                if let Ok(d) = snapshot.read(&mut bad, kind, 0) {
                    assert_eq!(&**d, data, "byte {at}");
                }
            }
            assert!(snapshot.verify(&mut bad).is_err(), "byte {at}");
        }
    }
}
#[test]
fn every_other_length_is_rejected() {
    let (source, key) = portable();
    let n = source.0.len();
    for len in (0..n).chain([n + 1, n + PAGE, 2 * n, 3 * n]) {
        let mut bad = Ram(source.0.clone());
        bad.0.resize(len, 0);
        assert!(load(&mut bad, &key).is_err(), "length {len}");
        assert!(
            Snapshot::repair(&mut bad, &mut Ram::default(), &key, None).is_err(),
            "length {len}"
        );
    }
}
#[test]
fn scattered_damage_is_repaired_exactly_or_rejected() {
    let (source, key) = portable();
    let mut rng = Rng(0x4259_5546);
    let (mut repaired, mut rejected) = (0, 0);
    for _ in 0..1000 {
        let mut bad = Ram(source.0.clone());
        for _ in 0..1 + rng.below(40) {
            let at = rng.below(bad.0.len());
            bad.0[at] ^= 1 + rng.below(255) as u8;
        }
        let mut out = Ram::default();
        if Snapshot::repair(&mut bad, &mut out, &key, None).is_ok() {
            assert_eq!(out.0, source.0);
            repaired += 1;
        } else {
            rejected += 1;
        }
    }
    assert!(repaired > 0 && rejected > 0);
}
#[test]
fn authenticated_directory_and_footer_changes_are_rejected() {
    let parts = honest();
    let (mut s, key) = forge(&parts, None, None);
    for (d, (_, want)) in load(&mut s, &key).unwrap().iter().zip(PARTS) {
        assert_eq!(&***d, want);
    }
    for bit in 0..8 {
        for at in 0..3 + 66 * parts.len() {
            let (mut s, key) = forge(&parts, Some((at, 1 << bit)), None);
            assert!(load(&mut s, &key).is_err(), "manifest {at} bit {bit}");
        }
        for at in 0..PAGE {
            let (mut s, key) = forge(&parts, None, Some((at, 1 << bit)));
            assert!(load(&mut s, &key).is_err(), "footer {at} bit {bit}");
        }
    }
}
#[test]
fn compressed_part_must_match_its_declared_size_and_end_exactly() {
    let text = [b'a'; 4000];
    let deflated = |payload: Vec<u8>, plain| {
        single(Part {
            kind: TEXT,
            encoding: 1,
            plain,
            payload,
            ..Default::default()
        })
    };
    let z = miniz_oxide::deflate::compress_to_vec(&text, 1);
    assert_eq!(&**deflated(z.clone(), text.len()).unwrap(), &text);
    for plain in [z.len() + 1, text.len() - 1, text.len() + 1, BLOCK] {
        assert!(deflated(z.clone(), plain).is_err(), "declared {plain}");
    }
    for n in 0..z.len() {
        assert!(deflated(z[..n].to_vec(), text.len()).is_err(), "cut {n}");
    }
    let mut hidden = z.clone();
    hidden.extend_from_slice(b"hidden");
    assert_eq!(deflated(hidden, text.len()).err(), Some(Error::Integrity));

    let mut rng = Rng(0x4445_464c);
    for _ in 0..1000 {
        let mut bad = z.clone();
        for _ in 0..1 + rng.below(6) {
            let at = rng.below(bad.len());
            bad[at] = rng.below(256) as u8;
        }
        if let Ok(d) = deflated(bad, text.len()) {
            assert_eq!(d.len(), text.len());
        }
    }
}
#[test]
fn unlisted_bytes_between_or_after_records_are_rejected() {
    for i in 0..PARTS.len() {
        let mut parts = honest();
        parts[i].gap = PAGE;
        let (mut s, key) = forge(&parts, None, None);
        assert_eq!(load(&mut s, &key).err(), Some(Error::Bounds), "gap {i}");
        let mut parts = honest();
        parts[i].pad = 1;
        let (mut s, key) = forge(&parts, None, None);
        assert_eq!(load(&mut s, &key).err(), Some(Error::Bounds), "padding {i}");
    }
}
#[test]
fn authenticated_checkpoint_with_impossible_bounds_is_rejected() {
    let (source, key) = portable();
    let good = Snapshot::open(&mut Ram(source.0.clone()), &key, None)
        .unwrap()
        .project
        .head;
    let at = source.0.len() / 10 * 8 - PAGE;
    let ends = [0, 1, P, 2 * P, good.end - P, good.end + 1, good.end + P];
    let far = [1 << 63, u64::MAX - 511, u64::MAX];
    let cases = ends.into_iter().chain(far).map(|end| (1, end));
    for (revision, end) in cases.chain([(0, good.end), (2, good.end), (u64::MAX, good.end)]) {
        let mut record = [0; 48];
        record[..8].copy_from_slice(&u64::to_le_bytes(revision));
        record[8..16].copy_from_slice(&u64::to_le_bytes(end));
        record[16..].copy_from_slice(&good.root);
        let mut random = |b: &mut [u8]| {
            b.fill(3);
            Ok(())
        };
        let mut ring = Ring {
            random: Some(&mut random),
            wrapping: root_key(&key),
            head: None,
        };
        let seal = encrypt(&head_key(&key), &mut ring, MARK, &record, false).unwrap();
        let mut bad = Ram(source.0.clone());
        bad.0[at + 8..at + 84].copy_from_slice(&seal[..76]);
        assert!(
            Snapshot::open(&mut bad, &key, None).is_err(),
            "{revision} {end}"
        );
    }
}
