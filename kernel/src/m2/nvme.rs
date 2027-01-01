//! The NVMe disk of the boot record: finds it by its path, opens the bridges to it and lets
//! `nvme_driver` start it. It takes requests only while it is the recorded disk.
//!
//! Trust model: every value from the controller, the bridges and the disk is untrusted.
//! With an IOMMU the controller reaches six pages: two that it only reads, two that it only
//! writes and two for sectors. As the target of an installation it reaches 33 more: a list that
//! it only reads and 32 pages that it only writes. It has them only between a confirmed stop and
//! the next stop, and never again after it tried to reach anything else. An IOMMU that cannot do
//! this is a refusal. Only a virtual machine without one still starts: there a controller with
//! bus mastering reaches all memory. A bridge or controller that keeps its access after a close
//! is reported on the serial port.
//!
//! All these pages belong to this disk until the computer restarts, also after it was
//! closed: a controller that did not confirm its stop may still write to them.
//!
//! The GUID, the model and the serial number of the disk are never logged.
//!
//! Discovery without a boot record requires a single controller. For an installed disk the
//! loader checks for copies and only the recorded path is eligible (issue 1755).
use super::paging::{self, Paging, NVME_BYTES, NVME_MEMORY, NVME_MMIO, NVME_RANGE};
use super::{iommu, ports, FRAME_COUNT};
use crate::serial;
use boot_protocol::acpi::Discovery;
use boot_protocol::boot_disk::{Drive, Kind};
use boot_protocol::{registers, MemoryMap};
#[cfg(feature = "native-nvme-probe")]
use core::sync::atomic::AtomicU64;
use core::{
    mem::MaybeUninit,
    ptr,
    sync::atomic::{AtomicBool, Ordering},
};
use kernel_core::{device_execution as device, Frames, Owner, PAGE};
use nvme_driver::{Disk, Guarded, Host, Mapped, Page, DMA_PAGES, RANGE_PAGES};
use pci_core::bridge::PciPath;
use pci_core::route::{Registers, Route, RouteError};
use pci_core::{Mechanism1, PciConfigAccess};

use pci_core::storage::NVME as CLASS;
#[cfg(feature = "native-window-session-net")]
use pci_core::storage::{only_nvme, NoTarget};

/// Longest start, whatever the controller asks for.
pub const START_LIMIT_MS: u64 = 30_000;

/// The pages in the order of [`NVME_MEMORY`]: two for each grant, which lie next to each
/// other, and then the one that the controller may not reach.
const GRANTS: [device::DmaDirection; 3] = [
    device::DmaDirection::DeviceReads,
    device::DmaDirection::DeviceWrites,
    device::DmaDirection::DeviceReadsWrites,
];
const PAGES: usize = DMA_PAGES + 1;
const fn position(page: Page) -> usize {
    match page {
        Page::AdminSubmission => 0,
        Page::Submission => 1,
        Page::AdminCompletion => 2,
        Page::Completion => 3,
        Page::Data => 4,
        Page::ReadTail => 5,
        Page::Kept => 6,
    }
}
const _: () = assert!(
    NVME_MEMORY.end - NVME_MEMORY.start == PAGES as u64 * PAGE
        && NVME_RANGE.end - NVME_RANGE.start == (1 + RANGE_PAGES as u64) * PAGE
);

static mut LEASE: MaybeUninit<device::DeviceLease> = MaybeUninit::uninit();
/// The one window and the one lease are for one disk.
static OPENED: AtomicBool = AtomicBool::new(false);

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
    /// The IOMMU cannot keep the controller to its own memory.
    Isolation,
    /// Refused for any of these reasons, and the bridges or the controller did not close.
    StillOpen,
}

/// The kernel's side of one disk.
pub struct Port {
    route: Route,
    register_bytes: u64,
    /// Each page of [`NVME_MEMORY`] as the controller sees it.
    pages: [u64; PAGES],
    /// The list and the first data page of [`NVME_RANGE`], as the controller sees them.
    range: Option<[u64; 2]>,
    /// None on a machine without an IOMMU.
    domain: Option<iommu::Domain<'static>>,
    drive: Option<Drive>,
}

pub type NvmeDisk = Guarded<Port>;

