//! USB keyboards and mice: the kernel side of `drivers/xhci`.
//!
//! The driver has no `unsafe` and no right of its own. This file gives it the registers of
//! one controller and two DMA grants: one that the controller only reads and one that it
//! also writes. Without an IOMMU that contains the controller, bus mastering stays off and
//! there is no USB. All work is done by [`tick`], a few steps at a time.
use super::{clock::Clock, iommu, paging, FRAME_COUNT};
use crate::serial;
use boot_protocol::{acpi::Discovery, dmar::Refusal, MemoryMap};
use core::{
    arch::asm,
    hint::spin_loop,
    mem::MaybeUninit,
    ptr,
    sync::atomic::{fence, AtomicBool, AtomicU64, AtomicU8, Ordering},
};
use driver_core::PciAddress;
use kernel_core::{device_execution as device, Frames, PAGE};
use nieuw_os_xhci::{
    controller::{self, written, Event, Takeover},
    input::Queue,
};
use pci_core::{
    bridge::{self, PciPath},
    route::{Registers, Route, RouteError},
    ConfigError, PciConfigAccess,
};

/// Serial bus, USB, xHCI.
const CLASS: [u8; 3] = [0x0c, 3, 0x30];

const COMMAND: u8 = 4;
const MEMORY: u16 = 2;
const BUS_MASTER: u16 = 4;
const INT_DISABLE: u16 = 1 << 10;
/// Calls of the driver in one tick. Each has a bounded amount of work.
const STEPS: usize = 4;

/// Why there is no USB. The number is on the serial line. A number never changes its meaning.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Error {
    /// There is no controller.
    None = 1,
    Pci,
    /// The registers do not fit in the window, or lie where they cannot be.
    Registers,
    /// The controller asks for more memory than one device may have.
    TooManyPages,
    Memory,
    Isolation,
    /// The driver does not support this controller.
    Driver,
    /// The firmware does not give the controller away.
    Firmware,
    /// The firmware describes no IOMMU that the kernel can use.
    Table,
    Width,
    Structure,
    /// It is not clear which unit stands before the controller.
    Unit,
    UnitRegisters,
    Special,
    /// Another device behind the unit needs memory that the firmware reserved for it.
    Reserved,
    /// The picture comes from memory, through the same unit.
    #[cfg_attr(not(feature = "framebuffer"), allow(dead_code))]
    Picture,
    /// The controller is behind a bridge that the kernel does not follow.
    Bridge,
    /// The unit cannot do what is needed.
    Hardware,
    /// The firmware left the unit on.
    InUse,
    /// The firmware keeps the controller from memory that it needs.
    Protected,
    /// Nothing tells how long a millisecond takes.
    Clock,
    /// The kernel uses a disk that can be behind the same unit, and one of the two is behind
    /// a bridge that is no reason to trust their numbers.
    Disk,
    /// A port above the disk lost the check that USB relied on.
    #[cfg_attr(not(feature = "nvme-disk"), allow(dead_code))]
    Ports,
}
impl From<Refusal> for Error {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            Refusal::Table => Self::Table,
            Refusal::Width => Self::Width,
            Refusal::Structure => Self::Structure,
            Refusal::Unit => Self::Unit,
            Refusal::Registers => Self::UnitRegisters,
            Refusal::Special => Self::Special,
            Refusal::Reserved => Self::Reserved,
        }
    }
}
impl From<controller::Error> for Error {
    fn from(error: controller::Error) -> Self {
        match error {
            controller::Error::Firmware => Self::Firmware,
            _ => Self::Driver,
        }
    }
}
impl From<iommu::Error> for Error {
    fn from(error: iommu::Error) -> Self {
        match error {
            iommu::Error::Unsupported => Self::Hardware,
            iommu::Error::Busy => Self::InUse,
            iommu::Error::Protected => Self::Protected,
            _ => Self::Isolation,
        }
    }
}

/// PCI mechanism 1. Used with interrupts off, by one processor.
struct Pci;
impl Pci {
    fn select(address: PciAddress, offset: u8) -> Result<(), ConfigError> {
        if address.segment != 0 {
            return Err(ConfigError::UnsupportedSegment);
        }
        if address.device > 31 || address.function > 7 {
            return Err(ConfigError::WrongFunction);
        }
        let selector = 0x8000_0000u32
            | u32::from(address.bus) << 16
            | u32::from(address.device) << 11
            | u32::from(address.function) << 8
            | u32::from(offset & !3);
        // SAFETY: CPL0, one processor with interrupts disabled owns PCI config ports.
        unsafe {
            asm!("out dx, eax", in("dx") 0xcf8u16, in("eax") selector, options(nostack));
        }
        Ok(())
    }
}
impl PciConfigAccess for Pci {
    fn read_u32(&mut self, address: PciAddress, offset: u8) -> Result<u32, ConfigError> {
        if offset & 3 != 0 {
            return Err(ConfigError::InvalidOffset);
        }
        Self::select(address, offset)?;
        let value: u32;
        // SAFETY: Selected aligned conventional config dword, serialized above.
        unsafe {
            asm!("in eax, dx", in("dx") 0xcfcu16, out("eax") value, options(nostack));
        }
        Ok(value)
    }
    fn write_u32(
        &mut self,
        address: PciAddress,
        offset: u8,
        value: u32,
    ) -> Result<(), ConfigError> {
        if offset & 3 != 0 {
            return Err(ConfigError::InvalidOffset);
        }
        Self::select(address, offset)?;
        // SAFETY: Same exclusive selected config access. Used by BAR probing.
        unsafe {
            asm!("out dx, eax", in("dx") 0xcfcu16, in("eax") value, options(nostack));
        }
        Ok(())
    }
    fn write_u16(
        &mut self,
        address: PciAddress,
        offset: u8,
        value: u16,
    ) -> Result<(), ConfigError> {
        if offset & 1 != 0 {
            return Err(ConfigError::InvalidOffset);
        }
        Self::select(address, offset)?;
        // SAFETY: Word access avoids writing adjacent W1C PCI status bits.
        unsafe {
            asm!("out dx, ax", in("dx") (0xcfcu16 + u16::from(offset & 2)), in("ax") value, options(nostack));
        }
        Ok(())
    }
}

fn set_command(address: PciAddress, command: u16) -> Result<(), Error> {
    Pci.write_u16(address, COMMAND, command)
        .map_err(|_| Error::Pci)?;
    let readback = Pci.read_u32(address, COMMAND).map_err(|_| Error::Pci)? as u16;
    if readback & (MEMORY | BUS_MASTER | INT_DISABLE | 1) != command {
        return Err(Error::Pci);
    }
    Ok(())
}

/// Keeps a controller from memory. The firmware can still be its owner, so its registers stay
/// where they are.
fn no_memory(address: PciAddress) -> Result<(), Error> {
    let read = || Pci.read_u32(address, COMMAND).map_err(|_| Error::Pci);
    let command = read()? as u16;
    if command & BUS_MASTER != 0 {
        Pci.write_u16(address, COMMAND, command & !BUS_MASTER)
            .map_err(|_| Error::Pci)?;
        if read()? as u16 & BUS_MASTER != 0 {
            return Err(Error::Pci);
        }
    }
    Ok(())
}

/// The same for every controller but this one.
pub(super) fn controllers_off(except: Option<PciAddress>) -> Result<(), Error> {
    let mut off = Ok(());
    pci_core::inventory(&mut Pci, |found| {
        if nieuw_os_xhci::is_controller(&found) && Some(found.address) != except {
            off = off.and(no_memory(found.address));
        }
    })
    .map_err(|_| Error::Pci)?;
    off
}

