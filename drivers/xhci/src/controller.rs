//! Driver for one xHCI controller, for boot keyboards and boot mice on its USB 2 ports,
//! also behind hubs.
//!
//! It works by polling and no function waits: each step gets the time in milliseconds and
//! has a limit. Section numbers refer to the xHCI specification, revision 1.2c. Every value
//! that the controller or a device supplies is untrusted.
use crate::{ControllerCapabilities, Error as LayoutError, RegisterAccess};
use nieuw_os_usb_core::{
    boot_interface::{Protocol, Speed},
    boot_session::{Changes, CompletionStatus, Lifetime, Session, Token},
    DescriptorIter,
};

mod hub;
mod key;
mod stick;
mod takeover;
use hub::{Hub, HubStep, Place, Way};
#[cfg(feature = "security-key")]
pub use key::{Gone, Packet};
use key::{Key, KEYS, MARKS};
#[cfg(feature = "usb-storage")]
pub use nieuw_os_usb_core::storage::{Gone as StickFault, Size};
#[cfg(feature = "usb-storage")]
pub use stick::StickGone;
use stick::{Stick, StickStep, STICKS};
pub use takeover::{ownership, Takeover};

/// Bytes of one DMA page, which is also the page size of the controller.
pub const PAGE_BYTES: usize = 4096;
/// Devices that can be in use at the same time.
pub const DEVICES: usize = 16;

// The use of the DMA pages. The controller writes EVENTS, DATA, the first page of each
// device, the page for the blocks of a stick and the scratchpad pages, and only reads the others.
const TABLES: usize = 0;
const COMMANDS: usize = 1;
const EVENTS: usize = 2;
const DATA: usize = 3;
const SCRATCHPADS: usize = 4;
const FIRST_DEVICE: usize = 5;
/// With a stick, the page for its blocks comes before it.
const FIRST_SCRATCHPAD: usize = FIRST_DEVICE + 2 * DEVICES + STICKS;
const LAST_DEVICE: usize = FIRST_DEVICE + 2 * DEVICES - 1;

/// Whether the controller writes this page. It only reads the other pages, so the kernel
/// can refuse every write there.
pub const fn written(page: usize) -> bool {
    match page {
        EVENTS | DATA => true,
        FIRST_DEVICE..=LAST_DEVICE => (page - FIRST_DEVICE).is_multiple_of(2),
        _ => page > LAST_DEVICE,
    }
}

const SEGMENT_TABLE: usize = 2048; // in TABLES, behind the device context pointers
const INPUT_CONTEXT: usize = 1024; // in COMMANDS, behind the command ring
const REPORTS: usize = 2048; // in the first page of a device, behind its context
const REPORT_BYTES: usize = 1024;
const RING_BYTES: usize = 1024;
const RING_ENTRIES: usize = RING_BYTES / 16;
const EVENT_ENTRIES: usize = PAGE_BYTES / 16;
const MAX_SCRATCHPADS: usize = PAGE_BYTES / 8;
const MAX_CONFIGURATION: usize = 1024;
const MAX_EXTENDED: usize = 64;
/// Attempts to start one device before it is refused until it is plugged in again.
const ATTEMPTS: u8 = 3;
/// Pages that one poll clears: a poll stays short, also with many scratchpad pages.
const CLEAR_AT_ONCE: usize = 4;

// Limits in milliseconds.
const HALT_LIMIT: u64 = 1_000;
const HALT_TIME: u64 = 16; // 5.4.1.1; until then the status can still be the old one
const RESET_LIMIT: u64 = 10_000;
const COMMAND_LIMIT: u64 = 5_000;
const TRANSFER_LIMIT: u64 = 1_000;
const PORT_RESET_LIMIT: u64 = 1_000;
const DEBOUNCE: u64 = 100; // USB 2.0, 7.1.7.3
const PORT_RESET_TIME: u64 = 10; // USB 2.0, 7.1.7.5; until then the status can be the old one
const RECOVERY: u64 = 10; // USB 2.0, 7.1.7.5 and 9.2.6.3
const RESET_QUIET: u64 = 2; // some controllers answer nothing directly after a reset

// Operational registers (5.4).
const USBCMD: u64 = 0x00;
const USBSTS: u64 = 0x04;
const PAGESIZE: u64 = 0x08;
const CRCR: u64 = 0x18;
const DCBAAP: u64 = 0x30;
const CONFIG: u64 = 0x38;
const PORTSC: u64 = 0x400;
const RING_RUNNING: u32 = 1 << 3; // in CRCR
const RING_ABORT: u64 = 1 << 2;
const RUN: u32 = 1;
const RESET: u32 = 1 << 1;
const HALTED: u32 = 1;
const HOST_ERROR: u32 = 1 << 2;
const NOT_READY: u32 = 1 << 11;
const CONTROLLER_ERROR: u32 = 1 << 12;

// Port status and control (5.4.8).
const CONNECTED: u32 = 1;
const ENABLED: u32 = 1 << 1;
const PORT_RESET: u32 = 1 << 4;
const POWER: u32 = 1 << 9;
const CONNECT_CHANGE: u32 = 1 << 17;
const CHANGES: u32 = 0x7f << 17;
/// Fields that a write must repeat: power, indicators and wake.
const KEEP: u32 = POWER | 3 << 14 | 7 << 25;

// Transfer request blocks (6.4).
const LINK: u32 = 6 << 10;
const ENABLE_SLOT: u32 = 9;
const DISABLE_SLOT: u32 = 10;
const ADDRESS_DEVICE: u32 = 11;
const CONFIGURE_ENDPOINT: u32 = 12;
const EVALUATE_CONTEXT: u32 = 13;
const STOP_ENDPOINT: u32 = 15;
/// A normal transfer with an event on completion and on a short packet.
const INTERRUPT_TRANSFER: u32 = 1 << 10 | 1 << 5 | 1 << 2;
const NO_OPERATION: u32 = 23 << 10;
const SUCCESS: u8 = 1;
const NO_SLOTS: u8 = 9;
const RING_STOPPED: u8 = 24;
const SHORT_PACKET: u8 = 13;

/// Registers and DMA pages of one controller. Every value read is untrusted.
///
/// All offsets are multiples of 4, and each call is one 32-bit access.
pub trait Access {
    /// Length of the mapped registers (BAR0). The driver asks for no offset outside it.
    fn register_bytes(&self) -> u64;
    /// Reads a register.
    fn read32(&self, offset: u64) -> u32;
    /// Writes a register.
    fn write32(&mut self, offset: u64, value: u32);
    /// Number of DMA pages, each of [`PAGE_BYTES`].
    fn pages(&self) -> usize;
    /// Stable address of a page, as the controller sees it. The caller must
    /// keep the backing pages distinct even under address translation.
    fn address(&self, page: usize) -> u64;
    /// Reads from a page.
    fn load32(&self, page: usize, offset: usize) -> u32;
    /// Writes to a page.
    fn store32(&mut self, page: usize, offset: usize, value: u32);
    /// Orders all earlier accesses, to memory and to registers, before all later ones.
    fn barrier(&self);
}

/// Why the controller cannot be used, or not any more.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// The register layout is invalid or not that of an xHCI 1.x controller.
    Layout(LayoutError),
    /// The controller needs something that this driver does not offer.
    Unsupported,
    /// Too few DMA pages, or a page at an address that the controller cannot use.
    Pages,
    /// The controller did not answer within the limit.
    Timeout,
    /// The firmware did not hand over the controller, or it still gets interrupts from it.
    Firmware,
    /// The controller reported a fault, lost events, or its registers are gone.
    Fault,
    /// The controller broke the protocol.
    Protocol,
    /// The driver stopped after an earlier error, or was stopped.
    Stopped,
}

/// Why a device is not used. It is tried again only after it was unplugged.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reason {
    /// A hub behind too many other hubs.
    Hub,
    /// It has no boot keyboard and no boot mouse.
    NoInput,
    /// Its descriptors are invalid or too long.
    Descriptor,
    /// It did not answer correctly, also when tried again.
    Transfer,
    /// The controller has no room or bandwidth for it.
    Resources,
    /// A USB stick, while another one is in use.
    #[cfg(feature = "usb-storage")]
    SecondStick,
    /// A USB stick that is not used, or not any more.
    #[cfg(feature = "usb-storage")]
    Stick(StickFault),
}

