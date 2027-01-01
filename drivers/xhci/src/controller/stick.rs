//! A USB stick or USB disk, which is only read. `Disk` of the USB library says what to send and
//! judges the answers; here are the two bulk endpoints, the buffer and the recovery.
//!
//! Limits:
//! - One at a time, at high speed.
//! - shortcut: one page for each read, longer reads need chained entries; do that when the speed
//!   of a stick matters.
use super::*;
use nieuw_os_usb_core::storage::{
    select, Command, Disk, Event as DiskEvent, Gone, Outcome, Size, Step as Work, PACKET, PAUSE_MS,
    START_LIMIT_MS,
};

/// Sticks that are known at the same time. The next one is refused.
pub(super) const STICKS: usize = if cfg!(feature = "usb-storage") { 1 } else { 0 };
/// The page for its blocks, behind those of the devices. It exists only with a stick.
const BUFFER: usize = FIRST_SCRATCHPAD - STICKS;
/// The command, in the second page of the device, which the controller only reads.
const COMMAND: usize = 3 * RING_BYTES;
/// Other answers, in the first page of the device: a stick has no reports.
const ANSWER: usize = REPORTS;
/// For one transfer, in milliseconds. A disk that has to start turning can need seconds.
const BULK_LIMIT: u64 = 5_000;

const RESET_ENDPOINT: u32 = 14;
// Completion codes (6.4.5).
const BABBLE: u8 = 3;
const BUS_ERROR: u8 = 4;
const STALL: u8 = 6;
const NOT_RUNNING: u8 = 19;

/// The stick left, or it is not used any more. Its lifetime never comes back.
#[cfg(feature = "usb-storage")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StickGone;

#[derive(Debug)]
pub(super) struct Stick {
    /// Its place in `devices`.
    index: usize,
    disk: Disk,
    from: Pipe,
    to: Pipe,
    /// The transfer under way, and its completion code and missing bytes.
    entry: Option<u64>,
    done: Option<(u8, usize)>,
    /// That transfer took too long. Its endpoint stops before anything else happens.
    late: bool,
    /// Start of the step under way.
    since: u64,
    began: u64,
    size: Option<Size>,
    read: Read,
    /// Why it has to go.
    gone: Option<Gone>,
}

#[derive(Debug)]
struct Pipe {
    /// Device context index of the endpoint (4.5.1).
    endpoint: u8,
    ring: Ring,
}

/// What its user asked for.
#[cfg_attr(not(feature = "usb-storage"), expect(dead_code))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Read {
    /// What is still under way is for nobody.
    Nothing,
    /// So many bytes are under way.
    Busy(usize),
    /// So many bytes wait in the buffer; 0 when they could not be read.
    Full(usize),
}

/// The steps that need the command ring or the control endpoint.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum StickStep {
    Stop,
    Reset,
    Renew,
    Request,
}

impl Stick {
    pub(super) fn is_storage(configuration: &[u8], speed: Speed) -> bool {
        STICKS != 0 && speed == Speed::High && select(configuration).is_some()
    }
    fn find(configuration: &[u8], index: usize, now: u64) -> Option<Self> {
        let found = select(configuration)?;
        let ring = |place| Ring::new(FIRST_DEVICE + 2 * index + 1, RING_BYTES * place);
        Some(Self {
            index,
            disk: Disk::new(found),
            from: Pipe {
                endpoint: (found.input & 15) * 2 + 1,
                ring: ring(1),
            },
            to: Pipe {
                endpoint: found.output * 2,
                ring: ring(2),
            },
            entry: None,
            done: None,
            late: false,
            since: now,
            began: now,
            size: None,
            read: Read::Nothing,
            gone: None,
        })
    }
    fn numbers(&self) -> [u8; 2] {
        [self.from.endpoint, self.to.endpoint]
    }
    /// The endpoint of a step, which is that from the device when `true`.
    fn pipe(&mut self, from: bool) -> &mut Pipe {
        if from {
            &mut self.from
        } else {
            &mut self.to
        }
    }
}