/// The way from bus 0 to this controller. Behind a bridge it is the only device there, all of
/// it is PCI Express and the firmware says which buses belong to root bus 0.
fn route(address: PciAddress, last_bus: u8) -> Result<Route, Error> {
    if address.segment != 0 {
        return Err(Error::Bridge);
    }
    let mut place = None;
    if address.bus == 0 {
        place = PciPath::new(&[address.device << 3 | address.function]);
    } else {
        bridge::find(&mut Pci, last_bus, CLASS, |path, found| {
            if found == address {
                place = Some(path);
            }
        })
        .map_err(|_| Error::Pci)?;
    }
    let path = place.ok_or(Error::Bridge)?;
    let route = Route::new(&mut Pci, last_bus, &path, CLASS).map_err(|_| Error::Bridge)?;
    if route.function() != address || route.keeps_requester(&mut Pci) != Ok(true) {
        return Err(Error::Bridge);
    }
    Ok(route)
}

fn root_bridge(route: &Route) -> Option<[u8; 2]> {
    route
        .root_bridge()
        .map(|bridge| [bridge.device, bridge.function])
}

/// Whether a unit can contain the controller at the end of this way. `disk`: the NVMe disk that
/// the kernel is about to use. The kernel uses one unit, and shares it on bus 0. A device behind
/// a bridge can send the number of another one, so for such a disk more must
/// hold: see `Discovery::shares_with_disk`. Otherwise the disk comes first and USB stays off.
fn containment(
    discovery: &Discovery,
    disk: Option<iommu::Place>,
    route: &Route,
) -> Result<(), Error> {
    let address = route.function();
    let bridge = root_bridge(route);
    let id = u16::from(address.bus) << 8 | u16::from(address.device << 3 | address.function);
    if discovery.native_amd_unit(id).is_some() {
        // The only unit, so the disk is behind it too, and so is every display.
        if disk.is_some_and(|disk| disk.bridged || bridge.is_some()) {
            return Err(Error::Disk);
        }
        #[cfg(any(feature = "framebuffer", feature = "firmware-screen"))]
        if picture_needs(discovery, None)? {
            return Err(Error::Picture);
        }
        return Ok(());
    }
    let unit = match bridge {
        Some(bridge) => discovery.intel_unit_behind(bridge, released())?,
        None => discovery.intel_unit(address.device, address.function, released())?,
    };
    if let Some(disk) = disk {
        let behind = disk.bridged.then(|| behind_ports(route));
        if bridge.is_some() || !discovery.shares_with_disk(unit, disk.root, behind, released()) {
            return Err(Error::Disk);
        }
    }
    #[cfg(any(feature = "framebuffer", feature = "firmware-screen"))]
    if picture_needs(discovery, Some(unit))? {
        return Err(Error::Picture);
    }
    Ok(())
}

/// What decides whether the controller can share the unit of a disk behind ports.
#[cfg(feature = "nvme-disk")]
fn behind_ports(route: &Route) -> boot_protocol::dmar::BehindPorts {
    boot_protocol::dmar::BehindPorts {
        processor: processor(),
        ports_check: super::ports::checked(),
        usb_built_in: built_in(route),
    }
}
#[cfg(feature = "nvme-disk")]
fn processor() -> [u32; 3] {
    let processor = core::arch::x86_64::__cpuid(0);
    [processor.ebx, processor.edx, processor.ecx]
}
/// Whether this is a USB controller that is built into an Intel computer.
#[cfg(feature = "nvme-disk")]
fn built_in(route: &Route) -> bool {
    #[cfg(not(feature = "native-nvme-probe"))]
    let pci = &mut Pci;
    #[cfg(feature = "native-nvme-probe")]
    let pci = &mut Emulated;
    route.built_in_usb(pci) == Ok(true)
}
/// Without an NVMe disk of the kernel nothing asks the ports.
#[cfg(not(feature = "nvme-disk"))]
fn behind_ports(_: &Route) -> boot_protocol::dmar::BehindPorts {
    boot_protocol::dmar::BehindPorts {
        processor: [0; 3],
        ports_check: false,
        usb_built_in: false,
    }
}

/// The trial of the disk alone: QEMU has no USB controller of Intel, so the maker of this one
/// counts as Intel. `main.rs` refuses to build the trial together with a product.
#[cfg(feature = "native-nvme-probe")]
struct Emulated;
#[cfg(feature = "native-nvme-probe")]
impl PciConfigAccess for Emulated {
    fn read_u32(&mut self, address: PciAddress, offset: u8) -> Result<u32, ConfigError> {
        let value = Pci.read_u32(address, offset)?;
        Ok(match (offset, value) {
            (0, 0x000d_1b36) => 0x000d_8086,
            _ => value,
        })
    }
    fn write_u32(&mut self, _: PciAddress, _: u8, _: u32) -> Result<(), ConfigError> {
        Err(ConfigError::InvalidOffset)
    }
    fn write_u16(&mut self, _: PciAddress, _: u8, _: u16) -> Result<(), ConfigError> {
        Err(ConfigError::InvalidOffset)
    }
}

/// Whether the unit of the disk would stop the picture. Doubt is a yes.
#[cfg(all(
    any(feature = "framebuffer", feature = "firmware-screen"),
    feature = "nvme-disk"
))]
pub(super) fn stops_picture(
    discovery: &Discovery,
    disk: PciAddress,
    bridge: Option<[u8; 2]>,
    released: Option<[u8; 2]>,
) -> Result<bool, iommu::Error> {
    let id = u16::from(disk.bus) << 8 | u16::from(disk.device << 3 | disk.function);
    let unit = if discovery.native_amd_unit(id).is_some() {
        None
    } else {
        let unit = match bridge {
            Some(bridge) => discovery.intel_unit_behind(bridge, released),
            None => discovery.intel_unit(disk.device, disk.function, released),
        };
        Some(unit.map_err(|_| iommu::Error::Inventory)?)
    };
    Ok(picture_needs(discovery, unit) != Ok(false))
}

/// Whether the picture can come from memory through this unit, which then stops it. A card
/// that has the picture in its own memory does not read it through the unit. `None`: every
/// device is behind it.
#[cfg(any(feature = "framebuffer", feature = "firmware-screen"))]
fn picture_needs(
    discovery: &Discovery,
    unit: Option<&boot_protocol::acpi::DmarUnit>,
) -> Result<bool, Error> {
    const INTEL: u16 = 0x8086;
    #[cfg(feature = "framebuffer")]
    let picture = crate::framebuffer::descriptor().base;
    #[cfg(not(feature = "framebuffer"))]
    let picture = crate::screen::base();
    if picture == 0 {
        return Ok(false);
    }
    // Without an answer about a device behind a bridge, it counts as behind this unit.
    let shares = |place: PciAddress| {
        place.bus != 0
            || unit.is_none_or(|unit| discovery.may_share(unit, [place.device, place.function]))
    };
    if let Some(card) = pci_core::display_at(&mut Pci, picture).map_err(|_| Error::Pci)? {
        // Graphics in an Intel processor have an address range for the picture, but no memory.
        return Ok(card.vendor == INTEL && card.address.bus == 0 && shares(card.address));
    }
    let (mut needs, mut displays) = (false, false);
    pci_core::inventory(&mut Pci, |found| {
        displays |= found.class == 3;
        needs |= found.class == 3 && shares(found.address);
    })
    .map_err(|_| Error::Pci)?;
    // A picture without any display device is unclear.
    Ok(needs || !displays)
}

