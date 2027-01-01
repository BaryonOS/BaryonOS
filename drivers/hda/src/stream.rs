//! One output stream: 48 kHz, 16 bit, stereo, in a ring of eight periods of 10 ms (4.5, 3.3.35).
//!
//! The controller goes round the ring by itself and cannot be told where the sound ends. So each
//! period is silenced as soon as it is played: a caller that is late gives silence. Only when the
//! whole ring passes without a look does it repeat what was queued, until the next look.
use crate::{Access, Controller, Error, Phase, FORMAT, PAGE, RUN, STREAM_BUSY};

/// 480 frames of four bytes.
pub const PERIOD_BYTES: usize = 1_920;
/// Periods that can wait, with the one that plays.
pub const QUEUE: u32 = 4;
/// Pages with sound, two periods in each.
pub const PAGES: usize = 4;
/// Link stream. 0 means none (3.3.35).
pub const TAG: u8 = 1;

const PERIODS: u8 = 8;
const PERIOD: u32 = PERIOD_BYTES as u32;
const RING: u32 = PERIOD * PERIODS as u32;
/// Time to write a period before the controller can fetch it: 1 ms of sound.
const MARGIN: u32 = 192;
/// Longest time between two looks. A whole ring is 80 ms; after that the position says nothing.
const LATE_US: u64 = 60_000;
/// A position that stands still for so long is a fault.
const STALL_US: u64 = 100_000;
/// Longest wait for a stream reset or stop. The specification gives 40 us for a stop (4.5.4).
const WAIT_US: u64 = 50_000;

// Registers, from the begin of the stream
const CONTROL: u64 = 0x00;
const TAG_CONTROL: u64 = 0x02;
const STATUS: u64 = 0x03;
const POSITION: u64 = 0x04;
const LENGTH: u64 = 0x08;
const LAST: u64 = 0x0c;
const FIFO: u64 = 0x10;
const SAMPLES: u64 = 0x12;
const LIST: u64 = 0x18;
const LIST_HIGH: u64 = 0x1c;
const RESET: u8 = 1;
const FIFO_ERROR: u8 = 1 << 3;
const LIST_ERROR: u8 = 1 << 4;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum State {
    Off,
    /// Reset asked, and its end.
    Enter,
    Leave,
    Ready,
    Running,
    Stopping,
}

/// What happened since the stream was opened.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Counts {
    /// Periods from `submit` that played.
    pub played: u32,
    /// Periods of silence after the first one, also those that the caller meant.
    pub silent: u32,
    /// Times that the controller itself had no data.
    pub starved: u32,
    /// Times that the look came too late and everything that waited was dropped, or that a period
    /// was written too late.
    pub late: u32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Stream {
    state: State,
    since: u64,
    /// Time of the last look, and of the last step of the position.
    looked: u64,
    moved: u64,
    position: u32,
    /// Bytes that the controller fetches ahead.
    ahead: u32,
    /// Periods with sound that did not play to the end yet, and the newest of them.
    filled: u8,
    newest: u8,
    counts: Counts,
}
impl Stream {
    pub(crate) const OFF: Self = Self {
        state: State::Off,
        since: 0,
        looked: 0,
        moved: 0,
        position: 0,
        ahead: 0,
        filled: 0,
        newest: 0,
        counts: Counts {
            played: 0,
            silent: 0,
            starved: 0,
            late: 0,
        },
    };
    pub(crate) fn is_off(&self) -> bool {
        self.state == State::Off
    }
    pub(crate) fn ended(&self) -> Self {
        Self {
            counts: self.counts,
            ..Self::OFF
        }
    }
    /// The period for new sound: after the newest, or else as early as the controller allows.
    fn next(&self) -> u8 {
        if self.state == State::Ready {
            return self.filled.count_ones() as u8;
        }
        let current = (self.position / PERIOD) as u8;
        let next = if self.filled == 0 {
            current
        } else {
            self.newest
        };
        let next = (next + 1) % PERIODS;
        let fetched = self.position % PERIOD + self.ahead + MARGIN;
        if next == (current + 1) % PERIODS && fetched >= PERIOD {
            (next + 1) % PERIODS
        } else {
            next
        }
    }
}

