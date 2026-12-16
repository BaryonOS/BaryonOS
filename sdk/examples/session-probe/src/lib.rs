//! Host-testable protocol pieces of the A03 session principal probe
//! (`test-session-principal`, docs/implementation/A03-SESSION-KERNEL-FIXTURE.md).
//! TEST fixture only: nothing here creates, widens or proves session authority.
#![no_std]
#![forbid(unsafe_code)]

use nieuw_os_sdk_runtime::{Error, Outgoing, Received};

/// Roles, from DATA word 0.
pub const ROLE_SERVICE: u64 = 0;
pub const ROLE_OBSERVER: u64 = 1;
pub const ROLE_APP: u64 = 2;
pub const ROLE_HELPER: u64 = 3;

/// Byte offsets of the kernel-written startup words from the DATA base.
pub const WORD_ROLE: u64 = 0;
/// S: `SESSION_ISSUE` handle; O: `SESSION_OBSERVE` handle.
pub const WORD_AUTHORITY: u64 = 56;
/// S and O: key K (zero for A and H).
pub const WORD_KEY: u64 = 64;
/// S and O: A's PID. A and H: S's issue handle value (forged).
pub const WORD_TARGET: u64 = 72;
pub const WORD_SEND: u64 = 80;
pub const WORD_RECV: u64 = 88;
/// O only: H's PID.
pub const WORD_HELPER_PID: u64 = 96;
/// O only: its own PID (zero for the other roles).
pub const WORD_OWN_PID: u64 = 104;
/// H: O's PID, so H accepts its release only from O (same word as O's 96).
pub const WORD_OBSERVER_PID: u64 = 96;
/// O: SEND to H's endpoint; O releases H only after its step-3 checks.
pub const WORD_HELPER_SEND: u64 = 112;
/// U04 S3b: the expected ASSIST mask of A (0: `0xD5` must answer ENOSYS).
pub const WORD_ASSIST: u64 = 120;
/// U04 S3b: A's own `ASSIST_READ` handle (A only).
pub const WORD_ASSIST_HANDLE: u64 = 128;
/// U04 S3b (O only): 1 when a second `SESSION_OBSERVE` holder exists, so the
/// census refuses every otherwise valid `0xD5` query with ACCESS.
pub const WORD_CENSUS: u64 = 136;
/// Probe results: last step reached, and 1 only when every check passed.
pub const WORD_STEP: u64 = 240;
pub const WORD_PASSED: u64 = 248;

/// Message tags; only NEWKEY carries a payload (one little-endian `u64`).
pub const A_READY: u64 = 1;
pub const O_READY: u64 = 2;
pub const LOCKED: u64 = 3;
pub const UNLOCKED: u64 = 4;
pub const RETIRED: u64 = 5;
pub const NEWKEY: u64 = 6;
pub const ACK: u64 = 7;

/// Session states as `session_set_state` and the record use them.
pub const STATE_ACTIVE: u64 = 1;
pub const STATE_LOCKED: u64 = 2;
/// The user of session K and of the reopened session.
pub const USER: u64 = 7;
/// The reopened session: slot 0, generation 2.
pub const REOPENED_KEY: u64 = 2 << 32;
/// A PID the fixture never starts.
pub const ABSENT_PID: u64 = 0xFFFF;

/// `capability_core::Error` codes the fixture expects.
pub const INVALID: i64 = -1;
pub const NO_SYS: i64 = -2;
pub const FAULT: i64 = -3;
pub const BAD_HANDLE: i64 = -4;
pub const ACCESS: i64 = -5;
pub const TYPE: i64 = -6;
pub const CLOSED: i64 = -9;
pub const REVOKED: i64 = -10;

/// The 40-byte record `[key, user_id, state, unlock_epoch, switch_epoch]`
/// for user 7. Only one session is live at a time in this fixture, so
/// `switch_epoch` is 0 in every step.
pub const fn record(key: u64, state: u64, unlock_epoch: u64) -> [u64; 5] {
    [key, USER, state, unlock_epoch, 0]
}

/// The `0xD5` record `[assist_mask, key, state, unlock_epoch, switch_epoch]`:
/// the `0xD0` record with the mask in place of the user ID, key first moved
/// to second. `switch_epoch` is 0 as in `record`.
pub const fn assist_record(mask: u64, key: u64, state: u64, unlock_epoch: u64) -> [u64; 5] {
    [mask, key, state, unlock_epoch, 0]
}

/// Keys the observer presents as stale or forged after reading K.
pub const fn stale_keys(key: u64) -> [u64; 4] {
    [0, key.wrapping_add(1), key ^ (1 << 32), 2 | (1 << 32)]
}

