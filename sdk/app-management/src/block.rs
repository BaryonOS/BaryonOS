#![forbid(unsafe_code)]

//! Installer-owned sector range (A02 item 4, slice S1; design option B in
//! `docs/implementation/A02-NATIVE-INSTALLER.md`, #924). One [`Disk`] over a
//! [`BlockMedia`] serves the A/B journal ([`JournalMedia`]), the artifact write
//! side ([`ArtifactWriter`]) and the read side ([`ArtifactStore`]).
//!
//! Host-tested adapters only: no native service, kernel block scope or QEMU
//! case exists. SHA-256 here gives consistency, not authenticity; launch must
//! re-verify the publisher signature (B verdict Q1-b on #924). Whole-medium
//! rollback is not detected (Q4 residual).
//!
//! Layout in 512-byte sectors: superblock, journal slots A and B, then `S`
//! artifact slots of one header sector plus `data_sectors`. `commit` writes the
//! header after the data and flushes once before it returns, so the journal
//! can reference a slot only once both are durable. A slot is
//! free unless the recovered catalogue references it ([`Disk::adopt`]); a
//! replaced or removed slot is freed only after the journal commit that drops
//! its reference ([`Disk::release`]). Assumption: one sector write is atomic.

use crate::catalog::CatalogEntry;
use crate::journal::{self, Journal, JournalError, JournalMedia, MediaError};
use crate::store::{
    ArtifactDescriptor, ArtifactRef, ArtifactStore, ArtifactWriter, StoreCapacity, StoreError,
    TransactionKey, TransactionOutcome, READ_CHUNK_MAX,
};
use sha2::{Digest, Sha256};

pub const SECTOR: usize = 512;
const MAGIC: [u8; 8] = *b"NOSAPPS1";
const HEADER_MAGIC: [u8; 8] = *b"NOSAPPH1";
const VERSION: u32 = 1;

/// A block device scoped to the installer's sector range. `flush` returning
/// `Ok` means all earlier writes are durable; anything else leaves them unknown.
pub trait BlockMedia {
    fn sectors(&self) -> u64;
    fn read(&mut self, sector: u64, out: &mut [u8; SECTOR]) -> Result<(), MediaError>;
    fn write(&mut self, sector: u64, data: &[u8; SECTOR]) -> Result<(), MediaError>;
    fn flush(&mut self) -> Result<(), MediaError>;
}