pub(super) fn config() -> Mechanism1 {
    // SAFETY: CPL0 on the one CPU that uses PCI configuration space, with IF=0. The value is
    // dropped before the calling function returns, so no other user runs in between.
    unsafe { Mechanism1::new() }
}

/// The controller at the place of the recorded disk. Nothing was written to it.
pub struct Found {
    route: Route,
    drive: Option<Drive>,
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

/// The only controller that an installation may use. A virtual machine that gives its target as
/// a virtio disk has that at the slot of the kernel, and then no other disk counts.
/// `medium`: the disk that this installation runs from. The error is the code for [`stop`], which
/// the caller calls once the screen can show it.
#[cfg(feature = "native-window-session-net")]
pub fn target_place(
    last_bus: u8,
    medium: Option<&[u8]>,
) -> Result<Option<iommu::Place>, &'static [u8]> {
    const VIRTIO_DISK: u32 = 0x1042_1af4;
    let slot = pci_core::PciAddress {
        segment: 0,
        bus: 0,
        device: boot_protocol::disk::KERNEL_SLOT >> 3,
        function: 0,
    };
    let pci = &mut config();
    match pci.read_u32(slot, 0) {
        Ok(VIRTIO_DISK) | Err(_) => return Ok(None),
        Ok(_) => {}
    }
    match only_nvme(pci, last_bus) {
        Ok(path) if medium == Some(path.steps()) => Ok(None),
        Ok(path) => Ok(place(path.steps())),
        Err(NoTarget::Absent) => Ok(None),
        Err(_) => Err(b"NVME_ROUTE"),
    }
}

/// Ends the start because the disk cannot be used, with the code and the reason on the screen.
/// The codes are fixed: people write them down, and ADR-NVME-ANY-PLACE-20261231 lists them.
#[cfg(feature = "native-window-session-net")]
pub fn stop(code: &'static [u8]) -> ! {
    let why: &[u8] = match code {
        b"NVME_RECORD" => b"The start gave no usable description of the disk.",
        b"NVME_ROUTE" => b"There is not exactly one NVMe disk that can be reached.",
        b"NVME_MOVED" => b"The disk is not where it was at the start.",
        b"NVME_ISOLATION" => b"This computer cannot keep the disk apart from other devices.",
        b"NVME_OPEN" => b"The disk cannot be opened safely.",
        b"NVME_START_TIME" => b"The disk did not answer in time.",
        b"NVME_START_OTHER" => b"This is not the disk that the start found.",
        b"NVME_START_KIND" => b"This kind of disk is not supported yet.",
        b"OTHER_PLACE" | b"OTHER_DISK" | b"OTHER_PORT" | b"OTHER_USB" | b"OLDER_USB"
        | b"OTHER_TPM" | b"OTHER_SIZE" => b"This trial belongs to another computer.",
        b"NVME_NUMBER" | b"NVME_RESERVED" | b"NVME_UNIT" => {
            b"This computer cannot keep the disk apart from other devices."
        }
        b"PICTURE" => b"Protecting the disk would stop the picture.",
        b"USB_NOT_KEPT_OFF" => b"USB could not be switched off safely.",
        _ => b"The disk could not be started.",
    };
    // The loader of a trial already wrote to the TPM and the firmware before this kernel refused.
    #[cfg(feature = "trial-computer")]
    let back: [&[u8]; 2] = if super::from_medium() {
        [
            b"To remove what this trial left in the computer, start from this drive again.",
            b"Press F8, and then F9 to end the trial.",
        ]
    } else {
        [b"", b""]
    };
    #[cfg(not(feature = "trial-computer"))]
    let back: [&[u8]; 2] = [b"", b""];
    crate::stop_screen::show(&[
        b"Baryon OS did not start.",
        why,
        b"Switch the computer off and on again.",
        b"If this comes back, write down this code:",
        code,
        b"",
        back[0],
        back[1],
    ]);
    serial::fail(code)
}

