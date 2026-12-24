//! BootInfo record of the copy of an installation medium in memory (issue 1824). The
//! loader reads the medium through the firmware, so the kernel needs no driver for it.
//!
//! The copy lies above [`ALLOCATION_LIMIT`]. The kernel hands out frames only below that,
//! so it can never use the copy as free memory.
use crate::{
    install::{INSTALL_OFFSET, INSTALL_SIZE},
    MemoryMap, Range, ALLOCATION_LIMIT, LOADER_LIMIT, PAGE_SIZE,
};

/// Byte offset within the BootInfo page, after the record of the installation.
pub const MEDIUM_OFFSET: u64 = INSTALL_OFFSET + INSTALL_SIZE as u64;
/// Bytes of the record.
pub const MEDIUM_SIZE: usize = 24;
/// The copy in sectors of 512 bytes; the loader checks that `install-plan` agrees.
pub const MEDIUM_SECTORS: u64 = 163_849;
const MAGIC: [u8; 8] = *b"BOSMEDI\0";
const _: () = {
    assert!(MEDIUM_OFFSET.is_multiple_of(8));
    assert!(MEDIUM_OFFSET + MEDIUM_SIZE as u64 <= PAGE_SIZE);
};

/// The pages of the copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Medium {
    start: u64,
}

impl Medium {
    pub const PAGES: u64 = (MEDIUM_SECTORS * 512).div_ceil(PAGE_SIZE);

    /// `None` unless all pages lie where the kernel never takes memory from.
    pub fn new(start: u64) -> Option<Self> {
        let end = start.checked_add(Self::PAGES * PAGE_SIZE)?;
        (start.is_multiple_of(PAGE_SIZE) && start >= ALLOCATION_LIMIT && end <= LOADER_LIMIT)
            .then_some(Self { start })
    }

    /// The exact bytes the loader writes at `MEDIUM_OFFSET`.
    pub fn to_bytes(&self) -> [u8; MEDIUM_SIZE] {
        let mut b = [0; MEDIUM_SIZE];
        b[..8].copy_from_slice(&MAGIC);
        b[8..16].copy_from_slice(&self.start.to_le_bytes());
        b[16..].copy_from_slice(&MEDIUM_SECTORS.to_le_bytes());
        b
    }

    /// Only from exactly the bytes of a record, and only when the memory map says that
    /// the loader owns every page.
    pub fn decode(b: &[u8; MEDIUM_SIZE], map: &MemoryMap<'_>) -> Option<Self> {
        let medium = Self::new(u64::from_le_bytes(b[8..16].try_into().unwrap()))?;
        let pages = Range {
            start: medium.start,
            end: medium.start + Self::PAGES * PAGE_SIZE,
        };
        (medium.to_bytes() == *b && map.covers_retained(pages)).then_some(medium)
    }

    /// The page and the byte in it where this sector begins. `None` outside the copy.
    pub fn sector(&self, sector: u64) -> Option<(u64, usize)> {
        let at = (sector < MEDIUM_SECTORS).then(|| self.start + sector * 512)?;
        Some((at & !(PAGE_SIZE - 1), (at % PAGE_SIZE) as usize))
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    const START: u64 = 0x1_2345_6000;
    const END: u64 = START + Medium::PAGES * PAGE_SIZE;

    fn map(entries: &[(u32, u64, u64)]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for (kind, start, end) in entries {
            let mut b = [0; 48];
            b[..4].copy_from_slice(&kind.to_le_bytes());
            b[8..16].copy_from_slice(&start.to_le_bytes());
            b[24..32].copy_from_slice(&((end - start) / PAGE_SIZE).to_le_bytes());
            bytes.extend(b);
        }
        bytes
    }
    fn read(b: &[u8; MEDIUM_SIZE], entries: &[(u32, u64, u64)]) -> Option<Medium> {
        Medium::decode(b, &MemoryMap::new(&map(entries), 48, 1).unwrap())
    }

    #[test]
    fn a_copy_counts_only_in_memory_of_the_loader() {
        let medium = Medium::new(START).unwrap();
        let bytes = medium.to_bytes();
        assert_eq!(read(&bytes, &[(2, START, END)]), Some(medium));
        let middle = START + 5 * PAGE_SIZE;
        assert_eq!(
            read(&bytes, &[(2, middle, END + PAGE_SIZE), (2, START, middle)]),
            Some(medium)
        );
        // One page short on either side, a hole, and memory that is free or of the firmware.
        for entries in [
            [(2, START + PAGE_SIZE, END), (7, 0x1000, 0x2000)],
            [(2, START, END - PAGE_SIZE), (7, 0x1000, 0x2000)],
            [(2, START, middle), (2, middle + PAGE_SIZE, END)],
            [(2, START, middle), (7, middle, END)],
            [(4, START, END), (7, 0x1000, 0x2000)],
        ] {
            assert_eq!(read(&bytes, &entries), None, "{entries:x?}");
        }
    }

    #[test]
    fn every_other_byte_is_no_copy() {
        let bytes = Medium::new(START).unwrap().to_bytes();
        // So wide that only the record itself can refuse.
        let all = [(2, ALLOCATION_LIMIT, LOADER_LIMIT)];
        assert!(read(&bytes, &all).is_some());
        assert_eq!(read(&[0; MEDIUM_SIZE], &all), None);
        for at in (0..MEDIUM_SIZE).filter(|at| !(8..16).contains(at)) {
            for bit in 0..8 {
                let mut other = bytes;
                other[at] ^= 1 << bit;
                assert_eq!(read(&other, &all), None, "byte {at}");
            }
        }
        for start in [0, 1, START + 512, u64::MAX, u64::MAX & !(PAGE_SIZE - 1)] {
            assert_eq!(Medium::new(start), None, "{start:x}");
        }
    }

    #[test]
    fn the_copy_never_reaches_memory_that_the_kernel_hands_out() {
        assert!(Medium::new(ALLOCATION_LIMIT).is_some());
        assert_eq!(Medium::new(ALLOCATION_LIMIT - PAGE_SIZE), None);
        let last = LOADER_LIMIT - Medium::PAGES * PAGE_SIZE;
        assert!(Medium::new(last).is_some());
        assert_eq!(Medium::new(last + PAGE_SIZE), None);
    }

    #[test]
    fn a_sector_has_one_place() {
        let medium = Medium::new(START).unwrap();
        assert_eq!(medium.sector(0), Some((START, 0)));
        assert_eq!(medium.sector(9), Some((START + PAGE_SIZE, 512)));
        let (page, at) = medium.sector(MEDIUM_SECTORS - 1).unwrap();
        assert!(page + at as u64 + 512 <= END && page >= END - PAGE_SIZE);
        assert_eq!(medium.sector(MEDIUM_SECTORS), None);
        assert_eq!(medium.sector(u64::MAX), None);
    }
}
