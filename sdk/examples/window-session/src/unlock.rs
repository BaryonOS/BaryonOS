//! The steps of init between sign-in and the open session: start the Key Service,
//! pass the sealed key state on, connect the users of keys, open the session.
//! Pure decisions; the init loop carries out each [`Step`] and reports back.
//!
//! One rule keeps the session closed: whatever does not fit the attempt that runs
//! ends in [`Step::Lock`], and nothing starts again until that LOCK succeeded.
//! The kernel checks on its own that the sign-in service (AUTH) accepted the
//! account in the epoch; this machine never replaces those gates.

/// What AUTH asks. `epoch` is the kernel's lock epoch in which AUTH read the
/// records: every LOCK ends it, so it also names the attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Start {
        account: u64,
        epoch: u64,
    },
    /// The Key Service opened the state and told the kernel so.
    Open {
        account: u64,
        epoch: u64,
    },
    Lock,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// A message with the sender that the kernel stamped on it.
    Message { sender: u64, request: Request },
    /// The person or the idle time asks init itself, without AUTH. The idle time does
    /// not run while the session is locked.
    Lock,
    /// Result of [`Step::Start`]: the PID of the new Key Service.
    Started(Option<u64>),
    /// Result of [`Step::Read`], with the epoch of that step.
    State { epoch: u64, read: bool },
    /// Result of [`Step::Connect`].
    Connected(bool),
    /// LOCK succeeded. Report it in the same turn, before the next message: a `Start`
    /// that is read in between gets no answer.
    Locked,
    /// A process ended on its own.
    Ended(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Wait,
    /// Stop application input, call LOCK, on -8 again on a later turn, and report
    /// [`Event::Locked`] in the turn in which it succeeds.
    Lock,
    /// Tell AUTH and the screen that the session is locked. It answers whatever
    /// AUTH still waits for. AUTH reads the lock epoch from the kernel then, and
    /// ignores the notice when its sign-in began in that epoch, so after this LOCK.
    /// This, [`Step::Send`] and the notice of [`Step::Open`] go to AUTH in order: when
    /// its queue is full, they wait and none overtakes another.
    Tell,
    /// Ask the kernel for a Key Service in this epoch.
    Start {
        epoch: u64,
    },
    /// Read the sealed key state of the account from the volume.
    Read {
        account: u64,
        epoch: u64,
    },
    /// Send that state to AUTH, with the epoch of its attempt: AUTH drops the state of
    /// an attempt that a LOCK ended.
    Send {
        epoch: u64,
    },
    /// Ask the kernel to connect the users of keys.
    Connect {
        epoch: u64,
    },
    /// Open the session of the account and tell AUTH.
    Open {
        account: u64,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Locking,
    Locked,
    Starting,
    Reading,
    /// AUTH has the state and opens the Key Service with it.
    Opening,
    Connecting,
    Open,
}

pub struct Unlock {
    /// `None` after its end: what it still had in the queue counts no more.
    auth: Option<u64>,
    key: Option<u64>,
    attempt: (u64, u64),
    phase: Phase,
}

impl Unlock {
    /// For every instance of AUTH, the first one too: carry out [`Step::Lock`].
    pub fn new(auth: u64) -> (Self, Step) {
        let machine = Self {
            auth: Some(auth),
            key: None,
            attempt: (0, 0),
            phase: Phase::Locking,
        };
        (machine, Step::Lock)
    }

    pub fn on(&mut self, event: Event) -> Step {
        let (account, epoch) = self.attempt;
        match event {
            Event::Message { sender, .. } if Some(sender) != self.auth => return Step::Wait,
            Event::Ended(pid) if Some(pid) == self.auth => self.auth = None,
            Event::Ended(pid) if Some(pid) != self.key => return Step::Wait,
            // The late answer to a read of an attempt that a LOCK ended.
            Event::State { epoch: of, .. } if of != epoch => return Step::Wait,
            _ => {}
        }
        let (phase, step) = match (self.phase, event) {
            (Phase::Locking, Event::Locked) => (Phase::Locked, Step::Tell),
            // The LOCK that runs ends everything, and `Tell` answers AUTH.
            (Phase::Locking, _) => return Step::Wait,
            (
                Phase::Locked,
                Event::Message {
                    request: Request::Start { account, epoch },
                    ..
                },
            ) => {
                self.attempt = (account, epoch);
                (Phase::Starting, Step::Start { epoch })
            }
            // AUTH withdraws before its request to start: it needs an answer. A lock
            // of the person ends the epoch, so that a request to start that is
            // already in the queue opens nothing.
            (
                Phase::Locked,
                Event::Lock
                | Event::Message {
                    request: Request::Lock,
                    ..
                },
            ) => (Phase::Locking, Step::Lock),
            // Nothing is open: the rest belongs to an attempt that a LOCK ended,
            // and `Tell` answered that one.
            (Phase::Locked, _) => return Step::Wait,
            (Phase::Starting, Event::Started(Some(key))) => {
                self.key = Some(key);
                (Phase::Reading, Step::Read { account, epoch })
            }
            (Phase::Reading, Event::State { read: true, .. }) => {
                (Phase::Opening, Step::Send { epoch })
            }
            (
                Phase::Opening,
                Event::Message {
                    request:
                        Request::Open {
                            account: opened,
                            epoch: of,
                        },
                    ..
                },
            ) if (opened, of) == self.attempt => (Phase::Connecting, Step::Connect { epoch }),
            (Phase::Connecting, Event::Connected(true)) => (Phase::Open, Step::Open { account }),
            // A lock, a withdrawal, a refusal, a request out of turn, or the end of
            // AUTH or the Key Service.
            _ => {
                self.key = None;
                (Phase::Locking, Step::Lock)
            }
        };
        self.phase = phase;
        step
    }
}
