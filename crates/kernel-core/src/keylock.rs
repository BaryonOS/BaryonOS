//! B01-LOCK (ADR-KEYRING-LOCK-20261126): the F1 erasure predicate, pure so the
//! host tests it. The kernel's `keylock::erased()` fills it from its counters.

/// Kernel state at the moment of the question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Erasure {
    /// LOCKED latched: the teardown ran and the exit-path scrub read back zero.
    pub locked: bool,
    /// Whole-stack scrubs that were requested: one for each LOCK, and one for each
    /// opening of the key users (Gate 2).
    pub requested: u64,
    /// Whole-stack scrubs that `m3_restore` completed.
    pub scrubs: u64,
    /// Scrubs that read back a non-zero word.
    pub residue: u64,
    /// A scrub was requested and has not run yet.
    pub scrub_pending: bool,
    /// The entropy broker holds no pending or answered bytes; its delivery
    /// buffer is wiped once a request is delivered.
    pub broker_quiet: bool,
}

/// F1 counts as proven only after the stack and buffer erasure actually
/// completed (project-owner decision of 26 November 2026).
pub const fn erased(e: Erasure) -> bool {
    e.locked
        && e.requested >= 1
        && !e.scrub_pending
        && e.scrubs >= e.requested
        && e.residue == 0
        && e.broker_quiet
}

/// Kernel state that decides whether an app may start behind a sign-in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Session {
    /// The lock epoch in which the last session was opened; 0 before the first one.
    pub opened: u64,
    pub epoch: u64,
    /// That session was not locked or retired since.
    pub active: bool,
    /// Init asked for a LOCK that is not complete.
    pub lock_waits: bool,
    /// The sign-in service has not ended. A new one starts only after a LOCK.
    pub service: bool,
}

/// Whether somebody is signed in now and no lock is under way.
pub fn signed_in(s: Session) -> bool {
    s.opened != 0 && s.opened == s.epoch && s.active && !s.lock_waits && s.service
}

#[cfg(test)]
mod tests {
    use super::*;

    const DONE: Erasure = Erasure {
        locked: true,
        requested: 1,
        scrubs: 1,
        residue: 0,
        scrub_pending: false,
        broker_quiet: true,
    };

    #[test]
    fn erased_needs_every_condition() {
        assert!(erased(DONE));
        // Each LOCK needs its own scrub, also the one of a later instance.
        assert!(erased(Erasure {
            requested: 2,
            scrubs: 2,
            ..DONE
        }));
        for missing in [
            Erasure {
                locked: false,
                ..DONE
            },
            Erasure {
                requested: 0,
                ..DONE
            },
            Erasure { scrubs: 0, ..DONE },
            Erasure { residue: 1, ..DONE },
            Erasure {
                scrub_pending: true,
                ..DONE
            },
            Erasure {
                broker_quiet: false,
                ..DONE
            },
            Erasure {
                requested: 2,
                ..DONE
            },
        ] {
            assert!(!erased(missing), "{missing:?}");
        }
    }

    #[test]
    fn an_app_starts_only_while_somebody_is_signed_in() {
        const OPEN: Session = Session {
            opened: 3,
            epoch: 3,
            active: true,
            lock_waits: false,
            service: true,
        };
        assert!(signed_in(OPEN));
        // The next sign-in, after a lock.
        assert!(signed_in(Session {
            opened: 4,
            epoch: 4,
            ..OPEN
        }));
        for (state, refused) in [
            ("no account yet", Session { opened: 0, ..OPEN }),
            (
                "no epoch",
                Session {
                    opened: 0,
                    epoch: 0,
                    ..OPEN
                },
            ),
            ("locked, or signing in again", Session { epoch: 4, ..OPEN }),
            (
                "a lock is asked for, or a session opened during it",
                Session {
                    lock_waits: true,
                    ..OPEN
                },
            ),
            (
                "session locked or retired before the lock is complete",
                Session {
                    active: false,
                    ..OPEN
                },
            ),
            (
                "the sign-in service ended",
                Session {
                    service: false,
                    ..OPEN
                },
            ),
        ] {
            assert!(!signed_in(refused), "{state}");
        }
    }
}