/// What [`Controller::poll`] reports.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    /// A keyboard, a mouse, or a device that is both, can be used. A security key alone gives no event.
    Ready(Lifetime),
    /// New input. When a device leaves, this releases everything that was held down.
    Input {
        /// The device.
        device: Lifetime,
        /// What changed.
        changes: Changes,
        /// The device is also a security key, which can type by itself.
        key: bool,
    },
    /// A device that was ready is gone. Everything that it held was released before.
    Removed(Lifetime),
    /// A device on this root port, or behind it, is not used.
    Refused {
        /// Root port, from 1.
        port: u8,
        /// The reason.
        reason: Reason,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Phase {
    Halt,
    Reset,
    Clear,
    Prepared,
    Start,
    Run,
    Failed,
    Stop,
    Stopped,
}

/// A transfer or command ring: one segment that ends in a link to its start.
#[derive(Clone, Copy, Debug)]
struct Ring {
    page: usize,
    offset: u16,
    next: u16,
    cycle: u32,
}
impl Ring {
    const fn new(page: usize, offset: usize) -> Self {
        assert!(offset + RING_BYTES <= PAGE_BYTES);
        assert!(RING_ENTRIES <= u16::MAX as usize);
        Self {
            page,
            offset: offset as u16,
            next: 0,
            cycle: 1,
        }
    }
    fn start<A: Access>(&self, access: &A) -> u64 {
        access.address(self.page) + self.offset as u64
    }
    fn put<A: Access>(
        &self,
        access: &mut A,
        index: usize,
        parameter: u64,
        status: u32,
        control: u32,
    ) -> u64 {
        let at = usize::from(self.offset) + index * 16;
        access.store32(self.page, at, parameter as u32);
        access.store32(self.page, at + 4, (parameter >> 32) as u32);
        access.store32(self.page, at + 8, status);
        // The cycle bit gives the entry to the controller, so it goes last (4.9.2).
        access.barrier();
        access.store32(self.page, at + 12, control | self.cycle);
        access.address(self.page) + at as u64
    }
    /// Goes on at an entry whose address fits in the command ring register. No entry is
    /// used again soon, so a late event of an old one belongs to no new command. Commands
    /// without an effect fill the gap, because an old entry there could look new again.
    fn skip<A: Access>(&mut self, access: &mut A) {
        while !self.next.is_multiple_of(4) {
            self.push(access, 0, 0, NO_OPERATION);
        }
    }
    /// Adds one entry and returns its address.
    ///
    /// The ring cannot overflow: at most three entries are in progress, because the
    /// caller waits for the result of each command and each transfer.
    fn push<A: Access>(&mut self, access: &mut A, parameter: u64, status: u32, kind: u32) -> u64 {
        let address = self.put(access, usize::from(self.next), parameter, status, kind);
        self.next += 1;
        if usize::from(self.next) == RING_ENTRIES - 1 {
            let start = self.start(access);
            self.put(access, usize::from(self.next), start, 0, LINK | 1 << 1);
            self.next = 0;
            self.cycle ^= 1;
        }
        address
    }
}

#[derive(Debug)]
struct Input {
    session: Session,
    /// Device context index of the endpoint (4.5.1).
    endpoint: u8,
    length: u16,
    ring: Ring,
    pending: Option<(u64, Token)>,
}

#[derive(Debug)]
struct Device {
    place: Place,
    way: Way,
    speed: Speed,
    lifetime: Lifetime,
    control: Ring,
    packet: u16,
    /// A keyboard and a mouse; one receiver often has both.
    inputs: [Option<Input>; 2],
    hub: Option<Hub>,
    ready: bool,
    /// It must go: unplugged (`gone`) or faulty.
    leaving: bool,
    gone: bool,
    /// Inputs whose held keys were already released.
    released: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Step {
    Settle,
    Reset,
    Recover,
    Slot,
    Address,
    Addressed,
    Head,
    Packet,
    Header,
    Configuration([u8; 9]),
    Endpoints,
    Configured,
    Report,
    Protocol(usize),
    Stop(usize),
    Disable,
    Hub(HubStep),
    Stick(StickStep),
}

#[derive(Clone, Copy, Debug)]
enum Wait {
    Nothing,
    Command(u64),
    /// The command ring is being stopped.
    Abort,
    Control {
        /// Addresses of the setup, data and status entries; without data, that is 0.
        entries: [u64; 3],
        length: usize,
        left: usize,
    },
}

/// Result of a command or a control transfer.
#[derive(Clone, Copy, Debug)]
struct Done {
    code: u8,
    /// Slot of a command, or length of a transfer.
    value: usize,
}

/// The one device that is being started or removed.
#[derive(Clone, Copy, Debug)]
struct Job {
    place: Place,
    /// Known when a hub told it.
    speed: Option<Speed>,
    /// Value that selects the configuration.
    configuration: u8,
    /// 0 while the device has no slot.
    slot: u8,
    step: Step,
    since: u64,
    wait: Wait,
    done: Option<Done>,
    /// It was unplugged in the meantime.
    lost: bool,
    reason: Reason,
    /// The next attempt is the last, and looks for no security key.
    keyless: bool,
}

/// One controller with its devices.
#[derive(Debug)]
pub struct Controller<A: Access> {
    access: A,
    phase: Phase,
    since: u64,
    caps: ControllerCapabilities,
    context_bytes: usize,
    slots: u8,
    scratchpads: usize,
    /// Pages that are cleared after the reset.
    cleared: usize,
    commands: Ring,
    event: usize,
    event_cycle: u32,
    devices: [Option<Device>; DEVICES],
    /// A key takes the place of the mouse. Not in `Device`: the stack that starts the kernel has no room for it 16 times.
    keys: [Option<Key>; KEYS],
    /// Devices with the form of a security key, also when they are none: what they type is marked.
    marks: [bool; MARKS],
    sticks: [Option<Stick>; STICKS],
    /// Ports to look at, one bit each.
    attention: [u32; 8],
    /// The last port that was looked at, in the order of `choose`.
    last_port: usize,
    /// Failed attempts of each port.
    failures: [u8; 256],
    /// Of the USB 2 ports. Kept, because a search for each port takes too long in a tick.
    ports: Usb2Ports,
    name: u64,
    generation: u64,
    job: Option<Job>,
    refused: Option<Event>,
}

struct Registers<'a, A>(&'a A);
impl<A: Access> RegisterAccess for Registers<'_, A> {
    fn read_u32(&mut self, offset: u64) -> Result<u32, LayoutError> {
        if offset + 4 > self.0.register_bytes() {
            return Err(LayoutError::InvalidRegister);
        }
        Ok(self.0.read32(offset))
    }
}

/// Scratchpad pages that the controller asks for (5.3.4).
fn scratchpads<A: Access>(access: &A) -> Result<usize, Error> {
    let value = Registers(access).read_u32(0x08).map_err(Error::Layout)?;
    let count = ((value >> 21 & 31) << 5 | value >> 27) as usize;
    if count > MAX_SCRATCHPADS {
        return Err(Error::Unsupported);
    }
    Ok(count)
}

/// Number of DMA pages that [`Controller::start`] needs for this controller.
pub fn pages_needed<A: Access>(access: &A) -> Result<usize, Error> {
    Ok(FIRST_SCRATCHPAD + scratchpads(access)?)
}

/// Check the complete list before allowing the caller to write any register.
/// Pass the validated Supported Protocol port word to the visitor (7.2).
fn extended<A: Access>(
    access: &A,
    caps: &ControllerCapabilities,
    mut visit: impl FnMut(u64, u32, Option<u32>) -> Result<(), Error>,
) -> Result<(), Error> {
    let Some(mut offset) = caps.extended_capability_offset else {
        return Ok(());
    };
    let bytes = access.register_bytes();
    for _ in 0..MAX_EXTENDED {
        caps.validate_extended(bytes, offset, 4)
            .map_err(|_| Error::Unsupported)?;
        let value = access.read32(offset);
        let next = u64::from(value >> 8 & 0xff) * 4;
        let check_extent = |size| {
            if next != 0 && next < size {
                return Err(Error::Unsupported);
            }
            caps.validate_extended(bytes, offset, size)
                .map_err(|_| Error::Unsupported)
        };
        let ports = match value & 0xff {
            1 => {
                check_extent(8)?; // Legacy Support and Control/Status
                None
            }
            2 => {
                check_extent(16)?;
                let ports = access.read32(offset + 8);
                // PSIC counts speed dwords following the fixed protocol header.
                let count = ports >> 28;
                if count != 0 {
                    check_extent(16 + 4 * u64::from(count))?;
                }
                Some(ports)
            }
            _ => None,
        };
        visit(offset, value, ports)?;
        if next == 0 {
            return Ok(());
        }
        offset += next;
    }
    Err(Error::Unsupported)
}

