//! A disk of any size that can lose power, writes and reads.
#![allow(dead_code)]
use std::collections::{BTreeMap, BTreeSet};
use volume_core::{Disk, Status, SECTOR};

pub type Image = BTreeMap<u64, [u8; SECTOR]>;

/// A disk of any size: a sector that was never written is zero. Writes are durable only
/// after a flush.
#[derive(Clone, Default)]
pub struct Sparse {
    pub durable: Image,
    pub pending: Vec<(u64, [u8; SECTOR])>,
    pub changes: usize,
    pub last_read: Option<u64>,
    /// The number of the write or flush at which the power goes.
    pub cut: Option<usize>,
    pub off: bool,
    /// Until they are written again, as a drive does with a bad sector.
    pub unreadable: BTreeSet<u64>,
    /// The drive confirms a write here and forgets it.
    pub lost: BTreeSet<u64>,
    /// Never readable, although writes succeed.
    pub broken: BTreeSet<u64>,
    /// The number of the read that fails, counted down.
    pub fail_read: Option<usize>,
    /// How many reads after it fail as well.
    pub fail_more: usize,
    pub refuse_writes: bool,
    /// The number of the write or flush that fails once.
    pub fail_change: Option<usize>,
    pub failed_reads: usize,
    /// Like the native disk: a read that fails resets it, and a flush then says so once when
    /// something was used before the reset.
    pub used: bool,
    pub stale: bool,
    pub never_resets: bool,
}

impl Sparse {
    pub fn of(durable: Image) -> Self {
        Self {
            durable,
            ..Self::default()
        }
    }
    fn change(&mut self) -> Result<(), Status> {
        self.off |= self.cut == Some(self.changes);
        self.changes += 1;
        if self.fail_change == Some(self.changes - 1) {
            self.fail_change = None;
            return Err(Status::Io);
        }
        if self.off || self.refuse_writes {
            return Err(Status::Io);
        }
        Ok(())
    }
    /// What is on the disk when it kept the writes that `keep` names, and the first
    /// `torn` bytes of one more.
    pub fn after(&self, keep: impl Fn(usize) -> bool, torn: Option<(usize, usize)>) -> Image {
        let mut image = self.durable.clone();
        for (index, (sector, data)) in self.pending.iter().enumerate() {
            let old = image.get(sector).copied().unwrap_or([0; SECTOR]);
            let mut new = if keep(index) { *data } else { old };
            if let Some((_, bytes)) = torn.filter(|(at, _)| *at == index) {
                new[..bytes].copy_from_slice(&data[..bytes]);
            }
            image.insert(*sector, new);
        }
        image
    }
}

impl Sparse {
    fn sector(&mut self, sector: u64, buffer: &mut [u8; SECTOR]) -> Result<(), Status> {
        self.last_read = Some(sector);
        if let Some(left) = self.fail_read {
            self.fail_read = match left {
                0 if self.fail_more == 0 => None,
                0 => Some(0),
                left => Some(left - 1),
            };
            if left == 0 {
                self.fail_more = self.fail_more.saturating_sub(1);
                return Err(Status::Io);
            }
        }
        if self.off || self.unreadable.contains(&sector) || self.broken.contains(&sector) {
            return Err(Status::Io);
        }
        let pending = self.pending.iter().rev().find(|(at, _)| *at == sector);
        *buffer = pending
            .map(|(_, data)| *data)
            .or_else(|| self.durable.get(&sector).copied())
            .unwrap_or([0; SECTOR]);
        Ok(())
    }
}

impl Disk for Sparse {
    fn read(&mut self, sector: u64, buffer: &mut [u8; SECTOR]) -> Result<(), Status> {
        let read = self.sector(sector, buffer);
        self.failed_reads += usize::from(read.is_err());
        self.stale |= read.is_err() && self.used && !self.never_resets;
        self.used |= read.is_ok();
        read
    }
    fn write(&mut self, sector: u64, buffer: &[u8; SECTOR]) -> Result<(), Status> {
        self.change()?;
        self.used = true;
        self.unreadable.remove(&sector);
        if !self.lost.contains(&sector) {
            self.pending.push((sector, *buffer));
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<(), Status> {
        self.used = false;
        let stale = core::mem::take(&mut self.stale);
        if let Err(status) = self.change() {
            if !self.off {
                // A drive may forget what it could not store, and the next flush succeeds.
                self.pending.clear();
            }
            return Err(status);
        }
        self.durable.extend(self.pending.drain(..));
        if stale {
            return Err(Status::Stale);
        }
        Ok(())
    }
    fn settle(&mut self) -> Result<(), Status> {
        if self.used {
            self.flush()?;
        }
        Ok(())
    }
}