/// Encode one protocol message. NEWKEY requires its key word; no other tag
/// carries a payload.
pub fn outgoing(tag: u64, word: Option<u64>) -> Result<Outgoing, Error> {
    match (tag, word) {
        (NEWKEY, Some(key)) => Outgoing::new(tag, &key.to_le_bytes()),
        (A_READY..=ACK, None) if tag != NEWKEY => Outgoing::new(tag, &[]),
        _ => Err(Error::InvalidMessage),
    }
}

/// Accept exactly the expected tag with its exact payload length and no
/// delegated capabilities; returns the NEWKEY word, or `None` for other tags.
/// The caller checks the kernel-supplied sender.
pub fn incoming(message: &Received, tag: u64) -> Result<Option<u64>, Error> {
    let payload = message.payload();
    if message.cap_count() != 0 || message.tag() != tag || !(A_READY..=ACK).contains(&tag) {
        return Err(Error::InvalidMessage);
    }
    match (tag, payload.len()) {
        (NEWKEY, 8) => Ok(Some(u64::from_le_bytes(
            payload.try_into().map_err(|_| Error::InvalidMessage)?,
        ))),
        (NEWKEY, _) => Err(Error::InvalidMessage),
        (_, 0) => Ok(None),
        _ => Err(Error::InvalidMessage),
    }
}

/// A kernel-supplied sender that is none of the processes the receiver
/// already knows. Used where the fixture gives no PID for the peer.
pub fn unknown_peer(sender: u64, known: &[u64]) -> bool {
    sender != 0 && !known.contains(&sender)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn delivered(tag: u64, word: Option<u64>, sender: u64) -> Received {
        let mut bytes = *outgoing(tag, word).unwrap().as_bytes();
        bytes[..8].copy_from_slice(&sender.to_le_bytes());
        let length = if word.is_some() { 8 } else { 0 };
        Received::from_bytes(bytes, length).unwrap()
    }

    #[test]
    fn every_tag_round_trips_with_its_exact_payload() {
        for tag in [A_READY, O_READY, LOCKED, UNLOCKED, RETIRED, ACK] {
            assert_eq!(incoming(&delivered(tag, None, 9), tag), Ok(None));
        }
        let message = delivered(NEWKEY, Some(REOPENED_KEY), 9);
        assert_eq!(message.payload(), &REOPENED_KEY.to_le_bytes());
        assert_eq!(incoming(&message, NEWKEY), Ok(Some(REOPENED_KEY)));
    }

    #[test]
    fn malformed_or_unexpected_messages_are_refused() {
        for (tag, word) in [(NEWKEY, None), (ACK, Some(1)), (0, None), (8, None)] {
            assert_eq!(outgoing(tag, word).err(), Some(Error::InvalidMessage));
        }
        assert_eq!(
            incoming(&delivered(LOCKED, None, 9), UNLOCKED),
            Err(Error::InvalidMessage)
        );
        // A payload on a plain tag, or a short NEWKEY word, is not accepted.
        let mut bytes = *Outgoing::new(ACK, &[1]).unwrap().as_bytes();
        bytes[..8].copy_from_slice(&9u64.to_le_bytes());
        let padded = Received::from_bytes(bytes, 1).unwrap();
        assert_eq!(incoming(&padded, ACK), Err(Error::InvalidMessage));
        let mut bytes = *Outgoing::new(NEWKEY, &[2, 0, 0, 0]).unwrap().as_bytes();
        bytes[..8].copy_from_slice(&9u64.to_le_bytes());
        let short = Received::from_bytes(bytes, 4).unwrap();
        assert_eq!(incoming(&short, NEWKEY), Err(Error::InvalidMessage));
    }

    #[test]
    fn stale_keys_never_include_the_live_key() {
        let key = 1 << 32;
        let stale = stale_keys(key);
        assert_eq!(stale, [0, (1 << 32) | 1, 0, (1 << 32) | 2]);
        assert!(!stale.contains(&key));
        assert!(!stale.contains(&REOPENED_KEY));
        assert_eq!(record(key, STATE_LOCKED, 0), [key, 7, 2, 0, 0]);
        assert_eq!(record(key, STATE_ACTIVE, 1), [key, 7, 1, 1, 0]);
    }

    #[test]
    fn unknown_peer_excludes_zero_and_known_processes() {
        assert!(unknown_peer(5, &[2, 3, 4]));
        assert!(!unknown_peer(0, &[2, 3, 4]));
        assert!(!unknown_peer(3, &[2, 3, 4]));
    }
}
