//! The one block of memory in which the sign-in service derives a key from a password (#2401).
//! Only its place is decided here, for the kernel and for the installer: a computer that has no
//! place for it must not be installed. The map can differ at a later start, so the kernel looks
//! again each time.
use crate::{ordinary, Range};

/// What one derivation fills. A smaller one makes each guess at a password cheaper.
pub const LENGTH: u64 = 64 << 20;
/// One entry of a page directory, so the block needs no page tables of its own.
pub const ALIGN: u64 = 2 << 20;
/// Above every page that the frame pool of the kernel can own.
pub const FLOOR: u64 = 256 << 20;
/// The physical addresses that a page table entry can hold.
const CEILING: u64 = 1 << 52;

/// The lowest place for the block, or none on a computer with too little memory.
/// `map` is the complete checked memory map: each range with its type and attributes. `kept` is
/// what the kernel keeps and what the firmware reserved for devices.
///
/// shortcut: a block over two adjoining ranges of the map is not found; join them first when
/// a computer with enough memory has no single range that is large enough.
pub fn place(
    map: impl IntoIterator<Item = (Range, u32, u64)>,
    kept: impl Iterator<Item = Range> + Clone,
) -> Option<Range> {
    map.into_iter()
        .filter(|(_, memory_type, attributes)| ordinary(*memory_type, *attributes))
        .filter_map(|(range, ..)| within(range, kept.clone()))
        .min_by_key(|block| block.start)
}

fn within(range: Range, kept: impl Iterator<Item = Range> + Clone) -> Option<Range> {
    let mut start = range.start.max(FLOOR);
    loop {
        start = start.checked_next_multiple_of(ALIGN)?;
        let end = start.checked_add(LENGTH)?;
        if end > range.end.min(CEILING) {
            return None;
        }
        let block = Range { start, end };
        match kept.clone().find(|kept| kept.overlaps(block)) {
            // It ends after `start`, so every round moves on.
            Some(kept) => start = kept.end,
            None => return Some(block),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const MIB: u64 = 1 << 20;
    const WB: u64 = 0x0f;

    fn at(start: u64, end: u64) -> Range {
        Range {
            start: start * MIB,
            end: end * MIB,
        }
    }
    fn found(map: &[(Range, u32, u64)], retained: &[Range]) -> Option<u64> {
        let block = place(map.iter().copied(), retained.iter().copied())?;
        assert_eq!(block.end - block.start, LENGTH);
        assert!(block.start >= FLOOR && block.start.is_multiple_of(ALIGN));
        assert!(retained.iter().all(|kept| !kept.overlaps(block)));
        assert!(map
            .iter()
            .any(|(range, ..)| range.start <= block.start && block.end <= range.end));
        Some(block.start / MIB)
    }

    #[test]
    fn the_lowest_block_lies_above_the_pool_and_is_aligned() {
        assert_eq!(found(&[(at(1, 512), 7, WB)], &[]), Some(256));
        assert_eq!(found(&[(at(257, 512), 7, WB)], &[]), Some(258));
        // The order of the map does not matter.
        let map = [(at(4096, 8192), 7, WB), (at(300, 400), 7, WB)];
        assert_eq!(found(&map, &[]), Some(300));
        assert_eq!(found(&map[..1], &[]), Some(4096));
    }
    #[test]
    fn too_little_memory_gives_no_block() {
        assert_eq!(found(&[], &[]), None);
        assert_eq!(found(&[(at(0, 256), 7, WB)], &[]), None);
        assert_eq!(found(&[(at(0, 319), 7, WB)], &[]), None);
        assert_eq!(found(&[(at(0, 320), 7, WB)], &[]), Some(256));
        // Aligned to 258 MiB, one MiB is missing.
        assert_eq!(found(&[(at(257, 321), 7, WB)], &[]), None);
        // Together large enough, but one of them never is.
        assert_eq!(
            found(&[(at(256, 300), 7, WB), (at(300, 319), 7, WB)], &[]),
            None
        );
    }
    #[test]
    fn only_ordinary_write_back_memory_counts() {
        for (memory_type, attributes) in [
            (4, WB),
            (0, WB),
            (14, WB),
            (7, 0),
            (7, 7),
            (7, WB | 1 << 63),
            (7, WB | 1 << 14),
        ] {
            assert_eq!(found(&[(at(256, 512), memory_type, attributes)], &[]), None);
        }
        assert_eq!(found(&[(at(256, 512), 7, 8)], &[]), Some(256));
    }
    #[test]
    fn a_retained_range_is_never_touched() {
        let map = [(at(256, 512), 7, WB)];
        let page = |start: u64| Range {
            start: start * MIB,
            end: start * MIB + crate::PAGE,
        };
        assert_eq!(found(&map, &[page(256)]), Some(258));
        assert_eq!(found(&map, &[at(319, 330)]), Some(330));
        assert_eq!(found(&map, &[at(320, 330)]), Some(256));
        // In any order, and also when the next place is taken again.
        assert_eq!(found(&map, &[at(330, 340), page(300), page(0)]), Some(340));
        assert_eq!(
            found(&map, &[page(300), page(350), page(400), page(460)]),
            None
        );
        assert_eq!(found(&map, &[at(0, 512)]), None);
    }
    #[test]
    fn the_end_of_the_address_space_is_no_place() {
        let top = !(crate::PAGE - 1);
        for start in [CEILING - LENGTH + ALIGN, CEILING, top - LENGTH, top - ALIGN] {
            assert_eq!(
                place([(Range { start, end: top }, 7, WB)], [].into_iter()),
                None
            );
        }
        let last = Range {
            start: CEILING - LENGTH,
            end: top,
        };
        assert_eq!(
            place([(last, 7, WB)], [].into_iter()).map(|block| block.end),
            Some(CEILING)
        );
    }
}
