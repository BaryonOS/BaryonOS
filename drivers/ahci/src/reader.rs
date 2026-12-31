//! Bounded controller-local ATA I/O. Reader stays read-only; opt-in Writer is
//! separate. No platform discovery or authority grant.
use crate::command;
use driver_core::PciDeviceDescriptor;

const PAGE_BYTES: u64 = 4096;
/// AHCI 1.3.1 section 10.1.2: wait at least 500 ms for PxCMD.CR and for PxCMD.FR.
const STOP_LIMIT_MS: u64 = 500;
/// AHCI 1.3.1 section 10.1.1 leaves the time for a disk to become ready to ATA/ATAPI-7. A disk
/// may have to spin up first; this limit is a choice.
const READY_LIMIT_MS: u64 = 40_000;
/// The ATA command set gives no limit for a transfer; a disk may retry a weak sector for long.
const COMMAND_LIMIT_MS: u64 = 30_000;
/// ATA8-ACS rev4a section 7.15: a flush may take longer than 30 seconds.
const FLUSH_LIMIT_MS: u64 = 60_000;
/// So many looks within one value of the clock mean that the clock stands still.
const STILL_LOOKS: u32 = 1 << 20;
/// Busy, data request and error. AHCI 1.3.1 section 10.1.1: ready when all three are 0.
const NOT_READY: u8 = 0x89;
/// After a command also device fault: the command failed, even without the error bit.
const FAILED: u8 = NOT_READY | 0x20;
const ENGINE: u32 = 0xc011;
const ERRORS: u32 = 0x7d00_0000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Page {
    List,
    Fis,
    Table,
    Data,
}
const PAGES: [Page; 4] = [Page::List, Page::Fis, Page::Table, Page::Data];

