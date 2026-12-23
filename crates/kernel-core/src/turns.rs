//! Whose turn it is on one processor. Of the processes that are ready, those that wait for
//! others most of the time go before those that compute. The time that a process used
//! decides which of the two it is, however it divides that time over its turns.

/// Slots that one `Turns` can hold.
pub const MAX_SLOTS: usize = 32;
/// Turns between two ticks after which the processes that compute go first.
pub const FRONT: u64 = 64;

/// Times are values of one counter that runs at a steady speed.
#[derive(Clone, Copy, Debug)]
pub struct Turns {
    /// The number of the last turn of each process.
    last: [u64; MAX_SLOTS],
    /// Time that each process used, less one tick for each time it counted as computing.
    used: [i64; MAX_SLOTS],
    /// One bit for each process that counts as computing, until its next turn.
    computing: u32,
    turns: u64,
    /// The number of the last turn before the last tick.
    ticked: u64,
    running: Option<usize>,
    /// When the running process was last charged for its time.
    charged: u64,
    /// When the first process ran since the last tick.
    start: u64,
    /// The time between that moment and the tick, the last time.
    whole: u64,
}

impl Turns {
    /// Every process starts as one that computes.
    pub const NEW: Self = Self {
        last: [0; MAX_SLOTS],
        used: [0; MAX_SLOTS],
        computing: u32::MAX,
        turns: 0,
        ticked: 0,
        running: None,
        charged: 0,
        start: 0,
        whole: 0,
    };

    fn charge(&mut self, now: u64) {
        if let Some(slot) = self.running {
            self.used[slot] += now.saturating_sub(self.charged) as i64;
        }
        self.charged = now;
    }

    /// A tick of the clock, which ends the turn. A process that used more than half of the
    /// time between two ticks counts as computing. The rest of its time counts later, and
    /// not before its next turn, so that it waits once for each tick that leaves its sum.
    pub fn tick(&mut self, now: u64) {
        self.charge(now);
        self.ticked = self.turns;
        // No process pays for the time until the next one runs.
        self.running = None;
        self.whole = now.saturating_sub(self.start);
        let whole = self.whole as i64;
        for (slot, used) in self.used.iter_mut().enumerate() {
            if self.computing >> slot & 1 == 0 && *used * 2 > whole {
                *used -= whole;
                self.computing |= 1 << slot;
            }
        }
    }

