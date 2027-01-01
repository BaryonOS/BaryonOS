//! The kernel's side of the Intel HD Audio controller on bus 0. Everything that the card says is
//! judged in `drivers/hda`; this file gives it one page of registers, seven pages of memory behind
//! the IOMMU, and the time.
//!
//! No IOMMU, no sound. The card has an entry in the IOMMU only while it may reach memory: it opens
//! before bus mastering goes on and closes after it went off. A fault of the card is not recorded,
//! because the record is shared with other devices.
use super::paging::{self, Paging, HDA_MEMORY, HDA_MMIO};
use super::{clock, iommu, FRAME_COUNT};
use baryon_os_hda::{
    card::{Card, Status},
    Access, Layout,
};
use boot_protocol::{acpi::Discovery, registers, MemoryMap};
use core::{
    mem::MaybeUninit,
    ptr,
    sync::atomic::{fence, AtomicBool, AtomicU16, Ordering},
};
use kernel_core::{device_execution as device, dma_faults::Fault, Frames, PAGE};
use pci_core::{
    bridge::PciPath,
    route::{capability, Registers, Route, RouteError},
    Mechanism1, PciAddress, PciConfigAccess,
};

const CLASS: [u8; 3] = [4, 3, 0];
const BUS_MASTER: u16 = 4;
const EXPRESS: u8 = 0x10;
const NO_SNOOP: u16 = 1 << 11;
/// The one page that the card writes, the answers of the codecs, comes first.
const WRITTEN: usize = 1;
const PAGES: usize = ((HDA_MEMORY.end - HDA_MEMORY.start) / PAGE) as usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// No controller on bus 0.
    Absent,
    /// More than one, and nothing says which of them has the speaker.
    Several,
    /// It cannot be reached, or it does not turn off what it must.
    Route,
    /// The firmware keeps memory for it.
    Reserved,
    /// Its registers touch RAM, firmware or another device.
    Overlap,
    Memory,
    /// Without an IOMMU that keeps it to its own pages.
    Isolation,
    Clock,
}

struct Host {
    route: Route,
    domain: iommu::Domain<'static>,
    clock: clock::Clock,
}
static mut LEASE: MaybeUninit<device::DeviceLease> = MaybeUninit::uninit();
static mut HOST: Option<Host> = None;
/// Too large for the stack of the kernel, beside what the callers keep there.
static mut CARD: MaybeUninit<Card<Window>> = MaybeUninit::uninit();
/// There is one window, so one card for the whole run.
static TAKEN: AtomicBool = AtomicBool::new(false);
/// Function on bus 0 whose registers are mapped and open, or `NONE`. For [`cut`], which can come
/// at any moment.
static PLACE: AtomicU16 = AtomicU16::new(NONE);
const NONE: u16 = u16::MAX;
const STILL_OPEN: &[u8] = b"HDA:STILL_OPEN\n";
/// Beside the function, and also part of `NONE`: the driver is out. Only bus mastering goes off. The
/// IOMMU is left alone: it waits, and its tables can be half written at the moment of a fault.
const CUT: u16 = 1 << 8;

/// A caller keeps the reference for one step only.
fn host() -> Option<&'static mut Host> {
    // SAFETY: One processor uses this with interrupts off, and `cut` does not. No caller nests
    // another or keeps the reference.
    unsafe { (*ptr::addr_of_mut!(HOST)).as_mut() }
}
fn config() -> Mechanism1 {
    // SAFETY: CPL0 on the one CPU that uses PCI configuration space, with IF=0. The value is
    // dropped before the calling function returns. `cut` can come in between, and nothing
    // continues after that.
    unsafe { Mechanism1::new() }
}
const fn at(function: u8) -> PciAddress {
    PciAddress {
        segment: 0,
        bus: 0,
        device: function >> 3,
        function: function & 7,
    }
}

