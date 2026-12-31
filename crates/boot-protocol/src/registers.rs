//! Where the registers of a device cannot be. Firmware or the device itself names the address
//! in a BAR, and the driver writes there.
use crate::{MemoryMap, PAGE_SIZE};

/// Interrupt controllers, timers and firmware of the platform.
pub(crate) const PLATFORM: (u64, u64) = (0xfec0_0000, 0x1_0000_0000);

/// Whether these `bytes` from `base` touch neither a range of the memory map, whatever its
/// type, nor the platform. No bytes, or an end that does not fit, is a refusal. Other PCI
/// devices are not in the map: that check is for the caller.
pub fn free(map: &MemoryMap<'_>, base: u64, bytes: u64) -> bool {
    let Some(last) = bytes.checked_sub(1).and_then(|more| base.checked_add(more)) else {
        return false;
    };
    let apart = |start: u64, end: u64| end <= base || last < start;
    apart(PLATFORM.0, PLATFORM.1)
        && (0..map.len())
            .filter_map(|index| map.descriptor(index))
            .all(|found| {
                // `MemoryMap::new` refuses a range that does not fit.
                let start = found.physical_start;
                apart(start, start + found.number_of_pages * PAGE_SIZE)
            })
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    #[test]
    fn registers_lie_outside_memory_and_the_platform() {
        let mut bytes = Vec::new();
        // Ordinary memory, reserved, ACPI, device memory and memory above 4 GiB.
        for (kind, start, pages) in [
            (7u64, 0u64, 0x8_0000u64),
            (0, 0x8010_0000, 0x10),
            (9, 0x8020_0000, 1),
            (11, 0x8030_0000, 1),
            (7, 0x1_0000_0000, 0x8_0000),
        ] {
            for value in [kind, start, 0, pages, 0] {
                bytes.extend(value.to_le_bytes());
            }
        }
        let map = MemoryMap::new(&bytes, 40, 1).unwrap();
        for (base, bytes, good) in [
            (0x8000_0000, 0x10_0000, true),
            (0x8011_0000, 0x4000, true),
            (0xfebf_c000, 0x4000, true),
            (0x1_8000_0000, 0x4000, true),
            (0x38_0000_0000, 0x4000, true),
            (0u64.wrapping_sub(0x4000), 0x4000, true),
            // One byte or more in a range, or a range inside.
            (0x7fff_c000, 0x4000, false),
            (0x8000_0000, 0x10_0001, false),
            (0x8010_c000, 0x4000, false),
            (0x801f_c000, 0x8000, false),
            (0x8030_0000, 0x4000, false),
            (0x1_4000_0000, 0x4000, false),
            // The interrupt controllers and the last page below 4 GiB.
            (0xfebf_e000, 0x4000, false),
            (0xfee0_0000, 0x1000, false),
            (0xffff_f000, 0x1000, false),
            (0x8000_0000, 0, false),
            (0u64.wrapping_sub(0x1000), 0x4000, false),
        ] {
            assert_eq!(free(&map, base, bytes), good, "{base:x} {bytes:x}");
        }
    }
}
