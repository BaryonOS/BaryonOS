//! USB keyboards and mice: the kernel side of `drivers/xhci`.
//!
//! The driver has no `unsafe` and no right of its own. This file gives it the registers of
//! one controller and two DMA grants: one that the controller only reads and one that it
//! also writes. Without an IOMMU that contains the controller, bus mastering stays off and
//! there is no USB. All work is done by [`tick`], a few steps at a time.
use super::{iommu, paging, FRAME_COUNT};
use crate::serial;
use boot_protocol::acpi::Discovery;
use core::{
    arch::asm,
    mem::MaybeUninit,
    ptr,
    sync::atomic::{fence, AtomicBool, Ordering},
};
use driver_core::PciAddress;
use kernel_core::{device_execution as device, Frames, PAGE};
use nieuw_os_xhci::{
    controller::{self, written, Event},
    input::Queue,
};
use pci_core::{ConfigError, PciConfigAccess};

const COMMAND: u8 = 4;
const MEMORY: u16 = 2;
const BUS_MASTER: u16 = 4;
const INT_DISABLE: u16 = 1 << 10;
/// Calls of the driver in one tick. Each has a bounded amount of work.
const STEPS: usize = 4;

/// Why there is no USB. The number is on the serial line.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Error {
    /// No controller that an IOMMU contains.
    None = 1,
    Pci,
    /// The registers do not fit in the window, or lie over those of the IOMMU.
    Registers,
    /// The controller asks for more memory than one device may have.
    TooManyPages,
    Memory,
    Isolation,
    /// The driver does not support this controller.
    Driver,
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
        self.register(offset).map_or(u32::MAX, |register| {
            // SAFETY: Aligned and inside BAR0, which stays mapped UC/NX for the kernel only.
            unsafe { register.read_volatile() }
        })
    }
    fn write32(&mut self, offset: u64, value: u32) {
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
    address: PciAddress,
    domain: iommu::Domain<'static>,
    /// Never given back: the pages stay with the device until the computer restarts.
    _grants: [device::DmaGrant; 2],
    state: State,
    queue: Queue,
    #[cfg(feature = "session-xhci-hid")]
    present: u32,
}
static mut LEASE: MaybeUninit<device::DeviceLease> = MaybeUninit::uninit();
static mut LIVE: Option<Live> = None;
static STARTED: AtomicBool = AtomicBool::new(false);

fn live() -> Option<&'static mut Live> {
    // SAFETY: One processor uses this with interrupts off: M2 before M3 starts, and then the
    // tick and call 0x85 with KERNEL held. No caller keeps the reference or nests another.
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
        let _ = set_command(self.address, MEMORY | INT_DISABLE);
        let _ = self.domain.deny_all();
        self.state = State::Off;
        serial::write(b"USB:OFF\n");
    }
    fn step(&mut self, now: u64) -> Result<bool, Error> {
        if self.state == State::Reset && self.controller.prepared() {
            if !self.domain.translation_enabled() {
                return Err(Error::Isolation);
            }
            set_command(self.address, MEMORY | INT_DISABLE | BUS_MASTER)?;
            self.state = State::Run;
        }
        // One line in a tick is enough: the serial port is slow.
        match self.controller.poll(now).map_err(|_| Error::Driver)? {
            None => return Ok(false),
            Some(Event::Input { changes, .. }) => {
                self.queue.change(changes);
                return Ok(true);
            }
            Some(Event::Ready(_)) => {
                #[cfg(feature = "session-xhci-hid")]
                {
                    self.present += 1;
                }
                serial::write(b"USB:READY\n");
            }
            Some(Event::Removed(_)) => {
                serial::write(b"USB:REMOVED\n");
                // Only in the test image: no device left stands for a controller that fails.
                #[cfg(feature = "session-xhci-hid")]
                {
                    self.present -= 1;
                    if self.present == 0 {
                        return Err(Error::Driver);
                    }
                }
            }
            Some(Event::Refused { reason, .. }) => serial::hex(b"USB:REFUSED:", reason as u64),
        }
        Ok(false)
    }
}

