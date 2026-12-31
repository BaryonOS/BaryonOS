#![no_std]
#![forbid(unsafe_code)]
//! Cold, caller-owned HDA controller GET_PARAMETER discovery (Intel HDA 1.0a).
//! Setup mutates PCI/MMIO and DMA rings; numeric layouts are not authority.
//! No firmware handoff, stream setup, PCM, capture or DMA isolation is provided.
use core::mem::ManuallyDrop;

const PAGE: u64 = 4096;
const CRST: u32 = 1;
const RUN: u8 = 2;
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
    Cold,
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
}

/// Exact BAR span and two disjoint coherent, pinned/mapped ring pages.
/// Validation proves shape only, never ownership, coherency or a device grant.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Layout {
    bar_bytes: u64,
    corb: u64,
    rirb: u64,
}
impl Layout {
    pub fn new(bar_bytes: u64, corb_page: u64, rirb_page: u64) -> Result<Self, Error> {
        let cend = corb_page.checked_add(PAGE).ok_or(Error::Layout)?;
        let rend = rirb_page.checked_add(PAGE).ok_or(Error::Layout)?;
        if bar_bytes < 0x80
            || corb_page == 0
            || rirb_page == 0
            || !corb_page.is_multiple_of(128)
            || !rirb_page.is_multiple_of(128)
            || (corb_page < rend && rirb_page < cend)
        {
            return Err(Error::Layout);
        }
        Ok(Self {
            bar_bytes,
            corb: corb_page,
            rirb: rirb_page,
        })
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
/// Direct GET_PARAMETER payloads only; no raw verb, indirect node or broadcast.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Parameter {
    VendorId = 0,
    RevisionId = 2,
    SubNodeCount = 4,
    FunctionGroupType = 5,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Progress {
    Pending,
    Ready { codecs: u16 },
    Response(u32),
    Stopped,
}

/// Trusted adapter for one never-firmware-executed cold function, BAR and two
/// coherent ring pages. `owned` validates the live exclusive configuration/DMA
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
    Cold,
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
    entered: bool,
}
impl<A: Access> Controller<A> {
    /// Infallible and I/O-free; the already validated layout grants no access.
    pub fn new(access: A, layout: Layout, generation: u64) -> Self {
        Self {
            access: ManuallyDrop::new(access),
            layout,
            generation,
            phase: Phase::Cold,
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
            entered: false,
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
        if cap & 1 == 0
            && (self.layout.corb + PAGE > 1u64 << 32 || self.layout.rirb + PAGE > 1u64 << 32)
        {
            return Err(Error::Unsupported);
        }
        Ok((cap, streams))
    }
    fn streams_stopped(&self, count: u16) -> bool {
        (0..count).all(|n| self.access.read8(0x80 + u64::from(n) * 0x20) & RUN == 0)
    }
    /// Refuses active/unknown entry before the first PCI/MMIO/DMA mutation.
    pub fn start(&mut self, budget: Budget) -> Result<(), Error> {
        if self.phase != Phase::Cold {
            return Err(Error::State);
        }
        let result = self.start_inner(budget);
        self.record(result)
    }
    fn start_inner(&mut self, budget: Budget) -> Result<(), Error> {
        self.operation(budget)?;
        let (cap, streams) = self.capabilities()?;
        let command = self.access.pci_command();
        if command == u16::MAX
            || command & BME != 0
            || self.access.read32(8) & 3 != 0
            || self.access.read8(0x4c) != 0
            || self.access.read8(0x5c) != 0
            || self.access.read32(0x70) & 1 != 0
            || !self.streams_stopped(streams)
        {
            return Err(Error::Cold);
        }
        self.gcap = cap;
        self.streams = streams;
        self.entered = true;
        self.pci((command | 0x402) & !1)?;
        self.w32(0x20, 0)?;
        if self.access.read32(0x20) != 0 {
            return Err(Error::Readback);
        }
        self.w16(0x0c, 0)?;
        if self.access.read16(0x0c) != 0 {
            return Err(Error::Readback);
        }
        self.w32(8, CRST)?;
        self.phase = Phase::Reset;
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
    pub fn get_parameter(
        &mut self,
        codec: u8,
        node: u8,
        parameter: Parameter,
        budget: Budget,
    ) -> Result<(), Error> {
        if self.phase != Phase::Ready || self.error.is_some() {
            return Err(Error::State);
        }
        if codec > 14 || node > 0x7f || self.codecs & (1 << codec) == 0 {
            return Err(Error::Request);
        }
        let result = self.request(codec, node, parameter, budget);
        self.record(result)
    }
    fn request(
        &mut self,
        codec: u8,
        node: u8,
        parameter: Parameter,
        budget: Budget,
    ) -> Result<(), Error> {
        self.operation(budget)?;
        self.running()?;
        if self.index(0x4a, self.corb_size)? != self.corb_wp
            || self.index(0x48, self.corb_size)? != self.corb_wp
            || self.index(0x58, self.rirb_size)? != self.rirb_rp
        {
            return Err(Error::Index);
        }
        // The bit may also come without a response, so a leftover one is no fault.
        self.w8(0x5d, 1)?;
        let slot = (self.rirb_rp + 1) % self.rirb_size;
        self.owner()?;
        self.access
            .dma_write32(self.layout.rirb + u64::from(slot) * 8 + 4, EMPTY);
        let next = (self.corb_wp + 1) % self.corb_size;
        let command =
            u32::from(codec) << 28 | u32::from(node) << 20 | 0xf00 << 8 | parameter as u32;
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
        self.operation(budget)?;
        // Take DMA away before trusting anything that the controller reports.
        self.w8(0x4c, 0)?;
        self.w8(0x5c, 0)?;
        self.pci(self.access.pci_command() & !BME)?;
        let (_, streams) = self.capabilities()?;
        self.streams = streams;
        self.phase = Phase::Stop;
        Ok(())
    }
    pub fn poll(&mut self) -> Result<Progress, Error> {
        if self.phase == Phase::Failed {
            return Err(self.error.unwrap_or(Error::State));
        }
        if matches!(self.phase, Phase::Cold | Phase::Ready | Phase::Stopped) {
            return Err(Error::State);
        }
        let result = self.poll_inner();
        self.record(result)
    }
    fn poll_inner(&mut self) -> Result<Progress, Error> {
        self.owner()?;
        let now = self.clock()?;
        if now > self.deadline {
            return Err(Error::Timeout);
        }
        if self.polls == 0 {
            return Err(Error::Budget);
        }
        self.polls -= 1;
        if matches!(
            self.phase,
            Phase::Settle | Phase::RpSet | Phase::RpClear | Phase::RirbReset
        ) {
            self.inactive()?;
        }
        match self.phase {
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
                if now - self.reset_since >= 521 {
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
                let wp = self.index(0x58, self.rirb_size)?;
                let delta = (wp + self.rirb_size - self.rirb_rp) % self.rirb_size;
                if delta > 1 {
                    return Err(Error::Overrun);
                }
                // A completion can arrive between any two reads, and the pointers can
                // move before the response is in memory. So a half-finished one is
                // pending, and only the deadline makes it a fault.
                if delta == 1 && rp == self.corb_wp {
                    self.access.barrier();
                    let address = self.layout.rirb + u64::from(wp) * 8;
                    let ext = self.access.dma_read32(address + 4);
                    if ext != EMPTY {
                        if ext != u32::from(self.pending_codec) {
                            return Err(Error::Response);
                        }
                        self.access.barrier();
                        let value = self.access.dma_read32(address);
                        self.w8(0x5d, 1)?;
                        self.rirb_rp = wp;
                        self.phase = Phase::Ready;
                        return Ok(Progress::Response(value));
                    }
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
                if corb | rirb == 0 {
                    self.phase = Phase::Stopped;
                    return Ok(Progress::Stopped);
                }
            }
            _ => return Err(Error::State),
        }
        Ok(Progress::Pending)
    }
}
