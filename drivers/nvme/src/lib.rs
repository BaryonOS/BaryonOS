#![no_std]
#![deny(unsafe_op_in_unsafe_fn)]
#![deny(missing_docs)]
//! NVMe disk: one controller, one namespace, one I/O queue pair and one request at
//! a time, by polling. The specifications and section numbers are in `wire`.
//!
//! The caller owns PCI, the mappings, the DMA pages and the clock. No call waits:
//! every step is polled with the time in milliseconds and has a limit. Each value
//! from the controller is checked; a value that cannot be right closes the disk, and
//! only a reset and a new [`Device::start`] open it again.
//!
//! The controller itself can write to any memory that its bus-master right reaches.
//! These checks do not replace an IOMMU.
mod access;
mod guarded;
#[cfg(target_arch = "x86_64")]
mod mapped;
mod wire;

pub use access::{Access, Page, Range, DMA_PAGES, PAGE_BYTES, RANGE_PAGES};
pub use guarded::{Guarded, Host};
#[cfg(target_arch = "x86_64")]
pub use mapped::Mapped;
pub use virtio_core::{Completion, Error, Operation, IDENTITY_BYTES, MAX_SECTORS};

#[cfg(not(feature = "look-only"))]
use virtio_core::ZERO_UNIT;
use wire::{controller, namespace, Capabilities, Command};

/// Entries of a queue. One request is outstanding, so the smaller queue of a
/// controller that supports fewer entries is enough too.
const QUEUE_ENTRIES: u32 = 8;
/// CAP.TO has 8 bits and CRTO.CRWMT 16 bits; both count units of 500 ms.
const READY_UNIT_MS: u64 = 500;
/// Longest wait for one command. The specification gives no limit.
pub const COMMAND_LIMIT_MS: u64 = 30_000;
/// Longest wait for the end of one of the two queues, before the notice of a shutdown.
#[cfg(not(feature = "look-only"))]
const DELETE_MS: u64 = 1_000;
/// Bounds of the wait for an orderly shutdown; the controller reports a typical time. With
/// the two queues it takes at most 60 s.
const SHUTDOWN_MS: core::ops::RangeInclusive<u64> = 5_000..=58_000;
/// Bytes of a sector at the interface, whatever the disk uses.
const SECTOR_BYTES: usize = 512;

// Identify Controller byte 77: MDTS zero imposes no limit. With CAP.MPSMIN
// zero (required at start), the smallest nonzero MDTS is 2^1 * 4096 bytes.
// Namespace metadata is excluded at identification.
#[cfg(not(feature = "look-only"))]
fn two_pages(operation: Operation) -> bool {
    matches!(
        operation,
        Operation::Read {
            offset: 0,
            length: 8192,
            ..
        }
    )
}

/// The volatile write cache of the controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteCache {
    /// No volatile cache: a completed write is stored, and a flush sends no command.
    Absent,
    /// A volatile cache that is off. A flush still sends its command.
    Off,
    /// A volatile cache that is on, or whose state the controller did not tell.
    On,
}

/// What the disk reported and the driver accepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Disk {
    /// Size in sectors of 512 bytes.
    pub capacity: u64,
    /// Bytes of a sector of the disk itself: 512 or 4,096. A request may cover a part of
    /// one: see [`Device::submit`].
    pub sector_bytes: u32,
    /// Whether a completed write can still be lost with the power.
    pub write_cache: WriteCache,
    /// The disk refuses all writes; the driver sends none.
    pub write_protected: bool,
}

/// Limits that a controller gives itself.
#[cfg(feature = "look-only")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Longest wait for a start or a stop.
    pub ready_ms: u64,
    /// Longest wait for an orderly shutdown.
    pub shutdown_ms: u64,
    /// Largest transfer, as a power of two of 4 KiB. 0: no limit.
    pub largest_transfer: u8,
}

/// Names of the disk, for a person who chooses one. Untrusted bytes: ASCII with
/// spaces at the end if the controller follows the specification. They identify a
/// computer, so there is no `Debug` and they do not belong in a log.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Identity {
    /// Model number.
    pub model: [u8; 40],
    /// Serial number.
    pub serial: [u8; 20],
}
impl Identity {
    /// The model number as a short name for the screen, zeros behind it: visible ASCII,
    /// single spaces inside and no bracket, because the screen puts numbers in brackets.
    pub fn label(&self) -> [u8; 24] {
        let mut label = [0; 24];
        let mut length = 0;
        for &byte in &self.model {
            let byte = match byte {
                b'(' | b')' => continue,
                byte if byte.is_ascii_graphic() => byte,
                _ if length == 0 || label[length - 1] == b' ' => continue,
                _ => b' ',
            };
            if length == label.len() {
                break;
            }
            label[length] = byte;
            length += 1;
        }
        if length > 0 && label[length - 1] == b' ' {
            label[length - 1] = 0;
        }
        label
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Controller,
    Namespaces,
    Namespace,
    Cache,
    #[cfg(not(feature = "look-only"))]
    QueueCount,
    #[cfg(not(feature = "look-only"))]
    CreateCompletion,
    #[cfg(not(feature = "look-only"))]
    CreateSubmission,
    #[cfg(not(feature = "look-only"))]
    DeleteSubmission,
    #[cfg(not(feature = "look-only"))]
    DeleteCompletion,
}
/// What follows once the disk said what it is.
#[cfg(not(feature = "look-only"))]
const AFTER_LOOK: Option<Step> = Some(Step::QueueCount);
#[cfg(feature = "look-only")]
const AFTER_LOOK: Option<Step> = None;
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Disabling,
    Enabling,
    Admin(Step),
    Ready,
    Halting,
    Halted,
    Resetting,
    Reset,
    Closed,
}
#[cfg(not(feature = "look-only"))]
#[derive(Clone, Copy, PartialEq, Eq)]
enum Request {
    None,
    Prepared(Operation),
    Published(Operation),
}
/// Progress of a request that covers a part of a larger sector of the disk.
#[cfg(not(feature = "look-only"))]
#[derive(Clone, Copy, PartialEq, Eq)]
struct Part {
    /// First sector of 512 bytes that is not done.
    next: u64,
    /// The disk is reading a sector of which a write changes only a part.
    merging: bool,
}

/// Queue pair 0 (admin) or 1 (I/O). The pair has one command outstanding at most.
#[derive(Clone, Copy)]
struct Queue {
    id: u16,
    entries: u32,
    tail: u32,
    head: u32,
    /// Phase bit of the next new completion (Base 4.2.4).
    phase: bool,
    /// Identifier of the outstanding command.
    waiting: Option<u16>,
}
impl Queue {
    const fn new(id: u16, entries: u32) -> Self {
        Self {
            id,
            entries,
            tail: 0,
            head: 0,
            phase: true,
            waiting: None,
        }
    }
    const fn submission(&self) -> Page {
        if self.id == 0 {
            Page::AdminSubmission
        } else {
            Page::Submission
        }
    }
    const fn completion(&self) -> Page {
        if self.id == 0 {
            Page::AdminCompletion
        } else {
            Page::Completion
        }
    }
}
const ADMIN: usize = 0;
#[cfg(not(feature = "look-only"))]
const IO: usize = 1;

