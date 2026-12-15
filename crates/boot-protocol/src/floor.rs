//! Anti-rollback floor handoff extension of the BootInfo page (S09 catalog v2,
//! activation precondition A1; design `S09-CATALOG-V2-FLOOR-HANDOFF.md`).
//!
//! The signed-slot loader writes this record only after this boot's floor
//! write succeeded. Every other loader leaves these bytes zero, which never
//! validates. The kernel copies the bytes into a local buffer and validates
//! the copy with [`decode`]; any doubt yields [`Floor::Unknown`].
//! Both values are slot versions in the loader's anti-rollback domain, not
//! display versions.
use crate::PAGE_SIZE;
use core::mem::{offset_of, size_of};

/// Byte offset within the BootInfo page; clear of every extension of both
/// wire profiles (checked below).
pub const FLOOR_OFFSET: u64 = 320;
pub const FLOOR_SIZE: usize = 32;
pub const FLOOR_MAGIC: [u8; 8] = *b"NOSFLOR\0";
pub const FLOOR_VERSION: u16 = 1;

/// The loader's floor observation for this boot.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// The profile has no signed-slot floor path; both values are zero.
    Unavailable = 0,
    /// The floor this boot enforced and wrote; an absent variable is floor 0.
    Captured = 1,
    /// The floor variable could not be read; both values are zero.
    Rejected = 2,
}

impl State {
    const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Unavailable),
            1 => Some(Self::Captured),
            2 => Some(Self::Rejected),
            _ => None,
        }
    }
}

/// Wire layout of the record (little-endian, no padding).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FloorHandoff {
    pub magic: [u8; 8],
    pub version: u16,
    pub size: u16,
    pub state: u8,
    pub reserved: [u8; 3],
    /// The floor the loader enforced for this boot (the confirmed floor, never
    /// a pending version).
    pub effective_floor: u64,
    /// The version of the slot this boot started.
    pub booted_version: u64,
}

const FLOOR_AT: usize = offset_of!(FloorHandoff, effective_floor);
const BOOTED_AT: usize = offset_of!(FloorHandoff, booted_version);

const _: () = {
    use core::mem::align_of;
    assert!(size_of::<FloorHandoff>() == FLOOR_SIZE);
    assert!(align_of::<FloorHandoff>() == 8);
    assert!(offset_of!(FloorHandoff, version) == 8);
    assert!(offset_of!(FloorHandoff, size) == 10);
    assert!(offset_of!(FloorHandoff, state) == 12);
    assert!(offset_of!(FloorHandoff, reserved) == 13);
    assert!(FLOOR_AT == 16);
    assert!(BOOTED_AT == 24);
    assert!(FLOOR_OFFSET.is_multiple_of(8));
    assert!(FLOOR_OFFSET + FLOOR_SIZE as u64 <= PAGE_SIZE);
    // Extents present on both profiles.
    let framebuffer = size_of::<crate::graphics::FramebufferInfo>();
    assert!(clear_of(FLOOR_OFFSET, (0, size_of::<crate::BootInfo>())));
    assert!(clear_of(
        FLOOR_OFFSET,
        (crate::graphics::EXTENSION_OFFSET, framebuffer)
    ));
    assert!(clear_of(
        FLOOR_OFFSET,
        (crate::acpi::HANDOFF_OFFSET, crate::acpi::HANDOFF_SIZE)
    ));
    assert!(clear_of(
        FLOOR_OFFSET,
        (crate::firmware::FACTS_OFFSET, crate::firmware::FACTS_SIZE)
    ));
};

#[cfg(feature = "smp-legacy-wire")]
const _: () = {
    let framebuffer = size_of::<crate::graphics::FramebufferInfo>();
    assert!(clear_of(
        FLOOR_OFFSET,
        (crate::graphics::SMP_EXTENSION_OFFSET, framebuffer)
    ));
    assert!(clear_of(
        FLOOR_OFFSET,
        (crate::SMP_INFO_OFFSET, size_of::<crate::smp::Info>())
    ));
};

/// True when a record at `offset` does not overlap `(start, length)`.
const fn clear_of(offset: u64, (start, length): (u64, usize)) -> bool {
    offset + FLOOR_SIZE as u64 <= start || start + length as u64 <= offset
}

impl FloorHandoff {
    const fn new(state: State, effective_floor: u64, booted_version: u64) -> Self {
        Self {
            magic: FLOOR_MAGIC,
            version: FLOOR_VERSION,
            size: FLOOR_SIZE as u16,
            state: state as u8,
            reserved: [0; 3],
            effective_floor,
            booted_version,
        }
    }

    pub const fn captured(effective_floor: u64, booted_version: u64) -> Self {
        Self::new(State::Captured, effective_floor, booted_version)
    }

    pub const fn unavailable() -> Self {
        Self::new(State::Unavailable, 0, 0)
    }

    pub const fn rejected() -> Self {
        Self::new(State::Rejected, 0, 0)
    }

    /// The exact bytes the loader writes at `FLOOR_OFFSET`.
    pub fn to_bytes(&self) -> [u8; FLOOR_SIZE] {
        let mut bytes = [0u8; FLOOR_SIZE];
        bytes[..8].copy_from_slice(&self.magic);
        bytes[8..10].copy_from_slice(&self.version.to_le_bytes());
        bytes[10..12].copy_from_slice(&self.size.to_le_bytes());
        bytes[12] = self.state;
        bytes[13..16].copy_from_slice(&self.reserved);
        bytes[FLOOR_AT..BOOTED_AT].copy_from_slice(&self.effective_floor.to_le_bytes());
        bytes[BOOTED_AT..].copy_from_slice(&self.booted_version.to_le_bytes());
        bytes
    }
}

