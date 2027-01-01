//! The place of a sector of the medium among the pieces that the loader reads.
use install_plan::{packed, pieces, Part, FIRMWARE_SECTORS, INBOX, RECOVERY_INBOX, STORE_SECTORS};

const MOST: u32 = 131_072;

#[test]
fn every_piece_follows_the_one_before_it() {
    for images in [[MOST; 2], [16, 4096], [0; 2]] {
        let mut place = 0;
        for (part, first, count) in pieces(images) {
            assert_eq!(packed(images, part, first, count), Some(place));
            assert_eq!(
                packed(images, part, first + count - 1, 1),
                Some(place + count - 1)
            );
            // A read never runs on into the next piece.
            assert_eq!(packed(images, part, first + count - 1, 2), None);
            place += count;
        }
        let images = u64::from(images[0]) + u64::from(images[1]);
        assert_eq!(place, FIRMWARE_SECTORS + 48 + images);
    }
}

#[test]
fn what_no_installation_reads_has_no_place() {
    // Images of the most sectors fill their places exactly.
    let slot = 16 + u64::from(MOST);
    assert_eq!(pieces([MOST; 2])[2], (Part::Store, INBOX, slot));
    assert_eq!(pieces([MOST; 2])[3], (Part::Store, RECOVERY_INBOX, slot));
    assert_eq!(INBOX + slot, RECOVERY_INBOX);
    for (part, first, count) in [
        (Part::Firmware, FIRMWARE_SECTORS, 1),
        (Part::Store, 0, 9),
        (Part::Store, 8, 1),
        (Part::Store, INBOX - 1, 1),
        (Part::Store, RECOVERY_INBOX + slot, 1),
        (Part::Store, STORE_SECTORS, 1),
        (Part::Store, u64::MAX, 1),
        (Part::Firmware, 0, u64::MAX),
        (Part::Firmware, 1, u64::MAX),
    ] {
        assert_eq!(
            packed([MOST; 2], part, first, count),
            None,
            "{part:?} {first} {count}"
        );
    }
    // Behind a shorter image, in the place of that image.
    assert_eq!(packed([16, 24], Part::Store, INBOX + 32, 1), None);
    assert_eq!(packed([16, 24], Part::Store, RECOVERY_INBOX + 40, 1), None);
}

#[test]
fn release_and_recovery_inboxes_have_distinct_packed_ranges() {
    let images = [16, 24];
    let release = packed(images, Part::Store, INBOX, 32).unwrap();
    let recovery = packed(images, Part::Store, RECOVERY_INBOX, 40);
    assert_eq!(recovery, Some(release + 32));
}
