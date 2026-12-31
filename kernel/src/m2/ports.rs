//! The check of the numbers in requests, in the ports above the NVMe disk.
//!
//! The registers for it lie in the part of configuration space that only memory reaches. The
//! kernel maps that one page of each port, and nothing of any other device. `pci_core::acs`
//! compares the page with the usual configuration space before it writes.
//!
//! USB relies on the answer when it shares an IOMMU with a disk behind a bridge. A port that
//! then loses the check closes both until the computer restarts: nobody can say which of the
//! two sent a request. Without USB the disk goes on alone, whether or not the ports check.
use super::paging::{Paging, PORT_CONFIG, PORT_PAGES};
use super::FRAME_COUNT;
use crate::serial;
use boot_protocol::{acpi::Discovery, MemoryMap};
use core::arch::asm;
use core::ptr;
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use kernel_core::{Frames, PAGE};
use pci_core::acs::{AcsError, Checked, ExtendedConfig};
use pci_core::others::Others;
use pci_core::route::Route;
use pci_core::{ConfigError, Mechanism1, PciAddress, PciConfigAccess};

/// The ports above the disk, and what they were set to.
struct Ports {
    space: Space,
    checked: Checked,
}

/// Set once, by `check`.
static mut PORTS: Option<Ports> = None;
static ASKED: AtomicBool = AtomicBool::new(false);
static STATE: AtomicU8 = AtomicU8::new(UNCHECKED);
/// Not asked, or no port that checks. After a loss that USB did not rely on, also this.
const UNCHECKED: u8 = 0;
const CHECKED: u8 = 1;
/// USB has an entry beside the disk because the ports check. This never goes back to CHECKED.
const RELIED: u8 = 2;
const LOST: u8 = 3;

/// Lets every port above the disk check, before anything gets an entry. At most once in a
/// start, and later calls change nothing: the pages stay mapped.
pub fn check(
    route: &Route,
    pci: &mut Mechanism1,
    discovery: &Discovery,
    memory: &MemoryMap,
    frames: &mut Frames<FRAME_COUNT>,
    paging: &mut Paging,
) {
    if ASKED.swap(true, Ordering::AcqRel) {
        return;
    }
    let Some(space) = Space::map(route, pci, discovery, memory, frames, paging) else {
        return serial::write(b"IOMMU:DISK:PORTS:NO_CONFIG\n");
    };
    let checked = match route.check_source(&mut space.with(pci)) {
        Ok(checked) => checked,
        Err(error) => return serial::hex(b"IOMMU:DISK:PORTS:UNCHECKED:", number(error)),
    };
    serial::write(b"IOMMU:DISK:PORTS:CHECKED\n");
    for (bridge, &missing) in checked.missing().iter().enumerate() {
        if missing != 0 {
            serial::hex(
                b"IOMMU:DISK:PORT_MISSING:",
                (bridge as u64) << 16 | u64::from(missing),
            );
        }
    }
    // SAFETY: One processor with IF=0, once in a start because of ASKED, and STATE hides the value until now.
    unsafe { *ptr::addr_of_mut!(PORTS) = Some(Ports { space, checked }) };
    STATE.store(CHECKED, Ordering::Release);
}

fn ports() -> Option<&'static Ports> {
    if matches!(STATE.load(Ordering::Acquire), UNCHECKED | LOST) {
        return None;
    }
    // SAFETY: `check` wrote it before STATE said so, and nothing writes it again.
    unsafe { (*ptr::addr_of!(PORTS)).as_ref() }
}

/// Whether every port above the disk checked when it was last asked.
pub fn checked() -> bool {
    ports().is_some()
}

/// Whether the disk and USB may share an IOMMU because the ports check.
pub fn relied() -> bool {
    STATE.load(Ordering::Acquire) == RELIED
}

/// USB is about to get its first entry beside the disk: asks once more, and from now on a loss
/// closes both. That stays so when USB stops later.
pub fn rely<A: PciConfigAccess>(pci: &mut A) -> bool {
    let held = hold(None, pci) && checked();
    if held {
        STATE.store(RELIED, Ordering::Release);
    }
    held
}

