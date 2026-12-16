//! Public-API tests for the installation-plan model (IN-01, IN-02, FR-O08).
use install_plan::{
    execute_allowed, plan, Action, Classification, DiskEntry, DiskIdentity, Refusal, MAX_IDENTITY,
    MIN_TARGET_SECTORS,
};

const ALL: [Classification; 5] = [
    Classification::Blank,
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
                Classification::Blank if capacity >= MIN_TARGET_SECTORS => Action::FormatBlank,
                Classification::Blank => Action::Refuse(Refusal::TooSmall),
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
fn capacity_boundary_is_680_sectors() {
    assert_eq!(MIN_TARGET_SECTORS, 680);
    let small = [disk("bus0", 679, Classification::Blank)];
    assert_eq!(
        plan(&small, &id("bus0")).unwrap().action(),
        Action::Refuse(Refusal::TooSmall)
    );
    let exact = [disk("bus0", 680, Classification::Blank)];
    assert_eq!(
        plan(&exact, &id("bus0")).unwrap().action(),
        Action::FormatBlank
    );
}

#[test]
fn confirmation_of_one_disk_does_not_authorise_an_equal_sized_other() {
    let a = disk("bus0", 4096, Classification::Blank);
    let b = disk("bus1", 4096, Classification::Blank);
    let confirmation = plan(&[a, b], &a.identity).unwrap().confirm().unwrap();
    assert!(execute_allowed(&[a, b], &confirmation));
    assert!(execute_allowed(&[b, a], &confirmation));
    // Target unplugged and an identical-size blank disk left in its place.
    assert!(!execute_allowed(&[b], &confirmation));
}

#[test]
fn reclassification_after_confirmation_invalidates_it() {
    let before = disk("bus0", 4096, Classification::Blank);
    let confirmation = plan(&[before], &before.identity)
        .unwrap()
        .confirm()
        .unwrap();
    for classification in &ALL[1..] {
        let after = DiskEntry {
            classification: *classification,
            ..before
        };
        assert!(
            !execute_allowed(&[after], &confirmation),
            "{classification:?}"
        );
    }
}

#[test]
fn capacity_change_after_confirmation_invalidates_it() {
    let before = disk("bus0", 4096, Classification::Blank);
    let confirmation = plan(&[before], &before.identity)
        .unwrap()
        .confirm()
        .unwrap();
    for capacity in [4095, 4097] {
        let after = DiskEntry {
            capacity_sectors: capacity,
            ..before
        };
        assert!(!execute_allowed(&[after], &confirmation));
    }
}

#[test]
fn empty_inventory_yields_no_plan_and_no_execution() {
    assert!(plan(&[], &id("bus0")).is_none());
    let a = disk("bus0", 4096, Classification::Blank);
    let confirmation = plan(&[a], &a.identity).unwrap().confirm().unwrap();
    assert!(!execute_allowed(&[], &confirmation));
}

#[test]
fn duplicate_identity_is_ambiguous() {
    let a = disk("bus0", 4096, Classification::Blank);
    assert!(plan(&[a, a], &a.identity).is_none());
    let confirmation = plan(&[a], &a.identity).unwrap().confirm().unwrap();
    // A second disk reporting the same identity appears after confirmation.
    assert!(!execute_allowed(&[a, a], &confirmation));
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
    let inventory = [disk("bus10", 4096, Classification::Blank)];
    assert!(plan(&inventory, &id("bus1")).is_none());
}

#[test]
fn minimum_target_follows_the_volume_geometry() {
    // Four reserved sectors before the volume grant, then the v4 volume.
    assert_eq!(MIN_TARGET_SECTORS, 4 + volume_core::VOLUME_SECTORS_V4);
}
