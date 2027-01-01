//! BootInfo record of the copy of an installation medium in memory (issue 1824). The
//! loader reads the medium through the firmware, so the kernel needs no driver for it.
//!
//! The record itself reserves the memory: the kernel puts [`Medium::pages`] on its list of
//! reserved ranges before it hands out the first frame, and keeps them until the restart.
use crate::{
    install::{INSTALL_OFFSET, INSTALL_SIZE},
    MemoryMap, Range, LOADER_LIMIT, PAGE_SIZE,
};

/// Byte offset within the BootInfo page, after the record of the installation.
pub const MEDIUM_OFFSET: u64 = INSTALL_OFFSET + INSTALL_SIZE as u64;
/// Bytes of the record.
pub const MEDIUM_SIZE: usize = 24;
/// The copy without the two images, in sectors of 512 bytes; the loader checks that
/// `install-plan` agrees.
pub const MEDIUM_BASE: u64 = 131_120;
/// Most sectors of one image: the loader starts no longer one, and its length is checked
/// before it is used.
pub const MEDIUM_IMAGE: u32 = 65_536;
/// The first version had one fixed length and no lengths of images.
const MAGIC: [u8; 8] = *b"BOSMEDI2";
const _: () = {
    assert!(MEDIUM_OFFSET.is_multiple_of(8));
    assert!(MEDIUM_OFFSET + MEDIUM_SIZE as u64 <= PAGE_SIZE);
};

/// The pages of the copy, and the sectors of the image of the system and that of the
/// recovery in it. Both are zero when the medium has no two images that count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Medium {
    start: u64,
    images: [u32; 2],
}

impl Medium {
    /// The pages of a copy with images of so many sectors. `None` for an image that is too
    /// long or ends inside a page, and for one image without the other.
    pub fn page_count(images: [u32; 2]) -> Option<u64> {
        let valid = |sectors: u32| sectors <= MEDIUM_IMAGE && sectors.is_multiple_of(8);
        if !images.into_iter().all(valid) || (images[0] == 0) != (images[1] == 0) {
            return None;
        }
        // A firmware read may start seven sectors after a page boundary.
        let sectors = images
            .into_iter()
            .try_fold(MEDIUM_BASE + 7, |sum, image| sum.checked_add(image.into()))?;
        Some(sectors.checked_mul(512)?.div_ceil(PAGE_SIZE))
    }

    /// `None` unless `start` is the first of so many whole pages.
    pub fn new(start: u64, images: [u32; 2]) -> Option<Self> {
        let end = start.checked_add(Self::page_count(images)?.checked_mul(PAGE_SIZE)?)?;
        (start != 0 && start.is_multiple_of(PAGE_SIZE) && end <= LOADER_LIMIT)
            .then_some(Self { start, images })
    }

    pub fn images(&self) -> [u32; 2] {
        self.images
    }

    /// The copy in sectors of 512 bytes.
    pub fn sectors(&self) -> u64 {
        MEDIUM_BASE + u64::from(self.images[0]) + u64::from(self.images[1])
    }

    pub fn pages(&self) -> Range {
        Range {
            start: self.start,
            end: (self.start + (self.sectors() + 7) * 512).next_multiple_of(PAGE_SIZE),
        }
    }

    /// The exact bytes the loader writes at `MEDIUM_OFFSET`.
    pub fn to_bytes(&self) -> [u8; MEDIUM_SIZE] {
        let mut b = [0; MEDIUM_SIZE];
        b[..8].copy_from_slice(&MAGIC);
        b[8..16].copy_from_slice(&self.start.to_le_bytes());
        b[16..20].copy_from_slice(&self.images[0].to_le_bytes());
        b[20..].copy_from_slice(&self.images[1].to_le_bytes());
        b
    }

    /// Only from exactly the bytes of a record, only when the memory map says that the
    /// loader owns every page, and only beside everything else that is reserved.
    pub fn decode(b: &[u8; MEDIUM_SIZE], map: &MemoryMap<'_>, reserved: &[Range]) -> Option<Self> {
        let image = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
        let start = u64::from_le_bytes(b[8..16].try_into().unwrap());
        let medium = Self::new(start, [image(16), image(20)])?;
        let pages = medium.pages();
        (medium.to_bytes() == *b
            && map.covers_retained(pages)
            && !reserved
                .iter()
                .any(|r| r.start < pages.end && pages.start < r.end))
        .then_some(medium)
    }

    /// Page-aligned firmware buffer and packed destination for a nonempty
    /// read. The buffer may use the remaining padding of the final page.
    pub fn transfer(&self, first: u64, count: u64) -> Option<(u64, u64)> {
        if count == 0 || first.checked_add(count)? > self.sectors() {
            return None;
        }
        let destination = self.start + first * 512;
        let buffer = destination.next_multiple_of(PAGE_SIZE);
        (buffer + count * 512 <= self.pages().end).then_some((buffer, destination))
    }