#[derive(Clone, Copy, Debug, Default)]
struct Usb2Protocol {
    slot_and_flags: u8,
    full: u8,
    low: u8,
    high: u8,
}

impl Usb2Protocol {
    const SLOT_TYPE: u8 = 0x1f;
    const HIGH_ONLY: u8 = 1 << 5;

    fn read(access: &impl Access, offset: u64, ports: u32) -> Result<Self, Error> {
        let mut slot_and_flags = access.read32(offset + 12) as u8 & Self::SLOT_TYPE;
        if ports & (1 << 17) != 0 {
            slot_and_flags |= Self::HIGH_ONLY;
        }
        let count = ports >> 28;
        if count == 0 {
            return Ok(Self {
                slot_and_flags,
                full: 1,
                low: 2,
                high: 3,
            });
        }
        let mut protocol = Self {
            slot_and_flags,
            ..Self::default()
        };
        for index in 0..count {
            let psi = access.read32(offset + 16 + 4 * u64::from(index));
            let id = (psi & 15) as u8;
            // USB 2 speeds are symmetric, half duplex and have link protocol zero.
            if id == 0 || protocol.speed(id).is_some() || psi & (3 << 6 | 1 << 8 | 3 << 14) != 0 {
                return Err(Error::Unsupported);
            }
            // All exact (exponent, mantissa) encodings possible with a 16-bit mantissa.
            let field = match (psi >> 4 & 3, psi >> 16) {
                (1, 1500) => &mut protocol.low,
                (1, 12000) | (2, 12) => &mut protocol.full,
                (2, 480) => &mut protocol.high,
                _ => return Err(Error::Unsupported),
            };
            if *field != 0 {
                return Err(Error::Unsupported);
            }
            *field = id;
        }
        Ok(protocol)
    }

    // HSO restricts the root link, not devices behind a high-speed hub (Table 7-15).
    fn root_speed(&self, id: u8) -> Option<Speed> {
        self.speed(id)
            .filter(|speed| self.slot_and_flags & Self::HIGH_ONLY == 0 || *speed == Speed::High)
    }

    fn speed(&self, id: u8) -> Option<Speed> {
        match id {
            0 => None,
            _ if id == self.full => Some(Speed::Full),
            _ if id == self.low => Some(Speed::Low),
            _ if id == self.high => Some(Speed::High),
            _ => None,
        }
    }

    fn id(&self, speed: Speed) -> u8 {
        match speed {
            Speed::Full => self.full,
            Speed::Low => self.low,
            Speed::High => self.high,
        }
    }
}

// Store one mapping per capability to keep the original 512-byte stack bound.
#[derive(Debug)]
struct Usb2Ports {
    indices: [u8; 256],
    protocols: [Usb2Protocol; MAX_EXTENDED],
}

const _: () = assert!(core::mem::size_of::<Usb2Ports>() <= 512);

impl Usb2Ports {
    fn get(&self, port: u8) -> Option<&Usb2Protocol> {
        self.protocols
            .get(usize::from(self.indices[usize::from(port)]))
    }
}

/// Read the USB 2 protocols once (7.2). A later entry may invalidate the map.
fn usb2_protocols<A: Access>(
    access: &A,
    caps: &ControllerCapabilities,
    map: &mut Usb2Ports,
) -> Result<(), Error> {
    let mut used = 0;
    extended(access, caps, |offset, value, ports| {
        let Some(ports) = ports else { return Ok(()) };
        if value >> 24 != 2 || access.read32(offset + 4) != 0x2042_5355 {
            return Ok(());
        }
        let first = usize::from(ports as u8);
        let count = usize::from((ports >> 8) as u8);
        if first == 0 || count == 0 || first + count > usize::from(caps.max_ports) + 1 {
            return Err(Error::Unsupported);
        }
        let range = &mut map.indices[first..first + count];
        if range.iter().any(|&index| index != u8::MAX) {
            return Err(Error::Unsupported);
        }
        map.protocols[used] = Usb2Protocol::read(access, offset, ports)?;
        range.fill(used as u8);
        used += 1;
        Ok(())
    })?;
    if used == 0 {
        return Err(Error::Unsupported);
    }
    Ok(())
}

impl<A: Access> Controller<A> {
    /// Checks the controller, which a [`Takeover`] stopped before.
    ///
    /// `name` becomes the `device` of each [`Lifetime`]. It must be another number for each
    /// controller and for each start, so that no lifetime comes back.
    ///
    /// After an error, nothing was written to a register or a page.
    pub fn start(access: A, name: u64, now: u64) -> Result<Self, Error> {
        let bytes = access.register_bytes();
        let caps = ControllerCapabilities::inspect(&mut Registers(&access), bytes)
            .map_err(Error::Layout)?;
        let parameters = access.read32(0x10);
        let scratchpads = scratchpads(&access)?;
        // Fill in place so the kernel stack never needs a second port table.
        let mut ports = Usb2Ports {
            indices: [u8::MAX; 256],
            protocols: [Usb2Protocol::default(); MAX_EXTENDED],
        };
        usb2_protocols(&access, &caps, &mut ports)?;
        if access.read32(caps.operational_offset + PAGESIZE) & 1 == 0 {
            return Err(Error::Unsupported);
        }
        let limit = if parameters & 1 == 0 {
            1 << 32
        } else {
            1 << 52
        };
        let pages = FIRST_SCRATCHPAD + scratchpads;
        if access.pages() < pages {
            return Err(Error::Pages);
        }
        // Only pages handed to the controller need distinct DMA addresses.
        // Without scratchpads, run_on_pages never publishes the pointer array.
        let active = |page| page != SCRATCHPADS || scratchpads != 0;
        let mut highest = 0;
        for page in 0..pages {
            let address = access.address(page);
            if address == 0 || address % PAGE_BYTES as u64 != 0 || address >= limit {
                return Err(Error::Pages);
            }
            if active(page) {
                // Ordered ranges need no rescan or additional kernel stack space.
                if address <= highest
                    && (0..page).any(|prior| active(prior) && access.address(prior) == address)
                {
                    return Err(Error::Pages);
                }
                highest = highest.max(address);
            }
        }
        Ok(Self {
            access,
            phase: Phase::Halt,
            since: now,
            caps,
            context_bytes: if parameters & 1 << 2 == 0 { 32 } else { 64 },
            slots: caps.max_slots.min(DEVICES as u8),
            scratchpads,
            cleared: 0,
            commands: Ring::new(COMMANDS, 0),
            event: 0,
            event_cycle: 1,
            devices: [const { None }; DEVICES],
            keys: [const { None }; KEYS],
            marks: [false; MARKS],
            sticks: [const { None }; STICKS],
            attention: [u32::MAX; 8],
            last_port: 0,
            failures: [0; 256],
            ports,
            name,
            generation: 0,
            job: None,
            refused: None,
        })
    }

    /// Does the next work and reports at most one event. Call it again directly after an
    /// event, and otherwise at least every few milliseconds.
    ///
    /// After an error the controller is not used any more: release everything that is held
    /// down, call [`Self::begin_stop`], and start again if that is wanted.
    pub fn poll(&mut self, now: u64) -> Result<Option<Event>, Error> {
        let result = match self.phase {
            Phase::Run => self.run(now),
            Phase::Failed | Phase::Stop | Phase::Stopped => return Err(Error::Stopped),
            _ => self.start_step(now).map(|()| None),
        };
        if result.is_err() {
            self.phase = Phase::Failed;
        }
        result
    }

