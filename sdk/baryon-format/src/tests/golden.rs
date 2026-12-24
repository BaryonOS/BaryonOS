//! Stored files of both released profiles. Every later reader must open them.
//! A changed writer must not change these files: after a deliberate format
//! change, add new files and keep reading the old ones. The first pair was written
//! with deflate level 1, the second with level 3.
use super::*;
use snapshot::Snapshot;

const PROJECT: &[u8] = include_bytes!("../../fixtures/project-prv1.byuf");
const PROJECT_3: &[u8] = include_bytes!("../../fixtures/project-prv1-level3.byuf");
const SNAPSHOT: &[u8] = include_bytes!("../../fixtures/snapshot-1.1s.byuf");
const SNAPSHOT_3: &[u8] = include_bytes!("../../fixtures/snapshot-1.1s-level3.byuf");
const ROOT: Hash = [
    194, 211, 99, 116, 201, 105, 71, 72, 192, 125, 60, 242, 190, 155, 229, 180, 144, 140, 190, 161,
    134, 202, 215, 59, 236, 106, 31, 7, 163, 61, 173, 120,
];
const PIN: Hash = [
    173, 23, 19, 243, 73, 147, 165, 77, 203, 136, 133, 110, 15, 123, 10, 140, 44, 156, 130, 63,
    119, 215, 169, 229, 148, 97, 126, 194, 136, 201, 109, 75,
];
const ROOT_3: Hash = [
    185, 123, 251, 181, 27, 213, 58, 186, 250, 189, 27, 193, 75, 31, 220, 220, 128, 110, 200, 242,
    132, 144, 244, 116, 184, 93, 9, 151, 79, 139, 83, 159,
];
const PIN_3: Hash = [
    1, 15, 243, 60, 131, 109, 150, 192, 149, 110, 17, 178, 8, 32, 110, 195, 52, 86, 92, 170, 143,
    105, 104, 7, 79, 15, 137, 226, 254, 141, 19, 138,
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
fn golden_projects_still_open() {
    for (file, root) in [(PROJECT, ROOT), (PROJECT_3, ROOT_3)] {
        open_project(file, root);
    }
}
fn open_project(file: &[u8], root: Hash) {
    let mut s = Ram(file.to_vec());
    let mut k = Ring {
        head: Some(Head {
            revision: 2,
            end: file.len() as u64,
            root,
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
fn golden_snapshots_still_open() {
    for (file, pin) in [(SNAPSHOT, PIN), (SNAPSHOT_3, PIN_3)] {
        open_snapshot(file, pin);
    }
}
fn open_snapshot(file: &[u8], pin: Hash) {
    let mut s = Ram(file.to_vec());
    let p = Snapshot::open(&mut s, &psk(), Some(pin)).unwrap();
    p.verify(&mut s).unwrap();
    for (kind, data) in [(TEXT, &text(1)[..]), (IMAGE, PIXELS), (0x1004, OTHER)] {
        assert_eq!(&**p.read(&mut s, kind, 0).unwrap(), data);
    }
    assert!(p.search(&mut s, "orchard").unwrap());
}
#[test]
fn writer_still_produces_the_golden_files() {
    let (project, head) = write_project();
    assert!(project == PROJECT_3 && head.root == ROOT_3);
    assert!(write_snapshot() == SNAPSHOT_3);
}
