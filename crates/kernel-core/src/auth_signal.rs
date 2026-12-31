//! H05-T5f (issue #564; B c7553774560, K c7553926731 and c7581384748): the
//! kernel-only authentication latches behind syscall
//! `0x93 AUTH_SIGNAL(kind, session_epoch)`, pure so the host tests it.
//!
//! Authority comes only from the kernel's launch record of the AUTH role
//! ([`auth_slot`]) and the Key Service (slot 1), never from an argument.
//! Each latch is one-shot per lock epoch and unreadable by processes.
//! Pending signals expire on scheduler ticks and are discarded when their
//! principal retires. LOCK clears both latches. After both gates succeed,
//! neither consumed signal can be reused before LOCK. T5f-1 consumes the E1
//! ("authenticated") latch; T5f-2 needs the E2 ("UNLOCK READY") latch and a
//! T5f-1 already consumed in the same epoch. Every gate refusal is
//! [`NOT_AUTHENTICATED`] and changes nothing.

/// T5f refusal: no valid authentication signal. The one shared definition for
/// the kernel, H and auth-core; no per-site literals.
pub const NOT_AUTHENTICATED: i64 = -28;
/// Malformed call (unknown kind, wrong epoch or a non-zero unused argument).
pub const INVALID: i64 = -22;
/// Any 0x93 kind from a caller that is not that kind's principal (K review
/// c7582124142 (2)); [`NOT_AUTHENTICATED`] is reserved for the gates.
pub const NOT_PRINCIPAL: i64 = -1;
/// Epoch ceiling: QUERY returns the epoch as `i64`, so it never passes
/// `i64::MAX`. At the ceiling E1/E2 fail closed with [`INVALID`].
pub const EPOCH_CEILING: u64 = i64::MAX as u64;
/// The fixed window-session roles occupy slots 0..FIXED_ROLES (K slot map,
/// #614 c7581743490).
pub const FIXED_ROLES: usize = 8;
/// AUTH role slot: after the fixed roles and, when the profile has it, the
/// resident network service. This is the minimum slot. Profiles with other
/// roles must reserve those slots too before assigning AUTH.
pub const fn auth_slot(with_net: bool) -> usize {
    FIXED_ROLES + with_net as usize
}
/// Key Service slot (KEY), unchanged.
pub const KEY_SLOT: usize = 1;
/// `kind` values of 0x93.
pub const QUERY: u64 = 0;
pub const E1: u64 = 1;
pub const E2: u64 = 2;
/// 60 s at the 100 Hz PIT scheduler tick (divisor 11932).
pub const EXPIRY_TICKS: u64 = 6000;

/// The calling process as the kernel sees it: its slot, its kernel-issued pid
/// and whether its status is Ready or Running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caller {
    pub slot: usize,
    pub pid: u64,
    pub live: bool,
}

/// One AUTH instance in one lock epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Holder {
    pub pid: u64,
    pub epoch: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Latch {
    Empty,
    Set {
        at: u64,
    },
    /// Consumed by its gate; stays until the epoch changes, so no second
    /// consume in the same epoch is possible.
    Consumed,
}

