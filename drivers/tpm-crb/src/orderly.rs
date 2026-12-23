//! When the kernel sends `TPM2_Shutdown(CLEAR)`; pure, so the host tests it.
//!
//! A TPM may count a stop without this command as a failed authorization once
//! a key with dictionary attack protection was used (TPM 2.0 Part 1, 19.8.6,
//! "Non-orderly Shutdown"). Some power cuts after a sign-in would then lock
//! the right password out. Any later command may undo the command (Part 3,
//! 9.4), so it is sent when the TPM has nothing to do, and again after each
//! use. Ticks are those of the kernel, 100 in a second.

/// The rest after a command, so that the operations of one unlock share one
/// `Shutdown`. A power cut in this time still counts as a failed attempt.
pub const IDLE: u64 = 20;
/// From a refused `Shutdown` to the next one.
pub const RETRY: u64 = 100;
/// So many refusals in a row; after them only a use or a stop leads to a new one.
pub const REFUSALS: u8 = 3;
/// For the command itself, which writes non-volatile memory. The PC Client
/// profile has no time for it; 2 s is the most that it gives other such ones.
pub const COMMAND: u64 = 200;
/// The longest that a power-off or a restart waits for the TPM.
pub const STOP: u64 = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Wait,
    /// `Shutdown` was the last command.
    Orderly,
    /// The TPM did not get that far in time. The power goes anyway.
    Late,
}

pub struct Orderly {
    /// The first tick for `Shutdown`; None: it was the last command.
    due: Option<u64>,
    refusals: u8,
    /// The machine is going down: the first tick that no longer waits.
    stop: Option<u64>,
}

impl Orderly {
    /// The firmware and the loader have used the TPM.
    pub const fn new() -> Self {
        Self {
            due: Some(0),
            refusals: 0,
            stop: None,
        }
    }

    /// Another command than `Shutdown` is on its way or was just answered.
    pub fn used(&mut self, now: u64) {
        self.due = Some(now.saturating_add(IDLE));
        self.refusals = 0;
    }

    /// Ask only when no operation waits and the locality is free.
    pub fn due(&self, now: u64) -> bool {
        self.due
            .is_some_and(|due| self.stop.is_some() || now >= due)
    }

    pub fn accepted(&mut self) {
        self.due = None;
    }

    /// The TPM answered with an error or was too slow; it stays in use.
    pub fn refused(&mut self, now: u64) {
        self.refusals = self.refusals.saturating_add(1);
        self.due = Some(if self.refusals < REFUSALS {
            now.saturating_add(RETRY)
        } else {
            u64::MAX
        });
    }

    /// Before the power goes. The limit runs from the first call.
    pub fn stop(&mut self, now: u64) -> Stop {
        let limit = *self.stop.get_or_insert(now.saturating_add(STOP));
        if self.due.is_none() {
            Stop::Orderly
        } else if now >= limit {
            Stop::Late
        } else {
            Stop::Wait
        }
    }
}

impl Default for Orderly {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_follows_the_last_use_once() {
        let mut orderly = Orderly::new();
        assert!(orderly.due(0), "the loader used the TPM");
        orderly.used(5);
        orderly.used(7);
        assert!(!orderly.due(7 + IDLE - 1));
        assert!(orderly.due(7 + IDLE));
        orderly.accepted();
        assert!(!orderly.due(u64::MAX));
        orderly.used(1_000);
        assert!(orderly.due(1_000 + IDLE), "a use undoes the command");
    }

    #[test]
    fn a_refusal_is_repeated_a_few_times_and_not_forgotten() {
        let mut orderly = Orderly::new();
        let mut now = 0;
        for _ in 1..REFUSALS {
            orderly.refused(now);
            assert!(!orderly.due(now + RETRY - 1));
            now += RETRY;
            assert!(orderly.due(now));
        }
        orderly.refused(now);
        assert!(!orderly.due(now + 1_000 * RETRY));
        orderly.used(now);
        orderly.refused(now);
        assert!(orderly.due(now + RETRY), "a use starts the count again");
        for _ in 1..REFUSALS {
            orderly.refused(now);
        }
        assert!(!orderly.due(now + RETRY));
        assert_eq!(orderly.stop(now), Stop::Wait);
        assert!(orderly.due(now), "a stop tries again");
    }

    #[test]
    fn a_stop_does_not_rest_and_does_not_wait_for_ever() {
        let mut orderly = Orderly::new();
        orderly.used(50);
        assert_eq!(orderly.stop(50), Stop::Wait);
        assert!(orderly.due(50));
        assert_eq!(orderly.stop(50 + STOP - 1), Stop::Wait);
        assert_eq!(orderly.stop(50 + STOP), Stop::Late);
        orderly.accepted();
        assert_eq!(orderly.stop(50 + STOP), Stop::Orderly);

        let mut orderly = Orderly::new();
        orderly.accepted();
        assert_eq!(orderly.stop(9), Stop::Orderly, "nothing to wait for");
    }
}