/// What the driver reaches of the card. All of it exists from `open` on.
pub struct Window(());
impl Window {
    fn place(&self) -> PciAddress {
        at(PLACE.load(Ordering::Relaxed) as u8)
    }
    fn register<T>(&self, offset: u64) -> *mut T {
        assert!(offset.is_multiple_of(size_of::<T>() as u64) && offset < PAGE);
        (HDA_MMIO + offset) as *mut T
    }
    fn memory(&self, address: u64) -> *mut u32 {
        let at = address.wrapping_sub(iommu::IOVA_BASE);
        assert!(at.is_multiple_of(4) && at < PAGES as u64 * PAGE);
        (HDA_MEMORY.start + at) as *mut u32
    }
}
// SAFETY for every pointer below: `register` stays in the page of registers that `open` mapped,
// supervisor, uncached and never executable, and `memory` in the seven pages that `open` mapped for
// this card alone. Both are aligned and stay mapped until the restart. There is one `Window` in
// use at a time, on one processor with interrupts off, and no reference is made.
impl Access for Window {
    fn owned(&self, generation: u64) -> bool {
        generation == 1 && PLACE.load(Ordering::Relaxed) & CUT == 0
    }
    fn pci_command(&self) -> u16 {
        // All ones is the answer of a device that is gone.
        config()
            .read_u32(self.place(), 4)
            .map_or(u16::MAX, |value| value as u16)
            | super::hda_probe::stuck()
    }
    fn pci_write_command(&mut self, value: u16) {
        let on = value & BUS_MASTER != 0;
        if on
            && !host().is_some_and(|host| {
                host.domain.allow().is_ok() && host.domain.translation_enabled()
            })
        {
            // The driver reads back that it stayed off.
            return;
        }
        // The caller reads it back.
        let _ = config().write_u16(self.place(), 4, value);
        if on || PLACE.load(Ordering::Relaxed) & CUT != 0 {
            return;
        }
        if let Some(host) = host() {
            // A failure is kept for every device, and `tick` asks for it.
            let _ = host.domain.deny();
        }
    }
    fn read8(&self, offset: u64) -> u8 {
        // SAFETY: See above.
        unsafe { self.register::<u8>(offset).read_volatile() }
    }
    fn read16(&self, offset: u64) -> u16 {
        // SAFETY: See above.
        unsafe { self.register::<u16>(offset).read_volatile() }
    }
    fn read32(&self, offset: u64) -> u32 {
        // SAFETY: See above.
        let value = unsafe { self.register::<u32>(offset).read_volatile() };
        super::hda_probe::read(offset, value)
    }
    fn write8(&mut self, offset: u64, value: u8) {
        // SAFETY: See above.
        unsafe { self.register::<u8>(offset).write_volatile(value) }
    }
    fn write16(&mut self, offset: u64, value: u16) {
        // SAFETY: See above.
        unsafe { self.register::<u16>(offset).write_volatile(value) }
    }
    fn write32(&mut self, offset: u64, value: u32) {
        let value = super::hda_probe::write(offset, value);
        // SAFETY: See above.
        unsafe { self.register::<u32>(offset).write_volatile(value) }
    }
    fn dma_read32(&self, address: u64) -> u32 {
        // SAFETY: See above.
        unsafe { self.memory(address).read_volatile() }
    }
    fn dma_write32(&mut self, address: u64, value: u32) {
        let value = super::hda_probe::command(address, value);
        // SAFETY: See above.
        unsafe { self.memory(address).write_volatile(value) }
    }
    fn barrier(&self) {
        fence(Ordering::SeqCst);
    }
    fn now_us(&self) -> u64 {
        host().map_or(0, |host| host.clock.now_us())
    }
}

/// The card and its place in the computer. After an error or a stop it never starts again.
pub struct Sound {
    card: &'static mut Card<Window>,
    done: bool,
}

/// Finds the card and prepares its memory. Nothing of it runs yet, and it cannot reach memory.
pub fn open(
    discovery: &Discovery,
    frames: &mut Frames<FRAME_COUNT>,
    paging: &mut Paging,
    memory: &MemoryMap,
) -> Result<Sound, Refused> {
    let mut pci = config();
    let (mut found, mut count) = (0, 0);
    pci_core::inventory(&mut pci, |function| {
        let place = function.address;
        if place.bus == 0 && [function.class, function.subclass, function.prog_if] == CLASS {
            (found, count) = (place.device << 3 | place.function, count + 1);
        }
    })
    .map_err(|_| Refused::Route)?;
    match count {
        0 => return Err(Refused::Absent),
        1 => {}
        // shortcut: older computers have a second controller for the screen; try each of them
        // once one of those is to be supported.
        _ => return Err(Refused::Several),
    }
    let place = at(found);
    if discovery.reserves_for([place.device, place.function]) {
        return Err(Refused::Reserved);
    }
    let path = PciPath::new(&[found]).ok_or(Refused::Route)?;
    let route = Route::new(&mut pci, super::pci_root().last_bus, &path, CLASS)
        .map_err(|_| Refused::Route)?;
    // An AMD unit is refused before it is touched: see `Domain::record_nothing`.
    if iommu::absent(discovery) || discovery.has_ivrs {
        return Err(Refused::Isolation);
    }
    if TAKEN.swap(true, Ordering::AcqRel) {
        return Err(Refused::Memory);
    }
    let opened = prepare(&route, &mut pci, discovery, frames, paging, memory);
    if opened.is_err() {
        if route.close(&mut pci).is_err() {
            crate::serial::write(STILL_OPEN);
        }
        PLACE.store(NONE, Ordering::Relaxed);
    }
    opened
}

