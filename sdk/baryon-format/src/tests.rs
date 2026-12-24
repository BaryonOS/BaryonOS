use super::*;
mod golden;

// In-memory, deterministic test doubles. The CLI exercises the service separately.
#[derive(Default)]
pub(crate) struct Ram(pub(crate) Vec<u8>);
impl Storage for Ram {
    fn extent(&self) -> Result<u64> {
        Ok(self.0.len() as u64)
    }
    fn read(&mut self, at: u64, out: &mut [u8]) -> Result<()> {
        out.copy_from_slice(
            self.0
                .get(at as usize..at as usize + out.len())
                .ok_or(Error::Io)?,
        );
        Ok(())
    }
    fn write(&mut self, at: u64, data: &[u8]) -> Result<()> {
        let at = at as usize;
        let end = at + data.len();
        self.0.resize(self.0.len().max(end), 0);
        self.0[at..end].copy_from_slice(data);
        Ok(())
    }
    fn trim(&mut self, n: u64) -> Result<()> {
        self.0.truncate(n as usize);
        Ok(())
    }
    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}
#[derive(Default)]
struct Ring {
    head: Option<Head>,
    serial: u8,
    domains: Vec<Domain>,
    wrong: bool,
}
impl Keyring for Ring {
    fn random(&mut self, out: &mut [u8]) -> Result<()> {
        self.serial = self.serial.checked_add(1).ok_or(Error::Locked)?;
        out.fill(self.serial);
        Ok(())
    }
    fn wrap_new(&mut self, _: &[u8; 16]) -> Result<Vec<Envelope>> {
        Ok(vec![[0; 72]])
    }
    fn key(&mut self, id: &[u8; 16], _: &[Envelope], mut domain: Domain) -> Result<Secret> {
        self.domains.push(domain);
        if self.wrong && domain == Domain::Content {
            domain = Domain::Search;
        }
        Ok(derive(&Zeroizing::new(hash(id)), domain))
    }
    fn current(&self) -> Result<Option<Head>> {
        Ok(self.head)
    }
    fn publish(&mut self, old: Option<Head>, new: Head) -> Result<()> {
        assert_eq!(old, self.head);
        self.head = Some(new);
        Ok(())
    }
}
fn sample() -> (Ram, Ring, Project) {
    let (mut s, mut k) = (Ram::default(), Ring::default());
    let mut parts = [
        (INDEX, &b"dune\tfield notes\n"[..]),
        (TABLE, b"a"),
        (0x1004, b"\0opaque\xff"),
    ]
    .into_iter();
    let p = Project::create(&mut s, &mut k, true, |b| {
        Ok(parts.next().map(|(t, d)| {
            b[..d.len()].copy_from_slice(d);
            (t, d.len())
        }))
    })
    .unwrap();
    k.domains.clear();
    (s, k, p)
}
#[test]
fn failed_nonce_generation_preserves_the_committed_project() {
    let (mut s, mut k, p) = sample();
    let before = s.0.clone();
    let head = k.head;
    k.serial = u8::MAX;
    let update = p.replace(
        &mut s,
        &mut k,
        Input {
            kind: TABLE,
            data: b"edit",
        },
    );
    assert_eq!(update.err(), Some(Error::Locked));
    assert_eq!(s.0, before);
    assert_eq!(k.head, head);
    let reopened = Project::open(&mut s, &mut k).unwrap();
    assert_eq!(&*reopened.read(&mut s, &mut k, TABLE, 0).unwrap(), b"a");
}
#[test]
fn unknown_optional_block_stays_byte_exact_and_old_handle_expires() {
    let (mut s, mut k, p) = sample();
    let stale = Project::open(&mut s, &mut k).unwrap();
    let (a, n) = p.location(0x1004, 0).unwrap();
    let raw = s.0[a as usize..a as usize + n].to_vec();
    let mut blocks = b"bc".iter().copied();
    let q = p
        .replace_stream(&mut s, &mut k, TABLE, |b| {
            Ok(blocks.next().map(|x| {
                b[0] = x;
                1
            }))
        })
        .unwrap();
    assert_eq!(stale.read(&mut s, &mut k, TABLE, 0), Err(Error::Stale));
    assert_eq!(q.location(0x1004, 0).unwrap(), (a, n));
    assert_eq!(raw, s.0[a as usize..a as usize + n]);
    let q = Project::open(&mut s, &mut k).unwrap();
    assert_eq!(
        &**q.read(&mut s, &mut k, 0x1004, 0).unwrap(),
        b"\0opaque\xff"
    );
    assert_eq!(&**q.read(&mut s, &mut k, TABLE, 1).unwrap(), b"c");
    q.verify(&mut s, &mut k).unwrap();
}
#[test]
fn search_excludes_content_and_wrong_domain_fails() {
    let (mut s, mut k, _) = sample();
    let q = Project::open(&mut s, &mut k).unwrap();
    assert!(q.search(&mut s, &mut k, "dune").unwrap());
    assert_eq!(k.domains, [Domain::Metadata, Domain::Search]);
    assert!(!q.search(&mut s, &mut k, "du").unwrap());
    k.wrong = true;
    assert_eq!(q.read(&mut s, &mut k, TABLE, 0), Err(Error::Integrity));
    k.head = None;
    assert_eq!(Project::open(&mut s, &mut k).err(), Some(Error::Locked));
}
#[test]
fn authenticated_last_row_must_be_data_before_any_content_key_request() {
    for kind in [0x1001u16, 0x1002, 0x1003, 0x8000, 0xffff, 0x0099] {
        let (mut s, mut k, mut p) = sample();
        p.rows[2].0[..2].copy_from_slice(&kind.to_le_bytes());
        let mut f = footer(&mut s, p.head).unwrap();
        let at = u64at(&f, 88);
        let d = encrypt(
            &k.key(&p.id, &p.env, Domain::Metadata).unwrap(),
            &mut k,
            &f[..104],
            &manifest(&p.rows),
            true,
        )
        .unwrap();
        s.write(at, &d).unwrap();
        f[104..136].copy_from_slice(&hash(&d));
        f[136..168].copy_from_slice(&hash(&s.0[PAGE..s.0.len() - PAGE]));
        s.write(p.head.end - P, &f).unwrap();
        k.head.as_mut().unwrap().root = hash(&f);
        k.domains.clear();
        let want = if kind == 0x99 {
            Error::UnknownCore(kind)
        } else {
            Error::ForbiddenChunkType { entry: 2, kind }
        };
        assert_eq!(Project::open(&mut s, &mut k).err(), Some(want));
        assert_eq!(k.domains, [Domain::Metadata]);
    }
}
#[test]
fn invalid_magic_version_overlap_and_misalignment() {
    let (mut s, mut k, mut p) = sample();
    s.0[8] = 0;
    assert_eq!(
        Project::open(&mut s, &mut k).err(),
        Some(Error::Unsupported)
    );
    s.0[0] = 0;
    assert_eq!(
        Project::open(&mut s, &mut k).err(),
        Some(Error::InvalidMagic)
    );
    for offset in [P, P + 1, u64::MAX - 511] {
        p.rows[1].0[24..32].copy_from_slice(&offset.to_le_bytes());
        assert_eq!(validate(&p.rows, true, 1, u64::MAX), Err(Error::Bounds));
    }
}
#[test]
fn canonical_cbor_lengths_and_truncations() {
    for n in [1, 23, 24, 255, 256, MAX_ROWS] {
        let mut bytes = manifest(&vec![Row([0; 64]); n]);
        assert_eq!(decode_manifest(&bytes).unwrap().len(), n);
        bytes.pop();
        assert!(decode_manifest(&bytes).is_err());
    }
    let one = manifest(&[Row([0; 64])]);
    let mut wrong = vec![0x82, 1, 0x98, 1];
    wrong.extend_from_slice(&one[3..]);
    assert!(decode_manifest(&wrong).is_err());
}
#[test]
fn compressed_media_and_high_entropy_skip_deflate() {
    let cycle: Vec<u8> = (0..=255).cycle().take(BLOCK).collect();
    assert!(!try_deflate(TEXT, &cycle));
    assert!(!try_deflate(IMAGE, &[0; 2048]));
    assert!(try_deflate(TEXT, &[0; 2048]));
}
#[test]
fn one_sector_per_record_including_parity_and_directory() {
    let (s, k, p) = sample();
    for at in (PAGE..s.0.len() - PAGE).step_by(PAGE) {
        let mut copy = Ram(s.0.clone());
        let mut key = Ring {
            head: k.head,
            ..Default::default()
        };
        copy.0[at..at + PAGE].iter_mut().for_each(|b| *b ^= 0x5a);
        assert!(p.verify(&mut copy, &mut key).is_err());
        Project::repair_copy(&mut copy, &mut key).unwrap();
        assert_eq!(s.0, copy.0);
    }
}
#[test]
fn damaged_confirmed_prefix_is_never_trimmed() {
    let (mut s, mut k, _) = sample();
    s.0[PAGE] ^= 1;
    s.0.extend_from_slice(b"unfinished");
    let before = s.0.clone();
    assert_eq!(
        Project::recover(&mut s, &mut k).err(),
        Some(Error::Integrity)
    );
    assert_eq!(s.0, before);
}
/// The sample, then two saves of the table: the file and head after each step.
fn three_saves() -> [(Ram, Option<Head>); 3] {
    let (mut s, mut k, mut p) = sample();
    let first = (Ram(s.0.clone()), k.head);
    let [second, third] = [b"second", b"third!"].map(|data| {
        let old = Project::open(&mut s, &mut k).unwrap();
        p = old
            .replace(&mut s, &mut k, Input { kind: TABLE, data })
            .unwrap();
        (Ram(s.0.clone()), k.head)
    });
    [first, second, third]
}
fn recover_with(file: &[u8], head: Option<Head>) -> (Vec<u8>, Option<Error>) {
    let mut s = Ram(file.to_vec());
    let mut k = Ring {
        head,
        ..Default::default()
    };
    let result = Project::recover(&mut s, &mut k).err();
    (s.0, result)
}
#[test]
fn an_old_head_never_removes_a_later_save() {
    let [first, second, third] = three_saves();
    for old in [&first, &second] {
        let (after, error) = recover_with(&third.0 .0, old.1);
        assert_eq!(error, Some(Error::Later(third.1.unwrap())));
        assert_eq!(after, third.0 .0);
        // An unfinished save after the later one changes nothing.
        let mut longer = third.0 .0.clone();
        longer.extend_from_slice(&[7; 700]);
        let (after, error) = recover_with(&longer, old.1);
        assert_eq!(error, Some(Error::Later(third.1.unwrap())));
        assert_eq!(after, longer);
    }
    // The newest save is damaged: the one before it still counts.
    let mut damaged = third.0 .0.clone();
    damaged[second.0 .0.len()] ^= 1;
    let (after, error) = recover_with(&damaged, first.1);
    assert_eq!(error, Some(Error::Later(second.1.unwrap())));
    assert_eq!(after, damaged);
}
#[test]
fn an_interrupted_save_is_removed_only_when_its_footer_is_missing() {
    let [_, second, third] = three_saves();
    let (start, end) = (second.0 .0.len(), third.0 .0.len());
    for cut in start..end {
        let (after, error) = recover_with(&third.0 .0[..cut], second.1);
        assert_eq!((after, error), (second.0 .0.clone(), None), "cut {cut}");
    }
    let sectors = (end - start) / PAGE;
    assert!(sectors <= 8);
    // All sectors together are a complete save, tested above.
    for mask in 0..(1u32 << sectors) - 1 {
        let mut file = third.0 .0.clone();
        for i in (0..sectors).filter(|i| mask >> i & 1 == 0) {
            file[start + i * PAGE..][..PAGE].fill(0);
        }
        let (after, error) = recover_with(&file, second.1);
        if mask >> (sectors - 1) & 1 == 0 {
            assert_eq!((after, error), (second.0 .0.clone(), None), "{mask:b}");
        } else {
            assert_eq!((after, error), (file, Some(Error::Damaged)), "{mask:b}");
        }
    }
}
#[test]
fn a_finished_later_save_with_one_changed_bit_is_not_removed() {
    let [_, second, third] = three_saves();
    for at in second.0 .0.len()..third.0 .0.len() {
        let mut file = third.0 .0.clone();
        file[at] ^= 1;
        let (after, error) = recover_with(&file, second.1);
        assert_eq!((after, error), (file, Some(Error::Damaged)), "byte {at}");
    }
}
#[test]
fn a_later_part_of_the_file_that_cannot_be_read_is_not_removed() {
    struct Bad(Ram, u64);
    impl Storage for Bad {
        fn extent(&self) -> Result<u64> {
            self.0.extent()
        }
        fn read(&mut self, at: u64, out: &mut [u8]) -> Result<()> {
            if (at..at + out.len() as u64).contains(&self.1) {
                return Err(Error::Io);
            }
            self.0.read(at, out)
        }
        fn write(&mut self, at: u64, data: &[u8]) -> Result<()> {
            self.0.write(at, data)
        }
        fn trim(&mut self, n: u64) -> Result<()> {
            self.0.trim(n)
        }
        fn flush(&mut self) -> Result<()> {
            self.0.flush()
        }
    }
    let [_, second, third] = three_saves();
    for at in (second.0 .0.len()..third.0 .0.len()).step_by(PAGE) {
        let mut s = Bad(Ram(third.0 .0.clone()), at as u64);
        let mut k = Ring {
            head: second.1,
            ..Default::default()
        };
        assert_eq!(Project::recover(&mut s, &mut k).err(), Some(Error::Io));
        assert_eq!(s.0 .0, third.0 .0);
    }
}
#[test]
fn too_many_false_saves_remove_nothing() {
    let [_, second, third] = three_saves();
    let footer = &third.0 .0[third.0 .0.len() - PAGE..];
    let mut file = second.0 .0.clone();
    for _ in 0..65 {
        file.extend_from_slice(footer);
    }
    assert_eq!(
        recover_with(&file, second.1),
        (file.clone(), Some(Error::TooLarge))
    );
}