impl<A: Access> Controller<A> {
    fn stick_of(&mut self, index: usize) -> Option<&mut Stick> {
        self.sticks.iter_mut().flatten().find(|s| s.index == index)
    }
    /// The stick, when it can be used.
    fn live_stick(&mut self) -> Option<&mut Stick> {
        let devices = &self.devices;
        self.sticks.iter_mut().flatten().find(|stick| {
            devices[stick.index]
                .as_ref()
                .is_some_and(|device| device.ready && !device.leaving)
        })
    }
    /// Its endpoints, for when it leaves.
    pub(super) fn stick_numbers(&self, index: usize) -> Option<[u8; 2]> {
        let mut sticks = self.sticks.iter().flatten();
        sticks.find(|s| s.index == index).map(Stick::numbers)
    }
    /// Why it leaves. Nothing when it was not its own fault.
    pub(super) fn stick_reason(&self, index: usize) -> Option<Reason> {
        let mut sticks = self.sticks.iter().flatten();
        #[cfg(feature = "usb-storage")]
        return sticks.find(|s| s.index == index)?.gone.map(Reason::Stick);
        #[cfg(not(feature = "usb-storage"))]
        return sticks.find(|s| s.index == index).map(|_| Reason::Transfer);
    }
    /// Its slot is free, so nothing writes to the buffer any more.
    pub(super) fn forget_stick(&mut self, index: usize) {
        if self.stick_of(index).is_some() {
            self.clear(BUFFER);
            self.sticks.fill_with(|| None);
        }
    }

    /// Adds the endpoints of a stick.
    pub(super) fn configure_stick(&mut self, job: &mut Job, bytes: &[u8], now: u64) -> Next {
        let index = usize::from(job.slot) - 1;
        let Some(place) = self.sticks.iter_mut().find(|stick| stick.is_none()) else {
            #[cfg(feature = "usb-storage")]
            return Next::Fail(Reason::SecondStick);
            #[cfg(not(feature = "usb-storage"))]
            return Next::Fail(Reason::NoInput);
        };
        *place = Stick::find(bytes, index, now);
        let Some(stick) = place else {
            return Next::Fail(Reason::Descriptor);
        };
        let pipes = [
            (stick.from.endpoint, stick.from.ring),
            (stick.to.endpoint, stick.to.ring),
        ];
        job.configuration = bytes[5];
        self.add_bulk(job, index, &pipes, 0, now);
        job.step = Step::Endpoints;
        Next::Wait
    }
    /// Gives the controller bulk endpoints, after it took away those in `dropped`.
    fn add_bulk(
        &mut self,
        job: &mut Job,
        index: usize,
        pipes: &[(u8, Ring)],
        dropped: u32,
        now: u64,
    ) {
        let last = self
            .stick_numbers(index)
            .map_or(1, |[from, to]| from.max(to));
        let added = pipes.iter().fold(1, |flags, pipe| flags | 1 << pipe.0);
        self.new_context(index, added, last.into());
        self.context(0, 0, dropped);
        for (endpoint, ring) in pipes {
            // 6.2.3: bulk from and to the device, and the average that 4.14.1.1 advises.
            let kind = if endpoint % 2 == 1 { 6 } else { 2 };
            self.endpoint_context(*endpoint, kind, PACKET, *ring, 3 * 1024);
        }
        let context = self.input_context();
        self.command(job, now, CONFIGURE_ENDPOINT, context, 0);
    }

    /// The end of a transfer of a stick. False when it belongs to something else.
    pub(super) fn stick_packet(
        &mut self,
        index: usize,
        pointer: u64,
        code: u8,
        left: usize,
    ) -> bool {
        let Some(stick) = self.stick_of(index).filter(|s| s.entry == Some(pointer)) else {
            return false;
        };
        stick.done = Some((code, left));
        true
    }