    /// Whether the controller was reset and its pages are clear. The next [`Self::poll`] gives
    /// it their addresses, which it may read at once, so bus mastering must be on from here,
    /// and not earlier: work that the firmware left cannot reach memory then.
    pub fn prepared(&self) -> bool {
        matches!(self.phase, Phase::Prepared | Phase::Start | Phase::Run)
    }

    /// Stops the controller, also after an error.
    pub fn begin_stop(&mut self, now: u64) {
        if self.phase != Phase::Stopped {
            self.write(USBCMD, 0);
            self.phase = Phase::Stop;
            self.since = now;
        }
    }

    /// Returns `true` when the controller has stopped. Only then may the DMA pages get
    /// another use. After an error they stay reserved, and bus mastering must go off.
    pub fn poll_stop(&mut self, now: u64) -> Result<bool, Error> {
        match self.phase {
            Phase::Stopped => return Ok(true),
            Phase::Stop => {}
            _ => return Err(Error::Stopped),
        }
        let status = self.status()?;
        if status & HALTED != 0 && now.saturating_sub(self.since) >= HALT_TIME {
            self.phase = Phase::Stopped;
            return Ok(true);
        }
        self.within(now, HALT_LIMIT).map(|()| false)
    }

    fn read(&self, offset: u64) -> u32 {
        self.access.read32(self.caps.operational_offset + offset)
    }
    fn write(&mut self, offset: u64, value: u32) {
        self.access
            .write32(self.caps.operational_offset + offset, value);
    }
    fn write64(&mut self, offset: u64, value: u64) {
        self.access.write32(offset, value as u32);
        self.access.write32(offset + 4, (value >> 32) as u32);
    }
    /// The status register. A controller that is gone reads as all ones.
    fn status(&self) -> Result<u32, Error> {
        match self.read(USBSTS) {
            u32::MAX => Err(Error::Fault),
            status => Ok(status),
        }
    }
    fn within(&self, now: u64, limit: u64) -> Result<(), Error> {
        if now.saturating_sub(self.since) > limit {
            return Err(Error::Timeout);
        }
        Ok(())
    }
    fn enter(&mut self, phase: Phase, now: u64) {
        self.phase = phase;
        self.since = now;
    }
    fn clear(&mut self, page: usize) {
        for offset in (0..PAGE_BYTES).step_by(4) {
            self.access.store32(page, offset, 0);
        }
    }

    fn start_step(&mut self, now: u64) -> Result<(), Error> {
        match self.phase {
            Phase::Halt => {
                if self.status()? & HALTED == 0 {
                    return self.within(now, HALT_LIMIT);
                }
                self.write(USBCMD, RESET);
                self.enter(Phase::Reset, now);
            }
            Phase::Reset => {
                if now.saturating_sub(self.since) < RESET_QUIET {
                    return Ok(());
                }
                if self.read(USBCMD) & RESET != 0 || self.status()? & NOT_READY != 0 {
                    return self.within(now, RESET_LIMIT);
                }
                self.enter(Phase::Clear, now);
            }
            Phase::Clear => {
                let pages = FIRST_SCRATCHPAD + self.scratchpads;
                for page in self.cleared..pages.min(self.cleared + CLEAR_AT_ONCE) {
                    self.clear(page);
                    self.cleared = page + 1;
                }
                if self.cleared == pages {
                    self.enter(Phase::Prepared, now);
                }
            }
            Phase::Prepared => {
                self.run_on_pages();
                self.enter(Phase::Start, now);
            }
            _ => {
                if self.status()? & HALTED != 0 {
                    return self.within(now, HALT_LIMIT);
                }
                self.enter(Phase::Run, now);
            }
        }
        Ok(())
    }

    /// 4.2: gives the reset controller its memory and lets it run.
    fn run_on_pages(&mut self) {
        if self.scratchpads != 0 {
            for index in 0..self.scratchpads {
                let address = self.access.address(FIRST_SCRATCHPAD + index);
                self.store64(SCRATCHPADS, index * 8, address);
            }
            let address = self.access.address(SCRATCHPADS);
            self.store64(TABLES, 0, address);
        }
        let events = self.access.address(EVENTS);
        self.store64(TABLES, SEGMENT_TABLE, events);
        self.access
            .store32(TABLES, SEGMENT_TABLE + 8, EVENT_ENTRIES as u32);
        self.access.barrier();

        let tables = self.access.address(TABLES);
        let operational = self.caps.operational_offset;
        self.write(CONFIG, u32::from(self.slots));
        self.write64(operational + DCBAAP, tables);
        self.write_command_ring(0);
        let interrupter = self.caps.runtime_offset + 0x20;
        self.access.write32(interrupter + 0x08, 1);
        self.write64(interrupter + 0x18, events);
        self.write64(interrupter + 0x10, tables + SEGMENT_TABLE as u64);
        self.access.barrier();
        self.write(USBCMD, RUN);
    }
    fn store64(&mut self, page: usize, offset: usize, value: u64) {
        self.access.store32(page, offset, value as u32);
        self.access.store32(page, offset + 4, (value >> 32) as u32);
    }

    fn run(&mut self, now: u64) -> Result<Option<Event>, Error> {
        if self.status()? & (HALTED | HOST_ERROR | CONTROLLER_ERROR) != 0 {
            return Err(Error::Fault);
        }
        if let Some(event) = self.refused.take() {
            return Ok(Some(event));
        }
        self.spread();
        // The controller can add events faster than they are handled, so this is bounded.
        for _ in 0..EVENT_ENTRIES {
            if let Some(event) = self.release() {
                return Ok(Some(event));
            }
            let Some(event) = self.next_event() else {
                break;
            };
            if let Some(event) = self.handle(event)? {
                return Ok(Some(event));
            }
        }
        if let Some(event) = self.release() {
            return Ok(Some(event));
        }
        self.drive_stick(now);
        if let Some(job) = self.job.take() {
            return self.advance(job, now);
        }
        self.choose(now)?;
        if self.job.is_none() {
            self.stick_job(now);
        }
        Ok(None)
    }

    /// Releases what a leaving device held down, one input at a time.
    fn release(&mut self) -> Option<Event> {
        for (index, device) in self.devices.iter_mut().enumerate() {
            let Some(device) = device else { continue };
            while device.leaving && device.released < device.inputs.len() {
                let input = device.inputs[device.released].as_mut();
                device.released += 1;
                if let Some(changes) = input.map(|input| input.session.detach()) {
                    if !unchanged(changes) {
                        return Some(Event::Input {
                            device: device.lifetime,
                            changes,
                            key: self.is_marked(index),
                        });
                    }
                }
            }
        }
        None
    }

    /// Takes the next entry of the event ring (4.9.4).
    fn next_event(&mut self) -> Option<[u32; 4]> {
        let at = self.event * 16;
        let control = self.access.load32(EVENTS, at + 12);
        if control & 1 != self.event_cycle {
            return None;
        }
        self.access.barrier();
        let event = [0, 4, 8].map(|offset| self.access.load32(EVENTS, at + offset));
        self.event += 1;
        if self.event == EVENT_ENTRIES {
            self.event = 0;
            self.event_cycle ^= 1;
        }
        let next = self.access.address(EVENTS) + self.event as u64 * 16;
        self.access.barrier();
        self.write64(self.caps.runtime_offset + 0x38, next | 1 << 3);
        Some([event[0], event[1], event[2], control])
    }

    /// An event that belongs to no work in progress has no effect.
    fn handle(&mut self, event: [u32; 4]) -> Result<Option<Event>, Error> {
        let pointer = u64::from(event[1]) << 32 | u64::from(event[0]);
        let (code, left) = ((event[2] >> 24) as u8, (event[2] & 0xff_ffff) as usize);
        let (slot, endpoint) = ((event[3] >> 24) as u8, (event[3] >> 16 & 31) as u8);
        match event[3] >> 10 & 63 {
            32 if event[3] & 1 << 2 == 0 => {
                if endpoint != 1 {
                    return Ok(self.input(slot, endpoint, pointer, code, left));
                }
                if let Some(job) = self.job.as_mut().filter(|job| job.target() == slot) {
                    job.transfer(pointer, code, left);
                }
            }
            33 if code != RING_STOPPED => {
                if let Some(job) = &mut self.job {
                    if matches!(job.wait, Wait::Command(expected) if expected == pointer) {
                        job.done = Some(Done {
                            code,
                            value: usize::from(slot),
                        });
                    }
                }
            }
            34 => {
                let port = (event[0] >> 24) as u8;
                if port != 0 && port <= self.caps.max_ports {
                    self.look(port)?;
                }
            }
            // The event ring was full (6.4.2.6): results are lost.
            37 => return Err(Error::Fault),
            _ => {}
        }
        Ok(None)
    }

