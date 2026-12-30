//! Ticks from a counter that runs at a steady speed, for a computer whose timer gives no
//! interrupts of its own. An interrupt only wakes the processor: how many ticks passed comes
//! from the counter, so a false or repeated interrupt cannot move the time.

/// Ticks in a second.
pub const HZ: u64 = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Nothing tells the speed of the counter.
    Unknown,
    /// Two sources differ by more than one percent.
    Disagree,
}

/// What the processor `told`, or else the lowest of the `measured` speeds: a delay only
/// lengthens a measurement. All of them must be close to each other.
pub fn agreed(told: Option<u64>, measured: &[Option<u64>]) -> Result<u64, Refused> {
    let known = || measured.iter().chain([&told]).flatten().copied();
    let first = known().next().ok_or(Refused::Unknown)?;
    let (low, high) = known().fold((first, first), |(low, high), speed| {
        (low.min(speed), high.max(speed))
    });
    if low == 0 || (high - low).saturating_mul(100) > low {
        return Err(Refused::Disagree);
    }
    Ok(told.unwrap_or(low))
}

#[derive(Clone, Copy, Debug)]
pub struct Ticks {
    /// Counter values in one tick.
    period: u64,
    /// The counter at the last tick that was given out.
    last: u64,
}

impl Ticks {
    /// None when a tick has no length.
    pub fn new(now: u64, per_ms: u64) -> Option<Self> {
        let period = per_ms
            .checked_mul(1000 / HZ)
            .filter(|&period| period != 0)?;
        Some(Self { period, last: now })
    }
    pub fn period(&self) -> u64 {
        self.period
    }
    /// The whole ticks since the last call; the rest stays for the next one. A counter that
    /// goes back gives none, and the next tick comes one period later.
    pub fn take(&mut self, now: u64) -> u64 {
        self.last = self.last.min(now);
        let ticks = (now - self.last) / self.period;
        self.last += ticks * self.period;
        ticks
    }
    /// The steps of a timer until just after the next tick, when it makes `per_tick` steps in
    /// one tick. Never none, which would leave the timer off, and never more than two ticks.
    pub fn wait(&self, now: u64, per_tick: u32) -> u32 {
        let left = (self.last + self.period)
            .saturating_sub(now)
            .min(self.period);
        let steps = u128::from(left) * u128::from(per_tick) / u128::from(self.period);
        (steps as u32)
            .saturating_add(per_tick / 64)
            .saturating_add(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speeds_must_agree() {
        assert_eq!(agreed(None, &[None, None]), Err(Refused::Unknown));
        assert_eq!(agreed(None, &[None, Some(3_000_000)]), Ok(3_000_000));
        assert_eq!(agreed(Some(3_000_000), &[None]), Ok(3_000_000));
        // The shortest measurement, but what the processor says wins.
        let measured = [Some(1010), Some(1000), Some(1005)];
        assert_eq!(agreed(None, &measured), Ok(1000));
        assert_eq!(agreed(Some(1006), &measured), Ok(1006));
        assert_eq!(
            agreed(None, &[Some(1000), Some(1011)]),
            Err(Refused::Disagree)
        );
        assert_eq!(agreed(Some(1000), &[Some(989)]), Err(Refused::Disagree));
        // Each is close to what the processor says, but not to the other.
        assert_eq!(
            agreed(Some(1000), &[Some(992), Some(1008)]),
            Err(Refused::Disagree)
        );
        assert_eq!(agreed(Some(0), &[]), Err(Refused::Disagree));
        assert_eq!(
            agreed(None, &[Some(1), Some(u64::MAX)]),
            Err(Refused::Disagree)
        );
    }

    #[test]
    fn false_wakes_do_not_move_the_time() {
        let mut ticks = Ticks::new(5, 7).unwrap();
        assert_eq!(ticks.period(), 70);
        let mut sum = 0;
        // Far more wakes than ticks, at any moment.
        for now in 5..5 + 70 * 1000 {
            let got = ticks.take(now);
            assert_eq!(ticks.take(now), 0);
            sum += got;
            assert_eq!(sum, (now - 5) / 70);
        }
        // A long pause gives all its ticks at once and keeps the rest.
        let mut ticks = Ticks::new(0, 7).unwrap();
        assert_eq!(ticks.take(70 * 12 + 69), 12);
        assert_eq!(ticks.take(70 * 13), 1);
        // Back in time: the ticks go on from there.
        assert_eq!(ticks.take(3), 0);
        assert_eq!(ticks.take(3 + 69), 0);
        assert_eq!(ticks.take(3 + 70), 1);
        assert!(Ticks::new(0, 0).is_none());
    }

    #[test]
    fn the_timer_fires_after_the_tick() {
        let ticks = Ticks::new(1000, 100).unwrap();
        assert_eq!(ticks.wait(1000, 6400), 6400 + 100 + 1);
        assert_eq!(ticks.wait(1500, 6400), 3200 + 100 + 1);
        assert_eq!(ticks.wait(2000, 6400), 101);
        assert_eq!(ticks.wait(9000, 6400), 101);
        // A counter that went back does not make the wait longer.
        assert_eq!(ticks.wait(0, 6400), 6400 + 100 + 1);
        assert_eq!(ticks.wait(2000, 1), 1);
        assert_eq!(ticks.wait(1000, u32::MAX), u32::MAX);
    }
}