impl<A: Access> Controller<A> {
    /// The first output stream comes after all input streams (3.3.34).
    pub(crate) fn output(&self) -> u16 {
        self.gcap >> 8 & 15
    }
    pub(crate) fn stream_register(&self, register: u64) -> u64 {
        0x80 + u64::from(self.output()) * 0x20 + register
    }
    fn place(&self, period: u8) -> u64 {
        self.layout.sound[usize::from(period) / 2 % PAGES]
            + u64::from(period % 2) * PERIOD_BYTES as u64
    }
    fn silence(&mut self, period: u8) -> Result<(), Error> {
        let place = self.place(period);
        self.owner()?;
        for offset in (0..PERIOD_BYTES as u64).step_by(4) {
            self.access.dma_write32(place + offset, 0);
        }
        Ok(())
    }
    /// No sound stays in memory. Only for a stream that reads as stopped, or never ran.
    pub(crate) fn wipe(&mut self) -> Result<(), Error> {
        for period in 0..PERIODS {
            self.silence(period)?;
        }
        self.access.barrier();
        Ok(())
    }

    /// Makes the stream ready; `stream_poll` tells when. It runs from the first `submit`.
    pub fn open_stream(&mut self) -> Result<(), Error> {
        if self.phase != Phase::Ready || !self.stream.is_off() {
            return Err(Error::State);
        }
        let result = self.reset_stream();
        self.record(result)
    }
    fn reset_stream(&mut self) -> Result<(), Error> {
        if self.gcap >> 12 == 0 {
            return Err(Error::Unsupported);
        }
        let now = self.clock()?;
        self.w8(self.stream_register(CONTROL), RESET)?;
        self.stream = Stream {
            state: State::Enter,
            since: now,
            ..Stream::OFF
        };
        Ok(())
    }

    /// One look at the stream: at least every 60 ms, on any phase of a command. True when sound
    /// can be given. After `close_stream` it becomes false when the stream is off.
    pub fn stream_poll(&mut self) -> Result<bool, Error> {
        if self.stream.is_off() {
            return Ok(false);
        }
        if !matches!(self.phase, Phase::Ready | Phase::Command) {
            return Err(self.error.unwrap_or(Error::State));
        }
        let result = self.look();
        self.record(result)
    }
    fn look(&mut self) -> Result<bool, Error> {
        self.owner()?;
        let now = self.clock()?;
        let control = self.access.read8(self.stream_register(CONTROL));
        match self.stream.state {
            State::Enter if control & RESET != 0 => {
                self.w8(self.stream_register(CONTROL), 0)?;
                self.stream.state = State::Leave;
            }
            State::Leave if control & RESET == 0 => {
                self.set_up()?;
                self.stream.state = State::Ready;
                return Ok(true);
            }
            State::Stopping if control & STREAM_BUSY == 0 => {
                self.wipe()?;
                self.stream = self.stream.ended();
                return Ok(false);
            }
            State::Enter | State::Leave | State::Stopping => {
                if now.saturating_sub(self.stream.since) > WAIT_US {
                    return Err(Error::Timeout);
                }
            }
            State::Ready => return Ok(true),
            State::Running => {
                self.follow(now, control)?;
                return Ok(true);
            }
            State::Off => {}
        }
        Ok(false)
    }
    fn set_up(&mut self) -> Result<(), Error> {
        self.wipe()?;
        for period in 0..PERIODS {
            let entry = self.layout.list + u64::from(period) * 16;
            let place = self.place(period);
            self.owner()?;
            for (offset, value) in [place as u32, (place >> 32) as u32, PERIOD, 0]
                .into_iter()
                .enumerate()
            {
                self.access.dma_write32(entry + offset as u64 * 4, value);
            }
        }
        self.access.barrier();
        let list = self.layout.list;
        self.w8(self.stream_register(TAG_CONTROL), TAG << 4)?;
        self.w16(self.stream_register(SAMPLES), FORMAT)?;
        self.w16(self.stream_register(LAST), u16::from(PERIODS - 1))?;
        for (register, value) in [
            (LENGTH, RING),
            (LIST, list as u32),
            (LIST_HIGH, (list >> 32) as u32),
        ] {
            self.w32(self.stream_register(register), value)?;
            if self.access.read32(self.stream_register(register)) != value {
                return Err(Error::Readback);
            }
        }
        if self.access.read8(self.stream_register(TAG_CONTROL)) != TAG << 4
            || self.access.read16(self.stream_register(SAMPLES)) != FORMAT
            || self.access.read16(self.stream_register(LAST)) != u16::from(PERIODS - 1)
            || self.access.read8(self.stream_register(CONTROL)) != 0
        {
            return Err(Error::Readback);
        }
        self.stream.ahead = self.access.read16(self.stream_register(FIFO)).into();
        // It would fetch even the period after the next before that can be written.
        if self.stream.ahead > PERIOD - MARGIN {
            return Err(Error::Unsupported);
        }
        Ok(())
    }
    fn follow(&mut self, now: u64, control: u8) -> Result<(), Error> {
        let status = self.access.read8(self.stream_register(STATUS));
        if control & RUN == 0 || control & RESET != 0 || status & LIST_ERROR != 0 {
            return Err(Error::Stream);
        }
        if status & FIFO_ERROR != 0 {
            self.stream.counts.starved = self.stream.counts.starved.saturating_add(1);
            self.w8(self.stream_register(STATUS), FIFO_ERROR)?;
        }
        let position = self.access.read32(self.stream_register(POSITION));
        if position > RING {
            return Err(Error::Stream);
        }
        let position = position % RING;
        let late = now.saturating_sub(self.stream.looked) > LATE_US;
        // After a late look the same position can also be a whole round further.
        if late || position != self.stream.position {
            self.stream.moved = now;
        } else if now.saturating_sub(self.stream.moved) > STALL_US {
            return Err(Error::Stream);
        }
        self.stream.looked = now;
        let old = (self.stream.position / PERIOD) as u8;
        self.stream.position = position;
        if late {
            self.stream.counts.late = self.stream.counts.late.saturating_add(1);
            self.stream.filled = 0;
            self.wipe()?;
            return Ok(());
        }
        let current = (position / PERIOD) as u8;
        for step in 0..(current + PERIODS - old) % PERIODS {
            let period = (old + step) % PERIODS;
            if self.stream.filled >> period & 1 != 0 {
                self.stream.filled &= !(1 << period);
                self.stream.counts.played = self.stream.counts.played.saturating_add(1);
                self.silence(period)?;
            } else {
                self.stream.counts.silent = self.stream.counts.silent.saturating_add(1);
            }
        }
        self.access.barrier();
        Ok(())
    }