/// HOLD: a disk is opened in a virtual machine only. Without the sign of one, nothing is mapped,
/// switched on or sent. The sign can be forged, so this is a hold and no protection. It may go
/// only in a change of its own that the project owner approves: the conditions are in ADR-NVME-ANY-PLACE-20261231.
/// The trial installation on one computer has `computer::admit` instead.
#[cfg(feature = "native-window-session-net")]
pub fn held() -> bool {
    let held = !cfg!(feature = "trial-computer") && !super::arch::hypervisor_bit();
    if held {
        serial::write(b"NVME:HELD:NOT_A_VIRTUAL_MACHINE\n");
    }
    held
}

/// Where a disk with this path is. The first step is on bus 0.
#[cfg(any(
    feature = "native-window-session-net",
    feature = "native-nvme-look",
    feature = "usb-input"
))]
pub fn place(steps: &[u8]) -> Option<iommu::Place> {
    Some(iommu::Place {
        root: [steps.first()? >> 3, steps[0] & 7],
        bridged: steps.len() > 1,
        path: PciPath::new(steps)?,
    })
}

/// Takes a USB controller with reserved memory from the firmware, when it can share the IOMMU of
/// the disk. Then stops the DMA of the disk and lets the ports above it check the numbers in requests, before
/// USB or the disk gets its first entry. Without a clear answer they count as not checking. The
/// other ports of bus 0 are closed: see `pci_core::others`.
#[cfg(not(feature = "native-nvme-look"))]
pub fn check_ports(
    discovery: &Discovery,
    disk: &iommu::Place,
    memory: &MemoryMap,
    frames: &mut Frames<FRAME_COUNT>,
    paging: &mut Paging,
) {
    if iommu::absent(discovery) {
        return;
    }
    #[cfg(feature = "native-xhci-probe")]
    super::xhci::release(discovery, disk, memory, frames, paging);
    let mut pci = config();
    let Ok(route) = Route::new(&mut pci, super::pci_root().last_bus, &disk.path, CLASS) else {
        return ports::refuse();
    };
    if route.set_bus_mastering(&mut pci, false).is_ok()
        && disk.bridged
        && route.keeps_requester(&mut pci) == Ok(true)
    {
        ports::check(&route, &mut pci, discovery, memory, frames, paging);
    }
    ports::close_others(&route, &mut pci);
}

/// The target of an installation, before it has a partition table. A reset closes it for the rest
/// of the start.
#[cfg(any(feature = "native-window-session-net", feature = "native-nvme-look"))]
pub fn target(last_bus: u8, path: &PciPath) -> Result<Found, Refused> {
    let route = Route::new(&mut config(), last_bus, path, CLASS).map_err(|_| Refused::Route)?;
    Ok(Found { route, drive: None })
}
impl Found {
    /// How the controller names itself in its requests.
    #[cfg(feature = "native-nvme-probe")]
    pub fn requester(&self) -> u16 {
        let place = self.route.function();
        u16::from(place.bus) << 8 | u16::from(place.device) << 3 | u16::from(place.function)
    }

