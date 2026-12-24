use super::*;

#[derive(Clone, Default)]
struct Ram(Vec<u8>);
impl Storage for Ram {
    fn extent(&self) -> Result<u64> {
        Ok(self.0.len() as u64)
    }
    fn read(&mut self, at: u64, out: &mut [u8]) -> Result<()> {
        let at = at as usize;
        out.copy_from_slice(self.0.get(at..at + out.len()).ok_or(Error::Io)?);
        Ok(())
    }
    fn write(&mut self, at: u64, data: &[u8]) -> Result<()> {
        let at = at as usize;
        self.0.resize(self.0.len().max(at + data.len()), 0);
        self.0[at..at + data.len()].copy_from_slice(data);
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
#[derive(Clone, Default)]
struct Ring {
    head: Option<Head>,
    serial: u64,
}
impl Keyring for Ring {
    fn random(&mut self, out: &mut [u8]) -> Result<()> {
        self.serial += 1;
        blake3::Hasher::new()
            .update(&self.serial.to_le_bytes())
            .finalize_xof()
            .fill(out);
        Ok(())
    }
    fn wrap_new(&mut self, _: &[u8; 16]) -> Result<Vec<Envelope>> {
        Ok(vec![[0; 72]])
    }
    fn key(&mut self, id: &[u8; 16], _: &[Envelope], domain: Domain) -> Result<Secret> {
        Ok(derive(&Secret::new(*blake3::hash(id).as_bytes()), domain))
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
fn noise(seed: u64, n: usize) -> Vec<u8> {
    let mut out = vec![0; n];
    blake3::Hasher::new()
        .update(&seed.to_le_bytes())
        .finalize_xof()
        .fill(&mut out);
    out
}
const KINDS: [u16; 3] = [INDEX, TABLE, IMAGE];
/// Two confirmed saves, then a third: (file and keys after two, after three).
fn saves(parity: bool) -> ((Ram, Ring), (Ram, Ring)) {
    let (mut s, mut k) = (Ram::default(), Ring::default());
    let image = noise(1, 3000);
    let mut parts = [
        (INDEX, &b"dune\tnotes\n"[..]),
        (TABLE, b"one"),
        (IMAGE, &image),
    ]
    .into_iter();
    let mut p = Project::create(&mut s, &mut k, parity, |b| {
        Ok(parts.next().map(|(t, d)| {
            b[..d.len()].copy_from_slice(d);
            (t, d.len())
        }))
    })
    .unwrap();
    let edit = |p: Project, s: &mut Ram, k: &mut Ring, data: &[u8]| {
        p.replace(s, k, Input { kind: TABLE, data }).unwrap()
    };
    p = edit(p, &mut s, &mut k, &noise(2, 1500));
    let two = (s.clone(), k.clone());
    edit(p, &mut s, &mut k, &noise(3, 1500));
    (two, (s, k))
}
fn all(p: &Project, s: &mut Ram, k: &mut impl Keyring) -> Vec<Result<Bytes>> {
    KINDS.map(|kind| p.read(s, k, kind, 0)).into()
}
fn good((s, k): &(Ram, Ring)) -> Vec<Result<Bytes>> {
    let (mut s, mut k) = (s.clone(), k.clone());
    let p = Project::open(&mut s, &mut k).unwrap();
    let parts = all(&p, &mut s, &mut k);
    assert!(parts.iter().all(Result::is_ok));
    parts
}

#[test]
fn a_save_cut_at_every_byte_keeps_the_confirmed_version() {
    for parity in [false, true] {
        let (two, three) = saves(parity);
        let want = good(&two);
        for cut in two.0 .0.len()..=three.0 .0.len() {
            let mut s = Ram(three.0 .0[..cut].to_vec());
            let mut k = two.1.clone();
            let p = resume(&mut s, &mut k).unwrap();
            assert_eq!(all(&p, &mut s, &mut k), want);
            assert_eq!(s.0.len(), cut, "nothing is written before the check");
            settle(&mut s, &k, one_pass).unwrap();
            assert_eq!(s.0, two.0 .0);
            // The old recovery ends in the same bytes.
            if cut % 97 == 0 {
                let mut old = Ram(three.0 .0[..cut].to_vec());
                Project::recover(&mut old, &mut k).unwrap();
                assert_eq!(old.0, s.0);
            }
        }
    }
}
#[test]
fn damage_is_never_returned_as_content() {
    let (two, three) = saves(false);
    let want = good(&two);
    let end = two.0 .0.len();
    for at in 0..end {
        let mut s = three.0.clone();
        s.0[at] ^= 0x41;
        let mut k = two.1.clone();
        if let Ok(p) = resume(&mut s, &mut k) {
            for (got, good) in all(&p, &mut s, &mut k).iter().zip(&want) {
                assert!(got == good || *got == Err(Error::Integrity), "byte {at}");
            }
        }
        // The full check finds every changed byte and then removes nothing.
        let before = s.0.clone();
        assert!(settle(&mut s, &k, one_pass).is_err(), "byte {at}");
        assert_eq!(s.0, before);
        // Same verdict as the check with keys.
        assert!(Project::recover(&mut s, &mut k).is_err(), "byte {at}");
    }
}
#[test]
fn a_shorter_or_older_file_is_refused() {
    let (two, three) = saves(false);
    for n in 0..three.0 .0.len() {
        let mut s = Ram(three.0 .0[..n].to_vec());
        let mut k = three.1.clone();
        assert_eq!(resume(&mut s, &mut k).err(), Some(Error::Rollback));
    }
    let (mut s, mut k) = (two.0, three.1);
    s.0.resize(three.0 .0.len(), 0);
    assert_eq!(resume(&mut s, &mut k).err(), Some(Error::Rollback));
}
#[test]
fn without_a_head_any_mix_of_written_sectors_gives_a_whole_version() {
    // The disk may keep any subset of the sectors of the unfinished save.
    let (two, three) = saves(false);
    let (old, new) = (good(&two), good(&three));
    let start = two.0 .0.len();
    let sectors = (three.0 .0.len() - start) / PAGE;
    assert!(sectors <= 10);
    for mask in 0..1u32 << sectors {
        let mut s = three.0.clone();
        for i in (0..sectors).filter(|i| mask >> i & 1 == 0) {
            s.0[start + i * PAGE..][..PAGE].fill(0);
        }
        let mut k = Ring::default();
        let (head, p) = find(&mut s, &mut k).unwrap();
        let whole = mask + 1 == 1 << sectors;
        assert_eq!(head, if whole { &three.1 } else { &two.1 }.head.unwrap());
        let got = all(&p, &mut s, &mut Found(&mut k, head));
        assert_eq!(&got, if whole { &new } else { &old }, "{mask:b}");
    }
}
#[test]
fn without_a_head_damage_gives_an_older_whole_version_or_an_error() {
    let (two, three) = saves(false);
    let versions = [good(&three), good(&two)];
    for at in 0..three.0 .0.len() {
        let mut s = three.0.clone();
        s.0[at] ^= 0x41;
        let mut k = Ring::default();
        let Ok((head, p)) = find(&mut s, &mut k) else {
            assert!(at < PAGE, "only a damaged header leaves nothing: byte {at}");
            continue;
        };
        let want = &versions[usize::from(head != three.1.head.unwrap())];
        for (got, good) in all(&p, &mut s, &mut Found(&mut k, head)).iter().zip(want) {
            assert!(got == good || *got == Err(Error::Integrity), "byte {at}");
        }
        assert_eq!(
            check_all(&mut s, head, one_pass).is_ok(),
            at >= head.end as usize
        );
        let kept = if at >= two.0 .0.len() { &two } else { &three };
        assert_eq!(head, kept.1.head.unwrap());
    }
}
#[test]
fn planted_footers_cannot_keep_the_search_busy() {
    let (two, _) = saves(false);
    let footer = two.0 .0[two.0 .0.len() - PAGE..].to_vec();
    let mut s = two.0;
    for _ in 0..=CANDIDATES {
        s.0.extend_from_slice(&footer);
    }
    assert_eq!(
        find(&mut s, &mut Ring::default()).err(),
        Some(Error::TooLarge)
    );
}
