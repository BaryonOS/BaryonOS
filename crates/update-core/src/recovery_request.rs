//! The request for one start of the recovery image (issue #1832, D1;
//! ADR-O2-RECOVERY-20261210). It holds no secret and no right: whoever writes the
//! block gets one start of a recovery image that qualifies, and nothing else.
use crate::trial::{
    requested_plan, FloorRecord, Handover, Identity, Marker, Mode, Observation, Outcome, Plan,
    SlotView, Tpm, TrialRecord, TrialState,
};
use crate::{sha256, SECTOR};

pub const REQUEST_MAGIC: [u8; 8] = *b"BOSRECV1";
const CONTENT: usize = 16;
const END: usize = CONTENT + 32;

/// The first sector of the block; `generation` is that of the store header.
pub fn encode(generation: u64) -> [u8; SECTOR] {
    let mut b = [0; SECTOR];
    b[..8].copy_from_slice(&REQUEST_MAGIC);
    b[8..CONTENT].copy_from_slice(&generation.to_le_bytes());
    let digest = sha256(&b[..CONTENT]);
    b[CONTENT..END].copy_from_slice(&digest);
    b
}

/// The generation in a whole request. The digest finds a torn write; it proves no origin.
pub fn decode(sector: &[u8; SECTOR]) -> Option<u64> {
    let generation = u64::from_le_bytes(sector[8..CONTENT].try_into().unwrap());
    (*sector == encode(generation)).then_some(generation)
}

/// The plan of a requested recovery start, or `None`: then the ordinary `plan` goes on.
/// In both cases the loader erases the block before the handover.
///
/// `generation` is that of the header in sector 0, 0 when that is unusable. Only a start
/// that would run the confirmed release and write nothing can be replaced, so a request
/// never touches a trial, a held trial or an unfinished raise of the floor.
pub fn requested(
    request: &[u8; SECTOR],
    generation: u64,
    obs: &Observation,
    plan: &Plan,
    recovery: &[Option<SlotView>; 2],
    min_recovery: u64,
) -> Option<Plan> {
    if generation == 0 || decode(request) != Some(generation) {
        return None;
    }
    let Tpm::Ready(anchor) = obs.tpm else {
        return None;
    };
    let Outcome::Handover(Handover {
        version,
        digest,
        mode: Mode::KnownGood,
        ..
    }) = plan.outcome
    else {
        return None;
    };
    let record = FloorRecord::decode(&anchor.floor?)?;
    let trial = TrialRecord::decode(&anchor.trial?)?;
    let held = plan.markers.iter().any(|m| {
        matches!(
            m,
            Marker::RecoveryNotInstalled(_) | Marker::RecoveryUnconfirmed(_)
        )
    });
    let settled = anchor.identity == Identity::Verified
        && plan.writes.is_empty()
        && !held
        && trial.state != TrialState::Pending
        && record.floor == version
        && (record.last_generation == 0 || record.last_digest == digest)
        && obs.uefi_floor == version;
    if !settled {
        return None;
    }
    requested_plan(version, recovery, min_recovery)
}