/// Some work for the controller, from the timer; `now` in milliseconds. Never waits.
pub(super) fn tick(now: u64) {
    let Some(live) = live() else { return };
    match live.state {
        State::Reset | State::Run => {
            let result = match live.domain.fault() {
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
/// The next change of input.
#[cfg(feature = "usb-input")]
pub(super) fn next() -> Option<[u8; 4]> {
    live()?.queue.pop()
}
/// Another program reads the input from now on: it gets nothing that was for the last one.
#[cfg(feature = "usb-input")]
pub(super) fn forget() {
    if let Some(live) = live() {
        live.queue.lose();
    }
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
/// Before the computer turns off or restarts.
#[cfg(feature = "usb-input")]
pub(super) fn quiet() {
    if let Some(live) = live() {
        let _ = set_command(live.address, MEMORY | INT_DISABLE);
    }
}

/// Finds the first controller that an IOMMU contains and prepares it. The other ones may
/// not reach memory. `event_page` replaces the address of the page that the controller
/// writes first, for the tests of the containment.
fn start(
    discovery: &Discovery,
    frames: &mut Frames<FRAME_COUNT>,
    paging: &mut paging::Paging,
    event_page: Option<u64>,
) -> Result<(), Error> {
    if STARTED.swap(true, Ordering::AcqRel) {
        return Err(Error::Memory);
    }
    let unit = |address: PciAddress| {
        if address.segment != 0 || address.bus != 0 {
            return None;
        }
        let (device, function) = (address.device, address.function);
        discovery
            .native_dma_unit(device, function)
            .map(|unit| (unit.register_base, unit.register_bytes))
            .or_else(|| {
                let unit = discovery.native_amd_unit(device, function)?;
                Some((unit.register_base, boot_protocol::ivrs::REGISTER_BYTES))
            })
    };
    let (mut chosen, mut failed) = (false, false);
    let found = nieuw_os_xhci::discover(Pci, |address| {
        let first = !chosen && unit(address).is_some();
        chosen |= first;
        failed |= !first && set_command(address, INT_DISABLE).is_err();
        first
    });
    if failed {
        return Err(Error::Pci);
    }
    let found = found.map_err(|error| match error {
        nieuw_os_xhci::Error::NotFound => Error::None,
        _ => Error::Pci,
    })?;
    let (address, bar) = (found.address(), found.bar0());
    let (base, bytes) = unit(address).ok_or(Error::None)?;
    set_command(address, INT_DISABLE)?;
    mask_pci_interrupts(address)?;
    if bar.size() > paging::XHCI_BYTES
        || bar.base() < base + bytes && base < bar.base() + bar.size()
    {
        return Err(Error::Registers);
    }
    for offset in (0..bar.size()).step_by(PAGE as usize) {
        paging
            .map_native_device(frames, paging::XHCI_MMIO + offset, bar.base() + offset)
            .map_err(|_| Error::Registers)?;
    }
    set_command(address, MEMORY | INT_DISABLE)?;
    let mut memory = Memory {
        bytes: bar.size(),
        pages: 0,
        place: [(0, 0); device::MAX_DMA_PAGES],
    };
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
    let domain = iommu::establish(discovery, frames, paging, lease, &[&grants[0], &grants[1]])
        .map_err(|_| Error::Isolation)?;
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
    let controller = controller::Controller::start(memory, 1, 0).map_err(|_| Error::Driver)?;
    // SAFETY: As for LEASE; `live` has no other caller before M3.
    unsafe {
        *ptr::addr_of_mut!(LIVE) = Some(Live {
            controller,
            address,
            domain,
            _grants: grants,
            state: State::Reset,
            queue: Queue::NEW,
            #[cfg(feature = "session-xhci-hid")]
            present: 0,
        });
    }
    Ok(())
}

/// USB for the desktop. Without it, the computer starts as before.
#[cfg(feature = "usb-input")]
pub(super) fn start_session(
    discovery: &Discovery,
    frames: &mut Frames<FRAME_COUNT>,
    paging: &mut paging::Paging,
) {
    match start(discovery, frames, paging, None) {
        Ok(()) => serial::write(b"USB:STARTED\n"),
        Err(error) => serial::hex(b"USB:UNAVAILABLE:", error as u64),
    }
}

#[cfg(not(feature = "usb-input"))]
pub(super) use probe::run;
/// The test image: it shows every change on the serial line until Escape is released.
#[cfg(not(feature = "usb-input"))]
mod probe {
    use super::*;
    use kernel_core::Owner;

    /// Milliseconds from the timer chip, which counts down 65536 steps at 1193182 Hz. The
    /// caller reads it many times in one round (55 ms); a missed round only delays.
    struct Clock {
        last: u16,
        steps: u64,
    }
    impl Clock {
        fn new() -> Self {
            // SAFETY: The probe owns the timer: no scheduler runs, and it ends in an exit.
            unsafe {
                asm!("out 0x43, al", "xor eax, eax", "out 0x40, al", "out 0x40, al",
                    inout("eax") 0x34 => _, options(nomem, nostack));
            }
            Self { last: 0, steps: 0 }
        }
        fn now(&mut self) -> u64 {
            let count: u16;
            // SAFETY: Latches and reads the counter that `new` started.
            unsafe {
                asm!("xor eax, eax", "out 0x43, al", "in al, 0x40", "mov ah, al", "in al, 0x40",
                    "xchg al, ah", out("ax") count, options(nomem, nostack));
            }
            self.steps += u64::from(self.last.wrapping_sub(count));
            self.last = count;
            self.steps * 1000 / 1_193_182
        }
    }

    fn bus_mastering(address: PciAddress) -> bool {
        Pci.read_u32(address, COMMAND)
            .is_ok_and(|command| command & u32::from(BUS_MASTER) != 0)
    }

    pub(in crate::m2) fn run(
        discovery: &Discovery,
        frames: &mut Frames<FRAME_COUNT>,
        paging: &mut paging::Paging,
    ) {
        serial::write(b"XHCI:BEGIN\n");
        let guard = frames
            .allocate(Owner::Kernel, |page| {
                paging::physical(page, |bytes| {
                    // SAFETY: The allocator's exclusive page, for exactly its length.
                    unsafe { ptr::write_bytes(bytes, 0xa5, PAGE as usize) }
                })
            })
            .expect("guard page");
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
        let started = start(discovery, frames, paging, refused);
        if cfg!(feature = "test-xhci-no-dmar") {
            assert_eq!(started, Err(Error::None), "DMA without containment");
            let mut on = 0;
            pci_core::enumerate(&mut Pci, |found| {
                let xhci =
                    (found.class, found.subclass, found.programming_interface) == (0x0c, 3, 0x30);
                on += u32::from(xhci && bus_mastering(found.address));
            })
            .expect("PCI scan");
            assert_eq!(on, 0, "bus mastering without containment");
            paging.audit(frames);
            serial::write(b"XHCI:NO_DMAR:BUS_MASTER_BLOCKED\nXHCI:PASS\n");
            serial::exit(0x10);
        }
        if let Err(error) = started {
            serial::hex(b"XHCI:FAIL:START:", error as u64);
            serial::fail(b"XHCI_START");
        }
        serial::write(b"XHCI:PAGING:PASS\nXHCI:DOMAIN:PASS\n");
        let mut clock = Clock::new();
        let mut shown = false;
        let mut denied = false;
        loop {
            let now = clock.now();
            tick(now);
            // No other call runs while this reference lives.
            let live = live().expect("started");
            let on = bus_mastering(live.address);
            assert!(!on || matches!(live.state, State::Run | State::Stop));
            if on && !shown {
                shown = true;
                serial::write(b"XHCI:BUS_MASTER:CONTAINED\n");
            }
            if let (Some(address), false) = (refused, denied) {
                if let Some(fault) = live.domain.fault().expect("fault record") {
                    let pci = live.address;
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
                if record == [1, 0x29, 0, 0] && live.state == State::Run {
                    live.stop(now);
                }
            }
            if live.state == State::Off {
                break;
            }
            core::hint::spin_loop();
        }
        assert_eq!(denied, refused.is_some());
        let unchanged = paging::physical_read(guard, |bytes| {
            // SAFETY: Reads exactly the one guard page.
            (0..PAGE as usize).all(|index| unsafe { bytes.add(index).read_volatile() } == 0xa5)
        });
        assert!(unchanged, "the guard page was written");
        paging.audit(frames);
        serial::write(b"XHCI:GUARD:UNCHANGED\nXHCI:QUIESCE:PASS\nXHCI:PAGES:RETAINED\nXHCI:PASS\n");
        serial::exit(0x10)
    }
}