    /// Opens the way to the controller, for one disk only. The scratch mapping is on. Bus
    /// mastering stays off until the first start.
    pub fn open(
        self,
        discovery: &Discovery,
        frames: &mut Frames<FRAME_COUNT>,
        paging: &mut Paging,
        memory: &MemoryMap,
        now_ms: u64,
    ) -> Result<NvmeDisk, Refused> {
        let mut pci = config();
        // `open` itself checks the windows of the other PCI devices.
        let free = |place: &Registers| {
            registers::free(memory, place.base, place.size)
                && !discovery.names(place.base, place.size)
        };
        let opened = match self.route.open(&mut pci, free) {
            Ok(_) if OPENED.swap(true, Ordering::AcqRel) => Err(Refused::Route),
            Ok(registers) => map_registers(frames, paging, registers).and_then(|bytes| {
                // Only an installation asks for a whole disk whether it is empty.
                let long =
                    cfg!(feature = "native-window-session-installer") && self.drive.is_none();
                memory_for(&self.route, &mut pci, discovery, frames, paging, long)
                    .map(|memory| (bytes, memory))
            }),
            Err(RouteError::Place) => Err(Refused::Overlap),
            Err(_) => Err(Refused::Route),
        };
        match opened {
            Ok((register_bytes, (pages, range, domain))) => {
                let port = Port {
                    route: self.route,
                    register_bytes,
                    pages,
                    range,
                    domain,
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
        serial::write(b"NVME:ROUTE_STILL_OPEN\n");
    }
    closed
}

/// The pages, the long range and the IOMMU of one disk.
type Memory = (
    [u64; PAGES],
    Option<[u64; 2]>,
    Option<iommu::Domain<'static>>,
);

/// Takes the pages for good, maps them and lets the IOMMU keep the controller to them. Gives
/// their addresses as the controller sees them.
fn memory_for(
    route: &Route,
    pci: &mut Mechanism1,
    discovery: &Discovery,
    frames: &mut Frames<FRAME_COUNT>,
    paging: &mut Paging,
    long: bool,
) -> Result<Memory, Refused> {
    let address = route.function();
    let id = pci.read_u32(address, 0).map_err(|_| Refused::Route)?;
    let mut lease = lease(address, id).map_err(|_| Refused::Route)?;
    let mut grant = |pages: usize, direction| {
        lease.allocate_dma(
            frames,
            pages * PAGE as usize,
            direction,
            paging::zero_dynamic,
        )
    };
    let mut grants = || {
        let own = [
            grant(2, GRANTS[0])?,
            grant(2, GRANTS[1])?,
            grant(2, GRANTS[2])?,
        ];
        let long = if long {
            Some([
                grant(1, device::DmaDirection::DeviceReads)?,
                grant(RANGE_PAGES, device::DmaDirection::DeviceWrites)?,
            ])
        } else {
            None
        };
        Ok((own, long))
    };
    // The grants are never given back, so the pages stay with the lease.
    let (grants, long) = grants().map_err(|_: device::Error| Refused::Route)?;
    let kept = frames
        .allocate(Owner::Kernel, paging::zero_dynamic)
        .map_err(|_| Refused::Route)?;
    // SAFETY: OPENED admits this once, on one processor with IF=0; the slot is never written
    // or moved again.
    let lease = unsafe { (*ptr::addr_of_mut!(LEASE)).write(lease) };
    let mut pages = [kept; PAGES];
    for (grant, pages) in grants.iter().zip(pages.chunks_exact_mut(2)) {
        let start = lease.dma_range(grant).map_err(|_| Refused::Route)?.start;
        pages.copy_from_slice(&[start, start + PAGE]);
    }
    for (at, page) in NVME_MEMORY.step_by(PAGE as usize).zip(pages) {
        paging.map(frames, at, page, true, false);
    }
    let mut range = None;
    if let Some([list, data]) = &long {
        let list = lease.dma_range(list).map_err(|_| Refused::Route)?;
        let data = lease.dma_range(data).map_err(|_| Refused::Route)?;
        range = Some([list.start, data.start]);
        let all = list.chain(data).step_by(PAGE as usize);
        for (at, page) in NVME_RANGE.step_by(PAGE as usize).zip(all) {
            paging.map(frames, at, page, true, false);
        }
    }
    if iommu::absent(discovery) {
        serial::write(b"IOMMU:DISK:ABSENT\n");
        #[cfg(feature = "native-window-session-net")]
        if cfg!(feature = "trial-computer") || !super::arch::hypervisor_bit() {
            return Err(Refused::Isolation);
        }
        return Ok((pages, range, None));
    }
    if route.keeps_requester(pci) != Ok(true)
        || !ports::hold(Some(route), pci)
        || !ports::others_closed()
    {
        return Err(Refused::Isolation);
    }
    let refused = |error| {
        serial::hex(b"IOMMU:DISK:REFUSED:", error as u64);
        Refused::Isolation
    };
    #[cfg(all(
        any(feature = "framebuffer", feature = "firmware-screen"),
        feature = "native-xhci-probe"
    ))]
    if super::xhci::stops_picture(
        discovery,
        address,
        route
            .root_bridge()
            .map(|bridge| [bridge.device, bridge.function]),
        super::xhci::released(),
    )
    .map_err(refused)?
    {
        serial::write(b"IOMMU:DISK:PICTURE\n");
        return Err(Refused::Isolation);
    }
    let [a, b, c] = &grants;
    let mut all = [a; GRANTS.len() + 2];
    all[1..3].copy_from_slice(&[b, c]);
    let mut count = GRANTS.len();
    if let Some([list, data]) = &long {
        all[count..].copy_from_slice(&[list, data]);
        count = all.len();
    }
    let domain = iommu::establish(
        discovery,
        frames,
        paging,
        lease,
        route.bridges(),
        &all[..count],
    )
    .map_err(refused)?;
    for (index, pages) in pages.chunks_exact_mut(2).enumerate() {
        for (page, address) in pages.iter_mut().enumerate() {
            *address = domain.iova(index, page).map_err(|_| Refused::Isolation)?;
        }
    }
    if let Some(range) = &mut range {
        for (index, address) in range.iter_mut().enumerate() {
            *address = domain
                .iova(GRANTS.len() + index, 0)
                .map_err(|_| Refused::Isolation)?;
        }
    }
    // Not a grant, so this address leads nowhere. The driver only wants it to differ.
    pages[PAGES - 1] = match range {
        Some([_, data]) => data + RANGE_PAGES as u64 * PAGE,
        None => pages[PAGES - 2] + PAGE,
    };
    serial::write(b"IOMMU:DISK:CONTAINED\n");
    Ok((pages, range, Some(domain)))
}