/// Takes the controller from the firmware and stops it. This waits: at most about three
/// seconds, and only when the firmware or the controller does not answer.
fn take_over(memory: &mut Memory) -> Result<Takeover, Error> {
    let clock = Clock::calibrate().ok_or(Error::Clock)?;
    let start = clock.now();
    let mut takeover = Takeover::start(memory, 0)?;
    loop {
        let now = clock.now() - start;
        if takeover.poll(memory, now)? {
            serial::hex(b"HANDOVER:MS:", now);
            return Ok(takeover);
        }
        spin_loop();
    }
}

fn mask_pci_interrupts(address: PciAddress) -> Result<(), Error> {
    let status = Pci.read_u32(address, COMMAND).map_err(|_| Error::Pci)?;
    if status & (1 << 20) == 0 {
        return Ok(());
    }
    let mut next = (Pci.read_u32(address, 0x34).map_err(|_| Error::Pci)? & 255) as u8;
    let mut visited = [false; 64];
    for _ in 0..48 {
        if next == 0 {
            return Ok(());
        }
        if next < 0x40 || next & 3 != 0 || visited[usize::from(next / 4)] {
            return Err(Error::Pci);
        }
        visited[usize::from(next / 4)] = true;
        let cap = Pci.read_u32(address, next).map_err(|_| Error::Pci)?;
        let control = (cap >> 16) as u16;
        let changed = match cap as u8 {
            5 => Some(control & !1),                          // MSI Enable=0
            0x11 => Some((control & !(1 << 15)) | (1 << 14)), // MSI-X disable/mask
            _ => None,
        };
        if let Some(value) = changed {
            Pci.write_u16(address, next + 2, value)
                .map_err(|_| Error::Pci)?;
            if (Pci.read_u32(address, next).map_err(|_| Error::Pci)? >> 16) as u16 != value {
                return Err(Error::Pci);
            }
        }
        next = (cap >> 8) as u8;
    }
    Err(Error::Pci)
}

/// The registers and the DMA pages of the controller. The driver stays inside both; a call
/// outside them reads as a controller that is gone, which stops the driver.
struct Memory {
    bytes: u64,
    pages: usize,
    /// Page number in memory, and as the controller sees it.
    place: [(u32, u32); device::MAX_DMA_PAGES],
}
impl Memory {
    /// The registers alone; the pages come later.
    const fn new(bytes: u64) -> Self {
        Self {
            bytes,
            pages: 0,
            place: [(0, 0); device::MAX_DMA_PAGES],
        }
    }
    fn register(&self, offset: u64) -> Option<*mut u32> {
        let inside = offset.is_multiple_of(4) && offset < self.bytes;
        inside.then_some((paging::XHCI_MMIO + offset) as *mut u32)
    }
    fn word(&self, page: usize, offset: usize) -> Option<u64> {
        let inside = page < self.pages && offset.is_multiple_of(4) && offset < PAGE as usize;
        inside.then(|| u64::from(self.place[page].0) * PAGE)
    }
}
impl controller::Access for Memory {
    fn register_bytes(&self) -> u64 {
        self.bytes
    }
    fn read32(&self, offset: u64) -> u32 {
        #[cfg(feature = "native-nvme-probe")]
        let (asked, offset) = (offset, firmware::place(offset));
        let value = self.register(offset).map_or(u32::MAX, |register| {
            // SAFETY: Aligned and inside BAR0, which stays mapped UC/NX for the kernel only.
            unsafe { register.read_volatile() }
        });
        #[cfg(feature = "native-nvme-probe")]
        let value = firmware::shown(asked, value);
        value
    }
    fn write32(&mut self, offset: u64, value: u32) {
        #[cfg(feature = "native-nvme-probe")]
        if firmware::write(offset, value) {
            return;
        }
        if let Some(register) = self.register(offset) {
            // SAFETY: As in `read32`; one processor at a time uses the controller.
            unsafe { register.write_volatile(value) }
        }
    }
    fn pages(&self) -> usize {
        self.pages
    }
    fn address(&self, page: usize) -> u64 {
        match self.place[..self.pages].get(page) {
            Some(place) => u64::from(place.1) * PAGE,
            None => 0,
        }
    }
    fn load32(&self, page: usize, offset: usize) -> u32 {
        self.word(page, offset).map_or(u32::MAX, |physical| {
            paging::physical_read(physical, |bytes| {
                // SAFETY: Aligned word in a page that stays granted. The controller may
                // write it at any time, so there is no reference, only this one read.
                unsafe { bytes.add(offset).cast::<u32>().read_volatile() }
            })
        })
    }
    fn store32(&mut self, page: usize, offset: usize, value: u32) {
        if let Some(physical) = self.word(page, offset) {
            paging::physical(physical, |bytes| {
                // SAFETY: As in `load32`, for one write.
                unsafe { bytes.add(offset).cast::<u32>().write_volatile(value) }
            });
        }
    }
    fn barrier(&self) {
        fence(Ordering::SeqCst);
    }
}

/// The trial of the disk alone: QEMU has no firmware that owns a USB controller, and no register
/// that says so. These two registers stand for it, at the head of the list of capabilities; the
/// list of QEMU follows. They exist only when the machine asks for it.
#[cfg(feature = "native-nvme-probe")]
pub(super) mod firmware {
    use super::{owner, Pci, PciConfigAccess, BUS_MASTER, COMMAND};
    use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering::Relaxed};
    pub const ABSENT: u8 = 0;
    pub const ANSWERS: u8 = 1;
    pub const SILENT: u8 = 2;
    pub static KIND: AtomicU8 = AtomicU8::new(ABSENT);
    const OWNS: u32 = 1 << 16;
    /// An unused place in the registers of QEMU, and the start of its own list.
    const PLACE: u64 = 0x2800;
    const CONTROLS: u64 = PLACE + 4;
    const LIST: u64 = 0x20;
    const USBCMD: u64 = 0x40;
    const RESET: u32 = 2;
    /// From a reset until the driver asks whether it is over, these registers answer nothing.
    static QUIET: AtomicBool = AtomicBool::new(false);
    /// The firmware takes the controller back during the next reset.
    pub static IN_RESET: AtomicBool = AtomicBool::new(false);
    /// The reset does not end while this is set.
    pub static HELD: AtomicBool = AtomicBool::new(false);
    static OWNER: AtomicU32 = AtomicU32::new(1 | 4 << 8 | OWNS);
    static CONTROL: AtomicU32 = AtomicU32::new(0xe011);

    /// Where QEMU has the register that is asked for.
    pub fn place(offset: u64) -> u64 {
        match offset {
            0x2810..0x2830 if KIND.load(Relaxed) != ABSENT => offset - 0x2810 + LIST,
            _ => offset,
        }
    }
    /// What the driver sees of `value`, which QEMU has there.
    pub fn shown(offset: u64, value: u32) -> u32 {
        match offset {
            _ if KIND.load(Relaxed) == ABSENT => value,
            // HCCPARAMS1: the list begins at the new place.
            0x10 => (PLACE as u32 / 4) << 16 | value & 0xffff,
            PLACE | CONTROLS if QUIET.load(Relaxed) => u32::MAX,
            USBCMD => {
                QUIET.store(false, Relaxed);
                value | if HELD.load(Relaxed) { RESET } else { 0 }
            }
            PLACE => OWNER.load(Relaxed),
            CONTROLS => CONTROL.load(Relaxed),
            _ => value,
        }
    }
    pub fn write(offset: u64, value: u32) -> bool {
        match (KIND.load(Relaxed), offset) {
            (ABSENT, _) => return false,
            (_, USBCMD) => {
                QUIET.store(value & RESET != 0, Relaxed);
                if value & RESET != 0 && IN_RESET.load(Relaxed) {
                    takes_back();
                }
                return false;
            }
            (SILENT, PLACE) => OWNER.store(value | OWNS, Relaxed),
            (_, PLACE) => OWNER.store(value & !OWNS, Relaxed),
            (_, CONTROLS) => CONTROL.store(value & 0x1fff_ffff, Relaxed),
            _ => return false,
        }
        true
    }
    /// The firmware takes the controller back, as a fault in it could.
    pub fn takes_back() {
        OWNER.fetch_or(OWNS, Relaxed);
    }
    /// The firmware lets the controller interrupt it again.
    pub fn interrupts() {
        CONTROL.fetch_or(1, Relaxed);
    }
    /// The controller that stands still may reach memory again.
    pub fn reaches_memory() {
        let address = owner().expect("claimed").address;
        let command = Pci.read_u32(address, COMMAND).unwrap_or(0) as u16;
        let _ = Pci.write_u16(address, COMMAND, command | BUS_MASTER);
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum State {
    /// The controller is reset; bus mastering is off.
    Reset,
    Run,
    Stop,
    Off,
}
struct Live {
    controller: controller::Controller<Memory>,
    route: Route,
    domain: iommu::Domain<'static>,
    /// Never given back: the pages stay with the device until the computer restarts.
    _grants: [device::DmaGrant; 2],
    state: State,
    queue: Queue,
    present: u32,
}
static mut LEASE: MaybeUninit<device::DeviceLease> = MaybeUninit::uninit();
static mut LIVE: Option<Live> = None;
// 0: unattempted, 1: staging, 2: published; one attempt, under the existing kernel exclusion.
static STARTED: AtomicU8 = AtomicU8::new(0);

fn live() -> Option<&'static mut Live> {
    if STARTED.load(Ordering::Acquire) != 2 {
        return None;
    }
    // SAFETY: One processor uses this with interrupts off: M2 before M3 starts, and then the
    // tick and calls 0x85 and 0x96 with KERNEL held. No caller keeps the reference or nests another.
    unsafe { (*ptr::addr_of_mut!(LIVE)).as_mut() }
}