/// One disk.
pub struct Device<A: Access> {
    access: A,
    state: State,
    /// Start of the current wait.
    since: u64,
    /// This stop has cleared CC.EN.
    stop_sent: bool,
    /// CC.EN was cleared while CSTS.RDY was 0, so RDY = 0 confirms nothing by itself.
    blind_stop: bool,
    ready_ms: u64,
    shutdown_ms: u64,
    stride: u64,
    queues: [Queue; 2],
    next_identifier: u16,
    /// What an identity request waits for.
    #[cfg(not(feature = "look-only"))]
    asked: Step,
    last_namespace: u32,
    namespace: u32,
    started: bool,
    #[cfg(not(feature = "look-only"))]
    request: Request,
    #[cfg(not(feature = "look-only"))]
    part: Part,
    disk: Disk,
    identity: Identity,
    fault: Option<Error>,
    /// Largest transfer, as a power of two of 4 KiB. 0: no limit.
    largest_transfer: u8,
}

impl<A: Access> Device<A> {
    /// Reads the capabilities and begins to start the controller. The caller has
    /// turned on memory decoding and turned off all interrupts, and turns on bus
    /// mastering before [`Self::poll_start`]. An error means that nothing was written.
    pub fn start(access: A, now_ms: u64) -> Result<Self, Error> {
        if access.register_bytes() < wire::DOORBELLS {
            return Err(Error::Range);
        }
        let low = access.read32(wire::CAP_LOW);
        let high = access.read32(wire::CAP_HIGH);
        if low == u32::MAX && high == u32::MAX {
            return Err(Error::Offline);
        }
        let caps = Capabilities::decode(low, high);
        if !caps.nvm || !caps.small_pages {
            return Err(Error::Unsupported);
        }
        if caps.queue_entries < 2 {
            return Err(Error::Protocol);
        }
        // The last doorbell in use is the completion doorbell of queue 1.
        if wire::DOORBELLS + 3 * caps.stride + 4 > access.register_bytes() {
            return Err(Error::Range);
        }
        // Base 3.5.4: CRTO.CRWMT replaces CAP.TO where the controller has it.
        let property = if caps.ready_property {
            access.read32(wire::CRTO) & 0xffff
        } else {
            0
        };
        let units = caps.ready_units.max(property).max(1);
        Ok(Self {
            access,
            state: State::Disabling,
            since: now_ms,
            stop_sent: false,
            blind_stop: false,
            ready_ms: u64::from(units) * READY_UNIT_MS,
            shutdown_ms: *SHUTDOWN_MS.start(),
            stride: caps.stride,
            queues: [
                Queue::new(0, QUEUE_ENTRIES),
                Queue::new(1, QUEUE_ENTRIES.min(caps.queue_entries)),
            ],
            next_identifier: 0,
            #[cfg(not(feature = "look-only"))]
            asked: Step::Controller,
            last_namespace: 0,
            namespace: 0,
            started: false,
            #[cfg(not(feature = "look-only"))]
            request: Request::None,
            #[cfg(not(feature = "look-only"))]
            part: Part {
                next: 0,
                merging: false,
            },
            disk: Disk {
                capacity: 0,
                sector_bytes: 0,
                write_cache: WriteCache::On,
                write_protected: true,
            },
            identity: Identity {
                model: [0; 40],
                serial: [0; 20],
            },
            fault: None,
            largest_transfer: 0,
        })
    }

    /// One step of the start. `true`: the disk takes requests. An error is final.
    pub fn poll_start(&mut self, now_ms: u64) -> Result<bool, Error> {
        match self.state {
            State::Ready => return Ok(true),
            State::Disabling | State::Enabling | State::Admin(_) => {}
            _ => return Err(Error::Offline),
        }
        self.guarded(|device| device.advance(now_ms))?;
        Ok(self.state == State::Ready)
    }

    /// The accepted properties, once the disk has started.
    pub fn disk(&self) -> Option<Disk> {
        self.started.then_some(self.disk)
    }
    /// The names of the disk, once it has started.
    pub fn identity(&self) -> Option<&Identity> {
        self.disk().map(|_| &self.identity)
    }
    /// The limits that the controller gave itself, once the disk has started.
    #[cfg(feature = "look-only")]
    pub fn limits(&self) -> Option<Limits> {
        self.started.then_some(Limits {
            ready_ms: self.ready_ms,
            shutdown_ms: self.shutdown_ms,
            largest_transfer: self.largest_transfer,
        })
    }
    /// Overwrites what the last [`Operation::Zero`] left in memory.
    pub(crate) fn forget_range(&mut self) {
        self.access.fill_range();
    }
    /// Number of the one namespace, once the disk has started; 0 before.
    pub fn namespace(&self) -> u32 {
        self.namespace
    }
    /// Why the disk closed itself.
    pub fn fault(&self) -> Option<Error> {
        self.fault
    }
    /// The disk still takes requests and has not been reset or removed since it
    /// started. A changed size is not seen: [`Operation::Identity`] asks for that.
    pub fn unchanged(&self) -> bool {
        self.state == State::Ready && self.healthy().is_ok()
    }
}

#[cfg(not(feature = "look-only"))]
impl<A: Access> Device<A> {
    /// Most sectors of one [`Operation::Zero`] on this disk. 0: it takes none.
    pub fn zero_limit(&self) -> u64 {
        if !self.started || self.access.range().is_none() {
            return 0;
        }
        let pages = match self.largest_transfer {
            0 => RANGE_PAGES as u64,
            power => 1_u64
                .checked_shl(power.into())
                .map_or(RANGE_PAGES as u64, |pages| pages.min(RANGE_PAGES as u64)),
        };
        pages * ZERO_UNIT
    }

    /// A request is with the controller.
    pub fn pending(&self) -> bool {
        matches!(self.request, Request::Published(_))
    }

    /// Checks a request and copies its data, without showing it to the controller.
    /// `input` has exactly the bytes of a write and is absent for the other requests.
    pub fn prepare_operation(
        &mut self,
        operation: Operation,
        input: Option<&[u8]>,
    ) -> Result<(), Error> {
        if self.state != State::Ready {
            return Err(Error::Offline);
        }
        if self.request != Request::None {
            return Err(Error::Busy);
        }
        self.check(operation)?;
        let expected = match operation {
            Operation::Write { count, .. } => Some(count as usize * SECTOR_BYTES),
            _ => None,
        };
        if input.map(<[u8]>::len) != expected {
            return Err(Error::Invalid);
        }
        // A controller that transfers too little must not reveal an earlier request.
        self.access.clear(Page::Data);
        if two_pages(operation) {
            self.access.clear(Page::ReadTail);
        }
        if matches!(operation, Operation::Zero { .. }) {
            self.access.fill_range();
        }
        if let Some(bytes) = input {
            let page = if self.whole(operation) {
                Page::Data
            } else {
                Page::Kept
            };
            self.access.store(page, 0, bytes);
        }
        self.request = Request::Prepared(operation);
        Ok(())
    }

