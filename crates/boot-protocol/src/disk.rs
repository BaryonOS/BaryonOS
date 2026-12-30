//! Sector ranges on the boot disk (issue 1623, decision items 2 and 4), and the place of its
//! record in the BootInfo page. [`crate::boot_disk`] is the record.
use crate::session::{SESSION_OFFSET, SESSION_SIZE};

/// Byte offset within the BootInfo page, after the session record.
pub const DISK_OFFSET: u64 = SESSION_OFFSET + SESSION_SIZE as u64;
// The session record is after every other extension of both wire profiles
// (checked in `trial`).
const _: () = assert!(DISK_OFFSET.is_multiple_of(8));

/// The whole update store; the loader checks that `update-core` agrees.
pub const MIN_STORE_SECTORS: u64 = 196_652;
pub const MIN_DATA_SECTORS: u64 = 4096;
/// The virtio disk that the kernel drives, 00:05.0.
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
