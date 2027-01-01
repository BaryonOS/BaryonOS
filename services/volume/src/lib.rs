//! Allocator-free M6e copy-on-write document volume (S04/S05), extended in
//! v2 with collections, metadata, restorable history and transactions (S06).
//!
//! Two alternating table copies describe every live object; content lives in
//! fixed 4 KiB chunks. A mutation writes new content only into chunks that the
//! durable table does not reference, flushes, then writes the next table copy
//! and flushes again. Space of replaced or deleted objects is reused by later
//! commits without a separate compaction pass and without a record limit.
//!
//! FNV-64 detects accidental corruption and torn writes only; it is not
//! authentication, encryption or rollback protection (B02 remains open).
#![no_std]
#![forbid(unsafe_code)]

pub mod archive;
pub mod client;
pub mod foreign;
pub mod notice;
pub mod page;
pub mod question;
#[cfg(feature = "seal")]
pub mod seal;
pub mod service;
pub mod store;
pub mod table;
pub mod upload;
pub mod ustar;
pub mod wire;

pub use catalog_core::wire::{checksum_update, valid_name, FNV_OFFSET};

pub const SECTOR: usize = 512;
/// Domains 0 and 1: the table v2/v3 layout, the shared chunk pool and the
/// collections. Every v2/v3 sector keeps its position for these two.
pub const LEGACY_DOMAINS: usize = 2;
pub const LEGACY_OBJECTS: usize = LEGACY_DOMAINS * PER_DOMAIN;
/// Header, collections, then two sectors per object (head+current, history)
/// of domains 0 and 1. Domains 2 and 3 live in the extensions below.
pub const TABLE_SECTORS: u64 = 2 + 2 * LEGACY_OBJECTS as u64;
pub const DATA_START: u64 = 2 * TABLE_SECTORS;
pub const CHUNK_SECTORS: u64 = 8;
pub const CHUNK: usize = 4096;
/// Chunks shared by domains 0 and 1.
pub const CHUNKS: usize = 64;
pub const VOLUME_SECTORS: u64 = DATA_START + CHUNKS as u64 * CHUNK_SECTORS;
/// Table v4: domain 2, used only by the desktop settings service. It has no
/// collections and a private pool of chunks `CHUNKS..V4_CHUNKS`, placed
/// directly after the shared data area.
pub const SYSTEM_DOMAIN: usize = 2;
pub const SYSTEM_CHUNKS: usize = 8;
pub const V4_CHUNKS: usize = CHUNKS + SYSTEM_CHUNKS;
/// Per table slot: domain 2's head and history sectors, after the private
/// pool; slot `s` starts at `EXTENSION_START + s * EXTENSION_SECTORS`.
pub const EXTENSION_SECTORS: u64 = 2 * PER_DOMAIN as u64;
pub const EXTENSION_START: u64 = DATA_START + V4_CHUNKS as u64 * CHUNK_SECTORS;
pub const VOLUME_SECTORS_V4: u64 = EXTENSION_START + 2 * EXTENSION_SECTORS;
/// Table v5: domain 3, used only by the protected project service. Like
/// domain 2 it has no collections and a private pool. The pool holds every
/// object at full length with its whole history plus one staged upload, so
/// a project save never fails for lack of space.
pub const PROJECT_DOMAIN: usize = 3;
pub const PROJECT_CHUNKS: usize = (PER_DOMAIN * (1 + HISTORY) + 1) * MAX_CHUNKS;
/// First project chunk. Chunk numbers stay linear in the sector address, so
/// the numbers in between cover the v4 extension and belong to no pool.
pub const PROJECT_FIRST: usize = ((VOLUME_SECTORS_V4 - DATA_START) / CHUNK_SECTORS) as usize;
/// One past the highest chunk number of any pool.
pub const ALL_CHUNKS: usize = PROJECT_FIRST + PROJECT_CHUNKS;
/// Domain 3's sectors per table slot, laid out like the v4 extension.
pub const PROJECT_EXTENSION_START: u64 = DATA_START + ALL_CHUNKS as u64 * CHUNK_SECTORS;
pub const VOLUME_SECTORS_V5: u64 = PROJECT_EXTENSION_START + 2 * EXTENSION_SECTORS;
const _: () = assert!(DATA_START + PROJECT_FIRST as u64 * CHUNK_SECTORS == VOLUME_SECTORS_V4);
pub const DOMAINS: usize = 4;
pub const PER_DOMAIN: usize = 8;
/// Document apps; each holds at most one grant on one document.
pub const DOCUMENT_APPS: usize = 2;
pub const OBJECTS: usize = DOMAINS * PER_DOMAIN;
/// Personal places reserved for text that Files keeps for a person who has not saved it
/// yet. That of document `n` below `PER_DOMAIN` is `KEPT.start + n`; in the second row, from
/// `KEPT.start + PER_DOMAIN`, the text itself names its document (#1658). An ordinary
/// record of format 7, in no list or search, and never one of the person's documents.
pub const KEPT: core::ops::Range<u64> = OBJECTS as u64..(OBJECTS + 2 * PER_DOMAIN) as u64;
/// Personal documents have the numbers `0..PER_DOMAIN`, and on a volume of format 7 also
/// those from here.
pub const FIRST_MORE: u64 = KEPT.end;
/// Places of init reserved for the key states of accounts: that of the account at place
/// `n` is `KEY_STATES.start + n`. Only the first is in use (#1765).
pub const KEY_STATES: core::ops::Range<u64> = PER_DOMAIN as u64..2 * PER_DOMAIN as u64;
pub const MAX_CHUNKS: usize = 16;
pub const MAX_LENGTH: usize = MAX_CHUNKS * CHUNK;
/// Committed plus staged chunks of domain 0 or 1 (others: `quota`).
/// Quotas deliberately overcommit the 64-chunk shared pool (2 x 40), so
/// both Quota and Full are reachable.
pub const QUOTA: usize = 40;
pub const NAME: usize = 32;
pub const NO_CHUNK: u16 = 0xffff;
/// Earlier versions retained per object (newest first).
pub const HISTORY: usize = 2;
/// Named collections per domain (index 1..=COLLECTIONS; 0 = none).
pub const COLLECTIONS: usize = 4;
/// Sub-operations in one atomic TRANSACT.
pub const TRANSACT_MAX: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Status {
    Ok = 0,
    Invalid = -1,
    NoSys = -2,
    Range = -3,
    Access = -5,
    Stale = -10,
    Io = -12,
    Timeout = -13,
    NoDevice = -14,
    Protocol = -15,
    Unknown = -16,
    Full = -17,
    Corrupt = -18,
    NotFound = -19,
    Quota = -20,
    Busy = -21,
    /// The kernel quarantined the volume lane after a wake (H05-T5c, the
    /// kernel's `QUARANTINED`): terminal until reboot, never retried, and
    /// distinct from Timeout (-13) and NoDevice (-14).
    Quarantined = -24,
    /// The volume service could not confirm the pre-sleep volume state
    /// during remount. Terminal until a cold reboot.
    RemountRefused = -26,
    /// #1209: the device already carries a partition table, a file system or
    /// other data that is not ours; every request is refused and nothing is
    /// written. Distinct from Access (no permission).
    Foreign = -29,
    /// A newer release wrote the volume. It is not damaged: nothing is written, repaired
    /// or made again.
    Newer = -35,
}

