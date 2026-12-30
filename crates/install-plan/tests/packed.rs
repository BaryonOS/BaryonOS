//! The place of a sector of the medium among the pieces that the loader reads.
use install_plan::{
    packed, Part, FIRMWARE_SECTORS, PIECES, PIECES_SECTORS, RECOVERY_INBOX, STORE_SECTORS,
};

#[test]
fn every_piece_follows_the_one_before_it() {
    let mut place = 0;
    for (part, first, count) in PIECES {
        assert_eq!(packed(part, first, count), Some(place));
        assert_eq!(packed(part, first + count - 1, 1), Some(place + count - 1));
        // A read never runs on into the next piece.
        assert_eq!(packed(part, first + count - 1, 2), None);
        place += count;
    }
    assert_eq!(place, PIECES_SECTORS);
}

#[test]
fn what_no_installation_reads_has_no_place() {
    let (_, inbox, slot) = PIECES[2];
    assert_eq!(PIECES[3], (Part::Store, RECOVERY_INBOX, slot));
    for (part, first, count) in [
        (Part::Firmware, FIRMWARE_SECTORS, 1),
        (Part::Store, 0, 9),
        (Part::Store, 8, 1),
        (Part::Store, inbox - 1, 1),
        (Part::Store, RECOVERY_INBOX + slot, 1),
        (Part::Store, STORE_SECTORS, 1),
        (Part::Store, u64::MAX, 1),
        (Part::Firmware, 0, u64::MAX),
        (Part::Firmware, 1, u64::MAX),
    ] {
        assert_eq!(packed(part, first, count), None, "{part:?} {first} {count}");
    }
}

#[test]
fn release_and_recovery_inboxes_have_distinct_packed_ranges() {
    let (release_part, release, count) = PIECES[2];
    let (recovery_part, recovery, recovery_count) = PIECES[3];
    assert_eq!(recovery, RECOVERY_INBOX);
    assert_eq!(recovery_count, count);
    assert_eq!(
        packed(recovery_part, recovery, count),
        packed(release_part, release, count).map(|at| at + count)
    );
    assert_eq!(PIECES_SECTORS, FIRMWARE_SECTORS + 2 * count + 16);
}
