use crate::{discard_caps, protocol, Ipc};
use nieuw_os_display_client::{
    wire::{Reset, Sample},
    Error as RawError, InputClient, ResetProgress, Transport,
};
use nieuw_os_input_core::wire::{self, Operation, Request};
use nieuw_os_sdk_runtime::{Error, Outgoing, ReceiveEndpoint, SendEndpoint};

#[path = "wait.rs"]
pub mod wait;
use wait::{Action, Interest, Plan};

pub const EXCHANGE_TICKS: u64 = 200;
/// Longer than the kernel can need: a computer without PS/2 waits here for its USB controller,
/// whose steps may take 22 seconds together. A known failure ends the wait at once.
pub const RESET_TICKS: u64 = 2_500;
pub trait RawInput {
    fn begin_reset(&mut self) -> Result<u64, RawError>;
    fn poll_reset(&mut self) -> Result<ResetProgress, RawError>;
    fn read(&mut self) -> Result<Option<Sample>, RawError>;
    fn read_change(&mut self) -> Result<Option<[u8; 4]>, RawError>;
}
impl<T: Transport> RawInput for InputClient<T> {
    fn begin_reset(&mut self) -> Result<u64, RawError> {
        InputClient::begin_reset(self)
    }
    fn poll_reset(&mut self) -> Result<ResetProgress, RawError> {
        InputClient::poll_reset(self)
    }
    fn read_change(&mut self) -> Result<Option<[u8; 4]>, RawError> {
        InputClient::read_change(self)
    }
    fn read(&mut self) -> Result<Option<Sample>, RawError> {
        InputClient::read(self)
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Configuration {
    pub epoch: u64,
    pub policy_pid: u64,
    pub request: SendEndpoint,
    pub response: ReceiveEndpoint,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fatal {
    Configuration,
    Counter,
    Clock,
    Deadline,
    Raw(RawError),
    Transport(Error),
    Cleanup(Error),
    Protocol,
    Remote(u16),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    Pending,
    Idle,
    /// USB gives input; the PS/2 controller is still being reset.
    Open {
        ticket: u64,
    },
    /// The broker works, but the first completed reset found no PS/2 keyboard.
    Degraded {
        ticket: u64,
    },
    Ready {
        raw_epoch: u64,
    },
    SampleAccepted,
    Recovering {
        reason: u16,
    },
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub reset_started: u64,
    pub reset_ready: u64,
    pub sync_acked: u64,
    pub samples_read: u64,
    pub samples_acked: u64,
    pub send_again: u64,
    pub recoveries: u64,
}
struct Exchange {
    request: Request,
    outgoing: Outgoing,
    sent: bool,
    started: u64,
    sample_needs_reset: bool,
}
/// A PS/2 reset, until its SYNC is sent.
struct Resetting {
    ticket: u64,
    started: u64,
    done: Option<Reset>,
    retry_at: Option<u64>,
    /// The kernel said that USB works.
    usb: bool,
}
enum State {
    Begin,
    Exchange,
    Reading,
    Failed,
}
#[derive(Clone, Copy)]
enum Blocked {
    Local,
    Send,
    Receive,
    RawIdle,
}
pub struct Source {
    config: Configuration,
    next_request: u64,
    raw_epoch: u64,
    degraded_announced: bool,
    resetting: Option<Resetting>,
    last_tick: u64,
    state: State,
    pending: Option<Exchange>,
    counts: Counts,
    blocked: Blocked,
}
impl Source {
    pub fn new(config: Configuration) -> Result<Self, Fatal> {
        if config.epoch == 0
            || config.policy_pid == 0
            || config.request.handle() == config.response.handle()
        {
            return Err(Fatal::Configuration);
        }
        Ok(Self {
            config,
            next_request: 1,
            raw_epoch: 0,
            degraded_announced: false,
            resetting: None,
            last_tick: 0,
            state: State::Begin,
            pending: None,
            counts: Counts::default(),
            blocked: Blocked::Local,
        })
    }
    pub const fn counts(&self) -> Counts {
        self.counts
    }
    /// Call after step. An EAGAIN/Idle observation permits a wait; newly
    /// created local work and completed replies never do. Poll resets each tick.
    pub fn wait_plan(&self, now: u64) -> Result<Action, Fatal> {
        if now < self.last_tick {
            return Err(Fatal::Clock);
        }
        let mut plan = match self.blocked {
            Blocked::Local => return Ok(Action::Run),
            Blocked::RawIdle => Plan::until(self.last_tick.checked_add(1).ok_or(Fatal::Clock)?),
            Blocked::Send | Blocked::Receive => {
                let exchange = self.pending.as_ref().ok_or(Fatal::Protocol)?;
                Plan::until(
                    wait::expires_after(exchange.started, EXCHANGE_TICKS)
                        .map_err(|_| Fatal::Clock)?,
                )
            }
        }
        .map_err(|_| Fatal::Clock)?;
        // A PS/2 reset has to be asked for all the time, also during an exchange.
        if let Some(reset) = &self.resetting {
            let next = if reset.done.is_none() {
                Some(self.last_tick.checked_add(1).ok_or(Fatal::Clock)?)
            } else {
                reset.retry_at
            };
            if let Some(next) = next {
                plan = Plan::until(next.min(plan.deadline())).map_err(|_| Fatal::Clock)?;
            }
        }
        if now >= plan.deadline() {
            return Ok(Action::Run);
        }
        match self.blocked {
            Blocked::Send => plan.add(Interest::Send(self.config.request)),
            Blocked::Receive => plan.add(Interest::Receive(self.config.response)),
            _ => Ok(()),
        }
        .map_err(|_| Fatal::Configuration)?;
        Ok(Action::Park(plan))
    }
    fn exchange(
        &mut self,
        now: u64,
        operation: Operation,
        arg0: u64,
        arg1: u64,
        needs_reset: bool,
    ) -> Result<State, Fatal> {
        let id = self.next_request;
        self.next_request = id.checked_add(1).ok_or(Fatal::Counter)?;
        let request = Request {
            operation,
            id,
            epoch: self.config.epoch,
            arg0,
            arg1,
        };
        let outgoing = Outgoing::new(wire::TAG, &request.encode()).map_err(|_| Fatal::Protocol)?;
        self.pending = Some(Exchange {
            request,
            outgoing,
            sent: false,
            started: now,
            sample_needs_reset: needs_reset,
        });
        Ok(State::Exchange)
    }
    /// Return the USB change sent, if any.
    fn forward_change(&mut self, now: u64, raw: &mut impl RawInput) -> Result<Option<u64>, Fatal> {
        let Some(change) = raw.read_change().map_err(Fatal::Raw)? else {
            return Ok(None);
        };
        let change = u64::from(u32::from_le_bytes(change));
        self.state = self.exchange(now, Operation::Change, change, 0, false)?;
        Ok(Some(change))
    }
    /// The driver gives a device 0.64 seconds for a step, so no exchange may hold this up.
    fn follow_reset(&mut self, now: u64, raw: &mut impl RawInput) -> Result<(), Fatal> {
        let Some(reset) = self.resetting.as_mut() else {
            return Ok(());
        };
        if let Some(due) = reset.retry_at {
            if now < due {
                return Ok(());
            }
            // A quiet interval of one full reset budget keeps absent hardware bounded.
            reset.ticket = raw.begin_reset().map_err(Fatal::Raw)?;
            reset.started = now;
            reset.done = None;
            reset.retry_at = None;
            self.counts.reset_started = self.counts.reset_started.saturating_add(1);
        }
        if reset.done.is_some() {
            return Ok(());
        }
        if now.saturating_sub(reset.started) > RESET_TICKS {
            return Err(Fatal::Deadline);
        }
        if let ResetProgress::Ready(report) = raw.poll_reset().map_err(Fatal::Raw)? {
            if report.ticket != reset.ticket || report.epoch == 0 || report.epoch <= self.raw_epoch
            {
                return Err(Fatal::Protocol);
            }
            self.raw_epoch = report.epoch;
            if report.absent {
                reset.retry_at = Some(now.checked_add(RESET_TICKS).ok_or(Fatal::Clock)?);
            }
            reset.done = Some(report);
        }
        Ok(())
    }
    fn advance(
        &mut self,
        now: u64,
        raw: &mut impl RawInput,
        io: &mut impl Ipc,
    ) -> Result<Progress, Fatal> {
        if now < self.last_tick {
            return Err(Fatal::Clock);
        }
        self.last_tick = now;
        self.follow_reset(now, raw)?;
        match &mut self.state {
            State::Begin => {
                // A refused USB change does not start the reset again.
                if self.resetting.is_none() {
                    let ticket = raw.begin_reset().map_err(Fatal::Raw)?;
                    self.resetting = Some(Resetting {
                        ticket,
                        started: now,
                        done: None,
                        retry_at: None,
                        usb: false,
                    });
                    self.counts.reset_started = self.counts.reset_started.saturating_add(1);
                }
                self.state = self.exchange(now, Operation::Sync, wire::USB_PROFILE, 0, false)?;
                Ok(Progress::Pending)
            }
            State::Reading if self.resetting.is_some() => {
                let reset = self.resetting.as_mut().ok_or(Fatal::Protocol)?;
                if reset.done.is_some_and(|report| !report.absent) {
                    self.resetting = None;
                    // Only a real PS/2 stream may be synchronized; keep held USB keys meanwhile.
                    self.counts.reset_ready = self.counts.reset_ready.saturating_add(1);
                    self.state =
                        self.exchange(now, Operation::Sync, wire::PS2_PROFILE, 0, false)?;
                    return Ok(Progress::Pending);
                }
                if reset.done.is_some_and(|report| report.absent) && !self.degraded_announced {
                    self.degraded_announced = true;
                    return Ok(Progress::Degraded {
                        ticket: reset.ticket,
                    });
                }
                let (ticket, known) = (reset.ticket, reset.usb);
                match self.forward_change(now, raw) {
                    // USB does not work, or not yet. The reset decides what follows.
                    Err(Fatal::Raw(RawError::Runtime(Error::Kernel(-14)))) => {
                        self.blocked = Blocked::RawIdle;
                        Ok(Progress::Pending)
                    }
                    Err(error) => Err(error),
                    Ok(Some(value))
                        if matches!(
                            wire::Change::decode(value),
                            None | Some(
                                wire::Change::ReleaseAll
                                    | wire::Change::Key(_, false)
                                    | wire::Change::Button(_, false)
                            )
                        ) =>
                    {
                        Ok(Progress::Pending)
                    }
                    Ok(change) => {
                        if change.is_none() {
                            self.blocked = Blocked::RawIdle;
                        }
                        if known {
                            return Ok(Progress::Pending);
                        }
                        if let Some(reset) = self.resetting.as_mut() {
                            reset.usb = true;
                        }
                        Ok(Progress::Open { ticket })
                    }
                }
            }
            State::Reading => match raw.read().map_err(Fatal::Raw)? {
                None => {
                    if self.forward_change(now, raw)?.is_some() {
                        return Ok(Progress::Pending);
                    }
                    self.blocked = Blocked::RawIdle;
                    Ok(Progress::Idle)
                }
                Some(sample) => {
                    if sample.epoch != self.raw_epoch {
                        return Err(Fatal::Protocol);
                    }
                    self.counts.samples_read = self.counts.samples_read.saturating_add(1);
                    self.state = self.exchange(
                        now,
                        Operation::Sample,
                        u64::from(sample.status),
                        u64::from(sample.byte),
                        sample.needs_reset(),
                    )?;
                    Ok(Progress::Pending)
                }
            },
            State::Exchange => {
                let exchange = self.pending.as_mut().ok_or(Fatal::Protocol)?;
                if now.saturating_sub(exchange.started) > EXCHANGE_TICKS {
                    return Err(Fatal::Deadline);
                }
                if !exchange.sent {
                    match io.send(self.config.request, &exchange.outgoing) {
                        Ok(()) => exchange.sent = true,
                        Err(error) if error.is_again() => {
                            self.counts.send_again = self.counts.send_again.saturating_add(1);
                            self.blocked = Blocked::Send;
                            return Ok(Progress::Pending);
                        }
                        Err(error) => return Err(Fatal::Transport(error)),
                    }
                }
                let message = match io.receive(self.config.response) {
                    Ok(message) => message,
                    Err(error) if error.is_again() => {
                        self.blocked = Blocked::Receive;
                        return Ok(Progress::Pending);
                    }
                    Err(error) => return Err(Fatal::Transport(error)),
                };
                if message.cap_count() != 0 {
                    discard_caps(io, &message).map_err(Fatal::Cleanup)?;
                    return Err(Fatal::Protocol);
                }
                let status =
                    protocol::command_reply(&message, self.config.policy_pid, exchange.request)
                        .map_err(|_| Fatal::Protocol)?;
                if status == 0 {
                    if exchange.sample_needs_reset {
                        return Err(Fatal::Protocol);
                    }
                    let sync = exchange.request.operation == Operation::Sync;
                    self.pending = None;
                    self.state = State::Reading;
                    if sync && self.resetting.is_some() {
                        Ok(Progress::Pending)
                    } else if sync {
                        self.counts.sync_acked = self.counts.sync_acked.saturating_add(1);
                        Ok(Progress::Ready {
                            raw_epoch: self.raw_epoch,
                        })
                    } else {
                        self.counts.samples_acked = self.counts.samples_acked.saturating_add(1);
                        Ok(Progress::SampleAccepted)
                    }
                } else if matches!(
                    exchange.request.operation,
                    Operation::Sample | Operation::Change
                ) && (11..=15).contains(&status)
                {
                    // Core has explicitly invalidated the stream/generation.
                    // Never replay this already processed sample or invent one.
                    self.pending = None;
                    self.state = State::Begin;
                    self.counts.recoveries = self.counts.recoveries.saturating_add(1);
                    Ok(Progress::Recovering { reason: status })
                } else {
                    Err(Fatal::Remote(status))
                }
            }
            State::Failed => Err(Fatal::Protocol),
        }
    }
    /// One bounded native step; any fatal result permanently stops this source
    /// instance. Epoch recovery requires the real supervisor and fresh grants.
    pub fn step(
        &mut self,
        now: u64,
        raw: &mut impl RawInput,
        io: &mut impl Ipc,
    ) -> Result<Progress, Fatal> {
        self.blocked = Blocked::Local;
        let result = self.advance(now, raw, io);
        if result.is_err() {
            self.pending = None;
            self.state = State::Failed;
        }
        result
    }
}