    /// The process that runs next, or none when no process is ready. Within each group the
    /// process whose last turn is the longest ago goes first. After `FRONT` turns or half of
    /// the time between two ticks, one that computes goes before one that had a turn since
    /// the last tick.
    pub fn next(&mut self, now: u64, slots: usize, ready: impl Fn(usize) -> bool) -> Option<usize> {
        if self.running.is_none() && self.turns == self.ticked {
            self.start = now;
        }
        self.charge(now);
        let oldest = |group: u32| {
            (0..slots)
                .filter(|&slot| ready(slot) && self.computing >> slot & 1 == group)
                .min_by_key(|&slot| self.last[slot])
        };
        let early =
            self.turns - self.ticked < FRONT && now.saturating_sub(self.start) * 2 < self.whole;
        self.running = match (oldest(0), oldest(1)) {
            (Some(slot), Some(_)) if early || self.last[slot] <= self.ticked => Some(slot),
            (first, computing) => computing.or(first),
        };
        if let Some(slot) = self.running {
            self.turns += 1;
            self.last[slot] = self.turns;
            self.computing &= !(1 << slot);
        }
        self.running
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TICK: u64 = 10_000;

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum End {
        GiveUp,
        /// Not ready before the next tick.
        Wait,
        Compute,
    }

    /// Runs processes for `ticks` ticks and returns the time that each of them got. `plan`
    /// gives a process the time until the tick and gets the length of its next step.
    fn shares<const N: usize>(
        ticks: u64,
        mut plan: impl FnMut(usize, u64) -> (u64, End),
    ) -> [u64; N] {
        let mut turns = Turns::NEW;
        let mut got = [0; N];
        let mut ready = [true; N];
        let mut now = 0;
        for tick in 1..=ticks {
            let end = tick * TICK;
            while now < end {
                // The kernel needs time to choose as well.
                now += 2;
                let Some(slot) = turns.next(now, N, |slot| ready[slot]) else {
                    now = end;
                    break;
                };
                while now < end {
                    let (time, action) = plan(slot, end - now);
                    let time = time.min(end - now);
                    got[slot] += time;
                    now += time;
                    if now < end && action != End::Compute {
                        ready[slot] = action != End::Wait;
                        break;
                    }
                }
            }
            turns.tick(now);
            ready = [true; N];
        }
        got
    }

    /// The same numbers on every run.
    fn random() -> impl FnMut(u64) -> u64 {
        let mut seed = 1_u64;
        move |below| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) % below
        }
    }

    #[test]
    fn processes_that_compute_take_turns_in_order() {
        let mut turns = Turns::NEW;
        let mut random = random();
        // The counter runs long before the first process does, and also in idle time.
        for start in [1 << 40, 1 << 50] {
            let mut now = start;
            for turn in 0..500 {
                // The computer below can stop for a while, and ticks can come in a row.
                now += [2, 6_000, 30_000][random(3) as usize];
                assert_eq!(turns.next(now, 5, |_| true), Some(turn % 5));
                now += [1, TICK, 3 * TICK][random(3) as usize];
                turns.tick(now);
            }
            assert_eq!(turns.next(now, 5, |_| false), None);
        }
    }

    /// A group that takes turns in using half a tick unseen would gain time otherwise.
    #[test]
    fn a_process_counts_as_computing_once_for_each_tick_of_its_time() {
        let mut turns = Turns::NEW;
        let mut random = random();
        let mut open = 0;
        for tick in 0..10_000 {
            let now = tick * TICK;
            let time = random(TICK + 1);
            assert_eq!(turns.next(now, 2, |slot| slot == 0), Some(0));
            turns.next(now + time, 2, |slot| slot == 1);
            turns.tick(now + TICK);
            open += time as i64 - TICK as i64 * i64::from(turns.computing & 1);
            assert!(open.unsigned_abs() <= TICK / 2, "{open}");
        }
    }

    /// A late tick makes the next interval shorter, so that a rest of just under half counts.
    #[test]
    fn a_process_that_waits_for_its_turn_pays_for_no_second_one() {
        let mut turns = Turns::NEW;
        turns.next(0, 2, |slot| slot == 0);
        turns.next(TICK / 2 - 100, 2, |slot| slot == 1);
        turns.tick(TICK);
        turns.next(TICK, 2, |slot| slot == 0);
        turns.tick(2 * TICK);
        for tick in 0..3 {
            turns.next(2 * TICK + tick * TICK / 2, 2, |slot| slot == 1);
            turns.tick(2 * TICK + (tick + 1) * TICK / 2);
            assert_eq!(turns.used[0], TICK as i64 / 2 - 100);
        }
    }

    /// A device can end idle time in the middle of a tick. The time that leaves a sum is still
    /// the whole tick, so no sum grows.
    #[test]
    fn idle_time_does_not_shorten_a_tick() {
        let mut turns = Turns::NEW;
        for tick in 0..1_000 {
            let now = tick * TICK;
            turns.next(now, 2, |slot| slot == 0);
            turns.next(now + TICK * 40 / 100, 2, |_| false);
            turns.next(now + TICK * 95 / 100, 2, |slot| slot == 1);
            turns.tick(now + TICK);
            assert!(turns.used[0].unsigned_abs() <= TICK / 2, "{:?}", turns.used);
        }
    }

    /// Slot 0 computes. The others ask for something, get no answer and ask again.
    #[test]
    fn those_that_wait_for_others_go_first_for_half_of_the_time() {
        for (others, step) in [(1, 3), (6, 60), (6, 150), (6, 375), (6, 800), (11, 375)] {
            let mut first = 0;
            let got = shares::<12>(1_000, |slot, left| match slot {
                0 => {
                    first += u64::from(left > TICK * 99 / 100);
                    (left, End::Compute)
                }
                s if s <= others => (step, End::GiveUp),
                _ => (1, End::Wait),
            });
            assert!(got[0] > 1_000 * TICK * 45 / 100, "{others} {step} {got:?}");
            assert!(first < 100, "{others} {step} {first}");
        }
    }

    #[test]
    fn short_steps_leave_almost_all_the_time() {
        let [computing, ..] = shares::<3>(300, |slot, left| match slot {
            0 => (left, End::Compute),
            _ => (3, End::GiveUp),
        });
        assert!(computing > 300 * TICK * 95 / 100, "{computing}");
    }

    /// Slot 0 tries to get more time than the others, which all compute.
    #[test]
    fn giving_up_a_turn_just_before_the_tick_gains_nothing() {
        for (margin, action) in [(20, End::GiveUp), (260, End::GiveUp), (20, End::Wait)] {
            let got = shares::<8>(800, |slot, left| match slot {
                0 if left > margin => (left - margin, End::Compute),
                0 => (1, action),
                _ => (left, End::Compute),
            });
            let equal = got.iter().sum::<u64>() / 8;
            for time in got {
                assert!(time > equal * 9 / 10 && time < equal * 11 / 10, "{got:?}");
            }
        }
    }

    #[test]
    fn a_process_that_computes_gets_no_less_time_than_any_other() {
        /// Until just before the tick.
        const LATE: u64 = u64::MAX;
        let mut random = random();
        for _ in 0..500 {
            let others = 1 + random(17) as usize;
            let mut plans = [[(0, End::Compute); 4]; 18];
            for step in plans.iter_mut().flatten() {
                let length = [3, 3, 150, 1_500, 4_900, 5_100, LATE, LATE][random(8) as usize];
                let end = [End::GiveUp, End::Wait, End::Compute][random(3) as usize];
                *step = (length, end);
            }
            let mut at = [0; 18];
            let got = shares::<18>(1_000, |slot, left| {
                if slot >= others {
                    return (left, End::Compute);
                }
                at[slot] += 1;
                let (length, end) = plans[slot][at[slot] % 4];
                if length == LATE {
                    return (left.saturating_sub(20).max(1), end);
                }
                (length, end)
            });
            let most = got.iter().max().unwrap();
            for time in &got[others..] {
                assert!(time + 3 * TICK > *most, "{others} {plans:?} {got:?}");
            }
        }
    }

    /// The others give up every turn, except when slot 0 would be next: then the last of
    /// them computes until the tick.
    #[test]
    fn a_process_that_computes_waits_at_most_two_ticks_for_each_other() {
        const N: usize = 16;
        let mut turns = Turns::NEW;
        let (mut now, mut last, mut longest) = (0, 0, 0);
        for tick in 1..=20_000 {
            let end = tick * TICK;
            while now < end {
                now += 2;
                let slot = turns.next(now, N, |_| true).unwrap();
                if slot == 0 {
                    longest = longest.max(tick - last);
                    last = tick;
                }
                let mut ahead = turns;
                if slot == 0 || ahead.next(now + 2, N, |_| true) == Some(0) {
                    now = end;
                }
            }
            turns.tick(now);
        }
        assert!(
            (N as u64..=2 * (N as u64 - 1)).contains(&longest),
            "{longest}"
        );
    }

    /// Seventeen processes work together against slot 0, which always computes. They give up
    /// at once until the limit lets one that already had its share go before slot 0.
    #[test]
    fn a_group_cannot_save_its_turns_for_the_next_tick() {
        const N: usize = 18;
        const TICKS: u64 = 6_000;
        let mut turns = Turns::NEW;
        let (mut got, mut now) = (0, 0);
        for tick in 1..=TICKS {
            let end = tick * TICK;
            while now < end {
                let old = turns;
                let marked = |turns: &Turns, slot: usize| turns.computing >> slot & 1 == 1;
                let before = |turns: &Turns, slot: usize| turns.last[slot] < turns.last[0];
                let count = |test: &dyn Fn(usize) -> bool| (1..N).filter(|&s| test(s)).count();
                // While slot 0 counts as computing, the others wake only to end their own mark.
                let wakes = |slot| slot == 0 || marked(&old, slot) && before(&old, slot);
                let slot = turns.next(now, N, |slot| !marked(&old, 0) || wakes(slot));
                let slot = slot.unwrap();
                let left = end - now;
                let time = if slot == 0 {
                    got += left;
                    left
                } else if marked(&old, 0) {
                    let last = count(&|s| marked(&old, s) && before(&old, s)) == 1;
                    if last {
                        left - 1
                    } else {
                        0
                    }
                } else if marked(&old, slot) {
                    left
                } else if count(&|s| !marked(&turns, s) && before(&turns, s)) > 0 {
                    0
                } else {
                    left - u64::from(count(&|s| !marked(&turns, s)) > 1)
                };
                now += time;
            }
            turns.tick(now);
        }
        assert!(got > TICKS * TICK / N as u64 * 97 / 100, "{got}");
    }
}
