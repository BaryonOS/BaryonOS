//! A03 trusted-dialog grant route, host step (`A03-DIALOG-ROUTE-SPEC.md`,
//! sections 4–6 and 9 step 1): the frozen wire codec, the verdict
//! classification, the `DECISION` validator and the pending-table, keepalive
//! and cool-down state machine. No transport and no kernel dependency: the
//! caller supplies the kernel-supplied sender PID, monotonic ticks and the
//! kernel session record. Not wired into the native broker yet.
//!
//! Security invariant: an entry becomes a `Grant` only through `decide`, for
//! the pinned dialog PID, the in-flight entry's unused nonce, `verdict` 1, a
//! non-empty rights subset without `RIGHT_EXPORT`, a duration no longer than
//! requested, an unchanged session snapshot and the caller's commit re-check.
//! Every other path denies.

use crate::{DURATION_SESSION, DURATION_UNTIL_CLOSE, RIGHT_EXPORT, RIGHT_READ, RIGHT_WRITE, TAG};

/// Request operation on the existing request endpoint (section 4).
pub const OP_ASK: u64 = 5;
pub const KIND_PROMPT: u64 = 1;
pub const KIND_DECISION: u64 = 2;
pub const KIND_KEEPALIVE: u64 = 3;
pub const PROMPT_SIZE: usize = 80;
pub const DECISION_SIZE: usize = 48;
pub const KEEPALIVE_SIZE: usize = 24;
/// `verdict` values: only 1 allows; only 2 is an explicit user deny.
pub const VERDICT_ALLOW: u64 = 1;
pub const VERDICT_DENY: u64 = 2;

/// Section 6 timing in M3 monotonic ticks (PIT, about 99.998 Hz).
pub const DEADLINE_TICKS: u64 = 12_000;
pub const ANNOUNCE_TICKS: u64 = 2_000;
pub const KEEPALIVE_MAX: u8 = 10;
/// TEST-slice value; not the D2 product rule (section 6).
pub const COOLDOWN_TICKS: u64 = 6_000;
pub const EXPLICIT_DENY_LIMIT: u8 = 3;
/// Pending table size (section 5 step 6).
pub const PENDING: usize = 4;
/// Cool-down records: each pending entry reserves one, so this bound is safe.
const COOLDOWNS: usize = 8;
const _: () = assert!(COOLDOWNS >= PENDING);
/// Nonce = boot epoch in the high bits, per-incarnation counter in the low bits.
const COUNTER_BITS: u32 = 40;

const RIGHTS_MASK: u64 = RIGHT_READ | RIGHT_WRITE | RIGHT_EXPORT;

fn word(bytes: &[u8], index: usize) -> u64 {
    let mut w = [0; 8];
    w.copy_from_slice(&bytes[index * 8..index * 8 + 8]);
    u64::from_le_bytes(w)
}

fn put<const N: usize>(words: [u64; N], out: &mut [u8]) {
    for (index, value) in words.into_iter().enumerate() {
        out[index * 8..index * 8 + 8].copy_from_slice(&value.to_le_bytes());
    }
}

/// `OP_ASK`'s third word, `rights | (duration_code << 8)`. `None` (any other
/// set bit) is `STATUS_BAD_REQUEST`; the values are validated by `Dialog::ask`.
pub fn decode_ask(ask: u64) -> Option<(u64, u64)> {
    (ask & !(RIGHTS_MASK | 0xff00) == 0).then_some((ask & 0xff, ask >> 8))
}

pub const fn encode_ask(rights: u64, duration: u64) -> u64 {
    rights | (duration << 8)
}

/// `state` word of a kernel session record that is `Active` (session
/// principal revision 5, 4.1: `Free` 0, `Active` 1, `Locked` 2, `Retiring` 3).
pub const SESSION_ACTIVE: u64 = 1;
/// `state` word of a `Locked` session (`capability-core` `SESSION_LOCKED`).
pub const SESSION_LOCKED: u64 = 2;

/// Kernel session record of one requester, as `session_query` reports it for
/// an `Active` session. Any other result is `None` at the call sites. Fields
/// follow the wire order of `from_record`, without the state word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Session {
    pub key: u64,
    pub user: u64,
    pub unlock_epoch: u64,
    pub switch_epoch: u64,
}

impl Session {
    /// Decodes the five words of `session_of` / `session_query` in wire order
    /// `[key, user_id, state, unlock_epoch, switch_epoch]` (revision 5, 4.3).
    /// `None` unless the state is `Active`, the key is bound (nonzero) and
    /// the user is nonzero.
    pub const fn from_record(record: [u64; 5]) -> Option<Self> {
        let [key, user, state, unlock_epoch, switch_epoch] = record;
        if state != SESSION_ACTIVE || key == 0 || user == 0 {
            return None;
        }
        Some(Self {
            key,
            user,
            unlock_epoch,
            switch_epoch,
        })
    }

    /// Revision 5 U1 resume rule for existing grants and data replies: the
    /// same key, user and `switch_epoch`. `unlock_epoch` is diagnostic here, so
    /// a same-user lock and unlock resumes. Pending entries compare the whole
    /// record instead (dialog spec section 5, D19).
    pub fn resumes(self, current: Session) -> bool {
        self.key == current.key
            && self.user == current.user
            && self.switch_epoch == current.switch_epoch
    }

    /// Sweep rule of the grant-retirement note (section 2 item 2): a grant
    /// bound to `self` survives a raw `session_query(self.key)` result only if
    /// it is `Active` or `Locked` with the same key, user and `switch_epoch`.
    /// `None` (`Revoked` or any error) never survives. Locked keeps the grant
    /// (U1); requests are still denied while Locked.
    pub fn survives(self, record: Option<[u64; 5]>) -> bool {
        record.is_some_and(|[key, user, state, _, switch_epoch]| {
            matches!(state, SESSION_ACTIVE | SESSION_LOCKED)
                && key == self.key
                && user == self.user
                && switch_epoch == self.switch_epoch
        })
    }

