//! The NVMe disk of the boot record: finds it by its path, opens the bridges to it and lets
//! `nvme_driver` start it. It takes requests only while it is the recorded disk.
//!
//! Trust model: every value from the controller, the bridges and the disk is untrusted.
//! There is no IOMMU here, so a controller with bus mastering reaches all memory; the checks
//! bound what this driver asks for, not what a malicious controller does. That right exists
//! only between a confirmed stop and the next stop. A bridge or controller that keeps it after
//! a close is reported on the serial port; nothing more can be done about it.
//!
//! The six DMA pages belong to the kernel until the computer restarts, also after the disk
//! was closed: a controller that did not confirm its stop may still write to them.
//!
//! The GUID, the model and the serial number of the disk are never logged.
//!
//! Open before the volume may use this: two visible disks with the same GUID and size must be
//! refused (issue 1755). This file looks only at the recorded path and cannot see a second one;
//! the loader has to refuse them.
use super::paging::{Paging, NVME_BYTES, NVME_MMIO};
use super::FRAME_COUNT;
use boot_protocol::boot_disk::{Drive, Identity, Kind};
use boot_protocol::{gpt, MemoryMap};
use kernel_core::{Frames, Owner, PAGE};
use nvme_driver::{Disk, Guarded, Host, Mapped, DMA_PAGES};
use pci_core::bridge::PciPath;
use pci_core::route::{Registers, Route};
use pci_core::Mechanism1;

/// Mass storage, non-volatile memory, NVM Express.
const CLASS: [u8; 3] = [1, 8, 2];
/// Longest start, whatever the controller asks for.
pub const START_LIMIT_MS: u64 = 30_000;
/// Interrupt controllers, timers and firmware of the platform: no place for a BAR.
const PLATFORM: (u64, u64) = (0xfec0_0000, 0x1_0000_0000);

/// Six pinned pages, mapped at their physical address.
pub struct Pages([u64; DMA_PAGES]);

/// Takes the pages for good. `zero` clears a new page through the mapping of this moment.
pub fn reserve(frames: &mut Frames<FRAME_COUNT>, paging: &mut Paging, zero: fn(u64)) -> Pages {
    Pages(core::array::from_fn(|_| {
        let page = frames.allocate(Owner::Kernel, zero).expect("disk pages");
        paging.map(frames, page, page, true, false);
        page
    }))
}

/// Why the recorded disk cannot be started. Nothing was sent to the controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The record names another kind of disk.
    Kind,
    /// No NVMe controller at the recorded place.
    Absent,
    /// The bridges or the registers cannot be opened.
    Route,
    /// The registers touch RAM, firmware or the platform.
    Overlap,
}

/// The kernel's side of one disk.
pub struct Port {
    route: Route,
    register_bytes: u64,
    pages: [u64; DMA_PAGES],
    drive: Drive,
}

pub type NvmeDisk = Guarded<Port>;

fn config() -> Mechanism1 {
    // SAFETY: CPL0 on the one CPU that uses PCI configuration space, with IF=0. The value is
    // dropped before the calling function returns, so no other user runs in between.
    unsafe { Mechanism1::new() }
}

/// The controller at the place of the recorded disk. Nothing was written to it.
pub struct Found {
    route: Route,
    drive: Drive,
}

/// Finds the disk that the loader recorded. `last_bus` and `drive` come from one record.
pub fn find(last_bus: u8, drive: Drive) -> Result<Found, Refused> {
    let Kind::Nvme { .. } = drive.kind else {
        return Err(Refused::Kind);
    };
    let path = PciPath::new(drive.path.steps()).ok_or(Refused::Absent)?;
    let route = Route::new(&mut config(), last_bus, &path, CLASS).map_err(|_| Refused::Absent)?;
    Ok(Found { route, drive })
}

impl Found {
    /// Opens the way to the controller. `reserve` gives the pages for one disk only, and the
    /// window for the registers takes one disk too.
    pub fn open(
        self,
        frames: &mut Frames<FRAME_COUNT>,
        paging: &mut Paging,
        pages: Pages,
        memory: &MemoryMap,
        now_ms: u64,
    ) -> Result<NvmeDisk, Refused> {
        let mut pci = config();
        let opened = match self.route.open(&mut pci) {
            Ok(registers) => map_registers(frames, paging, memory, registers),
            Err(_) => Err(Refused::Route),
        };
        match opened {
            Ok(register_bytes) => {
                let port = Port {
                    route: self.route,
                    register_bytes,
                    pages: pages.0,
                    drive: self.drive,
                };
                Ok(Guarded::new(port, now_ms, START_LIMIT_MS))
            }
            Err(refused) => {
                close(&self.route, &mut pci);
                Err(refused)
            }
        }
    }
}

/// Takes the way to the controller away again. The DMA pages stay reserved in both cases.
fn close(route: &Route, pci: &mut Mechanism1) {
    if route.close(pci).is_err() {
        crate::serial::write(b"NVME:ROUTE_STILL_OPEN\n");
    }
}

/// Maps the registers and gives the mapped length.
fn map_registers(
    frames: &mut Frames<FRAME_COUNT>,
    paging: &mut Paging,
    memory: &MemoryMap,
    registers: Registers,
) -> Result<u64, Refused> {
    let described = (0..memory.len()).filter_map(|index| {
        let d = memory.descriptor(index)?;
        let bytes = d.number_of_pages.saturating_mul(PAGE);
        Some((d.physical_start, d.physical_start.saturating_add(bytes)))
    });
    if !registers.apart_from(described.chain([PLATFORM])) {
        return Err(Refused::Overlap);
    }
    let bytes = registers.size.min(NVME_BYTES);
    for offset in (0..bytes).step_by(PAGE as usize) {
        paging
            .map_native_device(frames, NVME_MMIO + offset, registers.base + offset)
            .map_err(|_| Refused::Route)?;
    }
    Ok(bytes)
}

impl Host for Port {
    type Access = Mapped;
    fn access(&mut self) -> Mapped {
        let pages = self.pages.map(|page| (page as *mut u8, page));
        // SAFETY: `map_registers` mapped this many bytes of BAR 0 of this controller at
        // NVME_MMIO, supervisor, uncached and never executable, and the window takes
        // one disk, so nothing else has them. `reserve` took the six pages for this disk alone, mapped
        // at their physical address, which is the address that the controller uses without
        // an IOMMU. Both stay until the restart. `Guarded` asks for a new value only when
        // it no longer uses the one before, and gives it to `Device::start`.
        unsafe { Mapped::new(NVME_MMIO as *mut u8, self.register_bytes, pages) }
            .expect("checked disk pages")
    }
    fn bus_mastering(&mut self, on: bool) -> bool {
        self.route.set_bus_mastering(&mut config(), on).is_ok()
    }
    fn close(&mut self) {
        close(&self.route, &mut config());
    }
    fn expected(&mut self, disk: &Disk, namespace: u32, header: &[u8]) -> bool {
        let sectors = disk.capacity / (u64::from(disk.sector_bytes) / 512);
        let Ok(Some(guid)) = gpt::disk_guid(header, sectors) else {
            return false;
        };
        let found = Identity {
            sector_bytes: disk.sector_bytes,
            sectors,
            guid,
        };
        self.drive.kind == (Kind::Nvme { namespace }) && self.drive.identity == found
    }
}