impl<M: BlockMedia> BlockMedia for &mut M {
    fn sectors(&self) -> u64 {
        (**self).sectors()
    }
    fn read(&mut self, sector: u64, out: &mut [u8; SECTOR]) -> Result<(), MediaError> {
        (**self).read(sector, out)
    }
    fn write(&mut self, sector: u64, data: &[u8; SECTOR]) -> Result<(), MediaError> {
        (**self).write(sector, data)
    }
    fn flush(&mut self) -> Result<(), MediaError> {
        (**self).flush()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockError {
    Media,
    /// No valid superblock, or a layout that does not fit the medium.
    NotFormatted,
    Journal(JournalError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub journal_sectors: u64,
    pub data_sectors: u64,
}

impl Layout {
    /// Journal slots for a catalogue of `entries`, artifact slots of `slot_bytes`.
    pub const fn new(entries: usize, slot_bytes: usize) -> Self {
        Self {
            journal_sectors: journal::slot_len(entries).div_ceil(SECTOR) as u64,
            data_sectors: slot_bytes.div_ceil(SECTOR) as u64,
        }
    }

    /// Sectors the range needs for `slots` artifact slots; `None` when the
    /// range or one slot's byte length overflows `u64` (a crafted superblock).
    /// Once this fits, every `header(slot <= slots)` and `slot_bytes` fits too.
    pub const fn sectors(&self, slots: usize) -> Option<u64> {
        if self.data_sectors.checked_mul(SECTOR as u64).is_none() {
            return None;
        }
        let Some(journals) = self.journal_sectors.checked_mul(2) else {
            return None;
        };
        let Some(slot) = self.data_sectors.checked_add(1) else {
            return None;
        };
        let Some(data) = slot.checked_mul(slots as u64) else {
            return None;
        };
        match journals.checked_add(1) {
            Some(head) => head.checked_add(data),
            None => None,
        }
    }

    const fn header(&self, slot: usize) -> u64 {
        1 + 2 * self.journal_sectors + slot as u64 * (1 + self.data_sectors)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Free,
    Staging,
    Committed(ArtifactDescriptor),
}

struct Staging {
    key: TransactionKey,
    descriptor: ArtifactDescriptor,
    slot: usize,
    received: u64,
    hasher: Sha256,
}

/// Read handle bound to the store epoch and the exact committed descriptor;
/// every read rechecks both, so a released or reused slot reads as `Stale`.
/// shortcut: not bound to a caller, because the installer is the only reader
/// until item (3) adds launch; bind the kernel sender identity there.
#[derive(Debug)]
pub struct BlockHandle {
    slot: usize,
    epoch: u64,
    descriptor: ArtifactDescriptor,
}

pub struct Disk<M: BlockMedia, const S: usize> {
    media: M,
    layout: Layout,
    epoch: u64,
    slots: [Slot; S],
    staging: Option<Staging>,
    last: Option<(TransactionKey, TransactionOutcome)>,
    /// A media error left artifact state unknown: everything fails until remount.
    latched: bool,
}

/// TEST-only formatter: superblock plus an empty generation-1 journal. Destroys
/// the range; `attach` never formats (same rule as `Installer::open`).
pub fn format<M: BlockMedia, const S: usize>(media: M, layout: Layout) -> Result<M, BlockError> {
    let mut disk = Disk::<M, S>::new(media, layout, 1);
    if layout.data_sectors == 0 || layout.sectors(S).is_none_or(|n| n > disk.media.sectors()) {
        return Err(BlockError::NotFormatted);
    }
    disk.media
        .write(0, &superblock(layout, S))
        .map_err(|_| BlockError::Media)?;
    Journal::new()
        .format(&mut disk)
        .map_err(BlockError::Journal)?;
    Ok(disk.media)
}

fn superblock(layout: Layout, slots: usize) -> [u8; SECTOR] {
    let mut b = [0; SECTOR];
    b[..8].copy_from_slice(&MAGIC);
    b[8..12].copy_from_slice(&VERSION.to_le_bytes());
    b[12..16].copy_from_slice(&(slots as u32).to_le_bytes());
    b[16..24].copy_from_slice(&layout.journal_sectors.to_le_bytes());
    b[24..32].copy_from_slice(&layout.data_sectors.to_le_bytes());
    let digest: [u8; 32] = Sha256::digest(&b[..32]).into();
    b[32..64].copy_from_slice(&digest);
    b
}

fn encode_header(d: &ArtifactDescriptor) -> [u8; SECTOR] {
    let mut b = [0; SECTOR];
    b[..8].copy_from_slice(&HEADER_MAGIC);
    b[8..40].copy_from_slice(&d.reference.artifact_id);
    b[40..48].copy_from_slice(&d.reference.immutable_generation.to_le_bytes());
    b[48..56].copy_from_slice(&d.length.to_le_bytes());
    b[56..88].copy_from_slice(&d.sha256);
    let digest: [u8; 32] = Sha256::digest(&b[..88]).into();
    b[88..120].copy_from_slice(&digest);
    b
}

fn decode_header(b: &[u8; SECTOR]) -> Option<ArtifactDescriptor> {
    let digest: [u8; 32] = Sha256::digest(&b[..88]).into();
    if b[..8] != HEADER_MAGIC || b[88..120] != digest {
        return None;
    }
    let at = |i: usize| u64::from_le_bytes(b[i..i + 8].try_into().unwrap());
    Some(ArtifactDescriptor {
        reference: ArtifactRef {
            artifact_id: b[8..40].try_into().unwrap(),
            immutable_generation: at(40),
        },
        length: at(48),
        sha256: b[56..88].try_into().unwrap(),
    })
}

impl<M: BlockMedia, const S: usize> Disk<M, S> {
    fn new(media: M, layout: Layout, epoch: u64) -> Self {
        Self {
            media,
            layout,
            epoch,
            slots: [Slot::Free; S],
            staging: None,
            last: None,
            latched: false,
        }
    }

    /// Verifies the superblock. Every artifact slot starts free: recover the
    /// journal through this disk, then call [`Disk::adopt`] before serving.
    pub fn attach(mut media: M, epoch: u64) -> Result<Self, BlockError> {
        let mut b = [0; SECTOR];
        media.read(0, &mut b).map_err(|_| BlockError::Media)?;
        let layout = Layout {
            journal_sectors: u64::from_le_bytes(b[16..24].try_into().unwrap()),
            data_sectors: u64::from_le_bytes(b[24..32].try_into().unwrap()),
        };
        if epoch == 0
            || b != superblock(layout, S)
            || layout.data_sectors == 0
            || layout.sectors(S).is_none_or(|n| n > media.sectors())
        {
            return Err(BlockError::NotFormatted);
        }
        Ok(Self::new(media, layout, epoch))
    }

    /// Recovery rule: free = all slots minus the slots the recovered catalogue
    /// references. A referenced artifact needs a matching header and an exact
    /// rehash; otherwise `Corrupt`, and the disk latches until remount.
    pub fn adopt<'a>(
        &mut self,
        entries: impl IntoIterator<Item = &'a CatalogEntry>,
    ) -> Result<(), StoreError> {
        self.usable()?;
        for entry in entries {
            let wanted = entry.artifact;
            let mut found = None;
            for slot in 0..S {
                if self.slots[slot] != Slot::Free {
                    continue;
                }
                match self.verify(slot, &wanted) {
                    Ok(true) => {
                        found = Some(slot);
                        break;
                    }
                    Ok(false) => {}
                    Err(MediaError) => {
                        self.latched = true;
                        return Err(StoreError::Unknown);
                    }
                }
            }
            let Some(slot) = found else {
                self.latched = true;
                return Err(StoreError::Corrupt);
            };
            self.slots[slot] = Slot::Committed(wanted);
        }
        Ok(())
    }

    /// Frees a slot; call only after the journal commit that dropped its
    /// reference (`CatalogChange::released`) returned `Ok`.
    pub fn release(&mut self, reference: ArtifactRef) -> Result<(), StoreError> {
        self.usable()?;
        let slot = self.find(&reference).ok_or(StoreError::NotFound)?;
        self.slots[slot] = Slot::Free;
        Ok(())
    }

    pub fn into_media(self) -> M {
        self.media
    }

    fn find(&self, reference: &ArtifactRef) -> Option<usize> {
        (0..S).find(
            |&slot| matches!(self.slots[slot], Slot::Committed(d) if d.reference == *reference),
        )
    }

    fn usable(&self) -> Result<(), StoreError> {
        if self.latched {
            Err(StoreError::Unknown)
        } else {
            Ok(())
        }
    }

    const fn slot_bytes(&self) -> u64 {
        self.layout.data_sectors * SECTOR as u64
    }

    fn verify(&mut self, slot: usize, wanted: &ArtifactDescriptor) -> Result<bool, MediaError> {
        let mut b = [0; SECTOR];
        let header = self.layout.header(slot);
        self.media.read(header, &mut b)?;
        if decode_header(&b) != Some(*wanted) || wanted.length > self.slot_bytes() {
            return Ok(false);
        }
        let mut hasher = Sha256::new();
        let mut left = wanted.length;
        let mut sector = header + 1;
        while left > 0 {
            self.media.read(sector, &mut b)?;
            let take = left.min(SECTOR as u64) as usize;
            hasher.update(&b[..take]);
            left -= take as u64;
            sector += 1;
        }
        Ok(<[u8; 32]>::from(hasher.finalize()) == wanted.sha256)
    }

    /// Copies between `bytes` and region `[base, base + limit)` at byte `offset`,
    /// with read-modify-write for partial sectors when `write` is set.
    fn transfer(
        &mut self,
        base: u64,
        limit: u64,
        offset: u64,
        bytes: &mut [u8],
        write: bool,
    ) -> Result<(), MediaError> {
        let end = offset.checked_add(bytes.len() as u64).ok_or(MediaError)?;
        if end > limit {
            return Err(MediaError);
        }
        let mut done = 0;
        while done < bytes.len() {
            let at = offset + done as u64;
            let sector = base + at / SECTOR as u64;
            let skip = (at % SECTOR as u64) as usize;
            let take = (SECTOR - skip).min(bytes.len() - done);
            let mut b = [0; SECTOR];
            if !write || take < SECTOR {
                self.media.read(sector, &mut b)?;
            }
            if write {
                b[skip..skip + take].copy_from_slice(&bytes[done..done + take]);
                self.media.write(sector, &b)?;
            } else {
                bytes[done..done + take].copy_from_slice(&b[skip..skip + take]);
            }
            done += take;
        }
        Ok(())
    }

    fn journal_region(&self, slot: usize) -> Result<(u64, u64), MediaError> {
        if slot > 1 {
            return Err(MediaError);
        }
        let sectors = self.layout.journal_sectors;
        Ok((1 + slot as u64 * sectors, sectors * SECTOR as u64))
    }

    fn staging_for(&mut self, key: TransactionKey) -> Result<&mut Staging, StoreError> {
        self.usable()?;
        if key.service_epoch != self.epoch {
            return Err(StoreError::Stale);
        }
        match self.staging.as_mut() {
            Some(staging) if staging.key == key => Ok(staging),
            _ => Err(StoreError::Stale),
        }
    }

    /// Any media error after `begin` leaves artifact state unknown.
    fn latch<T>(&mut self, result: Result<T, MediaError>) -> Result<T, StoreError> {
        result.map_err(|_| {
            self.latched = true;
            StoreError::Unknown
        })
    }
}

impl<M: BlockMedia, const S: usize> JournalMedia for Disk<M, S> {
    fn read(&mut self, slot: usize, offset: usize, out: &mut [u8]) -> Result<(), MediaError> {
        let (base, limit) = self.journal_region(slot)?;
        self.transfer(base, limit, offset as u64, out, false)
    }

    fn write(&mut self, slot: usize, offset: usize, data: &[u8]) -> Result<(), MediaError> {
        let (base, limit) = self.journal_region(slot)?;
        let mut bytes = [0; SECTOR];
        // shortcut: the journal writes at most one slot, which fits a few sectors;
        // larger writes go through in sector-sized pieces.
        for (index, piece) in data.chunks(SECTOR).enumerate() {
            bytes[..piece.len()].copy_from_slice(piece);
            let at = (offset + index * SECTOR) as u64;
            self.transfer(base, limit, at, &mut bytes[..piece.len()], true)?;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), MediaError> {
        self.media.flush()
    }
}

impl<M: BlockMedia, const S: usize> ArtifactWriter for Disk<M, S> {
    fn begin(
        &mut self,
        key: TransactionKey,
        descriptor: &ArtifactDescriptor,
    ) -> Result<(), StoreError> {
        self.usable()?;
        descriptor.validate()?;
        if key.service_epoch != self.epoch {
            return Err(StoreError::Stale);
        }
        if self.staging.is_some() {
            return Err(StoreError::Busy);
        }
        if self.find(&descriptor.reference).is_some() {
            return Err(StoreError::Replay);
        }
        if descriptor.length > self.slot_bytes() {
            return Err(StoreError::Full);
        }
        let slot = (0..S)
            .find(|&slot| self.slots[slot] == Slot::Free)
            .ok_or(StoreError::Full)?;
        self.slots[slot] = Slot::Staging;
        self.staging = Some(Staging {
            key,
            descriptor: *descriptor,
            slot,
            received: 0,
            hasher: Sha256::new(),
        });
        Ok(())
    }

    fn write_chunk(
        &mut self,
        key: TransactionKey,
        offset: u64,
        bytes: &[u8],
    ) -> Result<u64, StoreError> {
        let staging = self.staging_for(key)?;
        if offset != staging.received {
            return Err(StoreError::OutOfOrder);
        }
        let end = offset
            .checked_add(bytes.len() as u64)
            .ok_or(StoreError::Overflow)?;
        if bytes.is_empty() || bytes.len() > READ_CHUNK_MAX || end > staging.descriptor.length {
            return Err(StoreError::Invalid);
        }
        let slot = staging.slot;
        let base = self.layout.header(slot) + 1;
        let mut copy = [0; READ_CHUNK_MAX];
        copy[..bytes.len()].copy_from_slice(bytes);
        let written = self.transfer(
            base,
            self.slot_bytes(),
            offset,
            &mut copy[..bytes.len()],
            true,
        );
        self.latch(written)?;
        let staging = self.staging.as_mut().ok_or(StoreError::Unknown)?;
        staging.hasher.update(bytes);
        staging.received = end;
        Ok(end)
    }

    fn commit(
        &mut self,
        key: TransactionKey,
        descriptor: &ArtifactDescriptor,
    ) -> Result<ArtifactRef, StoreError> {
        let staging = self.staging_for(key)?;
        if staging.descriptor != *descriptor {
            return Err(StoreError::Invalid);
        }
        if staging.received != descriptor.length {
            return Err(StoreError::Incomplete);
        }
        if <[u8; 32]>::from(staging.hasher.clone().finalize()) != descriptor.sha256 {
            return Err(StoreError::Corrupt);
        }
        let slot = staging.slot;
        let header = self.layout.header(slot);
        let durable = self
            .media
            .write(header, &encode_header(descriptor))
            .and_then(|()| self.media.flush());
        self.latch(durable)?;
        self.slots[slot] = Slot::Committed(*descriptor);
        self.staging = None;
        let reference = descriptor.reference;
        self.last = Some((key, TransactionOutcome::Committed { reference }));
        Ok(reference)
    }

    fn cancel(&mut self, key: TransactionKey) -> Result<(), StoreError> {
        self.usable()?;
        if matches!(self.last, Some((last, TransactionOutcome::Committed { .. })) if last == key) {
            return Err(StoreError::CancelTooLate);
        }
        let slot = self.staging_for(key)?.slot;
        self.slots[slot] = Slot::Free;
        self.staging = None;
        self.last = Some((key, TransactionOutcome::Cancelled));
        Ok(())
    }

    fn outcome(&mut self, key: TransactionKey) -> Result<TransactionOutcome, StoreError> {
        self.usable()?;
        match (&self.staging, self.last) {
            (Some(staging), _) if staging.key == key => Ok(TransactionOutcome::Pending {
                received: staging.received,
            }),
            (_, Some((last, outcome))) if last == key => Ok(outcome),
            _ => Err(StoreError::Unknown),
        }
    }
}

impl<M: BlockMedia, const S: usize> ArtifactStore for Disk<M, S> {
    type Handle = BlockHandle;

    fn open(
        &mut self,
        expected: &ArtifactDescriptor,
    ) -> Result<(BlockHandle, ArtifactDescriptor), StoreError> {
        self.usable()?;
        let slot = self.find(&expected.reference).ok_or(StoreError::NotFound)?;
        let Slot::Committed(descriptor) = self.slots[slot] else {
            return Err(StoreError::NotFound);
        };
        let epoch = self.epoch;
        Ok((
            BlockHandle {
                slot,
                epoch,
                descriptor,
            },
            descriptor,
        ))
    }

    fn read_at(
        &mut self,
        handle: &BlockHandle,
        offset: u64,
        output: &mut [u8],
    ) -> Result<usize, StoreError> {
        self.usable()?;
        if handle.epoch != self.epoch
            || self.slots.get(handle.slot) != Some(&Slot::Committed(handle.descriptor))
        {
            return Err(StoreError::Stale);
        }
        let length = handle.descriptor.length;
        if offset >= length {
            return Err(StoreError::OutOfRange);
        }
        let take = output
            .len()
            .min(READ_CHUNK_MAX)
            .min((length - offset) as usize);
        let base = self.layout.header(handle.slot) + 1;
        self.transfer(base, self.slot_bytes(), offset, &mut output[..take], false)
            .map_err(|_| StoreError::Io)?;
        Ok(take)
    }

    fn capacity(&mut self) -> Result<StoreCapacity, StoreError> {
        self.usable()?;
        let bytes = self.slot_bytes();
        let count = |want: fn(&Slot) -> bool| {
            self.slots.iter().filter(|slot| want(slot)).count() as u64 * bytes
        };
        let capacity = S as u64 * bytes;
        Ok(StoreCapacity {
            capacity_bytes: capacity,
            used_bytes: count(|slot| matches!(slot, Slot::Committed(_))),
            reserved_bytes: count(|slot| *slot == Slot::Staging),
            quota_bytes: capacity,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{CatalogChange, CatalogOp, InstallCatalog};
    use crate::store::{open_checked, read_bounded};
    use crate::{PackageIdentity, IDENTITY_LEN};
    use std::vec::Vec;

    const N: usize = 2;
    const S: usize = 3;
    const SLOT_BYTES: usize = 8192;
    const LAYOUT: Layout = Layout::new(N, SLOT_BYTES);

    /// Records unflushed writes separately so a cold boot can drop or keep them.
    /// `budget` counts writes and flushes; the op that exhausts it is the cut.
    #[derive(Clone)]
    struct FakeDisk {
        durable: Vec<[u8; SECTOR]>,
        pending: Vec<(u64, [u8; SECTOR])>,
        budget: Option<usize>,
        ops: usize,
        fail_read: bool,
    }

    impl FakeDisk {
        fn new() -> Self {
            Self {
                durable: std::vec![[0; SECTOR]; LAYOUT.sectors(S).unwrap() as usize],
                pending: Vec::new(),
                budget: None,
                ops: 0,
                fail_read: false,
            }
        }

        fn tick(&mut self) -> Result<(), MediaError> {
            if self.budget == Some(0) {
                return Err(MediaError);
            }
            self.ops += 1;
            if let Some(left) = self.budget.as_mut() {
                *left -= 1;
            }
            Ok(())
        }

        /// Power-cut image: durable sectors plus the chosen unflushed writes.
        fn cold(&self, landed: impl Iterator<Item = usize>) -> Self {
            let mut image = Self {
                pending: Vec::new(),
                budget: None,
                ops: 0,
                ..self.clone()
            };
            for index in landed {
                let (sector, data) = self.pending[index];
                image.durable[sector as usize] = data;
            }
            image
        }

        /// Every in-order prefix of the unflushed writes, plus each one landing
        /// alone (a device may reorder writes between two flushes).
        fn cuts(&self) -> Vec<Self> {
            let count = self.pending.len();
            let prefixes = (0..=count).map(|landed| self.cold(0..landed));
            prefixes
                .chain((0..count).map(|alone| self.cold(alone..alone + 1)))
                .collect()
        }
    }

    impl BlockMedia for FakeDisk {
        fn sectors(&self) -> u64 {
            self.durable.len() as u64
        }
        fn read(&mut self, sector: u64, out: &mut [u8; SECTOR]) -> Result<(), MediaError> {
            if self.fail_read {
                return Err(MediaError);
            }
            *out = *self.durable.get(sector as usize).ok_or(MediaError)?;
            if let Some((_, data)) = self.pending.iter().rev().find(|(s, _)| *s == sector) {
                *out = *data;
            }
            Ok(())
        }
        fn write(&mut self, sector: u64, data: &[u8; SECTOR]) -> Result<(), MediaError> {
            if sector >= self.sectors() {
                return Err(MediaError);
            }
            self.tick()?;
            self.pending.push((sector, *data));
            Ok(())
        }
        fn flush(&mut self) -> Result<(), MediaError> {
            self.tick()?;
            for (sector, data) in self.pending.drain(..) {
                self.durable[sector as usize] = data;
            }
            Ok(())
        }
    }

    fn image(tag: u8) -> Vec<u8> {
        // Crosses a 4 KiB chunk and ends mid-sector.
        (0..5000u32).map(|i| (i as u8) ^ tag).collect()
    }

    fn entry(app: &[u8], version: u64, tag: u8) -> CatalogEntry {
        let bytes = image(tag);
        let sha256: [u8; 32] = Sha256::digest(&bytes).into();
        let mut raw = [0u8; IDENTITY_LEN];
        raw[..app.len()].copy_from_slice(app);
        raw[64..96].fill(1);
        raw[96..100].copy_from_slice(&1u32.to_le_bytes());
        raw[100..108].copy_from_slice(&version.to_le_bytes());
        raw[108..112].copy_from_slice(&(bytes.len() as u32).to_le_bytes());
        raw[112..144].copy_from_slice(&sha256);
        let identity = PackageIdentity::decode(&raw).unwrap();
        CatalogEntry {
            identity,
            artifact: ArtifactDescriptor {
                reference: ArtifactRef {
                    artifact_id: [tag; 32],
                    immutable_generation: u64::from(tag),
                },
                length: bytes.len() as u64,
                sha256,
            },
        }
    }

    fn key(request_id: u64, epoch: u64) -> TransactionKey {
        TransactionKey {
            caller: 9,
            request_id,
            service_epoch: epoch,
        }
    }

    fn stage<M: BlockMedia>(
        disk: &mut Disk<M, S>,
        key: TransactionKey,
        entry: &CatalogEntry,
    ) -> Result<ArtifactRef, StoreError> {
        let bytes = image(entry.artifact.reference.artifact_id[0]);
        disk.begin(key, &entry.artifact)?;
        for (index, chunk) in bytes.chunks(READ_CHUNK_MAX).enumerate() {
            disk.write_chunk(key, (index * READ_CHUNK_MAX) as u64, chunk)?;
        }
        disk.commit(key, &entry.artifact)
    }

    fn read_all<M: BlockMedia>(disk: &mut Disk<M, S>, entry: &CatalogEntry) -> Vec<u8> {
        let handle = open_checked(disk, &entry.artifact).unwrap();
        let mut out = Vec::new();
        let mut buffer = [0; READ_CHUNK_MAX];
        while let Ok(read) = read_bounded(disk, &handle, out.len() as u64, &mut buffer) {
            out.extend_from_slice(&buffer[..read]);
        }
        out
    }

    /// Cold boot: attach, recover the journal through the disk, adopt.
    fn boot(
        media: FakeDisk,
        epoch: u64,
    ) -> Result<(Disk<FakeDisk, S>, InstallCatalog<N>, Journal), ()> {
        let mut disk = Disk::<_, S>::attach(media, epoch).map_err(|_| ())?;
        let mut catalog = InstallCatalog::<N>::new(epoch);
        let mut journal = Journal::new();
        journal
            .recover_into(&mut disk, &mut catalog)
            .map_err(|_| ())?;
        let (_, entries) = catalog.snapshot().map_err(|_| ())?;
        disk.adopt(entries).map_err(|_| ())?;
        Ok((disk, catalog, journal))
    }

    fn formatted() -> FakeDisk {
        let mut media = format::<_, S>(FakeDisk::new(), LAYOUT).unwrap();
        assert!(media.pending.is_empty());
        media.ops = 0;
        media
    }

    fn mutate<M: BlockMedia>(
        disk: &mut Disk<M, S>,
        catalog: &mut InstallCatalog<N>,
        journal: &mut Journal,
        op: CatalogOp,
        value: CatalogEntry,
        staged: bool,
    ) -> Result<(), ()> {
        let intent = catalog
            .prepare(op, catalog.service_epoch(), catalog.generation(), value)
            .map_err(|_| ())?;
        let change: CatalogChange = catalog
            .apply(&intent, staged.then_some(value.artifact.reference))
            .map_err(|_| ())?;
        journal.commit(disk, catalog).map_err(|_| ())?;
        if let Some(released) = change.released {
            disk.release(released).map_err(|_| ())?;
        }
        Ok(())
    }

    /// Install v1, update to v2, remove: the order the installer uses
    /// (store commit, catalogue apply, journal commit, then release).
    fn scenario(media: &mut FakeDisk, epoch: u64, durable: &mut u64) -> Result<(), ()> {
        let mut disk = Disk::<_, S>::attach(media, epoch).map_err(|_| ())?;
        let mut catalog = InstallCatalog::<N>::new(epoch);
        let mut journal = Journal::new();
        journal
            .recover_into(&mut disk, &mut catalog)
            .map_err(|_| ())?;
        let (v1, v2) = (entry(b"org.example.p", 1, 1), entry(b"org.example.p", 2, 2));
        stage(&mut disk, key(1, epoch), &v1).map_err(|_| ())?;
        mutate(
            &mut disk,
            &mut catalog,
            &mut journal,
            CatalogOp::Install,
            v1,
            true,
        )?;
        *durable = 2;
        stage(&mut disk, key(2, epoch), &v2).map_err(|_| ())?;
        mutate(
            &mut disk,
            &mut catalog,
            &mut journal,
            CatalogOp::Update,
            v2,
            true,
        )?;
        *durable = 3;
        mutate(
            &mut disk,
            &mut catalog,
            &mut journal,
            CatalogOp::Remove,
            v2,
            false,
        )?;
        *durable = 4;
        Ok(())
    }

    #[test]
    fn install_survives_a_cold_boot_and_reads_back_exactly() {
        let mut media = formatted();
        let mut disk = Disk::<_, S>::attach(&mut media, 1).unwrap();
        let mut catalog = InstallCatalog::<N>::new(1);
        let mut journal = Journal::new();
        journal.recover_into(&mut disk, &mut catalog).unwrap();
        let v1 = entry(b"org.example.p", 1, 1);
        stage(&mut disk, key(1, 1), &v1).unwrap();
        mutate(
            &mut disk,
            &mut catalog,
            &mut journal,
            CatalogOp::Install,
            v1,
            true,
        )
        .unwrap();
        assert_eq!(read_all(&mut disk, &v1), image(1));
        let (mut disk, catalog, _) = boot(media.cold(0..0), 2).unwrap();
        assert_eq!(catalog.generation(), 2);
        assert_eq!(catalog.lookup(v1.identity.app_id()).unwrap(), Some(&v1));
        assert_eq!(read_all(&mut disk, &v1), image(1));
        assert_eq!(disk.capacity().unwrap().used_bytes, SLOT_BYTES as u64);
    }

    #[test]
    fn every_cut_recovers_exactly_one_committed_state() {
        let mut full = formatted();
        let mut durable = 1;
        scenario(&mut full, 1, &mut durable).unwrap();
        let total = full.ops;
        assert!(total > 20);
        let (v1, v2) = (entry(b"org.example.p", 1, 1), entry(b"org.example.p", 2, 2));
        let app = *v1.identity.app_id();
        for cut in 0..total {
            let mut media = formatted();
            media.budget = Some(cut);
            let mut durable = 1;
            assert!(scenario(&mut media, 1, &mut durable).is_err());
            for (landed, cold) in media.cuts().into_iter().enumerate() {
                let (mut disk, catalog, _) = boot(cold, 2)
                    .unwrap_or_else(|()| panic!("cut {cut}, landed {landed}: no recovery"));
                let generation = catalog.generation();
                // A commit that returned Ok is never lost; the in-flight one may land.
                assert!(
                    generation == durable || generation == durable + 1,
                    "cut {cut}: generation {generation}, durable {durable}"
                );
                let found = catalog.lookup(&app).unwrap().copied();
                let expected = match generation {
                    1 | 4 => None,
                    2 => Some(v1),
                    _ => Some(v2),
                };
                assert_eq!(found, expected, "cut {cut}, landed {landed}");
                if let Some(entry) = found {
                    let tag = entry.artifact.reference.artifact_id[0];
                    assert_eq!(read_all(&mut disk, &entry), image(tag));
                }
                // Only the referenced slot is in use; orphans are free.
                let used = disk.capacity().unwrap().used_bytes;
                assert_eq!(used, u64::from(found.is_some()) * SLOT_BYTES as u64);
            }
        }
    }

    /// P storage rule R1/R2 (#592 c7581342415): install, update and remove
    /// touch only installer-owned sectors. On a medium larger than the layout,
    /// every sector past the range (here a stand-in for the document volume)
    /// stays byte for byte identical: after format, after the full scenario,
    /// in every power-cut image and after recovery from it. The native case
    /// checks the same with the document-volume image hash (A02 `remove`).
    #[test]
    fn sectors_past_the_installer_range_stay_byte_identical() {
        const DOCUMENTS: usize = 64;
        let range = LAYOUT.sectors(S).unwrap() as usize;
        let documents = |media: &FakeDisk| -> [u8; 32] {
            let mut hash = Sha256::new();
            for sector in &media.durable[range..] {
                hash.update(sector);
            }
            hash.finalize().into()
        };
        let blank = || {
            let mut media = FakeDisk::new();
            media
                .durable
                .extend((0..DOCUMENTS).map(|n| [(n as u8) ^ 0x5a; SECTOR]));
            media
        };
        let before = documents(&blank());
        let fresh = || {
            let mut media = format::<_, S>(blank(), LAYOUT).unwrap();
            media.ops = 0;
            media
        };
        assert_eq!(documents(&fresh()), before, "format stays in range");
        let in_range = |media: &FakeDisk| media.pending.iter().all(|(s, _)| (*s as usize) < range);

        let mut full = fresh();
        let mut durable = 1;
        scenario(&mut full, 1, &mut durable).unwrap();
        assert_eq!(durable, 4, "install, update and remove all committed");
        assert_eq!(documents(&full), before);
        let total = full.ops;
        for cut in 0..total {
            let mut media = fresh();
            media.budget = Some(cut);
            let mut durable = 1;
            assert!(scenario(&mut media, 1, &mut durable).is_err());
            assert!(in_range(&media), "cut {cut}: unflushed write out of range");
            for (landed, cold) in media.cuts().into_iter().enumerate() {
                assert_eq!(documents(&cold), before, "cut {cut}, landed {landed}");
                let (disk, _, _) = boot(cold, 2)
                    .unwrap_or_else(|()| panic!("cut {cut}, landed {landed}: no recovery"));
                let recovered = disk.into_media();
                assert!(recovered.pending.is_empty() || in_range(&recovered));
                assert_eq!(documents(&recovered), before, "recovery stays in range");
            }
        }
    }

    #[test]
    fn epoch_never_reaches_the_medium() {
        // B verdict Q3-a on #924.
        let (mut one, mut seven) = (formatted(), formatted());
        scenario(&mut one, 1, &mut 0).unwrap();
        scenario(&mut seven, 7, &mut 0).unwrap();
        assert!(one.durable == seven.durable);
    }

    #[test]
    fn attach_refuses_an_unformatted_or_altered_superblock() {
        assert!(matches!(
            Disk::<_, S>::attach(FakeDisk::new(), 1),
            Err(BlockError::NotFormatted)
        ));
        let mut media = formatted();
        media.durable[0][20] ^= 1;
        assert!(matches!(
            Disk::<_, S>::attach(media, 1),
            Err(BlockError::NotFormatted)
        ));
        assert!(matches!(
            Disk::<_, S>::attach(formatted(), 0),
            Err(BlockError::NotFormatted)
        ));
        // A superblock for more slots than this build expects is refused.
        assert!(matches!(
            Disk::<_, 2>::attach(formatted(), 1),
            Err(BlockError::NotFormatted)
        ));
        let mut small = FakeDisk::new();
        small.durable.truncate(4);
        assert!(matches!(
            format::<_, S>(small, LAYOUT),
            Err(BlockError::NotFormatted)
        ));
        // B (#944): a crafted superblock with a valid digest whose sizes
        // overflow is refused, never a panic or a wrapped layout.
        for huge in [
            Layout {
                journal_sectors: u64::MAX / 2 + 1,
                data_sectors: 1,
            },
            Layout {
                journal_sectors: 1,
                data_sectors: u64::MAX,
            },
            Layout {
                journal_sectors: 1,
                data_sectors: u64::MAX / SECTOR as u64 + 1,
            },
            // Fits until the final add: 1 + 2 * (MAX / 2) == MAX, plus the slots.
            Layout {
                journal_sectors: u64::MAX / 2,
                data_sectors: 1,
            },
        ] {
            assert_eq!(huge.sectors(S), None);
            let mut media = formatted();
            media.durable[0] = superblock(huge, S);
            assert!(matches!(
                Disk::<_, S>::attach(media, 1),
                Err(BlockError::NotFormatted)
            ));
            assert!(matches!(
                format::<_, S>(FakeDisk::new(), huge),
                Err(BlockError::NotFormatted)
            ));
        }
    }

    #[test]
    fn a_referenced_slot_that_does_not_rehash_fails_closed() {
        // Install v1, then flip one data byte of its slot.
        let mut media = formatted();
        let mut disk = Disk::<_, S>::attach(&mut media, 1).unwrap();
        let mut catalog = InstallCatalog::<N>::new(1);
        let mut journal = Journal::new();
        journal.recover_into(&mut disk, &mut catalog).unwrap();
        let v1 = entry(b"org.example.p", 1, 1);
        stage(&mut disk, key(1, 1), &v1).unwrap();
        mutate(
            &mut disk,
            &mut catalog,
            &mut journal,
            CatalogOp::Install,
            v1,
            true,
        )
        .unwrap();
        let data = LAYOUT.header(0) as usize + 1;
        media.durable[data][7] ^= 1;
        let mut disk = Disk::<_, S>::attach(media.clone(), 2).unwrap();
        let mut catalog = InstallCatalog::<N>::new(2);
        Journal::new()
            .recover_into(&mut disk, &mut catalog)
            .unwrap();
        let (_, entries) = catalog.snapshot().unwrap();
        assert_eq!(disk.adopt(entries), Err(StoreError::Corrupt));
        // Latched: no read, no write until remount.
        assert!(matches!(disk.open(&v1.artifact), Err(StoreError::Unknown)));
        assert_eq!(
            disk.begin(key(1, 2), &v1.artifact),
            Err(StoreError::Unknown)
        );
        // A read error while adopting is Unknown, not Corrupt.
        let mut disk = Disk::<_, S>::attach(media, 2).unwrap();
        let mut catalog = InstallCatalog::<N>::new(2);
        Journal::new()
            .recover_into(&mut disk, &mut catalog)
            .unwrap();
        disk.media.fail_read = true;
        let (_, entries) = catalog.snapshot().unwrap();
        assert_eq!(disk.adopt(entries), Err(StoreError::Unknown));
    }

    #[test]
    fn writer_binds_the_key_and_refuses_without_mutation() {
        let mut media = formatted();
        let mut disk = Disk::<_, S>::attach(&mut media, 4).unwrap();
        let (v1, v2) = (entry(b"org.example.p", 1, 1), entry(b"org.example.q", 1, 2));
        let k = key(1, 4);
        assert_eq!(disk.begin(key(1, 3), &v1.artifact), Err(StoreError::Stale));
        let mut big = v1.artifact;
        big.length = SLOT_BYTES as u64 + 1;
        assert_eq!(disk.begin(k, &big), Err(StoreError::Full));
        disk.begin(k, &v1.artifact).unwrap();
        assert_eq!(disk.begin(key(2, 4), &v2.artifact), Err(StoreError::Busy));
        let bytes = image(1);
        assert_eq!(
            disk.write_chunk(key(2, 4), 0, &bytes[..10]),
            Err(StoreError::Stale)
        );
        assert_eq!(
            disk.write_chunk(k, 1, &bytes[..10]),
            Err(StoreError::OutOfOrder)
        );
        assert_eq!(disk.write_chunk(k, 0, &bytes[..10]), Ok(10));
        assert_eq!(
            disk.outcome(k),
            Ok(TransactionOutcome::Pending { received: 10 })
        );
        assert_eq!(disk.commit(k, &v1.artifact), Err(StoreError::Incomplete));
        disk.cancel(k).unwrap();
        assert_eq!(disk.outcome(k), Ok(TransactionOutcome::Cancelled));
        // Wrong bytes of the right length are refused at commit.
        disk.begin(key(2, 4), &v1.artifact).unwrap();
        let mut wrong = bytes.clone();
        wrong[4999] ^= 1;
        for (index, chunk) in wrong.chunks(READ_CHUNK_MAX).enumerate() {
            disk.write_chunk(key(2, 4), (index * READ_CHUNK_MAX) as u64, chunk)
                .unwrap();
        }
        assert_eq!(
            disk.commit(key(2, 4), &v1.artifact),
            Err(StoreError::Corrupt)
        );
        disk.cancel(key(2, 4)).unwrap();
        assert_eq!(disk.capacity().unwrap().reserved_bytes, 0);
        stage(&mut disk, key(3, 4), &v1).unwrap();
        assert_eq!(disk.cancel(key(3, 4)), Err(StoreError::CancelTooLate));
        assert_eq!(disk.begin(key(4, 4), &v1.artifact), Err(StoreError::Replay));
    }

    #[test]
    fn released_slot_makes_open_handles_stale() {
        let mut media = formatted();
        let mut disk = Disk::<_, S>::attach(&mut media, 1).unwrap();
        let v1 = entry(b"org.example.p", 1, 1);
        stage(&mut disk, key(1, 1), &v1).unwrap();
        let handle = open_checked(&mut disk, &v1.artifact).unwrap();
        disk.release(v1.artifact.reference).unwrap();
        let mut out = [0; 16];
        assert_eq!(
            read_bounded(&mut disk, &handle, 0, &mut out),
            Err(StoreError::Stale)
        );
        assert!(matches!(
            open_checked(&mut disk, &v1.artifact),
            Err(StoreError::NotFound)
        ));
    }

    #[test]
    fn a_media_error_while_staging_latches_unknown() {
        let mut media = formatted();
        media.budget = Some(1);
        let mut disk = Disk::<_, S>::attach(&mut media, 1).unwrap();
        let v1 = entry(b"org.example.p", 1, 1);
        assert_eq!(stage(&mut disk, key(1, 1), &v1), Err(StoreError::Unknown));
        assert_eq!(disk.outcome(key(1, 1)), Err(StoreError::Unknown));
        assert!(matches!(disk.capacity(), Err(StoreError::Unknown)));
    }

    #[test]
    fn journal_region_is_bounded() {
        let mut disk = Disk::<_, S>::attach(formatted(), 1).unwrap();
        let limit = (LAYOUT.journal_sectors as usize) * SECTOR;
        let mut out = [0; 4];
        assert_eq!(
            JournalMedia::read(&mut disk, 2, 0, &mut out),
            Err(MediaError)
        );
        assert_eq!(
            JournalMedia::read(&mut disk, 1, limit - 2, &mut out),
            Err(MediaError)
        );
        assert_eq!(
            JournalMedia::write(&mut disk, 0, limit - 2, &out),
            Err(MediaError)
        );
    }
}