    fn input(
        &mut self,
        slot: u8,
        endpoint: u8,
        pointer: u64,
        code: u8,
        left: usize,
    ) -> Option<Event> {
        let index = usize::from(slot).checked_sub(1)?;
        if self.hub_report(index, endpoint, pointer, code, left)
            || self.key_packet(index, endpoint, pointer, code, left)
            || self.stick_packet(index, pointer, code, left)
        {
            return None;
        }
        let device = self.devices.get_mut(index)?.as_mut()?;
        let which = device.inputs.iter().position(|input| {
            input.as_ref().is_some_and(|input| {
                input.endpoint == endpoint && input.pending.is_some_and(|(at, _)| at == pointer)
            })
        })?;
        if device.leaving || !device.ready {
            return None;
        }
        let input = device.inputs[which].as_mut()?;
        let (_, token) = input.pending.take()?;
        let length = usize::from(input.length);
        let mut report = [0; 8];
        let mut actual = 0;
        let mut status = CompletionStatus::Failed;
        if matches!(code, SUCCESS | SHORT_PACKET) && left <= length {
            actual = (length - left).min(8);
            status = CompletionStatus::Success;
            self.access.barrier();
            let from = REPORTS + which * REPORT_BYTES;
            load(&self.access, FIRST_DEVICE + 2 * index, from, &mut report);
            if input.session.binding().protocol == Protocol::Mouse {
                // Fast mice send -128, which is outside the range of a boot report.
                for step in &mut report[1..3] {
                    *step = if *step == 0x80 { 0x81 } else { *step };
                }
            }
        }
        match input
            .session
            .complete_input(token, status, &report[..actual])
        {
            Ok(changes) => {
                let (device, place) = (device.lifetime, device.place);
                if let Some(failures) = self.failures(place) {
                    *failures = 0;
                }
                self.submit(index, which);
                (!unchanged(changes)).then_some(Event::Input {
                    device,
                    changes,
                    key: self.is_marked(index),
                })
            }
            Err(_) => {
                device.leaving = true;
                None
            }
        }
    }

    /// Asks for the next report.
    fn submit(&mut self, index: usize, which: usize) {
        let page = FIRST_DEVICE + 2 * index;
        let Some(device) = &mut self.devices[index] else {
            return;
        };
        let Some(input) = &mut device.inputs[which] else {
            return;
        };
        let Ok(submission) = input.session.begin_input() else {
            device.leaving = true;
            return;
        };
        let buffer = self.access.address(page) + (REPORTS + which * REPORT_BYTES) as u64;
        let length = u32::from(input.length);
        let entry = input
            .ring
            .push(&mut self.access, buffer, length, INTERRUPT_TRANSFER);
        input.pending = Some((entry, submission.token));
        let endpoint = input.endpoint;
        self.ring_doorbell(index as u8 + 1, endpoint);
    }
    fn ring_doorbell(&mut self, slot: u8, target: u8) {
        self.access.barrier();
        self.access.write32(
            self.caps.doorbell_offset + u64::from(slot) * 4,
            u32::from(target),
        );
    }

    fn port_offset(port: u8) -> u64 {
        PORTSC + u64::from(port - 1) * 16
    }

    /// Reads a port, acknowledges its changes and marks work that lost its device.
    fn look(&mut self, port: u8) -> Result<u32, Error> {
        let offset = Self::port_offset(port);
        let value = self.read(offset);
        if value == u32::MAX {
            return Err(Error::Fault);
        }
        let changes = value & CHANGES;
        if changes != 0 || value & POWER == 0 {
            // Writing 1 to the enabled bit would disable the port, so it is left out.
            self.write(offset, value & KEEP | POWER | changes);
        }
        self.attention[usize::from(port / 32)] |= 1 << (port % 32);
        let gone = value & CONNECTED == 0 || value & CONNECT_CHANGE != 0;
        if gone {
            self.failures[usize::from(port)] = 0;
            if let Some(job) = self
                .job
                .as_mut()
                .filter(|job| job.place == Place::root(port))
            {
                job.lost = true;
            }
        }
        for device in self.devices.iter_mut().flatten() {
            if device.place == Place::root(port) && device.ready && (gone || value & ENABLED == 0) {
                device.leaving = true;
                device.gone |= gone;
            }
        }
        Ok(value)
    }

    /// Selects the next device to remove or to start.
    fn choose(&mut self, now: u64) -> Result<(), Error> {
        for index in 0..DEVICES {
            // What is behind a hub goes before the hub, and no other job starts in between. An
            // abandoned transfer can still write to the data page until its endpoint stops.
            let slot = index as u8 + 1;
            let last = !self.devices.iter().flatten().any(|d| d.place.hub == slot);
            if let Some(device) = self.devices[index].as_ref().filter(|d| d.leaving && last) {
                let mut job = Job::new(device.place, now);
                job.slot = slot;
                job.lost = device.gone;
                job.reason = self.stick_reason(index).unwrap_or(job.reason);
                self.forgive_hub(index, now);
                self.leave(&mut job, now);
                self.job = Some(job);
                return Ok(());
            }
        }
        // All ports take turns: first the root ports, then 16 for each device.
        let roots = usize::from(self.caps.max_ports);
        let ports = roots + 16 * DEVICES;
        for _ in 0..ports {
            self.last_port = (self.last_port + 1) % ports;
            if let Some(behind) = self.last_port.checked_sub(roots) {
                let hub = self.devices[behind / 16]
                    .as_mut()
                    .filter(|device| device.ready && !device.leaving)
                    .and_then(|device| device.hub.as_mut());
                let bit = 1 << (behind % 16);
                if let Some(hub) = hub.filter(|hub| hub.changed & bit != 0) {
                    hub.changed &= !bit;
                    let place = Place {
                        hub: (behind / 16) as u8 + 1,
                        port: (behind % 16) as u8,
                    };
                    self.look_behind(place, now);
                    return Ok(());
                }
                continue;
            }
            let port = self.last_port as u8 + 1;
            let (word, bit) = (usize::from(port / 32), 1 << (port % 32));
            if self.attention[word] & bit == 0 {
                continue;
            }
            let connected = self.look(port)? & CONNECTED != 0;
            self.attention[word] &= !bit;
            let place = Place::root(port);
            if connected
                && self.failures[usize::from(port)] < ATTEMPTS
                && !self.devices.iter().flatten().any(|d| d.place == place)
                && self.ports.get(port).is_some()
            {
                self.job = Some(Job::new(place, now));
                return Ok(());
            }
        }
        Ok(())
    }

    /// Tells the controller where the command ring goes on. A running ring ignores that,
    /// and only takes `flags`.
    fn write_command_ring(&mut self, flags: u64) {
        let ring = &self.commands;
        let next = ring.start(&self.access) + ring.next as u64 * 16;
        let value = next | u64::from(ring.cycle) | flags;
        self.write64(self.caps.operational_offset + CRCR, value);
    }
    fn command(&mut self, job: &mut Job, now: u64, kind: u32, parameter: u64, control: u32) {
        let control = kind << 10 | u32::from(job.slot) << 24 | control;
        let entry = self.commands.push(&mut self.access, parameter, 0, control);
        job.begin(Wait::Command(entry), now);
        self.ring_doorbell(0, 0);
    }

