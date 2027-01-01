//! Keeps one card at work, by one short step on every tick of the kernel. Nothing here waits.
//!
//! After a lost link the card is reset, because it can still hold a frame for the old network, and
//! starts again after a pause. The pause grows while the cable keeps failing and never becomes
//! "off": a bad plug must not cost the network until the next start of the computer.
use crate::{Card, Error, Hardware, Link, Pool};
use core::ops::Range;

/// Longest and shortest pause before a start after a lost link.
const PAUSE_MS: (u64, u64) = (1_000, 30_000);
/// A link that held this long was good, so the next pause is the shortest again.
const STEADY_MS: u64 = 60_000;
/// How long a new link may take before it counts as no cable. A choice: agreeing on a speed of
/// 1,000 Mbit/s takes a few seconds.
const NEGOTIATION_MS: u64 = 5_000;

/// The way of the card to memory. Both take effect before they return.
pub trait Access {
    /// Checks that nobody changed the settings of the card, lets it reach the pool, and then turns
    /// bus mastering on.
    fn open(&mut self) -> Result<(), Error>;
    /// Turns bus mastering off, and then takes the pool away, also when the first did not succeed.
    fn close(&mut self) -> Result<(), Error>;
    /// Whether the card stayed inside the pool, as far as anyone knows.
    fn contained(&mut self) -> bool;
}

/// What became of the frame that was sent last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sent {
    /// The card has it and did not report yet.
    Waiting,
    /// The card has taken it. That says nothing about the cable or the other side.
    Taken,
    /// The link was lost first. It can have been sent or not, and is never sent again.
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    New,
    Quieting,
    Resetting,
    /// Reset, until this moment.
    Pausing(u64),
    /// Since this moment.
    Running(u64),
    /// Reset, until [`Session::start`].
    Closed,
    /// Until the computer restarts.
    Failed(Error),
}

/// One card, its way to memory, and what to do next.
pub struct Session<H, A> {
    card: Card<H>,
    access: A,
    address: [u8; 6],
    phase: Phase,
    wanted: bool,
    now: u64,
    /// None: not known yet.
    link: Option<bool>,
    up_since: Option<u64>,
    pause: u64,
    sending: bool,
}
impl<H: Hardware, A: Access> Session<H, A> {
    /// Nothing is written until [`Self::start`]. Bus mastering is off.
    pub fn new(hardware: H, access: A, pool: Pool, address: [u8; 6]) -> Result<Self, Error> {
        Ok(Self {
            card: Card::new(hardware, pool)?,
            access,
            address,
            phase: Phase::New,
            wanted: false,
            now: 0,
            link: None,
            up_since: None,
            pause: 0,
            sending: false,
        })
    }

    /// The card goes to work as soon as it can.
    pub fn start(&mut self) {
        self.wanted = true;
        match self.phase {
            Phase::New => self.reset(),
            Phase::Closed => self.phase = Phase::Pausing(self.now),
            _ => {}
        }
    }

    /// The card stops. It is done when [`Self::closed`] says so.
    pub fn close(&mut self) {
        self.wanted = false;
        self.sending = false;
        self.link = None;
        match self.phase {
            Phase::Running(_) => self.reset(),
            Phase::Pausing(_) => self.phase = Phase::Closed,
            _ => {}
        }
    }

    /// Whether the card is reset and cannot reach memory. Never true after a failure.
    pub fn closed(&self) -> bool {
        self.phase == Phase::Closed
    }

    /// One step. `now` is in milliseconds.
    pub fn tick(&mut self, now: u64) {
        self.now = now;
        match self.phase {
            Phase::Quieting => match self.card.quiet(now) {
                Ok(true) => {
                    let done = self.access.close().and_then(|()| self.card.reset(now));
                    self.next(done, Phase::Resetting);
                }
                Ok(false) => {}
                Err(error) => self.fail(error),
            },
            Phase::Resetting => match self.card.reset_acknowledged(now) {
                Ok(true) if self.wanted => {
                    self.phase = Phase::Pausing(now.saturating_add(self.pause));
                }
                Ok(true) => self.phase = Phase::Closed,
                Ok(false) => {}
                Err(error) => self.fail(error),
            },
            Phase::Pausing(until) if now >= until => {
                let done = self.card.start(self.address);
                let done = done.and_then(|()| self.access.open());
                let done = done.and_then(|()| self.card.open());
                self.next(done, Phase::Running(now));
            }
            Phase::Running(_) if !self.access.contained() => self.fail(Error::Io),
            Phase::Running(since) => match self.card.link() {
                Ok(Link { up: true, .. }) => {
                    self.up_since.get_or_insert(now);
                    self.link = Some(true);
                }
                Ok(_) if now.saturating_sub(since) >= NEGOTIATION_MS => self.link = Some(false),
                Ok(_) => {}
                Err(Error::Offline) => self.lost(),
                // The caller saw this one before and did not close.
                Err(_) => self.close(),
            },
            _ => {}
        }
    }