fn lease(address: pci_core::PciAddress, id: u32) -> Result<device::DeviceLease, device::Error> {
    let (vendor, product) = (id as u16, (id >> 16) as u16);
    let [class, subclass, interface] = CLASS;
    let function = device::PciFunction::from_kernel_probe(device::KernelPciSnapshot {
        address: device::PciAddress::new(0, address.bus, address.device, address.function)?,
        vendor_id: vendor,
        device_id: product,
        class,
        subclass,
        programming_interface: interface,
        generation: 1,
        // The route opens the registers; this lease is for memory only.
        bars: [device::PciBar::NONE; 6],
    })?;
    let driver = device::DriverId::new(0x4e4f_0005)?;
    let wanted = device::DriverMatch::new(driver, vendor, product, class, subclass, interface);
    let mut lease = device::LeaseRegistry::<1>::new().lease(function, wanted)?;
    lease.authorize(driver, 1)?;
    lease.begin_initialization()?;
    Ok(lease)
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
        let pages = self.pages;
        #[cfg(feature = "native-nvme-probe")]
        let pages = astray_pages(pages);
        let page = |page| {
            let at = position(page);
            #[cfg(feature = "native-nvme-probe")]
            let at = read_pair_at(at);
            let mapped = NVME_MEMORY.start + at as u64 * PAGE;
            (mapped as *mut u8, pages[at])
        };
        // SAFETY: `map_registers` mapped this many bytes of BAR 0 of this controller at
        // NVME_MMIO, supervisor, uncached and never executable, and OPENED admits one disk,
        // so nothing else has them. `memory_for` took all pages for this disk alone and
        // mapped them in this order. The second address is the one at which the controller
        // reaches the same page: through the IOMMU, or the physical one without an IOMMU.
        // Both stay until the restart. `Guarded` asks for a new value only when it no longer
        // uses the one before, and gives it to `Device::start`. Data and ReadTail are one
        // grant and lie next to each other; the separate Kept page is never their tail. The
        // data pages of the long range are one grant too, and their list is another one.
        let disk = unsafe {
            Mapped::new(
                NVME_MMIO as *mut u8,
                self.register_bytes,
                Page::ALL.map(page),
            )
            .expect("checked disk pages")
            .with_read_page(page(Page::ReadTail))
        }
        .expect("checked disk read pages");
        let Some([list, data]) = self.range else {
            return disk;
        };
        let at = NVME_RANGE.start;
        // SAFETY: as above; `memory_for` mapped the list and behind it the data pages.
        unsafe { disk.with_range((at as *mut u8, list), ((at + PAGE) as *mut u8, data)) }
            .expect("checked disk range")
    }
    fn bus_mastering(&mut self, on: bool) -> bool {
        let pci = &mut config();
        if !on {
            let off = self.route.set_bus_mastering(pci, false).is_ok();
            return self.deny() && off;
        }
        #[cfg(feature = "native-nvme-probe")]
        if FORGET_PORTS.swap(false, Ordering::Relaxed) && !ports::forget(pci) {
            return false;
        }
        if !ports::hold(Some(&self.route), pci) {
            return false;
        }
        if let Some(domain) = &mut self.domain {
            if self.route.unchanged(pci) != Ok(true)
                || domain.allow().is_err()
                || !domain.translation_enabled()
            {
                return false;
            }
        }
        if cfg!(feature = "test-look-no-answer") {
            return true;
        }
        self.route.set_bus_mastering(pci, true).is_ok()
    }
    fn contained(&mut self) -> bool {
        !ports::lost()
            && self
                .domain
                .as_ref()
                .is_none_or(|domain| domain.fault() == Ok(None))
    }
    fn close(&mut self) -> bool {
        let closed = close(&self.route, &mut config());
        self.deny() && closed
    }
    fn expected(&mut self, disk: &Disk, namespace: u32, header: &[u8]) -> bool {
        #[cfg(feature = "trial-computer")]
        if !super::computer::sectors(disk.capacity) {
            return false;
        }
        match self.drive {
            Some(drive) => {
                drive.kind == (Kind::Nvme { namespace })
                    && drive
                        .identity
                        .matches_disk(disk.sector_bytes, disk.capacity, header)
            }
            #[cfg(feature = "native-window-session-net")]
            None => namespace == 1 && disk.sector_bytes == 512 && !disk.write_protected,
            // It is only asked what it is.
            #[cfg(feature = "native-nvme-look")]
            None => true,
            #[cfg(not(any(feature = "native-window-session-net", feature = "native-nvme-look")))]
            None => false,
        }
    }
}

