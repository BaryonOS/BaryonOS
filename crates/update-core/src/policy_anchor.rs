//! Canonical TEST-only anchor and transition identity for ADR-B03K3.
//!
//! This module defines bytes and fail-closed decisions, not a persistent backend.
//! Callers still need an authorised loader-only ingress, durable atomic compare-and-swap,
//! independent readback and native cut/replay evidence.

use crate::policy_envelope::{
    validate_successor, PolicyReject, VerifiedPolicy, EXPERIMENTAL_TARGET,
};
use crate::MAX_IMAGE_LEN;
use sha2::{Digest, Sha256};

pub const ANCHOR_MAGIC: [u8; 8] = *b"B03ANC01";
pub const ANCHOR_FORMAT_VERSION: u16 = 1;
pub const ANCHOR_LEN: usize = 120;
pub const TRANSITION_DOMAIN: [u8; 8] = *b"B03TXN01";
/// Domain of a policy-only transition (B04: a newer policy is committed on
/// sight, before any image is chosen). Distinct from `TRANSITION_DOMAIN`.
pub const POLICY_TRANSITION_DOMAIN: [u8; 8] = *b"B03TXP01";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnchorReject {
    Format,
    Target,
    Revision,
    Policy,
    Floor,
    Operation,
    Predecessor,
    Conflict,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    A = 0,
    B = 1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommitState {
    Predecessor,
    Successor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PolicyAnchor {
    revision: u64,
    policy_version: u64,
    image_floor: u64,
    policy_digest: [u8; 32],
    last_transition: [u8; 32],
}

impl PolicyAnchor {
    /// Construct the one explicitly pinned synthetic bootstrap state.
    pub fn test_bootstrap(
        policy_version: u64,
        policy_digest: [u8; 32],
        image_floor: u64,
    ) -> Result<Self, AnchorReject> {
        if policy_version == 0 || image_floor == 0 || policy_digest == [0; 32] {
            return Err(AnchorReject::Format);
        }
        Ok(Self {
            revision: 1,
            policy_version,
            image_floor,
            policy_digest,
            last_transition: [0; 32],
        })
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn policy_version(&self) -> u64 {
        self.policy_version
    }

    pub fn image_floor(&self) -> u64 {
        self.image_floor
    }

    pub fn policy_digest(&self) -> [u8; 32] {
        self.policy_digest
    }

    pub fn last_transition(&self) -> [u8; 32] {
        self.last_transition
    }

    pub fn successor(
        &self,
        policy_version: u64,
        policy_digest: [u8; 32],
        image_floor: u64,
        transition: [u8; 32],
    ) -> Result<Self, AnchorReject> {
        let revision = self.revision.checked_add(1).ok_or(AnchorReject::Revision)?;
        if policy_version <= self.policy_version || policy_digest == [0; 32] {
            return Err(AnchorReject::Policy);
        }
        if image_floor < self.image_floor || image_floor == 0 {
            return Err(AnchorReject::Floor);
        }
        if transition == [0; 32] {
            return Err(AnchorReject::Operation);
        }
        Ok(Self {
            revision,
            policy_version,
            image_floor,
            policy_digest,
            last_transition: transition,
        })
    }

    pub fn encode(&self) -> [u8; ANCHOR_LEN] {
        let mut out = [0u8; ANCHOR_LEN];
        out[..8].copy_from_slice(&ANCHOR_MAGIC);
        out[8..10].copy_from_slice(&ANCHOR_FORMAT_VERSION.to_le_bytes());
        out[16..32].copy_from_slice(&EXPERIMENTAL_TARGET);
        out[32..40].copy_from_slice(&self.revision.to_le_bytes());
        out[40..48].copy_from_slice(&self.policy_version.to_le_bytes());
        out[48..56].copy_from_slice(&self.image_floor.to_le_bytes());
        out[56..88].copy_from_slice(&self.policy_digest);
        out[88..120].copy_from_slice(&self.last_transition);
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, AnchorReject> {
        if bytes.len() != ANCHOR_LEN
            || bytes[..8] != ANCHOR_MAGIC
            || u16::from_le_bytes(bytes[8..10].try_into().unwrap()) != ANCHOR_FORMAT_VERSION
            || bytes[10..16].iter().any(|byte| *byte != 0)
        {
            return Err(AnchorReject::Format);
        }
        if bytes[16..32] != EXPERIMENTAL_TARGET {
            return Err(AnchorReject::Target);
        }
        let anchor = Self {
            revision: u64_at(bytes, 32),
            policy_version: u64_at(bytes, 40),
            image_floor: u64_at(bytes, 48),
            policy_digest: bytes[56..88].try_into().unwrap(),
            last_transition: bytes[88..120].try_into().unwrap(),
        };
        if anchor.revision == 0
            || anchor.policy_version == 0
            || anchor.image_floor == 0
            || anchor.policy_digest == [0; 32]
            || (anchor.revision == 1 && anchor.last_transition != [0; 32])
            || (anchor.revision > 1 && anchor.last_transition == [0; 32])
        {
            return Err(AnchorReject::Format);
        }
        Ok(anchor)
    }

    fn is_successor_of(&self, expected: &Self) -> bool {
        expected.revision.checked_add(1) == Some(self.revision)
            && self.policy_version > expected.policy_version
            && self.image_floor >= expected.image_floor
            && self.last_transition != [0; 32]
    }
}

/// Hash the complete operation tuple; a policy or slot number alone is insufficient.
#[allow(clippy::too_many_arguments)]
pub fn transition_identity(
    expected: &PolicyAnchor,
    candidate_policy_version: u64,
    candidate_policy_digest: [u8; 32],
    candidate_image_version: u64,
    manifest_digest: [u8; 32],
    image_digest: [u8; 32],
    image_length: u32,
    destination: Slot,
) -> Result<[u8; 32], AnchorReject> {
    if candidate_policy_version <= expected.policy_version
        || candidate_policy_digest == [0; 32]
        || candidate_image_version < expected.image_floor
        || manifest_digest == [0; 32]
        || image_digest == [0; 32]
        || image_length == 0
        || image_length > MAX_IMAGE_LEN
    {
        return Err(AnchorReject::Operation);
    }
    let mut digest = Sha256::new();
    digest.update(TRANSITION_DOMAIN);
    digest.update(expected.encode());
    digest.update(EXPERIMENTAL_TARGET);
    digest.update(candidate_policy_version.to_le_bytes());
    digest.update(candidate_policy_digest);
    digest.update(candidate_image_version.to_le_bytes());
    digest.update(manifest_digest);
    digest.update(image_digest);
    digest.update(image_length.to_le_bytes());
    digest.update([destination as u8]);
    Ok(digest.finalize().into())
}

/// Hash a policy-only operation: the complete expected anchor, the target and
/// the candidate policy version and body digest. It names no image; images are
/// bound to the committed policy separately before any handover.
pub fn policy_transition_identity(
    expected: &PolicyAnchor,
    candidate_policy_version: u64,
    candidate_policy_digest: [u8; 32],
) -> Result<[u8; 32], AnchorReject> {
    if candidate_policy_version <= expected.policy_version || candidate_policy_digest == [0; 32] {
        return Err(AnchorReject::Operation);
    }
    let mut digest = Sha256::new();
    digest.update(POLICY_TRANSITION_DOMAIN);
    digest.update(expected.encode());
    digest.update(EXPERIMENTAL_TARGET);
    digest.update(candidate_policy_version.to_le_bytes());
    digest.update(candidate_policy_digest);
    Ok(digest.finalize().into())
}

/// Pure oracle for an atomic compare-and-swap backend. A mismatch never returns a write.
pub fn compare_and_swap(
    current: &PolicyAnchor,
    expected: &PolicyAnchor,
    successor: &PolicyAnchor,
) -> Result<PolicyAnchor, AnchorReject> {
    if !successor.is_successor_of(expected) {
        return Err(AnchorReject::Policy);
    }
    if current != expected {
        return Err(AnchorReject::Predecessor);
    }
    Ok(*successor)
}

/// Classify independent durable readback; every third valid value is a conflict.
pub fn classify_readback(
    expected: &PolicyAnchor,
    successor: &PolicyAnchor,
    bytes: &[u8],
) -> Result<CommitState, AnchorReject> {
    if !successor.is_successor_of(expected) {
        return Err(AnchorReject::Policy);
    }
    let observed = PolicyAnchor::decode(bytes)?;
    if observed == *expected {
        Ok(CommitState::Predecessor)
    } else if observed == *successor {
        Ok(CommitState::Successor)
    } else {
        Err(AnchorReject::Conflict)
    }
}

fn u64_at(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}

/// Why a candidate policy does not succeed the anchored policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineageReject {
    /// The supplied predecessor is not the anchored policy (version or body digest).
    Anchor,
    /// The predecessor is the anchored policy but `validate_successor` refuses.
    Policy(PolicyReject),
}

/// Accept `candidate` only as a successor of the exact anchored policy.
///
/// `previous` must be the policy the anchor names, so tombstones and the
/// predecessor digest are checked against what was actually committed, not
/// against a policy chosen by whoever supplies the predecessor file.
pub fn validate_anchored_successor(
    anchor: &PolicyAnchor,
    previous: &VerifiedPolicy<'_>,
    candidate: &VerifiedPolicy<'_>,
) -> Result<(), LineageReject> {
    if previous.digest() != anchor.policy_digest() || previous.version() != anchor.policy_version()
    {
        return Err(LineageReject::Anchor);
    }
    validate_successor(previous, candidate).map_err(LineageReject::Policy)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (PolicyAnchor, PolicyAnchor) {
        let current = PolicyAnchor::test_bootstrap(1, [1; 32], 2).unwrap();
        let operation =
            transition_identity(&current, 2, [2; 32], 3, [3; 32], [4; 32], 64, Slot::B).unwrap();
        let next = current.successor(2, [2; 32], 3, operation).unwrap();
        (current, next)
    }

    #[test]
    fn policy_transition_identity_binds_the_complete_operation() {
        let (current, next) = fixture();
        let id = policy_transition_identity(&current, 2, [2; 32]).unwrap();
        assert_ne!(id, [0; 32]);
        assert_eq!(policy_transition_identity(&current, 2, [2; 32]), Ok(id));
        assert_ne!(policy_transition_identity(&current, 3, [2; 32]), Ok(id));
        assert_ne!(policy_transition_identity(&current, 2, [5; 32]), Ok(id));
        assert_ne!(policy_transition_identity(&next, 3, [2; 32]), Ok(id));
        // Same inputs, other domain: never the image transition identity.
        let image = transition_identity(&current, 2, [2; 32], 3, [3; 32], [4; 32], 64, Slot::A);
        assert_ne!(image, Ok(id));
        for (version, digest) in [(1, [2; 32]), (0, [2; 32]), (2, [0; 32])] {
            assert_eq!(
                policy_transition_identity(&current, version, digest),
                Err(AnchorReject::Operation)
            );
        }
        let successor = current.successor(2, [2; 32], 2, id).unwrap();
        assert_eq!(
            compare_and_swap(&current, &current, &successor),
            Ok(successor)
        );
        assert_eq!(PolicyAnchor::decode(&successor.encode()), Ok(successor));
    }

    #[test]
    fn canonical_anchor_round_trips() {
        let (current, next) = fixture();
        assert_eq!(PolicyAnchor::decode(&current.encode()), Ok(current));
        assert_eq!(PolicyAnchor::decode(&next.encode()), Ok(next));
        assert_eq!(&current.encode()[..8], b"B03ANC01");
        assert_eq!(current.last_transition(), [0; 32]);
        assert_ne!(next.last_transition(), [0; 32]);
    }

    #[test]
    fn an_anchor_with_one_impossible_field_is_refused() {
        for (version, digest, floor) in [(0, [1; 32], 1), (1, [0; 32], 1), (1, [1; 32], 0)] {
            let anchor = PolicyAnchor::test_bootstrap(version, digest, floor);
            assert_eq!(anchor, Err(AnchorReject::Format));
        }
        let (current, next) = fixture();
        assert_eq!((next.revision(), next.image_floor()), (2, 3));
        // Magic, format, revision, policy version, floor, digest, transition.
        for field in [0..8, 8..10, 32..40, 40..48, 48..56, 56..88, 88..120] {
            let mut bytes = next.encode();
            bytes[field.clone()].fill(0);
            let decoded = PolicyAnchor::decode(&bytes);
            assert_eq!(decoded, Err(AnchorReject::Format), "{field:?}");
        }
        let mut first = current.encode();
        first[88] = 1;
        assert_eq!(PolicyAnchor::decode(&first), Err(AnchorReject::Format));
    }

    #[test]
    fn compare_and_readback_require_exact_complete_anchors() {
        let (current, next) = fixture();
        // The policy version of `next`, and `next` itself: neither can precede it.
        for later in [PolicyAnchor::test_bootstrap(2, [9; 32], 2).unwrap(), next] {
            let swapped = compare_and_swap(&later, &later, &next);
            assert_eq!(swapped, Err(AnchorReject::Policy));
        }
        // A revision that skips one, and a lower image floor.
        for (field, value) in [(32..40, 3), (48..56, current.image_floor() - 1)] {
            let mut bytes = next.encode();
            bytes[field].copy_from_slice(&u64::to_le_bytes(value));
            let other = PolicyAnchor::decode(&bytes).unwrap();
            let swapped = compare_and_swap(&current, &current, &other);
            assert_eq!(swapped, Err(AnchorReject::Policy));
        }
        assert_eq!(compare_and_swap(&current, &current, &next), Ok(next));
        assert_eq!(
            compare_and_swap(&next, &current, &next),
            Err(AnchorReject::Predecessor)
        );
        assert_eq!(
            classify_readback(&current, &next, &current.encode()),
            Ok(CommitState::Predecessor)
        );
        assert_eq!(
            classify_readback(&current, &next, &next.encode()),
            Ok(CommitState::Successor)
        );
        let conflicting = current.successor(3, [9; 32], 3, [8; 32]).unwrap();
        assert_eq!(
            classify_readback(&current, &next, &conflicting.encode()),
            Err(AnchorReject::Conflict)
        );
    }

    #[test]
    fn malformed_uncertain_and_rollback_states_fail_closed() {
        let (current, next) = fixture();
        assert_eq!(
            PolicyAnchor::decode(&next.encode()[..ANCHOR_LEN - 1]),
            Err(AnchorReject::Format)
        );
        let mut torn = next.encode();
        torn[10] = 1;
        assert_eq!(PolicyAnchor::decode(&torn), Err(AnchorReject::Format));
        assert_eq!(
            current.successor(1, [2; 32], 3, [5; 32]),
            Err(AnchorReject::Policy)
        );
        assert_eq!(
            current.successor(2, [2; 32], 1, [5; 32]),
            Err(AnchorReject::Floor)
        );
        let mut maximum = next.encode();
        maximum[32..40].copy_from_slice(&u64::MAX.to_le_bytes());
        let maximum = PolicyAnchor::decode(&maximum).unwrap();
        assert_eq!(
            maximum.successor(2, [2; 32], 2, [5; 32]),
            Err(AnchorReject::Revision)
        );
    }

    #[test]
    fn transition_identity_binds_every_operation_field() {
        let (current, _) = fixture();
        let base =
            transition_identity(&current, 2, [2; 32], 3, [3; 32], [4; 32], 64, Slot::A).unwrap();
        let changed_slot =
            transition_identity(&current, 2, [2; 32], 3, [3; 32], [4; 32], 64, Slot::B).unwrap();
        let changed_image =
            transition_identity(&current, 2, [2; 32], 4, [3; 32], [4; 32], 64, Slot::A).unwrap();
        assert_ne!(base, changed_slot);
        assert_ne!(base, changed_image);
    }

    #[test]
    fn a_transition_with_one_impossible_field_has_no_identity() {
        let (current, _) = fixture();
        let identity = |version, policy, release, manifest, image, length| {
            let [policy, manifest, image] = [policy, manifest, image].map(|byte| [byte; 32]);
            transition_identity(
                &current,
                version,
                policy,
                release,
                manifest,
                image,
                length,
                Slot::A,
            )
        };
        assert!(identity(2, 2, 2, 3, 4, MAX_IMAGE_LEN).is_ok());
        for refused in [
            identity(1, 2, 2, 3, 4, 64),
            identity(2, 0, 2, 3, 4, 64),
            identity(2, 2, 1, 3, 4, 64),
            identity(2, 2, 2, 0, 4, 64),
            identity(2, 2, 2, 3, 0, 64),
            identity(2, 2, 2, 3, 4, 0),
            identity(2, 2, 2, 3, 4, MAX_IMAGE_LEN + 1),
        ] {
            assert_eq!(refused, Err(AnchorReject::Operation));
        }
    }
}
