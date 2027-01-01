//! Keeps one card at work, by one short step on every tick of the kernel. Nothing here waits.
//!
//! After a lost link the card is reset, because it can still hold a frame for the old network, and
//! starts again after a pause. The pause grows while the cable keeps failing and never becomes
//! "off": a bad plug must not cost the network until the next start of the computer.
use crate::control::unicast;
use crate::{Card, Error, Hardware, Link, Pool};
use core::ops::Range;

/// Shortest and longest pause before a start after a lost link.
const PAUSE_MS: (u64, u64) = (1_000, 30_000);
/// A link that held this long was good, so the next pause is the shortest again.
const STEADY_MS: u64 = 60_000;
/// How long a new link may take before it counts as no cable. A choice: agreeing on a speed of
/// 1,000 Mbit/s takes a few seconds.
const NEGOTIATION_MS: u64 = 5_000;

/// The way of the card to memory. Both calls take effect before they return.
pub trait Access {
    /// Comes only after [`Self::close`], while the card is reset. Checks that nobody changed the settings of the card, lets it reach the pool, and then turns
    /// bus mastering on.
    fn open(&mut self) -> Result<(), Error>;
    /// Turns bus mastering off, and then takes the pool away, also when the first did not succeed.
    /// It can come twice, or before the first [`Self::open`].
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
    /// The card stopped first. It can have been sent or not, and is never sent again.
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Perhaps still at work for the firmware.
    New,
    Quieting,
    Resetting,
    /// Reset, and without a way to memory.
    Closed,
    /// Since this moment.
    Running(u64),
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
    /// The pause after the last loss, and its end.
    pause: u64,
    resume: u64,
    /// The frame that was sent last, until the caller knows what became of it.
    frame: Option<Sent>,
}
impl<H: Hardware, A: Access> Session<H, A> {
    /// Nothing is written until the first [`Self::tick`]. Bus mastering is off. `address` is the
    /// one that the network sees.
    pub fn new(hardware: H, access: A, pool: Pool, address: [u8; 6]) -> Result<Self, Error> {
        if !unicast(address) {
            return Err(Error::Invalid);
        }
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
            resume: 0,
            frame: None,
        })
    }

    /// The card goes to work as soon as it can. A pause after a lost link still counts.
    pub fn start(&mut self) {
        self.wanted = true;
    }

    /// The card stops. It is done when [`Self::closed`] says so.
    pub fn close(&mut self) {
        self.wanted = false;
        self.link = None;
        if let Phase::Running(_) = self.phase {
            self.reset();
        }
        self.frame = None;
    }

    /// Whether the card is reset and cannot reach memory. Never true after a failure.
    pub fn closed(&self) -> bool {
        self.phase == Phase::Closed && !self.wanted
    }

    /// One step. `now` is in milliseconds.
    pub fn tick(&mut self, now: u64) {
        self.now = now;
        match self.phase {
            Phase::New => self.reset(),
            Phase::Quieting => match self.card.quiet(now) {
                Ok(true) => {
                    let done = self.access.close().and_then(|()| self.card.reset(now));
                    self.next(done, Phase::Resetting);
                }
                Ok(false) => {}
                Err(error) => self.fail(error),
            },
            Phase::Resetting => match self.card.reset_acknowledged(now) {
                Ok(true) => self.phase = Phase::Closed,
                Ok(false) => {}
                Err(error) => self.fail(error),
            },
            Phase::Closed if self.wanted && now >= self.resume => {
                let done = self.card.start(self.address);
                let done = done.and_then(|()| self.access.open());
                let done = done.and_then(|()| self.card.open());
                self.next(done, Phase::Running(now));
            }
            Phase::Running(_) if !self.access.contained() => {
                self.card.stop(Error::Io);
                self.fail(Error::Io);
            }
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

    fn up(&self) -> bool {
        matches!(self.phase, Phase::Running(_)) && self.link == Some(true)
    }

    /// Whether a frame may be copied into the transmit page: the link works, and the caller knows
    /// what became of the one before.
    pub fn can_send(&self) -> bool {
        self.up() && self.frame.is_none() && self.card.can_send()
    }

    /// Sends the first `length` bytes of the transmit page, or answers [`Error::Busy`] when that
    /// is not possible now. Ask [`Self::can_send`] before the copy.
    pub fn send(&mut self, length: usize, timeout_ms: u64) -> Result<(), Error> {
        if !self.can_send() {
            return Err(Error::Busy);
        }
        match self.card.send(length, self.now, timeout_ms) {
            Ok(()) => self.frame = Some(Sent::Waiting),
            Err(Error::Offline) => {
                self.lost();
                return Err(Error::Busy);
            }
            Err(error) => return Err(error),
        }
        Ok(())
    }

    /// What became of the frame. After an error the caller calls [`Self::close`].
    pub fn sent(&mut self) -> Result<Sent, Error> {
        let frame = self.frame.ok_or(Error::Invalid)?;
        if frame == Sent::Waiting {
            match self.card.sent(self.now) {
                Ok(true) => {
                    self.frame = None;
                    return Ok(Sent::Taken);
                }
                Ok(false) => {}
                // The next call tells, so that the caller can first see in `link` that it was lost.
                Err(Error::Offline) => self.lost(),
                Err(error) => return Err(error),
            }
        } else {
            self.frame = None;
        }
        Ok(frame)
    }

    /// Where the next frame lies in the receive pages, until [`Self::release`]. A bad frame is
    /// dropped and the answer is then `None` too, as it is without a link. Call this after a tick,
    /// which looks at the link first. After an error the caller calls [`Self::close`].
    pub fn received(&mut self) -> Result<Option<Range<usize>>, Error> {
        if !self.up() {
            return Ok(None);
        }
        self.card.received()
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
        self.resume = self.now.saturating_add(self.pause);
        self.link = Some(false);
        self.reset();
    }
    fn reset(&mut self) {
        self.up_since = None;
        self.cut();
        let begun = self.card.begin_reset(self.now);
        self.next(begun, Phase::Quieting);
    }
    fn next(&mut self, done: Result<(), Error>, phase: Phase) {
        match done {
            Ok(()) => self.phase = phase,
            Err(error) => self.fail(error),
        }
    }
    fn cut(&mut self) {
        self.frame = self.frame.map(|_| Sent::Unknown);
    }
    fn fail(&mut self, error: Error) {
        self.cut();
        // The first error counts. A card that cannot be closed has failed anyway.
        let _ = self.access.close();
        self.phase = Phase::Failed(error);
    }
}
