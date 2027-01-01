#![no_std]
#![forbid(unsafe_code)]
//! Caller-owned HDA controller (Intel HDA 1.0a): take-over in any state that the firmware left,
//! typed codec commands, in [`codec`] the way from a converter to an output, and in [`stream`] one
//! output stream. [`card::Card`] puts them together for a caller.
//! Setup mutates PCI/MMIO and DMA memory; numeric layouts are not authority.
//! No capture or DMA isolation is provided.
use core::mem::ManuallyDrop;
pub use stream::Counts;

pub mod card;
pub mod codec;
pub mod stream;

const PAGE: u64 = 4096;
const CRST: u32 = 1;
const RUN: u8 = 2;
/// Run and reset bit of a stream.
const STREAM_BUSY: u8 = RUN | 1;
/// Shortest link reset (5.5.1.2).
const RESET_US: u64 = 100;
/// 25 frames in which a codec must report itself (4.3).
const CENSUS_US: u64 = 521;
// Poll local response status while global and PCI interrupt delivery stay masked.
const RIRB_ACTIVE: u8 = RUN | 1;
const BME: u16 = 4;
const CORB: u64 = 0x40;
const RIRB: u64 = 0x50;
/// Second word of a response slot before the controller writes it. In a real
/// response its reserved bits are zero.
const EMPTY: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Layout,
    Ownership,
    Unsupported,
    State,
    Request,
    Readback,
    Clock,
    Budget,
    Timeout,
    Index,
    Response,
    Overrun,
    /// The output stream stopped by itself or stands still.
    Stream,
}

