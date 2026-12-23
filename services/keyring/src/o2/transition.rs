//! The counter rules of ADR item 4 (power-loss-safe transition): the raise
//! after every successful unseal, the cleanup set write, the precondition of
//! a secret change, a rotation of `U` and the approval of a next state, and
//! the approvals of an abandonment. Each set write is the item-6 set write of
//! [`super::sets`]; this module decides its `O2APPR01`. Whether an
//! abandonment is allowed at all (R's record of a rejected update, a TSS that
//! is not stricter, or recovery) is the trust-state check's decision.

use super::records::{Approval, Approvals, Branch, APPROVALS_MAX};
use super::{O2Error, DIGEST_BYTES};

/// No rule signs a bound more than two above the counter: a next state and a
/// secret change at `k+1`, an abandonment at `k+2`.
const MAX_AHEAD: u64 = 2;

/// The epoch counter of ADR item 1.
pub trait EpochCounter {
    /// `TPM2_NV_Read` of the epoch index.
    fn read(&mut self) -> Result<u64, O2Error>;
    /// EPOCH_ADVANCE: one `TPM2_NV_Increment` under the EAO's `PolicySecret`.
    fn advance(&mut self) -> Result<(), O2Error>;
}

/// The state this boot unsealed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Booted {
    pub branch: Branch,
    pub pcr7: [u8; DIGEST_BYTES],
    /// The current blob generation.
    pub generation: u32,
}

impl Booted {
    pub fn approves(&self, a: &Approval) -> bool {
        (a.branch, a.pcr7, a.generation) == (self.branch, self.pcr7, self.generation)
    }
}

/// After every successful unseal: moves the counter up to the highest bound
/// among the live approvals (bound at least the counter) for the booted
/// state, and returns the counter. Idempotent: after a power loss the next
/// unseal reads the counter again and finishes the raise. A bound more than
/// two above the counter was signed outside the rules (open item
/// O2-STAGED); it is refused with `Format` and the counter does not move.
/// `Busy`: the counter is below the bound although every increment reported
/// success.
/// The caller must not continue as if raised (J N1 on #1105): no cleanup set
/// write, and the error is reported, because `A_k` stays live.
pub fn raise_counter(
    tpm: &mut impl EpochCounter,
    approvals: &Approvals,
    booted: &Booted,
) -> Result<u64, O2Error> {
    let start = tpm.read()?;
    let target = approvals
        .entries()
        .iter()
        .filter(|a| booted.approves(a) && a.bound >= start)
        .map(|a| a.bound)
        .max()
        .unwrap_or(start);
    if target - start > MAX_AHEAD {
        return Err(O2Error::Format);
    }
    for _ in start..target {
        tpm.advance()?;
    }
    let counter = tpm.read()?;
    if counter < target {
        return Err(O2Error::Busy);
    }
    Ok(counter)
}

/// The cleanup set write, after the raise and after any resume or abort of
/// item 6: keeps every approval whose bound is at least the counter. `None`
/// when nothing is dropped, so no set write is needed.
pub fn cleanup(approvals: &Approvals, counter: u64) -> Result<Option<Approvals>, O2Error> {
    let all = approvals.entries();
    if all.iter().all(|a| a.bound >= counter) {
        return Ok(None);
    }
    collect(all.iter().filter(|a| a.bound >= counter)).map(Some)
}

/// Precondition of a secret change, a rotation of `U` and the approval of a
/// next state (decision on J's B5): every bound equals the counter.
/// Otherwise `Busy`: the cleanup runs first, or, while a transition is
/// pending, it must complete or be abandoned.
pub fn settled(approvals: &Approvals, counter: u64) -> Result<(), O2Error> {
    match approvals.entries().iter().all(|a| a.bound == counter) {
        true => Ok(()),
        false => Err(O2Error::Busy),
    }
}

/// Item 4 step 1: the current approvals and `next`, the approvals of
/// `S_k+1`, each signed with bound `k+1` for the blob generation that all
/// current approvals name (J R1 on #1105: an `A_k+1` for an older blob would
/// survive the increment and open that blob in a restored image, R-O2-1).
/// `next` has every branch once: with one missing, a start in that phase would
/// refuse the right secret.
pub fn approve_next(
    current: &Approvals,
    counter: u64,
    next: &[Approval],
) -> Result<Approvals, O2Error> {
    settled(current, counter)?;
    let bound = counter.checked_add(1).ok_or(O2Error::Format)?;
    let all = current.entries();
    let generation = all.first().ok_or(O2Error::Format)?.generation;
    let names = |b: &Branch| {
        let mut same = next.iter().filter(|a| a.pcr7 == next[0].pcr7);
        same.any(|a| a.branch == *b)
    };
    if next.len() != Branch::ALL.len()
        || !Branch::ALL.iter().all(names)
        || all.iter().any(|a| a.generation != generation)
        || next
            .iter()
            .any(|a| a.bound != bound || a.generation != generation)
    {
        return Err(O2Error::Format);
    }
    collect(current.entries().iter().chain(next))
}

/// Item 4 step 4: `A_k` and `resigned` (`A'_k`, the states of `A_k` signed
/// again with bound `k+2`) in place of `A_k+1`. The raise then increments
/// twice: `k+1` revokes `A_k`, `k+2` revokes `A_k+1`. `Busy` unless a
/// transition is pending and the counter still equals `k`, the bound of
/// `A_k` (`S_k+1` was never unsealed).
pub fn abandon(
    current: &Approvals,
    counter: u64,
    resigned: &[Approval],
) -> Result<Approvals, O2Error> {
    let all = current.entries();
    let next = counter.checked_add(1).ok_or(O2Error::Format)?;
    let bound = counter.checked_add(2).ok_or(O2Error::Format)?;
    let pending = all.iter().any(|a| a.bound == next);
    if !pending || all.iter().any(|a| a.bound != counter && a.bound != next) {
        return Err(O2Error::Busy);
    }
    let kept = || all.iter().filter(|a| a.bound == counter);
    let again = |r: &Approval| {
        kept().any(|a| (a.branch, a.pcr7, a.generation) == (r.branch, r.pcr7, r.generation))
    };
    // Approvals::new rejects duplicate states at a given bound. Equal
    // cardinality and membership therefore cover every retained state once.
    if resigned.is_empty()
        || resigned.len() != kept().count()
        || resigned.iter().any(|r| r.bound != bound || !again(r))
    {
        return Err(O2Error::Format);
    }
    collect(kept().chain(resigned))
}

fn collect<'a>(mut entries: impl Iterator<Item = &'a Approval>) -> Result<Approvals, O2Error> {
    let first = *entries.next().ok_or(O2Error::Format)?;
    let mut list = [first; APPROVALS_MAX];
    let mut n = 1;
    for a in entries {
        *list.get_mut(n).ok_or(O2Error::Format)? = *a;
        n += 1;
    }
    Approvals::new(&list[..n])
}
