//! Public-API tests for the installation-plan model (IN-01, IN-02, FR-O08).
use install_plan::{
    execute_allowed, plan, revalidate_target, scan, Action, Classification, DiskEntry,
    DiskIdentity, Medium, Part, ReadOnlyTarget, Refusal, FIRMWARE_SECTORS, MAX_IDENTITY,
    MIN_DATA_SECTORS, MIN_TARGET_SECTORS, STORE_SECTORS,
};

/// A disk that is large enough.
const SIZE: u64 = MIN_TARGET_SECTORS + 1;

const ALL: [Classification; 6] = [
    Classification::Blank,
    Classification::Interrupted,
    Classification::BaryonVolume { version: 4 },
    Classification::Foreign,
    Classification::Corrupt,
    Classification::Unknown,
];

fn id(name: &str) -> DiskIdentity {
    DiskIdentity::new(name.as_bytes()).unwrap()
}

fn disk(name: &str, capacity_sectors: u64, classification: Classification) -> DiskEntry {
    DiskEntry {
        identity: id(name),
        capacity_sectors,
        classification,
    }
}

#[test]
fn every_classification_and_capacity_maps_to_one_action() {
    for classification in ALL {
        for capacity in [0, MIN_TARGET_SECTORS - 1, MIN_TARGET_SECTORS, u64::MAX] {
            let inventory = [disk("bus0", capacity, classification)];
            let planned = plan(&inventory, &id("bus0")).unwrap();
            let expected = match classification {
                Classification::Blank | Classification::Interrupted => {
                    if capacity >= MIN_TARGET_SECTORS {
                        Action::FormatBlank
                    } else {
                        Action::Refuse(Refusal::TooSmall)
                    }
                }
                _ => Action::Refuse(Refusal::NotBlank),
            };
            assert_eq!(planned.action(), expected, "{classification:?} {capacity}");
            assert_eq!(*planned.target(), inventory[0]);
            // Only a FormatBlank plan can be confirmed; a refusal never authorises.
            assert_eq!(planned.confirm().is_some(), expected == Action::FormatBlank);
        }
    }
}

#[test]
fn unknown_and_corrupt_are_never_treated_as_blank() {
    for classification in [Classification::Unknown, Classification::Corrupt] {
        let inventory = [disk("bus0", u64::MAX, classification)];
        let planned = plan(&inventory, &id("bus0")).unwrap();
        assert_eq!(planned.action(), Action::Refuse(Refusal::NotBlank));
        assert!(planned.confirm().is_none());
    }
}

#[test]
fn confirmation_of_one_disk_does_not_authorise_an_equal_sized_other() {
    let a = disk("bus0", SIZE, Classification::Blank);
    let b = disk("bus1", SIZE, Classification::Blank);
    let confirm = || plan(&[a, b], &a.identity).unwrap().confirm().unwrap();
    assert!(execute_allowed(&[a, b], confirm()));
    assert!(execute_allowed(&[b, a], confirm()));
    // Target unplugged and an identical-size blank disk left in its place.
    assert!(!execute_allowed(&[b], confirm()));
}

#[test]
fn reclassification_after_confirmation_invalidates_it() {
    let before = disk("bus0", SIZE, Classification::Blank);
    let confirm = || {
        plan(&[before], &before.identity)
            .unwrap()
            .confirm()
            .unwrap()
    };
    for classification in &ALL[1..] {
        let after = DiskEntry {
            classification: *classification,
            ..before
        };
        assert!(!execute_allowed(&[after], confirm()), "{classification:?}");
    }
}

#[test]
fn capacity_change_after_confirmation_invalidates_it() {
    let before = disk("bus0", SIZE, Classification::Blank);
    let confirm = || {
        plan(&[before], &before.identity)
            .unwrap()
            .confirm()
            .unwrap()
    };
    for capacity in [SIZE - 1, SIZE + 1] {
        let after = DiskEntry {
            capacity_sectors: capacity,
            ..before
        };
        assert!(!execute_allowed(&[after], confirm()));
    }
}

#[test]
fn empty_inventory_yields_no_plan_and_no_execution() {
    assert!(plan(&[], &id("bus0")).is_none());
    let a = disk("bus0", SIZE, Classification::Blank);
    let confirmation = plan(&[a], &a.identity).unwrap().confirm().unwrap();
    assert!(!execute_allowed(&[], confirmation));
}

#[test]
fn duplicate_identity_is_ambiguous() {
    let a = disk("bus0", SIZE, Classification::Blank);
    assert!(plan(&[a, a], &a.identity).is_none());
    let confirmation = plan(&[a], &a.identity).unwrap().confirm().unwrap();
    // A second disk reporting the same identity appears after confirmation.
    assert!(!execute_allowed(&[a, a], confirmation));
}