    /// Hands the prepared request to the controller. After an error the controller
    /// did not get it and the disk is closed.
    pub fn publish_prepared(&mut self, now_ms: u64) -> Result<(), Error> {
        if self.state != State::Ready {
            return Err(Error::Offline);
        }
        let Request::Prepared(operation) = self.request else {
            return Err(Error::Invalid);
        };
        self.request = Request::None;
        self.guarded(|device| {
            device.healthy()?;
            device.no_stray_completion()
        })?;
        self.request = Request::Published(operation);
        self.since = now_ms;
        let blocks = self.blocks();
        let mut command = match operation {
            Operation::Identity => {
                self.ask_again(Step::Controller, now_ms);
                return Ok(());
            }
            // Without a cache every completed write is stored; `poll_into` answers.
            Operation::Flush if self.disk.write_cache == WriteCache::Absent => return Ok(()),
            Operation::Flush => Command::flush(self.namespace),
            Operation::Read { .. } | Operation::Write { .. } if !self.whole(operation) => {
                self.part.next = operation.sector();
                self.next_part(operation);
                return Ok(());
            }
            Operation::Zero { sector, count } => {
                let range = self.access.range().ok_or(Error::Invalid)?;
                let command = Command::transfer(
                    false,
                    self.namespace,
                    sector / blocks,
                    (count / blocks) as u32,
                    range.data,
                );
                // Base 4.3.1: one page, a second page, or a list of the pages after the first.
                match count / ZERO_UNIT {
                    1 => command,
                    2 => command.with_second(range.data + PAGE_BYTES as u64),
                    _ => command.with_second(range.list),
                }
            }
            Operation::Read { .. } | Operation::Write { .. } => Command::transfer(
                operation.is_mutating(),
                self.namespace,
                operation.sector() / blocks,
                (operation.sectors() / blocks) as u32,
                self.access.physical(Page::Data),
            ),
        };
        if two_pages(operation) {
            command = command.with_second(self.access.physical(Page::ReadTail));
        }
        self.issue(IO, command);
        Ok(())
    }

    /// [`Self::prepare_operation`] and [`Self::publish_prepared`] together.
    ///
    /// Requests count sectors of 512 bytes on every disk. On a disk with larger ones, a write
    /// that covers a part of a sector first reads that sector and then writes all of it, with
    /// up to four commands for one request. The other 512-byte sectors in it get the bytes that
    /// they had. The disk writes one of its own sectors completely or not at all when the power
    /// fails (NVM 2.1.4.3), so a power cut does not damage them.
    pub fn submit(
        &mut self,
        operation: Operation,
        input: Option<&[u8]>,
        now_ms: u64,
    ) -> Result<(), Error> {
        self.prepare_operation(operation, input)?;
        self.publish_prepared(now_ms)
    }

    /// The result of the request, once. For [`Operation::Zero`] one byte: 1 when all its sectors
    /// hold only zero, else 0. The whole sectors of a successful read, or the
    /// [`IDENTITY_BYTES`] of the serial number, are copied to the start of `data`.
    /// For the serial number the disk is asked again; if it, the model or the properties
    /// in [`Self::disk`] differ from the start, the disk closes.
    ///
    /// - `Success`: done. For a flush: every write that completed before it is stored.
    /// - `Io` or `Unsupported`: the controller refused or failed the request. After a
    ///   failed write the sectors can hold old data, new data or a mixture.
    /// - `Unknown`: a write or flush that may or may not have happened. The disk is
    ///   closed and [`Self::fault`] tells why. A failed flush is `Unknown` as well: a
    ///   later one could succeed after the data was lost, so none is sent. A flush after
    ///   a new start does not show that writes from before it survived.
    ///
    /// A read never ends as `Unknown`; its error is returned and the disk is closed.
    pub fn poll_into(&mut self, now_ms: u64, data: &mut [u8]) -> Result<Option<Completion>, Error> {
        let Request::Published(operation) = self.request else {
            return match self.state {
                State::Ready => Ok(None),
                _ => Err(Error::Offline),
            };
        };
        let length = match operation {
            _ if two_pages(operation) => 2 * PAGE_BYTES,
            Operation::Read { .. } | Operation::Identity => operation.transfer() as usize,
            Operation::Zero { .. } => 1,
            _ => 0,
        };
        let data = data.get_mut(..length).ok_or(Error::Invalid)?;
        let outcome = self.guarded(|device| {
            let outcome = device.outcome(operation, now_ms)?;
            if operation == Operation::Flush && !matches!(outcome, None | Some(Completion::Success))
            {
                return Err(Error::Io);
            }
            Ok(outcome)
        });
        match outcome {
            Ok(None) => return Ok(None),
            Ok(Some(Completion::Success)) if operation == Operation::Identity => {
                // The contract has zeros behind the serial number, NVMe has spaces.
                let reported = &self.identity.serial;
                let end = reported.iter().rposition(|byte| *byte != b' ');
                let used = end.map_or(0, |last| last + 1);
                data.fill(0);
                data[..used].copy_from_slice(&reported[..used]);
            }
            Ok(Some(Completion::Success)) if matches!(operation, Operation::Zero { .. }) => {
                let pages = operation.sectors() / ZERO_UNIT;
                data[0] = self.access.range_is_zero(pages as usize).into();
            }
            Ok(Some(Completion::Success)) if two_pages(operation) => {
                let (first, second) = data.split_at_mut(PAGE_BYTES);
                self.access.load(Page::Data, 0, first);
                self.access.load(Page::ReadTail, 0, second);
            }
            Ok(Some(Completion::Success)) if self.whole(operation) => {
                self.access.load(Page::Data, 0, data);
            }
            Ok(Some(Completion::Success)) => self.access.load(Page::Kept, 0, data),
            _ => {}
        }
        self.request = Request::None;
        match outcome {
            Err(_) if operation.is_mutating() => Ok(Some(Completion::Unknown)),
            result => result,
        }
    }
}