    /// Whether the cable works. [`Error::Busy`] until that is known. After a loss it stays false
    /// until a new link, however short the loss was.
    pub fn link(&self) -> Result<bool, Error> {
        match self.phase {
            Phase::Failed(error) => Err(error),
            _ if !self.wanted => Err(Error::Offline),
            _ => self.link.ok_or(Error::Busy),
        }
    }

    /// Whether a frame may be copied into the transmit page.
    pub fn can_send(&self) -> bool {
        matches!(self.phase, Phase::Running(_)) && !self.sending && self.card.can_send()
    }

    /// Sends the first `length` bytes of the transmit page, or answers [`Error::Busy`] when that
    /// is not possible now. Ask [`Self::can_send`] before the copy.
    pub fn send(&mut self, length: usize, timeout_ms: u64) -> Result<(), Error> {
        if !self.can_send() {
            return Err(Error::Busy);
        }
        match self.card.send(length, self.now, timeout_ms) {
            Ok(()) => self.sending = true,
            Err(Error::Offline) => {
                // Without a link the card stays at work. After a loss it does not.
                if self.card.running().is_err() {
                    self.lost();
                }
                return Err(Error::Busy);
            }
            Err(error) => return Err(error),
        }
        Ok(())
    }

    /// What became of the frame. After an error the caller calls [`Self::close`].
    pub fn sent(&mut self) -> Result<Sent, Error> {
        if !self.sending {
            return Err(Error::Invalid);
        }
        if !matches!(self.phase, Phase::Running(_)) {
            self.sending = false;
            return Ok(Sent::Unknown);
        }
        match self.card.sent(self.now) {
            Ok(false) => return Ok(Sent::Waiting),
            // The answer comes after the next tick, when `link` shows the loss as well.
            Err(Error::Offline) => {
                self.lost();
                return Ok(Sent::Waiting);
            }
            Ok(true) => {}
            Err(error) => {
                self.sending = false;
                return Err(error);
            }
        }
        self.sending = false;
        Ok(Sent::Taken)
    }

    /// Where the next frame lies in the receive pages, until [`Self::release`]. A bad frame is
    /// dropped and the answer is then `None` too. Call this after a tick, which looks at the link
    /// first. After an error the caller calls [`Self::close`].
    pub fn received(&mut self) -> Result<Option<Range<usize>>, Error> {
        match self.phase {
            Phase::Running(_) => self.card.received(),
            _ => Ok(None),
        }
    }

    /// Gives the buffer back, after the copy. Without a frame this does nothing: a lost link took it.
    pub fn release(&mut self) -> Result<(), Error> {
        match self.phase {
            Phase::Running(_) if self.card.held.is_some() => self.card.release(),
            _ => Ok(()),
        }
    }

    /// The way to memory, to ask it something.
    pub fn access(&self) -> &A {
        &self.access
    }

    /// Received frames that were dropped because they were wrong.
    pub fn dropped(&self) -> u64 {
        self.card.dropped()
    }

    fn lost(&mut self) {
        let steady = |since| self.now.saturating_sub(since) >= STEADY_MS;
        if self.up_since.take().is_some_and(steady) {
            self.pause = 0;
        }
        self.pause = (self.pause * 2).clamp(PAUSE_MS.0, PAUSE_MS.1);
        self.link = Some(false);
        self.reset();
    }
    fn reset(&mut self) {
        self.up_since = None;
        let begun = self.card.begin_reset(self.now);
        self.next(begun, Phase::Quieting);
    }
    fn next(&mut self, done: Result<(), Error>, phase: Phase) {
        match done {
            Ok(()) => self.phase = phase,
            Err(error) => self.fail(error),
        }
    }
    fn fail(&mut self, error: Error) {
        // The first error counts. A card that cannot be closed has failed anyway.
        let _ = self.access.close();
        self.phase = Phase::Failed(error);
    }
}