#[test]
fn identity_is_compared_exactly() {
    assert!(DiskIdentity::new(b"").is_none());
    assert!(DiskIdentity::new(&[7; MAX_IDENTITY + 1]).is_none());
    let longest = DiskIdentity::new(&[7; MAX_IDENTITY]).unwrap();
    assert_eq!(longest.as_bytes(), &[7; MAX_IDENTITY]);
    // A prefix, or trailing zero bytes, name a different disk.
    assert_ne!(id("bus1"), id("bus10"));
    assert_ne!(
        DiskIdentity::new(b"bus1").unwrap(),
        DiskIdentity::new(b"bus1\0").unwrap()
    );
    let inventory = [disk("bus10", SIZE, Classification::Blank)];
    assert!(plan(&inventory, &id("bus1")).is_none());
}

#[test]
fn the_layout_has_the_sizes_of_the_medium_and_room_for_the_volume() {
    assert_eq!(FIRMWARE_SECTORS, 64 * 2048);
    assert_eq!(STORE_SECTORS, 196_652);
    assert_eq!(MIN_DATA_SECTORS, 64 * 2048);
    // Four reserved sectors before the volume.
    const { assert!(4 + volume_core::VOLUME_SECTORS_V5 <= MIN_DATA_SECTORS) };
    // 1 MiB with the table, 64 and 97 MiB of copies, the data, the second table.
    assert_eq!(MIN_TARGET_SECTORS, 162 * 2048 + MIN_DATA_SECTORS + 33);
}

/// An installer that never finds anything of its own.
struct NoMedium;
impl Medium for NoMedium {
    fn read(&mut self, _: Part, _: u64, _: &mut [u8]) -> Option<usize> {
        None
    }
}

/// Zeros, up to the last read.
struct Reader {
    binding: Option<(DiskIdentity, u64)>,
    after: Option<(DiskIdentity, u64)>,
    /// How many bytes the last read fills and reports, and the last byte.
    last: (usize, Option<usize>, u8),
    next: u64,
}

impl ReadOnlyTarget for Reader {
    fn binding(&self) -> Option<(DiskIdentity, u64)> {
        self.binding
    }

    fn read(&mut self, first: u64, out: &mut [u8]) -> Option<usize> {
        if first != self.next {
            // After content was found: is it a table of the installer?
            assert!(self.next >= SIZE);
            out.fill(0);
            return Some(out.len());
        }
        self.next += (out.len() / 512) as u64;
        if self.next < SIZE {
            out.fill(0);
            return Some(out.len());
        }
        self.binding = self.after;
        let (filled, reported, byte) = self.last;
        out[..filled].fill(0);
        if filled == out.len() {
            *out.last_mut().unwrap() = byte;
        }
        reported
    }
}

#[test]
fn the_consent_holds_only_for_the_same_open_disk_that_is_empty_to_the_last_byte() {
    let entry = disk("vm", SIZE, Classification::Blank);
    let expected = Some((entry.identity, SIZE));
    // The disk ends with one read of this size.
    let rest = (SIZE % 8) as usize * 512;
    let empty = (rest, Some(rest), 0);
    let check = |inventory: &[DiskEntry], binding, after, last| {
        let consent = plan(&[entry], &entry.identity).unwrap().confirm().unwrap();
        let reader = Reader {
            binding,
            after,
            last,
            next: 0,
        };
        revalidate_target(inventory, consent, reader, &mut NoMedium, |_| true).is_ok()
    };
    assert!(rest > 0);
    assert!(check(&[entry], expected, expected, empty));
    for bad in [
        (rest, Some(rest), 1),
        (rest, None, 0),
        (rest, Some(rest - 1), 0),
        (rest, Some(rest + 1), 0),
        (rest - 1, Some(rest), 0),
    ] {
        assert!(!check(&[entry], expected, expected, bad), "{bad:?}");
    }
    assert!(!check(&[entry, entry], expected, expected, empty));
    for stale in [
        None,
        Some((id("other"), SIZE)),
        Some((entry.identity, SIZE + 1)),
    ] {
        assert!(!check(&[entry], stale, expected, empty));
        assert!(!check(&[entry], expected, stale, empty));
    }
}

#[test]
fn a_disk_without_sectors_is_not_blank() {
    let mut reader = Reader {
        binding: Some((id("vm"), 0)),
        after: None,
        last: (0, None, 0),
        next: 0,
    };
    let entry = scan(&mut reader, &mut NoMedium).unwrap();
    assert_eq!(entry.classification, Classification::Unknown);
}
