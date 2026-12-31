//! Writes the installed disk. A power cut at any moment leaves a disk that is
//! empty, that `scan` recognises as our own interrupted work, or that is complete.
//!
//! The order gives that: each step is on the disk before the next one starts. The
//! partition table comes after its content was read back, and the first header,
//! which makes the table valid, comes last.
use crate::layout::{
    content, exactly, DATA_AT, FIRMWARE_AT, FLUSH_SECTORS, FRONT, INBOX, LICENCE_AT, STORE_AT,
};
use crate::{
    Approved, Classification, DiskIdentity, Ids, Medium, Part, ReadOnlyTarget, CHUNK,
    MIN_DATA_SECTORS, SECTOR,
};
use core::{ops::Range, slice::from_ref};

/// Write access to the device of a `ReadOnlyTarget`.
pub trait WritableTarget: ReadOnlyTarget {
    /// Write whole sectors, at most `CHUNK`, from `first` on. `None`: unknown how
    /// much of it was written. Must fail once the disk is not the one of `binding`
    /// any more: the writer asks for that only before each group of writes and after each
    /// reading.
    fn write(&mut self, first: u64, bytes: &[u8]) -> Option<()>;

    /// Return after everything written so far survives a power cut.
    fn flush(&mut self) -> Option<()>;
}

/// Why an installation stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The disk is gone, or is not the approved one any more.
    Changed,
    /// The installation medium cannot be read, or has no firmware volume in its place.
    Medium,
    /// The disk does not read, write or flush.
    Disk,
    /// The disk returns something else than what was written.
    Differs,
    /// The complete reading before the first write found content of its own.
    NotBlank,
    /// The caller did not want to go on.
    Cancelled,
}

/// What an installation that stopped leaves on the disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Left {
    /// Nothing was written.
    Unchanged,
    /// Not a complete system, and the computer does not start from the disk.
    Incomplete,
    /// A partition table may be complete, so the computer may start from the disk.
    /// `scan` does not tell: it says `Unknown` for a complete installation too.
    Unclear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stopped {
    pub why: Failure,
    pub left: Left,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// The complete reading of [`crate::revalidate_target`].
    Scan,
    Write,
    Check,
    /// The partition table: a few writes.
    Finish,
}

/// Sectors of one stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub stage: Stage,
    pub done: u64,
    pub total: u64,
}

struct Writer<'a, T, M, F> {
    target: T,
    medium: &'a mut M,
    binding: (DiskIdentity, u64),
    ids: Ids,
    progress: Progress,
    go_on: F,
    left: Left,
    /// An interrupted installation may already have its second table.
    first_write: Left,
}

/// Install on the approved disk. `ids` must be new for every call. `go_on` hears the
/// progress after each request; when it returns false the installation stops, except
/// while it finishes.
pub fn install<T: WritableTarget, M: Medium>(
    approved: Approved<T>,
    medium: &mut M,
    ids: Ids,
    go_on: impl FnMut(Progress) -> bool,
) -> Result<(), Stopped> {
    let Approved { target, entry } = approved;
    let mut disk = Writer {
        target,
        medium,
        binding: (entry.identity, entry.capacity_sectors),
        ids,
        progress: Progress {
            stage: Stage::Write,
            done: 0,
            total: 0,
        },
        go_on,
        left: Left::Unchanged,
        first_write: match entry.classification {
            Classification::Blank => Left::Incomplete,
            _ => Left::Unclear,
        },
    };
    disk.run().map_err(|why| Stopped {
        // A disk that went away also fails its requests.
        why: match why {
            Failure::Disk | Failure::Differs => disk.bound().err().unwrap_or(why),
            _ => why,
        },
        left: disk.left,
    })
}

impl<T: WritableTarget, M: Medium, F: FnMut(Progress) -> bool> Writer<'_, T, M, F> {
    fn run(&mut self) -> Result<(), Failure> {
        let capacity = self.binding.1;
        let (last, back) = (capacity - 1, capacity - (FRONT - 1));
        // A medium that was put together wrongly must not become an installed disk.
        let mut boot = [0; SECTOR];
        exactly(self.medium.read(Part::Firmware, 0, &mut boot), SECTOR).ok_or(Failure::Medium)?;
        if boot[82..90] != *b"FAT32   " || boot[510..] != [0x55, 0xaa] {
            return Err(Failure::Medium);
        }
        let table = 2 * FRONT - 1;
        let token = STORE_AT + INBOX;
        let licence = LICENCE_AT..LICENCE_AT + 1;
        let old = [licence.clone(), FIRMWARE_AT..token, token + 1..DATA_AT];
        // An installation of another version that never ran is recognised by its table and
        // token only. So its copy goes first, and what is left then suits every version.
        let again = self.first_write == Left::Unclear;
        let clear = if again { DATA_AT - FIRMWARE_AT } else { 0 };
        self.start(Stage::Write, clear + table + 2 + DATA_AT - FIRMWARE_AT);
        if again {
            for range in &old {
                self.write(from_ref(range), false)?;
            }
        }
        // The headers go before the entries, because they are recognised by these.
        self.write(&[0..2, last..capacity], false)?;
        self.left = Left::Incomplete;
        self.write(&[2..FRONT, back..last], false)?;
        self.write(from_ref(&(token..token + 1)), false)?;
        // The new table never stands without the new record of the licence.
        self.write(from_ref(&licence), true)?;
        self.write(from_ref(&(FIRMWARE_AT..DATA_AT)), true)?;
        let all = FIRMWARE_AT..DATA_AT + MIN_DATA_SECTORS;
        self.start(Stage::Check, 1 + all.end - all.start);
        self.check(licence)?;
        self.check(all)?;
        self.start(Stage::Finish, 2 * table);
        // Firmware may already start from the second header, so the first one adds
        // only the copy that is used first.
        for step in [
            &[2..FRONT, back..last][..],
            &[0..1, last..capacity],
            from_ref(&(1..2)),
        ] {
            if step[0].start != 2 {
                self.left = Left::Unclear;
            }
            self.write(step, true)?;
            for range in step {
                self.check(range.clone())?;
            }
        }
        Ok(())
    }

    fn start(&mut self, stage: Stage, total: u64) {
        self.progress = Progress {
            stage,
            done: 0,
            total,
        };
    }

    /// Write the content of these sectors, or zeros, and flush, in between too.
    fn write(&mut self, ranges: &[Range<u64>], installed: bool) -> Result<(), Failure> {
        self.bound()?;
        for range in ranges {
            self.chunks(range.clone(), |disk, first, bytes| {
                if !installed {
                    bytes.fill(0);
                }
                if disk.left == Left::Unchanged {
                    disk.left = disk.first_write;
                }
                disk.target.write(first, bytes).ok_or(Failure::Disk)?;
                if (first + CHUNK as u64 - range.start).is_multiple_of(FLUSH_SECTORS) {
                    disk.target.flush().ok_or(Failure::Disk)?;
                }
                Ok(())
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
            (have == bytes).then_some(()).ok_or(Failure::Differs)
        })?;
        self.bound()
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
            let count = (range.end - first).min(CHUNK as u64);
            let bytes = &mut bytes[..count as usize * SECTOR];
            content(self.binding.1, &self.ids, self.medium, first, bytes).ok_or(Failure::Medium)?;
            act(self, first, bytes)?;
            self.progress.done += count;
            if !(self.go_on)(self.progress) && self.progress.stage != Stage::Finish {
                return Err(Failure::Cancelled);
            }
        }
        Ok(())
    }
}