    /// A control transfer without data, or with data from the device (4.11.2.2).
    fn control(&mut self, job: &mut Job, now: u64, setup: [u8; 8]) {
        let length = usize::from(u16::from_le_bytes([setup[6], setup[7]]));
        let buffer = self.access.address(DATA);
        let Some(device) = usize::from(job.target())
            .checked_sub(1)
            .and_then(|index| self.devices[index].as_mut())
        else {
            return;
        };
        let (kind, direction) = if length == 0 {
            (0, 1 << 16)
        } else {
            (3 << 16, 0)
        };
        let ring = &mut device.control;
        let first = ring.push(
            &mut self.access,
            u64::from_le_bytes(setup),
            8,
            2 << 10 | 1 << 6 | kind,
        );
        let data = if length == 0 {
            0
        } else {
            ring.push(
                &mut self.access,
                buffer,
                length as u32,
                3 << 10 | 1 << 16 | 1 << 2,
            )
        };
        let last = ring.push(&mut self.access, 0, 0, 4 << 10 | 1 << 5 | direction);
        job.begin(
            Wait::Control {
                entries: [first, data, last],
                length,
                left: 0,
            },
            now,
        );
        self.ring_doorbell(job.target(), 1);
    }
    fn descriptor(&mut self, job: &mut Job, now: u64, kind: u8, length: usize) {
        let [low, high] = (length as u16).to_le_bytes();
        self.control(job, now, [0x80, 6, 0, kind, 0, 0, low, high]);
    }

    /// Writes one word of the input context: 0 is the control part, 1 the slot, and an
    /// endpoint follows at its index plus one (6.2.5).
    fn context(&mut self, index: usize, word: usize, value: u32) {
        self.access.store32(
            COMMANDS,
            INPUT_CONTEXT + index * self.context_bytes + word * 4,
            value,
        );
    }
    fn speed_bits(&self, index: usize) -> u32 {
        let Some(device) = &self.devices[index] else {
            return 0;
        };
        // Leave the deprecated field zero for hub speeds absent from the root table.
        self.ports
            .get(device.way.root)
            .map_or(0, |p| u32::from(p.id(device.speed)) << 20)
    }
    /// An input context that adds the parts in `added` to the device.
    fn new_context(&mut self, index: usize, added: u32, last: u32) {
        for offset in (0..33 * self.context_bytes).step_by(4) {
            self.access.store32(COMMANDS, INPUT_CONTEXT + offset, 0);
        }
        self.context(0, 1, added);
        let Some(way) = self.devices[index].as_ref().map(|device| device.way) else {
            return;
        };
        self.context(1, 0, way.route | self.speed_bits(index) | last << 27);
        self.context(1, 1, u32::from(way.root) << 16);
        let [slot, port] = way.translator.map(u32::from);
        self.context(1, 2, slot | port << 8);
    }
    /// An endpoint with its ring; `average` is the average length of a transfer.
    fn endpoint_context(&mut self, endpoint: u8, kind: u32, packet: u16, ring: Ring, average: u32) {
        let index = usize::from(endpoint) + 1;
        let start = ring.start(&self.access);
        // Three attempts for each transfer.
        self.context(index, 1, 3 << 1 | kind << 3 | u32::from(packet) << 16);
        self.context(index, 2, start as u32 | 1);
        self.context(index, 3, (start >> 32) as u32);
        self.context(index, 4, average);
    }
    fn input_context(&self) -> u64 {
        self.access.address(COMMANDS) + INPUT_CONTEXT as u64
    }

    fn advance(&mut self, mut job: Job, now: u64) -> Result<Option<Event>, Error> {
        let elapsed = now.saturating_sub(job.since);
        let removing = matches!(
            job.step,
            Step::Stop(_)
                | Step::Disable
                | Step::Hub(HubStep::Close | HubStep::StopTt { .. } | HubStep::ClearTt { .. })
        );
        let control_pending = matches!(job.wait, Wait::Control { .. });
        let control_failed = control_pending
            && (job.done.is_some_and(|done| done.code != SUCCESS)
                || (job.done.is_none() && elapsed > TRANSFER_LIMIT));
        let done = match (job.wait, job.done.take()) {
            (Wait::Command(_), None) => {
                // This command waits for the device, so a silent device can block it.
                if job.step == Step::Address && elapsed > TRANSFER_LIMIT {
                    self.commands.skip(&mut self.access);
                    self.write_command_ring(RING_ABORT);
                    job.begin(Wait::Abort, now);
                } else if elapsed > COMMAND_LIMIT {
                    return Err(Error::Timeout);
                }
                self.job = Some(job);
                return Ok(None);
            }
            (Wait::Abort, _) if self.read(CRCR) & RING_RUNNING != 0 => {
                if elapsed > COMMAND_LIMIT {
                    return Err(Error::Timeout);
                }
                self.job = Some(job);
                return Ok(None);
            }
            (Wait::Abort, _) => {
                self.write_command_ring(0);
                Done { code: 0, value: 0 }
            }
            (Wait::Control { .. }, None) if !job.lost && elapsed <= TRANSFER_LIMIT => {
                self.job = Some(job);
                return Ok(None);
            }
            (_, done) => done.unwrap_or(Done { code: 0, value: 0 }),
        };
        job.wait = Wait::Nothing;
        if control_failed && job.step == Step::Report {
            job.keyless = true;
        }
        if control_failed && self.clear_failed_control(&mut job, now) {
            self.job = Some(job);
            return Ok(None);
        }
        if job.lost && !removing && job.step != Step::Slot {
            if control_pending {
                self.abandon_child_control(&job);
            }
            return Ok(self.fail(job, Reason::Transfer, now));
        }
        let next = self.step(&mut job, done, elapsed, now)?;
        match next {
            Next::Wait => self.job = Some(job),
            Next::Fail(reason) => return Ok(self.fail(job, reason, now)),
            Next::Ready(lifetime) => return Ok(Some(Event::Ready(lifetime))),
            Next::Finished => return Ok(self.finish(job)),
            Next::Done => {}
        }
        Ok(None)
    }

