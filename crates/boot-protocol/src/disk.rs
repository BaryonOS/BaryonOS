//! The sector ranges of the update store and the data volume on the boot disk
//! (issue 1623, decision items 2 and 4), an extension of the BootInfo page.
//!
//! The product loader takes both ranges from the firmware. Every other loader
//! leaves these bytes zero, which reads as [`Disk::Unavailable`]. Any other
//! doubt reads as [`Disk::Rejected`] and never as unavailable: without a record
//! the kernel uses absolute sectors, and those would reach the partition table
//! of a shared disk.
use crate::{
    session::{SESSION_OFFSET, SESSION_SIZE},
    PAGE_SIZE,
};

/// Byte offset within the BootInfo page, after the session record.
pub const DISK_OFFSET: u64 = SESSION_OFFSET + SESSION_SIZE as u64;
/// Bytes of the record.
pub const DISK_SIZE: usize = 56;
const MAGIC: [u8; 8] = *b"BOSDISK\0";
const VERSION: u16 = 1;
// The session record is after every other extension of both wire profiles
// (checked in `trial`).
const _: () = {
    assert!(DISK_OFFSET.is_multiple_of(8));
    assert!(DISK_OFFSET + DISK_SIZE as u64 <= PAGE_SIZE);
};

/// Sectors 0 to 33 hold the protective MBR and the primary partition table.
pub const FIRST_SECTOR: u64 = 34;
/// The last sectors of the disk hold the backup partition table.
pub const BACKUP_SECTORS: u64 = 33;
/// The whole update store; the loader checks that `update-core` agrees.
pub const MIN_STORE_SECTORS: u64 = 196_652;
pub const MIN_DATA_SECTORS: u64 = 4096;
/// The disk that the kernel drives, 00:05.0, as in [`Disk::Captured`].
pub const KERNEL_SLOT: u8 = 5 << 3;

/// Sectors of 512 bytes, counted from the start of the disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub first: u64,
    pub count: u64,
}

impl Range {
    pub(crate) fn end(self) -> Option<u64> {
        self.first.checked_add(self.count)
    }

    /// Also true when a range has no end.
    pub fn overlaps(self, other: Self) -> bool {
        match (self.end(), other.end()) {
            (Some(end), Some(other_end)) => self.first < other_end && other.first < end,
            _ => true,
        }
    }
}

/// PCI device and function of the disk with this device path, as in
/// [`Disk::Captured`]. `None` unless the disk is itself a function on the first
/// root bus.
// shortcut: virtio disks only, add the nodes behind the function with the first
// NVMe or SATA driver.
pub fn pci_slot(path: &[u8]) -> Option<u8> {
    match *path {
        // An ACPI node, PNP0A03 or PNP0A08 with UID 0, and one PCI node.
        [2, 1, 12, 0, 0xd0, 0x41, 0x03 | 0x08, 0x0a, 0, 0, 0, 0, 1, 1, 6, 0, function @ 0..8, device @ 0..32] => {
            Some(device << 3 | function)
        }
        _ => None,
    }
}

/// The record; the state byte is 0, 1, 3 and 2 in the order of this list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disk {
    /// The store is not in a partition: a separate drive for each purpose. The
    /// kernel then uses absolute sectors, so the loader gives this answer only
    /// when neither the disk of the store nor the kernel's disk has a partition.
    Unavailable,
    /// `sectors` is the size of the whole disk, `slot` its PCI device << 3 |
    /// function on bus 0.
    Captured {
        store: Range,
        data: Range,
        sectors: u64,
        slot: u8,
    },
    /// The system starts from an installation medium: a store of the type for
    /// media, and no data partition. `firmware` is the partition that the loader
    /// was read from. There is no volume in this start.
    Installer {
        store: Range,
        firmware: Range,
        sectors: u64,
        slot: u8,
    },
    /// The ranges, or the absence of partitions, cannot be trusted.
    Rejected,
}