impl Status {
    pub fn from_code(code: i64) -> Self {
        match code {
            0 => Self::Ok,
            -1 => Self::Invalid,
            -2 => Self::NoSys,
            -3 => Self::Range,
            -5 => Self::Access,
            -10 => Self::Stale,
            -12 => Self::Io,
            -13 => Self::Timeout,
            -14 => Self::NoDevice,
            -16 => Self::Unknown,
            -17 => Self::Full,
            -18 => Self::Corrupt,
            -19 => Self::NotFound,
            -20 => Self::Quota,
            -21 => Self::Busy,
            -24 => Self::Quarantined,
            -26 => Self::RemountRefused,
            -29 => Self::Foreign,
            -35 => Self::Newer,
            _ => Self::Protocol,
        }
    }
}

/// Synchronous block access through the service's own scoped capability.
/// `sector` is relative to the granted scope. Success of `write` means only
/// that the device completed it; durability requires a later `flush`.
pub trait Disk {
    /// Maximum bytes that one read request can complete together.
    fn read_batch_max(&self) -> usize {
        CHUNK
    }
    fn read(&mut self, sector: u64, buffer: &mut [u8; SECTOR]) -> Result<(), Status>;
    /// Read whole sectors from `first` on. A disk that can read more than one
    /// per request does so here.
    fn read_run(&mut self, first: u64, buffer: &mut [u8]) -> Result<(), Status> {
        let (sectors, rest) = buffer.as_chunks_mut::<SECTOR>();
        if !rest.is_empty() {
            return Err(Status::Invalid);
        }
        for (sector, bytes) in (first..).zip(sectors) {
            self.read(sector, bytes)?;
        }
        Ok(())
    }
    fn write(&mut self, sector: u64, buffer: &[u8; SECTOR]) -> Result<(), Status>;
    fn flush(&mut self) -> Result<(), Status>;
    /// Before the first write of a table copy. On a disk that others can cause to reset, a flush
    /// also fails for a reset from before this commit. That has to come out while the current
    /// table still stands alone: after the write it would close the instance.
    fn settle(&mut self) -> Result<(), Status> {
        Ok(())
    }
}