impl<A: Access> Device<A> {
    /// The disk became ready and gets the questions.
    #[cfg(feature = "look-only")]
    pub fn asking(&self) -> bool {
        matches!(self.state, State::Admin(_))
    }
    /// Tells the controller that the power goes off, also when it left a question unanswered: it
    /// has no other work. [`Self::poll_shutdown`] says when it is done.
    #[cfg(feature = "look-only")]
    pub fn begin_shutdown(&mut self, now_ms: u64) -> Result<(), Error> {
        self.healthy()?;
        // Told to stop and still ready: the notice would switch it on again.
        if matches!(
            self.state,
            State::Resetting | State::Reset | State::Disabling
        ) || self.access.read32(wire::CC) & wire::CC_ENABLE == 0
        {
            return Err(Error::Offline);
        }
        self.halt(now_ms);
        Ok(())
    }
    /// The controller was told that the power goes off, whether it answered or not.
    pub(crate) fn told(&self) -> bool {
        self.access.read32(wire::CC) & wire::CC_SHUTDOWN != 0
    }
    /// Begins an orderly shutdown, before the power goes off. This is no replacement for a
    /// flush. Keep the controller as it is afterwards: a reset may start it again. With a
    /// request still open, or an answer that nobody asked for, the notice goes out at once.
    #[cfg(not(feature = "look-only"))]
    pub fn begin_shutdown(&mut self, now_ms: u64) -> Result<(), Error> {
        if self.state != State::Ready {
            return Err(Error::Offline);
        }
        self.guarded(|device| device.healthy())?;
        if let Request::Prepared(_) = self.request {
            self.request = Request::None;
        }
        if self.request == Request::None && self.no_stray_completion().is_ok() {
            self.step(Step::DeleteSubmission, now_ms);
        } else {
            self.halt(now_ms);
        }
        Ok(())
    }
    /// One step of the shutdown. `true`: the power can go off. An error is final.
    pub fn poll_shutdown(&mut self, now_ms: u64) -> Result<bool, Error> {
        match self.state {
            State::Halted => return Ok(true),
            State::Halting => {}
            #[cfg(not(feature = "look-only"))]
            State::Admin(Step::DeleteSubmission | Step::DeleteCompletion) => {}
            _ => return Err(Error::Offline),
        }
        self.guarded(|device| device.advance(now_ms))?;
        Ok(self.state == State::Halted)
    }

    /// Begins to stop the controller, in any state. A write or flush that was with the
    /// controller becomes `Unknown` at the next [`Self::poll_into`].
    pub fn begin_reset(&mut self, now_ms: u64) {
        self.state = State::Resetting;
        self.since = now_ms;
        self.stop_sent = false;
        #[cfg(not(feature = "look-only"))]
        if let Request::Prepared(_) = self.request {
            self.request = Request::None;
        }
        // The first step now: a controller that is ready, or reports a fatal error, is
        // asked to stop also when the kernel never polls. One that is still starting is
        // asked at a later poll, and never if it never becomes ready.
        let _ = self.disabled(now_ms);
    }
    /// One step of the reset. `true`: the controller has stopped. After an error the
    /// DMA pages stay out of use; polling again is allowed. A controller that never
    /// became ready may still be on then, so bus mastering has to go off.
    pub fn poll_reset(&mut self, now_ms: u64) -> Result<bool, Error> {
        match self.state {
            State::Reset => return Ok(true),
            State::Resetting => {}
            _ => return Err(Error::Invalid),
        }
        if self.disabled(now_ms)? {
            self.state = State::Reset;
            return Ok(true);
        }
        self.within(now_ms, self.ready_ms)?;
        Ok(false)
    }
    /// The controller has confirmed that it stopped (CC.EN = 0 and CSTS.RDY = 0). Only
    /// then, and with bus mastering off, may the DMA pages be used for something else.
    /// After a fatal error before it was ready this takes the whole time limit, because
    /// RDY was 0 already.
    pub fn reset_acknowledged(&self) -> bool {
        self.state == State::Reset
    }

    /// Runs one step; an error closes the disk for good.
    fn guarded<T>(&mut self, step: impl FnOnce(&mut Self) -> Result<T, Error>) -> Result<T, Error> {
        let result = step(self);
        if let Err(error) = result {
            // A reset that runs already stays the state.
            if self.state != State::Resetting && self.state != State::Reset {
                self.state = State::Closed;
            }
            self.fault.get_or_insert(error);
        }
        result
    }

    fn within(&self, now_ms: u64, limit: u64) -> Result<(), Error> {
        if now_ms.saturating_sub(self.since) >= limit {
            return Err(Error::Timeout);
        }
        Ok(())
    }

    /// CSTS. A removed disk answers every read with ones, which CSTS never holds.
    fn status(&self) -> Result<u32, Error> {
        match self.access.read32(wire::CSTS) {
            u32::MAX => Err(Error::Offline),
            status => Ok(status),
        }
    }
    /// The controller still runs as it was started.
    fn healthy(&self) -> Result<(), Error> {
        let status = self.status()?;
        if status & wire::CSTS_FATAL != 0 {
            return Err(Error::Io);
        }
        if status & (wire::CSTS_READY | wire::CSTS_SHUTDOWN) != wire::CSTS_READY {
            return Err(Error::Offline);
        }
        Ok(())
    }

    /// One step to CC.EN = 0 and CSTS.RDY = 0. Base figure 41: EN may change only when
    /// RDY equals it, so a controller that is still starting is awaited first, unless
    /// it reports a fatal error. CAP.TO applies to each change of RDY, so the wait
    /// begins again, once, when EN is cleared.
    fn disabled(&mut self, now_ms: u64) -> Result<bool, Error> {
        let status = self.status()?;
        let settings = self.access.read32(wire::CC);
        if settings == u32::MAX {
            return Err(Error::Offline);
        }
        if settings & wire::CC_ENABLE == 0 {
            let waited = !self.blind_stop || self.within(now_ms, self.ready_ms).is_err();
            return Ok(waited && status & wire::CSTS_READY == 0);
        }
        if !self.stop_sent && status & (wire::CSTS_READY | wire::CSTS_FATAL) != 0 {
            self.stop_sent = true;
            self.blind_stop = status & wire::CSTS_READY == 0;
            self.since = now_ms;
            self.access.barrier();
            self.access.write32(wire::CC, settings & !wire::CC_ENABLE);
        }
        Ok(false)
    }

    /// Base 3.5.1, steps 2 to 5.
    fn enable(&mut self) {
        for page in Page::ALL {
            self.access.clear(page);
        }
        let submission = self.access.physical(Page::AdminSubmission);
        let completion = self.access.physical(Page::AdminCompletion);
        let last = QUEUE_ENTRIES - 1;
        for (offset, value) in [
            (wire::AQA, last << 16 | last),
            (wire::ASQ_LOW, submission as u32),
            (wire::ASQ_HIGH, (submission >> 32) as u32),
            (wire::ACQ_LOW, completion as u32),
            (wire::ACQ_HIGH, (completion >> 32) as u32),
            (wire::CC, wire::CC_SETTINGS),
        ] {
            self.access.write32(offset, value);
        }
        self.access.barrier();
        self.access
            .write32(wire::CC, wire::CC_SETTINGS | wire::CC_ENABLE);
    }

