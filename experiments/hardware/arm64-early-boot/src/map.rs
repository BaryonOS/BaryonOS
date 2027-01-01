//! An identity map of only the memory this program uses. What is not named stays unmapped: the
//! processor cannot touch it, not even ahead of time, and a stray access faults.

/// Bytes per page; one table fills one page.
pub const PAGE: u64 = 4096;
/// Enough for the image and one picture, each crossing a 1 GiB edge in the worst case.
pub const TABLES: usize = 9;
/// What the attribute indices below mean. 1: normal, uncached. 2: normal, cached.
pub const ATTRIBUTES: u64 = 0xFF_44_00;

const BLOCK: u64 = 2 << 20;
const ADDRESS: u64 = 0x0000_FFFF_FFFF_F000;
const TABLE: u64 = 0b11;

pub type Table = [u64; 512];

/// What a range is for. Nothing is both writable and executable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Read-only and executable.
    Code,
    /// Read and write, cached.
    Data,
    /// Read and write, uncached: other hardware sees it at once. Its first and last page can hold
    /// bytes of somebody else; they are mapped too, but never accessed.
    Picture,
}

/// Translation tables under construction; the first one is the root.
pub struct Map<'a> {
    tables: &'a mut [Table; TABLES],
    base: u64,
    used: usize,
    el2: bool,
}

impl<'a> Map<'a> {
    /// `tables` are zeroed and lie at the physical, page-aligned address `base`.
    pub fn new(tables: &'a mut [Table; TABLES], base: u64, el2: bool) -> Self {
        Map {
            tables,
            base,
            used: 1,
            el2,
        }
    }

    /// The table below an entry, made when there is none.
    fn below(&mut self, table: usize, slot: usize) -> Option<usize> {
        match self.tables[table][slot] {
            0 if self.used < TABLES => {
                self.tables[table][slot] = (self.base + self.used as u64 * PAGE) | TABLE;
                self.used += 1;
                Some(self.used - 1)
            }
            entry if entry & 0b11 == TABLE => {
                Some((((entry & ADDRESS) - self.base) / PAGE) as usize)
            }
            _ => None, // no table left, or a block lies here
        }
    }