/// Both ranges lie between the partition tables, are large enough and share nothing.
fn fit(store: Range, other: Range, minimum: u64, sectors: u64) -> bool {
    let usable = sectors.saturating_sub(BACKUP_SECTORS);
    let inside = |range: Range, minimum: u64| {
        range.first >= FIRST_SECTOR
            && range.count >= minimum
            && range.end().is_some_and(|end| end <= usable)
    };
    inside(store, MIN_STORE_SECTORS) && inside(other, minimum) && !store.overlaps(other)
}

impl Disk {
    /// The record for these ranges: `Captured` only when every check passes.
    pub fn new(store: Range, data: Range, sectors: u64, slot: u8) -> Self {
        if !fit(store, data, MIN_DATA_SECTORS, sectors) {
            return Self::Rejected;
        }
        Self::Captured {
            store,
            data,
            sectors,
            slot,
        }
    }

    /// The record of a start from an installation medium. The place of the kernel's
    /// disk belongs to the disk that is installed to, so a medium there is refused.
    pub fn installer(store: Range, firmware: Range, sectors: u64, slot: u8) -> Self {
        if slot == KERNEL_SLOT || !fit(store, firmware, 1, sectors) {
            return Self::Rejected;
        }
        Self::Installer {
            store,
            firmware,
            sectors,
            slot,
        }
    }

    /// The sector of the kernel's block device from which the volume service
    /// counts, when the service uses `needed` sectors. `None`: no volume. The
    /// `device`, as its slot and sectors, must be the recorded disk: another disk
    /// can have the same size.
    pub fn volume_start(&self, device: Option<(u8, u64)>, needed: u64) -> Option<u64> {
        match *self {
            Self::Unavailable => Some(0),
            Self::Captured {
                data,
                sectors,
                slot,
                ..
            } if device == Some((slot, sectors)) && needed <= data.count => Some(data.first),
            _ => None,
        }
    }

    /// The exact bytes the loader writes at `DISK_OFFSET`.
    pub fn to_bytes(&self) -> [u8; DISK_SIZE] {
        let (state, slot, words) = match *self {
            Self::Unavailable => (0, 0, [0; 5]),
            Self::Captured {
                store,
                data,
                sectors,
                slot,
            } => (
                1,
                slot,
                [store.first, store.count, data.first, data.count, sectors],
            ),
            Self::Rejected => (2, 0, [0; 5]),
            Self::Installer {
                store,
                firmware,
                sectors,
                slot,
            } => (
                3,
                slot,
                [
                    store.first,
                    store.count,
                    firmware.first,
                    firmware.count,
                    sectors,
                ],
            ),
        };
        let mut b = [0; DISK_SIZE];
        b[..8].copy_from_slice(&MAGIC);
        b[8..10].copy_from_slice(&VERSION.to_le_bytes());
        b[10..12].copy_from_slice(&(DISK_SIZE as u16).to_le_bytes());
        b[12] = state;
        b[13] = slot;
        for (to, word) in b[16..].as_chunks_mut::<8>().0.iter_mut().zip(words) {
            *to = word.to_le_bytes();
        }
        b
    }

    /// Validates a local copy of the record, all range checks included.
    pub fn decode(b: &[u8; DISK_SIZE]) -> Self {
        if *b == [0; DISK_SIZE] || *b == Self::Unavailable.to_bytes() {
            return Self::Unavailable;
        }
        let word = |at: usize| u64::from_le_bytes(b[at..at + 8].try_into().unwrap());
        let range = |at: usize| Range {
            first: word(at),
            count: word(at + 8),
        };
        let read = if b[12] == 3 {
            Self::installer
        } else {
            Self::new
        };
        let disk = read(range(16), range(32), word(48), b[13]);
        if disk.to_bytes() == *b {
            disk
        } else {
            Self::Rejected
        }
    }
}
