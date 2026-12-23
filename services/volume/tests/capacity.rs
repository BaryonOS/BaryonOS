//! Acceptance of #1658: the volume uses its whole partition.
//!
//! The tests speak to the service only through [`Volume`]: how a document is addressed, which
//! sizes are promised and where the free space is read. The layout on the disk is not looked at,
//! so it stays the choice of the design. Host tests on a simulated disk; no native evidence.
#![cfg(not(coverage))]
use std::collections::{BTreeMap, HashMap};
use volume_core::{
    client::{Client, Transport},
    service::Service,
    table::Table,
    wire, Disk, Status, SECTOR,
};

/// The data partition of a 256 MiB installation, in sectors (`tools/install_disk.py`).
const PARTITION: u64 = 190_464;
const DOCUMENTS: usize = 500;
const SMALL: usize = 3 * 1024;
const LARGE: usize = 8 * 1024 * 1024;
/// Calls to the disk that a first start on a blank partition may take. Today a volume of 2 MiB
/// takes this many, which is 30 to 40 seconds on a slow emulated machine.
const FIRST_START_CALLS: usize = 4_000;

type Sector = [u8; SECTOR];

/// A sparse disk with a write cache. Only flushed writes are sure to survive a power cut.
#[derive(Clone, Default)]
struct Sparse {
    durable: HashMap<u64, Sector>,
    pending: Vec<(u64, Sector)>,
    calls: usize,
    changes: usize,
    cut_at: Option<usize>,
}
impl Sparse {
    fn change(&mut self) -> Result<(), Status> {
        self.calls += 1;
        self.changes += 1;
        match self.cut_at {
            Some(at) if self.changes > at => Err(Status::Io),
            _ => Ok(()),
        }
    }
    /// The disk after a power cut that kept `keep` unflushed writes and half of the next one.
    fn after_cut(&self, keep: usize, torn: bool) -> Self {
        let mut durable = self.durable.clone();
        for (sector, data) in &self.pending[..keep] {
            durable.insert(*sector, *data);
        }
        if let (true, Some((sector, data))) = (torn, self.pending.get(keep)) {
            let old = durable.entry(*sector).or_insert([0; SECTOR]);
            old[..SECTOR / 2].copy_from_slice(&data[..SECTOR / 2]);
        }
        Self {
            durable,
            ..Self::default()
        }
    }
    /// Every state that a cut can leave behind and that this test looks at.
    fn cuts(&self) -> Vec<Self> {
        let all = self.pending.len();
        let mut images = vec![self.after_cut(0, false), self.after_cut(all, false)];
        if all > 0 {
            images.push(self.after_cut(all - 1, true));
            images.push(self.after_cut(all / 2, true));
            // A disk may also keep later writes and lose an earlier one.
            for lost in [0, all / 2] {
                let mut disk = self.clone();
                disk.pending.remove(lost);
                images.push(disk.after_cut(all - 1, false));
            }
        }
        images
    }
}
impl Disk for Sparse {
    fn read(&mut self, sector: u64, buffer: &mut Sector) -> Result<(), Status> {
        assert!(sector < PARTITION, "read outside the partition");
        self.calls += 1;
        *buffer = match self.pending.iter().rev().find(|(at, _)| *at == sector) {
            Some((_, data)) => *data,
            None => self.durable.get(&sector).copied().unwrap_or([0; SECTOR]),
        };
        Ok(())
    }
    fn write(&mut self, sector: u64, buffer: &Sector) -> Result<(), Status> {
        assert!(sector < PARTITION, "write outside the partition");
        self.change()?;
        self.pending.push((sector, *buffer));
        Ok(())
    }
    fn flush(&mut self) -> Result<(), Status> {
        self.change()?;
        self.durable.extend(self.pending.drain(..));
        Ok(())
    }
}