    fn step(&mut self, job: &mut Job, done: Done, elapsed: u64, now: u64) -> Result<Next, Error> {
        let good = done.code == SUCCESS;
        let port = Self::port_offset(job.place.port.max(1));
        let index = usize::from(job.slot).wrapping_sub(1);
        match job.step {
            Step::Hub(step) => return Ok(self.hub_step(job, step, done, elapsed, now)),
            Step::Stick(step) => return Ok(self.stick_step(job, step, done, now)),
            Step::Settle => {
                if elapsed >= DEBOUNCE && job.place.hub != 0 {
                    return Ok(self.reset_behind(job, now));
                } else if elapsed >= DEBOUNCE {
                    let value = self.read(port);
                    self.write(port, value & KEEP | PORT_RESET);
                    job.go(Step::Reset, now);
                }
            }
            Step::Reset => {
                if elapsed >= PORT_RESET_TIME && self.read(port) & (PORT_RESET | ENABLED) == ENABLED
                {
                    job.go(Step::Recover, now);
                } else if elapsed > PORT_RESET_LIMIT {
                    return Ok(Next::Fail(Reason::Transfer));
                }
            }
            Step::Recover => {
                if elapsed >= RECOVERY {
                    let root = self.way(job.place, Speed::High).root;
                    let Some(protocol) = self.ports.get(root) else {
                        return Err(Error::Protocol);
                    };
                    self.command(
                        job,
                        now,
                        ENABLE_SLOT,
                        0,
                        u32::from(protocol.slot_and_flags & Usb2Protocol::SLOT_TYPE) << 16,
                    );
                    job.step = Step::Slot;
                }
            }
            Step::Slot => {
                if !good {
                    return Ok(Next::Fail(if done.code == NO_SLOTS {
                        Reason::Resources
                    } else {
                        Reason::Transfer
                    }));
                }
                let slot = done.value;
                if slot == 0 || slot > usize::from(self.slots) || self.devices[slot - 1].is_some() {
                    return Err(Error::Protocol);
                }
                job.slot = slot as u8;
                let speed = match job.speed {
                    Some(speed) => speed,
                    None => {
                        let id = (self.read(port) >> 10 & 15) as u8;
                        let Some(speed) = self
                            .ports
                            .get(job.place.port)
                            .and_then(|p| p.root_speed(id))
                        else {
                            return self.unaddressed(job, now);
                        };
                        speed
                    }
                };
                self.address(job, speed, now);
            }
            Step::Address => {
                if !good {
                    return Ok(Next::Fail(Reason::Transfer));
                }
                job.go(Step::Addressed, now);
            }
            Step::Addressed => {
                if elapsed >= RECOVERY {
                    self.descriptor(job, now, 1, 8);
                    job.step = Step::Head;
                }
            }
            Step::Head => return Ok(self.device_head(job, done, now)),
            Step::Packet => {
                if !good {
                    return Ok(Next::Fail(Reason::Transfer));
                }
                self.descriptor(job, now, 2, 9);
                job.step = Step::Header;
            }
            Step::Header => {
                if !good {
                    return Ok(Next::Fail(Reason::Transfer));
                }
                let mut header = [0; 12];
                load(&self.access, DATA, 0, &mut header);
                let total = usize::from(u16::from_le_bytes([header[2], header[3]]));
                if done.value != 9
                    || header[..2] != [9, 2]
                    || !(9..=MAX_CONFIGURATION).contains(&total)
                {
                    return Ok(Next::Fail(Reason::Descriptor));
                }
                self.descriptor(job, now, 2, total);
                // Only nine bytes came from the device. Ignore the word padding.
                job.step = Step::Configuration(core::array::from_fn(|i| header[i]));
            }
            Step::Configuration(header) => {
                if !good {
                    return Ok(Next::Fail(Reason::Transfer));
                }
                return Ok(self.configure(job, header, done.value, now));
            }
            Step::Endpoints => {
                if !good {
                    return Ok(Next::Fail(Reason::Resources));
                }
                self.control(job, now, [0, 9, job.configuration, 0, 0, 0, 0, 0]);
                job.step = Step::Configured;
            }
            Step::Configured => {
                if !good {
                    return Ok(Next::Fail(Reason::Transfer));
                }
                if self.devices[index]
                    .as_ref()
                    .is_some_and(|d| d.hub.is_some())
                {
                    self.describe_hub(job, now);
                    return Ok(Next::Wait);
                }
                if self.ask_report(job, now) {
                    return Ok(Next::Wait);
                }
                return Ok(self.protocol(job, 0, now));
            }
            Step::Report => {
                if !good || !self.is_key(done.value) {
                    job.keyless = true;
                    return Ok(Next::Fail(Reason::Transfer));
                }
                return Ok(self.protocol(job, 0, now));
            }
            Step::Protocol(which) => {
                let input = self.devices[index]
                    .as_mut()
                    .and_then(|device| device.inputs[which].as_mut());
                let accepted = input.is_some_and(|input| {
                    let (_, token) = input.pending.take().unzip();
                    good && token.is_some_and(|token| {
                        input
                            .session
                            .complete_protocol(token, CompletionStatus::Success, 0)
                            .is_ok()
                    })
                });
                if !accepted {
                    return Ok(Next::Fail(Reason::Transfer));
                }
                return Ok(self.protocol(job, which + 1, now));
            }
            // 4.6.4: nothing may run when the slot goes. An endpoint that was not running
            // reports an error here, which is fine; the last command decides.
            Step::Stop(which) => self.stop(job, which + 1, now),
            Step::Disable => {
                if !good {
                    return Err(Error::Protocol);
                }
                self.store64(TABLES, usize::from(job.slot) * 8, 0);
                return Ok(Next::Finished);
            }
        }
        Ok(Next::Wait)
    }

    /// Creates the device in its new slot and gives it an address (4.3.3).
    fn address(&mut self, job: &mut Job, speed: Speed, now: u64) {
        let index = usize::from(job.slot) - 1;
        let (output, rings) = (FIRST_DEVICE + 2 * index, FIRST_DEVICE + 2 * index + 1);
        self.clear(output);
        self.clear(rings);
        self.generation += 1;
        // A full-speed device may have a larger packet, which its descriptor tells.
        let packet = if speed == Speed::High { 64 } else { 8 };
        let control = Ring::new(rings, 0);
        let way = self.way(job.place, speed);
        self.devices[index] = Some(Device {
            place: job.place,
            way,
            speed,
            lifetime: Lifetime {
                device: self.name,
                generation: self.generation,
            },
            control,
            packet,
            inputs: [None, None],
            hub: None,
            ready: false,
            leaving: false,
            gone: false,
            released: 0,
        });
        self.new_context(index, 3, 1);
        self.endpoint_context(1, 4, packet, control, 8);
        let address = self.access.address(output);
        self.store64(TABLES, usize::from(job.slot) * 8, address);
        let context = self.input_context();
        self.command(job, now, ADDRESS_DEVICE, context, 0);
        job.step = Step::Address;
    }
    /// The speed is not one of USB 2: gives the new slot back.
    fn unaddressed(&mut self, job: &mut Job, now: u64) -> Result<Next, Error> {
        job.reason = Reason::Transfer;
        self.command(job, now, DISABLE_SLOT, 0, 0);
        job.step = Step::Disable;
        Ok(Next::Wait)
    }

    fn device_head(&mut self, job: &mut Job, done: Done, now: u64) -> Next {
        let mut head = [0; 8];
        load(&self.access, DATA, 0, &mut head);
        let index = usize::from(job.slot) - 1;
        let Some(device) = self.devices[index]
            .as_mut()
            .filter(|_| done.code == SUCCESS)
        else {
            return Next::Fail(Reason::Transfer);
        };
        let packet = u16::from(head[7]);
        // USB 2.0 §§5.5.3, 9.5 and table 9-8. The eight-byte prefix describes at least 18 bytes.
        let allowed = match device.speed {
            Speed::Low => packet == 8,
            Speed::Full => matches!(packet, 8 | 16 | 32 | 64),
            Speed::High => packet == 64,
        };
        if done.value != 8 || head[0] < 18 || head[1] != 1 || !allowed {
            return Next::Fail(Reason::Descriptor);
        }
        let (known, ring) = (device.packet, device.control);
        device.packet = packet;
        if head[4] == 9 && !self.found_hub(index) {
            return Next::Fail(Reason::Hub);
        }
        if packet == known {
            self.descriptor(job, now, 2, 9);
            job.step = Step::Header;
            return Next::Wait;
        }
        self.new_context(index, 1 << 1, 1);
        self.endpoint_context(1, 4, packet, ring, 8);
        let context = self.input_context();
        self.command(job, now, EVALUATE_CONTEXT, context, 0);
        job.step = Step::Packet;
        Next::Wait
    }

    /// Selects the first boot keyboard and the first boot mouse and adds their endpoints.
    fn configure(&mut self, job: &mut Job, header: [u8; 9], length: usize, now: u64) -> Next {
        let mut bytes = [0; MAX_CONFIGURATION];
        load(&self.access, DATA, 0, &mut bytes);
        if length != usize::from(u16::from_le_bytes([header[2], header[3]]))
            || !bytes.starts_with(&header)
        {
            return Next::Fail(Reason::Descriptor);
        }
        let bytes = &bytes[..length];
        let index = usize::from(job.slot) - 1;
        let Some(device) = &mut self.devices[index] else {
            return Next::Fail(Reason::Transfer);
        };
        if device.hub.is_some() {
            return self.configure_hub(job, bytes, now);
        }
        if Stick::is_storage(bytes, device.speed) {
            return self.configure_stick(job, bytes, now);
        }
        // The last attempt goes without: what is no key after all keeps no keyboard or mouse away.
        let seek = self
            .failures(job.place)
            .is_some_and(|failures| *failures < ATTEMPTS - 1);
        let Some(device) = &mut self.devices[index] else {
            return Next::Fail(Reason::Transfer);
        };
        if let Some(mark) = self.marks.get_mut(index) {
            *mark = Key::find(bytes, device.speed, index).is_some();
        }
        let mut ends = [None, None];
        if let Some(place) = self.keys.iter_mut().find(|key| seek && key.is_none()) {
            *place = Key::find(bytes, device.speed, index);
            if let Some(key) = place {
                ends = key.endpoints().map(Some);
            }
        }
        let interfaces = bytes[4];
        for number in 0..interfaces {
            let Ok(session) = Session::new(device.lifetime, bytes, number, device.speed) else {
                continue;
            };
            let binding = session.binding();
            let which = usize::from(binding.protocol == Protocol::Mouse);
            let endpoint = (binding.input_endpoint & 15) * 2 + 1;
            if device.inputs[which].is_some()
                || (which == 1 && ends[0].is_some())
                || device
                    .inputs
                    .iter()
                    .flatten()
                    .any(|i| i.endpoint == endpoint)
            {
                continue;
            }
            device.inputs[which] = Some(Input {
                session,
                endpoint,
                length: binding.max_packet_size,
                ring: Ring::new(FIRST_DEVICE + 2 * index + 1, RING_BYTES * (1 + which)),
                pending: None,
            });
        }
        let [first, second] = [0, 1].map(|which| {
            device.inputs[which].as_ref().map(|input| {
                let interval = input.session.binding().interval_ms;
                (input.endpoint, input.length, input.ring, interval)
            })
        });
        let found = [first, second.or(ends[0]), ends[1]];
        if found.iter().all(Option::is_none) {
            return Next::Fail(Reason::NoInput);
        }
        job.configuration = bytes[5];
        self.add_endpoints(job, found, now);
        Next::Wait
    }
    /// Gives the controller interrupt endpoints: index, packet size, ring and interval.
    fn add_endpoints(&mut self, job: &mut Job, found: [Option<(u8, u16, Ring, u8)>; 3], now: u64) {
        let index = usize::from(job.slot) - 1;
        let numbers = || found.iter().flatten().map(|input| input.0);
        let last = numbers().max().unwrap_or(1);
        self.new_context(index, numbers().fold(1, |f, i| f | 1 << i), u32::from(last));
        let high = self.devices[index]
            .as_ref()
            .is_some_and(|device| device.speed == Speed::High);
        for (endpoint, packet, ring, interval) in found.into_iter().flatten() {
            let packet_bytes = u32::from(packet);
            // An odd index is an endpoint from the device (4.5.1).
            let kind = if endpoint % 2 == 1 { 7 } else { 3 };
            self.endpoint_context(
                endpoint,
                kind,
                packet,
                ring,
                packet_bytes << 16 | packet_bytes,
            );
            // 6.2.3.6: a power of two, counted in units of 125 microseconds.
            let exponent = if high {
                u32::from(interval.min(16)) - 1
            } else {
                3 + interval.ilog2()
            };
            self.context(usize::from(endpoint) + 1, 0, exponent << 16);
        }
        let context = self.input_context();
        self.command(job, now, CONFIGURE_ENDPOINT, context, 0);
        job.step = Step::Endpoints;
    }