impl Live {
    fn stop(&mut self, now: u64) {
        self.queue.lose();
        self.controller.begin_stop(now);
        self.state = State::Stop;
    }
    /// The last step, also when the controller does not answer. The pages stay reserved.
    fn close(&mut self) {
        let _ = self.route.set_bus_mastering(&mut Pci, false);
        let _ = self.domain.deny();
        self.state = State::Off;
        RESETTING.store(false, Ordering::Release);
        serial::write(b"USB:OFF\n");
    }
    fn step(&mut self, now: u64) -> Result<bool, Error> {
        if self.state == State::Reset && self.controller.prepared() {
            RESETTING.store(false, Ordering::Release);
            if taken_back() {
                return Err(Error::Ports);
            }
            if self.route.unchanged(&mut Pci) != Ok(true) {
                return Err(Error::Bridge);
            }
            #[cfg(feature = "nvme-disk")]
            if !super::ports::hold(None, &mut Pci) {
                return Err(Error::Ports);
            }
            if self.domain.allow().is_err() || !self.domain.translation_enabled() {
                return Err(Error::Isolation);
            }
            self.route
                .set_bus_mastering(&mut Pci, true)
                .map_err(|_| Error::Pci)?;
            self.state = State::Run;
        }
        // One line in a tick is enough: the serial port is slow.
        match self.controller.poll(now).map_err(|_| Error::Driver)? {
            None => return Ok(false),
            Some(Event::Input { changes, key, .. }) => {
                self.queue.change(changes, key);
                return Ok(true);
            }
            Some(Event::Ready(_)) => {
                self.present += 1;
                serial::write(b"USB:READY\n");
            }
            Some(Event::Removed(_)) => {
                serial::write(b"USB:REMOVED\n");
                self.present = self.present.checked_sub(1).ok_or(Error::Driver)?;
                if self.present == 0 {
                    // Queued changes no longer prove that an input device is available.
                    self.queue.lose();
                    // Only the test image treats the last removal as controller failure.
                    #[cfg(feature = "session-xhci-hid")]
                    return Err(Error::Driver);
                }
            }
            Some(Event::Refused { reason, .. }) => serial::hex(b"USB:REFUSED:", reason as u64),
        }
        Ok(false)
    }
}

/// Some work for the controller, from the timer; `now` in milliseconds. It waits for nothing,
/// except once, for a short time, for the IOMMU when the controller goes off.
pub(super) fn tick(now: u64) {
    let Some(live) = live() else { return };
    match live.state {
        State::Reset | State::Run => {
            #[cfg(feature = "nvme-disk")]
            let lost = super::ports::lost();
            #[cfg(not(feature = "nvme-disk"))]
            let lost = taken_back();
            let result = match live.domain.fault() {
                _ if lost => Err(Error::Ports),
                Ok(None) => {
                    (0..STEPS).try_fold(
                        true,
                        |more, _| if more { live.step(now) } else { Ok(false) },
                    )
                }
                _ => Err(Error::Isolation),
            };
            // shortcut: USB stays off until a restart after a fault of the controller; start
            // it again here if real controllers show that this happens.
            if let Err(error) = result {
                serial::hex(b"USB:STOPPED:", error as u64);
                #[cfg(feature = "usb-input")]
                support(0);
                if error == Error::Ports {
                    // Another device can use its number now, so its pages close before it stops.
                    // `close` does it again when this fails.
                    let _ = live.domain.deny();
                }
                live.stop(now);
            }
        }
        State::Stop => {
            if live.controller.poll_stop(now) != Ok(false) {
                live.close();
            }
        }
        State::Off => {}
    }
}
/// For the trial of the disk: a page that only USB may read and write, by its number.
#[cfg(feature = "native-nvme-probe")]
pub(super) fn own_page() -> Option<u64> {
    let live = live()?;
    let pages = (0..).map_while(|page| live.domain.iova(1, page).ok());
    pages.last()
}
/// The next change of input.
#[cfg(all(feature = "usb-input", not(feature = "native-nvme-probe")))]
pub(super) fn next() -> Option<[u8; 4]> {
    live()?.queue.pop()
}
/// Another program reads the input from now on: it gets nothing that was for the last one.
#[cfg(all(feature = "usb-input", not(feature = "native-nvme-probe")))]
pub(super) fn forget() {
    if let Some(live) = live() {
        live.queue.lose();
    }
}
/// The driver, for the call of the key service (`m3/security_key.rs`).
#[cfg(feature = "security-key")]
pub(super) fn keys() -> Option<&'static mut controller::Controller<impl controller::Access>> {
    live()
        .filter(|live| live.state == State::Run)
        .map(|live| &mut live.controller)
}
/// Whether the contained controller is still being reset.
#[cfg(feature = "usb-input")]
pub(super) fn starting() -> bool {
    live().is_some_and(|live| live.state == State::Reset)
}
/// Whether the contained controller works.
#[cfg(feature = "usb-input")]
pub(super) fn running() -> bool {
    live().is_some_and(|live| matches!(live.state, State::Run))
}
/// Whether the contained controller has yet to stop.
#[cfg(feature = "native-nvme-probe")]
pub(super) fn stopping() -> bool {
    live().is_some_and(|live| live.state == State::Stop)
}
#[cfg(feature = "usb-input")]
pub(super) fn input_ready() -> bool {
    live().is_some_and(|live| live.state == State::Run && live.present != 0)
}
/// Why there is no USB: the number of the last `USB:SUPPORT` line (#1854).
#[cfg(feature = "usb-input")]
static SUPPORT: AtomicU8 = AtomicU8::new(NOT_SAID);
#[cfg(feature = "usb-input")]
const NOT_SAID: u8 = u8::MAX;
#[cfg(feature = "usb-input")]
fn support(code: u8) {
    SUPPORT.store(code, Ordering::Relaxed);
    serial::write(b"USB:SUPPORT:U");
    if code >= 10 {
        serial::write(b"1");
    }
    serial::write(&[b'0' + code % 10, b'\n']);
}
/// Why USB gives no input now: that number, or 12 when USB starts or works and nothing
/// usable is connected.
#[cfg(feature = "usb-input")]
pub(super) fn missing() -> u8 {
    off().unwrap_or(12)
}
/// Why USB is off for good, as the same number. It never starts again without a restart.
#[cfg(feature = "usb-input")]
pub(super) fn off() -> Option<u8> {
    Some(SUPPORT.load(Ordering::Relaxed)).filter(|code| *code != NOT_SAID)
}
/// Before the computer turns off or restarts: the controller stops, at most 1 s, and then loses
/// its access to memory, also when it did not stop. After a failure of the kernel only that last
/// step remains: the failure can come from this driver.
#[cfg(all(
    feature = "usb-input",
    any(not(feature = "native-nvme-probe"), feature = "native-hda-beside")
))]
pub(super) fn quiet() {
    let Some(live) = live() else { return };
    #[cfg(feature = "automatic-reset")]
    let failed = super::session::resetting();
    #[cfg(not(feature = "automatic-reset"))]
    let failed = false;
    if live.state == State::Run && !failed {
        if let Some(clock) = super::clock::Clock::calibrate() {
            live.stop(clock.now());
            while live.controller.poll_stop(clock.now()) == Ok(false) {
                core::hint::spin_loop();
            }
        }
    }
    let _ = live.route.set_bus_mastering(&mut Pci, false);
}

