//! BootInfo record of what only the firmware can tell or give for devices behind bridges
//! (issue 1823): the last bus of root bus 0, and memory for the device table of an AMD IOMMU.

use crate::{
    pci_bar::{ABAR_OFFSET, ABAR_SIZE},
    MemoryMap, Range, ALLOCATION_LIMIT, PAGE_SIZE,
};

/// Byte offset within the BootInfo page, after the record of the AHCI registers.
pub const PCI_ROOT_OFFSET: u64 = ABAR_OFFSET + ABAR_SIZE as u64;
/// Bytes of the record.
pub const PCI_ROOT_SIZE: usize = 24;
/// Pages of a device table with an entry of 32 bytes for every ID.
pub const AMD_TABLE_PAGES: u64 = 65536 * 32 / PAGE_SIZE;
const MAGIC: [u8; 8] = *b"BOSPCIR\0";
const _: () = {
    assert!(PCI_ROOT_OFFSET.is_multiple_of(8));
    assert!(PCI_ROOT_OFFSET + PCI_ROOT_SIZE as u64 <= PAGE_SIZE);
};

/// The default follows no bridge and has no table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PciRoot {
    /// 0: not known, so no bridge is followed.
    pub last_bus: u8,
    /// First address of [`AMD_TABLE_PAGES`] pages that nothing else uses. 0: none.
    amd_table: u64,
}

impl PciRoot {
    pub const NONE: Self = Self {
        last_bus: 0,
        amd_table: 0,
    };

    /// `None` when so many pages cannot start at `amd_table`.
    pub fn new(last_bus: u8, amd_table: u64) -> Option<Self> {
        (amd_table.is_multiple_of(PAGE_SIZE)
            && amd_table <= ALLOCATION_LIMIT - AMD_TABLE_PAGES * PAGE_SIZE)
            .then_some(Self {
                last_bus,
                amd_table,
            })
    }

    pub fn amd_table(&self) -> Option<Range> {
        (self.amd_table != 0).then_some(Range {
            start: self.amd_table,
            end: self.amd_table + AMD_TABLE_PAGES * PAGE_SIZE,
        })
    }

    /// The exact bytes the loader writes at `PCI_ROOT_OFFSET`.
    pub fn to_bytes(&self) -> [u8; PCI_ROOT_SIZE] {
        let mut b = [0; PCI_ROOT_SIZE];
        b[..8].copy_from_slice(&MAGIC);
        b[8..16].copy_from_slice(&self.amd_table.to_le_bytes());
        b[16] = self.last_bus;
        b
    }

    /// Only from exactly the bytes of a record. The table counts only when the memory map says
    /// that the loader owns every page, and only beside everything else that is reserved.
    pub fn decode(
        b: &[u8; PCI_ROOT_SIZE],
        map: &MemoryMap<'_>,
        reserved: &[Range],
    ) -> Option<Self> {
        let root = Self::new(b[16], u64::from_le_bytes(b[8..16].try_into().unwrap()))?;
        let free = root.amd_table().is_none_or(|table| {
            map.covers_retained(table)
                && !reserved
                    .iter()
                    .any(|r| r.start < table.end && table.start < r.end)
        });
        (root.to_bytes() == *b && free).then_some(root)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: u64 = 0x0800_1000;
    const END: u64 = START + 0x20_0000;

    fn decode(b: &[u8; PCI_ROOT_SIZE], kind: u32, start: u64, reserved: &[Range]) -> bool {
        let mut map = [0; 48];
        map[..4].copy_from_slice(&kind.to_le_bytes());
        map[8..16].copy_from_slice(&start.to_le_bytes());
        map[24..32].copy_from_slice(&AMD_TABLE_PAGES.to_le_bytes());
        let root = PciRoot::decode(b, &MemoryMap::new(&map, 48, 1).unwrap(), reserved);
        root.is_some_and(|root| root.to_bytes() == *b)
    }

    #[test]
    fn a_table_counts_only_in_memory_of_the_loader() {
        let bytes = PciRoot::new(255, START).unwrap().to_bytes();
        assert!(decode(&bytes, 2, START, &[]));
        // Free memory, memory of the firmware, and a page short on either side.
        assert!(!decode(&bytes, 7, START, &[]) && !decode(&bytes, 4, START, &[]));
        assert!(!decode(&bytes, 2, START - PAGE_SIZE, &[]));
        assert!(!decode(&bytes, 2, START + PAGE_SIZE, &[]));
        for (start, end, free) in [
            (START - PAGE_SIZE, START, true),
            (END, END + PAGE_SIZE, true),
            (START - PAGE_SIZE, START + 1, false),
            (END - 1, END + PAGE_SIZE, false),
        ] {
            assert_eq!(decode(&bytes, 2, START, &[Range { start, end }]), free);
        }
    }

    #[test]
    fn a_record_without_a_table_needs_no_memory() {
        let root = PciRoot::new(7, 0).unwrap();
        assert_eq!((root.last_bus, root.amd_table()), (7, None));
        assert!(decode(&root.to_bytes(), 7, START, &[]));
        assert_eq!(PciRoot::new(0, 0), Some(PciRoot::NONE));
    }

    #[test]
    fn only_the_exact_bytes_are_a_record() {
        assert!(!decode(&[0; PCI_ROOT_SIZE], 2, START, &[]));
        let good = PciRoot::new(3, 0).unwrap().to_bytes();
        for at in (0..PCI_ROOT_SIZE).filter(|at| *at != 16) {
            let mut wrong = good;
            wrong[at] ^= 1;
            assert!(!decode(&wrong, 2, START, &[]), "{at}");
        }
        for start in [START + 1, ALLOCATION_LIMIT - 0x1f_f000, u64::MAX - 0xfff] {
            assert_eq!(PciRoot::new(3, start), None);
        }
        assert!(PciRoot::new(3, ALLOCATION_LIMIT - 0x20_0000).is_some());
    }
}
