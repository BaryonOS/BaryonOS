//! S09 R5 destination scope on the test-only disk 1 (S09-R5-DEST-FORMAT.md
//! section 5; B's condition D1 on #821). The destination service addresses
//! relative sectors `[0, SECTORS)`; the kernel maps them to absolute
//! `[FIRST_SECTOR, FIRST_SECTOR + SECTORS)` of device 1 only. Sectors 0..4 and
//! 2044..2048 of the 2048-sector test disk are canaries outside the scope.
//!
//! This is the one bound function of D1: the kernel derives the grant and
//! maps every destination request through [`absolute`], nothing else.

/// Device index of the test-only second virtio-blk disk (`00:06.0`).
pub const DEVICE: u32 = 1;
/// First absolute sector of the scope (mirrors device 0's `FIRST_SECTOR`).
pub const FIRST_SECTOR: u64 = 4;
/// Scope length; also the formatted sector count of 2.6.
pub const SECTORS: u64 = 2040;
/// Size of the runner's blank disk-1 image (`DISK1_SECTORS`).
const DISK_SECTORS: u64 = 2048;
// Four canary sectors on each side of the scope, inside the test disk.
const _: () =
    assert!(DEVICE == 1 && FIRST_SECTOR >= 4 && FIRST_SECTOR + SECTORS + 4 <= DISK_SECTORS);

/// Absolute first sector of the relative run `[relative, relative + count)`,
/// or `None` unless `1 <= count` and the whole run lies inside the scope.
/// Every addition is checked, so no wrap can bring a run back in range.
pub const fn absolute(relative: u64, count: u64) -> Option<u64> {
    if count == 0 {
        return None;
    }
    match relative.checked_add(count) {
        Some(end) if end <= SECTORS => FIRST_SECTOR.checked_add(relative),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b_d1_edges() {
        assert_eq!(absolute(0, 1), Some(4));
        assert_eq!(absolute(2039, 1), Some(2043));
        assert_eq!(absolute(2040, 1), None);
        assert_eq!(absolute(2039, 2), None);
        assert_eq!(absolute(0, 0), None);
        assert_eq!(absolute(2039, 0), None);
        assert_eq!(absolute(u64::MAX, 1), None);
        assert_eq!(absolute(1, u64::MAX), None);
        assert_eq!(absolute(0, SECTORS), Some(4));
        assert_eq!(absolute(0, SECTORS + 1), None);
    }

    #[test]
    fn scope_stays_inside_the_test_disk_with_canaries_on_both_sides() {
        for relative in 0..SECTORS {
            let sector = absolute(relative, 1).unwrap();
            assert!((FIRST_SECTOR..FIRST_SECTOR + SECTORS).contains(&sector));
        }
    }
}