    /// One period of sound, taken with one call per 32-bit frame. False when four already wait: then
    /// nothing was taken. It looks at the position itself first. The sound must be ready: a
    /// period that the controller reached before it was written counts as late, and its begin can be silence.
    pub fn submit(&mut self, frame: impl FnMut(usize) -> u32) -> Result<bool, Error> {
        if !self.stream_poll()? {
            return Err(Error::State);
        }
        if self.stream.filled.count_ones() >= QUEUE {
            return Ok(false);
        }
        let result = self.fill(frame);
        self.record(result)?;
        Ok(true)
    }
    fn fill(&mut self, mut frame: impl FnMut(usize) -> u32) -> Result<(), Error> {
        let period = self.stream.next();
        let place = self.place(period);
        self.owner()?;
        for at in 0..PERIOD_BYTES / 4 {
            self.access.dma_write32(place + at as u64 * 4, frame(at));
        }
        self.access.barrier();
        self.stream.filled |= 1 << period;
        self.stream.newest = period;
        if self.stream.state == State::Ready {
            self.w8(self.stream_register(CONTROL), RUN)?;
            let now = self.clock()?;
            (self.stream.looked, self.stream.moved) = (now, now);
            self.stream.state = State::Running;
        } else {
            let start = self.stream.position / PERIOD * PERIOD;
            let position = self.access.read32(self.stream_register(POSITION)) % RING;
            // As far as the controller has fetched, and where this period begins, from `start` on.
            let fetched = (position + RING - start) % RING + self.stream.ahead;
            let begin = (u32::from(period) * PERIOD + RING - start) % RING;
            if fetched >= begin {
                self.stream.counts.late = self.stream.counts.late.saturating_add(1);
            }
        }
        Ok(())
    }
    /// Periods that wait, with the one that plays.
    pub fn queued(&self) -> u32 {
        self.stream.filled.count_ones()
    }
    pub fn counts(&self) -> Counts {
        self.stream.counts
    }

    /// Ends the stream at once; what waits is dropped and wiped. `stream_poll` tells when it is off.
    pub fn close_stream(&mut self) -> Result<(), Error> {
        if matches!(self.stream.state, State::Off | State::Stopping) {
            return Ok(());
        }
        if !matches!(self.phase, Phase::Ready | Phase::Command) {
            return Err(self.error.unwrap_or(Error::State));
        }
        let result = self.clock().and_then(|now| {
            self.w8(self.stream_register(CONTROL), 0)?;
            self.stream.state = State::Stopping;
            self.stream.since = now;
            Ok(())
        });
        self.record(result)
    }
}

const _: () = assert!(2 * PERIOD_BYTES as u64 <= PAGE && PERIOD_BYTES.is_multiple_of(128));
const _: () = assert!(PERIODS as usize == 2 * PAGES && (QUEUE as u8) + 2 < PERIODS);