    /// Map `start..end`, widened to whole pages. `None`: empty, too high, no table left, or a part
    /// was mapped before. The map is then incomplete and must not be used.
    pub fn add(&mut self, start: u64, end: u64, kind: Kind) -> Option<()> {
        if start >= end {
            return None;
        }
        let end = end.checked_add(PAGE - 1)? & !(PAGE - 1);
        let mut at = start & !(PAGE - 1);
        if end > 1 << 39 {
            return None;
        }
        let never = if self.el2 { 1 << 54 } else { 3 << 53 }; // not executable
        let accessed = 1 << 10 | u64::from(self.el2) << 6; // bit 6 must be one at EL2
        let flags = accessed
            | match kind {
                Kind::Code => 2 << 2 | 3 << 8 | 1 << 7,
                Kind::Data => 2 << 2 | 3 << 8 | never,
                Kind::Picture => 1 << 2 | 3 << 8 | never,
            };
        while at < end {
            let middle = self.below(0, (at >> 30) as usize)?;
            let slot = (at >> 21 & 511) as usize;
            let (table, slot, leaf, step) = if at.is_multiple_of(BLOCK) && end - at >= BLOCK {
                (middle, slot, 0b01, BLOCK)
            } else {
                let last = self.below(middle, slot)?;
                (last, (at >> 12 & 511) as usize, 0b11, PAGE)
            };
            let entry = &mut self.tables[table][slot];
            if *entry != 0 {
                return None;
            }
            *entry = at | flags | leaf;
            at += step;
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: u64 = 0x4010_0000;

    /// Walk the tables as the processor does.
    fn walk(tables: &[Table; TABLES], at: u64) -> Option<(u64, u64)> {
        let mut table = 0;
        for shift in [30, 21, 12] {
            let entry = tables[table][(at >> shift & 511) as usize];
            match (entry & 0b11, shift) {
                (0b11, 12) | (0b01, 21) => {
                    let inside = (1 << shift) - 1;
                    return Some((entry & ADDRESS & !inside | at & inside, entry & !ADDRESS));
                }
                (0b11, _) => table = ((entry & ADDRESS) - BASE) as usize / 4096,
                _ => return None,
            }
        }
        None
    }

    #[test]
    fn maps_exactly_what_is_named_to_itself() {
        for el2 in [false, true] {
            let mut tables = [[0; 512]; TABLES];
            let mut map = Map::new(&mut tables, BASE, el2);
            let code = (0x4008_0000, 0x4009_0000, Kind::Code);
            let data = (0x4009_0000, 0x400A_8000, Kind::Data);
            // Crosses a 1 GiB edge, with pages at both ends and blocks between them.
            let picture = (0x7FDF_F000, 0x8060_1234, Kind::Picture);
            for (start, end, kind) in [code, data, picture] {
                assert_eq!(map.add(start, end, kind), Some(()));
            }
            let mut mapped = 0;
            for at in (0..0xC000_0000).step_by(4096) {
                let kind = [code, data, picture]
                    .into_iter()
                    .find(|&(start, end, _)| start <= at && at < end)
                    .map(|found| found.2);
                let seen = walk(&tables, at + 8);
                assert_eq!(seen.map(|s| s.0), kind.map(|_| at + 8), "{at:#x}");
                if let (Some((_, flags)), Some(kind)) = (seen, kind) {
                    mapped += 1;
                    let (read_only, never) = (flags >> 7 & 1 == 1, flags >> 54 & 1 == 1);
                    assert_eq!((read_only, never), (kind == Kind::Code, kind != Kind::Code));
                    assert_eq!(flags >> 2 & 7, if kind == Kind::Picture { 1 } else { 2 });
                    assert_eq!(flags >> 10 & 1, 1, "accessed");
                    assert_eq!(flags >> 6 & 1 == 1, el2);
                    assert_eq!(flags >> 53 & 1 == 1, !el2 && kind != Kind::Code);
                }
            }
            assert_eq!(mapped, 0x10 + 0x18 + 0x803);
        }
    }

    #[test]
    fn refuses_what_it_cannot_map() {
        let add = |ranges: &[(u64, u64)]| {
            let mut tables = [[0; 512]; TABLES];
            let mut map = Map::new(&mut tables, BASE, false);
            ranges
                .iter()
                .try_for_each(|&(start, end)| map.add(start, end, Kind::Data))
        };
        assert_eq!(add(&[(0x1000, 0x1000)]), None, "empty");
        assert_eq!(add(&[(0x2000, 0x1000)]), None, "reversed");
        assert_eq!(add(&[(0x2001, 0x2001)]), None, "empty inside a page");
        assert_eq!(add(&[(0x2002, 0x2001)]), None, "reversed inside a page");
        assert_eq!(add(&[(0x1000, u64::MAX)]), None, "overflow");
        assert_eq!(add(&[((1 << 39) - 4096, 1 << 39)]), Some(()), "last page");
        assert_eq!(add(&[(1 << 39, (1 << 39) + 1)]), None, "too high");
        assert_eq!(add(&[(0x1000, 0x2001), (0x2000, 0x3000)]), None, "twice");
        assert_eq!(add(&[(0, BLOCK), (0x1000, 0x2000)]), None, "under a block");
        assert_eq!(add(&[(0x1000, 0x2000), (0, BLOCK)]), None, "over a table");
        assert_eq!(add(&[(0, 16 << 30)]), None, "too few tables");
    }

    /// With fewer pages in the linker script, clearing the tables would destroy the live stack.
    #[test]
    fn the_linker_script_reserves_every_table() {
        let reserved = format!(". += {TABLES} * {PAGE};");
        assert!(include_str!("../link.ld").contains(&reserved));
    }

    /// The root, then for the image and for the picture two middle and two last ones.
    #[test]
    fn worst_case_fits() {
        let mut tables = [[0; 512]; TABLES];
        let mut map = Map::new(&mut tables, BASE, true);
        assert_eq!(map.add(0x7FFF_F000, 0x8000_1000, Kind::Code), Some(()));
        assert_eq!(map.add(0x8000_1000, 0x8001_0000, Kind::Data), Some(()));
        assert_eq!(map.add(0xFFDF_F000, 0x1_0020_1000, Kind::Picture), Some(()));
        assert_eq!(map.used, TABLES);
    }
}
