//! Optional extension of the BootInfo page: the picture that the firmware shows
//! (HW-INV, issue 2286).
//!
//! Only the `hw-inventory` loader writes it, and it never changes the display mode:
//! an inventory changes nothing. So the picture has any size that the firmware
//! chose, also one that the desktop of [`crate::graphics`] refuses. Every other
//! loader leaves these bytes zero, which never validates.
use crate::{MemoryMap, PAGE_SIZE};

/// Byte offset within the BootInfo page, after the firmware facts.
pub const PICTURE_OFFSET: u64 = crate::firmware::FACTS_OFFSET + crate::firmware::FACTS_SIZE as u64;
pub const PICTURE_SIZE: usize = 32;
pub const PICTURE_MAGIC: [u8; 8] = *b"NOSPIC\0\0";
/// The kernel maps at most this much. Rows below it stay as they are.
pub const MAX_PICTURE: u64 = 64 * 1024 * 1024;
const MAX_STRIDE: u32 = 16384;
/// The kernel uses the memory below 1 GiB for itself.
const LOWEST: u64 = 1 << 30;
/// An address from here on has no page of its own with four levels of page tables, and the
/// first text is drawn at the address itself.
const HIGHEST: u64 = 1 << 47;

const _: () = assert!(PICTURE_OFFSET + PICTURE_SIZE as u64 <= crate::floor::FLOOR_OFFSET);

/// Four bytes for each pixel. The order of the colours is not here, because the text is
/// white on black.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picture {
    pub base: u64,
    pub width: u32,
    /// Rows that may be drawn.
    pub height: u32,
    /// Pixels from one row to the next.
    pub stride: u32,
}

impl Picture {
    /// What the firmware reported. `None` when it cannot be drawn on.
    pub fn new(base: u64, byte_len: u64, [width, height, stride]: [u32; 3]) -> Option<Self> {
        if stride == 0 {
            return None;
        }
        let rows = byte_len.min(MAX_PICTURE) / (u64::from(stride) * 4);
        let picture = Self {
            base,
            width,
            height: height.min(u32::try_from(rows).unwrap_or(u32::MAX)),
            stride,
        };
        picture.valid().then_some(picture)
    }

    fn valid(&self) -> bool {
        self.width != 0
            && self.height != 0
            && (self.width..=MAX_STRIDE).contains(&self.stride)
            && u64::from(self.stride) * u64::from(self.height) * 4 <= MAX_PICTURE
            && self.base >= LOWEST
            && self.base.is_multiple_of(PAGE_SIZE)
            && self.base <= HIGHEST - MAX_PICTURE
    }

    /// Whole pages that hold the rows.
    pub fn mapped_len(&self) -> u64 {
        (u64::from(self.stride) * u64::from(self.height) * 4).next_multiple_of(PAGE_SIZE)
    }

    /// Bytes from the base to a pixel. `None` outside the picture.
    pub fn offset(&self, x: u32, y: u32) -> Option<u64> {
        (x < self.width && y < self.height)
            .then(|| (u64::from(y) * u64::from(self.stride) + u64::from(x)) * 4)
    }

    /// Whether the firmware lists none of these pages as memory that something else
    /// may use. The window of a display is in no entry, in one for devices (type 11)
    /// or in a reserved one (type 0), depending on the firmware.
    pub fn is_clear_of(&self, map: &MemoryMap<'_>) -> bool {
        let end = self.base + self.mapped_len();
        (0..map.len()).all(|index| {
            map.descriptor(index).is_some_and(|entry| {
                let stop = entry
                    .number_of_pages
                    .checked_mul(PAGE_SIZE)
                    .and_then(|length| entry.physical_start.checked_add(length));
                stop.is_some_and(|stop| {
                    matches!(entry.memory_type, 0 | 11)
                        || stop <= self.base
                        || end <= entry.physical_start
                })
            })
        })
    }

    pub fn encode(&self) -> [u8; PICTURE_SIZE] {
        let mut bytes = [0; PICTURE_SIZE];
        bytes[..8].copy_from_slice(&PICTURE_MAGIC);
        bytes[8..16].copy_from_slice(&self.base.to_le_bytes());
        let numbers = [self.width, self.height, self.stride];
        for (index, value) in numbers.into_iter().enumerate() {
            bytes[16 + index * 4..][..4].copy_from_slice(&value.to_le_bytes());
        }
        bytes
    }