    /// The page and the byte in it where this sector begins. `None` outside the copy.
    pub fn sector(&self, sector: u64) -> Option<(u64, usize)> {
        let at = (sector < self.sectors()).then(|| self.start + sector * 512)?;
        Some((at & !(PAGE_SIZE - 1), (at % PAGE_SIZE) as usize))
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    const START: u64 = 0x1_2345_6000;
    const IMAGES: [u32; 2] = [16, 4096];
    const SECTORS: u64 = 131_120 + 16 + 4096;
    // Seven sectors more, in whole pages.
    const END: u64 = START + (SECTORS / 8 + 1) * PAGE_SIZE;

    #[test]
    fn firmware_reads_fit_even_with_page_alignment() {
        let copy = Medium::new(START, IMAGES).unwrap();
        for first in 0..8 {
            let (buf, dst) = copy.transfer(first, SECTORS - first).unwrap();
            assert!(buf.is_multiple_of(PAGE_SIZE));
            assert_eq!(dst, START + first * 512);
            assert!(buf >= dst && buf + (SECTORS - first) * 512 <= END);
        }
        assert!(copy.pages().end - START - SECTORS * 512 >= PAGE_SIZE - 512);
        assert_eq!(
            copy.transfer(SECTORS - 1, 1),
            Some((START + SECTORS * 512, START + (SECTORS - 1) * 512))
        );
        assert_eq!(copy.transfer(0, 0), None);
        assert_eq!(copy.transfer(SECTORS, 1), None);
        assert_eq!(copy.transfer(1, u64::MAX), None);
    }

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
        Medium::decode(b, &MemoryMap::new(&map(entries), 48, 1).unwrap(), &[])
    }

    #[test]
    fn a_copy_counts_only_in_memory_of_the_loader() {
        let medium = Medium::new(START, IMAGES).unwrap();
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
        let bytes = Medium::new(START, IMAGES).unwrap().to_bytes();
        // So wide that only the record itself can refuse.
        let all = [(2, PAGE_SIZE, LOADER_LIMIT)];
        assert!(read(&bytes, &all).is_some());
        assert_eq!(read(&[0; MEDIUM_SIZE], &all), None);
        for at in 0..8 {
            for bit in 0..8 {
                let mut other = bytes;
                other[at] ^= 1 << bit;
                assert_eq!(read(&other, &all), None, "byte {at}");
            }
        }
        // A length is a whole number of pages of the image: its three lowest bits are zero.
        for at in [16, 20] {
            for bit in 0..3 {
                let mut other = bytes;
                other[at] ^= 1 << bit;
                assert_eq!(read(&other, &all), None, "byte {at}");
            }
        }
        for start in [0, 1, START + 512, u64::MAX, !(PAGE_SIZE - 1)] {
            assert_eq!(Medium::new(start, IMAGES), None, "{start:x}");
        }
        // The record of the first version, with its one length.
        let mut old = bytes;
        old[..8].copy_from_slice(b"BOSMEDI\0");
        old[16..].copy_from_slice(&196_640u64.to_le_bytes());
        assert_eq!(read(&old, &all), None);
    }

    #[test]
    fn the_length_of_an_image_has_a_limit() {
        let most = Medium::new(START, [MEDIUM_IMAGE; 2]).unwrap();
        assert_eq!((most.sectors(), MEDIUM_IMAGE), (262_192, 65_536));
        let none = Medium::new(START, [0; 2]).unwrap();
        assert_eq!(none.sectors(), 131_120);
        for images in [
            [MEDIUM_IMAGE + 8, 8],
            [8, MEDIUM_IMAGE + 8],
            [u32::MAX - 7; 2],
            [u32::MAX, 8],
            [9, 8],
            [0, 8],
            [8, 0],
        ] {
            assert_eq!(Medium::page_count(images), None, "{images:?}");
            assert_eq!(Medium::new(START, images), None, "{images:?}");
            let mut bytes = most.to_bytes();
            bytes[16..20].copy_from_slice(&images[0].to_le_bytes());
            bytes[20..].copy_from_slice(&images[1].to_le_bytes());
            assert_eq!(read(&bytes, &[(2, PAGE_SIZE, LOADER_LIMIT)]), None);
        }
    }

    #[test]
    fn a_copy_lies_beside_everything_that_is_reserved() {
        let medium = Medium::new(START, IMAGES).unwrap();
        let entries = map(&[(2, PAGE_SIZE, LOADER_LIMIT)]);
        let map = MemoryMap::new(&entries, 48, 1).unwrap();
        let read = |start, end| {
            let other = Range { start: 1, end: 2 };
            Medium::decode(&medium.to_bytes(), &map, &[other, Range { start, end }])
        };
        assert_eq!(read(START - PAGE_SIZE, START), Some(medium));
        assert_eq!(read(END, END + PAGE_SIZE), Some(medium));
        for (start, end) in [
            (START - PAGE_SIZE, START + 1),
            (END - 1, END + PAGE_SIZE),
            (START + PAGE_SIZE, START + 2 * PAGE_SIZE),
            (0, LOADER_LIMIT),
        ] {
            assert_eq!(read(start, end), None, "{start:x}..{end:x}");
        }
        let last = LOADER_LIMIT - (END - START);
        assert_eq!(Medium::page_count(IMAGES), Some((END - START) / PAGE_SIZE));
        assert!(Medium::new(last, IMAGES).is_some());
        assert_eq!(Medium::new(last + PAGE_SIZE, IMAGES), None);
    }

    #[test]
    fn a_sector_has_one_place() {
        let medium = Medium::new(START, IMAGES).unwrap();
        assert_eq!(medium.sector(0), Some((START, 0)));
        assert_eq!(medium.sector(9), Some((START + PAGE_SIZE, 512)));
        let (page, at) = medium.sector(SECTORS - 1).unwrap();
        assert_eq!(page + at as u64 + 512, START + SECTORS * 512);
        assert!(page + PAGE_SIZE <= medium.pages().end);
        assert_eq!(medium.sector(SECTORS), None);
        assert_eq!(medium.sector(u64::MAX), None);
    }
}