/// For the trial: the number that the controller has for a page, with an IOMMU.
#[cfg(feature = "native-nvme-probe")]
pub fn seen(page: Page) -> u64 {
    iommu::IOVA_BASE + position(page) as u64 * PAGE
}

/// For the trial: the position of a page and the address that the controller gets for it at
/// the next start. For the IOMMU this is the same as a controller that goes there by itself.
#[cfg(feature = "native-nvme-probe")]
static ASTRAY: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
#[cfg(feature = "native-nvme-probe")]
pub fn astray(page: Page, address: u64) {
    ASTRAY[0].store(position(page) as u64, Ordering::Relaxed);
    ASTRAY[1].store(address, Ordering::Relaxed);
}

/// The first port above the disk loses its check at the next start.
#[cfg(feature = "native-nvme-probe")]
static FORGET_PORTS: AtomicBool = AtomicBool::new(false);
#[cfg(feature = "native-nvme-probe")]
pub fn forget_ports() {
    FORGET_PORTS.store(true, Ordering::Relaxed);
}

/// The two pages of a read move up one place. The first is still a page of the controller, and the
/// second is now Kept, which the controller does not get. Kept takes the place that is free.
#[cfg(feature = "native-nvme-probe")]
static READ_PAIR_ASTRAY: AtomicBool = AtomicBool::new(false);
#[cfg(feature = "native-nvme-probe")]
pub fn astray_read_pair() {
    READ_PAIR_ASTRAY.store(true, Ordering::Relaxed);
}
#[cfg(feature = "native-nvme-probe")]
fn read_pair_at(at: usize) -> usize {
    let first = position(Page::Data);
    if READ_PAIR_ASTRAY.load(Ordering::Relaxed) && at >= first {
        first + (at - first + 1) % (PAGES - first)
    } else {
        at
    }
}

