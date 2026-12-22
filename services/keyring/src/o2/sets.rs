//! The A/B slot sets of ADR item 6 (S-ADR #1056 item 3): selection before
//! UNLOCK, resume or abort on the first writable mount after UNLOCK, the
//! freeze while two sets exist, and the `O2STATE01` of a set write. Pure
//! logic over the bytes the sign-in service reads from domain 2 and writes there
//! as one object per side (ADR-SIGN-IN-RECORD-SIDES-20261222); the
//! AEAD and the TPM policy stay the authenticity check.

use super::records::{set_digests, State};
use super::O2Error;
use core::cmp::Ordering;

/// One side's four slots in slot order `O2STATE01`, `O2SEAL02`, `O2APPR01`,
/// `O2RCV01`, as read from domain 2; `None` is an empty slot.
pub type Slots<'a> = [Option<&'a [u8]>; 4];

/// Order in which the records of a set are made: `O2STATE01` last, because it
/// holds the digests of the other three. One write stores all four.
pub const COMMIT_ORDER: [usize; 4] = [1, 2, 3, 0];

/// A slot set. Neither side has a fixed role.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    A,
    B,
}

impl Side {
    pub fn other(self) -> Self {
        match self {
            Side::A => Side::B,
            Side::B => Side::A,
        }
    }
}

/// What the first writable mount after UNLOCK does before any other domain-1
/// or domain-2 write (the pre-UNLOCK mount does neither).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pending {
    /// One complete set and an empty other side.
    None,
    /// Delete every occupied slot of this side, one TRANSACT of at most four
    /// `SUB_DELETE`s: an incomplete set, or a newer complete set that is not
    /// current.
    Abort(Side),
    /// A current newer set: init runs the PURGE if the domain-1 key-state
    /// history is not empty, then the promotion, which deletes the older set
    /// on this side.
    Resume(Side),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub side: Side,
    pub state: State,
    pub pending: Pending,
}

/// Selection (pre-UNLOCK, read-only). Incomplete sets are ignored. With one
/// complete set, it is current. With two, the newer one (higher `set_seq`)
/// is current only if its `d1_revision` equals `d1_revision`, the content
/// revision of the domain-1 key-state export (`Version.revision`); otherwise
/// the older one is. There is no fallback: if the current set fails AEAD or
/// the TPM policy, recovery follows and the other set is never tried.
///
/// `NoSet`: no complete set, or two with the same `set_seq`. `Account`: a
/// complete set of another account. A present but unreadable publication
/// record propagates its decode error and never schedules a deletion.
pub fn select(a: &Slots, b: &Slots, account: u64, d1_revision: u64) -> Result<Selection, O2Error> {
    let abort_if = |slots: &Slots, side| match occupied(slots) {
        true => Pending::Abort(side),
        false => Pending::None,
    };
    let (side, state, pending) = match (complete(a, account)?, complete(b, account)?) {
        (None, None) => return Err(O2Error::NoSet),
        (Some(s), None) => (Side::A, s, abort_if(b, Side::B)),
        (None, Some(s)) => (Side::B, s, abort_if(a, Side::A)),
        (Some(sa), Some(sb)) => {
            let ((newer, n), (older, o)) = match sa.set_seq.cmp(&sb.set_seq) {
                Ordering::Greater => ((Side::A, sa), (Side::B, sb)),
                Ordering::Less => ((Side::B, sb), (Side::A, sa)),
                Ordering::Equal => return Err(O2Error::NoSet),
            };
            if n.d1_revision == d1_revision {
                (newer, n, Pending::Resume(older))
            } else {
                (older, o, Pending::Abort(newer))
            }
        }
    };
    Ok(Selection {
        side,
        state,
        pending,
    })
}

/// Freeze: while both sides hold a record (two sets, complete or being
/// staged), init refuses with `Busy` every write except the staging,
/// promotion or deletion of the set in progress and a rotation's own
/// domain-1 key-state export.
pub fn frozen(a: &Slots, b: &Slots) -> bool {
    occupied(a) && occupied(b)
}

/// The `O2STATE01` of a set write into the free side: `next` with `set_seq`
/// one above the current set's and the digests of the exact encoded records.
/// `seal`, `approvals` and `rcv` are made first and this record last
/// ([`COMMIT_ORDER`]); a record that does not change is copied byte for byte.
/// Selection errors propagate from [`select`], including `NoSet` when neither
/// side is complete or the sequences tie. With a selected set, an occupied
/// second side requires recovery first and returns `Busy`.
/// `next.d1_revision` is `d1_revision` (an ordinary write) or one above it (a
/// rotation, S-ADR #1056 item 3); any other value is a caller bug: `Format`.
pub fn stage(
    a: &Slots,
    b: &Slots,
    d1_revision: u64,
    next: State,
    seal: &[u8],
    approvals: &[u8],
    rcv: &[u8],
) -> Result<(Side, State), O2Error> {
    if next.d1_revision != d1_revision && Some(next.d1_revision) != d1_revision.checked_add(1) {
        return Err(O2Error::Format);
    }
    let current = select(a, b, next.account, d1_revision)?;
    if current.pending != Pending::None {
        return Err(O2Error::Busy);
    }
    let set_seq = current
        .state
        .set_seq
        .checked_add(1)
        .ok_or(O2Error::Format)?;
    let state = State::new(State {
        set_seq,
        set_digests: set_digests(seal, approvals, rcv),
        ..next
    })?;
    Ok((current.side.other(), state))
}

fn complete(slots: &Slots, account: u64) -> Result<Option<State>, O2Error> {
    let [state, seal, approvals, rcv] = *slots;
    // Publication is last. A present state with an unknown format is not
    // evidence of an interrupted write, even if another slot is missing.
    let state = state.map(State::decode).transpose()?;
    match (state, seal, approvals, rcv) {
        (Some(s), Some(seal), Some(approvals), Some(rcv)) if s.completes(seal, approvals, rcv) => {
            if s.account != account {
                return Err(O2Error::Account);
            }
            Ok(Some(s))
        }
        _ => Ok(None),
    }
}

fn occupied(slots: &Slots) -> bool {
    slots.iter().any(Option::is_some)
}
