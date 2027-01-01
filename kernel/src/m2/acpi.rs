use boot_protocol::{
    acpi::{self, AcpiHandoff, Availability, PhysicalRead, HANDOFF_OFFSET, HANDOFF_SIZE},
    BootInfo, MemoryMap,
};
use core::{
    ptr,
    sync::atomic::{AtomicBool, Ordering},
};

use super::{paging, serial};

struct FirmwareReader<'a, 'b> {
    paging: &'a mut paging::Paging,
    map: MemoryMap<'b>,
}

impl PhysicalRead for FirmwareReader<'_, '_> {
    fn read(&mut self, address: u64, output: &mut [u8]) -> Result<(), acpi::Error> {
        if !acpi::readable(&self.map, address, output.len()) {
            return Err(acpi::Error::Address);
        }
        // SAFETY: the whole page-rounded span was checked above against the
        // UEFI ACPI reclaim/NVS descriptors and the 52-bit limit.
        unsafe { self.paging.read_firmware(address, output) }.map_err(|_| acpi::Error::Read)
    }
}

// The 8-KiB table scratch and the inventory live in static bootstrap memory:
// on the 16-KiB BSP stack they overflowed into the guard page (M3 profiles).
static mut SCRATCH: acpi::Scratch = acpi::Scratch::new();
static mut DISCOVERY: acpi::Discovery = acpi::Discovery::empty(Availability::MissingHandoff);
static DISCOVERED: AtomicBool = AtomicBool::new(false);

/// Reports the bounded status pair and returns the inventory (incl. MADT).
/// Called once, by the BSP with IF=0, before any other CPU runs.
pub(super) fn discover(
    info: &BootInfo,
    map_bytes: &[u8],
    paging: &mut paging::Paging,
) -> &'static acpi::Discovery {
    assert!(
        !DISCOVERED.swap(true, Ordering::Relaxed),
        "ACPI discovery runs once"
    );
    // SAFETY: The once-guard above makes these the only references ever formed
    // to SCRATCH/DISCOVERY mutably; this runs on the single BSP with IF=0 before
    // any AP starts. After return DISCOVERY is only read through `&'static`.
    let (scratch, result) = unsafe {
        (
            &mut *ptr::addr_of_mut!(SCRATCH),
            &mut *ptr::addr_of_mut!(DISCOVERY),
        )
    };
    discover_tables(info, map_bytes, paging, scratch, result);
    report(result.availability);
    result
}

fn discover_tables(
    info: &BootInfo,
    map_bytes: &[u8],
    paging: &mut paging::Paging,
    scratch: &mut acpi::Scratch,
    result: &mut acpi::Discovery,
) {
    let Some(extension_address) = info.bootinfo_start.checked_add(HANDOFF_OFFSET) else {
        return reject(scratch, result);
    };
    let Some(bootinfo_end) = info.bootinfo_start.checked_add(info.bootinfo_len) else {
        return reject(scratch, result);
    };
    if extension_address
        .checked_add(HANDOFF_SIZE as u64)
        .is_none_or(|end| end > bootinfo_end)
    {
        return reject(scratch, result);
    }
    // SAFETY: BootInfo validation established an aligned, retained, one-page
    // handoff allocation; this extension lies within it and is copied before
    // parsing. The wire struct contains only fixed-width integers and byte arrays.
    let handoff = unsafe { ptr::read_unaligned(extension_address as *const AcpiHandoff) };
    let Ok(map) = MemoryMap::new(map_bytes, info.descriptor_size, info.descriptor_version) else {
        return reject(scratch, result);
    };
    let mut reader = FirmwareReader { paging, map };
    acpi::discover_into(&handoff, &mut reader, scratch, result);
    result.place_units(&reader.map);
    // QEMU reserves no memory for a USB controller. The trial asks for that with one of these.
    #[cfg(feature = "native-nvme-probe")]
    if super::nvme_probe::RESERVED
        .iter()
        .any(|&(device, _)| super::nvme::marked(device))
    {
        result.dmar_structures.reserve_for([9, 0]);
    }
    // Nor does it ask for memory behind its AMD unit.
    #[cfg(feature = "native-nvme-probe")]
    if let Some(table) = &mut result.ivrs {
        for (device, first, last) in super::nvme_probe::ASKED {
            if super::nvme::marked(device) {
                table.ask_memory_for(first, last);
            }
        }
    }
    #[cfg(any(
        feature = "native-acpi-s5",
        feature = "native-system-power",
        feature = "native-acpi-s3",
        feature = "acpi-s5-core"
    ))]
    {
        // A second read-only view of the same copied map: the reader keeps its own.
        let Ok(nvs_map) = MemoryMap::new(map_bytes, info.descriptor_size, info.descriptor_version)
        else {
            return;
        };
        super::power::snapshot(&mut reader, result.fadt, |start, end| {
            acpi::covers(&nvs_map, start, end, &[10])
        });
    }
    #[cfg(feature = "native-hw-inventory")]
    super::hw_inventory::keep_table(&mut reader, result.dmar_table, result.ivrs_table);
    // After `power::snapshot`, which copies the FADT.
    #[cfg(feature = "automatic-reset")]
    if let Ok(map) = MemoryMap::new(map_bytes, info.descriptor_size, info.descriptor_version) {
        // Only what the map lists as reserved (0) or as device memory (11).
        super::session::find_watchdog(&mut reader, result.wdat, |page| {
            acpi::covers(&map, page, page + boot_protocol::PAGE_SIZE, &[0, 11])
                && !result.claims(page)
        });
    }
}

