//! BootInfo record of why the loader started a recovery image (issue 1845). It only
//! chooses the page that the person sees. The TPM decides what such a start can open.

use crate::{
    pci_root::{PCI_ROOT_OFFSET, PCI_ROOT_SIZE},
    PAGE_SIZE,
};

/// Byte offset within the BootInfo page, after the record of the PCI root.
pub const RECOVERY_OFFSET: u64 = PCI_ROOT_OFFSET + PCI_ROOT_SIZE as u64;
/// Bytes of the record.
pub const RECOVERY_SIZE: usize = 8;
const MAGIC: [u8; 7] = *b"BOSRCV\0";
const _: () = assert!(RECOVERY_OFFSET + RECOVERY_SIZE as u64 <= PAGE_SIZE);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Reason {
    /// Somebody asked for it. An installed copy is sound.
    Requested = 1,
    /// Neither installed copy of the system verifies.
    Damaged = 2,
    /// Another cause, such as the restart limit. An installed copy is sound.
    Other = 3,
}

impl Reason {
    pub fn to_bytes(self) -> [u8; RECOVERY_SIZE] {
        let mut bytes = [self as u8; RECOVERY_SIZE];
        bytes[..MAGIC.len()].copy_from_slice(&MAGIC);
        bytes
    }

    /// `None` for an ordinary start, which leaves zeros, and for every unknown value.
    pub fn from_bytes(bytes: &[u8; RECOVERY_SIZE]) -> Option<Self> {
        let (magic, value) = bytes.split_at(MAGIC.len());
        [Self::Requested, Self::Damaged, Self::Other]
            .into_iter()
            .find(|reason| magic == MAGIC && value == [*reason as u8])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_complete_known_record_gives_a_reason() {
        assert_eq!(Reason::from_bytes(&[0; RECOVERY_SIZE]), None);
        for reason in [Reason::Requested, Reason::Damaged, Reason::Other] {
            let bytes = reason.to_bytes();
            assert_eq!(Reason::from_bytes(&bytes), Some(reason));
            for at in 0..MAGIC.len() {
                let mut wrong = bytes;
                wrong[at] ^= 1;
                assert_eq!(Reason::from_bytes(&wrong), None);
            }
        }
        for value in (0..=u8::MAX).filter(|value| !(1..=3).contains(value)) {
            let mut wrong = Reason::Other.to_bytes();
            wrong[MAGIC.len()] = value;
            assert_eq!(Reason::from_bytes(&wrong), None);
        }
    }
}
