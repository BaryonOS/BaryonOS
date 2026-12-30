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
        // As a real keyring: the next revision only.
        assert_eq!(new.revision, old.map_or(1, |h| h.revision + 1));
        self.head = Some(new);
        Ok(())
    }
    fn adopt(&mut self, old: Option<Head>, new: Head) -> Result<()> {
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
fn borrowed_plaintext_requires_valid_padding_and_tag() {
    let key = Zeroizing::new([7; 32]);
    let payload = b"private directory";
    let n = payload.len() + 28;
    let sealed = encrypt(&key, &mut Ring::default(), b"aad", payload, true).unwrap();
    for (offset, error) in [(n - 1, Error::Integrity), (n, Error::Bounds)] {
        let mut damaged = Zeroizing::new(sealed.clone());
        damaged[offset] ^= 1;
        assert_eq!(decrypt_in_place(&key, b"aad", &mut damaged, n), Err(error));
    }
    let mut buffer = Zeroizing::new(sealed);
    let start = buffer[12..].as_ptr();
    let plain = decrypt_in_place(&key, b"aad", &mut buffer, n).unwrap();
    assert_eq!(plain, payload);
    assert_eq!(plain.as_ptr(), start);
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
fn swap_blocks(
    p: Project,
    s: &mut impl Storage,
    k: &mut Ring,
    range: Range<u32>,
    new: &[Vec<u8>],
) -> Result<Project> {
    let mut new = new.iter();
    p.replace_blocks(s, k, TEXT, range, |b| {
        Ok(new.next().map(|d| {
            b[..d.len()].copy_from_slice(d);
            d.len()
        }))
    })
}
/// A text of `n` blocks, some that compress and some that do not, and two other parts.
fn long_text(n: usize, parity: bool) -> (Ram, Ring, Project, Vec<Vec<u8>>) {
    let (mut s, mut k) = (Ram::default(), Ring::default());
    let text: Vec<Vec<u8>> = (0..n)
        .map(|i| match i % 3 {
            0 => vec![b'a' + i as u8; 700],
            1 => vec![i as u8; 5],
            _ => (0..600).map(|j| (j * 7 + i) as u8).collect(),
        })
        .collect();
    let parts = [(INDEX, b"i".to_vec())].into_iter();
    let parts = parts.chain(text.iter().map(|d| (TEXT, d.clone())));
    let mut parts = parts.chain([(TABLE, b"t".to_vec())]);
    let p = Project::create(&mut s, &mut k, parity, |b| {
        Ok(parts.next().map(|(t, d)| {
            b[..d.len()].copy_from_slice(&d);
            (t, d.len())
        }))
    })
    .unwrap();
    (s, k, p, text)
}
#[test]
fn replacing_some_blocks_keeps_every_other_byte_of_the_part() {
    for parity in [false, true] {
        let mut seen = 0;
        for from in 0..=5u32 {
            for to in from..=5 {
                for add in 0..3usize {
                    if from == 0 && to == 5 && add == 0 {
                        continue;
                    }
                    let (mut s, mut k, p, mut text) = long_text(5, parity);
                    let new: Vec<_> = (0..add).map(|i| vec![b'N'; 300 + i]).collect();
                    let places: Vec<_> = (0..from).map(|i| p.location(TEXT, i)).collect();
                    let table = p.location(TABLE, 0);
                    let before = s.0.clone();
                    swap_blocks(p, &mut s, &mut k, from..to, &new).unwrap();
                    text.splice(from as usize..to as usize, new);
                    assert!(s.0.starts_with(&before));
                    let p = Project::open(&mut s, &mut k).unwrap();
                    p.verify(&mut s, &mut k).unwrap();
                    assert_eq!(p.blocks(TEXT), text.len());
                    for (i, d) in text.iter().enumerate() {
                        assert_eq!(&*p.read(&mut s, &mut k, TEXT, i as u32).unwrap(), d);
                    }
                    // What precedes the change is not written again.
                    for (i, at) in places.into_iter().enumerate() {
                        assert_eq!(p.location(TEXT, i as u32), at);
                    }
                    assert_eq!(p.location(TABLE, 0), table);
                    // A second change, now on a part that is spread over two saves.
                    let last = text.len() as u32 - 1;
                    let more = [b"end".to_vec()];
                    let p = swap_blocks(p, &mut s, &mut k, last..last + 1, &more).unwrap();
                    p.verify(&mut s, &mut k).unwrap();
                    assert_eq!(&**p.read(&mut s, &mut k, TEXT, last).unwrap(), b"end");
                    seen += 1;
                }
            }
        }
        assert_eq!(seen, 62);
    }
}
#[test]
fn a_damaged_block_after_the_change_is_never_sealed_again() {
    for parity in [false, true] {
        let (mut s, mut k, p, _) = long_text(5, parity);
        let (at, _) = p.location(TEXT, 4).unwrap();
        s.0[at as usize + 20] ^= 1;
        let head = k.head;
        let got = swap_blocks(p, &mut s, &mut k, 1..2, &[b"new".to_vec()]);
        assert_eq!(got.err(), Some(Error::Integrity));
        assert_eq!(k.head, head);
        // The caller still has the whole text and can replace all of it.
        s.0.truncate(head.unwrap().end as usize);
        let p = Project::open(&mut s, &mut k).unwrap();
        let p = swap_blocks(p, &mut s, &mut k, 0..5, &[b"all".to_vec()]).unwrap();
        assert_eq!(&**p.read(&mut s, &mut k, TEXT, 0).unwrap(), b"all");
    }
}
#[test]
fn a_partial_save_stopped_anywhere_leaves_the_old_or_the_new_text() {
    let changes = [
        (0..1, 1),
        (2..3, 1),
        (4..5, 1),
        (1..4, 0),
        (2..2, 2),
        (5..5, 1),
    ];
    let (mut kept, mut later) = (0, 0);
    for (parity, (range, add)) in [false, true]
        .into_iter()
        .flat_map(|parity| changes.clone().map(|c| (parity, c)))
    {
        for steps in 0.. {
            let (s, mut k, p, old) = long_text(5, parity);
            let put: Vec<_> = (0..add).map(|i| vec![b'N'; 300 + i]).collect();
            let mut new = old.clone();
            new.splice(range.start as usize..range.end as usize, put.clone());
            let head = k.head;
            let flushed = s.0.clone();
            let mut s = Stops(s, steps, Some(flushed));
            let done = swap_blocks(p, &mut s, &mut k, range.clone(), &put).is_ok();
            assert!(done || k.head == head);
            // The disk as written, and the disk without anything after the last flush.
            for file in [s.0 .0, s.2.unwrap()] {
                let (mut s, mut k) = (Ram(file), ring(k.head));
                let p = match Project::recover(&mut s, &mut k) {
                    Err(Error::Later(_)) => {
                        later += 1;
                        let p = Project::last_complete(&mut s, &mut k).unwrap();
                        p.accept(&mut s, &mut k, None, false).unwrap()
                    }
                    p => p.unwrap(),
                };
                let text: Vec<_> = (0..p.blocks(TEXT) as u32)
                    .map(|i| p.read(&mut s, &mut k, TEXT, i).unwrap().to_vec())
                    .collect();
                assert!(text == new || !done && text == old, "{range:?} {steps}");
                kept += usize::from(text == old);
                let p = swap_blocks(p, &mut s, &mut k, 0..1, &[b"again".to_vec()]).unwrap();
                p.verify(&mut s, &mut k).unwrap();
            }
            if done {
                break;
            }
        }
    }
    assert!(kept > 100 && later > 0);
}
#[test]
fn a_range_outside_the_part_writes_nothing() {
    #[allow(clippy::reversed_empty_ranges)]
    for (range, add) in [(0..6, 1), (6..6, 1), (3..2, 1), (0..5, 0)] {
        let (mut s, mut k, p, _) = long_text(5, false);
        let (before, head) = (s.0.clone(), k.head);
        let new = vec![b"x".to_vec(); add];
        let got = swap_blocks(p, &mut s, &mut k, range, &new);
        assert_eq!(got.err(), Some(Error::Bounds));
        assert_eq!((&s.0, k.head), (&before, head));
    }
}
#[test]
fn selected_blocks_require_the_entire_current_project() {
    let (mut s, mut k, p) = sample();
    let [table, missing, index] = p
        .verify_and_read(&mut s, &mut k, [(TABLE, 0), (TABLE, 1), (INDEX, 0)])
        .unwrap();
    assert_eq!(table.unwrap().as_slice(), b"a");
    assert!(missing.is_none());
    assert_eq!(index.unwrap().as_slice(), b"dune\tfield notes\n");
    assert_eq!(
        k.domains,
        [Domain::Search, Domain::Content, Domain::Content]
    );
    assert_eq!(
        p.verify_and_read(&mut s, &mut k, [(INDEX, 0); 2]),
        Err(Error::Bounds)
    );
    // The requested first block authenticates, but a later content key is wrong.
    k.wrong = true;
    assert_eq!(
        p.verify_and_read(&mut s, &mut k, [(INDEX, 0)]),
        Err(Error::Integrity)
    );
    k.wrong = false;
    let last = s.0.len() - 1;
    s.0[last] ^= 1;
    // The footer no longer matches the trusted head.
    assert_eq!(
        p.verify_and_read(&mut s, &mut k, [(INDEX, 0)]),
        Err(Error::Rollback)
    );
    s.0[last] ^= 1;
    k.head = None;
    assert_eq!(
        p.verify_and_read(&mut s, &mut k, [(INDEX, 0)]),
        Err(Error::Stale)
    );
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
#[test]
fn a_later_part_of_the_file_that_cannot_be_read_is_not_removed() {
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
fn ring(head: Option<Head>) -> Ring {
    Ring {
        head,
        serial: 100,
        ..Default::default()
    }
}
/// The second save, followed by the first bytes of the third.
fn interrupted(cut: usize) -> (Vec<u8>, Option<Head>, usize) {
    let [_, second, third] = three_saves();
    let end = second.0 .0.len();
    (third.0 .0[..end + cut].to_vec(), second.1, end)
}
/// Stops working after a number of operations. The write that fails is half done.
/// Also keeps the file as it was at the last flush.
struct Stops(Ram, usize, Option<Vec<u8>>);
impl Stops {
    fn step(&mut self) -> Result<()> {
        self.1 = self.1.checked_sub(1).ok_or(Error::Io)?;
        Ok(())
    }
}
impl Storage for Stops {
    fn extent(&self) -> Result<u64> {
        self.0.extent()
    }
    fn read(&mut self, at: u64, out: &mut [u8]) -> Result<()> {
        self.step()?;
        self.0.read(at, out)
    }
    fn write(&mut self, at: u64, data: &[u8]) -> Result<()> {
        if let Err(e) = self.step() {
            self.0.write(at, &data[..data.len() / 2])?;
            return Err(e);
        }
        self.0.write(at, data)
    }
    fn trim(&mut self, n: u64) -> Result<()> {
        self.step()?;
        self.0.trim(n)
    }
    fn flush(&mut self) -> Result<()> {
        self.step()?;
        self.2 = Some(self.0 .0.clone());
        Ok(())
    }
}
#[test]
fn resume_reads_at_once_and_settle_needs_no_key() {
    let (file, head, end) = interrupted(PAGE + 7);
    let (mut s, mut k) = (Ram(file.clone()), ring(head));
    let open = Project::resume(&mut s, &mut k).unwrap();
    assert_eq!(open.head(), head.unwrap());
    assert_eq!(&**open.read(&mut s, &mut k, TABLE, 0).unwrap(), b"second");
    assert_eq!(s.0, file);
    k.domains.clear();
    let project = open.settle(&mut s, &mut k).unwrap();
    assert!(k.domains.is_empty());
    assert_eq!(s.0, file[..end]);
    let next = Input {
        kind: TABLE,
        data: b"next",
    };
    let project = project.replace(&mut s, &mut k, next).unwrap();
    project.verify(&mut s, &mut k).unwrap();
}
#[test]
fn the_check_can_run_in_pieces_and_be_stopped_and_continued() {
    let (file, head, end) = interrupted(PAGE + 7);
    let total = end as u64;
    for pages in [0, 1, 2, 3, 7, 16, 1000] {
        let (mut s, mut k) = (Stops(Ram(file.clone()), usize::MAX, None), ring(head));
        let mut open = Project::resume(&mut s, &mut k).unwrap();
        assert_eq!(open.progress(), (0, total));
        loop {
            let (before, _) = open.progress();
            // A read error in between: the next call goes on from the same place.
            s.1 = 0;
            assert_eq!(open.check_some(&mut s, pages), Err(Error::Io));
            assert_eq!(open.progress().0, before);
            s.1 = usize::MAX;
            let ready = open.check_some(&mut s, pages).unwrap();
            let step = open.progress().0 - before;
            // One page more for the header, in the first piece.
            assert!(step > 0 && step <= (pages.max(1) as u64 + 1) * P);
            assert_eq!(ready, open.progress() == (total, total));
            // Reading goes on meanwhile, and nothing is written.
            assert_eq!(&**open.read(&mut s, &mut k, TABLE, 0).unwrap(), b"second");
            assert_eq!(s.0 .0, file);
            if ready {
                break;
            }
        }
        // Nothing is compared twice: the rest reads only the unfinished save.
        s.1 = 10;
        open.settle(&mut s, &mut k).unwrap();
        assert_eq!(s.0 .0, file[..end]);
    }
    for pages in [1, 3, 1000] {
        for at in (0..end).step_by(97) {
            let mut damaged = Ram(file.clone());
            let mut open = Project::resume(&mut damaged, &mut ring(head)).unwrap();
            damaged.0[at] ^= 1;
            let error = loop {
                match open.check_some(&mut damaged, pages) {
                    Ok(ready) => assert!(!ready, "{at}"),
                    Err(e) => break e,
                }
            };
            assert_eq!(open.check_some(&mut damaged, pages), Err(error));
            assert_eq!(
                open.settle(&mut damaged, &mut ring(head)).err(),
                Some(error)
            );
        }
    }
}
#[test]
fn a_second_interruption_at_any_step_loses_nothing() {
    let (file, head, end) = interrupted(PAGE + 7);
    let confirmed = &file[..end];
    let save = |s: &mut Stops, k: &mut Ring| {
        Project::resume(s, k)?.settle(s, k)?.replace(
            s,
            k,
            Input {
                kind: TABLE,
                data: b"next",
            },
        )
    };
    let mut unpublished = false;
    for steps in 0.. {
        let (mut s, mut k) = (Stops(Ram(file.clone()), steps, None), ring(head));
        let done = save(&mut s, &mut k).is_ok();
        assert_eq!(s.0 .0[..end], *confirmed, "step {steps}");
        s.1 = usize::MAX;
        let open = Project::resume(&mut s, &mut k).unwrap();
        let expected: &[u8] = if done { b"next" } else { b"second" };
        assert_eq!(&**open.read(&mut s, &mut k, TABLE, 0).unwrap(), expected);
        match open.settle(&mut s, &mut k) {
            Ok(p) => p.verify(&mut s, &mut k).unwrap(),
            // Everything was written, but the head was not published.
            Err(Error::Later(_)) => {
                unpublished = true;
                let p = Project::last_complete(&mut s, &mut k).unwrap();
                assert_eq!(
                    (p.conflict, p.damaged, p.unread, p.rest),
                    (None, false, false, 0)
                );
                let p = p.accept(&mut s, &mut k, None, false).unwrap();
                assert_eq!(&**p.read(&mut s, &mut k, TABLE, 0).unwrap(), b"next");
            }
            Err(e) => panic!("step {steps}: {e:?}"),
        }
        if done {
            assert!(steps > 10 && unpublished);
            break;
        }
    }
}
#[test]
fn a_missing_old_or_changed_head_changes_nothing_until_a_version_is_accepted() {
    let [first, second, (file, head)] = three_saves();
    let newest = head.unwrap();
    let mut heads = vec![None, first.1, second.1];
    for byte in 0..48 {
        let mut h = newest;
        match byte {
            0..8 => h.revision ^= 1 << (byte * 8),
            8..16 => h.end ^= 1 << ((byte - 8) * 8),
            _ => h.root[byte - 16] ^= 1,
        }
        heads.push(Some(h));
    }
    for head in heads {
        let (mut s, mut k) = (Ram(file.0.clone()), ring(head));
        let result = match Project::resume(&mut s, &mut k) {
            Ok(open) => open.settle(&mut s, &mut k),
            Err(e) => Err(e),
        };
        assert!(result.is_err(), "{head:?}");
        let found = Project::last_complete(&mut s, &mut k).unwrap();
        assert_eq!(found.head(), newest);
        assert_eq!((found.damaged, found.unread, found.rest), (false, false, 0));
        // An older head of this file is no conflict. Any other head is.
        let conflict = head.filter(|h| Some(*h) != first.1 && Some(*h) != second.1);
        assert_eq!(found.conflict, conflict);
        assert_eq!(&**found.read(&mut s, &mut k, TABLE, 0).unwrap(), b"third!");
        found.check(&mut s, &mut k).unwrap();
        assert_eq!((&s.0, k.head), (&file.0, head));
        found.accept(&mut s, &mut k, conflict, false).unwrap();
        assert_eq!((&s.0, k.head), (&file.0, Some(newest)));
    }
}
#[test]
fn damage_found_afterwards_blocks_saving_and_leaves_every_whole_part_readable() {
    let (mut file, head, _) = interrupted(PAGE + 7);
    let (at, _) = Project::resume(&mut Ram(file.clone()), &mut ring(head))
        .unwrap()
        .project
        .location(INDEX, 0)
        .unwrap();
    file[at as usize] ^= 1;
    let (mut s, mut k) = (Ram(file.clone()), ring(head));
    let open = Project::resume(&mut s, &mut k).unwrap();
    // The person types on in memory; then the check finds the damage.
    let typed = b"typed on";
    assert_eq!(open.settle(&mut s, &mut k).err(), Some(Error::Integrity));
    assert_eq!((&s.0, k.head), (&file, head));
    let open = Project::resume(&mut s, &mut k).unwrap();
    assert_eq!(
        open.read(&mut s, &mut k, INDEX, 0).err(),
        Some(Error::Integrity)
    );
    let whole = open.read(&mut s, &mut k, 0x1004, 0).unwrap();
    assert_eq!(&**whole, b"\0opaque\xff");
    // The open text and the whole part go to a new file.
    let (mut copy, mut new) = (Ram::default(), ring(None));
    let mut parts = [(TABLE, &typed[..]), (0x1004, &whole[..])].into_iter();
    let saved = Project::create(&mut copy, &mut new, true, |b| {
        Ok(parts.next().map(|(t, d)| {
            b[..d.len()].copy_from_slice(d);
            (t, d.len())
        }))
    })
    .unwrap();
    saved.verify(&mut copy, &mut new).unwrap();
    assert_eq!(&**saved.read(&mut copy, &mut new, TABLE, 0).unwrap(), typed);
    assert_eq!(s.0, file);
}
#[test]
fn a_part_changed_together_with_the_footer_digest_is_refused_without_a_head() {
    let [.., (Ram(mut file), _)] = three_saves();
    let (mut s, mut k) = (Ram(file.clone()), ring(None));
    let found = Project::last_complete(&mut s, &mut k).unwrap();
    let (at, _) = found.project.location(TABLE, 0).unwrap();
    file[at as usize] ^= 1;
    let stop = file.len() - PAGE;
    let from = u64at(&file[stop..], 48) as usize;
    let digest = hash(&file[from..stop]);
    file[stop + 136..stop + 168].copy_from_slice(&digest);
    let mut s = Ram(file.clone());
    let found = Project::last_complete(&mut s, &mut k).unwrap();
    assert_eq!(
        found.read(&mut s, &mut k, TABLE, 0).err(),
        Some(Error::Integrity)
    );
    assert_eq!(found.check(&mut s, &mut k).err(), Some(Error::Integrity));
    assert_eq!(
        found.accept(&mut s, &mut k, None, false).err(),
        Some(Error::Integrity)
    );
    assert_eq!((s.0, k.head), (file, None));
}
#[test]
fn no_changed_byte_is_missed_by_the_check_or_returned_as_content() {
    let (file, head, end) = interrupted(PAGE + 7);
    for at in 0..end {
        let mut damaged = file.clone();
        damaged[at] ^= 1;
        let (mut s, mut k) = (Ram(damaged.clone()), ring(head));
        if let Ok(open) = Project::resume(&mut s, &mut k) {
            if let Ok(text) = open.read(&mut s, &mut k, TABLE, 0) {
                assert_eq!(&**text, b"second", "{at}");
            }
            assert!(open.settle(&mut s, &mut k).is_err(), "{at}");
        }
        assert_eq!((s.0, k.head), (damaged, head), "{at}");
    }
}
#[test]
fn a_later_save_that_cannot_be_read_is_reported_and_never_removed() {
    let [_, second, third] = three_saves();
    for at in (second.0 .0.len()..third.0 .0.len()).step_by(PAGE) {
        let mut s = Bad(Ram(third.0 .0.clone()), at as u64);
        let mut k = ring(None);
        let found = Project::last_complete(&mut s, &mut k).unwrap();
        assert_eq!((found.head(), found.unread), (second.1.unwrap(), true));
        found.check(&mut s, &mut k).unwrap();
        assert_eq!(
            found.accept(&mut s, &mut k, None, false).err(),
            Some(Error::Io)
        );
        assert_eq!((&s.0 .0, k.head), (&third.0 .0, None));
        // The sector can be read again before the person accepts.
        let found = Project::last_complete(&mut s, &mut k).unwrap();
        s.1 = u64::MAX;
        let later = Error::Later(third.1.unwrap());
        assert_eq!(found.accept(&mut s, &mut k, None, false).err(), Some(later));
        assert_eq!((&s.0 .0, k.head), (&third.0 .0, None));
    }
}
#[test]
fn a_damaged_later_save_is_reported_before_it_is_removed() {
    let [_, second, third] = three_saves();
    let (start, end) = (second.0 .0.len(), third.0 .0.len());
    for at in (start..end).step_by(PAGE) {
        let mut s = Ram(third.0 .0.clone());
        s.0[at] ^= 1;
        let mut k = ring(third.1);
        let found = Project::last_complete(&mut s, &mut k).unwrap();
        assert_eq!(found.rest, (end - start) as u64);
        assert_eq!(
            (found.damaged, found.unread, found.conflict),
            (true, false, third.1)
        );
        let before = s.0.clone();
        let refused = found.accept(&mut s, &mut k, third.1, false).err();
        assert_eq!(refused, Some(Error::Damaged));
        assert_eq!((&s.0, k.head), (&before, third.1));
        let found = Project::last_complete(&mut s, &mut k).unwrap();
        found.accept(&mut s, &mut k, third.1, true).unwrap();
        assert_eq!((s.0, k.head), (second.0 .0.clone(), second.1));
    }
}
#[test]
fn a_viewer_sees_that_bytes_follow_and_a_person_can_give_them_up() {
    let [_, second, third] = three_saves();
    let start = second.0 .0.len();
    let open = Project::resume(&mut Ram(second.0 .0.clone()), &mut ring(second.1)).unwrap();
    assert_eq!(open.rest, 0);
    let mut s = Ram(third.0 .0.clone());
    s.0[start] ^= 1;
    let mut k = ring(second.1);
    let open = Project::resume(&mut s, &mut k).unwrap();
    assert_eq!(open.rest, (s.0.len() - start) as u64);
    assert_eq!(open.settle(&mut s, &mut k).err(), Some(Error::Damaged));
    assert_eq!(s.0.len(), third.0 .0.len());
    // The trusted head stays the same, so a vault without `adopt` can do this too.
    let found = Project::last_complete(&mut s, &mut k).unwrap();
    assert_eq!((found.head(), found.conflict), (second.1.unwrap(), None));
    found.accept(&mut s, &mut k, None, true).unwrap();
    assert_eq!((&s.0, k.head), (&second.0 .0, second.1));
    Project::recover(&mut s, &mut k).unwrap();
}
#[test]
fn damage_after_the_person_looked_is_not_removed_unasked() {
    let [_, second, third] = three_saves();
    for at in second.0 .0.len()..third.0 .0.len() {
        let mut s = Ram(second.0 .0.clone());
        let mut k = ring(second.1);
        let found = Project::last_complete(&mut s, &mut k).unwrap();
        assert!(!found.damaged);
        s = Ram(third.0 .0.clone());
        s.0[at] ^= 1;
        let error = found.accept(&mut s, &mut k, None, false).err();
        assert_eq!((error, s.0.len()), (Some(Error::Damaged), third.0 .0.len()));
    }
}
#[test]
fn a_version_that_gives_up_a_confirmed_one_must_be_named() {
    let [first, second, third] = three_saves();
    // Another save on the first version: the same revision, another root.
    let (mut fork, mut k) = (Ram(first.0 .0.clone()), ring(first.1));
    let other = Input {
        kind: TABLE,
        data: b"other!",
    };
    let p = Project::open(&mut fork, &mut k).unwrap();
    p.replace(&mut fork, &mut k, other).unwrap();
    for (file, head) in [
        (&second.0, third.1),
        (&first.0, third.1),
        (&fork, second.1),
        (&third.0, k.head),
    ] {
        let (mut s, mut k) = (Ram(file.0.clone()), ring(head));
        let find = |s: &mut Ram, k: &mut Ring| Project::last_complete(s, k).unwrap();
        let found = find(&mut s, &mut k);
        assert_eq!(found.conflict, head);
        let wrong = found.accept(&mut s, &mut k, None, false).err();
        assert_eq!((wrong, k.head), (Some(Error::Rollback), head));
        // The record changed after the person looked.
        let found = find(&mut s, &mut k);
        k.head = None;
        let stale = found.accept(&mut s, &mut k, head, false).err();
        assert_eq!((stale, k.head), (Some(Error::Stale), None));
        k.head = head;
        let found = find(&mut s, &mut k);
        let newest = found.head();
        found.accept(&mut s, &mut k, head, false).unwrap();
        assert_eq!((s.0, k.head), (file.0.clone(), Some(newest)));
    }
}
#[test]
fn an_interrupted_accept_never_trusts_what_was_not_flushed() {
    let (file, _, end) = interrupted(PAGE + 7);
    let mut adopted = false;
    for steps in 0.. {
        let (mut s, mut k) = (Stops(Ram(file.clone()), usize::MAX, None), ring(None));
        let found = Project::last_complete(&mut s, &mut k).unwrap();
        let newest = found.head();
        s.1 = steps;
        s.2 = None;
        let done = found.accept(&mut s, &mut k, None, false).is_ok();
        assert!(k.head.is_none() || s.2.is_some(), "step {steps}");
        assert_eq!(s.0 .0[..end], file[..end]);
        adopted |= !done && k.head == Some(newest);
        s.1 = usize::MAX;
        // Afterwards the ordinary recovery or a new proposal finishes the work.
        if k.head.is_some() {
            Project::recover(&mut s, &mut k).unwrap();
        } else {
            let found = Project::last_complete(&mut s, &mut k).unwrap();
            found.accept(&mut s, &mut k, None, false).unwrap();
        }
        assert_eq!((&s.0 .0[..], k.head), (&file[..end], Some(newest)));
        if done {
            assert!(adopted);
            break;
        }
    }
}
#[test]
fn a_newer_layout_or_another_file_is_never_reported_as_no_version() {
    let [.., (Ram(file), head)] = three_saves();
    for (at, error) in [(11, Error::Unsupported), (0, Error::InvalidMagic)] {
        let mut s = Ram(file.clone());
        s.0[at] = b'2';
        for head in [None, head] {
            let mut k = ring(head);
            assert_eq!(Project::last_complete(&mut s, &mut k).err(), Some(error));
        }
        assert_eq!(Project::resume(&mut s, &mut ring(head)).err(), Some(error));
    }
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

/// Keeps every write since the last flush apart, as a disk cache does.
struct Cache(Ram, Writes, Vec<(Ram, Writes)>);
type Writes = Vec<(u64, Vec<u8>)>;
impl Storage for Cache {
    fn extent(&self) -> Result<u64> {
        self.0.extent()
    }
    fn read(&mut self, at: u64, out: &mut [u8]) -> Result<()> {
        self.0.read(at, out)
    }
    fn write(&mut self, at: u64, data: &[u8]) -> Result<()> {
        for (i, sector) in data.chunks(PAGE).enumerate() {
            self.1.push((at + (i * PAGE) as u64, sector.to_vec()));
        }
        self.0.write(at, data)
    }
    fn trim(&mut self, n: u64) -> Result<()> {
        self.0.trim(n)
    }
    fn flush(&mut self) -> Result<()> {
        // Everything before this flush, and what it had to write.
        let mut before = self
            .2
            .last()
            .map_or(Ram(Vec::new()), |l| Ram(l.0 .0.clone()));
        if let Some((_, writes)) = self.2.last() {
            for (at, data) in writes {
                before.write(*at, data)?;
            }
        }
        self.2.push((before, core::mem::take(&mut self.1)));
        Ok(())
    }
}
#[test]
fn a_power_cut_never_looks_like_damage_whichever_sectors_reached_the_disk() {
    let [_, (Ram(file), head), _] = three_saves();
    let start = vec![(0, file.clone())];
    let mut s = Cache(
        Ram(file.clone()),
        Vec::new(),
        vec![(Ram(Vec::new()), start)],
    );
    let mut k = ring(head);
    let next = Input {
        kind: TABLE,
        data: b"third!",
    };
    let p = Project::open(&mut s, &mut k).unwrap();
    p.replace(&mut s, &mut k, next).unwrap();
    let (mut removed, mut later) = (0, 0);
    for (before, writes) in &s.2[1..] {
        assert!(writes.len() <= 10);
        for mask in 0..1u32 << writes.len() {
            let mut disk = Ram(before.0.clone());
            for (i, (at, data)) in writes.iter().enumerate() {
                let end = *at as usize + data.len();
                disk.0.resize(disk.0.len().max(end), 0);
                if mask >> i & 1 == 1 {
                    disk.write(*at, data).unwrap();
                }
            }
            match recover_with(&disk.0, head) {
                (after, None) => {
                    assert_eq!(after, file);
                    removed += 1;
                }
                (after, Some(Error::Later(_))) => {
                    assert_eq!(after, disk.0);
                    later += 1;
                }
                (_, error) => panic!("{mask:b}: {error:?}"),
            }
        }
    }
    assert!(removed > 8 && later == 1);
}