/// The interface under test. Everything that the design of #1658 may change is in this block.
struct Volume {
    service: Box<Service>,
    disk: Sparse,
    /// Whose documents: 0 is a person, 1 an app, 2 the system and 3 a protected project.
    domain: usize,
}
impl Transport for &mut Volume {
    fn call(&mut self, request: &[u8; wire::SIZE]) -> Result<[u8; wire::SIZE], Status> {
        Ok(self.service.handle(self.domain, request, &mut self.disk))
    }
}
impl Volume {
    /// `None` when the disk holds something that is not a volume of ours.
    fn open(disk: Sparse) -> Result<Option<Self>, (Status, Sparse)> {
        let mut volume = Self {
            service: Box::new(Service::new(3, Table::EMPTY, false)),
            disk,
            domain: 0,
        };
        match volume.service.mount_or_refuse(&mut volume.disk, PARTITION) {
            Ok(false) => Ok(Some(volume)),
            Ok(true) => Ok(None),
            Err(status) => Err((status, volume.disk)),
        }
    }
    fn client(&mut self) -> Client<&mut Self> {
        Client::new(self, 3, 1)
    }
    /// The number of a document of a person. Today there are eight.
    fn object(document: usize) -> Result<u64, Status> {
        if document < volume_core::PER_DOMAIN {
            Ok(document as u64)
        } else {
            Err(Status::Full)
        }
    }
    fn revision(&mut self, document: usize) -> Result<u64, Status> {
        match self.client().stat(Self::object(document)?) {
            Ok(stat) => Ok(stat.revision),
            Err((Status::NotFound, revision)) => Ok(revision),
            Err((status, _)) => Err(status),
        }
    }
    /// Save the text number `text` of `length` bytes.
    fn save(&mut self, document: usize, text: u64, length: usize) -> Result<(), Status> {
        let expected = self.revision(document)?;
        let name = format!("document-{document}");
        self.client()
            .write(
                Self::object(document)?,
                expected,
                name.as_bytes(),
                length,
                |offset, out| {
                    for (at, byte) in out.iter_mut().enumerate() {
                        *byte = letter(document, text, offset + at);
                    }
                },
            )
            .map(|_| ())
    }
    fn load(&mut self, document: usize) -> Result<Vec<u8>, Status> {
        let object = Self::object(document)?;
        let stat = self.client().stat(object).map_err(|(status, _)| status)?;
        assert_eq!(
            &stat.name[..stat.name_length],
            format!("document-{document}").as_bytes()
        );
        let mut text = vec![0; stat.length];
        self.client()
            .read(object, stat.revision, stat.length, |offset, bytes| {
                text[offset..offset + bytes.len()].copy_from_slice(bytes)
            })?;
        Ok(text)
    }
    fn remove(&mut self, document: usize) -> Result<(), Status> {
        let object = Self::object(document)?;
        let revision = self.revision(document)?;
        let revision = self.client().delete(object, revision).map_err(|e| e.0)?;
        self.client()
            .purge(object, revision)
            .map(|_| ())
            .map_err(|e| e.0)
    }
    /// The largest document that the volume promises to keep.
    fn largest() -> usize {
        volume_core::MAX_LENGTH
    }
    /// The free bytes that a person sees. Today no request answers this.
    fn free(&mut self) -> Result<u64, Status> {
        Err(Status::NoSys)
    }
}

fn letter(document: usize, text: u64, offset: usize) -> u8 {
    (document * 31 + text as usize * 7 + offset * 13 + offset / 251 + offset / 65_521) as u8
}
fn text(document: usize, text: u64, length: usize) -> Vec<u8> {
    (0..length).map(|at| letter(document, text, at)).collect()
}
fn blank() -> Volume {
    open(Sparse::default())
}
fn open(disk: Sparse) -> Volume {
    match Volume::open(disk) {
        Ok(Some(volume)) => volume,
        Ok(None) => panic!("our own volume was refused"),
        Err((status, _)) => panic!("the volume does not open: {status:?}"),
    }
}
/// A normal end: everything that was written reached the disk.
fn restart(volume: Volume) -> Volume {
    let all = volume.disk.pending.len();
    open(volume.disk.after_cut(all, false))
}

/// The documents that a volume must hold: number, text and length.
type Expected = BTreeMap<usize, (u64, usize)>;

fn fill(volume: &mut Volume, documents: usize, length: usize) -> Expected {
    (0..documents)
        .map(|document| {
            if let Err(status) = volume.save(document, 1, length) {
                panic!("document {document} of {documents} is refused: {status:?}");
            }
            (document, (1, length))
        })
        .collect()
}
fn same(volume: &mut Volume, expected: &Expected) {
    for (&document, &(number, length)) in expected {
        let found = volume.load(document);
        assert!(
            found.as_deref() == Ok(&text(document, number, length)[..]),
            "document {document} changed: {:?}",
            found.map(|text| text.len())
        );
    }
}

#[test]
fn hundreds_of_documents_survive_a_restart() {
    let mut volume = blank();
    let expected = fill(&mut volume, DOCUMENTS, SMALL);
    same(&mut restart(volume), &expected);
}

