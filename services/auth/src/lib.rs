//! FR-S02 authentication service core (owner B; interface #564 c7552865463).
//!
//! Sans-IO: the ring-3 service loop feeds AUTH1 messages with the
//! kernel-stamped sender PID and the current tick, runs the returned [`Step`],
//! and reports its outcome. This core owns the O8 state machine
//! (auth → T5f-1 → UNLOCK → T5f-2), the per-boot rate limit and the secret
//! buffer. It holds no key material and verifies nothing itself: the
//! verifier/KDF comes from a maintained implementation chosen through the
//! keyring crypto-dependency process. There is no partial unlock.
//!
//! # Migrating verifier callbacks
//! Bind the new `verification` field of [`Step::Verify`] alongside `account`,
//! `method` and `secret`. Keep that handle with its verifier job. Replace
//! `service.verified(now, ok, ticket)` with
//! `service.verified(verification, now, ok, ticket)` and discard the result
//! if [`Service::verified`] returns `None`. AUTH1 messages are unchanged.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub mod protector;
pub mod wire;

use subtle::{Choice, ConstantTimeEq};
use wire::*;
use zeroize::Zeroize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Locked = 1,
    Verifying = 2,
    Authenticated = 3,
    Unlocking = 4,
    Unlocked = 5,
    Locking = 6,
    /// Terminal until reboot; the session stays locked.
    Unavailable = 7,
}

/// Failures per boot before UNAVAILABLE. Cross-boot lockout needs TPM
/// dictionary-attack protection (documented TEST limit until H's vTPM path).
pub const MAX_FAILURES: u32 = 32;
pub const MAX_DELAY_SECS: u64 = 300;
pub const TICKET_SECS: u64 = 30;

/// Failures 1-3 have no delay; failure n waits 2^(n-3) s, capped at 300 s.
pub fn delay_secs(failures: u32) -> u64 {
    if failures <= 3 {
        0
    } else {
        (1u64 << (failures - 3).min(9)).min(MAX_DELAY_SECS)
    }
}

/// The secret, copied once out of the receive buffer; wiped on drop.
pub struct Secret {
    bytes: [u8; MAX_SECRET],
    len: usize,
}

impl Secret {
    /// Parse bounds `secret.len()` to MAX_SECRET.
    fn copy(secret: &[u8]) -> Self {
        let mut copy = Self {
            bytes: [0; MAX_SECRET],
            len: secret.len(),
        };
        copy.bytes[..secret.len()].copy_from_slice(secret);
        copy
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.bytes.zeroize();
    }
}

/// Return this handle to the same live AUTH service with the verifier result.
/// It never crosses AUTH1. The surface may reuse a PID and request ID.
/// Drain outstanding callbacks before replacing the service instance.
pub struct Verification(u64);

pub enum Step {
    /// The sender is not the bound surface: no reply; the caller counts it.
    Drop,
    Reply([u8; SIZE]),
    /// Run the verifier with equivalent work for unknown accounts, then
    /// call [`Service::verified`].
    Verify {
        verification: Verification,
        account: u64,
        method: Method,
        secret: Secret,
    },
    /// Run auth signal → T5f-1 → KEY1 SUPPLY_SECRET to a fresh Key Service →
    /// T5f-2, then call [`Service::unlocked`].
    Unlock,
    /// Ask init for 0x92 LOCK, then call [`Service::lock_done`].
    Lock,
    /// FR-S01: create the profile and its wrapped key in one atomic commit
    /// (nothing partial on exit, cancel or power loss), then call
    /// [`Service::enrolled`].
    Enrol {
        name: Name,
        secret: Secret,
    },
}

/// Display name, 1..=32 UTF-8 bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Name {
    bytes: [u8; MAX_NAME],
    len: u8,
}

impl Name {
    pub fn new(name: &[u8]) -> Option<Self> {
        if name.is_empty() || name.len() > MAX_NAME || core::str::from_utf8(name).is_err() {
            return None;
        }
        let mut bytes = [0u8; MAX_NAME];
        bytes[..name.len()].copy_from_slice(name);
        Some(Self {
            bytes,
            len: name.len() as u8,
        })
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..usize::from(self.len)]
    }
}

pub struct Service {
    state: State,
    test_secret: bool,
    keys_live: bool,
    hz: u64,
    surface: u32,
    failures: u32,
    retry_at: u64,
    epoch: u32,
    verification: u64,
    account: Option<u64>,
    ticket: Option<([u8; TICKET], u64)>,
    pending: Option<(u8, u64)>,
    accounts: [(u64, Name); MAX_ACCOUNTS],
    account_count: usize,
    enrolling: Option<Name>,
}

impl Service {
    /// `test_secret` is the profile constant: the unwrap secret is not
    /// hardware-bound (no O2 claim; the FR-S02 row stays open).
    pub fn new(hz: u64, surface: u32, test_secret: bool) -> Self {
        Self {
            state: State::Locked,
            test_secret,
            // Conservative: only a confirmed LOCK clears it.
            keys_live: true,
            hz,
            surface,
            failures: 0,
            retry_at: 0,
            epoch: 0,
            verification: 0,
            account: None,
            ticket: None,
            pending: None,
            accounts: [(
                0,
                Name {
                    bytes: [0; MAX_NAME],
                    len: 0,
                },
            ); MAX_ACCOUNTS],
            account_count: 0,
            enrolling: None,
        }
    }

