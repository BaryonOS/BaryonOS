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
    /// USB input goes through from here on; the PS/2 controller is still being reset.
    Open {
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
    /// The PS/2 reset that runs: its ticket and its start.
    resetting: Option<(u64, u64)>,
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
    /// created local work, reset polling and completed replies never do.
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
    /// Send the next change of a USB device on. False when there is none.
    fn forward_change(&mut self, now: u64, raw: &mut impl RawInput) -> Result<bool, Fatal> {
        let Some(change) = raw.read_change().map_err(Fatal::Raw)? else {
            return Ok(false);
        };
        let change = u64::from(u32::from_le_bytes(change));
        self.state = self.exchange(now, Operation::Change, change, 0, false)?;
        Ok(true)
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
        match &mut self.state {
            State::Begin => {
                // A refused USB change does not start the reset again.
                if self.resetting.is_none() {
                    let ticket = raw.begin_reset().map_err(Fatal::Raw)?;
                    self.resetting = Some((ticket, now));
                    self.counts.reset_started = self.counts.reset_started.saturating_add(1);
                }
                self.state = self.exchange(now, Operation::Sync, wire::USB_PROFILE, 0, false)?;
                Ok(Progress::Pending)
            }
            State::Reading if self.resetting.is_some() => {
                let (_, started) = self.resetting.ok_or(Fatal::Protocol)?;
                if now.saturating_sub(started) > RESET_TICKS {
                    return Err(Fatal::Deadline);
                }
                match raw.poll_reset().map_err(Fatal::Raw)? {
                    ResetProgress::Pending => {
                        self.forward_change(now, raw)?;
                        Ok(Progress::Pending)
                    }
                    ResetProgress::Ready(Reset { epoch, absent, .. }) => {
                        if epoch == 0 || epoch <= self.raw_epoch {
                            return Err(Fatal::Protocol);
                        }
                        self.raw_epoch = epoch;
                        self.resetting = None;
                        // Without PS/2 the kernel gives only USB changes and says when they end.
                        self.counts.reset_ready += u64::from(!absent);
                        self.state =
                            self.exchange(now, Operation::Sync, wire::PS2_PROFILE, 0, false)?;
                        Ok(Progress::Pending)
                    }
                }
            }
            State::Reading => match raw.read().map_err(Fatal::Raw)? {
                None => {
                    if self.forward_change(now, raw)? {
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
                    if let (true, Some((ticket, _))) = (sync, self.resetting) {
                        Ok(Progress::Open { ticket })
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