#[test]
fn a_large_document_is_kept_and_the_limit_is_exact() {
    let largest = Volume::largest();
    assert!(largest >= LARGE, "the limit is {largest} bytes");
    let mut volume = blank();
    volume.save(0, 1, SMALL).unwrap();
    volume.save(1, 1, largest).unwrap();
    assert!(volume.save(1, 2, largest + 1).is_err());
    let expected = Expected::from([(0, (1, SMALL)), (1, (1, largest))]);
    same(&mut restart(volume), &expected);
}

/// Fill the disk, look at everything, make room and use it again. A leak of space shows as a
/// later round that holds less.
#[test]
fn a_full_volume_loses_nothing_and_gives_its_space_back() {
    const LENGTH: usize = 1024 * 1024;
    let mut volume = blank();
    let mut counts = Vec::new();
    for round in 1..=3 {
        let mut expected = Expected::new();
        let refusal = loop {
            let document = expected.len();
            match volume.save(document, round, LENGTH) {
                Ok(()) => expected.insert(document, (round, LENGTH)),
                Err(status) => break status,
            };
        };
        assert!(
            matches!(refusal, Status::Quota | Status::Full),
            "{refusal:?}"
        );
        volume = restart(volume);
        same(&mut volume, &expected);
        counts.push(expected.len());
        for document in expected.into_keys() {
            volume.remove(document).unwrap();
        }
        volume = restart(volume);
    }
    // At least half of the 93 MiB is for the documents themselves.
    assert!(counts[0] >= 46, "{counts:?} documents of 1 MiB");
    assert!(counts.iter().all(|count| *count == counts[0]), "{counts:?}");
}

/// What the volume reports as free can really be used, and it follows a save and a removal.
#[test]
fn the_free_space_is_true() {
    let mut volume = blank();
    let empty = volume.free().unwrap();
    assert!(empty > PARTITION * SECTOR as u64 / 2 && empty <= PARTITION * SECTOR as u64);
    volume.save(0, 1, LARGE).unwrap();
    assert!(volume.free().unwrap() <= empty - LARGE as u64);
    volume.remove(0).unwrap();
    assert_eq!(volume.free().unwrap(), empty);
}

/// Cut the power at every change of the disk during one save on a volume with many documents.
#[test]
fn a_power_cut_leaves_the_old_or_the_new_text() {
    let mut volume = blank();
    let mut expected = fill(&mut volume, DOCUMENTS, SMALL);
    let volume = restart(volume);
    let (target, length) = (DOCUMENTS / 2, 5 * SMALL);
    expected.remove(&target);
    let (old, new) = (text(target, 1, SMALL), text(target, 2, length));
    let (mut cut, mut seen) = (0, [0; 2]);
    loop {
        let mut run = open(volume.disk.clone());
        run.disk.cut_at = Some(run.disk.changes + cut);
        let saved = run.save(target, 2, length).is_ok();
        for image in run.disk.cuts() {
            let mut after = open(image);
            let found = after.load(target).unwrap();
            assert!(found == old || found == new, "cut {cut}: mixed text");
            assert!(!saved || found == new, "cut {cut}: a saved text is lost");
            seen[usize::from(found == new)] += 1;
            // A few neighbours each time, and all of them now and then.
            if cut % 16 == 0 {
                same(&mut after, &expected);
            } else {
                let few = expected.iter().skip(cut % 40).step_by(40);
                same(&mut after, &few.map(|(k, v)| (*k, *v)).collect());
            }
            // The volume still works after the cut.
            after.save(target, 3, SMALL).unwrap();
        }
        if saved {
            break;
        }
        cut += 1;
    }
    assert!(
        cut > 4 && seen[0] > 0 && seen[1] > 0,
        "{cut} cuts, {seen:?}"
    );
}

/// One damaged sector harms at most one document, and never as a wrong text.
#[test]
fn a_damaged_sector_harms_one_document() {
    let mut volume = blank();
    let expected = fill(&mut volume, DOCUMENTS, SMALL);
    let volume = restart(volume);
    let mut used: Vec<u64> = volume.disk.durable.keys().copied().collect();
    used.sort_unstable();
    let places = used.iter().step_by(used.len() / 60);
    for (at, sector) in places.flat_map(|sector| [9, 70, 100, 200, 495].map(|at| (at, sector))) {
        let mut disk = volume.disk.clone();
        disk.durable.get_mut(sector).unwrap()[at] ^= 1;
        let mut after = open(disk);
        let harmed: Vec<_> = expected
            .iter()
            .filter(|(&document, &(number, length))| {
                let found = after.load(document);
                assert!(
                    found.is_err() || found == Ok(text(document, number, length)),
                    "sector {sector}, byte {at}: a wrong text is shown as good"
                );
                found.is_err()
            })
            .collect();
        assert!(
            harmed.len() <= 1,
            "sector {sector}, byte {at} harms {harmed:?}"
        );
    }
}

