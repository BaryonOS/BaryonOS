//! Pure FEATURE_STATUS tracker; no MMIO, DMA or automatic device recovery.
use crate::{Error, FEATURE_STATUS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    pub generation: u64,
    pub up: bool,
}

/// One exclusively owned device lifetime. The adapter supplies strictly increasing
/// observation serials, NOT the wrapping u8 device configuration generation.
/// Reset or budget exhaustion is terminal; replacing this tracker requires an
/// externally confirmed device reset/lifetime handoff, not an app request.
pub struct Tracker {
    last: Option<Event>,
    remaining: u32,
    capacity: u32,
    last_tick: Option<u64>,
    partial_ticks: u64,
    fault: Option<Error>,
}

impl Tracker {
    /// Budget counts actual up/down transitions after the first observation.
    /// Stable observations do not spend it; no implicit time-window replenishment.
    pub fn new(negotiated_features: u64, transition_budget: u32) -> Result<Self, Error> {
        if negotiated_features & FEATURE_STATUS == 0 {
            return Err(Error::Unsupported);
        }
        Ok(Self {
            last: None,
            remaining: transition_budget,
            capacity: transition_budget,
            last_tick: None,
            partial_ticks: 0,
            fault: None,
        })
    }

    /// Explicit product policy only. The test profiles keep their fixed budget.
    pub(super) fn refill(&mut self, now: u64) -> Result<(), Error> {
        const TICKS_PER_EDGE: u64 = 10;
        self.state()?;
        let elapsed = now
            .checked_sub(self.last_tick.unwrap_or(now))
            .ok_or(Error::StaleEpoch)?;
        self.last_tick = Some(now);
        let ticks = self.partial_ticks.saturating_add(elapsed);
        let missing = self.capacity - self.remaining;
        self.remaining += (ticks / TICKS_PER_EDGE).min(u64::from(missing)) as u32;
        // Never bank even a fractional edge while the bucket is full.
        self.partial_ticks = if self.remaining == self.capacity {
            0
        } else {
            ticks % TICKS_PER_EDGE
        };
        Ok(())
    }

    /// No usable link state is exposed after reset or exhaustion.
    pub fn state(&self) -> Result<Option<Event>, Error> {
        match self.fault {
            Some(error) => Err(error),
            None => Ok(self.last),
        }
    }

    /// Consume a coherently read virtio-net status word. Returns an event only
    /// for the first sample or a transition; stale samples cannot change state.
    pub fn observe(
        &mut self,
        generation: u64,
        status: u16,
        resetting: bool,
    ) -> Result<Option<Event>, Error> {
        self.state()?;
        if resetting {
            self.fault = Some(Error::Io);
            return Err(Error::Io);
        }
        if generation == 0 || self.last.is_some_and(|last| generation <= last.generation) {
            return Err(Error::StaleEpoch);
        }
        let event = Event {
            generation,
            up: status & 1 != 0,
        };
        let changed = self.last.is_none_or(|last| last.up != event.up);
        if changed && self.last.is_some() {
            if self.remaining == 0 {
                self.fault = Some(Error::Exhausted);
                return Err(Error::Exhausted);
            }
            self.remaining -= 1;
        }
        self.last = Some(event);
        Ok(changed.then_some(event))
    }
}