    /// Goes on with the stick, as far as that needs no job.
    pub(super) fn drive_stick(&mut self, now: u64) {
        let Some(stick) = self.live_stick() else {
            return;
        };
        if stick.size.is_none() && now.saturating_sub(stick.began) > START_LIMIT_MS {
            return self.drop_stick(Gone::NotReady);
        }
        let Some(work) = stick.disk.step().filter(|_| !stick.late) else {
            return;
        };
        let elapsed = now.saturating_sub(stick.since);
        let (index, pending, done) = (stick.index, stick.entry.is_some(), stick.done.take());
        let (length, from, buffer) = match work {
            Work::Send(command) => {
                if !pending {
                    self.store_command(index, command);
                }
                let page = FIRST_DEVICE + 2 * index + 1;
                (command.bytes().len(), false, (page, COMMAND))
            }
            Work::Receive(length) => (length.into(), true, (FIRST_DEVICE + 2 * index, ANSWER)),
            Work::ReceiveBlocks(length) => (length as usize, true, (BUFFER, 0)),
            Work::Pause if elapsed >= PAUSE_MS => return self.tell_disk(Outcome::Done, now),
            // A job does the other steps.
            _ => return,
        };
        if !pending {
            return self.transfer_bulk(from, buffer, length, now);
        }
        let Some((code, left)) = done else {
            if elapsed > BULK_LIMIT {
                if let Some(stick) = self.live_stick() {
                    stick.entry = None;
                    stick.late = true;
                }
            }
            return;
        };
        let mut answer = [0; 36];
        let outcome = match code {
            STALL | BUS_ERROR | BABBLE => Outcome::Stalled,
            SUCCESS | SHORT_PACKET if left <= length => match work {
                Work::Send(_) if left != 0 => Outcome::Failed,
                Work::Send(_) => Outcome::Done,
                Work::ReceiveBlocks(_) => Outcome::Blocks((length - left) as u32),
                _ => {
                    self.access.barrier();
                    load(&self.access, buffer.0, buffer.1, &mut answer);
                    answer
                        .get(..length - left)
                        .map_or(Outcome::Failed, Outcome::Bytes)
                }
            },
            _ => Outcome::Failed,
        };
        self.tell_disk(outcome, now);
    }
    fn store_command(&mut self, index: usize, command: Command) {
        let mut padded = [0; 32];
        padded[..31].copy_from_slice(command.bytes());
        for (word, bytes) in padded.as_chunks::<4>().0.iter().enumerate() {
            let at = COMMAND + word * 4;
            let page = FIRST_DEVICE + 2 * index + 1;
            self.access.store32(page, at, u32::from_le_bytes(*bytes));
        }
    }
    fn transfer_bulk(&mut self, from: bool, buffer: (usize, usize), length: usize, now: u64) {
        let address = self.access.address(buffer.0) + buffer.1 as u64;
        let Some(stick) = self.sticks.iter_mut().flatten().next() else {
            return;
        };
        let (slot, pipe) = (stick.index as u8 + 1, stick.pipe(from));
        let endpoint = pipe.endpoint;
        let entry = pipe
            .ring
            .push(&mut self.access, address, length as u32, INTERRUPT_TRANSFER);
        stick.entry = Some(entry);
        stick.since = now;
        self.ring_doorbell(slot, endpoint);
    }
    /// The result of a step. The next one begins.
    fn tell_disk(&mut self, outcome: Outcome, now: u64) {
        let Some(stick) = self.live_stick() else {
            return;
        };
        (stick.entry, stick.late, stick.since) = (None, false, now);
        match stick.disk.finished(outcome) {
            Some(DiskEvent::Ready(size)) => stick.size = Some(size),
            Some(DiskEvent::Read(good)) => {
                stick.read = match stick.read {
                    Read::Busy(length) => Read::Full(if good { length } else { 0 }),
                    _ => Read::Nothing,
                };
                let (index, wanted) = (stick.index, stick.read != Read::Nothing);
                if !wanted {
                    self.clear(BUFFER);
                }
                let place = self.devices[index].as_ref().map(|device| device.place);
                if let Some(failures) = place.filter(|_| good).and_then(|at| self.failures(at)) {
                    *failures = 0;
                }
            }
            Some(DiskEvent::Gone(reason)) => self.drop_stick(reason),
            None => {}
        }
    }
    /// It is not used until it is plugged in again.
    fn drop_stick(&mut self, reason: Gone) {
        if let Some(stick) = self.live_stick() {
            stick.gone = Some(reason);
            let index = stick.index;
            if let Some(device) = &mut self.devices[index] {
                device.leaving = true;
            }
        }
    }