pub(crate) fn portable() -> (Ram, Secret) {
    let mut store = Ram::default();
    let mut rng = Ring::default();
    let mut parts = [
        (INDEX, &b"dune\tfield notes\n"[..]),
        (TABLE, b"1234"),
        (0x1004, b"other"),
    ]
    .into_iter();
    let key = Secret::new(hash(b"public fixture for the isolated transport tests"));
    snapshot::Snapshot::create(&mut store, &key, &mut |b| rng.random(b), |b| {
        Ok(parts.next().map(|(t, d)| {
            b[..d.len()].copy_from_slice(d);
            (t, d.len())
        }))
    })
    .unwrap();
    (store, key)
}
#[test]
fn burst_covers_header_checkpoint_padding_and_both_parity_lanes() {
    use snapshot::Snapshot;
    let (source, key) = portable();
    let n = source.0.len() / 10;
    for start in (0..=9 * n)
        .step_by(101)
        .chain([0, 1, n - 1, 8 * n - 1, 9 * n])
    {
        let mut bad = Ram(source.0.clone());
        for b in &mut bad.0[start..start + n] {
            *b ^= 0x5a;
        }
        let mut corrected = Ram::default();
        Snapshot::repair(&mut bad, &mut corrected, &key, None).unwrap();
        assert_eq!(corrected.0, source.0);
    }
}
#[test]
fn rotation_reencrypts_all_parts_and_pinned_history_rejects_replay() {
    use snapshot::Snapshot;
    let (mut original, key) = portable();
    let old = Snapshot::open(&mut original, &key, None).unwrap();
    let next = Secret::new(hash(b"distinct public test input"));
    let mut rotated = Ram::default();
    let mut rng = Ring {
        serial: 51,
        ..Default::default()
    };
    old.rotate(&mut original, &mut rotated, &next, &mut |buf| {
        rng.random(buf)
    })
    .unwrap();
    let fresh = Snapshot::open(&mut rotated, &next, None).unwrap();
    assert_ne!(old.root(), fresh.root());
    assert_eq!(
        Snapshot::open(&mut original, &key, Some(fresh.root())).err(),
        Some(Error::Rollback)
    );
    assert_eq!(
        Snapshot::open(&mut rotated, &key, None).err(),
        Some(Error::Integrity)
    );
    assert_ne!(original.0[PAGE..2 * PAGE], rotated.0[PAGE..2 * PAGE]);
    assert!(fresh.search(&mut rotated, "dune").unwrap());
    assert_eq!(&**fresh.read(&mut rotated, 0x1004, 0).unwrap(), b"other");
}

#[test]
fn deflate_writes_the_same_bytes_as_the_library_helper() {
    let mut x = 1u32;
    let mut noise = || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x as u8
    };
    for n in [128, 1535, 4096, 30_000, 40_000, BLOCK] {
        for spread in [1u8, 7, 60, 200, 255] {
            let data: Vec<u8> = (0..n).map(|_| noise() % spread).collect();
            let (ours, helper) = (
                deflate(&data),
                miniz_oxide::deflate::compress_to_vec(&data, LEVEL),
            );
            if helper.len() <= n {
                assert_eq!(ours, helper, "{n} {spread}");
            } else {
                assert!(ours.is_empty(), "{n} {spread}");
            }
        }
    }
}