    /// Registers an account loaded from storage at boot. `false` when full.
    pub fn add_account(&mut self, account: u64, name: Name) -> bool {
        if self.account_count == MAX_ACCOUNTS {
            return false;
        }
        self.accounts[self.account_count] = (account, name);
        self.account_count += 1;
        true
    }

    pub fn state(&self) -> State {
        self.state
    }

    /// Local verifier account only after the entire unlock chain succeeds.
    /// No kernel session, user mapping or application grant is implied.
    pub fn unlocked_account(&self) -> Option<u64> {
        if self.state == State::Unlocked {
            self.account
        } else {
            None
        }
    }

    pub fn snapshot(&self, now: u64) -> Snapshot {
        Snapshot {
            state: self.state as u8,
            flags: if self.test_secret { TEST_SECRET } else { 0 }
                | if self.keys_live { KEYS_LIVE } else { 0 },
            failures: self.failures,
            retry_after_ms: self.retry_at.saturating_sub(now).saturating_mul(1000) / self.hz.max(1),
        }
    }

    /// One AUTH1 message. The receive buffer is wiped before this returns,
    /// on every path.
    pub fn request(&mut self, pid: u32, now: u64, msg: &mut [u8; SIZE]) -> Step {
        let step = self.dispatch(pid, now, msg);
        msg.zeroize();
        step
    }

    /// The surface exited: an unfinished sign-in returns to LOCKED and its
    /// ticket dies. Unlock and lock chains already running finish in the service.
    pub fn surface_exited(&mut self) {
        self.drop_ticket();
        if matches!(self.state, State::Verifying | State::Authenticated) {
            self.state = State::Locked;
            self.account = None;
            self.pending = None;
        }
    }

    /// The manifest re-delivered the AUTH1 leaf to a new surface PID.
    pub fn rebind(&mut self, surface: u32) {
        self.surface_exited();
        self.surface = surface;
    }

    /// Verifier outcome; `None` when the request was abandoned meanwhile.
    /// Success requires an account already enrolled when VERIFY began.
    pub fn verified(
        &mut self,
        verification: Verification,
        now: u64,
        ok: bool,
        ticket: [u8; TICKET],
    ) -> Option<[u8; SIZE]> {
        if verification.0 != self.verification {
            return None;
        }
        let (op, id) = self.finish(State::Verifying)?;
        if !ok || self.account.is_none() {
            self.account = None;
            self.state = State::Locked;
            self.fail(now);
            return Some(self.reply(op, id, DENIED, now, &[]));
        }
        self.state = State::Authenticated;
        self.ticket = Some((ticket, now.saturating_add(TICKET_SECS * self.hz)));
        Some(self.reply(op, id, GRANTED, now, &ticket))
    }

    /// Unlock chain outcome. Any failed step leaves the session LOCKED.
    pub fn unlocked(&mut self, now: u64, ok: bool) -> Option<[u8; SIZE]> {
        let (op, id) = self.finish(State::Unlocking)?;
        if !ok {
            self.account = None;
            self.state = State::Locked;
            return Some(self.reply(op, id, LOCKED, now, &[]));
        }
        self.state = State::Unlocked;
        self.keys_live = true;
        self.failures = 0;
        self.retry_at = 0;
        self.epoch = self.epoch.wrapping_add(1);
        let mut extra = [0u8; 8];
        extra[..4].copy_from_slice(&self.epoch.to_le_bytes());
        Some(self.reply(op, id, GRANTED, now, &extra))
    }

    /// LOCK outcome. A failed LOCK cannot prove key erasure: UNAVAILABLE.
    pub fn lock_done(&mut self, now: u64, ok: bool) -> Option<[u8; SIZE]> {
        let (op, id) = self.finish(State::Locking)?;
        if !ok {
            self.state = State::Unavailable;
            return Some(self.reply(op, id, UNAVAILABLE, now, &[]));
        }
        self.keys_live = false;
        self.state = if self.failures >= MAX_FAILURES {
            State::Unavailable
        } else {
            State::Locked
        };
        Some(self.reply(op, id, GRANTED, now, &[]))
    }

    /// ENROL outcome: the account id after an atomic commit, or `None` when
    /// nothing was created.
    pub fn enrolled(&mut self, now: u64, account: Option<u64>) -> Option<[u8; SIZE]> {
        if !matches!(self.pending, Some((ENROL, _))) {
            return None;
        }
        let (op, id) = self.pending.take()?;
        let name = self.enrolling.take()?;
        match account {
            Some(account) if self.add_account(account, name) => {
                Some(self.reply(op, id, GRANTED, now, &account.to_le_bytes()))
            }
            _ => Some(self.reply(op, id, UNAVAILABLE, now, &[])),
        }
    }

