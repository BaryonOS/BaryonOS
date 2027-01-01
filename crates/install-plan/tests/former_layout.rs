//! A medium meets a disk of another layout: it refuses, and it writes nothing
//! (ADR-KEPT-DISK-FORMAT-20261231, item 6).
use install_plan::{
    install, plan, revalidate_target, scan, Classification, DiskIdentity, Failure, Ids, Medium,
    Part, ReadOnlyTarget, WritableTarget, CHUNK, SECTOR,
};
use std::collections::BTreeMap;

#[allow(dead_code)]
#[path = "former/layout.rs"]
mod former;

/// Any value does: the look at a disk ends before the licence.
const LICENCE_VERSION: &str = "0.1-draft";
const LICENCE_SHA256: [u8; 32] = [1; 32];

const CAPACITY: u64 = install_plan::MIN_TARGET_SECTORS;

/// Every sector of the medium has bytes, so no place of a copy is empty.
struct Usb;
impl Usb {
    fn fill(first: u64, out: &mut [u8]) -> Option<usize> {
        for (sector, bytes) in (first..).zip(out.chunks_mut(SECTOR)) {
            bytes.fill(sector as u8 | 1);
            if sector == 0 {
                bytes[82..90].copy_from_slice(b"FAT32   ");
                bytes[510..].copy_from_slice(&[0x55, 0xaa]);
            }
        }
        Some(out.len())
    }
}
impl Medium for Usb {
    fn images(&self) -> [u32; 2] {
        [16, 24]
    }
    fn read(&mut self, _: Part, first: u64, out: &mut [u8]) -> Option<usize> {
        Self::fill(first, out)
    }
}
impl former::Medium for Usb {
    fn read(&mut self, _: former::Part, first: u64, out: &mut [u8]) -> Option<usize> {
        Self::fill(first, out)
    }
}

/// Only the sectors that are not zero.
#[derive(Clone, Default, Debug, PartialEq)]
struct Disk(BTreeMap<u64, [u8; SECTOR]>);
impl ReadOnlyTarget for &mut Disk {
    fn binding(&self) -> Option<(DiskIdentity, u64)> {
        Some((DiskIdentity::new(b"vm")?, CAPACITY))
    }
    fn read(&mut self, first: u64, out: &mut [u8]) -> Option<usize> {
        out.fill(0);
        for (sector, bytes) in self.0.range(first..first + (out.len() / SECTOR) as u64) {
            out[(sector - first) as usize * SECTOR..][..SECTOR].copy_from_slice(bytes);
        }
        Some(out.len())
    }
}
impl WritableTarget for &mut Disk {
    fn write(&mut self, first: u64, bytes: &[u8]) -> Option<()> {
        for (sector, bytes) in (first..).zip(bytes.chunks(SECTOR)) {
            if bytes.iter().any(|byte| *byte != 0) {
                self.0.insert(sector, bytes.try_into().unwrap());
            } else {
                self.0.remove(&sector);
            }
        }
        Some(())
    }
    fn flush(&mut self) -> Option<()> {
        Some(())
    }
}

fn random() -> [u8; 64] {
    core::array::from_fn(|i| i as u8)
}

/// Complete, or without the first header, which an installation writes last.
fn new_disk(complete: bool) -> Disk {
    let mut disk = Disk::default();
    let mut target = &mut disk;
    let entry = scan(&mut target, &mut Usb).unwrap();
    let consent = plan(&[entry], &entry.identity).unwrap().confirm().unwrap();
    let approved = revalidate_target(&[entry], consent, target, &mut Usb, |_| true).unwrap();
    let ids = Ids::from_random(random(), [7; 32]).unwrap();
    install(approved, &mut Usb, ids, |_| true).unwrap();
    if !complete {
        disk.0.remove(&1).unwrap();
    }
    disk
}

fn former_disk(complete: bool) -> Disk {
    let mut disk = Disk::default();
    let ids = former::Ids::from_random(random(), [7; 32]).unwrap();
    let mut bytes = [0; CHUNK * SECTOR];
    for first in (0..CAPACITY).step_by(CHUNK) {
        let bytes = &mut bytes[..(CAPACITY - first).min(CHUNK as u64) as usize * SECTOR];
        former::content(CAPACITY, &ids, &mut Usb, first, bytes).unwrap();
        (&mut disk).write(first, bytes).unwrap();
    }
    if !complete {
        disk.0.remove(&1).unwrap();
    }
    disk
}

fn former_kind(disk: &mut Disk, ranges: [core::ops::Range<u64>; 2]) -> Classification {
    former::classify(CAPACITY, ranges, &mut &mut *disk, &mut Usb, |_| true).unwrap()
}

#[test]
fn a_new_medium_refuses_a_disk_of_the_former_layout() {
    for complete in [true, false] {
        let mut disk = former_disk(complete);
        // Its own medium knows it, so this is what that installer leaves.
        let own = former_kind(&mut disk, [0..CAPACITY, 0..0]);
        assert_eq!(own, Classification::Interrupted);
        let before = disk.clone();
        let entry = scan(&mut &mut disk, &mut Usb).unwrap();
        assert_eq!(entry.classification, Classification::Unknown, "{complete}");
        assert!(plan(&[entry], &entry.identity).unwrap().confirm().is_none());
        assert_eq!(disk, before);
    }
}

#[test]
fn a_former_medium_refuses_a_new_disk() {
    for complete in [true, false] {
        let mut disk = new_disk(complete);
        let entry = scan(&mut &mut disk, &mut Usb).unwrap();
        assert_eq!(entry.classification, Classification::Interrupted);
        let before = disk.clone();
        // The short look for the list, and the complete one.
        for ranges in [former::ends(CAPACITY), [0..CAPACITY, 0..0]] {
            assert_eq!(former_kind(&mut disk, ranges), Classification::Unknown);
        }
        assert_eq!(disk, before);
    }
}
