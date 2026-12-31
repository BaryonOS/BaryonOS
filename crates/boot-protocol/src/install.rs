//! BootInfo record of an installer start: the one-time token of this medium, or
//! why nothing can be installed here. The token is a secret until the first
//! start of the installed system: it is never written to a log.
use crate::{boot_disk::BOOT_DISK_SIZE, disk::DISK_OFFSET, PAGE_SIZE};

/// Byte offset within the BootInfo page, after the disk record.
pub const INSTALL_OFFSET: u64 = DISK_OFFSET + BOOT_DISK_SIZE as u64;
/// Bytes of the record.
pub const INSTALL_SIZE: usize = 48;
const MAGIC: [u8; 8] = *b"BOSINST\0";
const _: () = {
    assert!(INSTALL_OFFSET.is_multiple_of(8));
    assert!(INSTALL_OFFSET + INSTALL_SIZE as u64 <= PAGE_SIZE);
};

/// The loader gave no valid record.
pub const NO_RECORD: u64 = 8;

/// The token, or the reason: 1 to 7 or 9 to 13 from `update_core::registration::Refusal`,
/// or [`NO_RECORD`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Install(pub Result<[u8; 32], u64>);

impl Install {
    /// The exact bytes the loader writes at `INSTALL_OFFSET`.
    pub fn to_bytes(&self) -> [u8; INSTALL_SIZE] {
        let (reason, token) = match self.0 {
            Ok(token) => (0, token),
            Err(reason) => (reason, [0; 32]),
        };
        let mut b = [0; INSTALL_SIZE];
        b[..8].copy_from_slice(&MAGIC);
        b[8..16].copy_from_slice(&reason.to_le_bytes());
        b[16..].copy_from_slice(&token);
        b
    }

    /// A token only from exactly the bytes of a record with one.
    pub fn decode(b: &[u8; INSTALL_SIZE]) -> Self {
        let reason = u64::from_le_bytes(b[8..16].try_into().unwrap());
        let token: [u8; 32] = b[16..].try_into().unwrap();
        let read = match reason {
            0 if token != [0; 32] => Self(Ok(token)),
            1..=13 => Self(Err(reason)),
            _ => return Self(Err(NO_RECORD)),
        };
        if read.to_bytes() == *b {
            read
        } else {
            Self(Err(NO_RECORD))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_exact_record_carries_a_token() {
        for record in [Ok([3; 32]), Err(1), Err(7), Err(9), Err(13)] {
            assert!(Install::decode(&Install(record).to_bytes()).0 == record);
        }
        let none = Err(NO_RECORD);
        assert!(Install::decode(&[0; INSTALL_SIZE]).0 == none);
        assert!(Install::decode(&Install(Ok([0; 32])).to_bytes()).0 == none);
        assert!(Install::decode(&Install(Err(14)).to_bytes()).0 == none);
        for at in 0..16 {
            let mut b = Install(Ok([3; 32])).to_bytes();
            b[at] ^= 1;
            assert!(Install::decode(&b).0 == none, "{at}");
            let mut b = Install(Err(4)).to_bytes();
            b[16 + at] ^= 1;
            assert!(Install::decode(&b).0 == none, "{at}");
        }
    }
}
