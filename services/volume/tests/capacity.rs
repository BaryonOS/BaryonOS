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
const DOCUMENTS: usize = 512;
const SMALL: usize = 3 * 1024;
/// A document that a person edits, and one that is only stored and shown, such as a photo.
const EDITED: usize = 1024 * 1024;
const STORED: usize = 8 * 1024 * 1024;
/// An installer clears this many sectors of the data partition (#1623).
const CLEARED: u64 = 7_240;
/// Calls to the disk that a first start on a blank partition may take. Today a volume of 2 MiB
/// takes this many, which is 30 to 40 seconds on a slow emulated machine.
const FIRST_START_CALLS: usize = 4_000;

type Sector = [u8; SECTOR];

/// A sparse disk with a write cache. Only flushed writes are sure to survive a power cut.
#[derive(Clone)]
struct Sparse {
    sectors: u64,
    durable: HashMap<u64, Sector>,
    pending: Vec<(u64, Sector)>,
    calls: usize,
    changes: usize,
    cut_at: Option<usize>,
    /// This change is confirmed and never happens.
    lost: Option<usize>,
}
impl Sparse {
    fn new(sectors: u64) -> Self {
        Self {
            sectors,
            durable: HashMap::new(),
            pending: Vec::new(),
            calls: 0,
            changes: 0,
            cut_at: None,
            lost: None,
        }
    }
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
            ..Self::new(self.sectors)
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
        assert!(sector < self.sectors, "read outside the partition");
        self.calls += 1;
        *buffer = match self.pending.iter().rev().find(|(at, _)| *at == sector) {
            Some((_, data)) => *data,
            None => self.durable.get(&sector).copied().unwrap_or([0; SECTOR]),
        };
        Ok(())
    }
    fn write(&mut self, sector: u64, buffer: &Sector) -> Result<(), Status> {
        assert!(sector < self.sectors, "write outside the partition");
        self.change()?;
        if self.lost != Some(self.changes) {
            self.pending.push((sector, *buffer));
        }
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
    fn open(disk: Sparse) -> Result<Option<Self>, Box<(Status, Sparse)>> {
        let sectors = disk.sectors;
        let mut volume = Self {
            service: Box::new(Service::new(3, Table::EMPTY, false)),
            disk,
            domain: 0,
        };
        match volume.service.mount_or_refuse(&mut volume.disk, sectors) {
            Ok(false) => Ok(Some(volume)),
            Ok(true) => Ok(None),
            Err(status) => Err(Box::new((status, volume.disk))),
        }
    }
    fn client(&mut self) -> Client<&mut Self> {
        Client::new(self, 3, 1)
    }
    /// The number of a document of a person. The first eight keep the numbers of today; 8 to 31
    /// belong to an app, the system and projects.
    fn object(document: usize) -> u64 {
        document as u64 + if document < 8 { 0 } else { 24 }
    }
    fn revision(&mut self, document: usize) -> Result<u64, Status> {
        match self.client().stat(Self::object(document)) {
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
                Self::object(document),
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
        let object = Self::object(document);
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
        let object = Self::object(document);
        let revision = self.revision(document)?;
        let revision = self.client().delete(object, revision).map_err(|e| e.0)?;
        self.client()
            .purge(object, revision)
            .map(|_| ())
            .map_err(|e| e.0)
    }
    /// The largest document that fits now, from the service. Today no request answers this.
    fn largest(&mut self) -> Result<usize, Status> {
        Err(Status::NoSys)
    }
    /// Whether the last change can be missing, from the service. Today no request answers this.
    fn change_may_be_missing(&mut self) -> Result<bool, Status> {
        Err(Status::NoSys)
    }
    /// The free bytes that a person sees. Today no request answers this.
    fn free(&mut self) -> Result<u64, Status> {
        Err(Status::NoSys)
    }
}

/// Small letters, so that the image can show the text. Each document and text differs.
fn letter(document: usize, text: u64, offset: usize) -> u8 {
    let seed = (document as u64) << 40 ^ text << 32 ^ offset as u64;
    let mixed = (seed ^ seed >> 29).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    b'a' + ((mixed ^ mixed >> 32).wrapping_mul(0xbf58_476d_1ce4_e5b9) >> 40) as u8 % 26
}
fn text(document: usize, text: u64, length: usize) -> Vec<u8> {
    (0..length).map(|at| letter(document, text, at)).collect()
}
fn blank() -> Volume {
    open(Sparse::new(PARTITION))
}
fn open(disk: Sparse) -> Volume {
    match Volume::open(disk) {
        Ok(Some(volume)) => volume,
        Ok(None) => panic!("our own volume was refused"),
        Err(refusal) => panic!("the volume does not open: {:?}", refusal.0),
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

/// The service names the limit. Both sides of it are tried.
#[test]
fn a_large_document_is_kept_and_the_limit_is_exact() {
    let mut volume = blank();
    let largest = volume.largest().unwrap();
    assert!(largest >= EDITED, "the limit is {largest} bytes");
    volume.save(0, 1, SMALL).unwrap();
    volume.save(1, 1, SMALL).unwrap();
    let largest = volume.largest().unwrap();
    assert!(volume.save(1, 2, largest + 1).is_err());
    volume.save(1, 3, largest).unwrap();
    let expected = Expected::from([(0, (1, SMALL)), (1, (3, largest))]);
    same(&mut restart(volume), &expected);
}
#[test]
fn a_photo_is_kept() {
    let mut volume = blank();
    volume.save(0, 1, STORED).unwrap();
    same(&mut restart(volume), &Expected::from([(0, (1, STORED))]));
}

/// Fill the disk, look at everything, make room and use it again. A leak of space shows as a
/// later round that holds less.
#[test]
fn a_full_volume_loses_nothing_and_gives_its_space_back() {
    let mut volume = blank();
    let mut counts = Vec::new();
    for round in 1..=3 {
        let mut expected = Expected::new();
        let refusal = loop {
            let document = expected.len();
            match volume.save(document, round, EDITED) {
                Ok(()) => expected.insert(document, (round, EDITED)),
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
    volume.save(0, 1, EDITED).unwrap();
    assert!(volume.free().unwrap() <= empty - EDITED as u64);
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

/// The first start is quick on a disk of any size. It refuses other data in the range that an
/// installer clears; behind it, the type of the partition is the permission.
#[test]
fn a_first_start_is_quick_and_refuses_foreign_data() {
    for sector in [0, 5, 1_000, 4_000, CLEARED - 1] {
        let mut disk = Sparse::new(PARTITION);
        disk.durable.insert(sector, [0x5a; SECTOR]);
        let after = match Volume::open(disk) {
            Ok(Some(_)) => panic!("sector {sector} with foreign data is taken over"),
            Ok(None) => continue,
            Err(refusal) => refusal.1,
        };
        assert_eq!(after.changes, 0, "sector {sector}: a refused disk changed");
    }
    for sectors in [PARTITION, 4 << 31] {
        let mut volume = open(Sparse::new(sectors));
        assert!(
            volume.disk.calls <= FIRST_START_CALLS,
            "{}",
            volume.disk.calls
        );
        volume.save(0, 1, SMALL).unwrap();
        same(&mut restart(volume), &Expected::from([(0, (1, SMALL))]));
    }
    assert!(size_of::<Service>() <= 512 * 1024);
}

/// A confirmed save can be lost to damage of the newest table. The volume then opens with the
/// older text and says so, until the next save.
#[test]
fn a_lost_change_is_reported() {
    let mut volume = blank();
    volume.save(0, 1, SMALL).unwrap();
    let before = restart(volume).disk;
    let mut volume = open(before.clone());
    volume.save(0, 2, SMALL).unwrap();
    let last = restart(volume).disk;
    let mut lost = 0;
    for (sector, data) in &last.durable {
        if before.durable.get(sector) == Some(data) {
            continue;
        }
        let mut disk = last.clone();
        disk.durable.get_mut(sector).unwrap()[60] ^= 1;
        let Ok(Some(mut after)) = Volume::open(disk) else {
            continue;
        };
        if after.load(0) != Ok(text(0, 1, SMALL)) {
            continue;
        }
        lost += 1;
        assert_eq!(after.change_may_be_missing(), Ok(true), "sector {sector}");
        after.save(0, 3, SMALL).unwrap();
        assert_eq!(restart(after).change_may_be_missing(), Ok(false));
    }
    assert!(lost > 0, "no damage brought the older text back");
    assert_eq!(open(last).change_may_be_missing(), Ok(false));
}

/// What each of the first documents shows: the number of its own text, or nothing. Any other
/// content is a failure.
fn shown(volume: &mut Volume, documents: usize, texts: u64) -> Vec<Option<u64>> {
    (0..documents)
        .map(|document| {
            let found = volume.load(document).ok()?;
            let number = (1..=texts).find(|n| found == text(document, *n, found.len()));
            assert!(number.is_some(), "document {document} shows a strange text");
            number
        })
        .collect()
}

/// After damage and a power cut a volume may show an older text. It must not change its mind
/// later: a page of the interrupted save must not come back when other documents are saved.
#[test]
fn what_a_volume_shows_does_not_change_by_itself() {
    const SOME: usize = 7;
    let mut volume = blank();
    fill(&mut volume, SOME, SMALL);
    let before = restart(volume).disk;
    let mut volume = open(before.clone());
    volume.save(0, 2, SMALL).unwrap();
    let last = restart(volume).disk;
    let written: Vec<u64> = last
        .durable
        .iter()
        .filter(|(sector, data)| before.durable.get(sector) != Some(data))
        .map(|(sector, _)| *sector)
        .collect();
    let mut cut = 0;
    loop {
        let mut run = open(last.clone());
        run.disk.cut_at = Some(run.disk.changes + cut);
        let done = run.save(1, 2, SMALL).is_ok();
        let image = run.disk.after_cut(run.disk.pending.len(), false);
        for sector in &written {
            let mut disk = image.clone();
            disk.durable.get_mut(sector).unwrap()[60] ^= 1;
            let Ok(Some(mut after)) = Volume::open(disk) else {
                continue; // A refusal shows nothing.
            };
            let first = shown(&mut after, SOME, 2);
            for number in 1..=4 {
                // Document 7 is a new one; the others are not touched.
                if after.save(SOME, number, SMALL).is_err() {
                    break;
                }
                after = restart(after);
                assert_eq!(
                    shown(&mut after, SOME, 2),
                    first,
                    "cut {cut}, sector {sector}"
                );
            }
        }
        if done {
            break;
        }
        cut += 1;
    }
}

/// A drive that confirms a write and loses it may cost a document or its last text. It never
/// shows the text of another document, or of the previous installation on the same disk.
#[test]
fn a_lost_write_never_shows_another_document() {
    const SOME: usize = 7;
    let mut previous = blank();
    for document in 0..SOME {
        previous.save(document, 90, SMALL).unwrap();
        previous.save(document, 91, SMALL).unwrap();
    }
    let mut disk = restart(previous).disk;
    disk.durable.retain(|sector, _| *sector >= CLEARED);
    let steps = |volume: &mut Volume, lost: Option<usize>| -> Result<(), Status> {
        volume.disk.lost = lost;
        for number in 1..=3 {
            for document in 0..SOME {
                volume.save(document, number, SMALL)?;
            }
        }
        Ok(())
    };
    let mut run = open(disk.clone());
    steps(&mut run, None).unwrap();
    assert!(shown(&mut run, SOME, 3) == vec![Some(3); SOME]);
    for lost in 1..=run.disk.changes {
        let mut run = open(disk.clone());
        // An error after the loss is honest.
        let _ = steps(&mut run, Some(lost));
        let all = run.disk.pending.len();
        if let Ok(Some(mut after)) = Volume::open(run.disk.after_cut(all, false)) {
            shown(&mut after, SOME, 3);
        }
    }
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
    let mut disk = Sparse::new(PARTITION);
    for record in bytes.as_chunks::<{ 8 + SECTOR }>().0 {
        let sector = u64::from_le_bytes(record[..8].try_into().unwrap());
        disk.durable.insert(sector, record[8..].try_into().unwrap());
    }
    disk
}
/// The old volumes were written with these texts.
fn old_text(document: usize, text: u64, length: usize) -> Vec<u8> {
    let first = document * 31 + text as usize * 7;
    (0..length)
        .map(|at| (first + at * 13 + at / 251 + at / 65_521) as u8)
        .collect()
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
                    found == old_text(object as usize, number, length),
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
                Err(refusal) => (refusal.1, false),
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

/// The two halves of the run on the release image: `tools/run_volume_capacity.py` writes the
/// volume into the data partition, edits document 0 on the image, cuts the power and reads back.
fn native(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"))
}
#[test]
#[ignore = "used by tools/run_volume_capacity.py"]
fn write_for_the_image() {
    let mut volume = blank();
    fill(
        &mut volume,
        native("CAPACITY_DOCUMENTS").parse().unwrap(),
        SMALL,
    );
    let revision = volume.revision(0).unwrap();
    volume
        .client()
        .write(0, revision, b"document-0", 6, |offset, out| {
            out.copy_from_slice(&b"baryon"[offset..offset + out.len()])
        })
        .unwrap();
    let disk = restart(volume).disk;
    let mut image = vec![0; PARTITION as usize * SECTOR];
    for (sector, data) in &disk.durable {
        image[*sector as usize * SECTOR..][..SECTOR].copy_from_slice(data);
    }
    std::fs::write(native("CAPACITY_VOLUME"), image).unwrap();
}
#[test]
#[ignore = "used by tools/run_volume_capacity.py"]
fn read_after_the_image() {
    let image = std::fs::read(native("CAPACITY_VOLUME")).unwrap();
    let mut disk = Sparse::new(PARTITION);
    for (sector, data) in image.as_chunks::<SECTOR>().0.iter().enumerate() {
        if *data != [0; SECTOR] {
            disk.durable.insert(sector as u64, *data);
        }
    }
    let mut volume = open(disk);
    let documents = native("CAPACITY_DOCUMENTS").parse().unwrap();
    same(
        &mut volume,
        &(1..documents).map(|n| (n, (1, SMALL))).collect(),
    );
    let edited = String::from_utf8(volume.load(0).unwrap()).unwrap();
    assert!(
        native("CAPACITY_EDITED")
            .split(',')
            .any(|text| text == edited),
        "document 0 holds {edited:?}"
    );
}