/// The kernel's view of the floor; anything but an exact, consistent
/// captured record is `Unknown`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Floor {
    Unknown,
    Known { floor: u64, booted: u64 },
}

/// Validates a local copy of the record. Never panics; fails closed.
pub fn decode(bytes: &[u8; FLOOR_SIZE]) -> Floor {
    let word = |at: usize| {
        let mut value = [0u8; 8];
        value.copy_from_slice(&bytes[at..at + 8]);
        u64::from_le_bytes(value)
    };
    let (floor, booted) = (word(FLOOR_AT), word(BOOTED_AT));
    if bytes[..8] != FLOOR_MAGIC
        || u16::from_le_bytes([bytes[8], bytes[9]]) != FLOOR_VERSION
        || u16::from_le_bytes([bytes[10], bytes[11]]) as usize != FLOOR_SIZE
        || bytes[13..16] != [0; 3]
    {
        return Floor::Unknown;
    }
    // Unavailable and rejected carry no floor, with or without stray values.
    match State::from_code(bytes[12]) {
        Some(State::Captured) if floor <= booted => Floor::Known { floor, booted },
        _ => Floor::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: FloorHandoff = FloorHandoff::captured(7, 9);

    #[test]
    fn accepts_exact_captured_records() {
        assert_eq!(
            decode(&GOOD.to_bytes()),
            Floor::Known {
                floor: 7,
                booted: 9
            }
        );
        // An absent floor variable is captured floor 0; equal values are valid.
        for (floor, booted) in [(0, 0), (0, 5), (9, 9), (u64::MAX, u64::MAX)] {
            assert_eq!(
                decode(&FloorHandoff::captured(floor, booted).to_bytes()),
                Floor::Known { floor, booted }
            );
        }
    }

    #[test]
    fn absent_record_reads_unknown() {
        // Older loaders zero the whole BootInfo page and write no record.
        assert_eq!(decode(&[0; FLOOR_SIZE]), Floor::Unknown);
    }

    #[test]
    fn rejects_every_single_header_corruption() {
        let good = GOOD.to_bytes();
        for (index, value) in [
            (0, b'X'),
            (7, 1),
            (8, 0),
            (8, 2),
            (9, 1),
            (10, 31),
            (10, 33),
            (11, 1),
            (12, 3),
            (12, 0xff),
            (13, 1),
            (14, 1),
            (15, 0x80),
        ] {
            let mut bad = good;
            bad[index] = value;
            assert_eq!(decode(&bad), Floor::Unknown, "byte {index} = {value}");
        }
    }

    #[test]
    fn rejects_version_skew_in_both_directions() {
        for version in [0u16, 2] {
            let mut bad = GOOD;
            bad.version = version;
            assert_eq!(decode(&bad.to_bytes()), Floor::Unknown, "v{version}");
        }
    }

    #[test]
    fn non_captured_states_never_yield_a_floor() {
        for record in [FloorHandoff::unavailable(), FloorHandoff::rejected()] {
            assert_eq!(decode(&record.to_bytes()), Floor::Unknown);
            for (floor, booted) in [(1, 0), (0, 1), (3, 9)] {
                let mut stray = record;
                stray.effective_floor = floor;
                stray.booted_version = booted;
                assert_eq!(decode(&stray.to_bytes()), Floor::Unknown);
            }
        }
    }

    #[test]
    fn rejects_floor_above_booted_version() {
        for (floor, booted) in [(10, 9), (1, 0), (u64::MAX, 0)] {
            assert_eq!(
                decode(&FloorHandoff::captured(floor, booted).to_bytes()),
                Floor::Unknown
            );
        }
    }

    #[test]
    fn offset_checker_finds_overlaps() {
        // 272 lies inside the legacy SMP information (256..312).
        assert!(!clear_of(272, (256, 56)));
        assert!(!clear_of(FLOOR_OFFSET, (FLOOR_OFFSET + 31, 1)));
        assert!(!clear_of(FLOOR_OFFSET, (FLOOR_OFFSET - 1, 2)));
        assert!(clear_of(FLOOR_OFFSET, (256, 64)));
        assert!(clear_of(FLOOR_OFFSET, (FLOOR_OFFSET + 32, 8)));
    }

    #[test]
    fn arbitrary_bytes_never_panic_and_only_valid_records_are_known() {
        // Deterministic xorshift; mostly random, some on a valid header.
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        for round in 0..20_000 {
            let mut bytes = [0u8; FLOOR_SIZE];
            for byte in &mut bytes {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                *byte = seed as u8;
            }
            if round % 2 == 0 {
                bytes[..16].copy_from_slice(&GOOD.to_bytes()[..16]);
            }
            if let Floor::Known { floor, booted } = decode(&bytes) {
                assert_eq!(bytes[..16], GOOD.to_bytes()[..16]);
                assert!(floor <= booted);
                assert_eq!(FloorHandoff::captured(floor, booted).to_bytes(), bytes);
            }
        }
    }
}