/// Prepares the first controller that an IOMMU contains, with bus mastering still off. No
/// controller may reach memory after this, whatever went wrong. Firmware that did not give one
/// away can turn that on again; there is no protection against that.
fn start(
    discovery: &Discovery,
    last_bus: u8,
    disk: Option<iommu::Place>,
    map: &MemoryMap,
    frames: &mut Frames<FRAME_COUNT>,
    paging: &mut paging::Paging,
    event_page: Option<u64>,
) -> Result<(), Error> {
    if STARTED
        .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Err(Error::Memory);
    }
    let prepared = prepare(discovery, last_bus, disk, map, frames, paging, event_page);
    let off = controllers_off(None);
    #[cfg(all(feature = "usb-kept-off", feature = "nvme-disk"))]
    if off.is_err() {
        super::ports::usb_not_off();
    }
    prepared?;
    if let Err(error) = off {
        // SAFETY: This is the sole startup attempt, before M3. Phase 1 keeps the
        // fully staged value inaccessible through `live`; drop it as on a failed local result.
        unsafe { *ptr::addr_of_mut!(LIVE) = None };
        return Err(error);
    }
    RESETTING.store(true, Ordering::Release);
    STARTED.store(2, Ordering::Release);
    Ok(())
}

/// Opens the registers of this controller, takes it from the firmware and stops it. It is then
/// halted, with bus mastering off. `discover` has just found it. `memory` has its size and is the
/// caller's own, because a second table of pages does not fit on the stack.
#[inline(never)]
fn claim(
    discovery: &Discovery,
    map: &MemoryMap,
    frames: &mut Frames<FRAME_COUNT>,
    paging: &mut paging::Paging,
    route: &Route,
    found: &nieuw_os_xhci::Discovery,
    memory: &mut Memory,
) -> Result<(), Error> {
    let (address, bar) = (found.address(), found.bar0());
    // The device or the firmware names the address, and the driver writes there: not to
    // memory or the platform, not to an IOMMU or PCI configuration space, and not to
    // another PCI device.
    if bar.size() > paging::XHCI_BYTES
        || !boot_protocol::registers::free(map, bar.base(), bar.size())
        || discovery.names(bar.base(), bar.size())
    {
        return Err(Error::Registers);
    }
    // `discover` has turned the memory decoding of the controller off.
    let registers = Registers {
        base: bar.base(),
        size: bar.size(),
    };
    route
        .passes_on(&mut Pci, registers)
        .and_then(|()| route.open_bridges(&mut Pci))
        .map_err(|error| match error {
            RouteError::Place => Error::Registers,
            RouteError::Config(_) => Error::Pci,
            _ => Error::Bridge,
        })?;
    // The window is for one controller, and it stays mapped.
    // A size is a power of two, and the base a multiple of it.
    let window = bar.base() | u64::from(bar.size().trailing_zeros());
    match MAPPED.load(Ordering::Acquire) {
        0 => {
            for offset in (0..bar.size()).step_by(PAGE as usize) {
                paging
                    .map_native_device(frames, paging::XHCI_MMIO + offset, bar.base() + offset)
                    .map_err(|_| Error::Registers)?;
            }
            MAPPED.store(window, Ordering::Release);
        }
        mapped if mapped == window => {}
        _ => return Err(Error::Registers),
    }
    // The others are of no use, so they need not wait for the hand-over of this one.
    controllers_off(Some(address))?;
    // Until the firmware gives the controller away, it can need its access to memory.
    let command = Pci.read_u32(address, COMMAND).map_err(|_| Error::Pci)? as u16;
    set_command(address, MEMORY | INT_DISABLE | command & BUS_MASTER)?;
    let takeover = take_over(memory)?;
    set_command(address, MEMORY | INT_DISABLE)?;
    route
        .set_bus_mastering(&mut Pci, false)
        .map_err(|_| Error::Pci)?;
    mask_pci_interrupts(address)?;
    // SAFETY: One processor with interrupts off, before M3; no reference from `owner` is kept.
    unsafe {
        *ptr::addr_of_mut!(OWNER) = Some(Owner {
            address,
            bytes: bar.size(),
            takeover,
        });
    }
    Ok(())
}

/// The controller that `claim` took last.
struct Owner {
    address: PciAddress,
    bytes: u64,
    takeover: Takeover,
}
impl Owner {
    /// The controller has no access to memory.
    fn silent(&self) -> bool {
        Pci.read_u32(self.address, COMMAND)
            .is_ok_and(|command| command & u32::from(BUS_MASTER) == 0)
    }
}
static mut OWNER: Option<Owner> = None;
/// The address of the registers behind the window, and the power of two of their size.
static MAPPED: AtomicU64 = AtomicU64::new(0);
/// The controller has an entry of its own in the unit, or had one: it is then denied.
static CONTAINED: AtomicBool = AtomicBool::new(false);
/// The trial installation and one start to try the desktop never start USB: the kernel takes the
/// controller from the firmware, stops it and leaves it like that, with or without a disk.
const KEPT_OFF: bool = cfg!(feature = "usb-kept-off");
/// The controller that the kernel keeps off stands still. This gives no right to the disk: it only
/// closes it. So it says nothing about memory that is reserved for the controller, as `rely` does.
static WATCHED: AtomicBool = AtomicBool::new(false);

/// The controller that the kernel keeps off moves again, or the firmware has it again.
fn moves_again() -> bool {
    WATCHED.load(Ordering::Acquire)
        && !owner().is_some_and(|owner| {
            let memory = Memory::new(owner.bytes);
            owner.silent()
                && owner.takeover.stands_still(&memory)
                && !owner.takeover.back_at_firmware(&memory)
        })
}

/// USB was taken from the firmware, stands still and reaches no memory, and the kernel watches that.
#[cfg(feature = "trial-computer")]
pub(super) fn kept_off() -> bool {
    WATCHED.load(Ordering::Acquire) && !moves_again()
}

fn owner() -> Option<&'static Owner> {
    // SAFETY: Only `claim` writes it, before M3, and then nobody holds a reference.
    unsafe { (*ptr::addr_of!(OWNER)).as_ref() }
}

