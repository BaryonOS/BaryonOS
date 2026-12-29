//! The NVMe disk of the boot record: finds it by its path, opens the bridges to it and lets
//! `nvme_driver` start it. It takes requests only while it is the recorded disk.
//!
//! Trust model: every value from the controller, the bridges and the disk is untrusted.
//! There is no IOMMU here, so a controller with bus mastering reaches all memory; the checks
//! bound what this driver asks for, not what a malicious controller does. That right exists
//! only between a confirmed stop and the next stop. A bridge or controller that keeps it after
//! a close is reported on the serial port; nothing more can be done about it.
//!
//! All seven pages belong to the kernel until the computer restarts, also after the disk
//! was closed: a controller that did not confirm its stop may still write to them.
//!
//! The GUID, the model and the serial number of the disk are never logged.
//!
//! Discovery without a boot record requires a single controller. For an installed disk the
//! loader checks for copies and only the recorded path is eligible (issue 1755).
use super::paging::{Paging, NVME_BYTES, NVME_MMIO};
use super::FRAME_COUNT;
use boot_protocol::boot_disk::{Drive, Kind};
use boot_protocol::MemoryMap;
use kernel_core::{Frames, Owner, PAGE};
use nvme_driver::{Disk, Guarded, Host, Mapped, Page, DMA_PAGES};
use pci_core::bridge::PciPath;
use pci_core::route::{Registers, Route, RouteError};
use pci_core::Mechanism1;

/// Mass storage, non-volatile memory, NVM Express.
const CLASS: [u8; 3] = [1, 8, 2];
/// Longest start, whatever the controller asks for.
pub const START_LIMIT_MS: u64 = 30_000;
/// Interrupt controllers, timers and firmware of the platform: no place for a BAR.
const PLATFORM: (u64, u64) = (0xfec0_0000, 0x1_0000_0000);

/// Six required pages and a read tail, mapped at their physical address.
pub struct Pages {
    required: [u64; DMA_PAGES],
    read_tail: u64,
}

/// Takes the pages for good. `zero` clears a new page through the mapping of this moment.
pub fn reserve(frames: &mut Frames<FRAME_COUNT>, paging: &mut Paging, zero: fn(u64)) -> Pages {
    let [data, read_tail] = frames.allocate_kernel_pair(zero).expect("disk read pages");
    for page in [data, read_tail] {
        paging.map(frames, page, page, true, false);
    }
    let required = Page::ALL.map(|kind| {
        if kind == Page::Data {
            data
        } else {
            let page = frames.allocate(Owner::Kernel, zero).expect("disk pages");
            paging.map(frames, page, page, true, false);
            page
        }
    });
    Pages {
        required,
        read_tail,
    }
}

/// Why the recorded disk cannot be started. Nothing was sent to the controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The record names another kind of disk.
    Kind,
    /// No NVMe controller at the recorded place.
    Absent,
    /// There is no unique candidate for an unselected target.
    Multiple { skipped: u32 },
    /// The bridges or the registers cannot be opened.
    Route,
    /// The registers touch RAM, firmware or the platform.
    Overlap,
    /// Refused for any of these reasons, and the bridges or the controller did not close.
    StillOpen,
}

/// The kernel's side of one disk.
pub struct Port {
    route: Route,
    register_bytes: u64,
    pages: [u64; DMA_PAGES],
    read_tail: u64,
    drive: Option<Drive>,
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
    drive: Option<Drive>,
}

/// Read-only discovery without a recorded target. A skipped bridge could hide a second disk.
/// The returned path still needs the route and disk checks before use.
pub fn only_path(last_bus: u8) -> Result<PciPath, Refused> {
    let mut candidate = None;
    let mut multiple = false;
    let skipped = pci_core::bridge::find(&mut config(), last_bus, CLASS, |path, _| {
        multiple |= candidate.replace(path).is_some();
    })
    .map_err(|_| Refused::Route)?;
    // An unvisited bus can hide another controller, never remove one already seen.
    if multiple {
        return Err(Refused::Multiple { skipped });
    }
    if skipped != 0 {
        return Err(Refused::Route);
    }
    candidate.ok_or(Refused::Absent)
}

/// Finds the disk that the loader recorded. `last_bus` and `drive` come from one record.
pub fn find(last_bus: u8, drive: Drive) -> Result<Found, Refused> {
    let Kind::Nvme { .. } = drive.kind else {
        return Err(Refused::Kind);
    };
    let path = PciPath::new(drive.path.steps()).ok_or(Refused::Absent)?;
    let route = Route::new(&mut config(), last_bus, &path, CLASS).map_err(|_| Refused::Absent)?;
    Ok(Found {
        route,
        drive: Some(drive),
    })
}