// Its own frame, which is gone before the sound starts.
#[inline(never)]
fn prepare(
    route: &Route,
    pci: &mut Mechanism1,
    discovery: &Discovery,
    frames: &mut Frames<FRAME_COUNT>,
    paging: &mut Paging,
    memory: &MemoryMap,
) -> Result<Sound, Refused> {
    let free = |place: &Registers| {
        registers::free(memory, place.base, place.size) && !discovery.names(place.base, place.size)
    };
    let registers = route.open(pci, free).map_err(|error| match error {
        RouteError::Place => Refused::Overlap,
        _ => Refused::Route,
    })?;
    snooped(pci, route.function())?;
    let clock = clock::Clock::calibrate().ok_or(Refused::Clock)?;
    paging
        .map_native_device(frames, HDA_MMIO, registers.base)
        .map_err(|_| Refused::Memory)?;
    let domain = memory_for(route, pci, discovery, frames, paging)?;
    let mut pages = [0; PAGES];
    for (at, page) in pages.iter_mut().enumerate() {
        let (grant, first) = if at < WRITTEN { (0, 0) } else { (1, WRITTEN) };
        *page = iommu::IOVA_BASE + at as u64 * PAGE;
        // `Window::memory` counts on this order.
        if domain.iova(grant, at - first) != Ok(*page) {
            return Err(Refused::Isolation);
        }
    }
    let [answers, commands, list, sound @ ..] = pages;
    let layout = Layout::new(PAGE, commands, answers, list, sound).map_err(|_| Refused::Memory)?;
    let function = route.function();
    PLACE.store(
        u16::from(function.device << 3 | function.function),
        Ordering::Relaxed,
    );
    // SAFETY: As in `host`; TAKEN admits this once, so there is no reference to the empty slot.
    unsafe {
        *ptr::addr_of_mut!(HOST) = Some(Host {
            route: *route,
            domain,
            clock,
        });
    }
    // SAFETY: As for LEASE: written once, and `Sound` has the only reference from here on.
    let card = unsafe { (*ptr::addr_of_mut!(CARD)).write(Card::new(Window(()), layout, 1)) };
    Ok(Sound { card, done: false })
}

/// The card must see what the processor wrote, so it may not ask to pass the caches by.
fn snooped(pci: &mut Mechanism1, place: PciAddress) -> Result<(), Refused> {
    let Some(at) = capability(pci, place, EXPRESS).map_err(|_| Refused::Route)? else {
        return Ok(());
    };
    let control = at.checked_add(8).ok_or(Refused::Route)?;
    let found = pci.read_u32(place, control);
    let wanted = found.map_err(|_| Refused::Route)? as u16 & !NO_SNOOP;
    // Only the lower half: a one in the upper half clears a status bit.
    pci.write_u16(place, control, wanted)
        .map_err(|_| Refused::Route)?;
    match pci.read_u32(place, control) {
        Ok(value) if value as u16 & NO_SNOOP == 0 => Ok(()),
        _ => Err(Refused::Route),
    }
}

/// Takes the pages for good, maps them and makes the IOMMU keep the card to them.
fn memory_for(
    route: &Route,
    pci: &mut Mechanism1,
    discovery: &Discovery,
    frames: &mut Frames<FRAME_COUNT>,
    paging: &mut Paging,
) -> Result<iommu::Domain<'static>, Refused> {
    let id = pci
        .read_u32(route.function(), 0)
        .map_err(|_| Refused::Route)?;
    let (lease, grants) = lease(route.function(), id, frames).map_err(|_| Refused::Memory)?;
    // SAFETY: TAKEN admits this once, on one processor with IF=0; the slot is never written or
    // moved again.
    let lease = unsafe { (*ptr::addr_of_mut!(LEASE)).write(lease) };
    let mut window = HDA_MEMORY.step_by(PAGE as usize);
    for grant in &grants {
        let pages = lease.dma_range(grant).map_err(|_| Refused::Memory)?;
        for (page, at) in pages.step_by(PAGE as usize).zip(&mut window) {
            paging.map(frames, at, page, true, false);
        }
    }
    #[cfg(feature = "native-hda-beside")]
    super::hda_probe::use_up(frames);
    let mut domain = iommu::establish(discovery, frames, paging, lease, None, &grants.each_ref())
        .map_err(|_| Refused::Isolation)?;
    if !super::hda_probe::records() {
        domain.record_nothing().map_err(|_| Refused::Isolation)?;
    }
    Ok(domain)
}

