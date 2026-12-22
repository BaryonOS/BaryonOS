//! Stored files of both released profiles. Every later reader must open them.
//! A changed writer must not change these files: after a deliberate format
//! change, add new files and keep reading the old ones.
use super::*;
use snapshot::Snapshot;

const PROJECT: &[u8] = include_bytes!("../../fixtures/project-prv1.byuf");
const SNAPSHOT: &[u8] = include_bytes!("../../fixtures/snapshot-1.1s.byuf");
const ROOT: Hash = [
    194, 211, 99, 116, 201, 105, 71, 72, 192, 125, 60, 242, 190, 155, 229, 180, 144, 140, 190, 161,
    134, 202, 215, 59, 236, 106, 31, 7, 163, 61, 173, 120,
];
const PIN: Hash = [
    173, 23, 19, 243, 73, 147, 165, 77, 203, 136, 133, 110, 15, 123, 10, 140, 44, 156, 130, 63,
    119, 215, 169, 229, 148, 97, 126, 194, 136, 201, 109, 75,
];

const TERMS: &[u8] = b"orchard\tgolden\n";
const PIXELS: &[u8] = &[0x5a; 300];
const OTHER: &[u8] = b"\0unknown optional part\xff";

/// Long enough for deflate.
fn text(revision: u32) -> Vec<u8> {
    (0..60)
        .flat_map(|i| alloc::format!("Revision {revision}, line {i}\n").into_bytes())
        .collect()
}
fn parts(first: &[u8]) -> impl FnMut(&mut [u8]) -> Result<Option<(u16, usize)>> + '_ {
    let mut all = [
        (INDEX, TERMS),
        (TEXT, first),
        (IMAGE, PIXELS),
        (0x1004, OTHER),
    ]
    .into_iter();
    move |b| {
        Ok(all.next().map(|(kind, d)| {
            b[..d.len()].copy_from_slice(d);
            (kind, d.len())
        }))
    }
}
fn psk() -> Secret {
    Secret::new(hash(b"public key of the golden snapshot"))
}
fn write_project() -> (Vec<u8>, Head) {
    let (mut s, mut k) = (Ram::default(), Ring::default());
    let p = Project::create(&mut s, &mut k, true, parts(&text(1))).unwrap();
    let data = &text(2)[..];
    p.replace(&mut s, &mut k, Input { kind: TEXT, data })
        .unwrap();
    (s.0, k.head.unwrap())
}
fn write_snapshot() -> Vec<u8> {
    let (mut s, mut k) = (Ram::default(), Ring::default());
    Snapshot::create(&mut s, &psk(), &mut |b| k.random(b), parts(&text(1))).unwrap();
    s.0
}

#[test]
fn golden_project_still_opens() {
    let mut s = Ram(PROJECT.to_vec());
    let mut k = Ring {
        head: Some(Head {
            revision: 2,
            end: PROJECT.len() as u64,
            root: ROOT,
        }),
        ..Default::default()
    };
    let p = Project::open(&mut s, &mut k).unwrap();
    p.verify(&mut s, &mut k).unwrap();
    for (kind, data) in [(TEXT, &text(2)[..]), (IMAGE, PIXELS), (0x1004, OTHER)] {
        assert_eq!(&**p.read(&mut s, &mut k, kind, 0).unwrap(), data);
    }
    assert!(p.search(&mut s, &mut k, "orchard").unwrap());
    assert!(!p.search(&mut s, &mut k, "Revision").unwrap());
}
#[test]
fn golden_snapshot_still_opens() {
    let mut s = Ram(SNAPSHOT.to_vec());
    let p = Snapshot::open(&mut s, &psk(), Some(PIN)).unwrap();
    p.verify(&mut s).unwrap();
    for (kind, data) in [(TEXT, &text(1)[..]), (IMAGE, PIXELS), (0x1004, OTHER)] {
        assert_eq!(&**p.read(&mut s, kind, 0).unwrap(), data);
    }
    assert!(p.search(&mut s, "orchard").unwrap());
}
#[test]
fn writer_still_produces_the_golden_files() {
    let (project, head) = write_project();
    assert!(project == PROJECT && head.root == ROOT);
    assert!(write_snapshot() == SNAPSHOT);
}