    fn advance(&mut self, now_ms: u64) -> Result<(), Error> {
        match self.state {
            State::Disabling => {
                if !self.disabled(now_ms)? {
                    return self.within(now_ms, self.ready_ms);
                }
                self.enable();
                self.state = State::Enabling;
                self.since = now_ms;
            }
            State::Enabling => {
                let status = self.status()?;
                if status & wire::CSTS_FATAL != 0 {
                    return Err(Error::Io);
                }
                if status & wire::CSTS_READY == 0 {
                    return self.within(now_ms, self.ready_ms);
                }
                self.step(Step::Controller, now_ms);
            }
            // The notice matters more than the end of the queues: it goes out in any case.
            #[cfg(not(feature = "look-only"))]
            State::Admin(step @ (Step::DeleteSubmission | Step::DeleteCompletion)) => {
                self.healthy()?;
                match self.completion(ADMIN) {
                    Ok(None) if self.within(now_ms, DELETE_MS).is_ok() => {}
                    Ok(Some(_)) if step == Step::DeleteSubmission => {
                        self.step(Step::DeleteCompletion, now_ms);
                    }
                    _ => self.halt(now_ms),
                }
            }
            State::Admin(step) => {
                let Some((status, value)) = self.completion(ADMIN)? else {
                    self.healthy()?;
                    return self.within(now_ms, COMMAND_LIMIT_MS);
                };
                match self.finish(step, status, value)? {
                    Some(next) => self.step(next, now_ms),
                    None => {
                        self.started = true;
                        self.state = State::Ready;
                    }
                }
            }
            State::Halting => {
                let status = self.status()?;
                if status & wire::CSTS_FATAL != 0 {
                    return Err(Error::Io);
                }
                if status & (wire::CSTS_SHUTDOWN | wire::CSTS_SUBSYSTEM) != wire::CSTS_SHUTDOWN_DONE
                {
                    return self.within(now_ms, self.shutdown_ms);
                }
                self.state = State::Halted;
            }
            _ => return Err(Error::Offline),
        }
        Ok(())
    }

    /// Tells the controller that the power goes off.
    fn halt(&mut self, now_ms: u64) {
        self.access.write32(
            wire::CC,
            wire::CC_SETTINGS | wire::CC_ENABLE | wire::CC_SHUTDOWN,
        );
        self.state = State::Halting;
        self.since = now_ms;
    }

    /// Sends the command of one admin step.
    fn step(&mut self, step: Step, now_ms: u64) {
        let data = self.access.physical(Page::Data);
        #[cfg(not(feature = "look-only"))]
        let entries = self.queues[IO].entries;
        let command = match step {
            Step::Controller => Command::identify(wire::IDENTIFY_CONTROLLER, 0, data),
            Step::Namespaces => Command::identify(wire::ACTIVE_NAMESPACES, 0, data),
            Step::Namespace => Command::identify(wire::IDENTIFY_NAMESPACE, self.namespace, data),
            Step::Cache => Command::cache_state(),
            #[cfg(not(feature = "look-only"))]
            Step::QueueCount => Command::one_queue_pair(),
            #[cfg(not(feature = "look-only"))]
            Step::CreateCompletion => {
                Command::create_completion(entries, self.access.physical(Page::Completion))
            }
            #[cfg(not(feature = "look-only"))]
            Step::CreateSubmission => {
                Command::create_submission(entries, self.access.physical(Page::Submission))
            }
            #[cfg(not(feature = "look-only"))]
            Step::DeleteSubmission => Command::delete_submission(),
            #[cfg(not(feature = "look-only"))]
            Step::DeleteCompletion => Command::delete_completion(),
        };
        self.access.clear(Page::Data);
        self.issue(ADMIN, command);
        self.state = State::Admin(step);
        self.since = now_ms;
    }

    /// Checks the answer of one admin step and names the next.
    fn finish(&mut self, step: Step, status: u32, value: u32) -> Result<Option<Step>, Error> {
        match refusal(status) {
            None => {}
            // A cache is present but its state is unknown: treat it as on.
            Some(_) if step == Step::Cache => return Ok(AFTER_LOOK),
            Some(Completion::Unsupported) => return Err(Error::Unsupported),
            Some(_) => return Err(Error::Io),
        }
        Ok(Some(match step {
            Step::Controller => {
                self.accept_controller()?;
                Step::Namespaces
            }
            Step::Namespaces => {
                let first = u32::from_le_bytes(self.field(0));
                if first == 0 || u32::from_le_bytes(self.field(4)) != 0 {
                    // No namespace, or several: which one to use is not decided here.
                    return Err(Error::Unsupported);
                }
                // Base 3.2.1.2: the two highest values name no single namespace.
                if first > self.last_namespace || first >= 0xffff_fffe {
                    return Err(Error::Protocol);
                }
                self.namespace = first;
                Step::Namespace
            }
            Step::Namespace => {
                self.accept_namespace()?;
                match self.disk.write_cache {
                    WriteCache::Absent => return Ok(AFTER_LOOK),
                    _ => Step::Cache,
                }
            }
            Step::Cache => {
                if value & 1 == 0 {
                    self.disk.write_cache = WriteCache::Off;
                }
                return Ok(AFTER_LOOK);
            }
            #[cfg(not(feature = "look-only"))]
            Step::QueueCount => Step::CreateCompletion,
            #[cfg(not(feature = "look-only"))]
            Step::CreateCompletion => Step::CreateSubmission,
            // `advance` handles the end of the queues itself.
            #[cfg(not(feature = "look-only"))]
            Step::CreateSubmission | Step::DeleteSubmission | Step::DeleteCompletion => {
                return Ok(None)
            }
        }))
    }

    fn field<const N: usize>(&self, offset: usize) -> [u8; N] {
        let mut bytes = [0; N];
        self.access.load(Page::Data, offset, &mut bytes);
        bytes
    }

    fn accept_controller(&mut self) -> Result<(), Error> {
        // 0 is a controller from before revision 1.4, 1 an I/O controller.
        let [kind] = self.field(controller::KIND);
        if kind > 1 {
            return Err(Error::Unsupported);
        }
        // The low half is the required size, the high half the largest.
        let [submission, completion] = self.field(controller::ENTRY_SIZES);
        if submission & 0xf > 6
            || submission >> 4 < 6
            || completion & 0xf > 4
            || completion >> 4 < 4
        {
            return Err(Error::Unsupported);
        }
        // MDTS limits only `Operation::Zero`: its smallest limit is 8 KiB, and no other request
        // is larger.
        self.last_namespace = u32::from_le_bytes(self.field(controller::LAST_NAMESPACE));
        let typical = u32::from_le_bytes(self.field(controller::SHUTDOWN_LATENCY));
        self.shutdown_ms =
            (u64::from(typical) / 1000 * 2).clamp(*SHUTDOWN_MS.start(), *SHUTDOWN_MS.end());
        [self.largest_transfer] = self.field(controller::LARGEST_TRANSFER);
        let [cache] = self.field(controller::WRITE_CACHE);
        if cache & 1 == 0 {
            self.disk.write_cache = WriteCache::Absent;
        } else if self.disk.write_cache == WriteCache::Absent {
            // Only when asked again: `same_disk` sees the difference.
            self.disk.write_cache = WriteCache::On;
        }
        self.identity = Identity {
            model: self.field(controller::MODEL),
            serial: self.field(controller::SERIAL),
        };
        Ok(())
    }