    /// Starts the next step that needs a job. Other devices go first.
    pub(super) fn stick_job(&mut self, now: u64) {
        let Some(stick) = self.live_stick() else {
            return;
        };
        let Some(work) = stick.disk.step() else {
            return;
        };
        let from = match work {
            Work::Control(_) => false,
            Work::ClearHalt(address) => address & 0x80 != 0,
            _ if !stick.late => return,
            Work::Send(_) => false,
            _ => true,
        };
        let (index, endpoint) = (stick.index, stick.pipe(from).endpoint);
        let Some(place) = self.devices[index].as_ref().map(|device| device.place) else {
            return;
        };
        let mut job = Job::new(place, now);
        job.slot = index as u8 + 1;
        if let Work::Control(setup) = work {
            self.control(&mut job, now, setup);
            job.step = Step::Stick(StickStep::Request);
        } else {
            self.command(&mut job, now, STOP_ENDPOINT, 0, u32::from(endpoint) << 16);
            job.step = Step::Stick(StickStep::Stop);
        }
        self.job = Some(job);
    }
    /// Renews an endpoint: after this it is empty and its next packet is the first again
    /// (4.6.8). Dropping and adding it does that also when it was not halted.
    pub(super) fn stick_step(
        &mut self,
        job: &mut Job,
        step: StickStep,
        done: Done,
        now: u64,
    ) -> Next {
        let Some(stick) = self.live_stick() else {
            return Next::Done;
        };
        let (index, late) = (stick.index, stick.late);
        let (from, request) = match stick.disk.step() {
            Some(Work::ClearHalt(address)) => {
                // USB 2.0, 9.4.1: ENDPOINT_HALT.
                (address & 0x80 != 0, [2, 1, 0, 0, address, 0, 0, 0])
            }
            Some(Work::Send(_)) => (false, [0; 8]),
            _ => (true, [0; 8]),
        };
        let pipe = stick.pipe(from);
        let good = done.code == SUCCESS;
        match step {
            // An endpoint that halted is not running either.
            StickStep::Stop if good || done.code == NOT_RUNNING => {
                let endpoint = u32::from(pipe.endpoint) << 16;
                self.command(job, now, RESET_ENDPOINT, 0, endpoint);
                job.step = Step::Stick(StickStep::Reset);
            }
            // An error only says that it was not halted.
            StickStep::Reset => {
                pipe.ring = Ring::new(pipe.ring.page, pipe.ring.offset.into());
                let (endpoint, ring) = (pipe.endpoint, pipe.ring);
                for at in (0..RING_BYTES).step_by(4) {
                    let at = usize::from(ring.offset) + at;
                    self.access.store32(ring.page, at, 0);
                }
                self.add_bulk(job, index, &[(endpoint, ring)], 1 << endpoint, now);
                job.step = Step::Stick(StickStep::Renew);
            }
            StickStep::Renew if good && late => {
                self.tell_disk(Outcome::Failed, now);
                return Next::Done;
            }
            StickStep::Renew if good => {
                self.control(job, now, request);
                job.step = Step::Stick(StickStep::Request);
            }
            StickStep::Request if good => {
                self.tell_disk(Outcome::Done, now);
                return Next::Done;
            }
            // It broke, or it was just pulled and the port does not say so yet. It starts again.
            _ => {
                if let Some(device) = &mut self.devices[index] {
                    device.leaving = true;
                }
                return Next::Done;
            }
        }
        Next::Wait
    }
}

#[cfg(feature = "usb-storage")]
impl<A: Access> Controller<A> {
    /// The stick that can be read, and its size.
    pub fn stick(&self) -> Option<(Lifetime, Size)> {
        if self.phase != Phase::Run {
            return None;
        }
        let stick = self.sticks.iter().flatten().next()?;
        let device = self.devices[stick.index].as_ref()?;
        let size = stick.size.filter(|_| device.ready && !device.leaving)?;
        Some((device.lifetime, size))
    }
    fn stick_with(&mut self, lifetime: Lifetime) -> Result<&mut Stick, StickGone> {
        match self.stick() {
            Some((live, _)) if live == lifetime => self.live_stick().ok_or(StickGone),
            _ => Err(StickGone),
        }
    }
    /// Asks for at most [`PAGE_BYTES`] of blocks. False, without any effect, when these blocks
    /// cannot be asked for, or when the last ones are still under way or were not taken.
    pub fn stick_read(
        &mut self,
        lifetime: Lifetime,
        first: u32,
        count: u16,
    ) -> Result<bool, StickGone> {
        let stick = self.stick_with(lifetime)?;
        let bytes = stick.size.map_or(0, |size| size.block_bytes as usize) * usize::from(count);
        if stick.read != Read::Nothing || bytes > PAGE_BYTES || !stick.disk.read(first, count) {
            return Ok(false);
        }
        stick.read = Read::Busy(bytes);
        Ok(true)
    }
    /// Copies the blocks that came and says how many bytes; 0 when they could not be read.
    /// Nothing while they are under way.
    pub fn stick_take(
        &mut self,
        lifetime: Lifetime,
        into: &mut [u8; PAGE_BYTES],
    ) -> Result<Option<usize>, StickGone> {
        let stick = self.stick_with(lifetime)?;
        let Read::Full(length) = stick.read else {
            return Ok(None);
        };
        stick.read = Read::Nothing;
        self.access.barrier();
        load(&self.access, BUFFER, 0, &mut into[..length]);
        Ok(Some(length))
    }
    /// Its user ends: what was read, or still comes, is for nobody else. Call it also when the
    /// controller stopped, before the pages get another use.
    pub fn stick_forget(&mut self, lifetime: Lifetime) {
        let devices = &self.devices;
        let mut sticks = self.sticks.iter_mut().flatten();
        let own = |device: &Device| device.lifetime == lifetime;
        if let Some(stick) = sticks.find(|s| devices[s.index].as_ref().is_some_and(own)) {
            // What is under way is wiped at its end.
            stick.read = Read::Nothing;
            self.clear(BUFFER);
        }
    }
}
