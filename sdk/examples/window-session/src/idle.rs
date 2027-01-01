//! Conservative userspace idle policy. A wake is only a hint to retry real IPC.
use nieuw_os_sdk_runtime::{supports_ipc_wait, validate_abi, Error, ReceiveEndpoint};

pub trait IdleIo {
    fn ticks(&mut self) -> Result<u64, Error>;
    fn wait(&mut self, endpoints: &[ReceiveEndpoint], deadline: u64) -> Result<u16, Error>;
    fn yield_now(&mut self) -> Result<(), Error>;
}

pub struct Idle {
    supported: bool,
    last_tick: Option<u64>,
}

impl Idle {
    pub fn new(abi: u64) -> Result<Self, Error> {
        validate_abi(abi)?;
        Ok(Self {
            supported: supports_ipc_wait(abi),
            last_tick: None,
        })
    }

    /// One existing receive grant and at most the next PIT tick. This does not
    /// replace, renew or retry any transaction's separate absolute deadline.
    pub fn pause(
        &mut self,
        quiescent: bool,
        endpoint: ReceiveEndpoint,
        io: &mut impl IdleIo,
    ) -> Result<(), Error> {
        self.rest(quiescent, &[endpoint], 1, io).map(|_| ())
    }

    /// The same for more endpoints and more ticks. Returns which of the endpoints have a
    /// message, as bits in the same order.
    pub fn rest(
        &mut self,
        quiescent: bool,
        endpoints: &[ReceiveEndpoint],
        ticks: u64,
        io: &mut impl IdleIo,
    ) -> Result<u16, Error> {
        if !self.supported || !quiescent {
            return io.yield_now().map(|()| 0);
        }
        let now = io.ticks()?;
        if self.last_tick.is_some_and(|previous| now < previous) {
            return Err(Error::InvalidReturn);
        }
        let deadline = now.checked_add(ticks).ok_or(Error::InvalidReturn)?;
        self.last_tick = Some(now);
        // A zero deadline wake or bit zero changes no model/ACK/transaction.
        // The SDK checks the mask too; retain the bound for injected host I/O.
        let mask = io.wait(endpoints, deadline)?;
        if u32::from(mask) >> endpoints.len() != 0 {
            return Err(Error::InvalidReturn);
        }
        Ok(mask)
    }
}

/// How long nothing has happened. Short timers, such as those of a key that is held, only
/// follow something that happened, so after this time a longer sleep delays none of them.
#[derive(Default)]
pub struct Quiet {
    since: Option<u64>,
}
impl Quiet {
    pub const AFTER_TICKS: u64 = 200;

    pub fn follow(&mut self, quiescent: bool, now: u64) -> bool {
        if !quiescent {
            self.since = None;
            return false;
        }
        let since = *self.since.get_or_insert(now);
        now.saturating_sub(since) >= Self::AFTER_TICKS
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CompositorState {
    pub ingress_empty: bool,
    pub received: bool,
    pub reply_pending: bool,
    pub input_pending: bool,
    pub input_backlog: bool,
    pub surface_pending: bool,
    pub damage_pending: bool,
}
impl CompositorState {
    pub fn quiescent(self) -> bool {
        self.ingress_empty
            && !self.received
            && !self.reply_pending
            && !self.input_pending
            && !self.input_backlog
            && !self.surface_pending
            && !self.damage_pending
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct InitState {
    pub registry_empty: bool,
    pub received: bool,
    pub running: bool,
    pub ready_mask: u16,
    pub recovering: bool,
    /// Any retained recovery phase must finish before the supervisor parks.
    pub recovery_pending: bool,
    pub stopping: bool,
}
impl InitState {
    pub fn quiescent(self) -> bool {
        self.quiescent_with_apps(2)
    }
    pub fn quiescent_with_apps(self, apps: usize) -> bool {
        self.registry_empty
            && !self.received
            && self.running
            && Some(self.ready_mask) == crate::recovery::ready_mask(apps)
            && !self.recovering
            && !self.recovery_pending
            && !self.stopping
    }
}

/// The most endpoints in one wait: those of the compositor.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
const MOST: usize = 4;
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub struct NativeIdle;
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
impl IdleIo for NativeIdle {
    fn ticks(&mut self) -> Result<u64, Error> {
        nieuw_os_sdk_runtime::clock::now_monotonic()
    }
    fn wait(&mut self, endpoints: &[ReceiveEndpoint], deadline: u64) -> Result<u16, Error> {
        use nieuw_os_sdk_runtime::WaitCondition;
        let Some(first) = endpoints.first().filter(|_| endpoints.len() <= MOST) else {
            return Err(Error::InvalidReturn);
        };
        let mut conditions = [WaitCondition::receive(*first); MOST];
        for (condition, endpoint) in conditions.iter_mut().zip(endpoints) {
            *condition = WaitCondition::receive(*endpoint);
        }
        let cancellation = nieuw_os_sdk_runtime::clock::TimerCancellation::new();
        let timer = nieuw_os_sdk_runtime::clock::TimerRegistration::at(deadline, &cancellation);
        match nieuw_os_sdk_runtime::clock::wait_until(&conditions[..endpoints.len()], &timer)? {
            nieuw_os_sdk_runtime::clock::WaitOutcome::Ready(mask) => Ok(mask),
            nieuw_os_sdk_runtime::clock::WaitOutcome::TimedOut => Ok(0),
            nieuw_os_sdk_runtime::clock::WaitOutcome::Cancelled => Err(Error::InvalidReturn),
        }
    }
    fn yield_now(&mut self) -> Result<(), Error> {
        nieuw_os_sdk_runtime::native::yield_now()
    }
}
