//! When the kernel sends `TPM2_Shutdown(CLEAR)`; pure, so the host tests it.
//!
//! A TPM may count a stop without this command as a failed authorization once
//! a key with dictionary attack protection was used (TPM 2.0 Part 1, 19.8.6,
//! "Non-orderly Shutdown"). Some power cuts after a sign-in would then lock
//! the right password out. Any later command may undo the command (Part 3,
//! 9.4), so it is sent when the TPM has nothing to do, and again after each
//! use. Ticks are those of the kernel, 100 in a second.
//!
//! After a wrong secret it is not sent: libtpms keeps such a try in memory
//! while it cannot write, and `Shutdown` lets a restart forget it. Without the
//! command the restart itself counts as a failed attempt.

use crate::{
    codec::{refusal, Refusal},
    o2::Op,
};

/// The rest after a command, so that the operations of one unlock share one
/// `Shutdown`. A power cut in this time still counts as a failed attempt.
pub const IDLE: u64 = 20;
/// The rest after the first `FREE` commands of a start. Each command writes
/// non-volatile memory, and AUTH decides how often the TPM is used.
pub const SPARING: u64 = 6_000;
pub const FREE: u8 = 16;
/// From a refused `Shutdown` to the next one.
pub const RETRY: u64 = 100;
/// So many refusals in a row; after them only a use or a stop leads to a new one.
pub const REFUSALS: u8 = 3;
/// For every command outside AUTH, for every cancel, and for the locality. 2 s is the longest that
/// the PC Client profile 1.06 gives a TPM for a command that this kernel sends (table 22,
/// `TPM2_GetRandom`) and for a cancel (table 23, `TIMEOUT_B`); it names no time for
/// `Create`, `NV_Write` or `Shutdown`. The rest is for the start and the end within a tick.
pub const COMMAND: u64 = 210;
/// The longest that a power-off or a restart waits for the TPM.
pub const STOP: u64 = 300;
/// TPM_RC_CANCELED: no answer to the command itself.
const CANCELED: u32 = 0x909;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Wait,
    /// `Shutdown` was the last command.
    Orderly,
    /// A wrong secret may not be counted yet; there is nothing to wait for.
    Withheld,
    /// The TPM did not get that far in time. The power goes anyway.
    Late,
}

pub struct Orderly {
    /// The first tick for `Shutdown`; None: it was the last command.
    due: Option<u64>,
    refusals: u8,
    /// `Shutdown` commands since the start, also the refused ones.
    sent: u8,
    /// A failed attempt may exist only in the memory of the TPM.
    withheld: bool,
    /// The machine is going down: the first tick that no longer waits.
    stop: Option<u64>,
}

impl Orderly {
    /// The firmware and the loader have used the TPM.
    pub const fn new() -> Self {
        Self {
            due: Some(0),
            refusals: 0,
            sent: 0,
            withheld: false,
            stop: None,
        }
    }

    /// Another command than `Shutdown` is on its way or was just answered.
    pub fn used(&mut self, now: u64) {
        let rest = if self.sent < FREE { IDLE } else { SPARING };
        self.due = Some(now.saturating_add(rest));
        self.refusals = 0;
    }

    /// The TPM refused a command of `op` with this code. None: no usable
    /// answer, so the TPM may have counted an attempt; only `Unseal` uses a key
    /// that counts them. An unknown operation is treated as `Unseal`.
    pub fn failed(&mut self, op: Option<Op>, code: Option<u32>) {
        self.withheld |= match code {
            None | Some(CANCELED) => op.is_none_or(|op| op == Op::Unseal),
            Some(code) => refusal(code) == Refusal::AuthFail,
        };
    }

    /// An operation of AUTH succeeded. Only `Unseal` uses the key that counts
    /// attempts, and the TPM writes an open count before it checks that key.
    pub fn succeeded(&mut self, op: Op) {
        self.withheld &= op != Op::Unseal;
    }

    pub fn withheld(&self) -> bool {
        self.withheld
    }

    /// Ask only when no operation waits and the locality is free.
    pub fn due(&self, now: u64) -> bool {
        !self.withheld
            && self
                .due
                .is_some_and(|due| self.stop.is_some() || now >= due)
    }

    pub fn accepted(&mut self) {
        self.sent = self.sent.saturating_add(1);
        self.due = None;
    }

    /// The TPM answered with an error or was too slow; it stays in use.
    pub fn refused(&mut self, now: u64) {
        self.sent = self.sent.saturating_add(1);
        self.refusals = self.refusals.saturating_add(1);
        self.due = Some(if self.refusals < REFUSALS {
            now.saturating_add(RETRY)
        } else {
            u64::MAX
        });
    }

