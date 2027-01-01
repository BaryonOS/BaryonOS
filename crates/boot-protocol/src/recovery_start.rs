//! BootInfo record for a recovery start whose PCR 7 passed the check of the loader
//! (ADR-O2-RECOVERY-20261210, first amendment of 1 January 2027; ADR-TPM-RECOVERY-PROOF-20270101).
//! Without it the kernel makes no keys, signs for no other PCR 7 and proves nothing. No loader
//! writes it yet, because no loader makes that check.
use crate::{
    language::{LANGUAGE_OFFSET, LANGUAGE_SIZE},
    PAGE_SIZE,
};

/// Byte offset within the BootInfo page, after the record of the language.
pub const RECOVERY_START_OFFSET: u64 = LANGUAGE_OFFSET + LANGUAGE_SIZE as u64;
/// Bytes of the record.
pub const RECOVERY_START_SIZE: usize = 104;
const MAGIC: [u8; 8] = *b"BOSRCST\0";
const _: () = {
    assert!(RECOVERY_START_OFFSET.is_multiple_of(8));
    assert!(RECOVERY_START_OFFSET + RECOVERY_START_SIZE as u64 <= PAGE_SIZE);
};

/// Of this TPM (item 4 of ADR-TPM-RECOVERY-PROOF-20270101). Zero is neither.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Registration {
    /// There is nothing to prove.
    Complete = 1,
    Incomplete = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecoveryStart {
    pub registration: Registration,
    /// The PCR 7 that passed the check.
    pub pcr7: [u8; 32],
    /// Of the recovery image that runs. Never 0.
    pub version: u64,
    /// The policy of this start. None of its three parts is 0.
    pub policy_root: u64,
    pub policy_version: u64,
    pub policy_digest: [u8; 32],
}

impl RecoveryStart {
    /// The exact bytes the loader writes at [`RECOVERY_START_OFFSET`].
    pub fn to_bytes(&self) -> [u8; RECOVERY_START_SIZE] {
        let mut b = [0; RECOVERY_START_SIZE];
        b[..8].copy_from_slice(&MAGIC);
        b[8] = self.registration as u8;
        b[16..24].copy_from_slice(&self.version.to_le_bytes());
        b[24..32].copy_from_slice(&self.policy_root.to_le_bytes());
        b[32..40].copy_from_slice(&self.policy_version.to_le_bytes());
        b[40..72].copy_from_slice(&self.policy_digest);
        b[72..].copy_from_slice(&self.pcr7);
        b
    }

    /// `None` for every other start, which leaves zeros, and for anything but exactly the
    /// bytes of a record.
    pub fn decode(b: &[u8; RECOVERY_START_SIZE]) -> Option<Self> {
        let word = |at: usize| u64::from_le_bytes(b[at..at + 8].try_into().unwrap());
        let record = Self {
            registration: match b[8] {
                1 => Registration::Complete,
                2 => Registration::Incomplete,
                _ => return None,
            },
            version: word(16),
            policy_root: word(24),
            policy_version: word(32),
            policy_digest: b[40..72].try_into().unwrap(),
            pcr7: b[72..].try_into().unwrap(),
        };
        let whole = record.version != 0
            && record.policy_root != 0
            && record.policy_version != 0
            && record.policy_digest != [0; 32];
        (whole && record.to_bytes() == *b).then_some(record)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_exactly_a_record_counts() {
        assert_eq!(RecoveryStart::decode(&[0; RECOVERY_START_SIZE]), None);
        for registration in [Registration::Complete, Registration::Incomplete] {
            let record = RecoveryStart {
                registration,
                pcr7: [7; 32],
                version: 12,
                policy_root: 1,
                policy_version: 3,
                policy_digest: [9; 32],
            };
            let bytes = record.to_bytes();
            assert_eq!(RecoveryStart::decode(&bytes), Some(record));
            // The magic, and the bytes that are always 0.
            for at in (0..8).chain(9..16) {
                let mut wrong = bytes;
                wrong[at] ^= 2;
                assert_eq!(RecoveryStart::decode(&wrong), None, "{at}");
            }
            for other in (0..=u8::MAX).filter(|b| !matches!(b, 1 | 2)) {
                let mut wrong = bytes;
                wrong[8] = other;
                assert_eq!(RecoveryStart::decode(&wrong), None, "{other}");
            }
            // The version, and each part of the policy.
            for part in [16..24, 24..32, 32..40, 40..72] {
                let mut wrong = bytes;
                wrong[part.clone()].fill(0);
                assert_eq!(RecoveryStart::decode(&wrong), None, "{part:?}");
            }
        }
    }
}
