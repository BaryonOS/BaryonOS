//! When an update on trial is kept, and when the computer restarts for the version before it
//! (ADR-B03-KERNEL-TRIAL-CONFIRM-20261222, amendment of 30 December 2026).
//!
//! The machine is judged by itself and within a time limit. The person is not: an update can
//! come at night, so nothing restarts because nobody is there.

/// 100 Hz ticks: what is good must stay good this long.
pub const HOLD: u64 = 1_000;
/// The time in which the machine must become good.
pub const DEADLINE: u64 = 12_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Verdict {
    Wait,
    Keep,
    Refuse,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Watch {
    /// The start of the time limit.
    from: u64,
    machine: Option<u64>,
    /// Both together.
    person: Option<u64>,
    held: bool,
}

impl Watch {
    pub const fn new() -> Self {
        Self {
            from: 0,
            machine: None,
            person: None,
            held: false,
        }
    }

    /// One sample for each tick. `person`: somebody signed in and sees the desktop, or this
    /// profile asks nobody to sign in.
    pub fn step(&mut self, now: u64, machine: bool, person: bool) -> Verdict {
        if !machine && self.held {
            // It worked before, so the time limit starts again.
            (self.from, self.held) = (now, false);
        }
        self.machine = machine.then(|| self.machine.unwrap_or(now));
        self.person = (machine && person).then(|| self.person.unwrap_or(now));
        let long = |since: Option<u64>| since.is_some_and(|since| now - since >= HOLD);
        self.held |= long(self.machine);
        if long(self.person) {
            Verdict::Keep
        } else if !machine && now - self.from >= DEADLINE {
            Verdict::Refuse
        } else {
            Verdict::Wait
        }
    }

    /// The machine is good and only a sign-in is missing.
    pub fn waits_for_person(&self) -> bool {
        self.held && self.person.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs one sample for each tick up to `to`, and gives the first verdict with its tick.
    fn run(watch: &mut Watch, from: u64, to: u64, machine: bool, person: bool) -> (u64, Verdict) {
        for now in from..to {
            let verdict = watch.step(now, machine, person);
            if verdict != Verdict::Wait {
                return (now, verdict);
            }
        }
        (to, Verdict::Wait)
    }

    #[test]
    fn a_profile_without_a_sign_in_keeps_its_old_rule() {
        let mut watch = Watch::new();
        assert_eq!(run(&mut watch, 0, 500, false, true).1, Verdict::Wait);
        assert_eq!(
            run(&mut watch, 500, 9_999, true, true),
            (1_500, Verdict::Keep)
        );
        let mut watch = Watch::new();
        assert_eq!(
            run(&mut watch, 0, 99_999, false, true),
            (12_000, Verdict::Refuse)
        );
    }

    #[test]
    fn nobody_at_the_computer_is_neither_good_nor_bad() {
        let mut watch = Watch::new();
        assert!(!watch.waits_for_person());
        // A day.
        assert_eq!(run(&mut watch, 0, 8_640_000, true, false).1, Verdict::Wait);
        assert!(watch.waits_for_person());
        assert_eq!(
            run(&mut watch, 8_640_000, 8_650_000, true, true),
            (8_641_000, Verdict::Keep)
        );
    }

    #[test]
    fn the_person_and_the_machine_must_be_good_at_the_same_time() {
        // The person is there first: the machine still needs its own ten seconds.
        let mut watch = Watch::new();
        assert_eq!(run(&mut watch, 0, 3_000, false, true).1, Verdict::Wait);
        assert_eq!(
            run(&mut watch, 3_000, 9_000, true, true),
            (4_000, Verdict::Keep)
        );
        // One bad tick, or a lock, within the ten seconds after the sign-in.
        for (machine, person) in [(false, true), (true, false)] {
            let mut watch = Watch::new();
            run(&mut watch, 0, 5_000, true, false);
            assert_eq!(run(&mut watch, 5_000, 5_999, true, true).1, Verdict::Wait);
            assert_eq!(watch.step(5_999, machine, person), Verdict::Wait);
            assert_eq!(
                run(&mut watch, 6_000, 9_000, true, true),
                (7_000, Verdict::Keep)
            );
        }
    }

    #[test]
    fn a_machine_that_was_good_gets_the_whole_time_again() {
        let mut watch = Watch::new();
        run(&mut watch, 0, 50_000, true, false);
        assert_eq!(
            run(&mut watch, 50_000, 99_999, false, false),
            (62_000, Verdict::Refuse)
        );
        // Good for less than ten seconds each time is never good.
        let mut watch = Watch::new();
        let refused = (0..99_999).find(|&now| {
            let good = now / 500 % 2 == 0;
            watch.step(now, good, good) == Verdict::Refuse
        });
        assert!(refused.is_some_and(|at| (12_000..12_600).contains(&at)));
    }
}
