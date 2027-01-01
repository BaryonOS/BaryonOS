#![no_std]
#![forbid(unsafe_code)]

//! Reads FAT16 and FAT32 file systems from a disk that nobody trusts, such as a USB stick.
//! There is no way to write. Every number on the disk is checked before it is used, and every
//! walk has a fixed end.
//!
//! [`Disk::table`] tells how the disk is divided, [`Disk::partition`] gives one part and
//! [`Disk::open`] the file system in it. Sources: Microsoft's FAT description, ECMA-107 and
//! UEFI 2.11, chapters 5 and 13.3.
//!
//! Limits:
//! - No FAT12 and no exFAT, only the four entries of an MBR itself, and no repair of a GPT from
//!   its second copy.
//! - Refused, although some tools make them: FAT32 with fewer than 65525 clusters
//!   ([`Error::SmallFat32`]) and a file system larger than its partition ([`Error::Volume`]).
//! - A file is read up to its size. A chain that runs in a circle or goes on after the size is
//!   not always noticed, and neither are two files that share clusters.
//! - Letters outside ASCII in a short name are not decoded.
//! - Every walk ends, but on a large disk that can take many reads, so the caller needs a limit
//!   of time.
//!
//! Other formats are not named here. `services/volume/src/foreign.rs` recognises them, and a
//! caller can give it the blocks from [`Partition::start`]. Nothing connects the two yet.

mod directory;
mod volume;

pub use directory::{Directory, Doubts, Entry};
pub use volume::{File, Volume};

use boot_protocol::gpt;
use core::sync::atomic::{AtomicU64, Ordering};

const MAX_BLOCK: usize = 4096;
/// A table for 128 partitions has 16 KiB. The limit keeps a false count from reading the
/// whole disk.
const MAX_GPT_BYTES: u64 = 128 * 1024;

/// Gives every disk its own number. A stick that comes after another is another disk, also if
/// both have their file system at the same place.
static DISKS: AtomicU64 = AtomicU64::new(0);

/// The source of the blocks. The reader never asks for a block at or after `count()`.
pub trait Blocks {
    /// Bytes in one block. Asked once.
    fn size(&self) -> usize;
    /// Blocks on the disk. Asked once.
    fn count(&self) -> u64;
    /// Fills `into`, which has the size of one block, or fails.
    fn read(&mut self, block: u64, into: &mut [u8]) -> Result<(), ReadFailed>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReadFailed;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// The disk did not give the block.
    Read,
    /// The blocks of the disk do not have 512 or 4096 bytes.
    BlockSize,
    /// Something points past the end of the disk.
    Outside,
    /// The partition table cannot be right.
    Table,
    /// There is no FAT file system here. It can be another one.
    NotFat,
    /// FAT12, which this reader does not open.
    Fat12,
    /// FAT32 with so few clusters that Microsoft's description calls it FAT16 or FAT12.
    SmallFat32,
    /// The file system was made for another block size.
    SectorSize,
    /// The first sector of the file system contradicts itself or the partition.
    Volume,
    /// The clusters of a file or directory are not the chain that they must be.
    Chain,
    /// The directory has more entries than FAT allows.
    DirectoryTooLong,
    /// A file was opened as a directory, or a directory as a file.
    WrongKind,
    /// An entry, file or directory was used with another volume than its own.
    OtherVolume,
}

/// How a disk is divided.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Table(Kind);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind {
    Whole,
    Mbr,
    Gpt {
        block: u64,
        count: u32,
        entry: u32,
        first: u64,
        last: u64,
    },
}

impl Table {
    /// The number of places for a partition. Many can be empty.
    pub fn places(&self) -> u32 {
        match self.0 {
            Kind::Whole => 1,
            Kind::Mbr => 4,
            Kind::Gpt { count, .. } => count,
        }
    }
}

/// Blocks of the disk that can hold a file system. They are inside the disk.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Partition {
    start: u64,
    blocks: u64,
}

impl Partition {
    /// The first block, for a caller that wants to know what is there instead of FAT.
    pub fn start(&self) -> u64 {
        self.start
    }

    pub fn blocks(&self) -> u64 {
        self.blocks
    }
}

/// A disk, with room for the one block that was read last.
pub struct Disk<B> {
    source: B,
    number: u64,
    size: usize,
    count: u64,
    held: Option<u64>,
    buffer: [u8; MAX_BLOCK],
}

/// Whether the first byte of an entry of an MBR says neither "start from here" nor "do not".
fn impossible(entry: &[u8]) -> bool {
    entry[0] & 0x7f != 0
}

impl<B: Blocks> Disk<B> {
    pub fn new(source: B) -> Result<Self, Error> {
        let (size, count) = (source.size(), source.count());
        if size != 512 && size != MAX_BLOCK {
            return Err(Error::BlockSize);
        }
        Ok(Self {
            source,
            number: DISKS.fetch_add(1, Ordering::Relaxed),
            size,
            count,
            held: None,
            buffer: [0; MAX_BLOCK],
        })
    }

