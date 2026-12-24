//! The place of a sector of the medium among the pieces that the loader reads.
use install_plan::{packed, Part, FIRMWARE_SECTORS, PIECES, PIECES_SECTORS, STORE_SECTORS};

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
    for (part, first, count) in [
        (Part::Firmware, FIRMWARE_SECTORS, 1),
        (Part::Store, 0, 2),
        (Part::Store, 1, 1),
        (Part::Store, inbox - 1, 1),
        (Part::Store, inbox + slot, 1),
        (Part::Store, STORE_SECTORS, 1),
        (Part::Store, u64::MAX, 1),
        (Part::Firmware, 0, u64::MAX),
        (Part::Firmware, 1, u64::MAX),
    ] {
        assert_eq!(packed(part, first, count), None, "{part:?} {first} {count}");
    }
}