impl Latch {
    fn valid(self, now: u64) -> bool {
        matches!(self, Latch::Set { at } if now.saturating_sub(at) < EXPIRY_TICKS)
    }
    /// Exit/restart of the setting principal: an unconsumed latch is gone.
    fn drop_unconsumed(&mut self) {
        if matches!(self, Latch::Set { .. }) {
            *self = Latch::Empty;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuthSignal {
    /// AUTH role slot of this profile, fixed at construction.
    auth_slot: usize,
    epoch: u64,
    /// Launch-recorded pids of AUTH (index 0) and KEY (index 1).
    principals: [Option<u64>; 2],
    e1: Latch,
    e2: Latch,
}

impl AuthSignal {
    pub const fn new(auth_slot: usize) -> Self {
        Self {
            auth_slot,
            epoch: 1,
            principals: [None, None],
            e1: Latch::Empty,
            e2: Latch::Empty,
        }
    }

    /// The lock epoch, also while there is no AUTH instance.
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    fn index(&self, slot: usize) -> Option<usize> {
        if slot == self.auth_slot {
            Some(0)
        } else if slot == KEY_SLOT {
            Some(1)
        } else {
            None
        }
    }

    fn is(&self, slot: usize, c: Caller) -> bool {
        c.slot == slot && c.live && self.index(slot).and_then(|i| self.principals[i]) == Some(c.pid)
    }

    /// The bound AUTH instance; none at [`EPOCH_CEILING`], where LOCK no
    /// longer moves the epoch.
    pub fn holder(&self) -> Option<Holder> {
        self.principals[0]
            .filter(|_| self.epoch < EPOCH_CEILING)
            .map(|pid| Holder {
                pid,
                epoch: self.epoch,
            })
    }

    /// [`Self::holder`] if `c` is that instance.
    pub fn held_by(&self, c: Caller) -> Option<Holder> {
        self.holder().filter(|_| self.is(self.auth_slot, c))
    }

    /// Kernel launch path: binds the role of `slot` to this fresh pid. A new
    /// instance never inherits an unconsumed latch. A relaunch over a still
    /// bound principal first retires it (K delta review c7582429000 R1), so a
    /// partially consumed chain is revoked. A completed chain remains spent
    /// until LOCK, including across a direct replacement.
    pub fn launched(&mut self, slot: usize, pid: u64) -> bool {
        let mut revoke = false;
        if let Some(i) = self.index(slot) {
            if self.principals[i].is_some() {
                revoke = self.retired(slot);
            }
            self.principals[i] = Some(pid);
            self.retire_latch(slot);
        }
        revoke
    }

    /// Kernel teardown path (exit, fault, kill, restart): unbinds the role and
    /// drops its unconsumed latch. An AUTH retire between T5f-1 and T5f-2 acts
    /// as LOCK (K review c7582124142 (1)) and returns `true`, so the caller
    /// revokes the post-wake read-only grant in the same KERNEL hold.
    pub fn retired(&mut self, slot: usize) -> bool {
        if let Some(i) = self.index(slot) {
            self.principals[i] = None;
            if slot == self.auth_slot && self.e1 == Latch::Consumed && self.e2 != Latch::Consumed {
                self.lock();
                return true;
            }
            self.retire_latch(slot);
        }
        false
    }

    fn retire_latch(&mut self, slot: usize) {
        if slot == self.auth_slot {
            self.e1.drop_unconsumed();
        }
        // Neither principal can carry pending readiness into a new instance.
        self.e2.drop_unconsumed();
    }

    /// The 0x92 LOCK path, after a granted LOCK: epoch + 1 (held at
    /// [`EPOCH_CEILING`]), every latch gone.
    pub fn lock(&mut self) {
        self.epoch = self.epoch.saturating_add(1).min(EPOCH_CEILING);
        self.e1 = Latch::Empty;
        self.e2 = Latch::Empty;
    }

    /// Syscall 0x93 AUTH_SIGNAL(kind, session_epoch, 0, 0, 0, 0).
    pub fn signal(&mut self, c: Caller, a: [u64; 6], now: u64) -> i64 {
        let kind = a[0];
        let unused = if kind == QUERY { &a[1..] } else { &a[2..] };
        if kind > E2 || unused.iter().any(|value| *value != 0) {
            return INVALID;
        }
        let principal = match kind {
            QUERY => self.is(self.auth_slot, c) || self.is(KEY_SLOT, c),
            E1 => self.is(self.auth_slot, c),
            _ => self.is(KEY_SLOT, c),
        };
        // Authority before the epoch compare: a non-principal learns nothing
        // about the epoch from the return value.
        match (kind, principal) {
            (QUERY, true) => return self.epoch as i64,
            (QUERY, false) => return NOT_PRINCIPAL,
            (_, false) => return NOT_PRINCIPAL,
            _ => {}
        }
        if a[1] != self.epoch || self.epoch >= EPOCH_CEILING {
            return INVALID;
        }
        // A further E1 after T5f-1 consumed it is an AUTH-side state error
        // (B decision c7582455688): -22, no state change.
        if kind == E1 && self.e1 == Latch::Consumed {
            return INVALID;
        }
        let latch = if kind == E1 {
            &mut self.e1
        } else {
            &mut self.e2
        };
        // An empty or expired latch (re)arms; a valid pending one (or a consumed
        // E2) stays as it is (no expiry refresh, no second consume) and the
        // return is 0 (K review c7582124142 (a)).
        if *latch == Latch::Empty || matches!(*latch, Latch::Set { .. } if !latch.valid(now)) {
            *latch = Latch::Set { at: now };
        }
        0
    }

    /// T5f-1 gate (the start of a Key Service for an unlock): consumes a valid,
    /// unexpired E1 latch. `epoch` is the one that the caller acts for. An old one
    /// must not use up the signal of a newer sign-in.
    pub fn t5f1(&mut self, epoch: u64, now: u64) -> i64 {
        if epoch != self.epoch || !self.e1.valid(now) {
            return NOT_AUTHENTICATED;
        }
        self.e1 = Latch::Consumed;
        // O8: only UNLOCK READY sent after this grant can complete T5f-2.
        self.e2.drop_unconsumed();
        0
    }

    /// T5f-2 gate (the users of keys): a valid E2 latch and a T5f-1 consumed in this
    /// epoch, which must be the one that the caller acts for.
    pub fn t5f2(&mut self, epoch: u64, now: u64) -> i64 {
        if epoch != self.epoch || self.e1 != Latch::Consumed || !self.e2.valid(now) {
            return NOT_AUTHENTICATED;
        }
        self.e2 = Latch::Consumed;
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AUTH_SLOT: usize = auth_slot(false);
    const AUTH_PID: u64 = 40;
    const KEY_PID: u64 = 2;
    const AUTH: Caller = Caller {
        slot: AUTH_SLOT,
        pid: AUTH_PID,
        live: true,
    };
    const KEY: Caller = Caller {
        slot: KEY_SLOT,
        pid: KEY_PID,
        live: true,
    };

    fn booted() -> AuthSignal {
        let mut s = AuthSignal::new(AUTH_SLOT);
        s.launched(KEY_SLOT, KEY_PID);
        s.launched(AUTH_SLOT, AUTH_PID);
        s
    }
    fn call(kind: u64, epoch: u64) -> [u64; 6] {
        [kind, epoch, 0, 0, 0, 0]
    }
    /// The full chain from `s` at tick `now`; asserts each step.
    fn chain(s: &mut AuthSignal, now: u64) {
        let epoch = s.signal(AUTH, call(QUERY, 0), now) as u64;
        assert_eq!(s.signal(AUTH, call(E1, epoch), now), 0);
        assert_eq!(s.t5f1(s.epoch, now), 0);
        assert_eq!(s.signal(KEY, call(E2, epoch), now), 0);
        assert_eq!(s.t5f2(s.epoch, now), 0);
    }

    #[test]
    fn happy_path_e1_t5f1_e2_t5f2() {
        let mut s = booted();
        assert_eq!(s.signal(AUTH, call(QUERY, 0), 0), 1);
        assert_eq!(s.signal(KEY, call(QUERY, 0), 0), 1);
        chain(&mut s, 5);
    }

    #[test]
    fn n1_e1_and_t5f1_from_a_non_auth_principal() {
        let mut s = booted();
        let before = s;
        let others = [
            KEY,
            Caller {
                slot: 0,
                pid: 1,
                live: true,
            },
            Caller {
                slot: 2,
                pid: 3,
                live: true,
            },
            // Right slot, stale or forged pid; or right pid, not live.
            Caller {
                pid: AUTH_PID + 1,
                ..AUTH
            },
            Caller { slot: 3, ..AUTH },
            Caller {
                live: false,
                ..AUTH
            },
        ];
        for c in others {
            // Epoch value does not change the answer (no epoch oracle).
            for epoch in [0, 1, 2] {
                assert_eq!(s.signal(c, call(E1, epoch), 0), NOT_PRINCIPAL);
            }
            assert_eq!(s, before);
        }
        assert_eq!(s.t5f1(s.epoch, 0), NOT_AUTHENTICATED);
        assert_eq!(s, before);
        // AUTH cannot set UNLOCK READY either.
        assert_eq!(s.signal(AUTH, call(E2, 1), 0), NOT_PRINCIPAL);
        assert_eq!(s, before);
    }

    #[test]
    fn n2_wrong_or_stale_epoch() {
        let mut s = booted();
        s.lock();
        let before = s;
        for epoch in [0, 1, 3, u64::MAX] {
            assert_eq!(s.signal(AUTH, call(E1, epoch), 0), INVALID);
            assert_eq!(s.signal(KEY, call(E2, epoch), 0), INVALID);
        }
        assert_eq!(s, before);
        assert_eq!(s.t5f1(s.epoch, 0), NOT_AUTHENTICATED);
        assert_eq!(s, before);
        // A latch set in epoch 1 never serves epoch 2.
        let mut s = booted();
        assert_eq!(s.signal(AUTH, call(E1, 1), 0), 0);
        s.lock();
        assert_eq!(s.t5f1(s.epoch, 0), NOT_AUTHENTICATED);
    }

    #[test]
    fn n3_double_consume() {
        let mut s = booted();
        assert_eq!(s.signal(AUTH, call(E1, 1), 0), 0);
        assert_eq!(s.t5f1(s.epoch, 0), 0);
        let after = s;
        assert_eq!(s.t5f1(s.epoch, 0), NOT_AUTHENTICATED);
        // A further E1 after the consume is -22 and changes nothing (B c7582455688).
        assert_eq!(s.signal(AUTH, call(E1, 1), 0), INVALID);
        assert_eq!(s, after);
        assert_eq!(s.signal(AUTH, call(QUERY, 0), 0), 1);
        assert_eq!(s.t5f1(s.epoch, 0), NOT_AUTHENTICATED);
        // T5f-2 likewise.
        assert_eq!(s.signal(KEY, call(E2, 1), 0), 0);
        assert_eq!(s.t5f2(s.epoch, 0), 0);
        let done = s;
        assert_eq!(s.t5f2(s.epoch, 0), NOT_AUTHENTICATED);
        assert_eq!(s, done);
        // A fresh principal cannot re-arm a completed chain in the same epoch.
        let next = Caller {
            pid: AUTH_PID + 1,
            ..AUTH
        };
        for retire_first in [false, true] {
            let mut s = done;
            if retire_first {
                assert!(!s.retired(AUTH_SLOT));
            }
            assert!(!s.launched(AUTH_SLOT, next.pid));
            let spent = s;
            assert_eq!(s.signal(next, call(QUERY, 0), 0), 1);
            assert_eq!(s.signal(KEY, call(QUERY, 0), 0), 1);
            assert_eq!(s.signal(next, call(E1, 1), 0), INVALID);
            assert_eq!(s.t5f1(s.epoch, 0), NOT_AUTHENTICATED);
            assert_eq!(s.t5f2(s.epoch, 0), NOT_AUTHENTICATED);
            assert_eq!(s, spent);

            s.lock();
            assert_eq!(s.signal(next, call(QUERY, 0), 0), 2);
            assert_eq!(s.signal(next, call(E1, 2), 0), 0);
            assert_eq!(s.t5f1(s.epoch, 0), 0);
            assert_eq!(s.signal(KEY, call(E2, 2), 0), 0);
            assert_eq!(s.t5f2(s.epoch, 0), 0);
        }
    }

    #[test]
    fn auth_retire_between_t5f1_and_t5f2_acts_as_lock() {
        let mut s = booted();
        assert_eq!(s.signal(AUTH, call(E1, 1), 0), 0);
        assert_eq!(s.t5f1(s.epoch, 0), 0);
        assert_eq!(s.signal(KEY, call(E2, 1), 0), 0);
        assert!(
            s.retired(AUTH_SLOT),
            "the caller must revoke the T5f-1 grant"
        );
        assert_eq!(s.t5f2(s.epoch, 0), NOT_AUTHENTICATED);
        assert_eq!(s.signal(KEY, call(QUERY, 0), 0), 2);
        // The consumed epoch is gone: the fresh AUTH instance runs a new chain.
        s.launched(AUTH_SLOT, AUTH_PID + 1);
        let fresh = Caller {
            pid: AUTH_PID + 1,
            ..AUTH
        };
        assert_eq!(s.signal(fresh, call(E1, 1), 0), INVALID);
        assert_eq!(s.signal(fresh, call(E1, 2), 0), 0);
        assert_eq!(s.t5f1(s.epoch, 0), 0);
        assert_eq!(s.signal(KEY, call(E2, 2), 0), 0);
        assert_eq!(s.t5f2(s.epoch, 0), 0);
        // Before T5f-1 or for KEY, a retire is no lock.
        let mut s = booted();
        assert_eq!(s.signal(AUTH, call(E1, 1), 0), 0);
        assert!(!s.retired(AUTH_SLOT));
        assert!(!s.retired(KEY_SLOT));
        assert_eq!(s.epoch, 1);
    }

    #[test]
    fn auth_relaunch_without_retire_fails_closed() {
        let mut s = booted();
        assert_eq!(s.signal(AUTH, call(E1, 1), 0), 0);
        assert_eq!(s.t5f1(s.epoch, 0), 0);
        assert_eq!(s.signal(KEY, call(E2, 1), 0), 0);
        // Restart in place: no `retired` seen before the new launch.
        assert!(s.launched(AUTH_SLOT, AUTH_PID + 1));
        assert_eq!(s.t5f2(s.epoch, 0), NOT_AUTHENTICATED);
        assert_eq!(s.signal(KEY, call(QUERY, 0), 0), 2);
        // A first launch or a KEY relaunch is no lock.
        let mut s = booted();
        assert!(!s.launched(KEY_SLOT, KEY_PID + 1));
        assert_eq!(s.signal(AUTH, call(QUERY, 0), 0), 1);
    }

    #[test]
    fn expired_latch_rearms_but_a_valid_one_does_not_refresh() {
        let mut s = booted();
        assert_eq!(s.signal(AUTH, call(E1, 1), 0), 0);
        assert_eq!(s.signal(KEY, call(E2, 1), 0), 0);
        let late = EXPIRY_TICKS + 10;
        assert_eq!(s.t5f1(s.epoch, late), NOT_AUTHENTICATED);
        assert_eq!(s.signal(AUTH, call(E1, 1), late), 0);
        assert_eq!(s.t5f1(s.epoch, late + 1), 0);
        assert_eq!(s.t5f2(s.epoch, late + 1), NOT_AUTHENTICATED);
        assert_eq!(s.signal(KEY, call(E2, 1), late), 0);
        assert_eq!(s.t5f2(s.epoch, late + 1), 0);
    }

    #[test]
    fn epoch_ceiling_fails_closed() {
        let mut s = booted();
        s.epoch = EPOCH_CEILING - 1;
        s.lock();
        assert_eq!(s.epoch, EPOCH_CEILING);
        s.lock();
        assert_eq!(s.epoch, EPOCH_CEILING, "LOCK holds at the ceiling");
        assert_eq!((s.holder(), s.held_by(AUTH)), (None, None));
        assert_eq!(s.signal(AUTH, call(QUERY, 0), 0), i64::MAX);
        let before = s;
        assert_eq!(s.signal(AUTH, call(E1, EPOCH_CEILING), 0), INVALID);
        assert_eq!(s.signal(KEY, call(E2, EPOCH_CEILING), 0), INVALID);
        assert_eq!(s, before);
        assert_eq!(s.t5f1(s.epoch, 0), NOT_AUTHENTICATED);
    }

    #[test]
    fn repeated_e1_before_consume_changes_nothing() {
        let mut s = booted();
        assert_eq!(s.signal(AUTH, call(E1, 1), 10), 0);
        let first = s;
        assert_eq!(s.signal(AUTH, call(E1, 1), 5000), 0);
        assert_eq!(s, first, "a repeat must not refresh the expiry");
    }

    #[test]
    fn n4_latch_after_lock() {
        let mut s = booted();
        assert_eq!(s.signal(AUTH, call(E1, 1), 0), 0);
        assert_eq!(s.signal(KEY, call(E2, 1), 0), 0);
        s.lock();
        let before = s;
        assert_eq!(s.t5f1(s.epoch, 0), NOT_AUTHENTICATED);
        assert_eq!(s.t5f2(s.epoch, 0), NOT_AUTHENTICATED);
        assert_eq!(s, before);
        // After T5f-1, LOCK also forgets the consumed step.
        let mut s = booted();
        assert_eq!(s.signal(AUTH, call(E1, 1), 0), 0);
        assert_eq!(s.t5f1(s.epoch, 0), 0);
        s.lock();
        assert_eq!(s.signal(KEY, call(E2, 2), 0), 0);
        assert_eq!(s.t5f2(s.epoch, 0), NOT_AUTHENTICATED);
        // The new epoch works end to end.
        assert_eq!(s.signal(AUTH, call(QUERY, 0), 0), 2);
        let mut s = booted();
        s.lock();
        chain(&mut s, 0);
    }

    #[test]
    fn n5_latch_after_auth_exit_or_restart() {
        let mut s = booted();
        assert_eq!(s.signal(AUTH, call(E1, 1), 0), 0);
        s.retired(AUTH_SLOT);
        let before = s;
        assert_eq!(s.t5f1(s.epoch, 0), NOT_AUTHENTICATED);
        // The dead instance's pid no longer counts, even with the right slot.
        assert_eq!(s.signal(AUTH, call(E1, 1), 0), NOT_PRINCIPAL);
        assert_eq!(s.signal(AUTH, call(QUERY, 0), 0), NOT_PRINCIPAL);
        assert_eq!(s, before);
        // Restart in place (launch without a seen exit) drops the latch too.
        let mut s = booted();
        assert_eq!(s.signal(AUTH, call(E1, 1), 0), 0);
        s.launched(AUTH_SLOT, AUTH_PID + 1);
        assert_eq!(s.t5f1(s.epoch, 0), NOT_AUTHENTICATED);
        assert_eq!(s.signal(AUTH, call(E1, 1), 0), NOT_PRINCIPAL);
        // Key Service exit drops UNLOCK READY the same way.
        let mut s = booted();
        assert_eq!(s.signal(AUTH, call(E1, 1), 0), 0);
        assert_eq!(s.t5f1(s.epoch, 0), 0);
        assert_eq!(s.signal(KEY, call(E2, 1), 0), 0);
        s.retired(KEY_SLOT);
        assert_eq!(s.t5f2(s.epoch, 0), NOT_AUTHENTICATED);
    }

    #[test]
    fn n6_t5f2_without_t5f1() {
        let mut s = booted();
        assert_eq!(s.signal(KEY, call(E2, 1), 0), 0);
        let before = s;
        assert_eq!(s.t5f2(s.epoch, 0), NOT_AUTHENTICATED);
        assert_eq!(s, before);
        // An E1 that is set but not consumed is not enough.
        assert_eq!(s.signal(AUTH, call(E1, 1), 0), 0);
        let before = s;
        assert_eq!(s.t5f2(s.epoch, 0), NOT_AUTHENTICATED);
        assert_eq!(s, before);
    }

    #[test]
    fn early_unlock_ready_cannot_complete_a_later_first_gate() {
        for restart in [false, true] {
            let mut s = booted();
            assert_eq!(s.signal(KEY, call(E2, 1), 0), 0);
            let mut caller = AUTH;
            if restart {
                s.retired(AUTH_SLOT);
                caller.pid += 1;
                s.launched(AUTH_SLOT, caller.pid);
            }
            assert_eq!(s.signal(caller, call(E1, 1), 1), 0);
            assert_eq!(s.t5f1(s.epoch, 1), 0);
            assert_eq!(s.t5f2(s.epoch, 1), NOT_AUTHENTICATED);
            assert_eq!(s.signal(KEY, call(E2, 1), 2), 0);
            assert_eq!(s.t5f2(s.epoch, 2), 0);
        }
    }

    #[test]
    fn n7_t5f2_without_unlock_ready() {
        let mut s = booted();
        assert_eq!(s.signal(AUTH, call(E1, 1), 0), 0);
        assert_eq!(s.t5f1(s.epoch, 0), 0);
        let before = s;
        assert_eq!(s.t5f2(s.epoch, 0), NOT_AUTHENTICATED);
        assert_eq!(s, before);
    }

    #[test]
    fn expiry_at_exactly_the_tick_bound() {
        let mut s = booted();
        assert_eq!(s.signal(AUTH, call(E1, 1), 100), 0);
        let mut late = s;
        assert_eq!(late.t5f1(late.epoch, 100 + EXPIRY_TICKS), NOT_AUTHENTICATED);
        assert_eq!(late, s);
        assert_eq!(s.t5f1(s.epoch, 100 + EXPIRY_TICKS - 1), 0);
        assert_eq!(s.signal(KEY, call(E2, 1), 200), 0);
        let mut late = s;
        assert_eq!(late.t5f2(late.epoch, 200 + EXPIRY_TICKS), NOT_AUTHENTICATED);
        assert_eq!(late, s);
        assert_eq!(s.t5f2(s.epoch, 200 + EXPIRY_TICKS - 1), 0);
    }

    #[test]
    fn unknown_kind_and_unused_arguments_are_invalid() {
        let mut s = booted();
        let before = s;
        for c in [
            AUTH,
            KEY,
            Caller {
                slot: 5,
                pid: 9,
                live: true,
            },
        ] {
            for kind in [3, 4, u64::MAX] {
                assert_eq!(s.signal(c, call(kind, 1), 0), INVALID);
            }
            for i in 2..6 {
                for kind in [QUERY, E1, E2] {
                    let mut a = call(kind, if kind == QUERY { 0 } else { 1 });
                    a[i] = 1;
                    assert_eq!(s.signal(c, a, 0), INVALID);
                }
            }
            // The query takes no epoch argument either.
            assert_eq!(s.signal(c, call(QUERY, 1), 0), INVALID);
        }
        assert_eq!(s, before);
    }

    #[test]
    fn query_from_other_callers_is_refused() {
        let mut s = booted();
        let before = s;
        for c in [
            Caller {
                slot: 0,
                pid: 1,
                live: true,
            },
            Caller {
                slot: 2,
                pid: 3,
                live: true,
            },
            Caller { pid: 99, ..AUTH },
            Caller { live: false, ..KEY },
        ] {
            assert_eq!(s.signal(c, call(QUERY, 0), 0), NOT_PRINCIPAL);
        }
        assert_eq!(s, before);
        // Unlaunched roles have no principal at all.
        let mut empty = AuthSignal::new(AUTH_SLOT);
        assert_eq!(empty.signal(AUTH, call(QUERY, 0), 0), NOT_PRINCIPAL);
        assert_eq!(empty.signal(AUTH, call(E1, 1), 0), NOT_PRINCIPAL);
    }

    #[test]
    fn net_profile_moves_auth_after_the_network_service() {
        assert_eq!(auth_slot(false), 8);
        assert_eq!(auth_slot(true), 9);
        let net = auth_slot(true);
        let mut s = AuthSignal::new(net);
        // The network service in slot 8 is launched like any process; it never
        // becomes a principal, even with the pid the AUTH role later gets.
        s.launched(AUTH_SLOT, AUTH_PID);
        let at_net = Caller {
            slot: AUTH_SLOT,
            pid: AUTH_PID,
            live: true,
        };
        assert_eq!(s.signal(at_net, call(QUERY, 0), 0), NOT_PRINCIPAL);
        assert_eq!(s.signal(at_net, call(E1, 1), 0), NOT_PRINCIPAL);
        s.launched(net, AUTH_PID + 1);
        let auth = Caller {
            slot: net,
            pid: AUTH_PID + 1,
            live: true,
        };
        assert_eq!(s.signal(auth, call(QUERY, 0), 0), 1);
        assert_eq!(s.signal(auth, call(E1, 1), 5), 0);
        assert_eq!(s.t5f1(s.epoch, 6), 0);
    }

    #[test]
    fn a_gate_refuses_every_other_epoch_and_keeps_the_signal() {
        let mut s = booted();
        s.lock();
        let epoch = s.epoch;
        assert_eq!(s.signal(AUTH, call(E1, epoch), 0), 0);
        for other in [0, epoch - 1, epoch + 1, u64::MAX] {
            assert_eq!(s.t5f1(other, 0), NOT_AUTHENTICATED);
        }
        assert_eq!(s.t5f1(epoch, 0), 0);
        assert_eq!(s.signal(KEY, call(E2, epoch), 0), 0);
        for other in [0, epoch - 1, epoch + 1, u64::MAX] {
            assert_eq!(s.t5f2(other, 0), NOT_AUTHENTICATED);
        }
        assert_eq!(s.t5f2(epoch, 0), 0);
    }
}
