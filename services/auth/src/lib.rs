//! FR-S02 authentication service core (owner B; interface #564 c7552865463).
//!
//! Sans-IO: the ring-3 service loop feeds AUTH1 messages with the
//! kernel-stamped sender PID and the current tick, runs the returned [`Step`],
//! and reports its outcome. This core owns the O8 state machine
//! (auth → T5f-1 → UNLOCK → T5f-2), the per-boot rate limit and the secret
//! buffer. [`Service`] verifies nothing itself: [`protector`] asks the TPM, which
//! compares the user secret and returns `U`. `U` stays here with its ticket, for
//! at most [`TICKET_SECS`], or [`RENEW_SECS`] and then until the outcome of the renewal in a
//! recovery start: it is wiped when the unlock ends, on a lock or a
//! cancel, when the surface exits before the unlock, and at the deadline. There is no partial unlock.
//!
//! # Migrating verifier callbacks
//! Bind the new `verification` field of [`Step::Verify`] alongside `account`,
//! `method` and `secret`. Keep that handle with its verifier job. Replace
//! `service.verified(now, ok, ticket)` with
//! `service.verified(verification, now, unsealed, ticket)` and discard the result
//! if [`Service::verified`] returns `None`. AUTH1 messages are unchanged.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub mod derive;
pub mod keyed;
pub mod protector;
pub mod wire;

pub use keyring_core::o2::records::Name;

use keyring_core::o2::rk::RecoveryKey;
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

/// Failures per instance of the service before UNAVAILABLE. Cross-boot lockout needs TPM
/// dictionary-attack protection (documented TEST limit until H's vTPM path).
pub const MAX_FAILURES: u32 = 32;
pub const MAX_DELAY_SECS: u64 = 300;
pub const TICKET_SECS: u64 = 30;
/// How long a recovery key waits for the copy that the person types.
pub const OFFER_SECS: u64 = 600;
/// In a recovery start: the wait after every failure, at least (ADR-O2-RECOVERY, item 5).
pub const RECOVERY_DELAY_SECS: u64 = 2;
/// How long an accepted recovery key waits for the new password.
pub const RENEW_SECS: u64 = 600;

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

    /// Erases it in place, before the end of its owner.
    pub fn wipe(&mut self) {
        self.bytes.zeroize();
        self.len = 0;
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.wipe();
    }
}

/// A first use that waits for the typed copy of its recovery key; wiped on drop.
struct Draft {
    name: Name,
    secret: Secret,
    key: Option<RecoveryKey>,
    enrol: u64,
    last_extension: u64,
    extensions: u8,
    until: u64,
}

/// What the TPM and the disk make now. A lock waits for its outcome.
#[derive(Clone, Copy)]
enum Making {
    Account(Name),
    Password,
}

/// What the service knows of the stored accounts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Store {
    /// Not read yet.
    Reading,
    /// Read: the accounts are those that [`Service::add_account`] got, or none.
    Read,
    /// Not readable. That is never the same as no account.
    Unreadable(Cause),
}

/// One sign-in attempt. Return this handle to the same live AUTH service with the
/// verifier result, and the one of [`Step::Unlock`] with the result of the unlock.
/// It never crosses AUTH1. The surface may reuse a PID and request ID.
/// Drain outstanding callbacks before replacing the service instance.
pub struct Verification(u64);

/// Answer to a key state from init.
pub enum Supply<'a> {
    /// The state is of an attempt that a LOCK ended. Drop it: the own one still comes.
    Stale,
    /// `U` for the message that opens the Key Service.
    Secret(&'a protector::Secret),
    /// Withdrawn or too late: end the chain with `unlocked(attempt, now, false)`.
    Refused,
}