/// Whether the disk or USB has its entry because the firmware gave the USB controller away.
static RELEASE: AtomicU8 = AtomicU8::new(0);
const RELIED: u8 = 1;
const TAKEN_BACK: u8 = 2;

/// From now on the disk or USB relies on what `released` says. A controller that the firmware took
/// back stays so.
fn rely() {
    let _ = RELEASE.compare_exchange(0, RELIED, Ordering::AcqRel, Ordering::Acquire);
}

/// Firmware often reserves memory for the USB controller, for the keyboard before the system
/// starts, and the disk is behind the same unit. That memory is mapped for nobody. So before the
/// unit is used, the kernel takes the controller over and stops it, also when USB then stays off.
/// Only for a controller that is built into an Intel computer; else the disk stays closed.
#[cfg(feature = "nvme-disk")]
#[inline(never)]
pub(super) fn release(
    discovery: &Discovery,
    disk: &iommu::Place,
    map: &MemoryMap,
    frames: &mut Frames<FRAME_COUNT>,
    paging: &mut paging::Paging,
) {
    let Some(function) = discovery.reserved_beside(disk.root, disk.bridged) else {
        return;
    };
    let taken = take(discovery, function, true, map, frames, paging);
    match taken {
        Ok(()) => serial::write(b"USB:RELEASED\n"),
        Err(error) => {
            let _ = RELEASE.compare_exchange(RELIED, 0, Ordering::AcqRel, Ordering::Acquire);
            serial::hex(b"USB:NOT_RELEASED:", error as u64);
        }
    }
}

/// Takes this controller of bus 0 from the firmware and stops it. `needed`: the disk relies on it.
#[cfg(feature = "nvme-disk")]
#[inline(never)]
pub(super) fn take(
    discovery: &Discovery,
    function: [u8; 2],
    needed: bool,
    map: &MemoryMap,
    frames: &mut Frames<FRAME_COUNT>,
    paging: &mut paging::Paging,
) -> Result<(), Error> {
    let address = PciAddress {
        segment: 0,
        bus: 0,
        device: function[0],
        function: function[1],
    };
    let route = route(address, super::pci_root().last_bus)?;
    if needed && (processor() != boot_protocol::dmar::INTEL || !built_in(&route)) {
        return Err(Error::Reserved);
    }
    let found = nieuw_os_xhci::discover(Pci, |place| place == address).map_err(|_| Error::Pci)?;
    let mut memory = Memory::new(found.bar0().size());
    claim(discovery, map, frames, paging, &route, &found, &mut memory)?;
    if !needed {
        return Ok(());
    }
    rely();
    released().map(|_| ()).ok_or(Error::Firmware)
}

/// The controller is being reset. Some controllers answer nothing then, or must not be asked.
static RESETTING: AtomicBool = AtomicBool::new(false);
#[cfg(feature = "native-nvme-probe")]
pub(super) fn resetting() -> bool {
    RESETTING.load(Ordering::Acquire)
}

/// The controller that `claim` took, when the firmware still has no part in it, and it stands
/// still without access to memory or is contained. This asks the controller itself each time.
/// While it is reset, its bus mastering is off, and that alone counts: `Live::step` asks the rest
/// before the controller gets its entry.
pub(super) fn released() -> Option<[u8; 2]> {
    if RELEASE.load(Ordering::Acquire) != RELIED {
        return None;
    }
    let owner = owner()?;
    let memory = Memory::new(owner.bytes);
    let holds = if RESETTING.load(Ordering::Acquire) {
        owner.silent()
    } else {
        owner.takeover.given_away(&memory)
            && (CONTAINED.load(Ordering::Acquire)
                || owner.takeover.stands_still(&memory) && owner.silent())
    };
    holds.then_some([owner.address.device, owner.address.function])
}

/// The firmware took the controller back, or it moves on its own, while the disk or USB relied on
/// it. For good: both close.
pub(super) fn taken_back() -> bool {
    let state = RELEASE.load(Ordering::Acquire);
    if state == RELIED && released().is_none() || state != TAKEN_BACK && moves_again() {
        RELEASE.store(TAKEN_BACK, Ordering::Release);
        serial::write(b"USB:TAKEN_BACK\n");
        // During a reset only the bus mastering counted, and these must not be asked.
        if let Some(owner) = owner().filter(|_| !RESETTING.load(Ordering::Acquire)) {
            let [holder, interrupts, status] = owner.takeover.report(&Memory::new(owner.bytes));
            serial::hex(b"USB:FIRMWARE:OWNER:", holder.into());
            serial::hex(b"USB:FIRMWARE:INTERRUPTS:", interrupts.into());
            serial::hex(b"USB:FIRMWARE:STATUS:", status.into());
        }
    }
    RELEASE.load(Ordering::Acquire) == TAKEN_BACK
}

/// `event_page` replaces the address of the page that the controller writes first, for the
/// tests of the containment.
fn prepare(
    discovery: &Discovery,
    last_bus: u8,
    disk: Option<iommu::Place>,
    map: &MemoryMap,
    frames: &mut Frames<FRAME_COUNT>,
    paging: &mut paging::Paging,
    event_page: Option<u64>,
) -> Result<(), Error> {
    // Why the first controller that was found has no containment.
    let mut refusal = None;
    let found = nieuw_os_xhci::discover(Pci, |address| {
        let result = route(address, last_bus).and_then(|route| match owner() {
            // The window belongs to the controller that `release` took.
            Some(owner) if owner.address != address => Err(Error::Registers),
            _ if KEPT_OFF => Ok(()),
            _ => containment(discovery, disk, &route),
        });
        refusal = refusal.or(result.err());
        result.is_ok()
    })
    .map_err(|error| match error {
        nieuw_os_xhci::Error::NotFound => refusal.unwrap_or(Error::None),
        _ => Error::Pci,
    })?;
    let (address, bar) = (found.address(), found.bar0());
    let route = route(address, last_bus)?;
    let mut memory = Memory::new(bar.size());
    claim(discovery, map, frames, paging, &route, &found, &mut memory)?;
    if KEPT_OFF {
        // From now on the disk closes when the firmware takes the controller back.
        WATCHED.store(true, Ordering::Release);
        serial::write(b"USB:KEPT_OFF\n");
        return Err(Error::Disk);
    }
    // While `discover` looked, the registers did not answer, so this asks again only now.
    containment(discovery, disk, &route)?;
    // Memory is reserved for this controller, and nothing shows that the firmware left it.
    if address.bus == 0 && discovery.reserves_for([address.device, address.function]) {
        if taken_back() || !owner().is_some_and(|owner| owner.takeover.given_away(&memory)) {
            return Err(Error::Firmware);
        }
        rely();
    }
    let pages = controller::pages_needed(&memory).map_err(|_| Error::Driver)?;
    if pages > device::MAX_DMA_PAGES {
        return Err(Error::TooManyPages);
    }
    serial::hex(b"USB:PAGES:", pages as u64);

    let mut bars = [device::PciBar::NONE; 6];
    bars[0] = device::PciBar::new(bar.base(), bar.size(), true).map_err(|_| Error::Registers)?;
    let id = Pci.read_u32(address, 0).map_err(|_| Error::Pci)?;
    let (vendor, product) = (id as u16, (id >> 16) as u16);
    let function = device::PciFunction::from_kernel_probe(device::KernelPciSnapshot {
        address: device::PciAddress::new(0, address.bus, address.device, address.function)
            .map_err(|_| Error::Pci)?,
        vendor_id: vendor,
        device_id: product,
        class: 0x0c,
        subclass: 3,
        programming_interface: 0x30,
        generation: 1,
        bars,
    })
    .map_err(|_| Error::Pci)?;
    let driver = device::DriverId::new(0x4e4f_0004).map_err(|_| Error::Memory)?;
    let mut lease = device::LeaseRegistry::<1>::new()
        .lease(
            function,
            device::DriverMatch::new(driver, vendor, product, 0x0c, 3, 0x30),
        )
        .map_err(|_| Error::Memory)?;
    lease.authorize(driver, 1).map_err(|_| Error::Memory)?;
    lease.begin_initialization().map_err(|_| Error::Memory)?;
    let writes = (0..pages).filter(|page| written(*page)).count();
    let mut grant = |pages: usize, direction| {
        lease
            .allocate_dma(
                frames,
                pages * PAGE as usize,
                direction,
                paging::zero_dynamic,
            )
            .map_err(|_| Error::Memory)
    };
    // The controller also reads what it wrote: its contexts and scratchpads.
    let grants = [
        grant(pages - writes, device::DmaDirection::DeviceReads)?,
        grant(writes, device::DmaDirection::DeviceReadsWrites)?,
    ];
    // SAFETY: STARTED admits this once, before M3; the slot is never written or moved again.
    let lease = unsafe { (*ptr::addr_of_mut!(LEASE)).write(lease) };
    #[cfg(feature = "nvme-disk")]
    if disk
        .is_some_and(|disk| super::ports::lost() || disk.bridged && !super::ports::rely(&mut Pci))
    {
        return Err(Error::Disk);
    }
    let domain = iommu::establish(
        discovery,
        frames,
        paging,
        lease,
        route.bridges(),
        &[&grants[0], &grants[1]],
    )?;
    CONTAINED.store(true, Ordering::Release);
    let mut next = [(0, 0); 2];
    for (index, next) in next.iter_mut().enumerate() {
        let physical = lease
            .dma_range(&grants[index])
            .map_err(|_| Error::Memory)?
            .start;
        let seen = domain.iova(index, 0).map_err(|_| Error::Isolation)?;
        *next = ((physical / PAGE) as u32, (seen / PAGE) as u32);
    }
    for (page, place) in memory.place[..pages].iter_mut().enumerate() {
        let next = &mut next[usize::from(written(page))];
        *place = *next;
        *next = (next.0 + 1, next.1 + 1);
    }
    if let Some(address) = event_page {
        let first = (0..pages).find(|page| written(*page)).unwrap_or(0);
        memory.place[first].1 = (address / PAGE) as u32;
    }
    memory.pages = pages;
    paging.audit(frames);
    begin(memory, route, domain, grants)
}