/// Ask before the disk or USB gets its entry again. False: the ports do not check any more, or
/// not on the way to this disk, and USB relies on them, so neither may have an entry.
pub fn hold<A: PciConfigAccess>(disk: Option<&Route>, pci: &mut A) -> bool {
    if let Some(ports) = ports() {
        let held = match ports.checked.holds(&mut ports.space.with(pci)) {
            _ if disk.is_some_and(|disk| disk != ports.checked.route()) => Err(AcsError::Changed),
            held => held,
        };
        if let Err(error) = held {
            serial::hex(b"IOMMU:DISK:PORTS:LOST:", number(error));
            STATE.store(if relied() { LOST } else { UNCHECKED }, Ordering::Release);
        }
    }
    !lost()
}

/// The bridges of bus 0 that are not above the disk. Set once, before `CLOSED` says so.
static mut OTHERS: Option<Others> = None;
static CLOSED: AtomicBool = AtomicBool::new(false);

/// Closes the other bridges of bus 0, before anything gets an entry. When one does not close,
/// the disk and USB stay off for this start.
pub fn close_others(route: &Route, pci: &mut Mechanism1) {
    let closed = route.close_others(pci);
    // A trial of a bridge that stays open: QEMU has none.
    #[cfg(feature = "native-nvme-probe")]
    let closed = if super::nvme::marked(19) {
        Err(pci_core::route::RouteError::Refused)
    } else {
        closed
    };
    match closed {
        Ok(others) => {
            if others.count() != 0 {
                serial::hex(b"IOMMU:DISK:OTHER_PORTS:CLOSED:", others.count().into());
            }
            // SAFETY: One processor with IF=0, before M3. CLOSED hides the value until now, and
            // `check_ports` is called once in a start.
            unsafe { *ptr::addr_of_mut!(OTHERS) = Some(others) };
            CLOSED.store(true, Ordering::Release);
        }
        Err(_) => refuse(),
    }
}

/// The other bridges are not closed, so neither the disk nor USB gets an entry in this start.
pub fn refuse() {
    serial::write(b"IOMMU:DISK:OTHER_PORTS:NOT_CLOSED\n");
    STATE.store(LOST, Ordering::Release);
}

/// In a trial installation: a USB controller still reaches memory, so the disk stays closed.
#[cfg(feature = "trial-installation")]
pub fn usb_not_off() {
    serial::write(b"IOMMU:DISK:USB:NOT_OFF\n");
    STATE.store(LOST, Ordering::Release);
}

/// Whether this start closed the other bridges. The disk needs that before its first entry.
pub fn others_closed() -> bool {
    CLOSED.load(Ordering::Acquire)
}

/// The bridges that this start closed.
fn others() -> Option<&'static Others> {
    if !others_closed() {
        return None;
    }
    // SAFETY: `close_others` wrote it before CLOSED said so, and nothing writes it again.
    unsafe { (*ptr::addr_of!(OTHERS)).as_ref() }
}

/// A check was lost while USB relied on it, or the firmware took the USB controller back while the
/// disk relied on that, or another port of bus 0 is open again. Both the disk and USB close, for
/// good.
pub fn lost() -> bool {
    #[cfg(feature = "native-xhci-probe")]
    if super::xhci::taken_back() {
        return true;
    }
    if STATE.load(Ordering::Acquire) != LOST
        && others().is_some_and(|others| others.hold(&mut super::nvme::config()) != Ok(true))
    {
        serial::write(b"IOMMU:DISK:OTHER_PORTS:OPEN\n");
        STATE.store(LOST, Ordering::Release);
    }
    STATE.load(Ordering::Acquire) == LOST
}

/// Something opens one of the other bridges again.
#[cfg(feature = "native-nvme-probe")]
pub fn open_other() {
    let pci = &mut super::nvme::config();
    let other = PciAddress {
        segment: 0,
        bus: 0,
        device: 8,
        function: 0,
    };
    let command = pci.read_u32(other, 4).unwrap_or(0) as u16;
    let _ = pci.write_u16(other, 4, command | 4);
}

/// Turns the check of the first port off, as a reset could.
#[cfg(feature = "native-nvme-probe")]
pub fn forget(pci: &mut Mechanism1) -> bool {
    let Some((ports, port)) = ports().and_then(|ports| Some((ports, ports.space.ports[0]?))) else {
        return false;
    };
    let mut space = ports.space.with(pci);
    let mut at = 0x100;
    while at != 0 {
        let Ok(head) = space.read_extended(port, at) else {
            return false;
        };
        if head as u16 == 0x0d {
            return space.write_extended(port, at + 6, 0).is_ok();
        }
        at = (head >> 20) as u16;
    }
    false
}