fn lease(
    place: PciAddress,
    id: u32,
    frames: &mut Frames<FRAME_COUNT>,
) -> Result<(device::DeviceLease, [device::DmaGrant; 2]), device::Error> {
    let (vendor, product) = (id as u16, (id >> 16) as u16);
    let [class, subclass, interface] = CLASS;
    let function = device::PciFunction::from_kernel_probe(device::KernelPciSnapshot {
        address: device::PciAddress::new(0, place.bus, place.device, place.function)?,
        vendor_id: vendor,
        device_id: product,
        class,
        subclass,
        programming_interface: interface,
        generation: 1,
        // The route opens the registers; this lease is for memory only.
        bars: [device::PciBar::NONE; 6],
    })?;
    let driver = device::DriverId::new(0x4844_4101)?;
    let wanted = device::DriverMatch::new(driver, vendor, product, class, subclass, interface);
    let mut lease = device::LeaseRegistry::<1>::new().lease(function, wanted)?;
    lease.authorize(driver, 1)?;
    lease.begin_initialization()?;
    let mut grant = |pages: usize, direction| {
        lease.allocate_dma(
            frames,
            pages * PAGE as usize,
            direction,
            paging::zero_dynamic,
        )
    };
    let grants = [
        grant(WRITTEN, device::DmaDirection::DeviceWrites)?,
        grant(PAGES - WRITTEN, device::DmaDirection::DeviceReads)?,
    ];
    Ok((lease, grants))
}

impl Sound {
    pub fn card(&mut self) -> &mut Card<Window> {
        self.card
    }
    /// One short step, on every tick of the kernel. None: the sound of this run is over.
    pub fn tick(&mut self) -> Option<Status> {
        if self.done {
            return None;
        }
        let contained = host().is_some_and(|host| host.domain.fault() == Ok(None));
        let status = self.card.tick().ok().filter(|_| contained);
        if status.is_none_or(|status| status == Status::Stopped) && !self.end() {
            return None;
        }
        status
    }
    /// Takes memory and registers away, whatever the card says. False: it did not confirm that.
    fn end(&mut self) -> bool {
        self.done = true;
        baryon_os_hda::cut(&mut Window(()));
        // Only now: until the stream is off, a fault of the kernel must still cut it.
        PLACE.fetch_or(CUT, Ordering::Relaxed);
        let closed = host().is_some_and(|host| {
            let closed = host.route.close(&mut config()).is_ok();
            host.domain.deny().is_ok() && closed
        });
        PLACE.store(NONE, Ordering::Relaxed);
        // SAFETY: As for `Window`; nothing uses the card any more. One that could still reach these
        // pages would only read silence, or write answers that nobody reads.
        unsafe { ptr::write_bytes(HDA_MEMORY.start as *mut u8, 0, PAGES * PAGE as usize) };
        if !closed {
            crate::serial::write(STILL_OPEN);
        }
        closed
    }
}

/// Ends the sound of a computer that stops or restarts now, at any moment and without a wait.
/// Nothing may use the card afterwards.
pub fn cut() {
    if PLACE.fetch_or(CUT, Ordering::Relaxed) & CUT == 0 {
        baryon_os_hda::cut(&mut Window(()));
        super::hda_probe::listen();
    }
}

/// For the trial: as firmware that did not stop the card. Both command rings and the first output
/// stream run, without bus mastering.
pub fn left_running() {
    let mut window = Window(());
    window.write32(8, 1);
    while window.read32(8) & 1 == 0 {
        core::hint::spin_loop();
    }
    let stream = 0x80 + u64::from(window.read16(0) >> 8 & 15) * 0x20;
    for (ring, at) in [(0x4c, 0x48), (0x5c, 0x58)] {
        window.write8(ring, 2);
        window.write16(at, 5);
    }
    window.write8(stream, 2);
    assert!(window.read8(stream) & window.read8(0x4c) & window.read8(0x5c) & 2 != 0);
}
/// For the trial: what the IOMMU recorded of this card.
pub fn recorded() -> Result<Option<Fault>, iommu::Error> {
    host().ok_or(iommu::Error::Status)?.domain.fault()
}
/// For the trial, after a cut: whether the stream or bus mastering is still on.
pub fn runs() -> bool {
    plays() || Window(()).pci_command() & BUS_MASTER != 0
}
/// For the trial: whether the output stream runs.
pub fn plays() -> bool {
    let window = Window(());
    let stream = 0x80 + u64::from(window.read16(0) >> 8 & 15) * 0x20;
    window.read8(stream) & 2 != 0
}
/// For the trial: whether nothing is left of the sound.
pub fn wiped() -> bool {
    HDA_MEMORY.step_by(8).all(|at| {
        // SAFETY: `open` mapped these pages for good, and this is an aligned word of them.
        unsafe { (at as *const u64).read_volatile() == 0 }
    })
}
/// For the trial: whether the IOMMU lets the card reach its pages.
pub fn translated() -> bool {
    host().is_none_or(|host| host.domain.translation_enabled())
}
/// For the trial: whether the card can still reach memory or its registers answer.
pub fn reaches() -> bool {
    translated()
        || host().is_some_and(|host| {
            let command = config().read_u32(host.route.function(), 4);
            command.is_ok_and(|command| command & 6 != 0)
        })
}
