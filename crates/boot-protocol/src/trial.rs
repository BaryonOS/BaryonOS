//! Trial binding of the BootInfo page (B03 REL-05 section 8;
//! ADR-B03-KERNEL-TRIAL-CONFIRM-20261222).
//!
//! The loader writes this record only when it starts a trial release on a TPM
//! that has proven its identity. In every other boot the bytes are zero, which
//! never validates: without the record the kernel sends no NV command and no
//! PCR 13 command. The kernel copies these values into `CONFIRM` and never
//! computes them.
use crate::PAGE_SIZE;
use core::mem::size_of;

/// Byte offset within the BootInfo page, after the floor record.
pub const TRIAL_OFFSET: u64 = 352;
pub const TRIAL_SIZE: usize = 64;
pub const TRIAL_MAGIC: [u8; 8] = *b"NOSTRI\0\0";
pub const TRIAL_VERSION: u16 = 1;
/// `HEALTH-LIST-2` (section 9.1): the product desktop. The loader's value is
/// authoritative; a kernel built with another list does not confirm.
pub const HEALTH_LIST_DESKTOP: u16 = 2;
/// The TPM index of `CONFIRM` and the event digest that closes the trial window.
/// Equal to the update-core values (`tests/trial_handoff.rs` there).
pub const CONFIRM_INDEX: u32 = 0x0100_B301;
pub const DIGEST_SEAL: [u8; 32] = [
    0xcc, 0x80, 0x1f, 0x70, 0xad, 0x6a, 0xa6, 0x5b, 0x1f, 0x61, 0x9d, 0x2f, 0xe3, 0xf5, 0xdc, 0x94,
    0x73, 0x4e, 0x24, 0x36, 0xfc, 0xa9, 0x44, 0xe9, 0xcb, 0x97, 0xd2, 0xad, 0xf5, 0x17, 0x76, 0xb3,
];

const _: () = {
    assert!(TRIAL_OFFSET >= crate::floor::FLOOR_OFFSET + crate::floor::FLOOR_SIZE as u64);
    assert!(TRIAL_OFFSET >= crate::firmware::FACTS_OFFSET + crate::firmware::FACTS_SIZE as u64);
    assert!(TRIAL_OFFSET >= crate::acpi::HANDOFF_OFFSET + crate::acpi::HANDOFF_SIZE as u64);
    let framebuffer = size_of::<crate::graphics::FramebufferInfo>() as u64;
    assert!(TRIAL_OFFSET >= crate::graphics::EXTENSION_OFFSET + framebuffer);
    assert!(TRIAL_OFFSET + TRIAL_SIZE as u64 <= PAGE_SIZE);
};
#[cfg(feature = "smp-legacy-wire")]
const _: () = {
    let framebuffer = size_of::<crate::graphics::FramebufferInfo>() as u64;
    assert!(TRIAL_OFFSET >= crate::graphics::SMP_EXTENSION_OFFSET + framebuffer);
    assert!(TRIAL_OFFSET >= crate::SMP_INFO_OFFSET + size_of::<crate::smp::Info>() as u64);
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrialHandoff {
    pub slot: u8,
    pub attempt: u8,
    pub health_list: u16,
    pub generation: u64,
    pub version: u64,
    pub digest: [u8; 32],
}

impl TrialHandoff {
    pub fn to_bytes(&self) -> [u8; TRIAL_SIZE] {
        let mut b = [0; TRIAL_SIZE];
        b[..8].copy_from_slice(&TRIAL_MAGIC);
        b[8..10].copy_from_slice(&TRIAL_VERSION.to_le_bytes());
        b[10..12].copy_from_slice(&(TRIAL_SIZE as u16).to_le_bytes());
        b[12..14].copy_from_slice(&self.health_list.to_le_bytes());
        b[14] = self.slot;
        b[15] = self.attempt;
        b[16..24].copy_from_slice(&self.generation.to_le_bytes());
        b[24..32].copy_from_slice(&self.version.to_le_bytes());
        b[32..].copy_from_slice(&self.digest);
        b
    }

    /// `None` for zero bytes and for every record that the loader cannot write.
    pub fn decode(b: &[u8; TRIAL_SIZE]) -> Option<Self> {
        let word = |at: usize| u64::from_le_bytes(b[at..at + 8].try_into().unwrap());
        let mut digest = [0; 32];
        digest.copy_from_slice(&b[32..]);
        let record = Self {
            slot: b[14],
            attempt: b[15],
            health_list: u16::from_le_bytes([b[12], b[13]]),
            generation: word(16),
            version: word(24),
            digest,
        };
        (record.to_bytes() == *b
            && record.slot <= 1
            && (1..=3).contains(&record.attempt)
            && record.generation != 0
            && record.version != 0
            && digest != [0; 32])
            .then_some(record)
    }

    /// `CONFIRM` with verdict PASS (section 6.2).
    pub fn confirmation(&self) -> [u8; 64] {
        let mut b = [0; 64];
        b[..8].copy_from_slice(b"NOSCNF01");
        b[8] = 1;
        b[9] = self.slot;
        b[10..12].copy_from_slice(&self.health_list.to_le_bytes());
        b[12..16].copy_from_slice(&0x5041_5353u32.to_le_bytes());
        b[16..].copy_from_slice(&self.to_bytes()[16..]);
        b
    }
}