fn number(error: AcsError) -> u64 {
    match error {
        AcsError::Route(_) => 1,
        AcsError::Ports => 2,
        AcsError::Mismatch => 3,
        AcsError::Capabilities => 4,
        AcsError::Absent => 5,
        AcsError::Refused => 6,
        AcsError::Changed => 7,
    }
}

/// The ports whose page is mapped, in the order of the window.
struct Space {
    ports: [Option<PciAddress>; PORT_PAGES],
}

impl Space {
    fn map(
        route: &Route,
        pci: &mut Mechanism1,
        discovery: &Discovery,
        memory: &MemoryMap,
        frames: &mut Frames<FRAME_COUNT>,
        paging: &mut Paging,
    ) -> Option<Self> {
        let mut ports = [None; PORT_PAGES];
        let mut pages = [None; PORT_PAGES];
        // The root port and the lower port of each switch, as in `pci_core::acs`.
        let wanted = route.bridges().iter().step_by(2);
        for ((slot, page), &port) in ports.iter_mut().zip(&mut pages).zip(wanted) {
            let place = [port.bus, port.device, port.function];
            *page = Some(discovery.configuration_page(memory, place)?);
            *slot = Some(port);
        }
        // The table is of the firmware. A device with registers at that place would get what the
        // kernel writes there.
        if !pci_core::windows::pages_free(pci, pages) {
            return None;
        }
        for (&page, at) in pages
            .iter()
            .flatten()
            .zip((PORT_CONFIG..).step_by(PAGE as usize))
        {
            paging.map_native_device(frames, at, page).ok()?;
        }
        Some(Self { ports })
    }

    fn with<'a, A>(&'a self, pci: &'a mut A) -> Extended<'a, A> {
        Extended { space: self, pci }
    }
}

/// Both ways to the configuration space.
struct Extended<'a, A> {
    space: &'a Space,
    pci: &'a mut A,
}

impl<A> Extended<'_, A> {
    /// Where the kernel sees this register of `bytes` bytes.
    fn at(&self, address: PciAddress, offset: u16, bytes: u16) -> Result<u64, ConfigError> {
        if !offset.is_multiple_of(bytes) || u64::from(offset) >= PAGE {
            return Err(ConfigError::InvalidOffset);
        }
        let port = (self.space.ports.iter()).position(|port| *port == Some(address));
        let port = port.ok_or(ConfigError::WrongFunction)?;
        Ok(PORT_CONFIG + port as u64 * PAGE + u64::from(offset))
    }
}

impl<A: PciConfigAccess> PciConfigAccess for Extended<'_, A> {
    fn read_u32(&mut self, address: PciAddress, offset: u8) -> Result<u32, ConfigError> {
        self.pci.read_u32(address, offset)
    }
    fn write_u32(
        &mut self,
        address: PciAddress,
        offset: u8,
        value: u32,
    ) -> Result<(), ConfigError> {
        self.pci.write_u32(address, offset, value)
    }
    fn write_u16(
        &mut self,
        address: PciAddress,
        offset: u8,
        value: u16,
    ) -> Result<(), ConfigError> {
        self.pci.write_u16(address, offset, value)
    }
}

impl<A: PciConfigAccess> ExtendedConfig for Extended<'_, A> {
    fn read_extended(&mut self, address: PciAddress, offset: u16) -> Result<u32, ConfigError> {
        let at = self.at(address, offset, 4)?;
        let value: u32;
        // SAFETY: `Space::map` mapped this page of the port here, supervisor, uncached and never
        // executable, and `at` keeps the aligned register inside it. Some processors reach this
        // space only through EAX, so the instruction is fixed.
        unsafe {
            asm!("mov eax, dword ptr [{at}]", at = in(reg) at, out("eax") value,
                options(nostack, preserves_flags, readonly));
        }
        Ok(value)
    }
    fn write_extended(
        &mut self,
        address: PciAddress,
        offset: u16,
        value: u16,
    ) -> Result<(), ConfigError> {
        let at = self.at(address, offset, 2)?;
        // SAFETY: As in `read_extended`. The port is no memory of the kernel, and the caller
        // reads the value back, which also waits for the write.
        unsafe {
            asm!("mov word ptr [{at}], ax", at = in(reg) at, in("ax") value,
                options(nostack, preserves_flags));
        }
        Ok(())
    }
}
