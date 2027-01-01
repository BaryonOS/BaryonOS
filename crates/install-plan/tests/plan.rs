//! Public-API tests for the installation-plan model (IN-01, IN-02, FR-O08).
use install_plan::{
    execute_allowed, plan, revalidate_target, scan, Action, Classification, DiskEntry,
    DiskIdentity, Medium, Part, ReadOnlyTarget, Refusal, FIRMWARE_SECTORS, MAX_IDENTITY,
    MIN_DATA_SECTORS, MIN_TARGET_SECTORS, SECTOR, STORE_SECTORS,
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
    assert_eq!(STORE_SECTORS, 786_752);
    assert_eq!(MIN_DATA_SECTORS, 64 * 2048);
    // Four reserved sectors before the volume.
    const { assert!(4 + volume_core::VOLUME_SECTORS_V5 <= MIN_DATA_SECTORS) };
    // 1 MiB with the table, 64 and 385 MiB of copies, the data, the second table.
    assert_eq!(MIN_TARGET_SECTORS, 450 * 2048 + MIN_DATA_SECTORS + 33);
}

/// An installer that never finds anything of its own.
struct NoMedium;
impl Medium for NoMedium {
    fn images(&self) -> [u32; 2] {
        [0; 2]
    }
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

struct Bulk {
    maximum: usize,
    capacity: u64,
    calls: std::rc::Rc<std::cell::RefCell<Vec<(u64, usize)>>>,
    fault: Option<(u64, usize, Option<usize>)>,
    nonzero: Option<u64>,
}
impl ReadOnlyTarget for Bulk {
    fn binding(&self) -> Option<(DiskIdentity, u64)> {
        Some((id("bulk"), self.capacity))
    }
    fn read_limit(&self) -> usize {
        self.maximum
    }
    fn read(&mut self, first: u64, out: &mut [u8]) -> Option<usize> {
        if out.len() >= 4096 {
            assert!(out.as_ptr().addr().is_multiple_of(4096));
        }
        assert!(out.len() <= 4096 || out.len() == 8192);
        assert!(out.len() <= self.maximum.max(4096));
        self.calls.borrow_mut().push((first, out.len()));
        if let Some((at, filled, reported)) = self.fault {
            if first <= at && at < first + (out.len() / SECTOR) as u64 {
                let filled = filled.min(out.len());
                out[..filled].fill(0);
                return reported;
            }
        }
        out.fill(0);
        if let Some(at) = self.nonzero {
            let start = first * SECTOR as u64;
            if start <= at && at < start + out.len() as u64 {
                out[(at - start) as usize] = 1;
            }
        }
        Some(out.len())
    }
}
fn bulk(maximum: usize, capacity: u64) -> Bulk {
    Bulk {
        maximum,
        capacity,
        calls: Default::default(),
        fault: None,
        nonzero: None,
    }
}
#[test]
fn bulk_scans_use_only_complete_advertised_eight_kib_batches_and_exact_tails() {
    for capacity in 16..=47 {
        for maximum in [4096, 5000, 8192, usize::MAX] {
            let mut reader = bulk(maximum, capacity);
            let found = scan(&mut reader, &mut NoMedium).unwrap();
            assert_eq!(found.classification, Classification::Blank);
            let mut first = 0;
            for &(sector, length) in reader.calls.borrow().iter() {
                let expected = if maximum >= 8192 && capacity - first >= 16 {
                    8192
                } else {
                    ((capacity - first).min(8) as usize) * SECTOR
                };
                assert_eq!((sector, length), (first, expected));
                first += (length / SECTOR) as u64;
            }
            assert_eq!(first, capacity);
        }
    }
}

#[test]
fn a_bulk_failure_short_read_or_unfilled_second_page_never_approves() {
    let capacity = MIN_TARGET_SECTORS + 1;
    for (filled, reported) in [
        (0, None),
        (8192, Some(8191)),
        (8192, Some(8193)),
        (4096, Some(8192)),
    ] {
        let mut reader = bulk(8192, capacity);
        reader.fault = Some((0, filled, reported));
        let calls = reader.calls.clone();
        let entry = disk("bulk", capacity, Classification::Blank);
        let confirmation = plan(&[entry], &entry.identity).unwrap().confirm().unwrap();
        assert!(
            revalidate_target(&[entry], confirmation, reader, &mut NoMedium, |_| true).is_err()
        );
        if reported != Some(8192) {
            assert_eq!(&*calls.borrow(), &[(0, 8192)]);
        }
    }
}
#[test]
fn every_byte_in_the_second_half_and_final_tail_can_refuse_a_bulk_target() {
    let capacity = MIN_TARGET_SECTORS + 1;
    for at in [4096, 8191, capacity * SECTOR as u64 - 1] {
        let mut reader = bulk(8192, capacity);
        reader.nonzero = Some(at);
        let entry = disk("bulk", capacity, Classification::Blank);
        let confirmation = plan(&[entry], &entry.identity).unwrap().confirm().unwrap();
        assert!(
            revalidate_target(&[entry], confirmation, reader, &mut NoMedium, |_| true).is_err()
        );
    }
}
#[test]
fn bulk_revalidation_covers_every_sector_and_cancellation_stays_terminal() {
    let capacity = MIN_TARGET_SECTORS + 1;
    for cancel in [false, true] {
        let reader = bulk(8192, capacity);
        let calls = reader.calls.clone();
        let entry = disk("bulk", capacity, Classification::Blank);
        let confirmation = plan(&[entry], &entry.identity).unwrap().confirm().unwrap();
        let mut done = 0;
        let result = revalidate_target(&[entry], confirmation, reader, &mut NoMedium, |p| {
            done = p.done;
            !cancel
        });
        if cancel {
            assert!(matches!(result, Err(install_plan::Failure::Cancelled)));
            assert_eq!(done, 16);
            assert_eq!(&*calls.borrow(), &[(0, 8192)]);
        } else {
            assert!(result.is_ok());
            assert_eq!(done, capacity);
            let calls = calls.borrow();
            let mut next = 0;
            for &(first, len) in calls.iter() {
                assert_eq!(first, next);
                next += (len / SECTOR) as u64;
            }
            assert_eq!(next, capacity);
        }
    }
}
