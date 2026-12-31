//! One installed disk with the real sizes, made from fixed input. A disk that is kept has
//! these bytes, so its digest changes only with a new decision
//! (ADR-KEPT-DISK-FORMAT-20261231).
use install_plan::{
    install, plan, revalidate_target, scan, DiskIdentity, Ids, Medium, Part, ReadOnlyTarget,
    WritableTarget, INBOX, MIN_TARGET_SECTORS, RECOVERY_INBOX, SECTOR, STORE_SECTORS,
};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const IMAGES: [u32; 2] = [16, 24];

/// The first and last sector of each place has bytes, the rest is zero.
struct Usb;
impl Medium for Usb {
    fn images(&self) -> [u32; 2] {
        IMAGES
    }
    fn read(&mut self, part: Part, first: u64, out: &mut [u8]) -> Option<usize> {
        for (sector, bytes) in (first..).zip(out.chunks_mut(SECTOR)) {
            let marked = match part {
                Part::Firmware => [0, 131_071].contains(&sector),
                Part::Store => [
                    0,
                    7,
                    INBOX,
                    INBOX + 15,
                    INBOX + 16,
                    INBOX + 31,
                    RECOVERY_INBOX,
                    RECOVERY_INBOX + 15,
                    RECOVERY_INBOX + 16,
                    RECOVERY_INBOX + 39,
                    STORE_SECTORS - 8,
                    STORE_SECTORS - 1,
                ]
                .contains(&sector),
            };
            bytes.fill(if marked { sector as u8 | 1 } else { 0 });
            if (part, sector) == (Part::Firmware, 0) {
                bytes[82..90].copy_from_slice(b"FAT32   ");
                bytes[510..].copy_from_slice(&[0x55, 0xaa]);
            }
        }
        Some(out.len())
    }
}

/// Only the sectors that are not zero.
#[derive(Default)]
struct Disk(BTreeMap<u64, [u8; SECTOR]>);
impl ReadOnlyTarget for &mut Disk {
    fn binding(&self) -> Option<(DiskIdentity, u64)> {
        Some((DiskIdentity::new(b"vm")?, MIN_TARGET_SECTORS))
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

#[test]
fn the_reference_disk_has_its_fixed_bytes() {
    let mut disk = Disk::default();
    let mut target = &mut disk;
    let entry = scan(&mut target, &mut Usb).unwrap();
    let consent = plan(&[entry], &entry.identity).unwrap().confirm().unwrap();
    let approved = revalidate_target(&[entry], consent, target, &mut Usb, |_| true).unwrap();
    let ids = Ids::from_random(core::array::from_fn(|i| i as u8), [7; 32]).unwrap();
    install(approved, &mut Usb, ids, |_| true).unwrap();

    // The sectors with content, by hand from the decision: the store starts at 133120, the
    // licence is behind it and the data partition, at 921600, is empty.
    let mut places = vec![0, 1, 2, 2048, 133_119];
    places.extend([133_120, 133_127, 133_128, 133_143, 133_144, 133_159]);
    places.extend([395_304]);
    places.extend([526_392, 526_407, 526_408, 526_431]);
    places.extend([919_864, 919_871, 919_872]);
    places.extend([1_052_672, 1_052_704]);
    assert_eq!(disk.0.keys().copied().collect::<Vec<_>>(), places);

    let mut digest = Sha256::new();
    for (sector, bytes) in &disk.0 {
        digest.update(sector.to_le_bytes());
        digest.update(bytes);
    }
    let digest: String = digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(
        digest,
        "6d38d59594c0c8fdb459b1188f31b4a5d9cd46f5d95879e4e173e2f7ab1c6985"
    );
}