/// Its own frame: this holds the controller twice, 10 KiB each, and what `prepare` calls before
/// needs that room on the stack of 32 KiB.
#[inline(never)]
fn begin(
    memory: Memory,
    route: Route,
    domain: iommu::Domain<'static>,
    grants: [device::DmaGrant; 2],
) -> Result<(), Error> {
    let controller = controller::Controller::start(memory, 1, 0)?;
    // SAFETY: The one startup attempt runs before M3 with interrupts off. Staging
    // in the existing static avoids large Live return copies; phase 2 publishes only
    // after controllers_off succeeds, and `live` cannot expose this phase-1 value.
    unsafe {
        *ptr::addr_of_mut!(LIVE) = Some(Live {
            controller,
            route,
            domain,
            _grants: grants,
            state: State::Reset,
            queue: Queue::NEW,
            present: 0,
        });
    }
    Ok(())
}

/// USB for the desktop. Without it, the computer starts as before. `disk`: the kernel is
/// about to use an NVMe disk.
#[cfg(feature = "usb-input")]
pub(super) fn start_session(
    discovery: &Discovery,
    disk: Option<iommu::Place>,
    map: &MemoryMap,
    frames: &mut Frames<FRAME_COUNT>,
    paging: &mut paging::Paging,
) {
    match start(
        discovery,
        super::pci_root().last_bus,
        disk,
        map,
        frames,
        paging,
        None,
    ) {
        Ok(()) => serial::write(b"USB:STARTED\n"),
        Err(error) => {
            serial::hex(b"USB:UNAVAILABLE:", error as u64);
            support(match error {
                Error::Table if iommu::absent(discovery) => 1,
                Error::Table
                | Error::Width
                | Error::Structure
                | Error::Unit
                | Error::UnitRegisters
                | Error::Special => 2,
                Error::Picture => 3,
                Error::Reserved | Error::Protected => 4,
                Error::Hardware => 5,
                Error::InUse => 6,
                Error::Firmware => 7,
                Error::Bridge => 8,
                Error::None => 9,
                Error::Disk => 10,
                Error::Registers => 11,
                _ => 0,
            });
        }
    }
}

#[cfg(not(any(feature = "usb-input", feature = "native-nvme-look")))]
pub(super) use probe::run;
/// The test image: it shows every change on the serial line until Escape is released.
#[cfg(not(any(feature = "usb-input", feature = "native-nvme-look")))]
mod probe {
    use super::*;
    use kernel_core::Owner;

    /// QEMU's `edu`, which writes to any address on request: another device behind the same
    /// unit as the controller.
    struct Neighbour;
    impl Neighbour {
        const REGISTERS: u64 = paging::IOMMU_MMIO + paging::IOMMU_BYTES;
        fn find(frames: &mut Frames<FRAME_COUNT>, paging: &mut paging::Paging) -> Option<Self> {
            let mut place = None;
            pci_core::inventory(&mut Pci, |found| {
                if (found.vendor, found.device) == (0x1234, 0x11e8) {
                    place = Some(found.address);
                }
            })
            .expect("PCI scan");
            let bar = u64::from(Pci.read_u32(place?, 0x10).expect("BAR") & !15);
            paging
                .map_native_device(frames, Self::REGISTERS, bar)
                .expect("registers of the neighbour");
            set_command(place?, MEMORY | BUS_MASTER | INT_DISABLE).expect("neighbour");
            Some(Self)
        }
        /// Writes eight zero bytes to `address`, or tries to.
        fn write_to(&self, address: u64) {
            let register = |offset: u64| (Self::REGISTERS + offset) as *mut u64;
            for (offset, value) in [(0x80, 0x4_0000), (0x88, address), (0x90, 8), (0x98, 3)] {
                // SAFETY: Aligned registers in the page that `find` mapped; no other user.
                unsafe { register(offset).write_volatile(value) }
            }
            // SAFETY: As above.
            while unsafe { register(0x98).read_volatile() } & 1 != 0 {
                spin_loop();
            }
        }
    }

    fn fill(page: u64) {
        paging::physical(page, |bytes| {
            // SAFETY: The caller has this page for itself; this is exactly its length.
            unsafe { ptr::write_bytes(bytes, 0xa5, PAGE as usize) }
        });
    }
    fn intact(page: u64) -> bool {
        paging::physical_read(page, |bytes| {
            // SAFETY: Reads exactly this page.
            (0..PAGE as usize).all(|index| unsafe { bytes.add(index).read_volatile() } == 0xa5)
        })
    }

    /// How many USB controllers may reach memory; `all` first lets every one.
    fn controllers_on(all: bool) -> usize {
        let mut on = 0;
        pci_core::inventory(&mut Pci, |found| {
            if nieuw_os_xhci::is_controller(&found) {
                if all {
                    set_command(found.address, MEMORY | INT_DISABLE | BUS_MASTER).expect("command");
                }
                on += usize::from(bus_mastering(found.address));
            }
        })
        .expect("PCI scan");
        on
    }
    fn bus_mastering(address: PciAddress) -> bool {
        Pci.read_u32(address, COMMAND)
            .is_ok_and(|command| command & u32::from(BUS_MASTER) != 0)
    }