    fn accept_namespace(&mut self) -> Result<(), Error> {
        let blocks = u64::from_le_bytes(self.field(namespace::SIZE));
        // NVM 5.6: without LBAFEE, which the driver leaves off, at most 16 formats.
        let [format] = self.field(namespace::FORMAT);
        let [last_common] = self.field(namespace::LAST_COMMON_FORMAT);
        let [unique] = self.field(namespace::UNIQUE_FORMATS);
        let last = u32::from(last_common) + u32::from(unique);
        if u32::from(format & 0xf) > last {
            return Err(Error::Protocol);
        }
        // NVM figure 123: with more formats, bits 6:5 are a part of the index.
        if last > 15 && format & 0x60 != 0 {
            return Err(Error::Unsupported);
        }
        let entry = namespace::FORMAT_LIST + 4 * usize::from(format & 0xf);
        let entry = u32::from_le_bytes(self.field(entry));
        let [protection] = self.field(namespace::PROTECTION);
        let [attributes] = self.field(namespace::ATTRIBUTES);
        // NVM figure 125: no metadata, and sectors of 512 or 4,096 bytes.
        let sector_bytes = match entry >> 16 & 0xff {
            9 => 512,
            12 => 4096,
            _ => return Err(Error::Unsupported),
        };
        if entry & 0xffff != 0 || protection & 7 != 0 {
            return Err(Error::Unsupported);
        }
        let capacity = blocks
            .checked_mul(u64::from(sector_bytes) / SECTOR_BYTES as u64)
            .ok_or(Error::Range)?;
        // Every byte of the disk has a 64-bit address.
        if capacity == 0 || capacity > u64::MAX / SECTOR_BYTES as u64 {
            return Err(Error::Range);
        }
        self.disk.capacity = capacity;
        self.disk.sector_bytes = sector_bytes;
        self.disk.write_protected = attributes & 1 != 0;
        Ok(())
    }
}

#[cfg(not(feature = "look-only"))]
impl<A: Access> Device<A> {
    /// The bounds of a request, before anything is written.
    fn check(&self, operation: Operation) -> Result<(), Error> {
        if matches!(operation, Operation::Flush | Operation::Identity) {
            return Ok(());
        }
        if let Operation::Zero { sector, count } = operation {
            let fits = (1..=self.zero_limit()).contains(&count)
                && count.is_multiple_of(ZERO_UNIT)
                && self.whole(operation)
                && sector
                    .checked_add(count)
                    .is_some_and(|end| end <= self.disk.capacity);
            return if fits { Ok(()) } else { Err(Error::Range) };
        }
        if operation.is_mutating() && self.disk.write_protected {
            return Err(Error::Unsupported);
        }
        let large = two_pages(operation) && self.access.has_read_page() && self.whole(operation);
        if let Operation::Read { offset, length, .. } = operation {
            let slice = length != 0 && offset.checked_add(length).is_some_and(|end| end <= 512);
            if !large && !slice && !(offset == 0 && virtio_core::whole_sectors(length)) {
                return Err(Error::Range);
            }
        }
        let (sector, sectors) = (operation.sector(), operation.sectors());
        if (!large && !(1..=MAX_SECTORS).contains(&sectors))
            || sector
                .checked_add(sectors)
                .is_none_or(|end| end > self.disk.capacity)
        {
            return Err(Error::Range);
        }
        Ok(())
    }

    /// Sectors of 512 bytes in one sector of the disk.
    fn blocks(&self) -> u64 {
        u64::from(self.disk.sector_bytes) / SECTOR_BYTES as u64
    }
    /// The operation covers only whole sectors of the disk, so it is one command.
    fn whole(&self, operation: Operation) -> bool {
        let blocks = self.blocks();
        operation.sector().is_multiple_of(blocks) && operation.sectors().is_multiple_of(blocks)
    }
    /// What the operation covers of the disk's sector at `part.next`: that sector's first
    /// sector of 512 bytes, and the ones that count.
    fn covered(&self, operation: Operation) -> (u64, core::ops::Range<u64>) {
        let start = self.part.next - self.part.next % self.blocks();
        let end = operation.sector() + operation.sectors();
        (start, self.part.next..end.min(start + self.blocks()))
    }
    /// Copies the covered sectors between the page of the controller and the kept page.
    fn copy_part(&mut self, operation: Operation, from: Page, to: Page) {
        let (start, covered) = self.covered(operation);
        for sector in covered {
            let place = |page| {
                let first = if page == Page::Data {
                    start
                } else {
                    operation.sector()
                };
                (sector - first) as usize * SECTOR_BYTES
            };
            let mut bytes = [0; SECTOR_BYTES];
            self.access.load(from, place(from), &mut bytes);
            self.access.store(to, place(to), &bytes);
        }
    }
    /// Sends the first command for the disk's sector at `part.next`.
    fn next_part(&mut self, operation: Operation) {
        self.access.clear(Page::Data);
        let (_, covered) = self.covered(operation);
        let all = covered.end - covered.start == self.blocks();
        self.part.merging = operation.is_mutating() && !all;
        let write = operation.is_mutating() && all;
        if write {
            self.copy_part(operation, Page::Kept, Page::Data);
        }
        self.transfer_part(write);
    }
    fn transfer_part(&mut self, write: bool) {
        let block = self.part.next / self.blocks();
        let data = self.access.physical(Page::Data);
        let command = Command::transfer(write, self.namespace, block, 1, data);
        self.issue(IO, command);
    }
    /// Uses the successful answer to one command of a request in parts, and sends the next
    /// command. `true`: there is none.
    fn advance_part(&mut self, operation: Operation) -> bool {
        if self.part.merging {
            self.part.merging = false;
            self.copy_part(operation, Page::Kept, Page::Data);
            self.transfer_part(true);
            return false;
        }
        if !operation.is_mutating() {
            self.copy_part(operation, Page::Data, Page::Kept);
        }
        let (_, covered) = self.covered(operation);
        self.part.next = covered.end;
        if covered.end == operation.sector() + operation.sectors() {
            return true;
        }
        self.next_part(operation);
        false
    }
}

impl<A: Access> Device<A> {
    /// Writes one command and rings its doorbell. The queue has no other command.
    fn issue(&mut self, queue: usize, command: Command) {
        // Base figure 92: FFFFh names no command.
        self.next_identifier = match self.next_identifier.wrapping_add(1) {
            u16::MAX => 0,
            next => next,
        };
        let identifier = self.next_identifier;
        let entry = &mut self.queues[queue];
        let offset = entry.tail as usize * wire::COMMAND_BYTES;
        self.access
            .store(entry.submission(), offset, &command.encode(identifier));
        self.access.barrier();
        entry.tail = (entry.tail + 1) % entry.entries;
        entry.waiting = Some(identifier);
        let doorbell = wire::DOORBELLS + 2 * u64::from(entry.id) * self.stride;
        self.access.write32(doorbell, entry.tail);
    }

