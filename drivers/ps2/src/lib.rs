#![no_std]
#![forbid(unsafe_code)]
//! Bounded polled QEMU i8042 profile. This core does not grant port access,
//! interpret GUI events, or pretend a pending hardware reset is ready.

pub const PROFILE: u32 = 1;
pub const PER_CALL_ACTIONS: usize = 8;
pub const MAX_OPERATIONS: u32 = 8192;
pub const MAX_DRAIN: u32 = 256;
pub const STEP_TICKS: u64 = 64;
/// A keyboard or mouse tests itself after a reset, which can take most of a second.
pub const SELF_TEST_TICKS: u64 = 200;
pub const RESET_TICKS: u64 = 1000;

/// Exclusive fixed port pair: status/command=0x64, data=0x60. One method is
/// one bounded scalar operation. The adapter serializes the entire call.
pub trait Ports {
    fn status(&mut self) -> u8;
    fn read_data(&mut self) -> u8;
    fn command(&mut self, byte: u8);
    fn data(&mut self, byte: u8);
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Busy,
    NeedsReset,
    WrongTicket,
    Timeout,
    ClockRollback,
    Budget,
    DrainOverflow,
    Controller,
    Response,
    UnsupportedDevice,
    CounterExhausted,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResetReport {
    pub ticket: u64,
    pub epoch: u64,
    pub discarded: u32,
    pub operations: u32,
    /// False when the second port or the mouse on it failed. That port is then off.
    pub mouse: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    Pending,
    Ready(ResetReport),
    /// No such controller, or none with a working keyboard. No byte comes until the next reset.
    Absent(ResetReport),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    pub epoch: u64,
    pub sequence: u64,
    pub status: u8,
    pub byte: u8,
}

#[derive(Clone, Copy)]
enum Action {
    Command(u8),
    Mode(bool),
    ReadMode,
    VerifyMode,
    ControllerReply(u8),
    MousePortReply,
    Device(u8, bool),
    Expect(u8, bool),
    Drain,
    FinishMousePacket,
    Done,
}
use Action::*;
const PLAN: &[Action] = &[
    Command(0xad),
    Command(0xa7),
    Drain,
    Command(0x20),
    ReadMode,
    Command(0xaa),
    ControllerReply(0x55),
    // Self-test may reset controller state; do not rely on earlier disables.
    Command(0xad),
    Command(0xa7),
    Drain,
    Command(0xab),
    ControllerReply(0),
    Command(0xa9),
    MousePortReply,
    Command(0x60),
    Mode(false),
    Command(0xae),
    Command(0xa8),
    Device(0xff, false),
    Expect(0xfa, false),
    Expect(0xaa, false),
    Device(0xf5, false),
    Expect(0xfa, false),
    Device(0xf0, false),
    Expect(0xfa, false),
    Device(2, false),
    Expect(0xfa, false),
    Command(0xd4),
    Device(0xff, true),
    Expect(0xfa, true),
    Expect(0xaa, true),
    Expect(0, true),
    Command(0xd4),
    Device(0xf6, true),
    Expect(0xfa, true),
    Command(0x60),
    Mode(true),
    Command(0x20),
    VerifyMode,
    Command(0xd4),
    Device(0xf4, true),
    Expect(0xfa, true),
    Device(0xf4, false),
    Expect(0xfa, false),
    FinishMousePacket,
    Done,
];
/// The rest of the reset after the second port failed its test.
const KEYBOARD_ONLY: &[Action] = &[
    Command(0x60),
    Mode(false),
    Command(0xae),
    Device(0xff, false),
    Expect(0xfa, false),
    Expect(0xaa, false),
    Device(0xf5, false),
    Expect(0xfa, false),
    Device(0xf0, false),
    Expect(0xfa, false),
    Device(2, false),
    Expect(0xfa, false),
    // From here when the mouse failed after the keyboard was ready.
    Command(0xa7),
    Drain,
    Command(0x60),
    Mode(true),
    Command(0x20),
    VerifyMode,
    Device(0xf4, false),
    Expect(0xfa, false),
    Done,
];
const MOUSE_OFF: usize = KEYBOARD_ONLY.len() - 9;
#[derive(Clone, Copy)]
enum State {
    Offline,
    Running,
    Ready(ResetReport),
    Failed(u64, Fault),
    /// The computer goes on without this controller.
    Absent(ResetReport),
    Closed,
}

pub struct Controller {
    state: State,
    next_ticket: u64,
    ticket: u64,
    epoch: u64,
    sequence: u64,
    plan: &'static [Action],
    step: usize,
    mouse: bool,
    // None means AUX framing was lost while waiting for the keyboard ACK.
    mouse_tail: Option<u8>,
    mode: u8,
    discarded: u32,
    operations: u32,
    /// A port without a controller always gives 0 or 0xff.
    answered: bool,
    /// This ticket had its second attempt.
    again: bool,
    drained: u32,
    resends: u8,
    last_device: Option<(usize, bool)>,
    started: u64,
    advanced: u64,
    last_now: u64,
    /// The tick in which the controller had nothing yet. The next look is in a later tick, so
    /// that a fast caller does not use up the operations before a slow device can answer.
    waited: Option<u64>,
}
impl Default for Controller {
    fn default() -> Self {
        Self::new()
    }
}
impl Controller {
    pub const fn new() -> Self {
        Self {
            state: State::Offline,
            next_ticket: 1,
            ticket: 0,
            epoch: 0,
            sequence: 1,
            plan: PLAN,
            step: 0,
            mouse: true,
            mouse_tail: Some(0),
            mode: 0,
            discarded: 0,
            operations: 0,
            answered: false,
            again: false,
            drained: 0,
            resends: 0,
            last_device: None,
            started: 0,
            advanced: 0,
            last_now: 0,
            waited: None,
        }
    }
    /// No I/O. Losing the source requires a fresh protected reset; old tickets
    /// cannot resume that reset and no previous Ready state is retained.
    pub fn detach(&mut self) {
        if !matches!(self.state, State::Closed) {
            self.state = State::Offline;
        }
    }
    pub fn begin_reset(&mut self, now: u64) -> Result<u64, Fault> {
        if matches!(self.state, State::Running) {
            return Err(Fault::Busy);
        }
        if matches!(self.state, State::Closed) {
            return Err(Fault::CounterExhausted);
        }
        if now < self.last_now {
            return Err(Fault::ClockRollback);
        }
        let Some(next) = self.next_ticket.checked_add(1) else {
            self.state = State::Closed;
            return Err(Fault::CounterExhausted);
        };
        if self.epoch.checked_add(1).is_none() || now.checked_add(RESET_TICKS).is_none() {
            self.state = State::Closed;
            return Err(Fault::CounterExhausted);
        }
        self.ticket = self.next_ticket;
        self.next_ticket = next;
        self.again = false;
        self.last_now = now;
        self.start(now);
        Ok(self.ticket)
    }
    fn start(&mut self, at: u64) {
        self.answered = false;
        self.state = State::Running;
        self.plan = PLAN;
        self.step = 0;
        self.mouse = true;
        self.mouse_tail = Some(0);
        self.mode = 0;
        self.discarded = 0;
        self.operations = 0;
        self.drained = 0;
        self.resends = 0;
        self.last_device = None;
        self.started = at;
        self.advanced = at;
        self.waited = None;
    }
    fn op(&mut self) -> Result<(), Fault> {
        self.operations = self.operations.checked_add(1).ok_or(Fault::Budget)?;
        if self.operations > MAX_OPERATIONS {
            Err(Fault::Budget)
        } else {
            Ok(())
        }
    }
    fn status(&mut self, io: &mut impl Ports) -> Result<u8, Fault> {
        self.op()?;
        let status = io.status();
        self.answered |= !matches!(status, 0 | 0xff);
        Ok(status)
    }
    fn read(&mut self, io: &mut impl Ports) -> Result<u8, Fault> {
        self.op()?;
        Ok(io.read_data())
    }
    fn send(&mut self, io: &mut impl Ports, value: u8, command: bool) -> Result<bool, Fault> {
        if self.status(io)? & 2 != 0 {
            return Ok(false);
        }
        self.op()?;
        if command {
            io.command(value);
        } else {
            io.data(value);
        }
        Ok(true)
    }
    fn incoming_raw(&mut self, io: &mut impl Ports) -> Result<Option<(u8, u8)>, Fault> {
        let status = self.status(io)?;
        if status & 1 == 0 {
            return Ok(None);
        }
        Ok(Some((status, self.read(io)?)))
    }
    fn incoming(&mut self, io: &mut impl Ports) -> Result<Option<(bool, u8)>, Fault> {
        let Some((status, byte)) = self.incoming_raw(io)? else {
            return Ok(None);
        };
        if status & 0xc0 != 0 {
            return Err(Fault::Controller);
        }
        Ok(Some((status & 0x20 != 0, byte)))
    }
    fn advance(&mut self, now: u64) {
        self.step += 1;
        self.advanced = now;
    }
    fn wait(&mut self, now: u64) -> Result<Progress, Fault> {
        self.waited = Some(now);
        Ok(Progress::Pending)
    }
    fn wanted_mode(&self, translation: bool) -> u8 {
        (self.mode & 0x0c) | if translation { 0x40 } else { 0 } | if self.mouse { 0 } else { 0x20 }
    }
    /// After a step of the mouse failed, the reset goes on with the keyboard alone. The
    /// limits of the whole reset stay, and a keyboard that fails afterwards ends it.
    fn leave_mouse(&mut self, now: u64, fault: Fault) -> bool {
        let first = match self.plan[self.step] {
            MousePortReply => 0,
            Command(0xd4) | Device(_, true) | Expect(_, true) => MOUSE_OFF,
            FinishMousePacket if fault == Fault::Timeout => MOUSE_OFF,
            _ => return false,
        };
        if !matches!(
            fault,
            Fault::Timeout | Fault::Controller | Fault::Response | Fault::UnsupportedDevice
        ) {
            return false;
        }
        self.keyboard_only(now, first);
        true
    }
    fn keyboard_only(&mut self, now: u64, first: usize) {
        self.plan = KEYBOARD_ONLY;
        self.step = first;
        self.mouse = false;
        self.last_device = None;
        self.advanced = now;
        self.waited = None;
    }
    fn run(&mut self, now: u64, io: &mut impl Ports) -> Result<Progress, Fault> {
        if now < self.last_now {
            return Err(Fault::ClockRollback);
        }
        self.last_now = now;
        if now < self.started {
            return Ok(Progress::Pending);
        }
        let step = match self.plan[self.step] {
            Expect(0xaa, _) => SELF_TEST_TICKS,
            _ => STEP_TICKS,
        };
        if now - self.started >= RESET_TICKS || now - self.advanced >= step {
            return Err(Fault::Timeout);
        }
        if self.waited == Some(now) {
            return Ok(Progress::Pending);
        }
        for _ in 0..PER_CALL_ACTIONS {
            match self.plan[self.step] {
                Command(value) => {
                    if !self.send(io, value, true)? {
                        return self.wait(now);
                    }
                    self.advance(now);
                }
                Mode(translation) => {
                    let value = self.wanted_mode(translation);
                    if !self.send(io, value, false)? {
                        return self.wait(now);
                    }
                    self.advance(now);
                }
                Device(value, mouse) => {
                    if !self.send(io, value, false)? {
                        return self.wait(now);
                    }
                    if self.last_device.is_none() {
                        self.resends = 0;
                    }
                    self.last_device = Some((self.step, mouse));
                    self.advance(now);
                }
                ReadMode | VerifyMode => {
                    let Some((mouse, byte)) = self.incoming(io)? else {
                        return self.wait(now);
                    };
                    if mouse {
                        self.discarded += 1;
                        continue;
                    }
                    if matches!(self.plan[self.step], ReadMode) {
                        if byte & 0x80 != 0 {
                            return Err(Fault::Controller);
                        }
                        self.mode = byte;
                    // A controller without a second port may not keep the bit that turns it off.
                    } else if (byte ^ self.wanted_mode(true)) & if self.mouse { 0xff } else { 0xdf }
                        != 0
                    {
                        return Err(Fault::Controller);
                    }
                    self.advance(now);
                }
                reply @ (ControllerReply(_) | MousePortReply) => {
                    let expected = match reply {
                        ControllerReply(expected) => expected,
                        _ => 0,
                    };
                    let Some((mouse, byte)) = self.incoming(io)? else {
                        return self.wait(now);
                    };
                    if mouse {
                        self.discarded += 1;
                        continue;
                    }
                    if byte != expected {
                        return Err(Fault::Controller);
                    }
                    self.advance(now);
                }
                Expect(expected, mouse) => {
                    let Some((status, byte)) = self.incoming_raw(io)? else {
                        return self.wait(now);
                    };
                    let actual_mouse = status & 0x20 != 0;
                    let damaged = status & 0xc0 != 0;
                    // Live AUX packets can straddle the final keyboard ACK.
                    // Defer mouse fallback until that ACK has been validated.
                    if actual_mouse
                        && !mouse
                        && self.mouse
                        && self
                            .last_device
                            .is_some_and(|(i, _)| matches!(self.plan[i], Device(0xf4, false)))
                    {
                        // Only the first byte of a standard packet requires the sync bit.
                        let missing_sync = self.mouse_tail == Some(0) && byte & 0x08 == 0;
                        self.mouse_tail = if damaged || missing_sync {
                            None
                        } else {
                            self.mouse_tail.map(|tail| (tail + 2) % 3)
                        };
                        self.discarded += 1;
                        continue;
                    }
                    if damaged {
                        return Err(Fault::Controller);
                    }
                    if actual_mouse != mouse {
                        self.discarded += 1;
                        continue;
                    }
                    if byte == 0xfe && expected == 0xfa {
                        let Some((index, aux)) = self.last_device else {
                            return Err(Fault::Response);
                        };
                        if self.resends >= 2 {
                            return Err(Fault::Response);
                        }
                        self.resends += 1;
                        self.step = index - usize::from(aux);
                        continue;
                    }
                    if byte != expected {
                        return Err(if expected == 0 {
                            Fault::UnsupportedDevice
                        } else {
                            Fault::Response
                        });
                    }
                    if expected == 0xfa {
                        self.last_device = None;
                        self.resends = 0;
                    }
                    self.advance(now);
                }
                Drain => {
                    let status = self.status(io)?;
                    if status & 1 == 0 {
                        self.advance(now);
                        continue;
                    }
                    // At the packet deadline the keyboard is already scanning.
                    // A queued prefix must survive until the full reset retry.
                    if self.mouse_tail != Some(0) && status & 0x20 == 0 {
                        return Err(Fault::Response);
                    }
                    if self.drained == MAX_DRAIN {
                        return Err(Fault::DrainOverflow);
                    }
                    let _ = self.read(io)?;
                    self.drained += 1;
                    self.discarded += 1;
                }
                FinishMousePacket => {
                    // A fresh epoch cannot turn an X or Y byte into a packet header.
                    let Some(tail) = self.mouse_tail else {
                        self.keyboard_only(now, MOUSE_OFF);
                        return Ok(Progress::Pending);
                    };
                    if tail == 0 {
                        self.advance(now);
                        continue;
                    }
                    let Some((status, _)) = self.incoming_raw(io)? else {
                        return self.wait(now);
                    };
                    self.discarded += 1;
                    if status & 0xc0 != 0 {
                        // Only an AUX fault can safely leave the keyboard running.
                        if status & 0x20 == 0 {
                            return Err(Fault::Controller);
                        }
                        self.keyboard_only(now, MOUSE_OFF);
                        return Ok(Progress::Pending);
                    }
                    if status & 0x20 == 0 {
                        // It could be a keyboard prefix. Retry both devices instead of
                        // starting the keyboard stream in the middle of a scan code.
                        return Err(Fault::Response);
                    }
                    self.mouse_tail = Some(tail - 1);
                }
                Done => {
                    self.epoch = self.epoch.checked_add(1).ok_or(Fault::CounterExhausted)?;
                    self.sequence = 1;
                    let report = ResetReport {
                        ticket: self.ticket,
                        epoch: self.epoch,
                        discarded: self.discarded,
                        operations: self.operations,
                        mouse: self.mouse,
                    };
                    self.state = State::Ready(report);
                    return Ok(Progress::Ready(report));
                }
            }
        }
        Ok(Progress::Pending)
    }
    /// At most 16 port operations. The kernel must validate output before this
    /// call. Pending can advance/drain the authorized reset, but is never Ready.
    pub fn poll_reset(
        &mut self,
        ticket: u64,
        now: u64,
        io: &mut impl Ports,
    ) -> Result<Progress, Fault> {
        match self.state {
            State::Closed => return Err(Fault::CounterExhausted),
            State::Ready(report) if report.ticket == ticket => return Ok(Progress::Ready(report)),
            State::Absent(report) if report.ticket == ticket => {
                return Ok(Progress::Absent(report))
            }
            State::Failed(id, fault) if id == ticket => return Err(fault),
            State::Running if ticket == self.ticket => {}
            _ => return Err(Fault::WrongTicket),
        }
        let mut result = self.run(now, io);
        if let Err(fault) = result {
            if self.leave_mouse(now, fault) {
                result = Ok(Progress::Pending);
            }
        }
        if let Err(fault) = result {
            self.state = if fault == Fault::CounterExhausted {
                State::Closed
            } else {
                State::Failed(ticket, fault)
            };
        }
        result
    }
    /// A second attempt for the same ticket after the first reset failed, if the controller
    /// answered at all: without it one disturbance would switch off the keyboard of a laptop
    /// that also has USB. It starts after a pause, because a keyboard that still tests itself
    /// does not take a command. True when the reset runs again.
    pub fn try_again(&mut self, ticket: u64, now: u64) -> bool {
        let due = matches!(self.state, State::Failed(id, fault)
            if id == ticket && fault != Fault::ClockRollback)
            && self.answered
            && !self.again
            && now >= self.last_now
            && now.checked_add(SELF_TEST_TICKS + RESET_TICKS).is_some();
        if due {
            self.again = true;
            self.last_now = now;
            self.start(now + SELF_TEST_TICKS);
        }
        due
    }
    /// For a computer where the reset failed and other input works: the controller, or the
    /// keyboard on it, is missing or broken. Only a clock that ran back stays a failure.
    pub fn go_without(&mut self, ticket: u64) -> Result<ResetReport, Fault> {
        match self.state {
            State::Failed(id, Fault::ClockRollback) if id == ticket => {
                return Err(Fault::ClockRollback)
            }
            State::Failed(id, _) if id == ticket => {}
            _ => return Err(Fault::WrongTicket),
        }
        self.epoch = self.epoch.checked_add(1).ok_or(Fault::CounterExhausted)?;
        let report = ResetReport {
            ticket,
            epoch: self.epoch,
            discarded: self.discarded,
            // A reset that ran out of time before its first look has none, and one that ran out
            // of operations has one too many. The report allows neither.
            operations: self.operations.clamp(1, MAX_OPERATIONS),
            mouse: false,
        };
        self.state = State::Absent(report);
        Ok(report)
    }
    /// Exactly one status and at most one FIFO read. No keyboard/mouse byte
    /// rewriting. Error status is delivered once, then a reset is mandatory.
    pub fn read_sample(&mut self, io: &mut impl Ports) -> Result<Option<Sample>, Fault> {
        match self.state {
            State::Ready(_) => {}
            State::Absent(_) => return Ok(None),
            _ => return Err(Fault::NeedsReset),
        }
        let Some(next) = self.sequence.checked_add(1) else {
            self.state = State::Closed;
            return Err(Fault::CounterExhausted);
        };
        let status = io.status();
        if status & 1 == 0 {
            return Ok(None);
        }
        let sample = Sample {
            epoch: self.epoch,
            sequence: self.sequence,
            status,
            byte: io.read_data(),
        };
        // A late byte of a mouse that is switched off belongs to nobody.
        if !self.mouse && status & 0xe0 == 0x20 {
            return Ok(None);
        }
        self.sequence = next;
        if status & 0xc0 != 0 {
            self.state = State::Offline;
        }
        Ok(Some(sample))
    }
}

#[cfg(test)]
mod counter_tests {
    use super::*;
    struct NoIo;
    impl Ports for NoIo {
        fn status(&mut self) -> u8 {
            panic!("unexpected I/O")
        }
        fn read_data(&mut self) -> u8 {
            panic!("unexpected I/O")
        }
        fn command(&mut self, _: u8) {
            panic!("unexpected I/O")
        }
        fn data(&mut self, _: u8) {
            panic!("unexpected I/O")
        }
    }
    #[test]
    fn ticket_epoch_sequence_and_tick_exhaustion_fail_before_io() {
        for kind in 0..3 {
            let mut c = Controller::new();
            if kind == 0 {
                c.next_ticket = u64::MAX;
            } else if kind == 1 {
                c.epoch = u64::MAX;
            }
            assert_eq!(
                c.begin_reset(if kind == 2 { u64::MAX } else { 0 }),
                Err(Fault::CounterExhausted)
            );
            c.detach();
            assert_eq!(c.begin_reset(0), Err(Fault::CounterExhausted));
        }
        let mut c = Controller::new();
        c.state = State::Ready(ResetReport {
            ticket: 1,
            epoch: 1,
            discarded: 0,
            operations: 1,
            mouse: true,
        });
        c.sequence = u64::MAX;
        assert_eq!(c.read_sample(&mut NoIo), Err(Fault::CounterExhausted));
        assert_eq!(c.begin_reset(0), Err(Fault::CounterExhausted));
        let mut c = Controller::new();
        c.last_now = 10;
        assert_eq!(c.begin_reset(9), Err(Fault::ClockRollback));
        assert_eq!(c.next_ticket, 1);
    }
}