    /// Reserved bytes must be zero.
    pub fn decode(bytes: &[u8; PICTURE_SIZE]) -> Option<Self> {
        let number = |at: usize| u32::from_le_bytes([0, 1, 2, 3].map(|byte| bytes[at + byte]));
        let picture = Self {
            base: u64::from(number(8)) | u64::from(number(12)) << 32,
            width: number(16),
            height: number(20),
            stride: number(24),
        };
        (bytes[..8] == PICTURE_MAGIC && bytes[28..] == [0; 4] && picture.valid()).then_some(picture)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: u64 = 0x8000_0000;

    fn picture(size: [u32; 3]) -> Option<Picture> {
        Picture::new(BASE, 1 << 30, size)
    }

    #[test]
    fn accepts_the_sizes_of_ordinary_displays_and_round_trips() {
        for size in [
            [640, 480, 640],
            [1366, 768, 1376],
            [1280, 800, 1280],
            [1920, 1200, 1920],
            [2560, 1440, 2560],
            [3440, 1440, 3456],
            [3840, 2160, 3840],
        ] {
            let picture = picture(size).unwrap();
            assert_eq!([picture.width, picture.height, picture.stride], size);
            assert_eq!(Picture::decode(&picture.encode()), Some(picture));
        }
    }

    #[test]
    fn a_picture_that_is_too_long_loses_rows_not_memory() {
        let large = picture([7680, 4320, 7680]).unwrap();
        assert_eq!(large.height, 2184);
        assert!(large.mapped_len() <= MAX_PICTURE);
        let short = Picture::new(BASE, 800 * 4 * 100 + 1, [800, 600, 800]).unwrap();
        assert_eq!(short.height, 100);
        assert_eq!(short.mapped_len(), 79 * PAGE_SIZE);
    }

    #[test]
    fn a_pixel_counts_whole_rows_and_stays_inside() {
        let picture = picture([1366, 768, 1376]).unwrap();
        assert_eq!(picture.offset(0, 0), Some(0));
        assert_eq!(picture.offset(5, 2), Some((2 * 1376 + 5) * 4));
        let last = picture.offset(1365, 767).unwrap();
        assert!(last + 4 <= picture.mapped_len());
        assert_eq!(picture.offset(1366, 0), None);
        assert_eq!(picture.offset(0, 768), None);
        assert_eq!(picture.offset(u32::MAX, u32::MAX), None);
    }

    #[test]
    fn refuses_what_cannot_be_drawn_on() {
        for (base, length, size) in [
            (0, 1 << 30, [800, 600, 800]),
            (LOWEST - PAGE_SIZE, 1 << 30, [800, 600, 800]),
            (BASE + 1, 1 << 30, [800, 600, 800]),
            (1 << 47, 1 << 30, [800, 600, 800]),
            (u64::MAX - 4095, 1 << 30, [800, 600, 800]),
            (BASE, 0, [800, 600, 800]),
            (BASE, 3199, [800, 600, 800]),
            (BASE, 1 << 30, [0, 600, 800]),
            (BASE, 1 << 30, [800, 0, 800]),
            (BASE, 1 << 30, [800, 600, 799]),
            (BASE, 1 << 30, [800, 600, 0]),
            (BASE, 1 << 30, [800, 600, u32::MAX]),
        ] {
            assert_eq!(Picture::new(base, length, size), None);
        }
        assert_eq!(Picture::decode(&[0; PICTURE_SIZE]), None);
        let good = picture([800, 600, 800]).unwrap().encode();
        for (index, value) in [(0, 0), (11, 0), (22, 0xff), (28, 1), (31, 1)] {
            let mut bad = good;
            bad[index] = value;
            assert_eq!(Picture::decode(&bad), None, "byte {index}");
        }
    }

    #[test]
    fn never_overlaps_memory_that_something_else_may_use() {
        let picture = picture([800, 600, 800]).unwrap();
        let clear = |kind: u32, start: u64, pages: u64| {
            let mut bytes = [0; 40];
            bytes[..4].copy_from_slice(&kind.to_le_bytes());
            bytes[8..16].copy_from_slice(&start.to_le_bytes());
            bytes[24..32].copy_from_slice(&pages.to_le_bytes());
            picture.is_clear_of(&MemoryMap::new(&bytes, 40, 1).unwrap())
        };
        for kind in 0..16 {
            assert_eq!(clear(kind, BASE, 4), matches!(kind, 0 | 11), "type {kind}");
        }
        let end = BASE + picture.mapped_len();
        for (start, expected) in [
            (BASE - PAGE_SIZE, true),
            (end - PAGE_SIZE, false),
            (end, true),
        ] {
            assert_eq!(clear(7, start, 1), expected);
        }
    }
}
