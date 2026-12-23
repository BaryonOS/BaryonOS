//! Writes the installed disk. A power cut at any moment leaves a disk that is
//! empty, that `scan` recognises as our own interrupted work, or that is complete.
//!
//! The order gives that: each step is on the disk before the next one starts. The
//! partition table comes after its content was read back, and the first header,
//! which makes the table valid, comes last.
use crate::layout::{content, exactly, DATA_AT, FIRMWARE_AT, FRONT};
use crate::{Approved, DiskIdentity, Ids, Medium, ReadOnlyTarget, CHUNK, MIN_DATA_SECTORS, SECTOR};
use core::{ops::Range, slice::from_ref};

/// Write access to the device of a `ReadOnlyTarget`.
pub trait WritableTarget: ReadOnlyTarget {
    /// Write whole sectors, at most `CHUNK`, from `first` on. `None`: unknown how
    /// much of it was written.
    fn write(&mut self, first: u64, bytes: &[u8]) -> Option<()>;

    /// Return after everything written so far survives a power cut.
    fn flush(&mut self) -> Option<()>;
}

/// Why an installation stopped. The disk is then empty or interrupted, unless the
/// very last step failed; a new `scan` tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// Not the disk that was approved, or its identity is no longer known.
    Changed,
    /// The installation medium cannot be read.
    Medium,
    /// The disk does not read, write or flush.
    Disk,
    /// The disk returns something else than what was written.
    Differs,
}

struct Writer<'a, T, M> {
    target: T,
    medium: &'a mut M,
    binding: (DiskIdentity, u64),
    ids: Ids,
}

/// Install on the approved disk. `ids` must be new for every call.
pub fn install<T: WritableTarget, M: Medium>(
    approved: Approved<T>,
    medium: &mut M,
    ids: Ids,
) -> Result<(), Failure> {
    let Approved { target, entry } = approved;
    let capacity = entry.capacity_sectors;
    let (last, back) = (capacity - 1, capacity + 1 - FRONT);
    let mut disk = Writer {
        target,
        medium,
        binding: (entry.identity, capacity),
        ids,
    };
    // What an interrupted installation left of the table. The headers go first,
    // because they are recognised by the entries.
    disk.write(&[0..2, last..capacity], false)?;
    disk.write(&[2..FRONT, back..last], false)?;
    disk.write(from_ref(&(FIRMWARE_AT..DATA_AT)), true)?;
    disk.check(FIRMWARE_AT..DATA_AT + MIN_DATA_SECTORS)?;
    // Firmware may already start from the second header, so the first one adds
    // only the copy that is used first.
    for step in [
        &[2..FRONT, back..last][..],
        &[0..1, last..capacity],
        from_ref(&(1..2)),
    ] {
        disk.write(step, true)?;
        for range in step {
            disk.check(range.clone())?;
        }
    }
    Ok(())
}

impl<T: WritableTarget, M: Medium> Writer<'_, T, M> {
    /// Write the content of these sectors, or zeros, and flush.
    fn write(&mut self, ranges: &[Range<u64>], installed: bool) -> Result<(), Failure> {
        for range in ranges {
            self.chunks(range.clone(), |disk, first, bytes| {
                if !installed {
                    bytes.fill(0);
                }
                disk.bound()?;
                disk.target.write(first, bytes).ok_or(Failure::Disk)
            })?;
        }
        self.target.flush().ok_or(Failure::Disk)
    }

    /// Read back and compare with the content.
    fn check(&mut self, range: Range<u64>) -> Result<(), Failure> {
        self.chunks(range, |disk, first, bytes| {
            let mut have = [0; CHUNK * SECTOR];
            let have = &mut have[..bytes.len()];
            // A byte that the read does not fill must not pass for the right one.
            for (have, want) in have.iter_mut().zip(&*bytes) {
                *have = !want;
            }
            exactly(disk.target.read(first, have), bytes.len()).ok_or(Failure::Disk)?;
            disk.bound()?;
            (have == bytes).then_some(()).ok_or(Failure::Differs)
        })
    }

    fn bound(&self) -> Result<(), Failure> {
        (self.target.binding() == Some(self.binding))
            .then_some(())
            .ok_or(Failure::Changed)
    }

    fn chunks(
        &mut self,
        range: Range<u64>,
        mut act: impl FnMut(&mut Self, u64, &mut [u8]) -> Result<(), Failure>,
    ) -> Result<(), Failure> {
        let mut bytes = [0; CHUNK * SECTOR];
        for first in range.clone().step_by(CHUNK) {
            let bytes = &mut bytes[..(range.end - first).min(CHUNK as u64) as usize * SECTOR];
            content(self.binding.1, &self.ids, self.medium, first, bytes).ok_or(Failure::Medium)?;
            act(self, first, bytes)?;
        }
        Ok(())
    }
}
