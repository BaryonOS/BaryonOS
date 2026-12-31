//! QEMU10.0.13 locality0 CRB only. Device buffers are fixed MMIO inside the TPM
//! aperture, never allocator RAM/DMA descriptors. No volatile/raw-pointer adapter
//! is provided here. The future exclusive broker owns mapping and quarantine.
use crate::codec::{self, Command, Expectation, Response, MAX_RESPONSE};
pub const BASE: u64 = 0xfed4_0000;
pub const APERTURE: usize = 0x1000;
pub const BUFFER_OFFSET: usize = 0x80;
pub const BUFFER_SIZE: usize = APERTURE - BUFFER_OFFSET;
pub const MAX_TICKS: u64 = 60_000;
const IO_CHUNK: usize = 128;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub enum Register {
    LocalityState = 0,
    LocalityControl = 8,
    LocalityStatus = 0xc,
    InterfaceId = 0x30,
    ControlRequest = 0x40,
    ControlStatus = 0x44,
    Cancel = 0x48,
    Start = 0x4c,
    CommandSize = 0x58,
    CommandAddressLow = 0x5c,
    CommandAddressHigh = 0x60,
    ResponseSize = 0x64,
    ResponseAddressLow = 0x68,
    ResponseAddressHigh = 0x6c,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IoError;
/// Values are 32-bit little-endian registers. Buffer offsets are relative to
/// BASE+0x80, not physical pointers. Implementations must independently enforce
/// offsets/lengths <=BUFFER_SIZE and IO_CHUNK, ordered device accesses and exact
/// copy completion; an error can mean a partial write. quarantine must retain
/// exclusive broker/device authority even after this adapter value is dropped.
/// It is not permission to free or regrant an outstanding hardware buffer.
pub trait Io {
    fn read32(&mut self, register: Register) -> Result<u32, IoError>;
    fn write32(&mut self, register: Register, value: u32) -> Result<(), IoError>;
    fn read_buffer(&mut self, offset: usize, out: &mut [u8]) -> Result<(), IoError>;
    fn write_buffer(&mut self, offset: usize, bytes: &[u8]) -> Result<(), IoError>;
    fn quarantine(&mut self);
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    NotStarted,
    Unknown,
    Completed,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Input,
    State,
    Ticket,
    Exhausted,
    Clock,
    Unsupported,
    Locality,
    Device,
    Busy,
    Buffer,
    Io,
    Timeout,
    Cancelled,
    CancelTimeout,
    Protocol,
    Tpm(u32),
    Quarantined,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Failure {
    pub fault: Fault,
    pub effect: Effect,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ticket(u64);
impl Ticket {
    pub const fn raw(self) -> u64 {
        self.0
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Fresh,
    Acquiring,
    Preparing,
    Ready,
    Executing,
    Cancelling,
    /// The command is over; the TPM goes through Idle back to Ready.
    Finishing,
    Idling,
    Releasing,
    Released,
    Quarantined,
    Detached,
}
// No allocator: one at a time, on the stack of the caller.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Poll {
    Pending,
    Complete(Response),
}
/// Result of [`Transport::poll_raw`]: `Complete(n)` means the first `n` bytes
/// of the caller's buffer hold the whole, checked response.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawPoll {
    Pending,
    Complete(usize),
}
/// The way to an empty buffer in the Ready state, one write at a time.
#[derive(Clone, Copy)]
enum Prepare {
    Idle,
    Ready,
    Wiped,
}
pub struct Transport<I: Io> {
    io: Option<I>,
    phase: Phase,
    notified: bool,
    next: u64,
    current: Ticket,
    last_tick: u64,
    deadline: u64,
    cancel_ticks: u64,
    cancel_fault: Fault,
    prepare: Prepare,
    /// What a finished command gives once the TPM is Ready: the length of its response, or
    /// the reason that the response was dropped.
    outcome: Result<usize, Fault>,
    /// The checked bits of the interface and the size of the buffer, as first seen.
    seen: Option<u32>,
    size: Option<usize>,
    expect: Option<(Expectation, codec::Tail, bool)>,
    effect: Effect,
    response: [u8; MAX_RESPONSE],
    /// The leading bytes of the device buffer that can differ from zero.
    used: usize,
    /// The TPM_CC of the last command; 0 while the locality is requested or given back.
    code: u32,
    late: Option<u32>,
}
impl<I: Io> Transport<I> {
    pub fn new(io: I) -> Self {
        Self {
            io: Some(io),
            phase: Phase::Fresh,
            notified: false,
            next: 1,
            current: Ticket(0),
            last_tick: 0,
            deadline: 0,
            cancel_ticks: 0,
            cancel_fault: Fault::Cancelled,
            prepare: Prepare::Idle,
            outcome: Ok(0),
            seen: None,
            size: None,
            expect: None,
            effect: Effect::NotStarted,
            response: [0; MAX_RESPONSE],
            used: 0,
            code: 0,
            late: None,
        }
    }
    /// Once for each time limit that passed: the TPM_CC that waited too long, or 0 for a
    /// request or a release of the locality. A cancel that the caller asked for has none.
    pub fn take_late(&mut self) -> Option<u32> {
        self.late.take()
    }
    pub const fn phase(&self) -> Phase {
        self.phase
    }
    pub const fn is_quarantined(&self) -> bool {
        matches!(self.phase, Phase::Quarantined)
    }
    /// Only a never-used adapter or a fully Idle+LocalityReleased-ACKed adapter
    /// may leave the transport. This method never performs a software reset.
    pub fn detach(&mut self) -> Result<I, Failure> {
        if !matches!(self.phase, Phase::Fresh | Phase::Released) {
            return Err(self.failure(Fault::State));
        }
        let io = self.io.take().ok_or(self.failure(Fault::State))?;
        self.phase = Phase::Detached;
        Ok(io)
    }
    fn timeout(&mut self) -> Fault {
        self.late = Some(self.code);
        Fault::Timeout
    }
    fn failure(&self, fault: Fault) -> Failure {
        Failure {
            fault,
            effect: self.effect,
        }
    }
    fn rejected(fault: Fault) -> Failure {
        Failure {
            fault,
            effect: Effect::NotStarted,
        }
    }
    fn quarantine(&mut self, fault: Fault) -> Failure {
        let result = self.failure(fault);
        // The copy may hold Unseal output, and so may the device buffer.
        self.response.fill(0);
        self.phase = Phase::Quarantined;
        if !self.notified {
            self.notified = true;
            if let Some(io) = &mut self.io {
                // Not after a failed access or before the device was checked
                // again (clock), for another locality or for a
                // device that changed; and never while a command can still run.
                let ours = !matches!(
                    fault,
                    Fault::Io
                        | Fault::Clock
                        | Fault::Locality
                        | Fault::Unsupported
                        | Fault::Buffer
                        | Fault::Quarantined
                );
                if self.used > 0
                    && ours
                    && [Register::Start, Register::Cancel, Register::ControlStatus]
                        .into_iter()
                        .all(|register| io.read32(register) == Ok(0))
                {
                    let zeros = [0; IO_CHUNK];
                    let size = self.size.unwrap_or(BUFFER_SIZE);
                    let _ = (0..size)
                        .step_by(IO_CHUNK)
                        .try_for_each(|at| io.write_buffer(at, &zeros[..IO_CHUNK.min(size - at)]));
                    // A TPM without the idle bypass ignores those zeros after a command.
                    let _ = io.write32(Register::ControlRequest, 2);
                }
                io.quarantine();
            }
        }
        result
    }
    fn clock(&mut self, now: u64) -> Result<(), Failure> {
        if now < self.last_tick {
            return Err(self.quarantine(Fault::Clock));
        }
        self.last_tick = now;
        Ok(())
    }
    fn bounded(now: u64, deadline: u64) -> bool {
        deadline
            .checked_sub(now)
            .is_some_and(|delta| delta > 0 && delta <= MAX_TICKS)
    }
    fn ticket(&mut self) -> Result<Ticket, Failure> {
        let next = self
            .next
            .checked_add(1)
            .ok_or(Self::rejected(Fault::Exhausted))?;
        let result = Ticket(self.next);
        self.next = next;
        self.current = result;
        Ok(result)
    }
    fn matches(&self, ticket: Ticket) -> Result<(), Failure> {
        if ticket.0 == 0 || ticket != self.current {
            return Err(Self::rejected(Fault::Ticket));
        }
        if self.phase == Phase::Quarantined {
            return Err(self.failure(Fault::Quarantined));
        }
        Ok(())
    }
    fn read(&mut self, r: Register) -> Result<u32, Failure> {
        let result = self
            .io
            .as_mut()
            .ok_or(Self::rejected(Fault::State))?
            .read32(r);
        result.map_err(|_| self.quarantine(Fault::Io))
    }
    fn write(&mut self, r: Register, value: u32) -> Result<(), Failure> {
        let result = self
            .io
            .as_mut()
            .ok_or(Self::rejected(Fault::State))?
            .write32(r, value);
        result.map_err(|_| self.quarantine(Fault::Io))
    }
    fn write_buffer(&mut self, offset: usize, bytes: &[u8]) -> Result<(), Failure> {
        if bytes.len() > IO_CHUNK
            || offset
                .checked_add(bytes.len())
                .is_none_or(|end| end > BUFFER_SIZE)
        {
            return Err(self.quarantine(Fault::Buffer));
        }
        let result = self
            .io
            .as_mut()
            .ok_or(Self::rejected(Fault::State))?
            .write_buffer(offset, bytes);
        result.map_err(|_| self.quarantine(Fault::Io))
    }
    /// The TPM writes no more than the response size that it announces.
    fn wipe(&mut self) -> Result<(), Failure> {
        let zeros = [0; IO_CHUNK];
        for at in (0..self.used).step_by(IO_CHUNK) {
            self.write_buffer(at, &zeros[..IO_CHUNK.min(self.used - at)])?;
        }
        self.used = 0;
        Ok(())
    }
    /// The interface register reads right in every state, the others only for the owner of
    /// the locality (PTP 1.06, table 48).
    fn interface(&mut self) -> Result<(), Failure> {
        // Active CRB of version 1 or 2 (table 21), supported and selected. The number of
        // localities and the idle bypass may be either: this driver uses neither.
        const CRB: u32 = 0xf | 0x4000 | 0x60000;
        let id = self.read(Register::InterfaceId)? & (CRB | 0xf0 | 0x100 | 0x200);
        if id & CRB != 0x24001
            || !matches!(id & 0xf0, 0x10 | 0x20)
            || *self.seen.get_or_insert(id) != id
        {
            return Err(self.quarantine(Fault::Unsupported));
        }
        Ok(())
    }
    /// Only while the locality is ours.
    fn buffers(&mut self) -> Result<(), Failure> {
        let command = self.read(Register::CommandAddressLow)? as u64
            | ((self.read(Register::CommandAddressHigh)? as u64) << 32);
        let response = self.read(Register::ResponseAddressLow)? as u64
            | ((self.read(Register::ResponseAddressHigh)? as u64) << 32);
        let csize = self.read(Register::CommandSize)? as usize;
        let rsize = self.read(Register::ResponseSize)? as usize;
        if command != BASE + BUFFER_OFFSET as u64
            || response != command
            || rsize != csize
            || !(MAX_RESPONSE..=BUFFER_SIZE).contains(&csize)
            || *self.size.get_or_insert(csize) != csize
        {
            return Err(self.quarantine(Fault::Buffer));
        }
        Ok(())
    }
    /// Toward Ready with an empty buffer. A TPM without the idle bypass takes a command only
    /// after Idle and Ready, and there `goIdle` also ends an old response (6.5.3.3).
    fn begin_prepare(&mut self) -> Result<(), Failure> {
        self.prepare = Prepare::Idle;
        if self.status()? & 2 == 0 {
            self.write(Register::ControlRequest, 2)?;
        }
        Ok(())
    }
    /// At most three steps and no wait: false means that the TPM has not answered yet.
    fn prepared(&mut self) -> Result<bool, Failure> {
        loop {
            let request = self.read(Register::ControlRequest)?;
            let asked = match self.prepare {
                Prepare::Idle => 2,
                Prepare::Ready | Prepare::Wiped => 1,
            };
            if request & !asked != 0 {
                return Err(self.quarantine(Fault::Protocol));
            }
            let idle = self.status()? & 2 != 0;
            if request != 0 || idle != matches!(self.prepare, Prepare::Idle) {
                return Ok(false);
            }
            self.prepare = match self.prepare {
                Prepare::Idle => Prepare::Ready,
                Prepare::Ready => {
                    // The TPM need not clear what it discards. The request after this ends
                    // the reception that these zeros began (table 41, row 15).
                    self.wipe()?;
                    Prepare::Wiped
                }
                Prepare::Wiped => return Ok(true),
            };
            self.write(Register::ControlRequest, 1)?;
        }
    }
    /// Assigned and granted. The TPM changes both when it gives or takes the locality, but
    /// two reads can fall on either side of that moment.
    fn locality(&mut self) -> Result<(bool, bool), Failure> {
        let state = self.read(Register::LocalityState)?;
        let status = self.read(Register::LocalityStatus)?;
        if state & 0x80 == 0
            || state & !0x9f != 0
            || state & 0x1c != 0
            || status & !3 != 0
            || status & 2 != 0
        {
            return Err(self.quarantine(Fault::Locality));
        }
        Ok((state & 2 != 0, status & 1 != 0))
    }
    fn status(&mut self) -> Result<u32, Failure> {
        let status = self.read(Register::ControlStatus)?;
        if status & !3 != 0 || status & 1 != 0 {
            return Err(self.quarantine(Fault::Device));
        }
        Ok(status)
    }
    fn start(&mut self) -> Result<bool, Failure> {
        let start = self.read(Register::Start)?;
        if start & !1 != 0 {
            return Err(self.quarantine(Fault::Protocol));
        }
        Ok(start != 0)
    }
    fn owned(&mut self) -> Result<(), Failure> {
        self.interface()?;
        if self.locality()? != (true, true) {
            return Err(self.quarantine(Fault::Locality));
        }
        self.buffers()
    }
    fn owned_ready(&mut self) -> Result<(), Failure> {
        self.owned()?;
        if self.status()? != 0 {
            return Err(self.quarantine(Fault::State));
        }
        Ok(())
    }
    pub fn acquire(&mut self, now: u64, deadline: u64) -> Result<Ticket, Failure> {
        if !matches!(self.phase, Phase::Fresh | Phase::Released) {
            return Err(Self::rejected(Fault::State));
        }
        if !Self::bounded(now, deadline) {
            return Err(Self::rejected(Fault::Input));
        }
        self.clock(now)?;
        self.effect = Effect::NotStarted;
        self.interface()?;
        let (assigned, granted) = self.locality()?;
        if assigned != granted {
            return Err(self.quarantine(Fault::Locality));
        }
        let ticket = self.ticket()?;
        self.deadline = deadline;
        self.code = 0;
        self.phase = Phase::Acquiring;
        self.write(Register::LocalityControl, 1)?;
        Ok(ticket)
    }
    pub fn poll_ready(&mut self, ticket: Ticket, now: u64) -> Result<bool, Failure> {
        self.matches(ticket)?;
        if self.phase == Phase::Ready {
            return Ok(true);
        }
        if !matches!(self.phase, Phase::Acquiring | Phase::Preparing) {
            return Err(Self::rejected(Fault::State));
        }
        self.clock(now)?;
        if now >= self.deadline {
            let fault = self.timeout();
            return Err(self.quarantine(fault));
        }
        self.interface()?;
        if self.locality()? != (true, true) {
            return Ok(false);
        }
        self.buffers()?;
        if self.start()? {
            return Err(self.quarantine(Fault::Busy));
        }
        if self.phase == Phase::Acquiring {
            // An earlier owner can have left anything.
            self.used = self.size.unwrap_or(BUFFER_SIZE);
            self.phase = Phase::Preparing;
            self.begin_prepare()?;
        }
        if !self.prepared()? {
            return Ok(false);
        }
        self.phase = Phase::Ready;
        Ok(true)
    }
    pub fn execute(
        &mut self,
        command: &Command<'_>,
        now: u64,
        deadline: u64,
        cancel_ticks: u64,
    ) -> Result<Ticket, Failure> {
        if self.phase != Phase::Ready {
            return Err(Self::rejected(Fault::State));
        }
        // The kernel maps the CRB buffer: a secret read must never be submitted
        // here, because refusing its response afterwards would come too late.
        // Create, Unseal and GetRandom complete only through `poll_raw`, into a caller buffer.
        if !Self::bounded(now, deadline)
            || cancel_ticks == 0
            || cancel_ticks > MAX_TICKS
            || matches!(command.expect, Expectation::Secret)
        {
            return Err(Self::rejected(Fault::Input));
        }
        self.clock(now)?;
        self.owned_ready()?;
        if self.start()? {
            return Err(self.quarantine(Fault::Busy));
        }
        let ticket = self.ticket()?;
        self.effect = Effect::NotStarted;
        if self.read(Register::Cancel)? != 0 {
            return Err(self.quarantine(Fault::State));
        }
        self.used = command.bytes().len();
        for (i, chunk) in command.bytes().chunks(IO_CHUNK).enumerate() {
            self.write_buffer(i * IO_CHUNK, chunk)?;
        }
        self.expect = Some((command.expect, command.sessions, command.raw));
        self.deadline = deadline;
        self.code = command.code();
        self.cancel_ticks = cancel_ticks;
        self.phase = Phase::Executing;
        // A failing START write can already have reached hardware. Never replay it.
        self.effect = Effect::Unknown;
        self.write(Register::Start, 1)?;
        Ok(ticket)
    }
    fn begin_cancel(&mut self, now: u64, fault: Fault) -> Result<(), Failure> {
        self.deadline = now
            .checked_add(self.cancel_ticks)
            .ok_or_else(|| self.quarantine(Fault::Clock))?;
        self.cancel_fault = fault;
        self.phase = Phase::Cancelling;
        self.write(Register::Cancel, 1)
    }
    pub fn cancel(&mut self, ticket: Ticket, now: u64) -> Result<(), Failure> {
        self.matches(ticket)?;
        if self.phase == Phase::Cancelling {
            return Ok(());
        }
        if self.phase == Phase::Finishing {
            self.outcome = self.outcome.and(Err(Fault::Cancelled));
            self.response.fill(0);
            return Ok(());
        }
        if self.phase != Phase::Executing {
            return Err(Self::rejected(Fault::State));
        }
        self.clock(now)?;
        self.owned_ready()?;
        self.begin_cancel(now, Fault::Cancelled)
    }
    fn read_response(&mut self, length: usize) -> Result<(), Failure> {
        let mut at = 0;
        while at < length {
            let end = (at + IO_CHUNK).min(length);
            let result = self
                .io
                .as_mut()
                .ok_or(Self::rejected(Fault::State))?
                .read_buffer(at, &mut self.response[at..end]);
            if result.is_err() {
                return Err(self.quarantine(Fault::Io));
            }
            at = end;
        }
        Ok(())
    }
    /// The command is over. Its outcome waits until the TPM can take the next one.
    fn finish(&mut self, now: u64, outcome: Result<usize, Fault>) -> Result<(), Failure> {
        self.deadline = now
            .checked_add(self.cancel_ticks)
            .ok_or_else(|| self.quarantine(Fault::Clock))?;
        self.outcome = outcome;
        self.phase = Phase::Finishing;
        self.begin_prepare()
    }
    fn finish_without_output(&mut self, now: u64, fault: Fault) -> Result<(), Failure> {
        self.write(Register::Cancel, 0)?;
        if self.read(Register::Cancel)? != 0 {
            return Err(self.quarantine(Fault::Protocol));
        }
        // The dropped answer has an unknown length.
        self.used = self.size.unwrap_or(BUFFER_SIZE);
        self.finish(now, Err(fault))
    }
    /// Completes every command except CreateSealed, Unseal and GetRandom, which are
    /// rejected here (state unchanged) and complete through [`Self::poll_raw`].
    pub fn poll(&mut self, ticket: Ticket, now: u64) -> Result<Poll, Failure> {
        let Some(length) = self.collect(ticket, now, false)? else {
            return Ok(Poll::Pending);
        };
        let (expect, sessions, _) = self.expect.ok_or_else(|| self.quarantine(Fault::State))?;
        let result = codec::validate(expect, sessions, &self.response[..length]);
        if matches!(
            result,
            Err(codec::Error::Input | codec::Error::Length | codec::Error::Protocol)
        ) {
            return Err(self.quarantine(Fault::Protocol));
        }
        self.idle();
        match result {
            Ok(response) => Ok(Poll::Complete(response)),
            Err(codec::Error::Tpm(rc)) => Err(Self::tpm(rc)),
            _ => unreachable!(),
        }
    }
    /// Completes CreateSealed, Unseal and GetRandom only. The response gets every check
    /// of `decode_create`/`decode_unsealed`/`decode_random` (a malformed one quarantines);
    /// the device buffer is wiped already; the response is copied into `out`,
    /// the rest of `out` is zeroed and the internal copy is wiped. `out` is
    /// untouched on any error. The caller decodes with the same `Command` and
    /// wipes `out`.
    pub fn poll_raw(
        &mut self,
        ticket: Ticket,
        now: u64,
        out: &mut [u8; MAX_RESPONSE],
    ) -> Result<RawPoll, Failure> {
        let Some(length) = self.collect(ticket, now, true)? else {
            return Ok(RawPoll::Pending);
        };
        let (expect, sessions, _) = self.expect.ok_or_else(|| self.quarantine(Fault::State))?;
        let result = codec::check_raw(expect, sessions, &self.response[..length]);
        if matches!(
            result,
            Err(codec::Error::Input | codec::Error::Length | codec::Error::Protocol)
        ) {
            return Err(self.quarantine(Fault::Protocol));
        }
        if result.is_ok() {
            out[..length].copy_from_slice(&self.response[..length]);
            out[length..].fill(0);
        }
        self.idle();
        match result {
            Ok(()) => Ok(RawPoll::Complete(length)),
            Err(codec::Error::Tpm(rc)) => Err(Self::tpm(rc)),
            _ => unreachable!(),
        }
    }
    fn tpm(rc: u32) -> Failure {
        Failure {
            fault: Fault::Tpm(rc),
            effect: Effect::Completed,
        }
    }
    /// The TPM is Ready and its buffer wiped: drop the internal copy.
    fn idle(&mut self) {
        self.response.fill(0);
        self.expect = None;
        self.phase = Phase::Ready;
        self.effect = Effect::NotStarted;
    }
    /// Shared completion: `None` while running, else the length of the whole
    /// response in `self.response`. A poll of the other kind is rejected
    /// before any access.
    fn collect(&mut self, ticket: Ticket, now: u64, raw: bool) -> Result<Option<usize>, Failure> {
        self.matches(ticket)?;
        if !matches!(
            self.phase,
            Phase::Executing | Phase::Cancelling | Phase::Finishing
        ) || self.expect.is_some_and(|(_, _, r)| r != raw)
        {
            return Err(Self::rejected(Fault::State));
        }
        self.clock(now)?;
        if self.phase != Phase::Finishing && !self.completed(now)? {
            return Ok(None);
        }
        self.owned()?;
        if self.start()? {
            return Err(self.quarantine(Fault::Busy));
        }
        if !self.prepared()? {
            if now >= self.deadline {
                let fault = self.timeout();
                return Err(self.quarantine(fault));
            }
            return Ok(None);
        }
        match self.outcome {
            Ok(length) => Ok(Some(length)),
            Err(fault) => {
                self.idle();
                Err(Failure {
                    fault,
                    effect: Effect::Unknown,
                })
            }
        }
    }
    /// True once the TPM ended the command and `outcome` is known.
    fn completed(&mut self, now: u64) -> Result<bool, Failure> {
        self.owned_ready()?;
        if self.start()? {
            if now >= self.deadline {
                if self.phase == Phase::Cancelling {
                    return Err(self.quarantine(Fault::CancelTimeout));
                }
                let fault = self.timeout();
                self.begin_cancel(now, fault)?;
            }
            return Ok(false);
        }
        if self.phase == Phase::Cancelling {
            self.finish_without_output(now, self.cancel_fault)?;
            return Ok(true);
        }
        if now >= self.deadline {
            let fault = self.timeout();
            self.finish_without_output(now, fault)?;
            return Ok(true);
        }
        self.read_response(10)?;
        let mut header = [0; 10];
        header.copy_from_slice(&self.response[..10]);
        let length = codec::response_size(&header, self.size.unwrap_or(0))
            .map_err(|_| self.quarantine(Fault::Protocol))?;
        self.used = self.used.max(length);
        self.read_response(length)?;
        if self.response[..10] != header {
            return Err(self.quarantine(Fault::Protocol));
        }
        self.finish(now, Ok(length))?;
        Ok(true)
    }
    pub fn release(&mut self, now: u64, deadline: u64) -> Result<Ticket, Failure> {
        if self.phase != Phase::Ready {
            return Err(Self::rejected(Fault::State));
        }
        if !Self::bounded(now, deadline) {
            return Err(Self::rejected(Fault::Input));
        }
        self.clock(now)?;
        self.owned_ready()?;
        if self.start()? {
            return Err(self.quarantine(Fault::Busy));
        }
        let ticket = self.ticket()?;
        self.deadline = deadline;
        self.code = 0;
        self.phase = Phase::Idling;
        self.write(Register::ControlRequest, 2)?;
        Ok(ticket)
    }
    pub fn poll_released(&mut self, ticket: Ticket, now: u64) -> Result<bool, Failure> {
        self.matches(ticket)?;
        if self.phase == Phase::Released {
            return Ok(true);
        }
        if !matches!(self.phase, Phase::Idling | Phase::Releasing) {
            return Err(Self::rejected(Fault::State));
        }
        self.clock(now)?;
        if now >= self.deadline {
            let fault = self.timeout();
            return Err(self.quarantine(fault));
        }
        if self.phase == Phase::Idling {
            self.owned()?;
            if self.start()? {
                return Err(self.quarantine(Fault::Busy));
            }
            let req = self.read(Register::ControlRequest)?;
            if req & !2 != 0 {
                return Err(self.quarantine(Fault::Protocol));
            }
            if req & 2 != 0 || self.status()? & 2 == 0 {
                return Ok(false);
            }
            self.phase = Phase::Releasing;
            self.write(Register::LocalityControl, 2)?;
            return Ok(false);
        }
        // The locality is on its way out, so only the registers of table 48 that read right.
        self.interface()?;
        if self.locality()? != (false, false) {
            return Ok(false);
        }
        self.phase = Phase::Released;
        Ok(true)
    }
}
impl<I: Io> Drop for Transport<I> {
    fn drop(&mut self) {
        if self.io.is_some()
            && !matches!(self.phase, Phase::Fresh | Phase::Released | Phase::Detached)
        {
            self.quarantine(Fault::Quarantined);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Gone;
    impl Io for Gone {
        fn read32(&mut self, _: Register) -> Result<u32, IoError> {
            Err(IoError)
        }
        fn write32(&mut self, _: Register, _: u32) -> Result<(), IoError> {
            Err(IoError)
        }
        fn read_buffer(&mut self, _: usize, _: &mut [u8]) -> Result<(), IoError> {
            Err(IoError)
        }
        fn write_buffer(&mut self, _: usize, _: &[u8]) -> Result<(), IoError> {
            Err(IoError)
        }
        fn quarantine(&mut self) {}
    }

    /// The copy can hold an unsealed secret while the TPM goes back to Ready.
    #[test]
    fn every_end_of_a_command_erases_the_copy_of_its_answer() {
        let ends: [fn(&mut Transport<Gone>); 3] = [
            |t| t.idle(),
            |t| assert_eq!(t.quarantine(Fault::Timeout).fault, Fault::Timeout),
            |t| t.cancel(Ticket(7), 0).unwrap(),
        ];
        for end in ends {
            let mut t = Transport::new(Gone);
            t.phase = Phase::Finishing;
            t.current = Ticket(7);
            t.response = [0xee; MAX_RESPONSE];
            end(&mut t);
            assert!(t.response.iter().all(|byte| *byte == 0));
        }
    }
}