/// Turns on the interrupt messages of the controller, which `Route::open` turned off. Its first
/// message then writes `kind` to `address`, at the next command that ends. False when it has none.
#[cfg(feature = "native-nvme-probe")]
pub fn send_interrupts(requester: u16, address: u64, kind: u32) -> bool {
    const MSI_X: u32 = 0x11;
    const ENABLE: u32 = 1 << 31;
    const MASK_ALL: u32 = 1 << 30;
    let pci = &mut config();
    let function = pci_core::PciAddress {
        segment: 0,
        bus: (requester >> 8) as u8,
        device: (requester >> 3) as u8 & 31,
        function: requester as u8 & 7,
    };
    let mut at = pci.read_u32(function, 0x34).unwrap_or(0) as u8 & !3;
    for _ in 0..48 {
        let head = pci.read_u32(function, at).unwrap_or(0);
        if at >= 0x40 && head & 255 == MSI_X {
            // The place of the table, and in the low three bits the BAR that it is in.
            let table = u64::from(pci.read_u32(function, at + 4).unwrap_or(u32::MAX));
            if table & 7 != 0 || table + 16 > NVME_BYTES {
                return false;
            }
            for (word, value) in [address as u32, (address >> 32) as u32, kind, 0]
                .into_iter()
                .enumerate()
            {
                // SAFETY: `map_registers` mapped this aligned word of the controller, whose
                // table no driver uses. The trial has the only processor.
                unsafe {
                    ((NVME_MMIO + table) as *mut u32)
                        .add(word)
                        .write_volatile(value)
                };
            }
            let on = head & !MASK_ALL | ENABLE;
            return pci.write_u32(function, at, on).is_ok() && pci.read_u32(function, at) == Ok(on);
        }
        at = (head >> 8) as u8 & !3;
    }
    false
}

/// The test device `edu`, which has no driver.
#[cfg(feature = "native-nvme-probe")]
const EDU: u32 = 0x11e8_1234;

/// Whether the machine has a test device at this place on bus 0. The host asks for a trial so.
#[cfg(feature = "native-nvme-probe")]
pub fn marked(device: u8) -> bool {
    let place = pci_core::PciAddress {
        segment: 0,
        bus: 0,
        device,
        function: 0,
    };
    config().read_u32(place, 0) == Ok(EDU)
}

/// The registers of both test devices `edu`, behind those of a sound card.
#[cfg(feature = "native-nvme-probe")]
pub const NEIGHBOURS: u64 = paging::SND_MMIO + 8 * PAGE;
/// Lets both test devices `edu` send their interrupt messages to the first entry of the table of
/// the IOMMU, when the machine has them. They get no memory.
#[cfg(feature = "native-nvme-probe")]
pub fn neighbour_interrupts(frames: &mut Frames<FRAME_COUNT>, paging: &mut Paging) {
    const FIRST_ENTRY: u32 = 0xfee0_0010;
    let pci = &mut config();
    for (window, device) in [(0, 11), (PAGE, 12)] {
        let place = pci_core::PciAddress {
            segment: 0,
            bus: 0,
            device,
            function: 0,
        };
        let mut read = |at| pci.read_u32(place, at).expect("neighbour");
        if read(0) != EDU {
            return;
        }
        let registers = u64::from(read(0x10) & !15);
        let at = read(0x34) as u8;
        // One message with an address of 64 bits, so its number is in the fourth word.
        let head = read(at);
        assert!(head & 0x80_00ff == 0x80_0005);
        paging
            .map_native_device(frames, NEIGHBOURS + window, registers)
            .expect("neighbour");
        for (at, value) in [
            (4, 6),
            (at + 4, FIRST_ENTRY),
            (at + 8, 0),
            (at + 12, 0),
            (at, head | 1 << 16),
        ] {
            pci.write_u32(place, at, value).expect("neighbour");
        }
    }
    // When USB came first, the IOMMU is on and USB waits for its reset. A record that is lost
    // now must stop neither of the two.
    if iommu::state(9 << 3).is_some() {
        for device in 0..2 {
            // SAFETY: Mapped above. The register makes the test device send its message.
            unsafe { ((NEIGHBOURS + device * PAGE + 0x60) as *mut u32).write_volatile(1) };
        }
        serial::write(b"NVME:NEIGHBOUR:EARLY\n");
    }
}

/// When another page has the address, the two change places: the driver wants them to differ.
#[cfg(feature = "native-nvme-probe")]
fn astray_pages(mut pages: [u64; PAGES]) -> [u64; PAGES] {
    let [at, address] = ASTRAY.each_ref().map(|value| value.load(Ordering::Relaxed));
    let own = pages[at as usize];
    if address != 0 {
        for other in pages.iter_mut().filter(|other| **other == address) {
            *other = own;
        }
        pages[at as usize] = address;
    }
    pages
}

impl Port {
    /// Takes the pages away from the controller, after its bus mastering went off.
    fn deny(&mut self) -> bool {
        self.domain
            .as_mut()
            .is_none_or(|domain| domain.deny().is_ok())
    }
}