// Only the two virtual controller routes at the existing target slot.
// These IDs select the emulated devices, not a physical DMA boundary.
#[cfg(feature = "native-window-session-net")]
const QEMU_NVME: u32 = 0x0010_1b36;
#[cfg(feature = "native-window-session-net")]
pub fn vm_slot(last_bus: u8) -> bool {
    use pci_core::{PciAddress, PciConfigAccess};
    const QEMU_ROOT_PORT: u32 = 0x000c_1b36;
    let slot = PciAddress {
        segment: 0,
        bus: 0,
        device: 5,
        function: 0,
    };
    let mut pci = config();
    match pci.read_u32(slot, 0) {
        Ok(QEMU_NVME) => true,
        // A root port by itself is not a disk. Keep the ordinary no-target refusal.
        Ok(QEMU_ROOT_PORT) => {
            let path = PciPath::new(&[5 << 3, 0]).unwrap();
            pci_core::bridge::resolve(&mut pci, last_bus, &path, CLASS)
                .is_ok_and(|endpoint| pci.read_u32(endpoint, 0) == Ok(QEMU_NVME))
        }
        _ => false,
    }
}

#[cfg(feature = "native-window-session-net")]
pub fn fixture_path(steps: &[u8]) -> bool {
    steps == [5 << 3] || steps == [5 << 3, 0]
}

/// Only the unique, synthetic target can be examined before it has a GPT.
/// A reset closes this unrecorded target for the rest of the start.
#[cfg(feature = "native-window-session-net")]
pub fn target(last_bus: u8) -> Result<Found, Refused> {
    let path = only_path(last_bus)?;
    if !fixture_path(path.steps()) {
        return Err(Refused::Absent);
    }
    let route = Route::new(&mut config(), last_bus, &path, CLASS).map_err(|_| Refused::Route)?;
    Ok(Found { route, drive: None })
}
impl Found {
    #[cfg(feature = "native-window-session-net")]
    pub fn vm_endpoint(&self) -> bool {
        use pci_core::PciConfigAccess;
        config().read_u32(self.route.function(), 0) == Ok(QEMU_NVME)
    }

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
        let opened = match self.route.open(&mut pci, |place| apart(memory, place)) {
            Ok(registers) => map_registers(frames, paging, registers),
            Err(RouteError::Place) => Err(Refused::Overlap),
            Err(_) => Err(Refused::Route),
        };
        match opened {
            Ok(register_bytes) => {
                let port = Port {
                    route: self.route,
                    register_bytes,
                    pages: pages.required,
                    read_tail: pages.read_tail,
                    drive: self.drive,
                };
                Ok(Guarded::new(port, now_ms, START_LIMIT_MS))
            }
            Err(refused) if close(&self.route, &mut pci) => Err(refused),
            Err(_) => Err(Refused::StillOpen),
        }
    }
}

/// Takes the way to the controller away again. The DMA pages stay reserved in both cases.
fn close(route: &Route, pci: &mut Mechanism1) -> bool {
    let closed = route.close(pci).is_ok();
    if !closed {
        crate::serial::write(b"NVME:ROUTE_STILL_OPEN\n");
    }
    closed
}

/// Protect RAM, firmware and platform ranges. Route::open separately checks
/// the windows claimed by other PCI devices before enabling memory access.
fn apart(memory: &MemoryMap, registers: &Registers) -> bool {
    let described = (0..memory.len()).filter_map(|index| {
        let d = memory.descriptor(index)?;
        let bytes = d.number_of_pages.saturating_mul(PAGE);
        Some((d.physical_start, d.physical_start.saturating_add(bytes)))
    });
    registers.apart_from(described.chain([PLATFORM]))
}

/// Maps the registers and gives the mapped length.
fn map_registers(
    frames: &mut Frames<FRAME_COUNT>,
    paging: &mut Paging,
    registers: Registers,
) -> Result<u64, Refused> {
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
        // one disk, so nothing else has them. `reserve` took all seven pages for this disk alone, mapped
        // at their physical address, which is the address that the controller uses without
        // an IOMMU. Both stay until the restart. `Guarded` asks for a new value only when
        // it no longer uses the one before, and gives it to `Device::start`. Data and
        // ReadTail are adjacent; the separate Kept frame is never their tail.
        unsafe {
            Mapped::new(NVME_MMIO as *mut u8, self.register_bytes, pages)
                .expect("checked disk pages")
                .with_read_page((self.read_tail as *mut u8, self.read_tail))
        }
        .expect("checked disk read pages")
    }
    fn bus_mastering(&mut self, on: bool) -> bool {
        self.route.set_bus_mastering(&mut config(), on).is_ok()
    }
    fn close(&mut self) -> bool {
        close(&self.route, &mut config())
    }
    fn expected(&mut self, disk: &Disk, namespace: u32, header: &[u8]) -> bool {
        match self.drive {
            Some(drive) => {
                drive.kind == (Kind::Nvme { namespace })
                    && drive
                        .identity
                        .matches_disk(disk.sector_bytes, disk.capacity, header)
            }
            #[cfg(feature = "native-window-session-net")]
            None => {
                namespace == 1
                    && disk.sector_bytes == 512
                    && matches!(disk.capacity, 131_072 | 524_288 | 67_108_864)
                    && !disk.write_protected
            }
            #[cfg(not(feature = "native-window-session-net"))]
            None => false,
        }
    }
}