    /// Before the power goes. The limit runs from the first call. `ready`: no
    /// command runs, no record is being written and the locality is free.
    pub fn stop(&mut self, now: u64, ready: bool) -> Stop {
        let limit = *self.stop.get_or_insert(now.saturating_add(STOP));
        if self.withheld && ready {
            Stop::Withheld
        } else if self.due.is_none() && !self.withheld {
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
        assert_eq!(orderly.stop(now, true), Stop::Wait);
        assert!(orderly.due(now), "a stop tries again");
    }

    #[test]
    fn a_stop_does_not_rest_and_does_not_wait_for_ever() {
        let mut orderly = Orderly::new();
        orderly.used(50);
        assert_eq!(orderly.stop(50, true), Stop::Wait);
        assert!(orderly.due(50));
        assert_eq!(orderly.stop(50 + STOP - 1, true), Stop::Wait);
        assert_eq!(orderly.stop(50 + STOP, true), Stop::Late);
        orderly.accepted();
        assert_eq!(orderly.stop(50 + STOP, true), Stop::Orderly);

        let mut orderly = Orderly::new();
        orderly.accepted();
        assert_eq!(orderly.stop(9, true), Stop::Orderly, "nothing to wait for");
    }

    const WRONG: Option<u32> = Some(0x98e);

    /// A TPM at rest, long after the end of an operation.
    fn rests(orderly: &mut Orderly) -> bool {
        orderly.used(1_000);
        orderly.due(1_000 + SPARING)
    }

    #[test]
    fn a_wrong_secret_holds_the_command_back() {
        for code in [WRONG, Some(0x08e), Some(CANCELED), None] {
            let mut orderly = Orderly::new();
            orderly.failed(Some(Op::Unseal), code);
            assert!(orderly.withheld());
            assert!(!rests(&mut orderly), "{code:x?}");
            assert_eq!(orderly.stop(1_000, true), Stop::Withheld, "{code:x?}");
            assert!(!orderly.due(1_000 + STOP), "not at the stop either");
        }
        // Only `Unseal` can have an attempt that nobody reported.
        for op in (1..=9).filter_map(Op::from_raw) {
            for code in [Some(CANCELED), None] {
                let mut orderly = Orderly::new();
                orderly.failed(Some(op), code);
                assert_eq!(orderly.withheld(), op == Op::Unseal, "{op:?} {code:x?}");
            }
            let mut orderly = Orderly::new();
            orderly.failed(Some(op), WRONG);
            assert!(orderly.withheld(), "{op:?}");
        }
        // TPM_RC_LOCKOUT, _RETRY, _BAD_AUTH (no attempt) and _POLICY_FAIL.
        for code in [0x921, 0x922, 0x9a2, 0x99d] {
            let mut orderly = Orderly::new();
            orderly.failed(Some(Op::Unseal), Some(code));
            assert!(rests(&mut orderly), "{code:x}");
        }
    }

    #[test]
    fn a_wrong_secret_does_not_cut_a_running_command() {
        for used in [false, true] {
            let mut orderly = Orderly::new();
            if used {
                orderly.used(0);
            } else {
                orderly.accepted();
            }
            orderly.failed(Some(Op::Unseal), WRONG);
            assert_eq!(orderly.stop(5, false), Stop::Wait);
            assert_eq!(orderly.stop(5 + STOP - 1, false), Stop::Wait);
            assert_eq!(orderly.stop(5 + STOP - 1, true), Stop::Withheld);
            assert_eq!(orderly.stop(5 + STOP, false), Stop::Late);
        }
    }

    #[test]
    fn only_a_later_unseal_releases_the_command() {
        for code in [WRONG, None] {
            let mut orderly = Orderly::new();
            orderly.failed(Some(Op::Unseal), code);
            for op in (1..=9).filter_map(Op::from_raw) {
                if op != Op::Unseal {
                    orderly.succeeded(op);
                    assert!(!rests(&mut orderly), "{op:?}");
                }
            }
            orderly.failed(Some(Op::Unseal), Some(0x922));
            assert!(!rests(&mut orderly), "another refusal proves nothing");
            orderly.succeeded(Op::Unseal);
            assert!(rests(&mut orderly));
            assert_eq!(orderly.stop(1_000, true), Stop::Wait);
            orderly.accepted();
            assert_eq!(orderly.stop(1_000, true), Stop::Orderly);
            orderly.failed(Some(Op::Unseal), code);
            assert_eq!(orderly.stop(1_000, true), Stop::Withheld);
        }
    }

    #[test]
    fn many_commands_in_one_start_make_the_rest_longer() {
        for refused in [false, true] {
            let mut orderly = Orderly::new();
            for _ in 0..FREE {
                orderly.used(0);
                assert!(orderly.due(IDLE));
                if refused {
                    orderly.refused(0);
                } else {
                    orderly.accepted();
                }
            }
            orderly.used(0);
            assert!(!orderly.due(SPARING - 1));
            assert!(orderly.due(SPARING));
            assert_eq!(orderly.stop(1, true), Stop::Wait);
            assert!(orderly.due(1), "a stop does not rest");
        }
    }
}
