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
    let confirm = || plan(&[a, b], &a.identity).unwrap().confirm().unwrap();
    assert!(execute_allowed(&[a, b], confirm()));
    assert!(execute_allowed(&[b, a], confirm()));
    // Target unplugged and an identical-size blank disk left in its place.
    assert!(!execute_allowed(&[b], confirm()));
}

#[test]
fn reclassification_after_confirmation_invalidates_it() {
    let before = disk("bus0", 4096, Classification::Blank);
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
    let before = disk("bus0", 4096, Classification::Blank);
    let confirm = || {
        plan(&[before], &before.identity)
            .unwrap()
            .confirm()
            .unwrap()
    };
    for capacity in [4095, 4097] {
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
    let a = disk("bus0", 4096, Classification::Blank);
    let confirmation = plan(&[a], &a.identity).unwrap().confirm().unwrap();
    assert!(!execute_allowed(&[], confirmation));
}

#[test]
fn duplicate_identity_is_ambiguous() {
    let a = disk("bus0", 4096, Classification::Blank);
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
    let inventory = [disk("bus10", 4096, Classification::Blank)];
    assert!(plan(&inventory, &id("bus1")).is_none());
}

#[test]
fn minimum_target_follows_the_volume_geometry() {
    // Four reserved sectors before the volume grant, then the v4 volume.
    assert_eq!(MIN_TARGET_SECTORS, 4 + volume_core::VOLUME_SECTORS_V4);
}

#[test]
fn confirmation_requires_a_fresh_blank_scan_through_the_last_byte() {
    let count = MIN_TARGET_SECTORS + 1;
    let mut image = vec![0; count as usize * volume_core::SECTOR];
    let scan = |bytes: &[u8]| {
        let mut next = 0;
        let entry = install_plan::scan_for_blank(id("vm"), count, |sector, out| {
            assert_eq!(sector, next);
            next += 1;
            let start = sector as usize * out.len();
            out.copy_from_slice(&bytes[start..start + volume_core::SECTOR]);
            Some(out.len())
        });
        assert_eq!(next, count);
        entry
    };
    let original = scan(&image);
    let planned = plan(&[original], &id("vm")).unwrap();
    assert!(execute_allowed(&[scan(&image)], planned.confirm().unwrap()));

    // The volume-sized prefix is still empty. The target as a whole is not.
    *image.last_mut().unwrap() = 1;
    let changed = scan(&image);
    assert_eq!(changed.classification, Classification::Unknown);
    assert!(!execute_allowed(&[changed], planned.confirm().unwrap()));
}

#[test]
fn an_empty_range_never_proves_a_blank_device() {
    let entry = install_plan::scan_for_blank(id("vm"), 0, |_, _| unreachable!());
    assert_eq!(entry.classification, Classification::Unknown);
}

#[test]
fn scan_for_blank_rejects_faulty_and_dishonest_reads() {
    let identity = id("bus0");
    let capacity = MIN_TARGET_SECTORS;
    for (written, reported) in [
        (512, None),
        (512, Some(511)),
        (512, Some(513)),
        (511, Some(512)),
    ] {
        let mut reads = 0;
        let entry = install_plan::scan_for_blank(identity, capacity, |sector, buf| {
            reads += 1;
            if sector == capacity / 2 {
                buf[..written].fill(0);
                return reported;
            }
            buf.fill(0);
            Some(buf.len())
        });
        assert_eq!(reads, capacity / 2 + 1);
        assert_eq!(entry.classification, Classification::Unknown);
        let inventory = [entry];
        let planned = plan(&inventory, &identity).unwrap();
        assert_eq!(planned.action(), Action::Refuse(Refusal::NotBlank));
        assert!(planned.confirm().is_none());
    }
}

struct Reader {
    binding: Option<(DiskIdentity, u64)>,
    after: Option<(DiskIdentity, u64)>,
    last_byte: Option<u8>,
    reads: u64,
}

impl install_plan::ReadOnlyTarget for Reader {
    fn binding(&self) -> Option<(DiskIdentity, u64)> {
        self.binding
    }

    fn read_sector(&mut self, sector: u64, out: &mut [u8; 512]) -> Option<usize> {
        assert_eq!(self.binding, Some((id("vm"), MIN_TARGET_SECTORS)));
        assert_eq!(sector, self.reads);
        self.reads += 1;
        out.fill(0);
        if self.reads == MIN_TARGET_SECTORS {
            self.binding = self.after;
            out[511] = self.last_byte?;
        }
        Some(out.len())
    }
}

#[test]
fn bound_target_rechecks_the_handle_and_the_final_sector() {
    let entry = disk("vm", MIN_TARGET_SECTORS, Classification::Blank);
    let expected = Some((entry.identity, entry.capacity_sectors));
    let check = |inventory: &[DiskEntry], binding, after, last_byte| {
        let consent = plan(&[entry], &entry.identity).unwrap().confirm().unwrap();
        let reader = Reader {
            binding,
            after,
            last_byte,
            reads: 0,
        };
        install_plan::revalidate_target(inventory, consent, reader)
    };
    let reader = check(&[entry], expected, expected, Some(0)).unwrap();
    assert_eq!(reader.reads, MIN_TARGET_SECTORS);
    assert!(check(&[entry], expected, expected, Some(1)).is_none());
    assert!(check(&[entry], expected, expected, None).is_none());
    assert!(check(&[entry, entry], expected, expected, Some(0)).is_none());
    for stale in [
        None,
        Some((id("other"), MIN_TARGET_SECTORS)),
        Some((entry.identity, MIN_TARGET_SECTORS + 1)),
    ] {
        assert!(check(&[entry], stale, expected, Some(0)).is_none());
        assert!(check(&[entry], expected, stale, Some(0)).is_none());
    }
}