    fn load(&mut self, block: u64) -> Result<&[u8], Error> {
        if block >= self.count {
            return Err(Error::Outside);
        }
        let buffer = &mut self.buffer[..self.size];
        if self.held != Some(block) {
            // A read that fails can leave anything in the buffer.
            self.held = None;
            self.source
                .read(block, buffer)
                .map_err(|ReadFailed| Error::Read)?;
            self.held = Some(block);
        }
        Ok(buffer)
    }

    /// Finds out how the disk is divided. A stick often has no table and one file system from
    /// its first block. Both ways have the same mark at the end of the first sector, and the
    /// first sector of a file system has program code where a table would be. So it is no table if
    /// no used entry has a possible first byte. If a FAT file system starts at block 0, one
    /// impossible entry is enough, and so is an entry from block 0: some tools describe the
    /// whole stick that way. Without one there, a damaged entry does not hide the others.
    pub fn table(&mut self) -> Result<Table, Error> {
        let sector = self.load(0)?;
        let used = || {
            let entries = (0..4).map(|place| &sector[446 + 16 * place..]);
            entries.filter(|entry| entry[4] != 0)
        };
        if sector[510..512] != [0x55, 0xaa]
            || used().next().is_none()
            || used().all(impossible)
            || (used().any(|entry| impossible(entry) || le32(entry, 8) == 0)
                && volume::is_fat(sector))
        {
            return Ok(Table(Kind::Whole));
        }
        if used().all(|entry| entry[4] != 0xee) {
            return Ok(Table(Kind::Mbr));
        }

        // The first sector promises a GPT, so a disk without one is damaged.
        let sectors = self.count;
        let header = self.load(1)?;
        if !matches!(gpt::disk_guid(header, sectors), Ok(Some(_))) {
            return Err(Error::Table);
        }
        let (first, last, block) = (le64(header, 40), le64(header, 48), le64(header, 72));
        let (count, entry, sum) = (le32(header, 80), le32(header, 84), le32(header, 88));
        let bytes = u64::from(count) * u64::from(entry);
        if bytes > MAX_GPT_BYTES || self.checksum(block, bytes)? != sum {
            return Err(Error::Table);
        }
        Ok(Table(Kind::Gpt {
            block,
            count,
            entry,
            first,
            last,
        }))
    }

    /// The partition at a place of the table. `None`: the place is empty.
    pub fn partition(&mut self, table: &Table, place: u32) -> Result<Option<Partition>, Error> {
        if place >= table.places() {
            return Ok(None);
        }
        let (start, end) = match table.0 {
            Kind::Whole => (0, self.count),
            Kind::Mbr => {
                let entry = &self.load(0)?[446 + 16 * place as usize..];
                if entry[4] == 0 {
                    return Ok(None);
                }
                let start = u64::from(le32(entry, 8));
                // The table itself stands at block 0.
                if impossible(entry) || start == 0 {
                    return Err(Error::Table);
                }
                (start, start + u64::from(le32(entry, 12)))
            }
            Kind::Gpt {
                block,
                entry,
                first,
                last,
                ..
            } => {
                let size = self.size as u64;
                let at = u64::from(place) * u64::from(entry);
                let entry = &self.load(block + at / size)?[(at % size) as usize..];
                if entry[..16] == [0; 16] {
                    return Ok(None);
                }
                let (start, end) = (le64(entry, 32), le64(entry, 40));
                if start < first || end > last {
                    return Err(Error::Table);
                }
                // `last` is a block of the disk, so this cannot overflow.
                (start, end + 1)
            }
        };
        if start >= end {
            return Err(Error::Table);
        }
        if end > self.count {
            return Err(Error::Outside);
        }
        Ok(Some(Partition {
            start,
            blocks: end - start,
        }))
    }

    /// CRC-32 of `bytes` bytes from the start of `block` (UEFI 2.11, section 5.3.2).
    fn checksum(&mut self, mut block: u64, bytes: u64) -> Result<u32, Error> {
        let (mut crc, mut left) = (!0u32, bytes as usize);
        while left > 0 {
            let part = left.min(self.size);
            for byte in &self.load(block)?[..part] {
                crc ^= u32::from(*byte);
                for _ in 0..8 {
                    crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
                }
            }
            left -= part;
            block += 1;
        }
        Ok(!crc)
    }
}

// Every caller reads at a fixed place in a slice that is known to be long enough.
fn le16(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn le32(bytes: &[u8], at: usize) -> u32 {
    u32::from(le16(bytes, at)) | u32::from(le16(bytes, at + 2)) << 16
}

fn le64(bytes: &[u8], at: usize) -> u64 {
    u64::from(le32(bytes, at)) | u64::from(le32(bytes, at + 4)) << 32
}