/// The implementation exclusively owns this exact independently authorized PCI
/// function/configuration, bounded BAR mapping and four pinned DMA pages. It
/// binds `device` to that mapping, keeps physical/page mappings stable throughout
/// ownership, and bounds every callback. Bounds alone never grant these rights.
/// Loads/stores/zero must stay within the named 4096-byte page. `publish` provides
/// full device/DMA ordering, before issue and before reading completion/data.
/// On entry, these pages must be unreachable by every pre-existing DMA path,
/// or the adapter must independently quarantine them. Any pre-existing controller
/// state owned by the adapter needs its own safe teardown/quarantine contract.
pub trait Access: Sized + 'static {
    fn mapped_bytes(&self) -> u64;
    fn aperture(&self) -> command::Range;
    fn physical(&self, page: Page) -> u64;
    fn command(&mut self) -> Option<u16>;
    fn set_command(&mut self, value: u16) -> bool;
    fn read32(&mut self, offset: u32) -> Option<u32>;
    fn write32(&mut self, offset: u32, value: u32) -> bool;
    fn zero(&mut self, page: Page) -> bool;
    fn load(&mut self, page: Page, offset: usize, out: &mut [u8]) -> bool;
    fn store(&mut self, page: Page, offset: usize, bytes: &[u8]) -> bool;
    fn publish(&mut self);
    /// Milliseconds of a monotonic clock. It must advance on its own during a call into
    /// this driver, also with interrupts off, in steps of at most a few milliseconds. A clock
    /// that stands still or runs back ends a wait with a timeout.
    fn now_ms(&mut self) -> u64;
}
/// Trusted adapter assertion for WRITE and FLUSH on the currently identified
/// target, not an independent proof of permission. The caller must enforce the
/// exact target, grant and generation independently of PCI/BAR/DMA/geometry.
/// This assertion and the inherited exclusive ownership must remain valid
/// throughout each synchronous operation and uncertain in-flight DMA. Revocation
/// requires retaining/quiescing that ownership, not freeing its pages.
pub trait WriteAccess: Access {
    fn write_authorized(&self) -> bool;
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WriteError {
    Denied,
    Unsupported,
    /// This call was refused before execution. Error::Uncertain reports an
    /// existing fault latch; refusal does not establish controller reusability.
    Refused(Error),
    /// Execution failed and safe controller/DMA reuse is unproven, even when
    /// PxCI was not written. Retain ownership until verified quiescence.
    /// This does not imply command submission or a change to disk contents.
    Uncertain(Error),
}
/// Opt-in controller-local writes; neither this type nor feature bits grant
/// platform, kernel, IOMMU or application permissions. Default Reader stays read-only.
pub struct Writer<A: WriteAccess> {
    reader: Reader<A>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Preflight,
    Pool,
    Io,
    Busy,
    Timeout,
    Status,
    Geometry,
    Request,
    Uncertain,
}

pub enum InitError<A: Access> {
    /// No new configuration, register or DMA mutations have occurred.
    /// Existing controller state is not quiesced, even on early wrong identity,
    /// probe or I/O refusal; the adapter retains its independent entry contract.
    Refused(Error, A),
    /// Initialization may have mutated state; ownership remains guarded.
    Retained(Error, Reader<A>),
}

/// Default read-only API, even when its adapter also implements WriteAccess.
/// ```compile_fail,E0599
/// use baryon_os_ahci::reader::{Access, Reader};
/// fn cannot_write<A: Access>(reader: &mut Reader<A>) {
///     reader.write(0, 1, &[0; 512]);
/// }
/// ```
pub struct Reader<A: Access> {
    access: Option<A>,
    mapped: u64,
    aperture: command::Range,
    physical: [u64; 4],
    base: u32,
    pci_command: u16,
    wide: bool,
    geometry: Option<command::Geometry>,
    faulted: bool,
}

fn register<A: Access>(a: &mut A, mapped: u64, offset: u32) -> Result<u32, Error> {
    if u64::from(offset) + 4 > mapped {
        return Err(Error::Preflight);
    }
    let value = a.read32(offset).ok_or(Error::Io)?;
    // PxSIG has a defined all-ones reset value (AHCI 1.3.1 section 3.3.9).
    let signature = offset >= 0x124 && (offset - 0x124).is_multiple_of(0x80);
    if value == u32::MAX && offset != 0xc && !signature {
        return Err(Error::Io);
    }
    Ok(value)
}

/// How the device ends a command. IDENTIFY DEVICE uses PIO data-in, the others DMA or no data.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Protocol {
    PioIn,
    Dma,
}
impl Protocol {
    /// The Received FIS structure (AHCI 1.3.1 section 4.2.1) shows the good end of a command
    /// that moved `bytes`. The caller cleared the page before it issued the command.
    fn ended_well(self, received: &[u8; 0x54], bytes: usize) -> bool {
        let register = &received[0x40..0x54];
        let register_ok = register[0] == 0x34
            && register[1] & 15 == 0
            && register[2] & FAILED == 0
            && register[3] == 0;
        if self == Self::Dma {
            return register_ok;
        }
        // Sections 5.3.9 and 5.6.3.3: PIO data-in has one PIO Setup FIS for each block and no
        // register FIS after it. E_Status becomes the status when the data has arrived.
        let setup = &received[0x20..0x34];
        let setup_ok = setup[0] == 0x5f
            && setup[1] & 15 == 0
            && setup[2] & (FAILED & !8) == 0
            && setup[3] == 0
            && usize::from(u16::from_le_bytes([setup[16], setup[17]])) == bytes;
        // Emulated controllers leave D clear and DRQ set in E_Status, but add a register FIS
        // with the final status. Anything in the place of a register FIS must be a good one.
        setup_ok
            && if register.iter().all(|byte| *byte == 0) {
                setup[1] & 0x20 != 0 && setup[15] & FAILED == 0
            } else {
                register_ok
            }
    }
}

/// The end of one wait. Ask [`Self::over`] before the look at the hardware and act on it after,
/// so that a caller that was held up still looks once more.
struct Deadline {
    start: u64,
    limit: u64,
    last: u64,
    still: u32,
}
impl Deadline {
    fn new<A: Access>(access: &mut A, limit: u64) -> Self {
        let start = access.now_ms();
        Self {
            start,
            limit,
            last: start,
            still: 0,
        }
    }
    fn over<A: Access>(&mut self, access: &mut A) -> bool {
        let now = access.now_ms();
        if now < self.last {
            return true;
        }
        self.still = if now == self.last { self.still + 1 } else { 0 };
        self.last = now;
        self.still >= STILL_LOOKS || now - self.start > self.limit
    }
}