    /// Sets the boot protocol of each input from `which` on, then asks for reports.
    fn protocol(&mut self, job: &mut Job, which: usize, now: u64) -> Next {
        let index = usize::from(job.slot) - 1;
        let Some(device) = &mut self.devices[index] else {
            return Next::Fail(Reason::Transfer);
        };
        for which in which..device.inputs.len() {
            let Some(input) = &mut device.inputs[which] else {
                continue;
            };
            let Ok(submission) = input.session.begin_protocol() else {
                return Next::Fail(Reason::Transfer);
            };
            input.pending = Some((0, submission.token));
            self.control(job, now, submission.request.setup());
            job.step = Step::Protocol(which);
            return Next::Wait;
        }
        device.ready = true;
        let lifetime = device.lifetime;
        if !device.is_input() {
            return Next::Done;
        }
        for which in 0..2 {
            self.submit(index, which);
        }
        Next::Ready(lifetime)
    }

    /// Stops the endpoints of the device from `which` on, then takes its slot.
    fn stop(&mut self, job: &mut Job, which: usize, now: u64) {
        let index = usize::from(job.slot) - 1;
        let key = self.keys.iter().flatten().find(|key| key.is_of(index));
        let endpoints = self.devices[index].as_ref().map_or([0; 4], |device| {
            let [first, second] =
                [0, 1].map(|i| device.inputs[i].as_ref().map_or(0, |i| i.endpoint));
            let hub = device.hub.as_ref().map_or(0, |hub| hub.endpoint);
            let other = key.map(Key::numbers).or(self.stick_numbers(index));
            let [from, to] = other.unwrap_or([0; 2]);
            [1, first.max(hub), second.max(from), to]
        });
        for (which, endpoint) in endpoints.into_iter().enumerate().skip(which) {
            if endpoint != 0 {
                self.command(job, now, STOP_ENDPOINT, 0, u32::from(endpoint) << 16);
                job.step = Step::Stop(which);
                return;
            }
        }
        self.command(job, now, DISABLE_SLOT, 0, 0);
        job.step = Step::Disable;
    }

    fn fail(&mut self, mut job: Job, reason: Reason, now: u64) -> Option<Event> {
        job.reason = reason;
        if !self.leave(&mut job, now) {
            return self.finish(job);
        }
        self.job = Some(job);
        None
    }
    /// Starts to take the device out of use. Returns `false` when there is nothing to do.
    fn leave(&mut self, job: &mut Job, now: u64) -> bool {
        if !job.lost && job.place.hub != 0 {
            self.close_port(job, now);
            return true;
        }
        if !job.lost {
            // What stays enabled without an address answers in place of the next device.
            let port = Self::port_offset(job.place.port);
            let value = self.read(port);
            self.write(port, value & KEEP | ENABLED);
        }
        if job.slot != 0 {
            self.stop(job, 0, now);
        } else {
            return false;
        }
        true
    }

    fn finish(&mut self, job: Job) -> Option<Event> {
        let device = usize::from(job.slot).checked_sub(1).and_then(|index| {
            self.forget_key(index);
            self.forget_stick(index);
            self.devices[index].take()
        });
        let mut count = 0;
        if let Some(failures) = self.failures(job.place) {
            if !job.lost {
                *failures = match job.reason {
                    Reason::Transfer if job.keyless => ATTEMPTS - 1,
                    Reason::Transfer => *failures + 1,
                    _ => ATTEMPTS,
                };
            }
            count = *failures;
        }
        self.attend(job.place);
        let refused = (!job.lost && count >= ATTEMPTS).then_some(Event::Refused {
            port: self.way(job.place, Speed::High).root,
            reason: job.reason,
        });
        match device.filter(|device| device.ready && device.is_input()) {
            Some(device) => {
                self.refused = refused;
                Some(Event::Removed(device.lifetime))
            }
            None => refused,
        }
    }
}

impl Device {
    /// It has a keyboard or a mouse.
    fn is_input(&self) -> bool {
        self.inputs.iter().any(Option::is_some)
    }
}

enum Next {
    Wait,
    Fail(Reason),
    Ready(Lifetime),
    /// The slot of the device is free again.
    Finished,
    /// The work is done, without anything to report.
    Done,
}

impl Job {
    fn new(place: Place, now: u64) -> Self {
        Self {
            place,
            speed: None,
            configuration: 0,
            slot: 0,
            step: Step::Settle,
            since: now,
            wait: Wait::Nothing,
            done: None,
            lost: false,
            reason: Reason::Transfer,
            keyless: false,
        }
    }
    /// The device that gets the control transfers: its hub before it has a slot, and for
    /// the work with its port.
    fn target(&self) -> u8 {
        if let Step::Hub(HubStep::ClearTt { hub, .. }) = self.step {
            return hub;
        }
        if self.slot == 0 || self.step == Step::Hub(HubStep::Close) {
            self.place.hub
        } else {
            self.slot
        }
    }
    fn go(&mut self, step: Step, now: u64) {
        self.step = step;
        self.since = now;
    }
    fn begin(&mut self, wait: Wait, now: u64) {
        self.wait = wait;
        self.since = now;
        self.done = None;
    }
    /// An event of the control endpoint. A short data stage has its own event; only the
    /// status stage ends the transfer (4.10.1.1).
    fn transfer(&mut self, pointer: u64, code: u8, remaining: usize) {
        let Wait::Control {
            entries,
            length,
            left,
        } = &mut self.wait
        else {
            return;
        };
        if pointer == 0 || !entries.contains(&pointer) || self.done.is_some() {
            return;
        }
        if pointer == entries[1] && code == SHORT_PACKET && remaining <= *length {
            *left = remaining;
        } else if pointer == entries[2] || code != SUCCESS {
            self.done = Some(Done {
                code,
                value: *length - *left,
            });
        }
    }
}

fn unchanged(changes: Changes) -> bool {
    match changes {
        Changes::Keyboard(changes) => changes == Default::default(),
        Changes::Mouse(changes) => changes == Default::default(),
    }
}

/// Reads whole words; the length of `bytes` is a multiple of 4.
fn load<A: Access>(access: &A, page: usize, offset: usize, bytes: &mut [u8]) {
    for (i, word) in bytes.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        *word = access.load32(page, offset + i * 4).to_le_bytes();
    }
}