    /// The driver refuses the registers of a controller over the interrupt controller, over
    /// PCI configuration space and over another device, before it maps or writes them.
    #[cfg(not(feature = "test-xhci-no-dmar"))]
    fn registers_elsewhere(
        discovery: &Discovery,
        map: &MemoryMap,
        frames: &mut Frames<FRAME_COUNT>,
        paging: &mut paging::Paging,
    ) {
        let mut controllers = [None; 2];
        let mut other = 0;
        pci_core::inventory(&mut Pci, |found| {
            if nieuw_os_xhci::is_controller(&found) {
                let free = controllers.iter_mut().find(|place| place.is_none());
                *free.expect("two controllers") = Some(found.address);
            } else if found.class != 6 {
                for register in (0x10..0x28).step_by(4) {
                    let bar = Pci.read_u32(found.address, register).expect("BAR");
                    // Memory below 4 GiB, and not the upper half of a wide address.
                    if bar & 7 == 0 && bar >= 0x8000_0000 {
                        other = bar;
                    }
                }
            }
        })
        .expect("PCI scan");
        assert_ne!(other, 0, "no other device with registers");
        let configuration = discovery.mcfg[0].base;
        let mut refused = false;
        for place in [0xfee0_0000, configuration, other.into()] {
            let mut before = [[0; 2]; 2];
            for (address, before) in controllers.iter().flatten().zip(&mut before) {
                set_command(*address, INT_DISABLE).expect("command");
                for (index, register) in [0x10, 0x14].into_iter().enumerate() {
                    before[index] = Pci.read_u32(*address, register).expect("BAR");
                    Pci.write_u32(*address, register, (place >> (32 * index)) as u32)
                        .expect("BAR");
                }
            }
            let result = prepare(
                discovery,
                super::super::pci_root().last_bus,
                None,
                map,
                frames,
                paging,
                None,
            );
            // A bridge that is not used comes first, and one that is used can stop the last.
            let bridge = controllers.iter().flatten().any(|address| address.bus != 0);
            assert!(
                result == Err(Error::Registers) || bridge && result == Err(Error::Bridge),
                "registers at {place:#x}"
            );
            refused |= result == Err(Error::Registers);
            for (address, before) in controllers.iter().flatten().zip(before) {
                for (register, value) in [0x10, 0x14].into_iter().zip(before) {
                    Pci.write_u32(*address, register, value).expect("BAR");
                }
            }
        }
        controllers_on(true);
        if refused {
            serial::write(b"XHCI:REGISTERS:REFUSED\n");
        }
    }

    pub(in crate::m2) fn run(
        discovery: &Discovery,
        map: &MemoryMap,
        frames: &mut Frames<FRAME_COUNT>,
        paging: &mut paging::Paging,
    ) {
        serial::write(b"XHCI:BEGIN\n");
        let guard = frames.allocate(Owner::Kernel, fill).expect("guard page");
        let neighbour = Neighbour::find(frames, paging);
        if let Some(neighbour) = &neighbour {
            // Without translation the same write arrives.
            neighbour.write_to(guard);
            assert!(!intact(guard), "the neighbour does not write");
            fill(guard);
            serial::write(b"XHCI:NEIGHBOUR:WRITES\n");
        }
        let window = iommu::IOVA_BASE..iommu::IOVA_BASE + (device::MAX_DMA_PAGES as u64) * PAGE;
        assert!(
            !window.contains(&guard),
            "the guard must lie outside the window"
        );
        let refused = if cfg!(feature = "test-xhci-dma-fault") {
            Some(guard)
        } else if cfg!(feature = "test-xhci-readonly-fault") {
            // The third page that it only reads, for scratchpads that this one does not ask
            // for: an IOMMU can refuse a page that it already knows without a record.
            Some(iommu::IOVA_BASE + 2 * PAGE)
        } else {
            None
        };
        // As firmware leaves them.
        let controllers = controllers_on(true);
        assert_eq!(controllers, if neighbour.is_some() { 2 } else { 1 });
        #[cfg(not(feature = "test-xhci-no-dmar"))]
        registers_elsewhere(discovery, map, frames, paging);
        let started = start(
            discovery,
            super::super::pci_root().last_bus,
            None,
            map,
            frames,
            paging,
            refused,
        );
        assert_eq!(controllers_on(false), 0, "bus mastering after the start");
        if cfg!(feature = "test-xhci-no-dmar") {
            assert_eq!(started, Err(Error::Table), "DMA without containment");
            paging.audit(frames);
            serial::write(b"XHCI:NO_DMAR:BUS_MASTER_BLOCKED\nXHCI:PASS\n");
            serial::exit(0x10);
        }
        if started == Err(Error::Bridge) {
            paging.audit(frames);
            serial::write(b"XHCI:BRIDGE:BUS_MASTER_BLOCKED\nXHCI:PASS\n");
            serial::exit(0x10);
        }
        if let Err(error) = started {
            serial::hex(b"XHCI:FAIL:START:", error as u64);
            serial::fail(b"XHCI_START");
        }
        serial::write(b"XHCI:PAGING:PASS\nXHCI:DOMAIN:PASS\n");
        let clock = Clock::calibrate().expect("clock");
        let mut shown = false;
        let mut denied = false;
        loop {
            let now = clock.now();
            tick(now);
            // No other call runs while this reference lives.
            let live = live().expect("started");
            let on = bus_mastering(live.route.function());
            assert!(!on || matches!(live.state, State::Run | State::Stop));
            if on && !shown {
                shown = true;
                serial::write(b"XHCI:BUS_MASTER:CONTAINED\n");
            }
            if let (Some(address), false) = (refused, denied) {
                if let Some(fault) = live.domain.fault().expect("fault record") {
                    let pci = live.route.function();
                    let requester = u16::from(pci.bus) << 8
                        | u16::from(pci.device) << 3
                        | u16::from(pci.function);
                    assert_eq!(fault.requester, requester);
                    assert_eq!(fault.address & !(PAGE - 1), address);
                    assert!(fault.denied && fault.write != Some(false));
                    denied = true;
                    serial::write(b"XHCI:DMA_FAULT:WRITE_DENIED\n");
                }
            }
            while let Some(record) = live.queue.pop() {
                serial::hex(b"USB:INPUT:", u32::from_be_bytes(record).into());
                if let (Some(neighbour), [1, 4, 0, 0]) = (&neighbour, record) {
                    neighbour.write_to(guard);
                    assert!(intact(guard), "the neighbour reached memory");
                    assert_eq!(live.domain.fault(), Ok(None), "a fault of the neighbour");
                    serial::write(b"XHCI:NEIGHBOUR:STOPPED\n");
                }
                if record == [1, 0x29, 0, 0] && live.state == State::Run {
                    live.stop(now);
                }
            }
            if live.state == State::Off {
                break;
            }
            spin_loop();
        }
        if refused.is_some() && !denied {
            // The AMD unit of QEMU 11.2 stops a device behind a bridge, but it records the fault
            // with bus 0, which the kernel leaves out. So only the controller and the guard page
            // show that it was stopped.
            let route = &live().expect("started").route;
            assert!(discovery.has_ivrs && root_bridge(route).is_some());
            serial::write(b"XHCI:DMA_FAULT:NOT_RECORDED\n");
        } else {
            assert_eq!(denied, refused.is_some());
        }
        assert!(intact(guard), "the guard page was written");
        paging.audit(frames);
        serial::write(b"XHCI:GUARD:UNCHANGED\nXHCI:QUIESCE:PASS\nXHCI:PAGES:RETAINED\nXHCI:PASS\n");
        serial::exit(0x10)
    }
}