/// A rejected handoff validates to an error: RejectedHandoff, no reads.
fn reject(scratch: &mut acpi::Scratch, result: &mut acpi::Discovery) {
    acpi::discover_into(&AcpiHandoff::rejected(), &mut NoRead, scratch, result);
}

/// Reader for the rejected-handoff path, which never reads firmware memory.
struct NoRead;
impl PhysicalRead for NoRead {
    fn read(&mut self, _: u64, _: &mut [u8]) -> Result<(), acpi::Error> {
        Err(acpi::Error::Read)
    }
}

fn report(availability: Availability) {
    match availability {
        Availability::MissingHandoff => serial::write(b"ACPI:UNAVAILABLE:NO_HANDOFF\n"),
        Availability::RejectedHandoff => serial::write(b"ACPI:UNAVAILABLE:BAD_HANDOFF\n"),
        Availability::InvalidTables => serial::write(b"ACPI:UNAVAILABLE:INVALID_TABLES\n"),
        Availability::MissingMcfg => serial::write(b"ACPI:UNAVAILABLE:NO_MCFG\n"),
        Availability::MissingDmar => serial::write(b"ACPI:UNAVAILABLE:NO_DMAR\n"),
        Availability::DmarWithoutUnits => serial::write(b"ACPI:UNAVAILABLE:NO_DMAR_UNITS\n"),
        Availability::DiscoveryComplete => serial::write(b"ACPI:DISCOVERY:MCFG_DMAR\n"),
    }
    serial::write(b"DEVICE-EXECUTION:BLOCKED:ADAPTER_ABSENT\n");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_are_read_only_from_memory_for_tables() {
        let mut bytes = [0u8; 120];
        for (index, kind, start, pages) in [
            (0, 9u32, 0x1000u64, 2u64),
            (1, 7, 0x4000, 2),
            (2, 10, 0x3000, 1),
        ] {
            let place = &mut bytes[index * 40..];
            place[..4].copy_from_slice(&kind.to_le_bytes());
            place[8..16].copy_from_slice(&start.to_le_bytes());
            place[24..32].copy_from_slice(&pages.to_le_bytes());
        }
        let map = MemoryMap::new(&bytes, 40, 1).unwrap();
        assert!(acpi::readable(&map, 0x1000, 0x3000));
        assert!(acpi::readable(&map, 0x3fff, 1));
        for (address, length) in [
            (0x3fff, 2),
            (0x4000, 1),
            (0xfff, 2),
            (0, 1),
            (u64::MAX, 2),
            (1 << 52, 1),
        ] {
            assert!(!acpi::readable(&map, address, length));
        }
        assert!(
            acpi::covers(&map, 0x4000, 0x6000, &[7]) && !acpi::covers(&map, 0x3000, 0x6000, &[7])
        );
    }
}