    /// The principal whose end lifts the session-wide refusal (section 6).
    fn principal(self) -> (u64, u64) {
        (self.key, self.user)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prompt {
    pub nonce: u64,
    pub requester: u64,
    pub session_key: u64,
    pub user: u64,
    pub object: u64,
    pub revision: u64,
    pub rights: u64,
    pub duration: u64,
}

pub fn encode_prompt(p: &Prompt) -> [u8; PROMPT_SIZE] {
    let mut out = [0; PROMPT_SIZE];
    put(
        [
            TAG,
            KIND_PROMPT,
            p.nonce,
            p.requester,
            p.session_key,
            p.user,
            p.object,
            p.revision,
            p.rights,
            p.duration,
        ],
        &mut out,
    );
    out
}

/// For the dialog service: exact length, payload `TAG` and kind.
pub fn decode_prompt(payload: &[u8]) -> Option<Prompt> {
    (payload.len() == PROMPT_SIZE && word(payload, 0) == TAG && word(payload, 1) == KIND_PROMPT)
        .then(|| Prompt {
            nonce: word(payload, 2),
            requester: word(payload, 3),
            session_key: word(payload, 4),
            user: word(payload, 5),
            object: word(payload, 6),
            revision: word(payload, 7),
            rights: word(payload, 8),
            duration: word(payload, 9),
        })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decision {
    pub nonce: u64,
    pub verdict: u64,
    pub rights: u64,
    pub duration: u64,
}

pub fn encode_decision(d: &Decision) -> [u8; DECISION_SIZE] {
    let mut out = [0; DECISION_SIZE];
    put(
        [TAG, KIND_DECISION, d.nonce, d.verdict, d.rights, d.duration],
        &mut out,
    );
    out
}

pub fn decode_decision(payload: &[u8]) -> Option<Decision> {
    (payload.len() == DECISION_SIZE && word(payload, 0) == TAG && word(payload, 1) == KIND_DECISION)
        .then(|| Decision {
            nonce: word(payload, 2),
            verdict: word(payload, 3),
            rights: word(payload, 4),
            duration: word(payload, 5),
        })
}

pub fn encode_keepalive(nonce: u64) -> [u8; KEEPALIVE_SIZE] {
    let mut out = [0; KEEPALIVE_SIZE];
    put([TAG, KIND_KEEPALIVE, nonce], &mut out);
    out
}

pub fn decode_keepalive(payload: &[u8]) -> Option<u64> {
    (payload.len() == KEEPALIVE_SIZE
        && word(payload, 0) == TAG
        && word(payload, 1) == KIND_KEEPALIVE)
        .then(|| word(payload, 2))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    /// `verdict` 2 only; the only outcome counted toward the three-deny rule.
    ExplicitDeny,
    /// `verdict` 0 and every undefined value: a deny that is not counted.
    AutomaticDeny,
}

pub const fn classify(verdict: u64) -> Verdict {
    match verdict {
        VERDICT_ALLOW => Verdict::Allow,
        VERDICT_DENY => Verdict::ExplicitDeny,
        _ => Verdict::AutomaticDeny,
    }
}

/// `UntilClose` < `Session`; `None` for an unknown code.
const fn duration_rank(code: u64) -> Option<u8> {
    match code {
        DURATION_UNTIL_CLOSE => Some(1),
        DURATION_SESSION => Some(2),
        _ => None,
    }
}

/// Section 5 step 3: `RIGHT_EXPORT`, zero rights or an unknown duration code
/// is DENIED with zero prompts.
pub(crate) const fn ask_refused(rights: u64, duration: u64) -> bool {
    rights == 0 || rights & RIGHT_EXPORT != 0 || duration_rank(duration).is_none()
}

/// The allow validator of section 5: non-empty, a subset of the request,
/// never `RIGHT_EXPORT` (checked on its own, even where the subset check would
/// also refuse it: B Q2, D10), and a known duration no longer than requested.
pub fn allow_valid(requested: u64, requested_duration: u64, granted: u64, duration: u64) -> bool {
    granted != 0
        && granted & RIGHT_EXPORT == 0
        && granted & !requested == 0
        && matches!(
            (duration_rank(duration), duration_rank(requested_duration)),
            (Some(g), Some(r)) if g <= r
        )
}

/// A dialog-approved grant for the caller to commit through `trusted_grant`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grant {
    pub requester: u64,
    pub object: u64,
    pub revision: u64,
    pub rights: u64,
    pub duration: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    BadRequest,
    /// Zero prompts; the single `STATUS_DENIED` (U-R3).
    Denied,
    /// Reply deferred; the entry is queued, not prompted.
    Queued,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decided {
    /// Refused and counted; no app is answered and no entry changes.
    Refused,
    /// Answer `requester` DENIED; the cool-down has started.
    Denied(u64),
    /// Commit through `trusted_grant_in_session`, then answer `STATUS_OK`.
    /// The session is the one the dialog decided in (`entry.session`); the
    /// caller commits only if the requester's fresh record still equals it
    /// (spec section 5, B n1 on #841) and binds the grant to exactly it.
    Grant(Grant, Session),
}

/// Requesters to answer DENIED, in table order.
pub type Denials = [Option<u64>; PENDING];

#[derive(Clone, Copy)]
struct Entry {
    requester: u64,
    object: u64,
    revision: u64,
    rights: u64,
    duration: u64,
    session: Session,
    /// Allocation order; the oldest queued entry is prompted first.
    seq: u64,
    /// 0 while queued.
    nonce: u64,
    /// `None` until the `PROMPT` send succeeded.
    deadline: Option<u64>,
    keepalives: u8,
}

#[derive(Clone, Copy)]
struct Cooldown {
    requester: u64,
    object: u64,
    until: u64,
    explicit: u8,
    principal: (u64, u64),
    /// The requester exited (`requester_gone`). PIDs are never reused within
    /// a boot, so its counts protect nothing once the cool-down is over.
    exited: bool,
}

pub struct Dialog {
    /// Dialog-service PID from kernel bootstrap words; 0 means none.
    pin: u64,
    epoch: u64,
    counter: u64,
    seq: u64,
    /// A dialog exit is terminal in TEST (no re-pin from ring 3).
    gone: bool,
    in_flight: Option<usize>,
    pending: [Option<Entry>; PENDING],
    cooldowns: [Option<Cooldown>; COOLDOWNS],
    /// Messages refused by a wire, sender, nonce or keepalive check.
    pub refused: u64,
    /// `DEADLINE_TICKS` unless shortened by `with_test_deadline`.
    deadline_ticks: u64,
}

impl Dialog {
    /// `pin` must come from kernel bootstrap words, never from IPC. Pin 0, or
    /// a boot epoch too wide for the nonce's high bits (it would be truncated
    /// silently), leaves the route closed: every `ask` is denied.
    pub fn new(epoch: u64, pin: u64) -> Self {
        Self {
            pin,
            epoch,
            counter: 0,
            seq: 0,
            gone: pin == 0 || epoch >> (u64::BITS - COUNTER_BITS) != 0,
            in_flight: None,
            pending: [None; PENDING],
            cooldowns: [None; COOLDOWNS],
            refused: 0,
            deadline_ticks: DEADLINE_TICKS,
        }
    }

    /// TEST profiles only (spec section 6, "TEST timing"): a deadline from a
    /// kernel-written word, so a hosted TCG run of the timeout case stays
    /// bounded. It can only shorten the product value; 0 keeps it. Evidence
    /// that uses it labels the value as TEST, never as the product deadline.
    pub fn with_test_deadline(mut self, ticks: u64) -> Self {
        if ticks != 0 {
            self.deadline_ticks = ticks.min(DEADLINE_TICKS);
        }
        self
    }

    /// Section 5 steps 3, 5, 6 and 7. The caller decides steps 1–2 (session)
    /// and the owner scope first, then step 3 (`ask_refused`), then step 4
    /// (covering grant), in the spec order; `Broker::ask_in_session` does.
    /// Step 3 is repeated here so no caller can reach a prompt without it.
    /// `requester` is the kernel-supplied sender PID.
    pub fn ask(
        &mut self,
        requester: u64,
        object: u64,
        revision: u64,
        ask: u64,
        session: Session,
        now: u64,
    ) -> Asked {
        let Some((rights, duration)) = decode_ask(ask) else {
            return Asked::BadRequest;
        };
        if ask_refused(rights, duration) {
            return Asked::Denied;
        }
        if self.gone
            || self.blocked(requester, object, session, now)
            || self
                .pending
                .iter()
                .flatten()
                .any(|e| e.requester == requester)
        {
            return Asked::Denied;
        }
        let Some(slot) = self.pending.iter().position(Option::is_none) else {
            return Asked::Denied;
        };
        // Reserve this pair's cool-down record so every outcome can start it.
        if !self.reserve(requester, object, now) {
            return Asked::Denied;
        }
        self.seq += 1;
        self.pending[slot] = Some(Entry {
            requester,
            object,
            revision,
            rights,
            duration,
            session,
            seq: self.seq,
            nonce: 0,
            deadline: None,
            keepalives: 0,
        });
        Asked::Queued
    }

    /// The next `PROMPT` to send, if none is in flight (U-R2): the oldest
    /// queued entry, with a fresh nonce. Call `sent` after the send succeeds
    /// and `dialog_closed` if it fails with Revoked or Closed.
    pub fn next_prompt(&mut self) -> Option<Prompt> {
        if self.gone || self.in_flight.is_some() || self.counter >= (1 << COUNTER_BITS) - 1 {
            return None;
        }
        let (slot, _) = self
            .pending
            .iter()
            .enumerate()
            .filter_map(|(i, e)| e.map(|e| (i, e.seq)))
            .min_by_key(|(_, seq)| *seq)?;
        self.counter += 1;
        let nonce = (self.epoch << COUNTER_BITS) | self.counter;
        let entry = self.pending[slot].as_mut()?;
        entry.nonce = nonce;
        self.in_flight = Some(slot);
        Some(Prompt {
            nonce,
            requester: entry.requester,
            session_key: entry.session.key,
            user: entry.session.user,
            object: entry.object,
            revision: entry.revision,
            rights: entry.rights,
            duration: entry.duration,
        })
    }

    /// The `PROMPT` send succeeded: its deadline starts now.
    pub fn sent(&mut self, now: u64) {
        if let Some(entry) = self.in_flight.and_then(|i| self.pending[i].as_mut()) {
            entry.deadline = Some(now.saturating_add(self.deadline_ticks));
        }
    }

    /// The `PROMPT` send failed with an error other than Revoked or Closed
    /// (those go to `dialog_closed`): the unsent in-flight entry would
    /// otherwise stay in flight with no deadline and block every later
    /// prompt. It is denied (fail closed) and cools down without counting.
    /// Returns the requester to answer DENIED.
    pub fn send_failed(&mut self, now: u64) -> Option<u64> {
        let slot = self.in_flight?;
        if self.pending[slot]?.deadline.is_some() {
            return None;
        }
        let entry = self.finish(slot)?;
        self.cool(&entry, false, now);
        Some(entry.requester)
    }

    /// The prompted entry addressed by `nonce`, if it is live and unexpired.
    fn live(&self, sender: u64, nonce: u64, now: u64) -> Option<usize> {
        if self.gone || sender != self.pin {
            return None;
        }
        let slot = self.in_flight?;
        let entry = self.pending[slot]?;
        (nonce != 0 && entry.nonce == nonce && entry.deadline.is_some_and(|d| now < d))
            .then_some(slot)
    }

    /// One `DECISION` message. `current` is the kernel session record of a
    /// requester (`None` unless `Active`); `commit_ok` re-checks owner scope
    /// and the object revision immediately before the commit.
    pub fn decide(
        &mut self,
        sender: u64,
        payload: &[u8],
        now: u64,
        current: impl Fn(u64) -> Option<Session>,
        commit_ok: impl FnOnce(&Grant) -> bool,
    ) -> Decided {
        let Some(decision) = decode_decision(payload) else {
            self.refused += 1;
            return Decided::Refused;
        };
        let Some(slot) = self.live(sender, decision.nonce, now) else {
            self.refused += 1;
            return Decided::Refused;
        };
        // Consume the nonce: the entry leaves the table on first use.
        let Some(entry) = self.finish(slot) else {
            return Decided::Refused;
        };
        let grant = Grant {
            requester: entry.requester,
            object: entry.object,
            revision: entry.revision,
            rights: decision.rights,
            duration: decision.duration,
        };
        let verdict = classify(decision.verdict);
        if verdict == Verdict::Allow
            && allow_valid(entry.rights, entry.duration, grant.rights, grant.duration)
            && current(entry.requester) == Some(entry.session)
            && commit_ok(&grant)
        {
            return Decided::Grant(grant, entry.session);
        }
        self.cool(&entry, verdict == Verdict::ExplicitDeny, now);
        Decided::Denied(entry.requester)
    }

    /// A `Decided::Grant` whose final commit failed is answered DENIED, so it
    /// cools down without counting (section 5; Codex P2 on #841).
    pub fn commit_failed(&mut self, grant: &Grant, now: u64) {
        if let Some(c) = self
            .record(grant.requester, grant.object)
            .and_then(|i| self.cooldowns[i].as_mut())
        {
            c.until = now.saturating_add(COOLDOWN_TICKS);
        }
    }

    /// One `KEEPALIVE` (U-R1): extends the in-flight deadline to a full period
    /// at most `KEEPALIVE_MAX` times while the session is unchanged. Returns
    /// whether it was accepted; a refused keepalive changes nothing else.
    pub fn keepalive(
        &mut self,
        sender: u64,
        payload: &[u8],
        now: u64,
        current: impl Fn(u64) -> Option<Session>,
    ) -> bool {
        let slot = decode_keepalive(payload).and_then(|nonce| self.live(sender, nonce, now));
        match slot.and_then(|i| self.pending[i].as_mut()) {
            Some(entry)
                if entry.keepalives < KEEPALIVE_MAX
                    && current(entry.requester) == Some(entry.session) =>
            {
                entry.keepalives += 1;
                entry.deadline = Some(now.saturating_add(self.deadline_ticks));
                true
            }
            _ => {
                self.refused += 1;
                false
            }
        }
    }

    /// One broker round: denies an in-flight entry at its deadline and every
    /// entry (in flight, prompted or queued) whose session record differs from
    /// the one recorded at `OP_ASK`, including `unlock_epoch` (D19).
    pub fn tick(&mut self, now: u64, current: impl Fn(u64) -> Option<Session>) -> Denials {
        let mut denied = [None; PENDING];
        for (slot, out) in denied.iter_mut().enumerate() {
            let Some(entry) = self.pending[slot] else {
                continue;
            };
            let expired = entry.deadline.is_some_and(|d| now >= d);
            if expired || current(entry.requester) != Some(entry.session) {
                self.finish(slot);
                self.cool(&entry, false, now);
                *out = Some(entry.requester);
            }
        }
        denied
    }

    /// The dialog endpoint reported Revoked or Closed: every entry is denied
    /// and the route stays closed until reboot (TEST, section 3).
    pub fn dialog_closed(&mut self, now: u64) -> Denials {
        self.gone = true;
        let mut denied = [None; PENDING];
        for (slot, out) in denied.iter_mut().enumerate() {
            if let Some(entry) = self.finish(slot) {
                self.cool(&entry, false, now);
                *out = Some(entry.requester);
            }
        }
        denied
    }

    /// The requester's reply endpoint reported Revoked or Closed: its entry is
    /// dropped, so a late decision is refused as stale, and its cool-down
    /// starts without counting (section 5: every cancellation cools down).
    /// Every record of `pid` becomes reclaimable once its cool-down is over.
    pub fn requester_gone(&mut self, pid: u64, now: u64) {
        for slot in 0..PENDING {
            if let Some(entry) = self.pending[slot].filter(|e| e.requester == pid) {
                self.finish(slot);
                self.cool(&entry, false, now);
            }
        }
        for c in self.cooldowns.iter_mut().flatten() {
            if c.requester == pid {
                c.exited = true;
            }
        }
    }

    /// Entries in the table, queued or prompted.
    pub fn pending(&self) -> usize {
        self.pending.iter().flatten().count()
    }

    /// The in-flight deadline, for the caller's wait bound and for tests.
    pub fn deadline(&self) -> Option<u64> {
        self.pending[self.in_flight?]?.deadline
    }

    fn finish(&mut self, slot: usize) -> Option<Entry> {
        if self.in_flight == Some(slot) {
            self.in_flight = None;
        }
        self.pending[slot].take()
    }

    fn record(&self, requester: u64, object: u64) -> Option<usize> {
        self.cooldowns
            .iter()
            .position(|c| c.is_some_and(|c| c.requester == requester && c.object == object))
    }

    fn blocked(&self, requester: u64, object: u64, session: Session, now: u64) -> bool {
        self.record(requester, object)
            .and_then(|i| self.cooldowns[i])
            .is_some_and(|c| {
                now < c.until
                    || (c.explicit >= EXPLICIT_DENY_LIMIT && c.principal == session.principal())
            })
    }

    /// Finds or frees a record for the pair. A record is reusable only when
    /// its cool-down is over, no pending entry has reserved it, and it holds
    /// no explicit deny of a live requester: reuse never resets a live pair's
    /// count, and a record with a session-wide refusal is reclaimed once its
    /// requester has exited (a dead PID never asks again). A full table
    /// denies (fail closed).
    fn reserve(&mut self, requester: u64, object: u64, now: u64) -> bool {
        if self.record(requester, object).is_some() {
            return true;
        }
        let pending = self.pending;
        let free = self.cooldowns.iter().position(|c| match c {
            None => true,
            Some(c) => {
                now >= c.until
                    && (c.explicit == 0 || c.exited)
                    && !pending
                        .iter()
                        .flatten()
                        .any(|e| e.requester == c.requester && e.object == c.object)
            }
        });
        let Some(i) = free else {
            return false;
        };
        self.cooldowns[i] = Some(Cooldown {
            requester,
            object,
            until: 0,
            explicit: 0,
            principal: (0, 0),
            exited: false,
        });
        true
    }

    /// Starts the cool-down of a non-allow outcome; `counted` only for
    /// `verdict` 2. Counts restart with a new session principal.
    fn cool(&mut self, entry: &Entry, counted: bool, now: u64) {
        let Some(c) = self
            .record(entry.requester, entry.object)
            .and_then(|i| self.cooldowns[i].as_mut())
        else {
            return;
        };
        c.until = now.saturating_add(COOLDOWN_TICKS);
        if counted {
            let principal = entry.session.principal();
            if c.principal != principal {
                c.principal = principal;
                c.explicit = 0;
            }
            c.explicit = c.explicit.saturating_add(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PIN: u64 = 9;
    const APP: u64 = 3;
    const OTHER: u64 = 4;
    const OBJ: u64 = 1;
    const REV: u64 = 1;
    /// Distinct epochs, so a decode that swaps them is caught (R1).
    const S: Session = Session {
        key: 0x11,
        user: 7,
        unlock_epoch: 1,
        switch_epoch: 5,
    };
    const READ_UC: u64 = encode_ask(RIGHT_READ, DURATION_UNTIL_CLOSE);

    fn active(_: u64) -> Option<Session> {
        Some(S)
    }

    fn decision(nonce: u64, verdict: u64, rights: u64, duration: u64) -> [u8; DECISION_SIZE] {
        encode_decision(&Decision {
            nonce,
            verdict,
            rights,
            duration,
        })
    }

    /// One queued and prompted entry for `APP`; returns the dialog and nonce.
    fn prompted(ask: u64) -> (Dialog, u64) {
        let mut d = Dialog::new(1, PIN);
        assert_eq!(d.ask(APP, OBJ, REV, ask, S, 0), Asked::Queued);
        let nonce = d.next_prompt().unwrap().nonce;
        d.sent(0);
        (d, nonce)
    }

    fn allow(d: &mut Dialog, nonce: u64, rights: u64, duration: u64, now: u64) -> Decided {
        d.decide(
            PIN,
            &decision(nonce, VERDICT_ALLOW, rights, duration),
            now,
            active,
            |_| true,
        )
    }

    #[test]
    fn default_timing_constants_match_section_6() {
        assert_eq!(DEADLINE_TICKS, 12_000);
        assert_eq!(ANNOUNCE_TICKS, 2_000);
        assert_eq!(KEEPALIVE_MAX, 10);
        assert_eq!(COOLDOWN_TICKS, 6_000);
        assert_eq!(EXPLICIT_DENY_LIMIT, 3);
        assert_eq!(PENDING, 4);
    }

    #[test]
    fn codec_round_trips_and_refuses_wrong_length_tag_and_kind() {
        // A nonce issued by the dialog's own generator, not a literal.
        let (_, nonce) = prompted(READ_UC);
        let p = Prompt {
            nonce,
            requester: APP,
            session_key: S.key,
            user: S.user,
            object: OBJ,
            revision: REV,
            rights: RIGHT_READ,
            duration: DURATION_UNTIL_CLOSE,
        };
        let bytes = encode_prompt(&p);
        assert_eq!(decode_prompt(&bytes), Some(p));
        let dec = Decision {
            nonce,
            verdict: 1,
            rights: 1,
            duration: 1,
        };
        let db = encode_decision(&dec);
        assert_eq!(decode_decision(&db), Some(dec));
        assert_eq!(decode_keepalive(&encode_keepalive(nonce)), Some(nonce));
        // Wrong length, tag or kind.
        assert_eq!(decode_decision(&db[..40]), None);
        assert_eq!(decode_prompt(&bytes[..64]), None);
        let mut bad = db;
        bad[0] ^= 1;
        assert_eq!(decode_decision(&bad), None);
        let mut kind = db;
        kind[8] = KIND_KEEPALIVE as u8;
        assert_eq!(decode_decision(&kind), None);
        assert_eq!(decode_keepalive(&encode_decision(&dec)[..24]), None);
        assert_eq!(decode_prompt(&[0; PROMPT_SIZE]), None);
    }

    #[test]
    fn ask_word_rejects_every_other_bit() {
        assert_eq!(
            decode_ask(READ_UC),
            Some((RIGHT_READ, DURATION_UNTIL_CLOSE))
        );
        assert_eq!(decode_ask(8), None);
        assert_eq!(decode_ask(1 << 16), None);
        assert_eq!(decode_ask(1 << 63), None);
        let mut d = Dialog::new(1, PIN);
        assert_eq!(d.ask(APP, OBJ, REV, 8, S, 0), Asked::BadRequest);
    }

    #[test]
    fn ask_denies_export_zero_rights_and_unknown_duration_with_zero_prompts() {
        let mut d = Dialog::new(1, PIN);
        for ask in [
            encode_ask(RIGHT_READ | RIGHT_EXPORT, DURATION_UNTIL_CLOSE), // D11
            encode_ask(0, DURATION_UNTIL_CLOSE),
            encode_ask(RIGHT_READ, 0),
            encode_ask(RIGHT_READ, 3),
        ] {
            assert_eq!(d.ask(APP, OBJ, REV, ask, S, 0), Asked::Denied);
        }
        assert_eq!(d.pending(), 0);
        assert_eq!(d.next_prompt(), None);
    }

    #[test]
    fn verdict_classification() {
        assert_eq!(classify(1), Verdict::Allow);
        assert_eq!(classify(2), Verdict::ExplicitDeny);
        for v in [0, 3, 4, u64::MAX] {
            assert_eq!(classify(v), Verdict::AutomaticDeny);
        }
    }

    #[test]
    fn allow_validator_refuses_export_even_when_it_is_a_subset() {
        // Codex P2 on #717 §8: OP_ASK already refuses export, so the D10
        // refusal is tested here directly, with export in the request.
        let requested = RIGHT_READ | RIGHT_EXPORT;
        assert!(!allow_valid(
            requested,
            DURATION_SESSION,
            RIGHT_EXPORT,
            DURATION_SESSION
        ));
        assert!(!allow_valid(
            requested,
            DURATION_SESSION,
            RIGHT_READ | RIGHT_EXPORT,
            DURATION_SESSION
        ));
        assert!(allow_valid(
            requested,
            DURATION_SESSION,
            RIGHT_READ,
            DURATION_SESSION
        ));
    }

    #[test]
    fn allow_validator_refuses_empty_widened_and_longer() {
        assert!(!allow_valid(
            RIGHT_READ,
            DURATION_SESSION,
            0,
            DURATION_SESSION
        ));
        // D9: adds RIGHT_WRITE.
        assert!(!allow_valid(
            RIGHT_READ,
            DURATION_SESSION,
            RIGHT_READ | RIGHT_WRITE,
            DURATION_SESSION
        ));
        // D20: Session for an UntilClose request.
        assert!(!allow_valid(
            RIGHT_READ,
            DURATION_UNTIL_CLOSE,
            RIGHT_READ,
            DURATION_SESSION
        ));
        assert!(!allow_valid(RIGHT_READ, DURATION_SESSION, RIGHT_READ, 0));
        assert!(allow_valid(
            RIGHT_READ,
            DURATION_SESSION,
            RIGHT_READ,
            DURATION_UNTIL_CLOSE
        ));
    }

    #[test]
    fn allow_commits_the_decided_subset() {
        // D1.
        let (mut d, nonce) = prompted(encode_ask(RIGHT_READ | RIGHT_WRITE, DURATION_SESSION));
        let out = allow(&mut d, nonce, RIGHT_READ, DURATION_UNTIL_CLOSE, 1);
        assert_eq!(
            out,
            Decided::Grant(
                Grant {
                    requester: APP,
                    object: OBJ,
                    revision: REV,
                    rights: RIGHT_READ,
                    duration: DURATION_UNTIL_CLOSE,
                },
                S
            )
        );
        assert_eq!(d.pending(), 0);
    }

    #[test]
    fn failed_commit_cools_down_without_counting() {
        let (mut d, nonce) = prompted(READ_UC);
        let Decided::Grant(grant, _) = allow(&mut d, nonce, RIGHT_READ, DURATION_UNTIL_CLOSE, 1)
        else {
            panic!("allow must decide a grant");
        };
        d.commit_failed(&grant, 1);
        // B n-a on #854: the cool-down starts, and the explicit count stays 0.
        let c = d.cooldowns[d.record(APP, OBJ).unwrap()].unwrap();
        assert_eq!((c.until, c.explicit), (1 + COOLDOWN_TICKS, 0));
        assert_eq!(d.ask(APP, OBJ, REV, READ_UC, S, 2), Asked::Denied);
        assert_ne!(
            d.ask(APP, OBJ, REV, READ_UC, S, 1 + COOLDOWN_TICKS),
            Asked::Denied
        );
    }

    #[test]
    fn forged_sender_duplicate_and_stale_nonce_are_refused() {
        let (mut d, nonce) = prompted(READ_UC);
        // D4: a process with a send capability that is not the pin.
        let msg = decision(nonce, VERDICT_ALLOW, RIGHT_READ, DURATION_UNTIL_CLOSE);
        assert_eq!(d.decide(OTHER, &msg, 1, active, |_| true), Decided::Refused);
        assert_eq!(d.refused, 1);
        assert!(matches!(
            allow(&mut d, nonce, RIGHT_READ, 1, 1),
            Decided::Grant(_, _)
        ));
        // D5/D6: the nonce was consumed.
        assert_eq!(allow(&mut d, nonce, RIGHT_READ, 1, 2), Decided::Refused);
        // The nonce of a queued, never-prompted entry (0) addresses nothing.
        assert_eq!(d.ask(OTHER, OBJ, REV, READ_UC, S, 2), Asked::Queued);
        let queued = d
            .pending
            .iter()
            .flatten()
            .find(|e| e.requester == OTHER)
            .unwrap()
            .nonce;
        assert_eq!(queued, 0);
        assert_eq!(allow(&mut d, queued, RIGHT_READ, 1, 2), Decided::Refused);
        assert_eq!(d.refused, 3);
    }

    #[test]
    fn nonce_is_consumed_even_when_validation_fails() {
        // D5/D6 (B1): a failed allow, commit re-check or session check uses
        // up the nonce, so a later valid allow with it is stale.
        let failures: [fn(&mut Dialog, u64) -> Decided; 3] = [
            |d, n| allow(d, n, RIGHT_READ | RIGHT_EXPORT, DURATION_UNTIL_CLOSE, 1),
            |d, n| {
                let msg = decision(n, VERDICT_ALLOW, RIGHT_READ, DURATION_UNTIL_CLOSE);
                d.decide(PIN, &msg, 1, active, |_| false)
            },
            |d, n| {
                let msg = decision(n, VERDICT_ALLOW, RIGHT_READ, DURATION_UNTIL_CLOSE);
                d.decide(PIN, &msg, 1, |_| None, |_| true)
            },
        ];
        for fail in failures {
            let (mut d, nonce) = prompted(READ_UC);
            assert_eq!(fail(&mut d, nonce), Decided::Denied(APP));
            assert_eq!(
                allow(&mut d, nonce, RIGHT_READ, DURATION_UNTIL_CLOSE, 2),
                Decided::Refused
            );
            assert_eq!(d.pending(), 0);
        }
    }

    #[test]
    fn automatic_outcomes_cool_down_but_never_count() {
        // B2: only verdict 2 counts toward the session refusal (R6 on #748);
        // every other outcome still starts the cool-down at `now`.
        let outcomes: [fn(&mut Dialog, u64) -> u64; 5] = [
            |d, _| {
                d.tick(DEADLINE_TICKS, active);
                DEADLINE_TICKS
            },
            |d, _| {
                let relocked = |_| {
                    Some(Session {
                        unlock_epoch: 2,
                        ..S
                    })
                };
                d.tick(1, relocked);
                1
            },
            |d, _| {
                d.dialog_closed(1);
                1
            },
            |d, n| {
                allow(d, n, RIGHT_READ | RIGHT_EXPORT, DURATION_UNTIL_CLOSE, 1);
                1
            },
            |d, n| {
                let msg = decision(n, VERDICT_ALLOW, RIGHT_READ, DURATION_UNTIL_CLOSE);
                d.decide(PIN, &msg, 1, active, |_| false);
                1
            },
        ];
        for outcome in outcomes {
            let (mut d, nonce) = prompted(READ_UC);
            let now = outcome(&mut d, nonce);
            assert_eq!(d.pending(), 0);
            let c = d.cooldowns[d.record(APP, OBJ).unwrap()].unwrap();
            assert_eq!(c.explicit, 0);
            assert_eq!(c.until, now + COOLDOWN_TICKS);
        }
    }

    #[test]
    fn non_allow_verdicts_never_grant_and_only_verdict_2_counts() {
        // D2 and D21: automatic denies carry a passing rights subset.
        for (verdict, counted) in [(2, 1), (0, 0), (7, 0)] {
            let (mut d, nonce) = prompted(READ_UC);
            let msg = decision(nonce, verdict, RIGHT_READ, DURATION_UNTIL_CLOSE);
            assert_eq!(
                d.decide(PIN, &msg, 1, active, |_| true),
                Decided::Denied(APP)
            );
            let c = d.cooldowns[d.record(APP, OBJ).unwrap()].unwrap();
            assert_eq!(c.explicit, counted);
            assert_eq!(c.until, 1 + COOLDOWN_TICKS);
        }
    }

    #[test]
    fn widened_export_and_longer_allow_are_denied() {
        // D9, D20.
        for (rights, duration) in [
            (RIGHT_READ | RIGHT_WRITE, DURATION_UNTIL_CLOSE),
            (RIGHT_READ, DURATION_SESSION),
            (RIGHT_READ | RIGHT_EXPORT, DURATION_UNTIL_CLOSE),
        ] {
            let (mut d, nonce) = prompted(READ_UC);
            assert_eq!(
                allow(&mut d, nonce, rights, duration, 1),
                Decided::Denied(APP)
            );
        }
    }

    #[test]
    fn commit_recheck_and_session_change_deny() {
        // D12 (revision changed) via the caller's commit re-check.
        let (mut d, nonce) = prompted(READ_UC);
        let msg = decision(nonce, VERDICT_ALLOW, RIGHT_READ, DURATION_UNTIL_CLOSE);
        assert_eq!(
            d.decide(PIN, &msg, 1, active, |_| false),
            Decided::Denied(APP)
        );
        // Session changed at the commit (unlock_epoch only).
        let (mut d, nonce) = prompted(READ_UC);
        let msg = decision(nonce, VERDICT_ALLOW, RIGHT_READ, DURATION_UNTIL_CLOSE);
        let relocked = |_| {
            Some(Session {
                unlock_epoch: 2,
                ..S
            })
        };
        assert_eq!(
            d.decide(PIN, &msg, 1, relocked, |_| true),
            Decided::Denied(APP)
        );
    }

    #[test]
    fn deadline_denies_and_keepalive_extends_at_most_ten_times() {
        let (mut d, nonce) = prompted(READ_UC);
        assert_eq!(d.deadline(), Some(DEADLINE_TICKS));
        // D17: wrong sender and stale nonce leave the deadline unchanged.
        assert!(!d.keepalive(OTHER, &encode_keepalive(nonce), 5, active));
        assert!(!d.keepalive(PIN, &encode_keepalive(nonce + 1), 5, active));
        assert_eq!(d.deadline(), Some(DEADLINE_TICKS));
        for n in 1..=u64::from(KEEPALIVE_MAX) {
            assert!(d.keepalive(PIN, &encode_keepalive(nonce), n, active));
            assert_eq!(d.deadline(), Some(n + DEADLINE_TICKS));
        }
        assert!(!d.keepalive(PIN, &encode_keepalive(nonce), 20, active));
        assert_eq!(d.deadline(), Some(10 + DEADLINE_TICKS));
        assert_eq!(d.refused, 3);
        // D3: at the deadline the entry is denied; a late decision is stale.
        let end = 10 + DEADLINE_TICKS;
        assert_eq!(d.tick(end - 1, active), [None; PENDING]);
        assert_eq!(d.tick(end, active)[0], Some(APP));
        assert_eq!(allow(&mut d, nonce, RIGHT_READ, 1, end), Decided::Refused);
    }

    #[test]
    fn test_deadline_only_shortens_and_denies_at_its_end() {
        for (ticks, expected) in [(0, DEADLINE_TICKS), (300, 300), (u64::MAX, DEADLINE_TICKS)] {
            let mut d = Dialog::new(1, PIN).with_test_deadline(ticks);
            assert_eq!(d.ask(APP, OBJ, REV, READ_UC, S, 0), Asked::Queued);
            let nonce = d.next_prompt().expect("prompt").nonce;
            d.sent(0);
            assert_eq!(d.deadline(), Some(expected));
            // A keepalive extends by the same (shortened) period only.
            assert!(d.keepalive(PIN, &encode_keepalive(nonce), 1, active));
            assert_eq!(d.deadline(), Some(1 + expected));
            assert_eq!(d.tick(expected, active), [None; PENDING]);
            assert_eq!(d.tick(1 + expected, active)[0], Some(APP));
            assert_eq!(
                allow(&mut d, nonce, RIGHT_READ, 1, 1 + expected),
                Decided::Refused
            );
        }
    }

    #[test]
    fn keepalive_and_decision_refused_before_send_and_after_expiry() {
        let mut d = Dialog::new(1, PIN);
        d.ask(APP, OBJ, REV, READ_UC, S, 0);
        let nonce = d.next_prompt().unwrap().nonce;
        // The deadline starts only when the send succeeded.
        assert!(!d.keepalive(PIN, &encode_keepalive(nonce), 0, active));
        assert_eq!(allow(&mut d, nonce, RIGHT_READ, 1, 0), Decided::Refused);
        d.sent(0);
        assert_eq!(
            allow(&mut d, nonce, RIGHT_READ, 1, DEADLINE_TICKS),
            Decided::Refused
        );
    }

    #[test]
    fn one_prompt_in_flight_and_queued_nonce_refused() {
        // D16 and D15.
        let mut d = Dialog::new(1, PIN);
        assert_eq!(d.ask(APP, OBJ, REV, READ_UC, S, 0), Asked::Queued);
        assert_eq!(d.ask(APP, OBJ, REV, READ_UC, S, 0), Asked::Denied);
        assert_eq!(d.ask(OTHER, OBJ, REV, READ_UC, S, 0), Asked::Queued);
        let first = d.next_prompt().unwrap();
        assert_eq!(first.requester, APP);
        d.sent(0);
        assert_eq!(d.next_prompt(), None);
        // A guessed nonce for the queued entry is refused.
        assert_eq!(
            allow(&mut d, first.nonce + 1, RIGHT_READ, 1, 1),
            Decided::Refused
        );
        assert!(matches!(
            allow(&mut d, first.nonce, RIGHT_READ, 1, 1),
            Decided::Grant(_, _)
        ));
        let second = d.next_prompt().unwrap();
        assert_eq!(second.requester, OTHER);
        assert!(second.nonce > first.nonce);
        assert_eq!(second.nonce >> COUNTER_BITS, 1);
    }

    #[test]
    fn pending_table_full_denies() {
        // D14.
        let mut d = Dialog::new(1, PIN);
        for pid in 10..10 + PENDING as u64 {
            assert_eq!(d.ask(pid, OBJ, REV, READ_UC, S, 0), Asked::Queued);
        }
        assert_eq!(d.ask(99, OBJ, REV, READ_UC, S, 0), Asked::Denied);
    }

    #[test]
    fn dialog_exit_denies_all_and_closes_the_route() {
        // D7.
        let mut d = Dialog::new(1, PIN);
        d.ask(APP, OBJ, REV, READ_UC, S, 0);
        d.ask(OTHER, OBJ, REV, READ_UC, S, 0);
        let nonce = d.next_prompt().unwrap().nonce;
        d.sent(0);
        let denied = d.dialog_closed(1);
        assert_eq!(denied.iter().flatten().count(), 2);
        assert_eq!(d.ask(20, 2, REV, READ_UC, S, 2), Asked::Denied);
        assert_eq!(d.next_prompt(), None);
        assert_eq!(allow(&mut d, nonce, RIGHT_READ, 1, 2), Decided::Refused);
        // Pin 0: no dialog was ever pinned.
        assert_eq!(
            Dialog::new(1, 0).ask(APP, OBJ, REV, READ_UC, S, 0),
            Asked::Denied
        );
    }

    #[test]
    fn requester_exit_makes_a_late_decision_stale() {
        // D8.
        let (mut d, nonce) = prompted(READ_UC);
        d.requester_gone(APP, 1);
        assert_eq!(d.pending(), 0);
        assert_eq!(allow(&mut d, nonce, RIGHT_READ, 1, 1), Decided::Refused);
        // B note: the cancellation starts the cool-down, uncounted.
        let c = d.cooldowns[d.record(APP, OBJ).unwrap()].unwrap();
        assert_eq!((c.until, c.explicit), (1 + COOLDOWN_TICKS, 0));
    }

    #[test]
    fn session_record_decodes_in_wire_order() {
        // [key, user, state, unlock_epoch, switch_epoch]; S's epochs differ,
        // so swapping them fails this equality.
        let record = [
            S.key,
            S.user,
            SESSION_ACTIVE,
            S.unlock_epoch,
            S.switch_epoch,
        ];
        assert_eq!(Session::from_record(record), Some(S));
        let swapped = [
            S.key,
            S.user,
            SESSION_ACTIVE,
            S.switch_epoch,
            S.unlock_epoch,
        ];
        assert_ne!(Session::from_record(swapped), Some(S));
        assert_ne!(S.unlock_epoch, S.switch_epoch);
    }

    #[test]
    fn session_record_other_than_active_or_unbound_is_none() {
        for state in [0, 2, 3, 4, u64::MAX] {
            let record = [S.key, S.user, state, S.unlock_epoch, S.switch_epoch];
            assert_eq!(Session::from_record(record), None);
        }
        assert_eq!(
            Session::from_record([0, S.user, SESSION_ACTIVE, 1, 5]),
            None
        );
        assert_eq!(Session::from_record([S.key, 0, SESSION_ACTIVE, 1, 5]), None);
    }

    #[test]
    fn resume_ignores_unlock_epoch_only() {
        // U1: same key, user and switch_epoch resume after lock and unlock.
        assert!(S.resumes(Session {
            unlock_epoch: 2,
            ..S
        }));
        for changed in [
            Session { key: 0x12, ..S },
            Session { user: 8, ..S },
            Session {
                switch_epoch: 6,
                ..S
            },
        ] {
            assert!(!S.resumes(changed));
        }
    }

    #[test]
    fn unsent_prompt_is_denied_and_unblocks_the_queue() {
        // B note: a send failure other than Revoked/Closed fails closed.
        let mut d = Dialog::new(1, PIN);
        d.ask(APP, OBJ, REV, READ_UC, S, 0);
        d.ask(OTHER, OBJ, REV, READ_UC, S, 0);
        let nonce = d.next_prompt().unwrap().nonce;
        assert_eq!(d.send_failed(3), Some(APP));
        assert_eq!(allow(&mut d, nonce, RIGHT_READ, 1, 3), Decided::Refused);
        let c = d.cooldowns[d.record(APP, OBJ).unwrap()].unwrap();
        assert_eq!((c.until, c.explicit), (3 + COOLDOWN_TICKS, 0));
        // The queue moves on; a sent prompt is not cancelled by this path.
        assert_eq!(d.next_prompt().unwrap().requester, OTHER);
        d.sent(3);
        assert_eq!(d.send_failed(4), None);
        assert_eq!(d.pending(), 1);
        assert_eq!(Dialog::new(1, PIN).send_failed(0), None);
    }

    #[test]
    fn epoch_wider_than_the_nonce_field_closes_the_route() {
        // B note: `epoch << COUNTER_BITS` must not truncate silently.
        let widest = (1u64 << (u64::BITS - COUNTER_BITS)) - 1;
        assert_eq!(
            Dialog::new(widest, PIN).ask(APP, OBJ, REV, READ_UC, S, 0),
            Asked::Queued
        );
        for epoch in [widest + 1, u64::MAX] {
            let mut d = Dialog::new(epoch, PIN);
            assert_eq!(d.ask(APP, OBJ, REV, READ_UC, S, 0), Asked::Denied);
            assert_eq!(d.next_prompt(), None);
        }
    }

    #[test]
    fn counted_records_are_kept_while_live_and_reclaimed_after_exit() {
        // B note: records with counts are never reused for a live requester
        // (no count reset), and a refused pair's record is reclaimed once its
        // requester has exited.
        let mut d = Dialog::new(1, PIN);
        for (i, record) in d.cooldowns.iter_mut().enumerate() {
            *record = Some(Cooldown {
                requester: 100 + i as u64,
                object: OBJ,
                until: 0,
                explicit: if i == 0 { 1 } else { EXPLICIT_DENY_LIMIT },
                principal: S.principal(),
                exited: false,
            });
        }
        assert_eq!(d.ask(APP, OBJ, REV, READ_UC, S, 1), Asked::Denied);
        assert_eq!(d.pending(), 0);
        // The pair with one counted deny keeps its count while it lives.
        assert_eq!(d.ask(100, OBJ, REV, READ_UC, S, 1), Asked::Queued);
        assert_eq!(d.cooldowns[0].unwrap().explicit, 1);
        // An exited requester's refusal record is reclaimed (its cool-down,
        // until 0, is over).
        d.requester_gone(101, 1);
        assert_eq!(d.ask(APP, OBJ, REV, READ_UC, S, 2), Asked::Queued);
        assert_eq!(d.record(101, OBJ), None);
        let c = d.cooldowns[d.record(APP, OBJ).unwrap()].unwrap();
        assert_eq!((c.explicit, c.exited), (0, false));
    }

    #[test]
    fn lock_and_unlock_between_rounds_cancels_in_flight_and_queued() {
        // D19: only unlock_epoch advances.
        let mut d = Dialog::new(1, PIN);
        d.ask(APP, OBJ, REV, READ_UC, S, 0);
        d.ask(OTHER, OBJ, REV, READ_UC, S, 0);
        let nonce = d.next_prompt().unwrap().nonce;
        d.sent(0);
        let relocked = |_| {
            Some(Session {
                unlock_epoch: 2,
                ..S
            })
        };
        let denied = d.tick(1, relocked);
        assert_eq!(denied.iter().flatten().count(), 2);
        assert_eq!(allow(&mut d, nonce, RIGHT_READ, 1, 2), Decided::Refused);
        // A session that is no longer Active cancels as well.
        let mut d = Dialog::new(1, PIN);
        d.ask(APP, OBJ, REV, READ_UC, S, 0);
        assert_eq!(d.tick(1, |_| None)[0], Some(APP));
    }

    fn deny_once(d: &mut Dialog, verdict: u64, now: u64) {
        assert_eq!(d.ask(APP, OBJ, REV, READ_UC, S, now), Asked::Queued);
        let nonce = d.next_prompt().unwrap().nonce;
        d.sent(now);
        let msg = decision(nonce, verdict, RIGHT_READ, DURATION_UNTIL_CLOSE);
        assert_eq!(
            d.decide(PIN, &msg, now, active, |_| true),
            Decided::Denied(APP)
        );
    }

    #[test]
    fn cooldown_and_three_explicit_denies() {
        // D18.
        let mut d = Dialog::new(1, PIN);
        let mut now = 0;
        for _ in 0..2 {
            deny_once(&mut d, VERDICT_DENY, now);
            assert_eq!(d.ask(APP, OBJ, REV, READ_UC, S, now + 1), Asked::Denied);
            now += COOLDOWN_TICKS;
        }
        // After two counted denies the pair is prompted again.
        deny_once(&mut d, VERDICT_DENY, now);
        now += COOLDOWN_TICKS;
        assert_eq!(d.ask(APP, OBJ, REV, READ_UC, S, now), Asked::Denied);
        // Another object of the same requester is unaffected.
        assert_eq!(d.ask(APP, 2, REV, READ_UC, S, now), Asked::Queued);
        // The refusal ends with the session principal.
        let next = Session { key: 0x12, ..S };
        let mut fresh = Dialog::new(1, PIN);
        fresh.cooldowns = d.cooldowns;
        assert_eq!(fresh.ask(APP, OBJ, REV, READ_UC, next, now), Asked::Queued);
    }

    #[test]
    fn automatic_denies_never_refuse_the_session() {
        let mut d = Dialog::new(1, PIN);
        let mut now = 0;
        for verdict in [0, 9, 0, 9] {
            deny_once(&mut d, verdict, now);
            now += COOLDOWN_TICKS;
        }
        // A timeout is not counted either.
        assert_eq!(d.ask(APP, OBJ, REV, READ_UC, S, now), Asked::Queued);
        d.next_prompt().unwrap();
        d.sent(now);
        d.tick(now + DEADLINE_TICKS, active);
        now += DEADLINE_TICKS + COOLDOWN_TICKS;
        assert_eq!(d.ask(APP, OBJ, REV, READ_UC, S, now), Asked::Queued);
    }

    #[test]
    fn cooldown_records_are_reserved_while_pending() {
        // Every pending entry holds its record, so an outcome always cools.
        let mut d = Dialog::new(1, PIN);
        for pid in 10..10 + PENDING as u64 {
            d.ask(pid, OBJ, REV, READ_UC, S, 0);
        }
        let denied = d.dialog_closed(5);
        for pid in denied.iter().flatten() {
            let c = d.cooldowns[d.record(*pid, OBJ).unwrap()].unwrap();
            assert_eq!(c.until, 5 + COOLDOWN_TICKS);
        }
    }
}