/// Exact BAR span and disjoint coherent, pinned/mapped pages: two rings, the list of the stream and
/// its sound. The controller writes only the response ring.
/// Validation proves shape only, never ownership, coherency or a device grant.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Layout {
    bar_bytes: u64,
    corb: u64,
    rirb: u64,
    list: u64,
    sound: [u64; stream::PAGES],
}
impl Layout {
    pub fn new(
        bar_bytes: u64,
        corb: u64,
        rirb: u64,
        list: u64,
        sound: [u64; stream::PAGES],
    ) -> Result<Self, Error> {
        let layout = Self {
            bar_bytes,
            corb,
            rirb,
            list,
            sound,
        };
        let wrong = |(at, page): (usize, u64)| {
            page == 0
                || !page.is_multiple_of(PAGE)
                || page.checked_add(PAGE).is_none()
                || layout.pages().take(at).any(|other| other == page)
        };
        if bar_bytes < 0x80 || layout.pages().enumerate().any(wrong) {
            return Err(Error::Layout);
        }
        Ok(layout)
    }
    fn pages(&self) -> impl Iterator<Item = u64> {
        [self.corb, self.rirb, self.list]
            .into_iter()
            .chain(self.sound)
    }
}
/// Caller-selected operation time and poll limits, not physical timing claims.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Budget {
    timeout_us: u64,
    max_polls: u32,
}
impl Budget {
    pub fn new(timeout_us: u64, max_polls: u32) -> Result<Self, Error> {
        if timeout_us == 0 || max_polls == 0 {
            return Err(Error::Budget);
        }
        Ok(Self {
            timeout_us,
            max_polls,
        })
    }
}
/// What `Verb::Parameter` can ask (7.3.4).
#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Parameter {
    VendorId = 0x00,
    RevisionId = 0x02,
    SubNodeCount = 0x04,
    FunctionGroupType = 0x05,
    WidgetCapabilities = 0x09,
    Rates = 0x0a,
    Formats = 0x0b,
    PinCapabilities = 0x0c,
    InputAmplifier = 0x0d,
    ConnectionListLength = 0x0e,
    OutputAmplifier = 0x12,
}
/// The only commands that a codec can get (7.3.3). There is no raw verb: nothing here can reach
/// the maker's own settings or the stored pin labels, or turn on the input of a pin.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Verb {
    Parameter(Parameter),
    /// Entries from this index on.
    ConnectionList(u8),
    Connection,
    SetConnection(u8),
    Power,
    /// Fully on (D0).
    PowerOn,
    PinLabel,
    PinSense,
    PinControl,
    /// The output path of a pin on or off, with or without its headphone amplifier. The input path
    /// and its reference voltage are always off.
    SetPinControl {
        output: bool,
        headphones: bool,
    },
    ExternalAmplifier,
    /// External amplifier on; the other two bits as they were read.
    ExternalAmplifierOn(u8),
    /// Both channels of an output amplifier at this step.
    OutputGain(u8),
    /// Both channels of one input amplifier; `None` mutes it at its lowest step.
    InputGain(u8, Option<u8>),
    Format,
    /// 48 kHz, 16 bit, stereo: the only format.
    SetFormat,
    Stream,
    /// Link stream of a converter, from its channel 0. Stream 0 is none.
    SetStream(u8),
    FunctionReset,
}
/// 48 kHz, 16 bit, two channels (3.3.41).
const FORMAT: u16 = 1 << 4 | 1;
impl Verb {
    /// The low 20 bits of a command.
    fn encode(self) -> u32 {
        let short = |verb: u32, payload: u8| verb << 8 | u32::from(payload);
        let long = |verb: u32, payload: u16| verb << 16 | u32::from(payload);
        match self {
            Self::Parameter(parameter) => short(0xf00, parameter as u8),
            Self::ConnectionList(index) => short(0xf02, index),
            Self::Connection => short(0xf01, 0),
            Self::SetConnection(index) => short(0x701, index),
            Self::Power => short(0xf05, 0),
            Self::PowerOn => short(0x705, 0),
            Self::PinLabel => short(0xf1c, 0),
            Self::PinSense => short(0xf09, 0),
            Self::PinControl => short(0xf07, 0),
            Self::SetPinControl { output, headphones } => {
                short(0x707, u8::from(output) << 6 | u8::from(headphones) << 7)
            }
            Self::ExternalAmplifier => short(0xf0c, 0),
            Self::ExternalAmplifierOn(before) => short(0x70c, before & 5 | 2),
            Self::OutputGain(step) => long(3, 0xb000 | u16::from(step & 0x7f)),
            Self::InputGain(input, step) => long(
                3,
                0x7000
                    | u16::from(input & 15) << 8
                    | step.map_or(0x80, |step| u16::from(step & 0x7f)),
            ),
            Self::Format => long(0xa, 0),
            Self::SetFormat => long(2, FORMAT),
            Self::Stream => short(0xf06, 0),
            Self::SetStream(stream) => short(0x706, (stream & 15) << 4),
            Self::FunctionReset => short(0x7ff, 0),
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Progress {
    Pending,
    Ready {
        codecs: u16,
    },
    Response(u32),
    /// The codec took no notice of the command in time. It is no longer in the list; the others go on.
    Silent,
    Stopped,
}

/// Trusted adapter for one function that nothing else uses any more, its BAR and the
/// coherent pages of `Layout`. `owned` validates the live exclusive configuration/DMA
/// ownership generation; its numeric argument alone grants nothing. Register
/// operations are volatile, DMA is coherent and `barrier` orders publication and
/// observations. I/O failures must not be replaced by invented values.
/// Adapter I/O failure must terminate the owning execution environment. An
/// unwind may reach its external termination guard, but must never be caught
/// to reuse this controller: unwinding bypasses its returned-error latch.
/// Pages/mappings remain pinned even after errors, Drop and observed stop. Only
/// the external fixture guard can destroy the synthetic machine, after kill AND
/// wait. This interface cannot establish posted-DMA drain or release authority.
pub trait Access {
    fn owned(&self, generation: u64) -> bool;
    fn pci_command(&self) -> u16;
    fn pci_write_command(&mut self, value: u16);
    fn read8(&self, offset: u64) -> u8;
    fn read16(&self, offset: u64) -> u16;
    fn read32(&self, offset: u64) -> u32;
    fn write8(&mut self, offset: u64, value: u8);
    fn write16(&mut self, offset: u64, value: u16);
    fn write32(&mut self, offset: u64, value: u32);
    fn dma_read32(&self, address: u64) -> u32;
    fn dma_write32(&mut self, address: u64, value: u32);
    fn barrier(&self);
    fn now_us(&self) -> u64;
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Phase {
    New,
    Wake,
    Halt,
    Enter,
    Hold,
    Reset,
    Settle,
    RpSet,
    RpClear,
    RirbReset,
    Starting,
    Ready,
    Command,
    Stop,
    Stopped,
    Failed,
}

/// One operation and one command at a time. Access is retained immediately,
/// including on Drop; no API extracts it, releases pages or restarts execution.
pub struct Controller<A: Access> {
    access: ManuallyDrop<A>,
    layout: Layout,
    generation: u64,
    phase: Phase,
    error: Option<Error>,
    last_time: Option<u64>,
    deadline: u64,
    polls: u32,
    reset_since: u64,
    streams: u16,
    gcap: u16,
    codecs: u16,
    corb_size: u16,
    rirb_size: u16,
    corb_wp: u16,
    rirb_rp: u16,
    pending_codec: u8,
    /// Codecs that were silent and may still answer once.
    late: u16,
    entered: bool,
    stream: stream::Stream,
}
impl<A: Access> Controller<A> {
    /// Infallible and I/O-free; the already validated layout grants no access.
    pub fn new(access: A, layout: Layout, generation: u64) -> Self {
        Self {
            access: ManuallyDrop::new(access),
            layout,
            generation,
            phase: Phase::New,
            error: None,
            last_time: None,
            deadline: 0,
            polls: 0,
            reset_since: 0,
            streams: 0,
            gcap: 0,
            codecs: 0,
            corb_size: 0,
            rirb_size: 0,
            corb_wp: 0,
            rirb_rp: 0,
            pending_codec: 0,
            late: 0,
            entered: false,
            stream: stream::Stream::OFF,
        }
    }
    pub const fn codecs(&self) -> u16 {
        self.codecs
    }
    pub const fn error(&self) -> Option<Error> {
        self.error
    }
    fn record<T>(&mut self, result: Result<T, Error>) -> Result<T, Error> {
        if let Err(error) = result {
            self.error = Some(error);
            self.phase = Phase::Failed;
            // The ring would play on and repeat until the caller comes with `stop`.
            if !self.stream.is_off() {
                let _ = self.w8(self.stream_register(0), 0);
            }
        }
        result
    }
    fn owner(&self) -> Result<(), Error> {
        if self.access.owned(self.generation) {
            Ok(())
        } else {
            Err(Error::Ownership)
        }
    }
    fn clock(&mut self) -> Result<u64, Error> {
        let now = self.access.now_us();
        if self.last_time.is_some_and(|last| now < last) {
            return Err(Error::Clock);
        }
        self.last_time = Some(now);
        Ok(now)
    }
    fn operation(&mut self, budget: Budget) -> Result<(), Error> {
        self.owner()?;
        self.deadline = self.clock()?.saturating_add(budget.timeout_us);
        self.polls = budget.max_polls;
        Ok(())
    }
    fn w8(&mut self, offset: u64, value: u8) -> Result<(), Error> {
        self.owner()?;
        self.access.write8(offset, value);
        Ok(())
    }
    fn w16(&mut self, offset: u64, value: u16) -> Result<(), Error> {
        self.owner()?;
        self.access.write16(offset, value);
        Ok(())
    }
    fn w32(&mut self, offset: u64, value: u32) -> Result<(), Error> {
        self.owner()?;
        self.access.write32(offset, value);
        Ok(())
    }
    fn pci(&mut self, command: u16) -> Result<(), Error> {
        self.owner()?;
        self.access.pci_write_command(command);
        if self.access.pci_command() != command {
            return Err(Error::Readback);
        }
        Ok(())
    }
    fn capabilities(&self) -> Result<(u16, u16), Error> {
        let cap = self.access.read16(0);
        let streams = (cap >> 12) + (cap >> 8 & 15) + (cap >> 3 & 31);
        if self.access.read8(3) != 1
            || self.access.read8(2) != 0
            || cap >> 1 & 3 == 3
            || streams > 30
        {
            return Err(Error::Unsupported);
        }
        // Validate the entire advertised span before the first stream access.
        if 0x80u64
            .checked_add(u64::from(streams) * 0x20)
            .is_none_or(|end| end > self.layout.bar_bytes)
        {
            return Err(Error::Layout);
        }
        if cap & 1 == 0 && self.layout.pages().any(|page| page + PAGE > 1u64 << 32) {
            return Err(Error::Unsupported);
        }
        Ok((cap, streams))
    }
    fn streams_stopped(&self, count: u16) -> bool {
        (0..count)
            .filter(|&n| self.stream.is_off() || n != self.output())
            .all(|n| self.access.read8(0x80 + u64::from(n) * 0x20) & STREAM_BUSY == 0)
    }
    /// Takes the controller over in whatever state it was left. Its access to memory goes off
    /// first and comes back only after a complete reset, with the addresses of `Layout`.
    pub fn start(&mut self, budget: Budget) -> Result<(), Error> {
        if self.phase != Phase::New {
            return Err(Error::State);
        }
        let result = self.start_inner(budget);
        self.record(result)
    }
    fn start_inner(&mut self, budget: Budget) -> Result<(), Error> {
        self.operation(budget)?;
        let command = self.access.pci_command();
        if command == u16::MAX {
            return Err(Error::Unsupported);
        }
        self.entered = true;
        self.pci((command | 0x402) & !(BME | 1))?;
        (self.gcap, self.streams) = self.capabilities()?;
        if self.access.read32(8) & CRST == 0 {
            // In reset nothing else takes a write, and a stale codec list could not be cleared.
            self.w32(8, CRST)?;
            self.phase = Phase::Wake;
            return Ok(());
        }
        self.halt()
    }
    /// Turns off everything that could still run for the firmware (3.3.7, 4.5.4).
    fn halt(&mut self) -> Result<(), Error> {
        self.w32(8, CRST)?;
        self.w32(0x20, 0)?;
        self.w16(0x0c, 0)?;
        self.w32(0x70, 0)?;
        self.w8(0x4c, 0)?;
        self.w8(0x5c, 0)?;
        for stream in 0..self.streams {
            self.w8(0x80 + u64::from(stream) * 0x20, 0)?;
        }
        self.phase = Phase::Halt;
        Ok(())
    }
    fn size(value: u8) -> Result<(u16, u8), Error> {
        let caps = value >> 4;
        if caps == 0 || caps & 8 != 0 || value & 12 != 0 {
            return Err(Error::Unsupported);
        }
        if caps & 4 != 0 {
            Ok((256, 2))
        } else if caps & 2 != 0 {
            Ok((16, 1))
        } else {
            Ok((2, 0))
        }
    }
    fn setup_rings(&mut self) -> Result<(), Error> {
        let c = self.access.read8(0x4e);
        let r = self.access.read8(0x5e);
        let (cs, cv) = Self::size(c)?;
        let (rs, rv) = Self::size(r)?;
        self.corb_size = cs;
        self.rirb_size = rs;
        self.w8(0x4e, cv)?;
        self.w8(0x5e, rv)?;
        if self.access.read8(0x4e) != (c & 0xf0 | cv) || self.access.read8(0x5e) != (r & 0xf0 | rv)
        {
            return Err(Error::Readback);
        }
        for (page, bytes) in [
            (self.layout.corb, u64::from(cs) * 4),
            (self.layout.rirb, u64::from(rs) * 8),
        ] {
            for offset in (0..bytes).step_by(4) {
                self.owner()?;
                self.access.dma_write32(page + offset, 0);
            }
        }
        for (offset, address) in [(CORB, self.layout.corb), (RIRB, self.layout.rirb)] {
            self.w32(offset + 4, (address >> 32) as u32)?;
            self.w32(offset, address as u32)?;
            if self.access.read32(offset) != address as u32
                || self.access.read32(offset + 4) != (address >> 32) as u32
            {
                return Err(Error::Readback);
            }
        }
        self.w16(0x48, 0)?;
        if self.access.read16(0x48) != 0 {
            return Err(Error::Readback);
        }
        self.w16(0x4a, 1 << 15)?;
        self.phase = Phase::RpSet;
        Ok(())
    }
    fn index(&self, offset: u64, size: u16) -> Result<u16, Error> {
        let index = self.access.read16(offset);
        if index & !0xff != 0 || index >= size {
            Err(Error::Index)
        } else {
            Ok(index)
        }
    }
    fn inactive(&self) -> Result<(), Error> {
        self.masked(false)?;
        if self.access.read16(0) != self.gcap
            || self.access.read32(8) != CRST
            || self.access.read8(0x4c) != 0
            || self.access.read8(0x5c) != 0
            || self.access.read32(0x70) & 1 != 0
            || !self.streams_stopped(self.streams)
        {
            return Err(Error::Readback);
        }
        Ok(())
    }
    fn running(&self) -> Result<(), Error> {
        self.masked(true)?;
        if self.access.read16(0) != self.gcap
            || self.access.read32(8) != CRST
            || self.access.read8(0x4c) != RUN
            || self.access.read8(0x5c) != RIRB_ACTIVE
            || self.access.read32(0x70) & 1 != 0
            || !self.streams_stopped(self.streams)
        {
            return Err(Error::Readback);
        }
        let c = self.access.read8(0x4d);
        let r = self.access.read8(0x5d);
        if c & !1 != 0 || r & !5 != 0 {
            return Err(Error::Readback);
        }
        if c & 1 != 0 || r & 4 != 0 {
            return Err(Error::Overrun);
        }
        Ok(())
    }
    fn unanswered(&self) -> Result<bool, Error> {
        self.running()?;
        // In a ring of two, a late answer and the next one would look like none.
        Ok(self.rirb_size > 2
            && self.index(0x4a, self.corb_size)? == self.corb_wp
            && self.unread()? <= self.late.count_ones() as u16)
    }
    fn unread(&self) -> Result<u16, Error> {
        let wp = self.index(0x58, self.rirb_size)?;
        Ok((wp + self.rirb_size - self.rirb_rp) % self.rirb_size)
    }
    fn masked(&self, bus_master: bool) -> Result<(), Error> {
        let expected = 0x402 | if bus_master { BME } else { 0 };
        if self.access.pci_command() & 0x407 != expected
            || self.access.read32(0x20) != 0
            || self.access.read16(0x0c) != 0
        {
            return Err(Error::Readback);
        }
        Ok(())
    }
    /// One typed command for one part of a codec that reported itself.
    pub fn command(
        &mut self,
        codec: u8,
        node: u8,
        verb: Verb,
        budget: Budget,
    ) -> Result<(), Error> {
        if self.phase != Phase::Ready || self.error.is_some() {
            return Err(Error::State);
        }
        if codec > 14 || node > 0x7f || self.codecs & (1 << codec) == 0 {
            return Err(Error::Request);
        }
        let result = self.request(codec, node, verb, budget);
        self.record(result)
    }
    fn request(&mut self, codec: u8, node: u8, verb: Verb, budget: Budget) -> Result<(), Error> {
        self.operation(budget)?;
        self.running()?;
        if self.index(0x4a, self.corb_size)? != self.corb_wp
            || self.index(0x48, self.corb_size)? != self.corb_wp
            || self.unread()? > self.late.count_ones() as u16
        {
            return Err(Error::Index);
        }
        // The bit may also come without a response, so a leftover one is no fault.
        self.w8(0x5d, 1)?;
        // The slots before this one are still marked, for the answers that may come late.
        let slot = (self.rirb_rp + 1 + self.late.count_ones() as u16) % self.rirb_size;
        self.owner()?;
        self.access
            .dma_write32(self.layout.rirb + u64::from(slot) * 8 + 4, EMPTY);
        let next = (self.corb_wp + 1) % self.corb_size;
        let command = u32::from(codec) << 28 | u32::from(node) << 20 | verb.encode();
        self.owner()?;
        self.access
            .dma_write32(self.layout.corb + u64::from(next) * 4, command);
        self.access.barrier();
        self.w16(0x48, next)?;
        if self.access.read16(0x48) != next {
            return Err(Error::Readback);
        }
        self.corb_wp = next;
        self.pending_codec = codec;
        self.phase = Phase::Command;
        Ok(())
    }
    /// Observed stop only, including after failure. This never releases/reuses pins,
    /// establishes a DMA drain, clears a terminal error or permits reinitialization.
    pub fn stop(&mut self, budget: Budget) -> Result<(), Error> {
        if self.phase == Phase::Stopped || !self.entered {
            return Err(Error::State);
        }
        let result = self.stop_inner(budget);
        self.record(result)
    }
    fn stop_inner(&mut self, budget: Budget) -> Result<(), Error> {
        // Take DMA away before trusting the clock or anything that the controller reports.
        if !self.stream.is_off() {
            self.w8(self.stream_register(0), 0)?;
        }
        self.w8(0x4c, 0)?;
        self.w8(0x5c, 0)?;
        self.pci(self.access.pci_command() & !BME)?;
        self.operation(budget)?;
        let (capabilities, streams) = self.capabilities()?;
        // Another count would leave streams out of the check.
        if self.gcap != 0 && capabilities != self.gcap {
            return Err(Error::Readback);
        }
        self.streams = streams;
        self.phase = Phase::Stop;
        Ok(())
    }
    /// For a computer that stops now, such as after a fault of the kernel: the stream goes round its
    /// ring by itself and would repeat the last sound for ever. Checks nothing and waits for nothing;
    /// afterwards the controller stays closed.
    pub fn cut(&mut self) {
        if self.entered {
            // Without an output stream that register can lie outside the mapped span.
            if self.gcap >> 12 != 0 {
                let control = self.stream_register(0);
                self.access.write8(control, 0);
            }
            let command = self.access.pci_command();
            self.access.pci_write_command(command & !BME);
        }
        self.error = self.error.or(Some(Error::State));
        self.phase = Phase::Failed;
    }
    pub fn poll(&mut self) -> Result<Progress, Error> {
        if self.phase == Phase::Failed {
            return Err(self.error.unwrap_or(Error::State));
        }
        if matches!(self.phase, Phase::New | Phase::Ready | Phase::Stopped) {
            return Err(Error::State);
        }
        let result = self.poll_inner();
        self.record(result)
    }
    fn poll_inner(&mut self) -> Result<Progress, Error> {
        self.owner()?;
        let now = self.clock()?;
        // An answer or a stop that is there counts, also when the caller comes late. Everything else
        // would start a next step, so there the limit comes first.
        let expired = now > self.deadline || self.polls == 0;
        let progress = if expired && !matches!(self.phase, Phase::Command | Phase::Stop) {
            Progress::Pending
        } else {
            self.advance(now)?
        };
        if progress != Progress::Pending {
            return Ok(progress);
        }
        let error = if now > self.deadline {
            Error::Timeout
        } else if self.polls == 0 {
            Error::Budget
        } else {
            self.polls -= 1;
            return Ok(progress);
        };
        // Another codec may sleep, such as the one of a screen. Only a command that left
        // without any answer counts; anything half-finished is a fault of the controller.
        if self.phase == Phase::Command && self.unanswered()? {
            self.codecs &= !(1 << self.pending_codec);
            self.late |= 1 << self.pending_codec;
            self.phase = Phase::Ready;
            return Ok(Progress::Silent);
        }
        Err(error)
    }
    fn advance(&mut self, now: u64) -> Result<Progress, Error> {
        if matches!(
            self.phase,
            Phase::Settle | Phase::RpSet | Phase::RpClear | Phase::RirbReset
        ) {
            self.inactive()?;
        }
        match self.phase {
            Phase::Wake => {
                if self.access.read32(8) & CRST != 0 {
                    self.halt()?;
                }
            }
            Phase::Halt => {
                self.masked(false)?;
                // Nothing may run when the reset begins (3.3.7).
                if self.access.read32(8) == CRST
                    && self.access.read8(0x4c) & RUN == 0
                    && self.access.read8(0x5c) & RUN == 0
                    && self.access.read32(0x70) & 1 == 0
                    && self.streams_stopped(self.streams)
                {
                    // The codec list survives a reset (3.3.9): without this it can name absent codecs.
                    self.w16(0x0e, 0x7fff)?;
                    self.w32(8, 0)?;
                    self.phase = Phase::Enter;
                }
            }
            Phase::Enter => {
                if self.access.read32(8) & CRST == 0 {
                    self.reset_since = self.clock()?;
                    self.phase = Phase::Hold;
                }
            }
            Phase::Hold => {
                if now.saturating_sub(self.reset_since) >= RESET_US {
                    self.w32(8, CRST)?;
                    self.phase = Phase::Reset;
                }
            }
            Phase::Reset => {
                let control = self.access.read32(8);
                if control & !CRST != 0 {
                    return Err(Error::Readback);
                }
                if control == CRST {
                    // Counted from after the read: the caller may have been held up.
                    self.reset_since = self.clock()?;
                    self.phase = Phase::Settle;
                }
            }
            Phase::Settle => {
                if now.saturating_sub(self.reset_since) >= CENSUS_US {
                    if self.access.read32(8) != CRST {
                        return Err(Error::Readback);
                    }
                    let codecs = self.access.read16(0x0e);
                    if codecs & 0x8000 != 0 {
                        return Err(Error::Readback);
                    }
                    self.codecs = codecs;
                    self.setup_rings()?;
                }
            }
            Phase::RpSet => {
                let rp = self.access.read16(0x4a);
                if rp & !0x8000 != 0 {
                    return Err(Error::Readback);
                }
                if rp == 0x8000 {
                    self.w16(0x4a, 0)?;
                    self.phase = Phase::RpClear;
                }
            }
            Phase::RpClear => {
                let rp = self.access.read16(0x4a);
                if rp & !0x8000 != 0 {
                    return Err(Error::Readback);
                }
                if rp == 0 {
                    self.w16(0x58, 0x8000)?;
                    self.phase = Phase::RirbReset;
                }
            }
            Phase::RirbReset => {
                if self.access.read16(0x58) != 0 {
                    return Err(Error::Readback);
                }
                self.w16(0x5a, 1)?;
                if self.access.read16(0x5a) != 1 {
                    return Err(Error::Readback);
                }
                self.w8(0x4d, 1)?;
                self.w8(0x5d, 5)?;
                if self.access.read8(0x4d) != 0 || self.access.read8(0x5d) != 0 {
                    return Err(Error::Readback);
                }
                self.access.barrier();
                self.pci(self.access.pci_command() | BME)?;
                self.masked(true)?;
                self.w8(0x5c, RIRB_ACTIVE)?;
                self.w8(0x4c, RUN)?;
                self.phase = Phase::Starting;
            }
            Phase::Starting => {
                self.masked(true)?;
                let (corb, rirb) = (self.access.read8(0x4c), self.access.read8(0x5c));
                if corb & !RUN != 0 || rirb & !RIRB_ACTIVE != 0 {
                    return Err(Error::Readback);
                }
                if corb == RUN && rirb == RIRB_ACTIVE {
                    self.running()?;
                    self.phase = Phase::Ready;
                    return Ok(Progress::Ready {
                        codecs: self.codecs,
                    });
                }
            }
            Phase::Command => {
                self.running()?;
                if self.index(0x48, self.corb_size)? != self.corb_wp {
                    return Err(Error::Index);
                }
                let rp = self.index(0x4a, self.corb_size)?;
                if rp != self.corb_wp && rp != (self.corb_wp + self.corb_size - 1) % self.corb_size
                {
                    return Err(Error::Index);
                }
                let mut unread = self.unread()?;
                if unread > 1 + self.late.count_ones() as u16 {
                    return Err(Error::Overrun);
                }
                // A completion can arrive between any two reads, and the pointers can
                // move before the response is in memory. So a half-finished one is
                // pending, and only the deadline makes it a fault.
                while unread > 0 && rp == self.corb_wp {
                    self.access.barrier();
                    let slot = (self.rirb_rp + 1) % self.rirb_size;
                    let address = self.layout.rirb + u64::from(slot) * 8;
                    let ext = self.access.dma_read32(address + 4);
                    if ext == EMPTY {
                        break;
                    }
                    let late = ext < 15 && self.late >> ext & 1 != 0;
                    if !late && ext != u32::from(self.pending_codec) {
                        return Err(Error::Response);
                    }
                    self.access.barrier();
                    let value = self.access.dma_read32(address);
                    self.w8(0x5d, 1)?;
                    self.rirb_rp = slot;
                    if !late {
                        self.phase = Phase::Ready;
                        return Ok(Progress::Response(value));
                    }
                    self.late &= !(1 << ext);
                    unread -= 1;
                }
            }
            Phase::Stop => {
                self.masked(false)?;
                let (corb, rirb) = (self.access.read8(0x4c), self.access.read8(0x5c));
                if (corb | rirb) & !RUN != 0
                    || self.access.pci_command() & BME != 0
                    || !self.streams_stopped(self.streams)
                    || self.access.read32(0x70) & 1 != 0
                    || self.access.read32(8) & 2 != 0
                {
                    return Err(Error::Readback);
                }
                let stream = if self.stream.is_off() {
                    0
                } else {
                    self.access.read8(self.stream_register(0)) & STREAM_BUSY
                };
                if corb | rirb | stream == 0 {
                    self.wipe()?;
                    self.stream = self.stream.ended();
                    self.phase = Phase::Stopped;
                    return Ok(Progress::Stopped);
                }
            }
            _ => return Err(Error::State),
        }
        Ok(Progress::Pending)
    }
}

#[cfg(test)]
mod tests {
    use super::Verb::{self, *};

    /// Against the tables of 7.3.3, written out by hand.
    #[test]
    fn commands_have_the_bits_of_the_specification() {
        let pin = |output, headphones| SetPinControl { output, headphones };
        let table: [(Verb, u32); 27] = [
            (Parameter(super::Parameter::SubNodeCount), 0xf0004),
            (Parameter(super::Parameter::OutputAmplifier), 0xf0012),
            (ConnectionList(8), 0xf0208),
            (Connection, 0xf0100),
            (SetConnection(3), 0x70103),
            (Power, 0xf0500),
            (PowerOn, 0x70500),
            (PinLabel, 0xf1c00),
            (PinSense, 0xf0900),
            (PinControl, 0xf0700),
            (pin(false, false), 0x70700),
            (pin(true, false), 0x70740),
            (pin(true, true), 0x707c0),
            (ExternalAmplifier, 0xf0c00),
            (ExternalAmplifierOn(0xfd), 0x70c07),
            (ExternalAmplifierOn(0), 0x70c02),
            (OutputGain(0x57), 0x3b057),
            (InputGain(2, Some(0x17)), 0x37217),
            (InputGain(5, None), 0x37580),
            (Format, 0xa0000),
            (SetFormat, 0x20011),
            (Stream, 0xf0600),
            (SetStream(1), 0x70610),
            (SetStream(9), 0x70690),
            (SetStream(0), 0x70600),
            (SetStream(16), 0x70600),
            (FunctionReset, 0x7ff00),
        ];
        for (verb, bits) in table {
            assert_eq!(verb.encode(), bits, "{verb:?}");
        }
    }
}