    fn dispatch(&mut self, pid: u32, now: u64, msg: &[u8; SIZE]) -> Step {
        if pid != self.surface {
            return Step::Drop;
        }
        let (op, id) = ids(msg);
        let Some(request) = parse(msg) else {
            self.fail(now);
            return Step::Reply(self.reply(op, id, INVALID, now, &[]));
        };
        if self.pending.is_some() {
            return Step::Reply(self.reply(op, id, BUSY, now, &[]));
        }
        if self.state == State::Unavailable {
            return Step::Reply(self.reply(op, id, UNAVAILABLE, now, &[]));
        }
        let status = match request {
            Request::Status => GRANTED,
            Request::Verify {
                account,
                method,
                secret,
            } => {
                if self.state != State::Locked {
                    self.fail(now);
                    INVALID
                } else if now < self.retry_at {
                    // The secret is not examined.
                    THROTTLED
                } else {
                    let Some(next) = self.verification.checked_add(1) else {
                        self.state = State::Unavailable;
                        return Step::Reply(self.reply(op, id, UNAVAILABLE, now, &[]));
                    };
                    self.verification = next;
                    // Freeze membership for this attempt. Scan every enrolled
                    // entry and dispatch the same verifier job even on a miss.
                    let enrolled = self.accounts[..self.account_count]
                        .iter()
                        .fold(Choice::from(0), |found, (id, _)| found | id.ct_eq(&account));
                    self.account = bool::from(enrolled).then_some(account);
                    self.state = State::Verifying;
                    self.pending = Some((op, id));
                    return Step::Verify {
                        verification: Verification(next),
                        account,
                        method,
                        secret: Secret::copy(secret),
                    };
                }
            }
            Request::Activate { ticket } => {
                let valid = self.state == State::Authenticated
                    && matches!(self.ticket, Some((held, expiry))
                        if now < expiry && bool::from(held.ct_eq(ticket)));
                self.drop_ticket();
                if valid {
                    self.state = State::Unlocking;
                    self.pending = Some((op, id));
                    return Step::Unlock;
                }
                // Only a sign-in in progress falls back; an unlocked session
                // changes state through LOCK alone.
                if self.state == State::Authenticated {
                    self.account = None;
                    self.state = State::Locked;
                }
                self.fail(now);
                DENIED
            }
            Request::Lock { .. } => {
                self.account = None;
                if self.state == State::Unlocked {
                    self.state = State::Locking;
                    self.pending = Some((op, id));
                    return Step::Lock;
                }
                self.drop_ticket();
                self.state = State::Locked;
                GRANTED
            }
            Request::Enrol { name, secret } => {
                let allowed = (self.account_count == 0 && self.state == State::Locked)
                    || self.state == State::Unlocked;
                match Name::new(name) {
                    Some(name) if allowed && self.account_count < MAX_ACCOUNTS => {
                        self.enrolling = Some(name);
                        self.pending = Some((op, id));
                        return Step::Enrol {
                            name,
                            secret: Secret::copy(secret),
                        };
                    }
                    _ => {
                        self.fail(now);
                        INVALID
                    }
                }
            }
            Request::List { start } => {
                let start = usize::from(start).min(self.account_count);
                let end = (start + LIST_PAGE).min(self.account_count);
                let mut extra = [0u8; 8 + LIST_PAGE * ENTRY];
                extra[0] = self.account_count as u8;
                extra[1] = (end - start) as u8;
                for (slot, (account, name)) in self.accounts[start..end].iter().enumerate() {
                    let at = 8 + slot * ENTRY;
                    extra[at..at + 8].copy_from_slice(&account.to_le_bytes());
                    extra[at + 8] = name.len;
                    extra[at + 9..at + ENTRY].copy_from_slice(&name.bytes);
                }
                let used = 8 + (end - start) * ENTRY;
                return Step::Reply(self.reply(op, id, GRANTED, now, &extra[..used]));
            }
            Request::Cancel => {
                self.drop_ticket();
                if self.state == State::Authenticated {
                    self.account = None;
                    self.state = State::Locked;
                }
                GRANTED
            }
        };
        Step::Reply(self.reply(op, id, status, now, &[]))
    }

    fn finish(&mut self, expected: State) -> Option<(u8, u64)> {
        if self.state != expected {
            return None;
        }
        self.pending.take()
    }

    fn fail(&mut self, now: u64) {
        self.failures = self.failures.saturating_add(1);
        self.retry_at = now.saturating_add(delay_secs(self.failures) * self.hz);
        // An unlocked session keeps its LOCK path; lock_done re-checks the budget.
        if self.failures >= MAX_FAILURES
            && !matches!(
                self.state,
                State::Unlocked | State::Unlocking | State::Locking
            )
        {
            self.drop_ticket();
            self.account = None;
            self.state = State::Unavailable;
        }
    }

    fn drop_ticket(&mut self) {
        if let Some((mut ticket, _)) = self.ticket.take() {
            ticket.zeroize();
        }
    }

    fn reply(&self, op: u8, id: u64, status: i32, now: u64, extra: &[u8]) -> [u8; SIZE] {
        wire::reply(op, id, status, self.snapshot(now), extra)
    }
}

#[cfg(test)]
mod tests;