/// The first start on a blank partition is quick, and still refuses every disk with other data.
#[test]
fn a_first_start_is_quick_and_refuses_foreign_data() {
    for sector in [0, 5, 4_000, 60_000, PARTITION / 2 + 1, PARTITION - 1] {
        let mut disk = Sparse::default();
        disk.durable.insert(sector, [0x5a; SECTOR]);
        let after = match Volume::open(disk) {
            Ok(Some(_)) => panic!("sector {sector} with foreign data is taken over"),
            Ok(None) => continue,
            Err((_, disk)) => disk,
        };
        assert_eq!(after.changes, 0, "sector {sector}: a refused disk changed");
    }
    let calls = blank().disk.calls;
    assert!(calls <= FIRST_START_CALLS, "{calls} calls to the disk");
}

/// Volumes that the code of `a46d5f1c7` wrote, as records of a sector number and its bytes. The
/// first holds documents of a person and an app (table v2), the second also of the system (v4)
/// and the third also of a project (v5). They must never be made again with newer code.
const OLD: [(&[u8], usize); 3] = [
    (include_bytes!("fixtures/capacity/v2.bin"), 2),
    (include_bytes!("fixtures/capacity/v4.bin"), 3),
    (include_bytes!("fixtures/capacity/v5.bin"), 4),
];
/// Each part of an old volume holds these documents: three texts of the first, one of the second.
const OLD_LENGTHS: [usize; 2] = [5_000, 700];

fn old(bytes: &[u8]) -> Sparse {
    let mut disk = Sparse::default();
    for record in bytes.as_chunks::<{ 8 + SECTOR }>().0 {
        let sector = u64::from_le_bytes(record[..8].try_into().unwrap());
        disk.durable.insert(sector, record[8..].try_into().unwrap());
    }
    disk
}
/// Everything of an old volume is there: names, texts, earlier texts, labels and the collection.
fn all_old(volume: &mut Volume, domains: usize) {
    for domain in 0..domains {
        volume.domain = domain;
        let first = (domain * volume_core::PER_DOMAIN) as u64;
        for (at, length) in OLD_LENGTHS.into_iter().enumerate() {
            let object = first + at as u64;
            let stat = volume.client().stat(object).unwrap();
            assert_eq!(
                &stat.name[..stat.name_length],
                format!("old-{object}").as_bytes()
            );
            assert_eq!((stat.tags, stat.kind), (5 - 5 * at as u32, 1 - at as u16));
            // The system part keeps no earlier texts.
            let earlier = if at == 0 && domain != 2 { 2 } else { 0 };
            assert_eq!(stat.history_count, earlier, "{object}");
            for selector in 0..=stat.history_count {
                let mut found = vec![0; length];
                volume
                    .client()
                    .read_version(object, stat.revision, selector, length, |offset, bytes| {
                        found[offset..offset + bytes.len()].copy_from_slice(bytes)
                    })
                    .unwrap();
                let number = if at == 0 { 3 - selector as u64 } else { 1 };
                assert!(
                    found == text(object as usize, number, length),
                    "{object}: {selector}"
                );
            }
        }
        if domain < 2 {
            let info = volume.client().collection_stat(domain, 1).unwrap();
            assert_eq!(info.name(), b"old collection");
        }
    }
    volume.domain = 0;
}

/// A volume of today opens without loss, also when the power is cut during the change to the new
/// form, and then holds as much as a new one.
#[test]
fn an_old_volume_opens_without_loss() {
    for (bytes, domains) in OLD {
        let mut cut = 0;
        loop {
            let mut disk = old(bytes);
            disk.cut_at = Some(cut);
            let (disk, done) = match Volume::open(disk) {
                Ok(volume) => {
                    let mut volume = volume.expect("an old volume is refused");
                    let done = volume.save(DOCUMENTS - 1, 1, SMALL).is_ok();
                    (volume.disk, done)
                }
                Err((_, disk)) => (disk, false),
            };
            for image in disk.cuts() {
                let mut after = open(image);
                all_old(&mut after, domains);
                after.save(DOCUMENTS - 1, 2, SMALL).unwrap();
                let mut after = restart(after);
                all_old(&mut after, domains);
                same(&mut after, &Expected::from([(DOCUMENTS - 1, (2, SMALL))]));
            }
            if done {
                break;
            }
            cut += 1;
        }
        assert!(cut > 4, "{cut} cuts");
    }
}
