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
/// The whole update store; the loader checks that `update-core` agrees.
pub const MIN_STORE_SECTORS: u64 = 196_652;
pub const MIN_DATA_SECTORS: u64 = 4096;

/// Sectors of 512 bytes, counted from the start of the disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub first: u64,
    pub count: u64,
}

/// The record; the state byte is the position in this list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disk {
    /// The store is not in a partition: a separate drive for each purpose.
    Unavailable,
    /// `sectors` is the size of the whole disk.
    Captured {
        store: Range,
        data: Range,
        sectors: u64,
    },
    /// The store is in a partition, but the ranges cannot be trusted.
    Rejected,
}

impl Disk {
    /// The record for these ranges: `Captured` only when every check passes.
    pub fn new(store: Range, data: Range, sectors: u64) -> Self {
        let end = |range: Range| range.first.checked_add(range.count);
        let (Some(store_end), Some(data_end)) = (end(store), end(data)) else {
            return Self::Rejected;
        };
        if store.first < FIRST_SECTOR
            || data.first < FIRST_SECTOR
            || store.count < MIN_STORE_SECTORS
            || data.count < MIN_DATA_SECTORS
            || store_end > sectors
            || data_end > sectors
            || (store.first < data_end && data.first < store_end)
        {
            return Self::Rejected;
        }
        Self::Captured {
            store,
            data,
            sectors,
        }
    }

    /// The sector of the kernel's block device from which the volume service
    /// counts, when the service uses `needed` sectors. `None`: no volume. The
    /// record names no device, so the `capacity` of this one must be equal.
    pub fn volume_start(&self, capacity: Option<u64>, needed: u64) -> Option<u64> {
        match *self {
            Self::Unavailable => Some(0),
            Self::Captured { data, sectors, .. }
                if capacity == Some(sectors) && needed <= data.count =>
            {
                Some(data.first)
            }
            _ => None,
        }
    }

    /// The exact bytes the loader writes at `DISK_OFFSET`.
    pub fn to_bytes(&self) -> [u8; DISK_SIZE] {
        let (state, words) = match *self {
            Self::Unavailable => (0, [0; 5]),
            Self::Captured {
                store,
                data,
                sectors,
            } => (
                1,
                [store.first, store.count, data.first, data.count, sectors],
            ),
            Self::Rejected => (2, [0; 5]),
        };
        let mut b = [0; DISK_SIZE];
        b[..8].copy_from_slice(&MAGIC);
        b[8..10].copy_from_slice(&VERSION.to_le_bytes());
        b[10..12].copy_from_slice(&(DISK_SIZE as u16).to_le_bytes());
        b[12] = state;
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
        let disk = Self::new(range(16), range(32), word(48));
        if disk.to_bytes() == *b {
            disk
        } else {
            Self::Rejected
        }
    }
}