    /// The last word of the next completion, if its phase bit shows that it is new.
    fn next_completion(&self, queue: &Queue) -> Option<u32> {
        let offset = queue.head as usize * wire::COMPLETION_BYTES;
        let last = self.access.load32(queue.completion(), offset + 12);
        (last >> 16 & 1 == u32::from(queue.phase)).then_some(last)
    }

    /// Takes the completion of the outstanding command: status and dword 0. Each word
    /// is read once, the phase bit first, because the controller can change them.
    fn completion(&mut self, queue: usize) -> Result<Option<(u32, u32)>, Error> {
        let entry = self.queues[queue];
        if self.next_completion(&self.queues[1 - queue]).is_some() {
            return Err(Error::Protocol);
        }
        let Some(last) = self.next_completion(&entry) else {
            return Ok(None);
        };
        self.access.barrier();
        let offset = entry.head as usize * wire::COMPLETION_BYTES;
        let value = self.access.load32(entry.completion(), offset);
        let source = self.access.load32(entry.completion(), offset + 8);
        // Only this command was outstanding, so the controller has read up to the tail.
        if entry.waiting != Some(last as u16)
            || source >> 16 != u32::from(entry.id)
            || source & 0xffff != entry.tail
        {
            return Err(Error::Protocol);
        }
        let entry = &mut self.queues[queue];
        entry.waiting = None;
        entry.head = (entry.head + 1) % entry.entries;
        if entry.head == 0 {
            entry.phase = !entry.phase;
        }
        let doorbell = wire::DOORBELLS + (2 * u64::from(entry.id) + 1) * self.stride;
        let head = entry.head;
        // The entry is read before its slot is free again.
        self.access.barrier();
        self.access.write32(doorbell, head);
        Ok(Some((last >> 17, value)))
    }

    /// With no command outstanding, a new completion answers nothing that was asked.
    #[cfg(not(feature = "look-only"))]
    fn no_stray_completion(&self) -> Result<(), Error> {
        if self
            .queues
            .iter()
            .any(|queue| self.next_completion(queue).is_some())
        {
            return Err(Error::Protocol);
        }
        Ok(())
    }
}

#[cfg(not(feature = "look-only"))]
impl<A: Access> Device<A> {
    /// Asks a running disk again for what it reported at the start.
    fn ask_again(&mut self, step: Step, now_ms: u64) {
        let (kind, namespace) = match step {
            Step::Controller => (wire::IDENTIFY_CONTROLLER, 0),
            _ => (wire::IDENTIFY_NAMESPACE, self.namespace),
        };
        self.access.clear(Page::Data);
        let data = self.access.physical(Page::Data);
        self.issue(ADMIN, Command::identify(kind, namespace, data));
        self.asked = step;
        self.since = now_ms;
    }

    /// The controller and then the namespace must still report the accepted disk.
    fn same_disk(&mut self, now_ms: u64) -> Result<Option<Completion>, Error> {
        let answer = self.completion(ADMIN)?;
        // Also after an answer: the disk that gave it must still be there.
        self.healthy()?;
        let Some((status, _)) = answer else {
            self.within(now_ms, COMMAND_LIMIT_MS)?;
            return Ok(None);
        };
        if let Some(refused) = refusal(status) {
            return Ok(Some(refused));
        }
        let accepted = (self.disk, self.identity);
        let result = match self.asked {
            Step::Controller => self.accept_controller(),
            _ => self.accept_namespace(),
        };
        let reported = (self.disk, self.identity);
        (self.disk, self.identity) = accepted;
        result?;
        if reported != accepted {
            return Err(Error::Protocol);
        }
        if self.asked == Step::Controller {
            self.ask_again(Step::Namespace, now_ms);
            return Ok(None);
        }
        Ok(Some(Completion::Success))
    }

    fn outcome(&mut self, operation: Operation, now_ms: u64) -> Result<Option<Completion>, Error> {
        if self.state != State::Ready {
            return Err(Error::Offline);
        }
        if operation == Operation::Identity {
            return self.same_disk(now_ms);
        }
        if operation == Operation::Flush && self.disk.write_cache == WriteCache::Absent {
            self.healthy()?;
            return Ok(Some(Completion::Success));
        }
        if let Some((status, _)) = self.completion(IO)? {
            if let Some(refused) = refusal(status) {
                return Ok(Some(refused));
            }
            if self.whole(operation) {
                return Ok(Some(Completion::Success));
            }
            self.healthy()?;
            self.since = now_ms;
            return Ok(self.advance_part(operation).then_some(Completion::Success));
        }
        self.healthy()?;
        self.within(now_ms, COMMAND_LIMIT_MS)?;
        Ok(None)
    }
}

/// `None` for success. Base 4.2.3: bits 7:0 are the status code and 10:8 its type; an
/// unknown command or field is unsupported and all else is a failure.
fn refusal(status: u32) -> Option<Completion> {
    match status & 0x7ff {
        0 => None,
        1 | 2 => Some(Completion::Unsupported),
        _ => Some(Completion::Io),
    }
}

#[cfg(all(test, target_arch = "x86_64", not(feature = "look-only")))]
mod read_pages {
    extern crate std;
    use super::*;
    use virtio_core::PHYSICAL_LIMIT;

    #[repr(align(4096))]
    struct Memory([[u8; PAGE_BYTES]; 9]);

    impl Memory {
        fn mapped(&mut self, data: u64) -> (Mapped, *mut u8) {
            let base = (&raw mut self.0).cast::<u8>();
            let at = |i| base.wrapping_add(i * PAGE_BYTES);
            let mut pages = core::array::from_fn(|i| (at(2 + i), (1 + i as u64) * 4096));
            pages[Page::Data as usize].1 = data;
            // SAFETY: private aligned backing for two register pages and six
            // distinct frames. The test stops using the mappings before reuse.
            let mapped = unsafe { Mapped::new(base, 8192, pages) }.ok().unwrap();
            (mapped, at(8))
        }
    }

    #[test]
    fn rejects_displaced_overlapping_or_out_of_range_pages() {
        let mut ram = Memory([[0; PAGE_BYTES]; 9]);
        for (first, second, index, offset) in [
            (0x9000, 0xb000, 8, 0),
            (0x9000, 0xa000, 8, 1),
            (0x9000, 0xa000, 7, 0),
            (0x9000, 0xa000, 1, 0),
            (0x5000, 0x6000, 8, 0), // Kept
            (PHYSICAL_LIMIT - 4096, PHYSICAL_LIMIT, 8, 0),
            (0x9000, u64::MAX, 8, 0),
        ] {
            let addr = (&raw mut ram.0)
                .cast::<u8>()
                .wrapping_add(index * PAGE_BYTES + offset);
            let (mapped, _) = ram.mapped(first);
            // SAFETY: invalid descriptors are only checked, never dereferenced.
            let result = unsafe { mapped.with_read_page((addr, second)) };
            assert!(matches!(result, Err(Error::Range)));
        }
    }