/// A borrowed disk is a disk, so owning adapters such as `DiskSource` also
/// accept `&mut disk`.
impl<D: Disk> Disk for &mut D {
    fn read_batch_max(&self) -> usize {
        (**self).read_batch_max()
    }
    fn read(&mut self, sector: u64, buffer: &mut [u8; SECTOR]) -> Result<(), Status> {
        (**self).read(sector, buffer)
    }
    fn read_run(&mut self, first: u64, buffer: &mut [u8]) -> Result<(), Status> {
        (**self).read_run(first, buffer)
    }
    fn write(&mut self, sector: u64, buffer: &[u8; SECTOR]) -> Result<(), Status> {
        (**self).write(sector, buffer)
    }
    fn flush(&mut self) -> Result<(), Status> {
        (**self).flush()
    }
    fn settle(&mut self) -> Result<(), Status> {
        (**self).settle()
    }
}

pub const fn domain_of(object: usize) -> usize {
    object / PER_DOMAIN
}

/// Chunks `domain` may allocate: the shared pool for domains 0 and 1, the
/// private pool for domain 2 or 3. No domain ever allocates from another pool.
pub const fn pool(domain: usize) -> core::ops::Range<u16> {
    match domain {
        SYSTEM_DOMAIN => CHUNKS as u16..V4_CHUNKS as u16,
        PROJECT_DOMAIN => PROJECT_FIRST as u16..ALL_CHUNKS as u16,
        _ => 0..CHUNKS as u16,
    }
}

/// Committed plus staged chunks of `domain`: `QUOTA` for domains 0 and 1,
/// the private pool for domains 2 and 3.
pub const fn quota(domain: usize) -> usize {
    match domain {
        SYSTEM_DOMAIN => SYSTEM_CHUNKS,
        PROJECT_DOMAIN => PROJECT_CHUNKS,
        _ => QUOTA,
    }
}

pub const fn chunks_for(length: usize) -> usize {
    length.div_ceil(CHUNK)
}

pub fn get16(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}
pub fn get32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}
pub fn get64(bytes: &[u8], at: usize) -> u64 {
    let mut word = [0; 8];
    word.copy_from_slice(&bytes[at..at + 8]);
    u64::from_le_bytes(word)
}
pub fn put16(bytes: &mut [u8], at: usize, value: u16) {
    bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
}
pub fn put32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}
pub fn put64(bytes: &mut [u8], at: usize, value: u64) {
    bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
}