pub enum Step {
    /// Ask the kernel for one start of the recovery environment, then call
    /// [`Service::recovery_asked`] at once: it has no other work that waits.
    Recover,
    /// No reply now. The sender is not the bound surface, the outcome belongs to an
    /// unlock that was withdrawn, or a lock waits for [`Service::enrolled`]
    /// or [`Service::renewed`].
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
    /// T5f-2, then call [`Service::unlocked`]. [`Service::unlock_secret`] gives
    /// the secret for that one KEY1 message.
    Unlock(Verification),
    /// Stop an unlock chain that still runs, ask init for 0x92 LOCK, then call
    /// [`Service::lock_done`].
    Lock,
    /// Make a recovery key, then call [`Service::offered`].
    Draw,
    /// The person has copied `key`. Create the account and its wrapped key in one
    /// atomic commit (nothing partial on exit, cancel or power loss), then call
    /// [`Service::enrolled`]. Ask [`Service::stopped`] after every operation of the TPM.
    Enrol {
        name: Name,
        secret: Secret,
        key: RecoveryKey,
    },
    /// The recovery key of `account` was right. Store its records with `secret` as the new
    /// password, then call [`Service::renewed`]. [`Service::renewal_secret`] gives `U`. Ask
    /// [`Service::stopped`] after every operation of the TPM. A write that was sent
    /// completes: call back only when it is known which password counts.
    Renew {
        account: u64,
        secret: Secret,
    },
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
    ticket: [u8; TICKET],
    unsealed: protector::Secret,
    /// The TPM still checks a secret, also after a withdrawal: whether that account
    /// was enrolled. One check at a time, so that every guess meets the delay.
    checking: Option<bool>,
    /// The kernel's lock epoch in which the sign-in began.
    lock_epoch: u64,
    /// The end of `ticket` and `unsealed`; `None` when nothing is held.
    expiry: Option<u64>,
    pending: Option<(u8, u64)>,
    accounts: [(u64, Name); MAX_ACCOUNTS],
    account_count: usize,
    store: Store,
    draft: Option<Draft>,
    /// Its lock is LOCKING.
    making: Option<Making>,
    /// This start is a recovery start.
    recovery: bool,
    /// No Key Service exists, so no keys can live.
    keyless: bool,
    update_trial: bool,
    recovery_copy: bool,
    older_chip: bool,
    /// See [`Self::locked_out`].
    lockout_minutes: u16,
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
            ticket: [0; TICKET],
            unsealed: Default::default(),
            checking: None,
            lock_epoch: 0,
            expiry: None,
            pending: None,
            // Never read: `account_count` is 0.
            accounts: [(0, Name::new(b"-").expect("a name")); MAX_ACCOUNTS],
            account_count: 0,
            store: Store::Reading,
            draft: None,
            making: None,
            recovery: false,
            keyless: false,
            update_trial: false,
            recovery_copy: false,
            older_chip: false,
            lockout_minutes: 0,
        }
    }

    /// For a system that opens a session without a Key Service: no reply says that
    /// keys live, and none may be supplied.
    pub fn without_keys(self) -> Self {
        Self {
            keyless: true,
            ..self
        }
    }

    /// Every reply of a start that tries an update says so, until somebody signed in.
    pub fn in_update_trial(self, update_trial: bool) -> Self {
        Self {
            update_trial,
            ..self
        }
    }

    /// Every reply says that the recovery copy runs. Only for the page that tells it.
    pub fn in_recovery_copy(self, recovery_copy: bool) -> Self {
        Self {
            recovery_copy,
            ..self
        }
    }

    /// Every reply says that the TPM is an older one. Only for the advice at a new password.
    pub fn on_older_chip(self, older_chip: bool) -> Self {
        Self { older_chip, ..self }
    }

    /// For a recovery start. The service then accepts the recovery key and a new password,
    /// and nothing else that needs a secret: no password, no session and no first use.
    pub fn for_recovery(self) -> Self {
        Self {
            recovery: true,
            ..self.without_keys()
        }
    }

    /// Call at each change, [`Store::Read`] after the accounts were added. Until then
    /// neither the list nor first use is answered as if no account existed.
    pub fn set_store(&mut self, store: Store) {
        self.store = store;
    }

    pub fn store(&self) -> Store {
        self.store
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
                | if self.keys_live && !self.keyless {
                    KEYS_LIVE
                } else {
                    0
                }
                | if self.update_trial { UPDATE_TRIAL } else { 0 }
                | if self.recovery_copy { RECOVERY_COPY } else { 0 }
                | if self.recovery { RECOVERY_START } else { 0 }
                | if self.older_chip { OLDER_CHIP } else { 0 },
            failures: self.failures,
            retry_after_ms: self.retry_at.saturating_sub(now).saturating_mul(1000) / self.hz.max(1),
        }
    }

    /// One AUTH1 message. The receive buffer is wiped before this returns,
    /// on every path. `epoch` is the kernel's lock epoch, read for this message: the
    /// records of a sign-in are read after it.
    pub fn request(&mut self, pid: u32, now: u64, epoch: u64, msg: &mut [u8; SIZE]) -> Step {
        let step = self.dispatch(pid, now, epoch, msg);
        msg.zeroize();
        step
    }

    /// The surface exited: an unfinished sign-in returns to LOCKED and its
    /// ticket dies, and first use ends. Unlock and lock chains already running finish in the service.
    pub fn surface_exited(&mut self) {
        self.draft = None;
        self.pending.take_if(|(op, _)| *op == ENROL);
        if self.making.is_some() {
            self.stop_making();
        }
        if self.state == State::Locking {
            self.pending = None;
        }
        if matches!(self.state, State::Verifying | State::Authenticated) {
            self.wipe();
            self.state = State::Locked;
            self.account = None;
            self.pending = None;
        }
    }

    /// Call on every turn of the service loop: the deadline of a sign-in ends it
    /// and wipes its secret, also when no message ever comes.
    pub fn expire(&mut self, now: u64) {
        // Dropped in its place: a move would leave the password and the recovery key there.
        if self.draft.as_ref().is_some_and(|draft| now >= draft.until) {
            self.draft = None;
        }
        if self.expiry.is_some_and(|expiry| now >= expiry) {
            self.wipe();
            if self.state == State::Authenticated {
                self.account = None;
                self.state = State::Locked;
            }
        }
    }

    /// The account and the lock epoch of an unlock that runs.
    pub fn unlocking(&self) -> Option<(u64, u64)> {
        let account = self.account.filter(|_| self.state == State::Unlocking);
        account.map(|account| (account, self.lock_epoch))
    }

    /// Init sent the sealed key state that it read for an unlock in `epoch`.
    pub fn unlock_secret(&mut self, attempt: &Verification, epoch: u64, now: u64) -> Supply<'_> {
        self.expire(now);
        if epoch != self.lock_epoch {
            return Supply::Stale;
        }
        if self.keyless
            || attempt.0 != self.verification
            || self.state != State::Unlocking
            || self.expiry.is_none()
        {
            return Supply::Refused;
        }
        self.keys_live = true;
        Supply::Secret(&self.unsealed)
    }

    /// The kernel's lock epoch in which the sign-in began: for the request to init and
    /// for the signal to the kernel.
    pub fn lock_epoch(&self) -> u64 {
        self.lock_epoch
    }

    /// The manifest re-delivered the AUTH1 leaf to a new surface PID. That one begins at
    /// its lock page, so an open session gets the lock it could not ask for:
    /// [`Step::Lock`], whose outcome answers nobody.
    pub fn rebind(&mut self, surface: u32) -> Step {
        self.surface_exited();
        self.surface = surface;
        if self.state != State::Unlocked {
            return Step::Drop;
        }
        self.account = None;
        self.state = State::Locking;
        Step::Lock
    }

    /// Verifier outcome; `None` when the request was abandoned meanwhile. Due for every
    /// [`Step::Verify`], also when the check itself failed: `VERIFY` gets BUSY until then.
    /// `unsealed` is `U`, or `None` when the TPM refused. The caller drops its own
    /// copy, which wipes it. Success requires an account already enrolled when
    /// VERIFY began.
    pub fn verified(
        &mut self,
        verification: Verification,
        now: u64,
        unsealed: Option<&protector::Secret>,
        ticket: [u8; TICKET],
    ) -> Option<[u8; SIZE]> {
        let enrolled = self.checking.take() == Some(true);
        let current = verification.0 == self.verification;
        let Some((op, id)) = current.then(|| self.finish(State::Verifying)).flatten() else {
            // Withdrawn. A wrong guess still counts, or a quick cancel after each
            // guess would avoid the delay. A right one does not count, but waits as
            // long as a wrong one.
            if unsealed.is_none() || !enrolled {
                self.fail(now);
            } else {
                self.delay(now);
            }
            return None;
        };
        let (Some(unsealed), Some(_)) = (unsealed, self.account) else {
            self.account = None;
            self.state = State::Locked;
            self.fail(now);
            return Some(self.reply(op, id, DENIED, now, &[]));
        };
        self.state = State::Authenticated;
        // Copied in place: a move would leave a copy on the stack.
        self.unsealed.copy_from_slice(&unsealed[..]);
        self.ticket = ticket;
        let secs = if self.recovery {
            RENEW_SECS
        } else {
            TICKET_SECS
        };
        self.expiry = Some(now.saturating_add(secs.saturating_mul(self.hz)));
        Some(self.reply(op, id, GRANTED, now, &ticket))
    }

    /// The TPM is locked out and takes one attempt again within `seconds`, or it did not say.
    /// The next reply with [`Cause::TpmLockout`] tells it. Nothing here waits for it.
    pub fn locked_out(&mut self, seconds: Option<u32>) {
        let minutes = seconds.unwrap_or(0).div_ceil(60);
        self.lockout_minutes = u16::try_from(minutes).unwrap_or(u16::MAX);
    }

    /// Instead of [`Service::verified`], for a check that ended without a verdict on the
    /// secret: no guess to count, but the next one waits as long, and at least a second.
    /// Whoever can change the answers of the TPM gets here with each guess, and then
    /// only the TPM counts. `None` when the
    /// request was withdrawn, or else `LOCKED`: another attempt can succeed.
    pub fn unchecked(&mut self, now: u64, cause: Option<Cause>) -> Option<[u8; SIZE]> {
        self.checking = None;
        self.delay(now);
        self.retry_at = self.retry_at.max(now.saturating_add(self.hz));
        let (op, id) = self.finish(State::Verifying)?;
        self.account = None;
        self.state = State::Locked;
        Some(self.failed(op, id, LOCKED, now, cause))
    }

    fn failed(&self, op: u8, id: u64, status: i32, now: u64, cause: Option<Cause>) -> [u8; SIZE] {
        let [low, high] = self.lockout_minutes.to_le_bytes();
        let extra = [cause.map_or(0, |cause| cause as u8), low, high];
        let length = match cause {
            None => 0,
            Some(Cause::TpmLockout) => 3,
            Some(_) => 1,
        };
        self.reply(op, id, status, now, &extra[..length])
    }

    /// Ticks to wait after failure number `failures`.
    fn wait(&self, failures: u32) -> u64 {
        let least = if self.recovery {
            RECOVERY_DELAY_SECS
        } else {
            0
        };
        delay_secs(failures).max(least) * self.hz
    }

    fn delay(&mut self, now: u64) {
        let wait = self.wait(self.failures.saturating_add(1));
        self.retry_at = self.retry_at.max(now.saturating_add(wait));
    }

    /// Outcome of the unlock chain of `attempt`; [`Step::Drop`] when that attempt was
    /// withdrawn. A failed step ends through [`Step::Lock`], whose outcome answers
    /// ACTIVATE: only that ends a Key Service that init started for this attempt.
    pub fn unlocked(&mut self, attempt: Verification, now: u64, ok: bool) -> Step {
        let current = attempt.0 == self.verification;
        let Some((op, id)) = current.then(|| self.finish(State::Unlocking)).flatten() else {
            return Step::Drop;
        };
        self.wipe();
        if !ok {
            self.account = None;
            self.state = State::Locking;
            self.pending = Some((op, id));
            return Step::Lock;
        }
        self.state = State::Unlocked;
        // The kernel keeps the update now; a new screen must not ask for it again.
        self.update_trial = false;
        self.keys_live = true;
        self.failures = 0;
        self.retry_at = 0;
        self.epoch = self.epoch.wrapping_add(1);
        let mut extra = [0u8; 8];
        extra[..4].copy_from_slice(&self.epoch.to_le_bytes());
        Step::Reply(self.reply(op, id, GRANTED, now, &extra))
    }

    /// Init locks without a request of the surface: the person or the idle time
    /// asked init, or a process of the unlock ended. Call this at the notice of init,
    /// with the kernel's lock epoch of now, and then [`Service::lock_done`]. Every LOCK
    /// ends the epoch, so a sign-in that began in this one began after that LOCK: the
    /// late notice does not touch it.
    pub fn lock_started(&mut self, epoch: u64) {
        if epoch == self.lock_epoch {
            return;
        }
        self.wipe();
        self.account = None;
        if self.state != State::Unavailable {
            self.state = State::Locking;
        }
    }

    /// LOCK outcome. A failed LOCK cannot prove key erasure: UNAVAILABLE. The reply
    /// is for the request that waited: a sign-in that the LOCK ended gets LOCKED.
    pub fn lock_done(&mut self, now: u64, ok: bool) -> Option<[u8; SIZE]> {
        // An enrolment or a renewal first ends itself: its outcome completes the lock.
        if self.state != State::Locking || self.making.is_some() {
            return None;
        }
        self.keys_live = !ok;
        self.state = if ok {
            self.locked()
        } else {
            State::Unavailable
        };
        let (op, id) = self.pending.take()?;
        let status = match op {
            _ if !ok => UNAVAILABLE,
            LOCK | CANCEL => GRANTED,
            // No failures are left, so another try cannot help.
            _ if self.state == State::Unavailable => UNAVAILABLE,
            _ => LOCKED,
        };
        Some(self.reply(op, id, status, now, &[]))
    }

    /// LOCKED, unless the failures of this boot used up the budget.
    fn locked(&self) -> State {
        if self.failures >= MAX_FAILURES {
            State::Unavailable
        } else {
            State::Locked
        }
    }

    /// The outcome of [`Step::Draw`]: the recovery key, which waits here for the typed
    /// copy, or why none could be made. The reply holds its text: the caller
    /// wipes the message, and asks [`Service::recheck`] before a later attempt to send it.
    pub fn offered(
        &mut self,
        now: u64,
        key: Result<RecoveryKey, Option<Cause>>,
    ) -> Option<[u8; SIZE]> {
        let (op, id) = self.pending.take_if(|(op, _)| *op == ENROL)?;
        let cause = match (self.draft.as_mut(), key) {
            (Some(draft), Ok(key)) => {
                let text = draft.key.insert(key).encode();
                return Some(self.reply(op, id, GRANTED, now, &text[..]));
            }
            (_, key) => key.err().flatten(),
        };
        self.draft = None;
        Some(self.failed(op, id, UNAVAILABLE, now, cause))
    }

    /// Whether a recovery key waits for its copy.
    pub fn offers(&self) -> bool {
        self.draft.as_ref().is_some_and(|draft| draft.key.is_some())
    }

    /// Whether the enrolment or the renewal that runs must end: a lock, a cancel, or
    /// another screen. Nothing may be stored after that; a write that was sent still completes.
    pub fn stopped(&self) -> bool {
        self.making.is_some() && self.state != State::Locked
    }

    /// Whether nobody waits for the check, the enrolment or the renewal that runs.
    pub fn withdrawn(&self) -> bool {
        self.stopped() || (self.checking.is_some() && self.state != State::Verifying)
    }

    /// A reply that waited for a full queue gets the state of now. A lock, a deadline or
    /// another screen can have ended what it grants: then it becomes `LOCKED`.
    pub fn recheck(&self, now: u64, reply: &mut [u8; SIZE]) {
        let Some((op, id, status, _, extra)) = decode_reply(reply) else {
            return;
        };
        let holds = match op {
            _ if status != GRANTED => true,
            ENROL => self
                .draft
                .as_ref()
                .is_some_and(|draft| draft.key.is_some() && draft.enrol == id && now < draft.until),
            EXTEND => self.draft.as_ref().is_some_and(|draft| {
                draft.key.is_some() && draft.last_extension == id && now < draft.until
            }),
            VERIFY => self.state == State::Authenticated,
            ACTIVATE => self.state == State::Unlocked,
            _ => true,
        };
        let (status, extra) = if holds {
            (status, extra)
        } else {
            (LOCKED, &[][..])
        };
        let mut fresh = self.reply(op, id, status, now, extra);
        reply.copy_from_slice(&fresh);
        fresh.zeroize();
    }

    fn stop_making(&mut self) {
        self.wipe();
        if self.state == State::Locked {
            self.state = State::Locking;
        }
    }

    /// The outcome of [`Step::Enrol`]: the account after an atomic commit, or an error
    /// when nothing was created or nobody can tell. A lock that waited for it is
    /// complete now, and only that one is answered then.
    pub fn enrolled(
        &mut self,
        now: u64,
        account: Result<u64, Option<Cause>>,
    ) -> Option<[u8; SIZE]> {
        let Making::Account(name) = self.making? else {
            return None;
        };
        let stopped = self.made();
        let account = account.and_then(|account| {
            let added = self.add_account(account, name);
            added.then_some(account).ok_or(None)
        });
        let (op, id) = self.pending.take()?;
        Some(match account {
            _ if op != CONFIRM => self.reply(op, id, GRANTED, now, &[]),
            Ok(account) => self.reply(op, id, GRANTED, now, &account.to_le_bytes()),
            Err(_) if stopped => self.reply(op, id, LOCKED, now, &[]),
            Err(cause) => self.failed(op, id, UNAVAILABLE, now, cause),
        })
    }

    /// `U` for a renewal that runs, until a lock, a cancel or another screen ends it.
    pub fn renewal_secret(&self) -> Option<&protector::Secret> {
        let runs = matches!(self.making, Some(Making::Password)) && self.state == State::Locked;
        runs.then_some(&self.unsealed)
    }

    /// The outcome of [`Step::Renew`]: `Ok` when the new password counts, or an error when
    /// the old one still does. A lock that waited for it is complete now, and only that one
    /// is answered then. The failures stay: neither this service nor the TPM forgets a
    /// wrong password because a recovery key was right.
    pub fn renewed(&mut self, now: u64, outcome: Result<(), Option<Cause>>) -> Option<[u8; SIZE]> {
        let Making::Password = self.making? else {
            return None;
        };
        self.wipe();
        let stopped = self.made();
        let (op, id) = self.pending.take()?;
        Some(match outcome {
            Err(_) if op == RENEW && stopped => self.reply(op, id, LOCKED, now, &[]),
            Err(cause) if op == RENEW => self.failed(op, id, UNAVAILABLE, now, cause),
            _ => self.reply(op, id, GRANTED, now, &[]),
        })
    }

    /// The answer to [`Step::Recover`]. `None`: the kernel is not ready, so the screen asks
    /// again; between two questions this service answers every other request.
    pub fn recovery_asked(&mut self, now: u64, asked: Option<bool>) -> Option<[u8; SIZE]> {
        let (op, id) = self.pending.take_if(|(op, _)| *op == RECOVER)?;
        let status = match asked {
            Some(true) => GRANTED,
            Some(false) => UNAVAILABLE,
            None => BUSY,
        };
        Some(self.reply(op, id, status, now, &[]))
    }

    /// Whether a lock waited for what was made.
    fn made(&mut self) -> bool {
        self.making = None;
        let stopped = self.state == State::Locking;
        if self.state != State::Unavailable {
            self.state = self.locked();
        }
        stopped
    }

    fn dispatch(&mut self, pid: u32, now: u64, epoch: u64, msg: &[u8; SIZE]) -> Step {
        self.expire(now);
        if pid != self.surface {
            return Step::Drop;
        }
        let (op, id) = ids(msg);
        let Some(request) = parse(msg) else {
            self.fail(now);
            return Step::Reply(self.reply(op, id, INVALID, now, &[]));
        };
        // First: a verifier that never answers must not turn this into BUSY.
        if self.state == State::Unavailable {
            return Step::Reply(self.reply(op, id, UNAVAILABLE, now, &[]));
        }
        if self.pending.is_some() || self.state == State::Locking {
            let making = self.making.is_some() && self.state == State::Locked;
            let drawing =
                self.state == State::Locked && self.pending.is_some_and(|(op, _)| op == ENROL);
            let withdraws = matches!(request, Request::Lock { .. } | Request::Cancel)
                && (making || drawing || matches!(self.state, State::Verifying | State::Unlocking));
            if !withdraws {
                return Step::Reply(self.reply(op, id, BUSY, now, &[]));
            }
            if making {
                // Answered by the outcome, when the running TPM command has ended.
                self.stop_making();
                self.pending = Some((op, id));
                return Step::Drop;
            }
            // A lock never waits for the TPM or the unlock chain. The withdrawn
            // request gets no reply of its own; its late outcome finds another
            // state and is dropped.
            self.draft = None;
            self.wipe();
            self.account = None;
            if self.state == State::Unlocking {
                // The chain may have opened a Key Service: only LOCK ends that.
                self.state = State::Locking;
                self.pending = Some((op, id));
                return Step::Lock;
            }
            self.state = State::Locked;
            self.pending = None;
            return Step::Reply(self.reply(op, id, GRANTED, now, &[]));
        }
        let status = match request {
            Request::Status => GRANTED,
            // The kernel decides on its own whether this start may ask.
            Request::Recover if self.recovery || self.state != State::Locked => INVALID,
            Request::Recover => {
                self.pending = Some((op, id));
                return Step::Recover;
            }
            // Only the recovery environment accepts the key (ADR-O2-RECOVERY, item 5), and
            // it opens no session. The secret is not examined, so this is no failure.
            Request::Verify { method, .. } if self.recovery != (method == Method::Recovery) => {
                INVALID
            }
            Request::Renew { .. } if !self.recovery => INVALID,
            Request::Activate { .. }
            | Request::Enrol { .. }
            | Request::Confirm { .. }
            | Request::Extend { .. }
                if self.recovery =>
            {
                INVALID
            }
            Request::Verify {
                account,
                method,
                secret,
            } => {
                if self.state != State::Locked {
                    self.fail(now);
                    INVALID
                } else if self.checking.is_some() || self.reading() {
                    BUSY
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
                    self.checking = Some(bool::from(enrolled));
                    self.lock_epoch = epoch;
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
                // `expire` ran for this message: Authenticated means in time.
                // The state makes the ticket one-time; the secret stays for the
                // unlock chain.
                if self.state == State::Authenticated && bool::from(self.ticket.ct_eq(ticket)) {
                    self.state = State::Unlocking;
                    self.pending = Some((op, id));
                    return Step::Unlock(Verification(self.verification));
                }
                // Only a sign-in in progress falls back; an unlocked session
                // changes state through LOCK alone.
                self.wipe();
                if self.state == State::Authenticated {
                    self.account = None;
                    self.state = State::Locked;
                }
                self.fail(now);
                DENIED
            }
            Request::Renew { .. }
                if self.state == State::Authenticated && self.lock_epoch != epoch =>
            {
                // A lock began and its notice is still on its way.
                self.wipe();
                self.account = None;
                self.state = State::Locked;
                LOCKED
            }
            Request::Renew { ticket, secret } => {
                let account = self.account.take();
                // `expire` ran for this message: Authenticated means in time.
                let current =
                    self.state == State::Authenticated && bool::from(self.ticket.ct_eq(ticket));
                self.state = State::Locked;
                if let (Some(account), true) = (account, current) {
                    // One use. `U` stays until the outcome, without a deadline.
                    self.ticket.zeroize();
                    self.expiry = None;
                    self.making = Some(Making::Password);
                    self.pending = Some((op, id));
                    return Step::Renew {
                        account,
                        secret: Secret::copy(secret),
                    };
                }
                self.wipe();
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
                self.wipe();
                self.state = State::Locked;
                GRANTED
            }
            Request::Enrol { name, secret } => {
                // The record store has room for one account.
                let first = self.account_count == 0 && self.state == State::Locked;
                match (Name::new(name).filter(|_| first), self.store) {
                    (Some(_), _) if self.checking.is_some() || self.reading() => BUSY,
                    (Some(_), Store::Unreadable(cause)) => {
                        return Step::Reply(self.failed(op, id, UNAVAILABLE, now, Some(cause)));
                    }
                    (Some(name), _) => {
                        self.draft = Some(Draft {
                            name,
                            secret: Secret::copy(secret),
                            key: None,
                            enrol: id,
                            last_extension: id,
                            extensions: 0,
                            until: now.saturating_add(OFFER_SECS.saturating_mul(self.hz)),
                        });
                        // A late notice of an earlier lock does not end this one.
                        self.lock_epoch = epoch;
                        self.pending = Some((op, id));
                        return Step::Draw;
                    }
                    (None, _) => {
                        self.fail(now);
                        INVALID
                    }
                }
            }
            Request::Extend { enrol } => {
                let Some(draft) = self.draft.as_mut().filter(|draft| {
                    draft.enrol == enrol && draft.key.is_some() && self.lock_epoch == epoch
                }) else {
                    return Step::Reply(self.reply(op, id, LOCKED, now, &[]));
                };
                // The broker numbers requests in order. A replay in a later
                // warning period must not keep the same key alive again.
                if id <= draft.last_extension
                    || draft.extensions >= 10
                    || draft.until - now > 60u64.saturating_mul(self.hz)
                {
                    INVALID
                } else {
                    let Some(until) = draft.until.checked_add(OFFER_SECS.saturating_mul(self.hz))
                    else {
                        return Step::Reply(self.reply(op, id, INVALID, now, &[]));
                    };
                    draft.until = until;
                    draft.last_extension = id;
                    draft.extensions += 1;
                    let mut extra = [0; 9];
                    extra[0] = draft.extensions;
                    extra[1..].copy_from_slice(&until.to_le_bytes());
                    return Step::Reply(self.reply(op, id, GRANTED, now, &extra));
                }
            }
            // One task of the TPM at a time.
            Request::Confirm { .. } if self.checking.is_some() => BUSY,
            Request::Confirm { copy } => {
                let offer = self.draft.as_ref().and_then(|draft| {
                    let key = draft.key.as_ref()?;
                    Some((draft, key.first_mismatch(copy)))
                });
                match offer {
                    None => LOCKED,
                    Some((_, Some(group))) => {
                        // A typing error in a text that the screen shows: no failure.
                        return Step::Reply(self.reply(op, id, INVALID, now, &[group as u8]));
                    }
                    Some((draft, None)) => {
                        let Ok(key) = RecoveryKey::decode(copy) else {
                            return Step::Reply(self.reply(op, id, UNAVAILABLE, now, &[]));
                        };
                        let step = Step::Enrol {
                            name: draft.name,
                            secret: Secret::copy(draft.secret.as_bytes()),
                            key,
                        };
                        self.making = Some(Making::Account(draft.name));
                        self.pending = Some((op, id));
                        // Dropped in place, which wipes it.
                        self.draft = None;
                        return step;
                    }
                }
            }
            Request::List { .. } if self.reading() => BUSY,
            Request::List { .. } if self.account_count == 0 && self.store != Store::Read => {
                let cause = match self.store {
                    Store::Unreadable(cause) => Some(cause),
                    _ => None,
                };
                return Step::Reply(self.failed(op, id, UNAVAILABLE, now, cause));
            }
            Request::List { start } => {
                let start = usize::from(start).min(self.account_count);
                let end = (start + LIST_PAGE).min(self.account_count);
                let mut extra = [0u8; 8 + LIST_PAGE * ENTRY];
                extra[0] = self.account_count as u8;
                extra[1] = (end - start) as u8;
                for (slot, (account, name)) in self.accounts[start..end].iter().enumerate() {
                    let at = 8 + slot * ENTRY;
                    let name = name.as_bytes();
                    extra[at..at + 8].copy_from_slice(&account.to_le_bytes());
                    extra[at + 8] = name.len() as u8;
                    extra[at + 9..][..name.len()].copy_from_slice(name);
                }
                let used = 8 + (end - start) * ENTRY;
                return Step::Reply(self.reply(op, id, GRANTED, now, &extra[..used]));
            }
            Request::Cancel => {
                self.wipe();
                if self.state == State::Authenticated {
                    self.account = None;
                    self.state = State::Locked;
                }
                GRANTED
            }
        };
        Step::Reply(self.reply(op, id, status, now, &[]))
    }

    fn reading(&self) -> bool {
        self.account_count == 0 && self.store == Store::Reading
    }

    fn finish(&mut self, expected: State) -> Option<(u8, u64)> {
        if self.state != expected {
            return None;
        }
        self.pending.take()
    }

    fn fail(&mut self, now: u64) {
        self.failures = self.failures.saturating_add(1);
        self.retry_at = now.saturating_add(self.wait(self.failures));
        // An unlocked session keeps its LOCK path, and so does what is being made;
        // `locked` re-checks the budget.
        if self.failures >= MAX_FAILURES
            && self.making.is_none()
            && !matches!(
                self.state,
                State::Unlocked | State::Unlocking | State::Locking
            )
        {
            self.wipe();
            self.account = None;
            self.state = State::Unavailable;
        }
    }

    fn wipe(&mut self) {
        self.ticket.zeroize();
        self.unsealed.zeroize();
        self.expiry = None;
        self.draft = None;
    }

    fn reply(&self, op: u8, id: u64, status: i32, now: u64, extra: &[u8]) -> [u8; SIZE] {
        wire::reply(op, id, status, self.snapshot(now), extra)
    }
}

#[cfg(test)]
mod tests;