    #[test]
    fn two_pages_read_only_with_a_second_frame() {
        for sector_bytes in [512, 4096] {
            for extra in [false, true] {
                let mut ram = Memory([[0; PAGE_BYTES]; 9]);
                let (mut access, tail) = ram.mapped(0x9000);
                if extra {
                    // SAFETY: final disjoint aligned frame in the same live
                    // backing store. No hardware runs in this test.
                    access = unsafe { access.with_read_page((tail, 0xa000)) }
                        .ok()
                        .unwrap();
                }
                access.write32(wire::CAP_LOW, 63);
                access.write32(wire::CAP_HIGH, 1 << 5);
                access.write32(wire::CSTS, wire::CSTS_READY);
                let mut d = Device::start(access, 0).unwrap();
                // Isolate submission and completion from controller discovery.
                d.state = State::Ready;
                d.disk = Disk {
                    capacity: 32,
                    sector_bytes,
                    write_cache: WriteCache::On,
                    write_protected: false,
                };
                d.namespace = 1;
                let read = |sector, offset, length| Operation::Read {
                    sector,
                    offset,
                    length,
                };
                let write = Operation::Write {
                    sector: 0,
                    count: 16,
                };
                assert_eq!(d.submit(write, Some(&[1; 8192]), 0), Err(Error::Range));
                for bad in [
                    read(0, 1, 8192),
                    read(0, 0, 8704),
                    read(0, 0, 4608),
                    read(24, 0, 8192),
                    read(u64::MAX, 0, 8192),
                ] {
                    assert_eq!(d.submit(bad, None, 0), Err(Error::Range));
                }
                let op = read(16, 0, 8192);
                if !extra {
                    assert_eq!(d.submit(op, None, 0), Err(Error::Range));
                    d.submit(read(0, 0, 4096), None, 0).unwrap();
                    assert_eq!(d.access.load32(Page::Submission, 32), 0);
                    continue;
                }
                if sector_bytes == 4096 {
                    assert_eq!(d.submit(read(1, 0, 8192), None, 0), Err(Error::Range));
                }
                d.access.store(Page::ReadTail, 0, &[1; PAGE_BYTES]);
                d.submit(op, None, 0).unwrap();
                let mut command = [0; 64];
                d.access.load(Page::Submission, 0, &mut command);
                assert_eq!(command[0], 2);
                assert_eq!(command[24..32], 0x9000u64.to_le_bytes());
                assert_eq!(command[32..40], 0xa000u64.to_le_bytes());
                assert_eq!(
                    command[40..48],
                    u64::from(8192 / sector_bytes).to_le_bytes()
                );
                assert_eq!(command[48..52], (8192 / sector_bytes - 1).to_le_bytes());
                assert_eq!(d.access.load32(Page::ReadTail, PAGE_BYTES - 4), 0);
                d.access.store(Page::Data, 0, &[3; PAGE_BYTES]);
                d.access.store(Page::ReadTail, 0, &[4; PAGE_BYTES]);
                d.access
                    .store(Page::Completion, 8, &0x10001u32.to_le_bytes());
                d.access
                    .store(Page::Completion, 12, &0x10001u32.to_le_bytes());
                let mut out = [9; 8194];
                assert_eq!(d.poll_into(1, &mut out[..8191]), Err(Error::Invalid));
                assert_eq!(out, [9; 8194]);
                assert_eq!(d.poll_into(1, &mut out[1..]), Ok(Some(Completion::Success)));
                assert_eq!(out[1..4097], [3; PAGE_BYTES]);
                assert_eq!(out[4097..8193], [4; PAGE_BYTES]);
                assert_eq!((out[0], out[8193]), (9, 9));
            }
        }
    }

    #[repr(align(4096))]
    struct Long([[u8; PAGE_BYTES]; RANGE_PAGES + 1]);

    #[test]
    fn a_range_has_a_list_of_its_pages_and_no_other_place() {
        let page = PAGE_BYTES as u64;
        let mut ram = Memory([[0; PAGE_BYTES]; 9]);
        let mut long = std::boxed::Box::new(Long([[0; PAGE_BYTES]; RANGE_PAGES + 1]));
        let list = (&raw mut long.0).cast::<u8>();
        let data = list.wrapping_add(PAGE_BYTES);
        let inside = (&raw mut ram.0).cast::<u8>();
        for (list, data) in [
            ((list, 0x9000), (data, 0x10_0000)), // Data
            ((list, 0x8_0000), (data, 0x9000 - page)),
            ((list, 0x10_0000 + page), (data, 0x10_0000)),
            ((list, 0x10_0000 + 31 * page), (data, 0x10_0000)),
            ((list, 0x8_0001), (data, 0x10_0000)),
            ((list, 0), (data, 0x10_0000)),
            ((list, 0x8_0000), (data, PHYSICAL_LIMIT - 31 * page)),
            ((list, 0x8_0000), (data, u64::MAX - page + 1)),
            ((data, 0x8_0000), (data, 0x10_0000)),
            (
                (data.wrapping_add(31 * PAGE_BYTES), 0x8_0000),
                (data, 0x10_0000),
            ),
            ((list, 0x8_0000), (inside, 0x10_0000)),
            ((core::ptr::null_mut(), 0x8_0000), (data, 0x10_0000)),
        ] {
            let (mapped, _) = ram.mapped(0x9000);
            // SAFETY: a refusal comes before the first access.
            let result = unsafe { mapped.with_range(list, data) };
            assert!(matches!(result, Err(Error::Range)));
        }
        let (mapped, _) = ram.mapped(0x9000);
        // SAFETY: 33 aligned pages that only this value uses until the end of the test.
        let mut access = unsafe { mapped.with_range((list, 0x8_0000), (data, 0x10_0000)) }
            .ok()
            .unwrap();
        let range = access.range().unwrap();
        assert_eq!((range.data, range.list), (0x10_0000, 0x8_0000));
        let entry = |i: usize| {
            // SAFETY: inside the list page.
            unsafe { list.cast::<u64>().wrapping_add(i).read_volatile() }
        };
        for i in 0..PAGE_BYTES / 8 {
            let page = if i < 31 {
                0x10_0000 + (i as u64 + 1) * page
            } else {
                0
            };
            assert_eq!(entry(i), page);
        }
        assert!(access.range_is_zero(RANGE_PAGES));
        // SAFETY: inside the data pages.
        unsafe { data.wrapping_add(2 * PAGE_BYTES - 1).write_volatile(1) };
        assert!(access.range_is_zero(1) && !access.range_is_zero(2));
        assert!(!access.range_is_zero(0) && !access.range_is_zero(RANGE_PAGES + 1));
        access.fill_range();
        // SAFETY: as above.
        assert!((0..RANGE_PAGES * PAGE_BYTES)
            .all(|i| unsafe { data.wrapping_add(i).read_volatile() } == 0xff));
        assert_eq!(entry(0), 0x10_0000 + page);
        assert_eq!(entry(31), 0);
    }
}
