//! BootInfo record of the endorsement key that was enrolled on this computer: its Name.
//! Only the sign-in service uses it, to tell this TPM from another one (#2380). It is no
//! secret, but it identifies the computer, so nothing writes it to a log.
use crate::{
    recovery::{RECOVERY_OFFSET, RECOVERY_SIZE},
    PAGE_SIZE,
};

/// Byte offset within the BootInfo page, after the record of the recovery start.
pub const ENDORSEMENT_OFFSET: u64 = RECOVERY_OFFSET + RECOVERY_SIZE as u64;
/// Bytes of the record.
pub const ENDORSEMENT_SIZE: usize = 88;
/// The algorithm and the largest digest of a Name, rounded up.
pub const NAME_MAX: usize = 72;
const MAGIC: [u8; 8] = *b"BOSEKNM\0";
const _: () = {
    assert!(ENDORSEMENT_OFFSET.is_multiple_of(8));
    assert!(ENDORSEMENT_OFFSET + ENDORSEMENT_SIZE as u64 <= PAGE_SIZE);
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Endorsement {
    length: usize,
    name: [u8; NAME_MAX],
}
impl Endorsement {
    /// The loader enrolled no key.
    pub const NONE: Self = Self {
        length: 0,
        name: [0; NAME_MAX],
    };
    /// `None` when `name` is too long.
    pub fn new(name: &[u8]) -> Option<Self> {
        let mut record = Self::NONE;
        record.name.get_mut(..name.len())?.copy_from_slice(name);
        record.length = name.len();
        Some(record)
    }
    /// Empty when there is none.
    pub fn name(&self) -> &[u8] {
        &self.name[..self.length]
    }
    /// The exact bytes the loader writes at `ENDORSEMENT_OFFSET`.
    pub fn to_bytes(&self) -> [u8; ENDORSEMENT_SIZE] {
        let mut b = [0; ENDORSEMENT_SIZE];
        b[..8].copy_from_slice(&MAGIC);
        b[8..16].copy_from_slice(&(self.length as u64).to_le_bytes());
        b[16..].copy_from_slice(&self.name);
        b
    }
    /// A name only from exactly the bytes of a record with one.
    pub fn decode(b: &[u8; ENDORSEMENT_SIZE]) -> Self {
        let length = u64::from_le_bytes(b[8..16].try_into().unwrap());
        usize::try_from(length)
            .ok()
            .and_then(|length| b[16..].get(..length))
            .and_then(Self::new)
            .filter(|record| record.to_bytes() == *b)
            .unwrap_or(Self::NONE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_exact_record_carries_a_name() {
        for length in [34, 50, NAME_MAX] {
            let record = Endorsement::new(&[7; NAME_MAX][..length]).unwrap();
            let bytes = record.to_bytes();
            assert_eq!(Endorsement::decode(&bytes).name(), &[7; NAME_MAX][..length]);
            for at in (0..16).chain(16 + length..ENDORSEMENT_SIZE) {
                let mut b = bytes;
                b[at] ^= 0x80;
                assert_eq!(Endorsement::decode(&b), Endorsement::NONE, "{at}");
            }
        }
        assert_eq!(Endorsement::new(&[7; NAME_MAX + 1]), None);
        assert_eq!(
            Endorsement::decode(&[0; ENDORSEMENT_SIZE]),
            Endorsement::NONE
        );
        assert!(Endorsement::NONE.name().is_empty());
    }
}