impl<A: Access> Reader<A> {
    pub fn attach(
        mut access: A,
        device: PciDeviceDescriptor,
        port: u8,
    ) -> Result<Self, InitError<A>> {
        let preflight = Self::preflight(&mut access, &device, port);
        let (mapped, aperture, physical, pci_command, wide) = match preflight {
            Ok(v) => v,
            Err(e) => return Err(InitError::Refused(e, access)),
        };
        let mut reader = Self {
            access: Some(access),
            mapped,
            aperture,
            physical,
            base: 0x100 + u32::from(port) * 0x80,
            pci_command,
            wide,
            geometry: None,
            faulted: false,
        };
        if let Err(e) = reader.initialize() {
            reader.faulted = true;
            return Err(InitError::Retained(e, reader));
        }
        Ok(reader)
    }

    fn preflight(
        a: &mut A,
        device: &PciDeviceDescriptor,
        port: u8,
    ) -> Result<(u64, command::Range, [u64; 4], u16, bool), Error> {
        crate::check_controller(device).map_err(|_| Error::Preflight)?;
        if port >= 32 || device.address.device >= 32 || device.address.function >= 8 {
            return Err(Error::Preflight);
        }
        let mapped = a.mapped_bytes();
        let pci = a.command().ok_or(Error::Io)?;
        if pci == u16::MAX || pci & 6 != 2 {
            return Err(Error::Preflight);
        }
        let status = crate::probe_controller(device, mapped, |off| register(a, mapped, off).ok())
            .map_err(|_| Error::Preflight)?;
        let handoff = crate::probe_handoff(device, mapped, |off| register(a, mapped, off).ok())
            .map_err(|_| Error::Preflight)?;
        if handoff.is_some_and(|h| h.bios_owned || h.os_owned || h.bios_busy) {
            return Err(Error::Preflight);
        }
        if status.ports[usize::from(port)].is_none() {
            return Err(Error::Preflight);
        }
        let mut implemented = 0u32;
        for (port, status) in status.ports.iter().enumerate() {
            if status.is_none() {
                continue;
            }
            implemented |= 1 << port;
            let base = 0x100 + port as u32 * 0x80;
            if register(a, mapped, base + 0x18)? & (ENGINE | 8) != 0
                || register(a, mapped, base + 0x38)? != 0
                || register(a, mapped, base + 0x34)? != 0
            {
                return Err(Error::Busy);
            }
        }
        let base = 0x100 + u32::from(port) * 0x80;
        let link = register(a, mapped, base + 0x28)?;
        let signature = register(a, mapped, base + 0x24)?;
        let task = register(a, mapped, base + 0x20)?;
        // AHCI 1.3.1: the reset pair (sections 3.3.8–9), or a disk that has announced itself
        // while FRE is off. Then the status is 80h or FFh (5.3.2.4), the first frame may have
        // set only the signature (5.3.2.7), and FRE brings the real status (5.3.2.8).
        let cold = (signature == u32::MAX && task == 0x7f)
            || (matches!(signature, u32::MAX | 0x101) && matches!(task & 0xff, 0x80 | 0xff));
        let ready = signature == 0x101 && task & u32::from(NOT_READY) == 0;
        if link & 0xf0f != 0x103 || register(a, mapped, base + 0x28)? != link || (!cold && !ready) {
            return Err(Error::Preflight);
        }
        if register(a, mapped, 0xc)? != implemented
            || register(a, mapped, 4)? & 0x8000_0001 != 0x8000_0000
            || a.command() != Some(pci)
        {
            return Err(Error::Preflight);
        }
        let aperture = a.aperture();
        let end = aperture
            .start
            .checked_add(aperture.bytes)
            .filter(|_| aperture.bytes != 0)
            .ok_or(Error::Pool)?;
        let physical = PAGES.map(|p| a.physical(p));
        for (index, address) in physical.iter().copied().enumerate() {
            let page_end = address.checked_add(PAGE_BYTES).ok_or(Error::Pool)?;
            if address & (PAGE_BYTES - 1) != 0
                || address < aperture.start
                || page_end > end
                || (!status.supports_64_bit && page_end > 1 << 32)
                || physical[..index].contains(&address)
            {
                return Err(Error::Pool);
            }
        }
        Ok((mapped, aperture, physical, pci, status.supports_64_bit))
    }
    fn access(&mut self) -> &mut A {
        self.access.as_mut().unwrap()
    }
    fn reg(&mut self, offset: u32) -> Result<u32, Error> {
        let mapped = self.mapped;
        register(self.access(), mapped, offset)
    }
    fn set(&mut self, offset: u32, value: u32) -> Result<(), Error> {
        if u64::from(offset) + 4 > self.mapped {
            return Err(Error::Preflight);
        }
        if self.access().write32(offset, value) {
            Ok(())
        } else {
            Err(Error::Io)
        }
    }
    fn initialize(&mut self) -> Result<(), Error> {
        for page in PAGES {
            if !self.access().zero(page) {
                return Err(Error::Io);
            }
        }
        for (offset, page) in [(0, Page::List), (8, Page::Fis)] {
            let address = self.physical[page as usize];
            self.set(self.base + offset, address as u32)?;
            self.set(self.base + offset + 4, (address >> 32) as u32)?;
        }
        self.set(self.base + 0x14, 0)?;
        self.set(self.base + 0x10, u32::MAX)?;
        self.set(self.base + 0x30, u32::MAX)?;
        self.access().publish();
        let command = self.pci_command | 4;
        if !self.access().set_command(command) || self.access().command() != Some(command) {
            return Err(Error::Io);
        }
        let cmd = self.reg(self.base + 0x18)?;
        self.set(self.base + 0x18, cmd | 0x10)?;
        if self.reg(self.base + 0x18)? & 0x10 == 0 {
            return Err(Error::Status);
        }
        // Receive the initial D2H FIS before starting commands (§10.1.2/10.3.1).
        self.wait_ready()?;
        let cmd = self.reg(self.base + 0x18)?;
        self.set(self.base + 0x18, cmd | 1)?;
        if self.reg(self.base + 0x18)? & 0x11 != 0x11 {
            return Err(Error::Status);
        }
        Ok(())
    }
    fn wait_ready(&mut self) -> Result<(), Error> {
        let mut deadline = Deadline::new(self.access(), READY_LIMIT_MS);
        loop {
            let over = deadline.over(self.access());
            if self.reg(4)? & 0x8000_0001 != 0x8000_0000
                || self.reg(self.base + 0x28)? & 0xf0f != 0x103
                || self.reg(self.base + 0x38)? != 0
                || self.reg(self.base + 0x34)? != 0
                || self.reg(self.base + 0x10)? & ERRORS != 0
                || self.reg(self.base + 0x30)? != 0
            {
                return Err(Error::Status);
            }
            let signature = self.reg(self.base + 0x24)?;
            let task = self.reg(self.base + 0x20)?;
            if signature == 0x101 && task & u32::from(NOT_READY) == 0 {
                return Ok(());
            }
            // While the disk is busy the other status bits have no meaning.
            if !matches!(signature, 0x101 | u32::MAX) || (task & 0x81 == 1 && task != 0x7f) {
                return Err(Error::Status);
            }
            if over {
                return Err(Error::Timeout);
            }
            core::hint::spin_loop();
        }
    }
    fn layout(&self, bytes: usize) -> command::Layout {
        command::Layout {
            aperture: self.aperture,
            table: command::Range {
                start: self.physical[2],
                bytes: 144,
            },
            data: command::Range {
                start: self.physical[3],
                bytes: bytes as u64,
            },
            supports_64_bit: self.wide,
        }
    }
    fn execute(
        &mut self,
        descriptor: command::Descriptor,
        bytes: usize,
        input: Option<&[u8]>,
        protocol: Protocol,
        limit_ms: u64,
    ) -> Result<(), Error> {
        if self.faulted {
            return Err(Error::Uncertain);
        }
        let result = self.execute_inner(descriptor, bytes, input, protocol, limit_ms);
        if result.is_err() {
            self.faulted = true;
        }
        result
    }
    fn execute_inner(
        &mut self,
        descriptor: command::Descriptor,
        bytes: usize,
        input: Option<&[u8]>,
        protocol: Protocol,
        limit_ms: u64,
    ) -> Result<(), Error> {
        let expected = self.pci_command | 4;
        if self.access().command() != Some(expected)
            || self.reg(4)? & 0x8000_0001 != 0x8000_0000
            || self.reg(self.base + 0x18)? & 0x11 != 0x11
            || self.reg(self.base + 0x38)? != 0
            || self.reg(self.base + 0x34)? != 0
            || self.reg(self.base + 0x20)? & u32::from(NOT_READY) != 0
            || self.reg(self.base + 0x28)? & 0xf0f != 0x103
            || self.reg(self.base + 0x24)? != 0x101
            || self.reg(self.base + 0x30)? != 0
        {
            return Err(Error::Status);
        }
        if !self.access().zero(Page::Data)
            || !self.access().zero(Page::Fis)
            || !self.access().store(Page::List, 0, &descriptor.header)
            || !self.access().store(Page::Table, 0, &descriptor.table)
        {
            return Err(Error::Io);
        }
        if let Some(input) = input {
            if input.len() != bytes || !self.access().store(Page::Data, 0, input) {
                return Err(Error::Io);
            }
        }
        self.set(self.base + 0x10, u32::MAX)?;
        self.access().publish();
        self.active_control()?;
        let mut deadline = Deadline::new(self.access(), limit_ms);
        self.set(self.base + 0x38, 1)?;
        loop {
            let over = deadline.over(self.access());
            self.active_control()?;
            let ci = self.reg(self.base + 0x38)?;
            if ci & !1 != 0
                || self.reg(self.base + 0x34)? != 0
                || self.reg(self.base + 0x10)? & ERRORS != 0
                || self.reg(self.base + 0x20)? & 1 != 0
            {
                return Err(Error::Status);
            }
            if ci == 0 {
                if self.reg(self.base + 0x20)? & u32::from(FAILED) != 0
                    || self.reg(self.base + 0x30)? != 0
                {
                    return Err(Error::Status);
                }
                self.access().publish();
                self.active_control()?;
                let mut count = [0; 4];
                let mut received = [0; 0x54];
                if !self.access().load(Page::List, 4, &mut count)
                    || !self.access().load(Page::Fis, 0, &mut received)
                {
                    return Err(Error::Io);
                }
                if u32::from_le_bytes(count) != bytes as u32
                    || !protocol.ended_well(&received, bytes)
                {
                    return Err(Error::Status);
                }
                return Ok(());
            }
            if over {
                return Err(Error::Timeout);
            }
            core::hint::spin_loop();
        }
    }
    fn active_control(&mut self) -> Result<(), Error> {
        if self.access().command() != Some(self.pci_command | 4)
            || self.reg(4)? & 0x8000_0001 != 0x8000_0000
            || self.reg(self.base + 0x18)? & 0x11 != 0x11
        {
            return Err(Error::Status);
        }
        Ok(())
    }
    pub fn identify(&mut self) -> Result<command::Geometry, Error> {
        self.geometry = None;
        let descriptor = command::identify(self.layout(512)).map_err(|_| Error::Request)?;
        self.execute(descriptor, 512, None, Protocol::PioIn, COMMAND_LIMIT_MS)?;
        let mut bytes = [0; 512];
        if !self.access().load(Page::Data, 0, &mut bytes) {
            self.faulted = true;
            return Err(Error::Io);
        }
        let geometry = command::parse_identify(&bytes).map_err(|_| Error::Geometry)?;
        self.geometry = Some(geometry);
        Ok(geometry)
    }
    pub fn read(&mut self, lba: u64, count: u16, out: &mut [u8]) -> Result<(), Error> {
        let geometry = self.geometry.ok_or(Error::Geometry)?;
        let bytes = usize::from(count)
            .checked_mul(geometry.sector_bytes() as usize)
            .ok_or(Error::Request)?;
        if bytes != out.len() || bytes > 4096 {
            return Err(Error::Request);
        }
        let descriptor =
            command::read(self.layout(bytes), geometry, lba, count).map_err(|_| Error::Request)?;
        self.execute(descriptor, bytes, None, Protocol::Dma, COMMAND_LIMIT_MS)?;
        let mut data = [0; 4096];
        if !self.access().load(Page::Data, 0, &mut data[..bytes]) {
            self.faulted = true;
            return Err(Error::Io);
        }
        out.copy_from_slice(&data[..bytes]);
        Ok(())
    }
    fn wait_clear(&mut self, mask: u32) -> Result<(), Error> {
        let mut deadline = Deadline::new(self.access(), STOP_LIMIT_MS);
        loop {
            let over = deadline.over(self.access());
            if self.reg(self.base + 0x18)? & mask == 0 {
                return Ok(());
            }
            if over {
                return Err(Error::Timeout);
            }
            core::hint::spin_loop();
        }
    }
    fn quiesce(&mut self) -> Result<(), Error> {
        let pci = self.access().command().ok_or(Error::Io)?;
        if pci == u16::MAX
            || pci & !4 != self.pci_command
            || self.reg(4)? & 0x8000_0001 != 0x8000_0000
        {
            return Err(Error::Uncertain);
        }

        let cmd = self.reg(self.base + 0x18)?;
        self.set(self.base + 0x18, cmd & !1)?;
        self.wait_clear(1 << 15)?;
        let cmd = self.reg(self.base + 0x18)?;
        self.set(self.base + 0x18, cmd & !0x10)?;
        self.wait_clear(1 << 14)?;
        let command = self.access().command().ok_or(Error::Io)?;
        if command == u16::MAX || command & !4 != self.pci_command {
            return Err(Error::Uncertain);
        }
        let stopped_command = self.pci_command;
        if !self.access().set_command(stopped_command)
            || self.access().command() != Some(stopped_command)
        {
            return Err(Error::Io);
        }
        self.access().publish();
        if self.reg(self.base + 0x18)? & ENGINE != 0
            || self.reg(self.base + 0x38)? != 0
            || self.reg(self.base + 0x34)? != 0
        {
            return Err(Error::Status);
        }
        if self.reg(4)? & 0x8000_0001 != 0x8000_0000
            || self.access().command() != Some(stopped_command)
        {
            return Err(Error::Uncertain);
        }
        Ok(())
    }
    pub fn finish(mut self) -> Result<A, (Error, Self)> {
        match self.quiesce() {
            Ok(()) => Ok(self.access.take().unwrap()),
            Err(e) => Err((e, self)),
        }
    }
}
impl<A: WriteAccess> Writer<A> {
    /// Consumes an already identified Reader. Refusal returns the unchanged Reader;
    /// no new DMA, register or PCI mutation is performed during this conversion.
    pub fn from_identified(reader: Reader<A>) -> Result<Self, (WriteError, Reader<A>)> {
        if let Err(error) = Self::admission(&reader) {
            return Err((error, reader));
        }
        Ok(Self { reader })
    }
    fn admission(reader: &Reader<A>) -> Result<command::Geometry, WriteError> {
        if !reader.access.as_ref().unwrap().write_authorized() {
            return Err(WriteError::Denied);
        }
        if reader.faulted {
            return Err(WriteError::Refused(Error::Uncertain));
        }
        let geometry = reader
            .geometry
            .ok_or(WriteError::Refused(Error::Geometry))?;
        if !geometry.write_flush_supported() {
            return Err(WriteError::Unsupported);
        }
        Ok(geometry)
    }
    pub fn write(&mut self, lba: u64, count: u16, input: &[u8]) -> Result<(), WriteError> {
        let geometry = Self::admission(&self.reader)?;
        let bytes = usize::from(count)
            .checked_mul(geometry.sector_bytes() as usize)
            .ok_or(WriteError::Refused(Error::Request))?;
        if bytes != input.len() || bytes > 4096 {
            return Err(WriteError::Refused(Error::Request));
        }
        let descriptor = command::write(self.reader.layout(bytes), geometry, lba, count)
            .map_err(|_| WriteError::Refused(Error::Request))?;
        self.reader
            .execute(
                descriptor,
                bytes,
                Some(input),
                Protocol::Dma,
                COMMAND_LIMIT_MS,
            )
            .map_err(WriteError::Uncertain)
    }
    /// Always issues a real FLUSH CACHE EXT; absence of a reported cache does not
    /// silently turn this into a successful no-op. A flush that
    /// takes longer than its limit remains an uncertain outcome.
    pub fn flush(&mut self) -> Result<(), WriteError> {
        let geometry = Self::admission(&self.reader)?;
        let descriptor = command::flush(self.reader.layout(0), geometry)
            .map_err(|_| WriteError::Refused(Error::Request))?;
        self.reader
            .execute(descriptor, 0, None, Protocol::Dma, FLUSH_LIMIT_MS)
            .map_err(WriteError::Uncertain)
    }
    pub fn read(&mut self, lba: u64, count: u16, out: &mut [u8]) -> Result<(), Error> {
        self.reader.read(lba, count, out)
    }
    pub fn finish(self) -> Result<A, (Error, Self)> {
        self.reader
            .finish()
            .map_err(|(error, reader)| (error, Self { reader }))
    }
}
impl<A: Access> Drop for Reader<A> {
    fn drop(&mut self) {
        // Uncertain DMA owns its pages until explicit platform recovery/poweroff.
        if let Some(access) = self.access.take() {
            core::mem::forget(access);
        }
    }
}
