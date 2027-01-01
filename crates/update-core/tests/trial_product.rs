//! Host model checks for the product mode of the REL-05 decision
//! (`update_core::trial::product_step`, ADR-B03-PRODUCT-TPM-20261217 item 2
//! and slice P1) and the two-slot recovery selection. Pure host evidence: no
//! loader, kernel, TPM, UEFI or QEMU.
use std::sync::OnceLock;

use update_core::{trial::*, Reject};

const MAX_VERSION: u64 = 4;

type Disk = [Option<(u64, u8)>; 2];

fn digest(version: u64, variant: u8) -> [u8; 32] {
    static TABLE: OnceLock<Vec<[u8; 32]>> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        (0..=MAX_VERSION + 1)
            .flat_map(|v| (0..2u8).map(move |w| update_core::sha256(&[v as u8, w, 0x5a])))
            .collect()
    });
    table[(version as usize) * 2 + usize::from(variant)]
}

fn view(slot: Option<(u64, u8)>) -> Option<SlotView> {
    slot.map(|(version, variant)| SlotView {
        version,
        digest: digest(version, variant),
    })
}

fn views(disk: &Disk) -> [Option<SlotView>; 2] {
    [view(disk[0]), view(disk[1])]
}

#[derive(Clone, Debug)]
struct Store {
    uefi: u64,
    public_ok: bool,
    trial: Option<[u8; RECORD_LEN]>,
    confirm: Option<[u8; RECORD_LEN]>,
    floor: Option<[u8; RECORD_LEN]>,
    generation: Option<u64>,
}

impl Store {
    fn provisioned(floor: u64, uefi: u64) -> Self {
        Self {
            uefi,
            public_ok: true,
            trial: Some(TrialRecord::provisioned().encode()),
            confirm: None,
            floor: Some(
                FloorRecord {
                    revision: 1,
                    floor,
                    last_generation: 0,
                    last_digest: [0; 32],
                }
                .encode(),
            ),
            generation: Some(1),
        }
    }
    fn cleared(uefi: u64) -> Self {
        Self {
            uefi,
            public_ok: false,
            trial: None,
            confirm: None,
            floor: None,
            generation: None,
        }
    }
    /// A pending first attempt of `(version, 0)` in slot 1, optionally confirmed.
    fn pending(floor: u64, version: u64, confirmed: bool) -> Self {
        let mut s = Self::provisioned(floor, floor);
        let t = TrialRecord {
            state: TrialState::Pending,
            slot: 1,
            attempts: 1,
            reason: TrialReason::None,
            health_list: HEALTH_LIST_1,
            generation: 2,
            version,
            max_rejected: 0,
            digest: digest(version, 0)[..TRIAL_DIGEST_LEN].try_into().unwrap(),
        };
        s.trial = Some(t.encode());
        s.generation = Some(2);
        if confirmed {
            s.confirm = Some(
                ConfirmRecord {
                    slot: 1,
                    health_list: HEALTH_LIST_1,
                    verdict: VERDICT_PASS,
                    generation: 2,
                    version,
                    digest: digest(version, 0),
                }
                .encode(),
            );
        }
        s
    }
    fn floor_value(&self) -> u64 {
        self.floor
            .as_ref()
            .and_then(FloorRecord::decode)
            .map_or(0, |f| f.floor)
    }
    fn apply(&mut self, write: &Write) {
        match *write {
            Write::UefiFloor(v) => self.uefi = v,
            Write::Floor(r) => self.floor = Some(r.encode()),
            Write::IncrementGen { expect } => self.generation = Some(expect),
            Write::Trial(r) => self.trial = Some(r.encode()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dev {
    Verified,
    Unenrolled,
    Mismatch,
    Absent,
    Fault,
    PcrDirty,
}
const DEVS: [Dev; 6] = [
    Dev::Verified,
    Dev::Unenrolled,
    Dev::Mismatch,
    Dev::Absent,
    Dev::Fault,
    Dev::PcrDirty,
];

fn observe(store: &Store, disk: &Disk, hint: u8, dev: Dev) -> Observation {
    let identity = match dev {
        Dev::Unenrolled => Identity::Unenrolled,
        Dev::Mismatch => Identity::Mismatch,
        _ => Identity::Verified,
    };
    let tpm = match dev {
        Dev::Absent => Tpm::Absent,
        Dev::Fault => Tpm::Fault,
        Dev::PcrDirty => Tpm::PcrDirty,
        _ => Tpm::Ready(AnchorRead {
            public_ok: store.public_ok,
            trial: store.trial,
            confirm: store.confirm,
            floor: store.floor,
            generation: store.generation,
            identity,
        }),
    };
    Observation {
        tpm,
        uefi_floor: store.uefi,
        slots: views(disk),
        hint,
    }
}

fn stores() -> Vec<Store> {
    let mut v = vec![Store::cleared(0), Store::cleared(2)];
    for f in 1..=3 {
        for u in [0, f - 1, f, f + 1] {
            v.push(Store::provisioned(f, u));
        }
        v.push(Store::pending(f, f + 1, false));
        v.push(Store::pending(f, f + 1, true));
    }
    v
}

fn disk_options() -> Vec<Option<(u64, u8)>> {
    let mut v = vec![None];
    v.extend((0..=MAX_VERSION).map(|x| Some((x, 0))));
    v.push(Some((2, 1)));
    v
}

fn recovery_options() -> Vec<Option<(u64, u8)>> {
    let mut v = vec![None];
    v.extend((0..=MAX_VERSION).map(|x| Some((x, 0))));
    v
}

fn has(plan: &Plan, marker: Marker) -> bool {
    plan.markers.iter().any(|m| *m == marker)
}

struct Case<'a> {
    store: &'a Store,
    disk: Disk,
    hint: u8,
    dev: Dev,
    enrolled: bool,
    recovery: [Option<SlotView>; 2],
    min: u64,
}

/// Every product invariant, checked without the model's own classification.
fn check(c: &Case, plan: &Plan) {
    let ctx = || {
        format!(
            "store={:?} disk={:?} hint={} dev={:?} enrolled={} rec={:?} min={} plan={plan:?}",
            c.store, c.disk, c.hint, c.dev, c.enrolled, c.recovery, c.min
        )
    };
    let obs = observe(c.store, &c.disk, c.hint, c.dev);
    let uefi = (c.store.uefi != 0).then_some(c.store.uefi);
    let rec_floor = uefi.unwrap_or(0).max(c.min).max(1);
    let selected = select_recovery(&c.recovery, uefi, c.min);
    let rel05 = (c.dev == Dev::Verified).then(|| step(&obs, HEALTH_LIST_1));
    // Verified identity with an intact anchor: REL-05, gated by decision 4.
    if let Some(rel) = rel05 {
        if rel.outcome != Outcome::Halt(Halt::TpmAnchor) {
            check_verified(c, &rel, plan, uefi, &ctx());
            return;
        }
    }
    // Every other class: no write, no trial, the class is named.
    assert!(plan.writes.is_empty(), "write outside Verified: {}", ctx());
    assert!(
        !plan.path.iter().any(|s| *s == State::TrialStart),
        "trial outside Verified: {}",
        ctx()
    );
    let class = match c.dev {
        Dev::Verified => None, // ANCHOR_LOST or ANCHOR_BEHIND, from REL-05
        // As in REL-05, the failure marker names these two classes.
        Dev::Unenrolled | Dev::Mismatch => None,
        Dev::Absent if c.enrolled => Some(TpmClass::AbsentEnrolled),
        Dev::Absent => Some(TpmClass::Absent),
        Dev::Fault => Some(TpmClass::Fault),
        Dev::PcrDirty => Some(TpmClass::PcrDirty),
    };
    let named = plan.markers.iter().find_map(|m| match m {
        Marker::Tpm(k) => Some(*k),
        _ => None,
    });
    match class {
        Some(k) => assert_eq!(named, Some(k), "class marker: {}", ctx()),
        None if c.dev == Dev::Verified => assert!(
            matches!(named, Some(TpmClass::AnchorLost | TpmClass::AnchorBehind)),
            "{}",
            ctx()
        ),
        None => assert_eq!(named, None, "{}", ctx()),
    }
    // The failure marker says why recovery runs or why the boot halts.
    let (expect, fail) = match c.dev {
        Dev::Verified => (Halt::TpmAnchor, Marker::FailTpmAnchor),
        Dev::Unenrolled => (Halt::TpmUnenrolled, Marker::FailTpmUnenrolled),
        Dev::Mismatch => (Halt::TpmIdentity, Marker::FailTpmIdentity),
        _ if uefi.is_none() => (Halt::UefiFloorMissing, Marker::FailUefiFloorMissing),
        _ => (Halt::NoValidSlot, Marker::FailNoValidSlot),
    };
    let identity_class = matches!(c.dev, Dev::Verified | Dev::Unenrolled | Dev::Mismatch);
    let floor_slot_class = !identity_class;
    match plan.outcome {
        Outcome::Handover(h) => {
            // PCR 13: extended wherever TCG2 may be present; never OPEN.
            let phase = if h.mode == Mode::Recovery {
                Phase::Recovery
            } else {
                Phase::Closed
            };
            let extend = (c.dev != Dev::Absent).then_some(phase);
            assert_eq!(h.extend, extend, "PCR 13 rule: {}", ctx());
            // BootInfo carries the class of every non-Verified handover.
            let expect_class = match c.dev {
                Dev::Unenrolled => Some(TpmClass::Unenrolled),
                Dev::Mismatch => Some(TpmClass::Mismatch),
                _ => class.or(named),
            };
            assert!(expect_class.is_some(), "{}", ctx());
            assert_eq!(h.class, expect_class, "handover class: {}", ctx());
            if h.mode == Mode::Recovery {
                // Lowest qualifying recovery slot, never below the recovery floor.
                let v = c.recovery[usize::from(h.slot)].unwrap_or_else(|| panic!("{}", ctx()));
                assert_eq!((v.version, v.digest), (h.version, h.digest), "{}", ctx());
                assert!(h.version >= rec_floor, "recovery below floor: {}", ctx());
                assert_eq!(plan.floor, rec_floor, "plan floor: {}", ctx());
                for (i, o) in c.recovery.iter().enumerate() {
                    if let Some(o) = o.filter(|o| o.version >= rec_floor) {
                        assert!(
                            (h.version, h.slot) <= (o.version, i as u8),
                            "not the lowest qualifying: {}",
                            ctx()
                        );
                    }
                }
                assert!(has(
                    plan,
                    Marker::Recovery {
                        slot: h.slot,
                        version: h.version
                    }
                ));
                assert!(!has(plan, Marker::RecoveryRequired), "{}", ctx());
                assert!(has(plan, fail), "recovery reason: {}", ctx());
                if uefi.is_none() {
                    // ADR residual: reported in every class.
                    assert!(has(plan, Marker::FailUefiFloorMissing), "{}", ctx());
                }
                if floor_slot_class {
                    // Recovery only when the floor slot cannot boot.
                    let floor_slot = uefi.is_some_and(|u| {
                        let at: Vec<_> = c.disk.iter().flatten().filter(|s| s.0 == u).collect();
                        at.len() == 1 || (at.len() == 2 && at[0] == at[1])
                    });
                    assert!(!floor_slot, "recovery despite a floor slot: {}", ctx());
                }
            } else {
                // The floor slot alone: exactly the UEFI floor, a verified slot.
                assert_eq!(h.mode, Mode::KnownGood, "{}", ctx());
                assert!(floor_slot_class, "OS boot in identity class: {}", ctx());
                let u = uefi.unwrap_or_else(|| panic!("floor 0 boot: {}", ctx()));
                assert_eq!(h.version, u, "not the floor slot: {}", ctx());
                let v = view(c.disk[usize::from(h.slot)]).unwrap_or_else(|| panic!("{}", ctx()));
                assert_eq!((v.version, v.digest), (h.version, h.digest), "{}", ctx());
                for s in c.disk.iter().flatten().filter(|s| s.0 > u) {
                    assert!(has(plan, Marker::TrialRefused(s.0)), "held: {}", ctx());
                }
            }
            // A failed extend halts: no handover, still no write.
            let mut failed = *plan;
            failed.extend_failed();
            if h.extend.is_some() {
                assert_eq!(failed.outcome, Outcome::Halt(Halt::TpmExtend), "{}", ctx());
                assert!(has(&failed, Marker::FailTpmExtend), "{}", ctx());
                assert!(failed.writes.is_empty(), "{}", ctx());
            } else {
                assert_eq!(failed, *plan, "{}", ctx());
            }
        }
        Outcome::Halt(halt) => {
            assert!(selected.is_none(), "halt with a recovery image: {}", ctx());
            assert!(has(plan, Marker::RecoveryRequired), "{}", ctx());
            assert_eq!(halt, expect, "{}", ctx());
            assert!(has(plan, fail), "{}", ctx());
            let mut failed = *plan;
            failed.extend_failed();
            assert_eq!(failed, *plan, "extend on a halt: {}", ctx());
        }
    }
}

/// The Verified class: REL-05 unchanged unless a floor raise or a trial start
/// lacks a qualifying recovery image (owner decision 4), or no release may run.
fn check_verified(c: &Case, rel: &Plan, plan: &Plan, uefi: Option<u64>, ctx: &str) {
    let ok = |v: u64| may_raise_floor(&c.recovery, uefi, c.min, v);
    let tpm_floor = c.store.floor_value();
    let committed = c.store.uefi.max(tpm_floor);
    // New floors only; the heal of a committed FLOOR is never held.
    let raises = |p: &Plan| -> Vec<u64> {
        p.writes
            .iter()
            .filter_map(|w| match *w {
                Write::UefiFloor(v) if v > committed => Some(v),
                _ => None,
            })
            .collect()
    };
    let trial = |p: &Plan| match p.outcome {
        Outcome::Handover(Handover {
            mode: Mode::Trial(b),
            ..
        }) => Some(b.version),
        _ => None,
    };
    // Every planned raise and trial has a recovery image at its version.
    for v in raises(plan).into_iter().chain(trial(plan)) {
        assert!(ok(v), "raise or trial to {v} without recovery: {ctx}");
    }
    if let Outcome::Handover(h) = plan.outcome {
        assert_eq!(h.class, None, "{ctx}");
    }
    let held: Vec<u64> = raises(rel)
        .into_iter()
        .chain(trial(rel))
        .filter(|&v| !ok(v))
        .collect();
    if held.is_empty() && rel.outcome == Outcome::Halt(Halt::NoValidSlot) {
        // No release may run: the recovery image at or above the committed floor,
        // else the same halt. The writes are those of REL-05, the heal of the
        // UEFI floor among them.
        assert_eq!(plan.writes, rel.writes, "{ctx}");
        assert!(rel.floor >= committed, "{ctx}");
        let mut markers: Vec<Marker> = rel.markers.iter().copied().collect();
        assert!(
            c.store.uefi >= committed
                || plan
                    .writes
                    .iter()
                    .any(|w| *w == Write::UefiFloor(committed)),
            "{ctx}"
        );
        let floor = Some(rel.floor);
        match (select_recovery(&c.recovery, floor, c.min), plan.outcome) {
            (Some((slot, view)), Outcome::Handover(h)) => {
                assert_eq!(
                    (h.slot, h.version, h.digest, h.mode, h.extend),
                    (
                        slot,
                        view.version,
                        view.digest,
                        Mode::Recovery,
                        Some(Phase::Recovery)
                    ),
                    "{ctx}"
                );
                markers.push(Marker::Recovery {
                    slot,
                    version: view.version,
                });
            }
            (None, Outcome::Halt(Halt::NoValidSlot)) => markers.push(Marker::RecoveryRequired),
            _ => panic!("no release and the wrong start: {ctx}"),
        }
        // What REL-05 reports goes with what it writes, then the recovery decision.
        assert_eq!(
            plan.markers.iter().copied().collect::<Vec<_>>(),
            markers,
            "{ctx}"
        );
        return;
    }
    if held.is_empty() {
        assert_eq!(*plan, *rel, "Verified differs from REL-05: {ctx}");
        return;
    }
    let marked = plan
        .markers
        .iter()
        .any(|m| matches!(m, Marker::RecoveryNotInstalled(v) if held.contains(v)));
    assert!(marked, "held without a marker: {ctx}");
    assert!(trial(plan).is_none(), "{ctx}");
    assert!(
        !plan
            .writes
            .iter()
            .any(|w| matches!(w, Write::IncrementGen { .. })),
        "{ctx}"
    );
    // A hold only drops steps: its writes are an ordered subsequence of
    // REL-05's, never a new or reordered write.
    let mut rest = rel.writes.iter();
    for w in plan.writes.iter() {
        assert!(rest.any(|r| r == w), "write not in REL-05 order: {ctx}");
    }
    if raises(rel).iter().any(|&v| !ok(v)) {
        // Only the heal of a committed FLOOR survives a held raise, and it
        // still runs.
        let heal: Vec<Write> = (tpm_floor > c.store.uefi)
            .then_some(Write::UefiFloor(tpm_floor))
            .into_iter()
            .collect();
        let writes: Vec<Write> = plan.writes.iter().copied().collect();
        assert_eq!(writes, heal, "held raise writes: {ctx}");
        // The held confirmation is kept for later, not reported as rejected.
        assert!(
            !plan
                .markers
                .iter()
                .any(|m| matches!(m, Marker::ConfirmRejected(_)))
                || rel
                    .markers
                    .iter()
                    .any(|m| matches!(m, Marker::ConfirmRejected(_))),
            "{ctx}"
        );
    }
    if matches!(plan.outcome, Outcome::Handover(_)) {
        assert!(plan.floor >= committed, "floor lowered: {ctx}");
    }
    match plan.outcome {
        Outcome::Handover(h) if h.mode == Mode::Recovery => {
            // No bootable slot after the hold: the recovery image; the only
            // write is the heal of a committed FLOOR.
            let writes: Vec<Write> = plan.writes.iter().copied().collect();
            let heal: Vec<Write> = (tpm_floor > c.store.uefi)
                .then_some(Write::UefiFloor(tpm_floor))
                .into_iter()
                .collect();
            assert_eq!(writes, heal, "recovery writes: {ctx}");
            let sel = select_recovery(&c.recovery, Some(committed), c.min);
            assert!(sel.is_some() && h.version >= committed, "{ctx}");
            assert!(has(plan, Marker::FailNoValidSlot), "{ctx}");
        }
        Outcome::Handover(h) => {
            assert_eq!((h.mode, h.version), (Mode::KnownGood, plan.floor), "{ctx}");
        }
        Outcome::Halt(Halt::NoValidSlot) => assert!(
            select_recovery(&c.recovery, Some(committed), c.min).is_none(),
            "halt with a recovery image: {ctx}"
        ),
        Outcome::Halt(_) => {}
    }
    if let Outcome::Handover(h) = plan.outcome {
        let phase = if h.mode == Mode::Recovery {
            Phase::Recovery
        } else {
            Phase::Closed
        };
        assert_eq!(h.extend, Some(phase), "{ctx}");
    }
}

/// A disk that did not confirm its write cache (issue #2270): no new floor and no
/// trial, and otherwise the same start. It never stops the computer while the release
/// at the committed floor or a qualifying recovery image is there.
fn check_unconfirmed(c: &Case, confirmed: &Plan, plan: &Plan) {
    let ctx = || {
        format!(
            "store={:?} disk={:?} dev={:?} rec={:?} min={} confirmed={confirmed:?} plan={plan:?}",
            c.store, c.disk, c.dev, c.recovery, c.min
        )
    };
    let committed = c.store.uefi.max(c.store.floor_value());
    let raises = |p: &Plan| {
        p.writes
            .iter()
            .any(|w| matches!(*w, Write::UefiFloor(v) if v > committed))
    };
    let trial =
        |p: &Plan| matches!(p.outcome, Outcome::Handover(h) if matches!(h.mode, Mode::Trial(_)));
    let waits = |p: &Plan| {
        p.markers.iter().any(|m| {
            matches!(
                m,
                Marker::RecoveryNotInstalled(_) | Marker::RecoveryUnconfirmed(_)
            )
        })
    };
    assert!(!raises(plan) && !trial(plan), "{}", ctx());
    // The repair of a committed floor never waits for the disk.
    let heals = |p: &Plan| {
        p.writes
            .iter()
            .any(|w| *w == Write::UefiFloor(committed) && c.store.uefi < committed)
    };
    assert!(!heals(confirmed) || heals(plan), "{}", ctx());
    if waits(plan) {
        assert_eq!(heals(plan), c.store.uefi < committed, "{}", ctx());
    }
    assert!(
        !plan
            .markers
            .iter()
            .any(|m| matches!(m, Marker::RecoveryNotInstalled(_))),
        "an install after a refusal: {}",
        ctx()
    );
    if !raises(confirmed) && !trial(confirmed) && !waits(confirmed) {
        assert_eq!(plan, confirmed, "{}", ctx());
        return;
    }
    assert!(waits(plan), "{}", ctx());
    match plan.outcome {
        Outcome::Handover(h) => assert!(h.version >= committed, "{}", ctx()),
        Outcome::Halt(halt) => {
            assert_eq!(halt, Halt::NoValidSlot, "{}", ctx());
            let release = c.disk.iter().flatten().any(|s| s.0 == committed);
            let image = select_recovery(&c.recovery, Some(committed), c.min);
            assert!(!release && image.is_none(), "{}", ctx());
        }
    }
}

/// The second copy (issue #1845) takes only the slot that is not started, only
/// from a proven machine, and afterwards the same release starts from both slots
/// together and from each one alone, whatever the header says. Returns whether a
/// copy is made.
fn check_copy(c: &Case, plan: &Plan) -> bool {
    let obs = observe(c.store, &c.disk, c.hint, c.dev);
    let slots = views(&c.disk).map(|v| v.ok_or(Reject::Digest));
    let Some(target) = copy_target(&obs, plan, &slots) else {
        return false;
    };
    let Outcome::Handover(start) = plan.outcome else {
        panic!("a copy without a start: {plan:?}");
    };
    assert_eq!(start.mode, Mode::KnownGood);
    assert_eq!((c.dev, target), (Dev::Verified, start.slot ^ 1));
    assert_eq!(
        (start.version, plan.writes.len()),
        (c.store.floor_value(), 0)
    );
    assert_eq!(c.store.uefi, start.version);
    let replaced = c.disk[usize::from(target)];
    assert!(replaced.is_none_or(|(version, _)| version < start.version));
    let good = c.disk[usize::from(start.slot)];
    for disk in [[good, good], [good, None], [None, good]] {
        for hint in 0..2 {
            let obs = observe(c.store, &disk, hint, c.dev);
            let next = product_step(&obs, HEALTH_LIST_1, c.enrolled, &c.recovery, c.min, true);
            let Outcome::Handover(again) = next.outcome else {
                panic!("no start after the copy: {next:?}");
            };
            assert_eq!(
                (again.version, again.digest, again.mode, again.extend),
                (start.version, start.digest, start.mode, start.extend)
            );
            assert!(next.writes.is_empty());
            let slots = views(&disk).map(|v| v.ok_or(Reject::Digest));
            assert_eq!(
                copy_target(&obs, &next, &slots).is_none(),
                disk[0] == disk[1]
            );
        }
    }
    let mut unread = slots;
    unread[usize::from(target)] = Err(Reject::Read);
    assert_eq!(copy_target(&obs, plan, &unread), None);
    true
}

/// An update in progress keeps the other slot: a trial, also when its slot does
/// not verify at one start, its fallback, an abandoned release that verifies, and
/// a release that waits for its trial.
#[test]
fn an_open_update_gets_no_second_copy() {
    let mut rejected = Store::provisioned(1, 1);
    rejected.trial = Some(
        TrialRecord {
            state: TrialState::Rejected,
            slot: 1,
            attempts: 1,
            reason: TrialReason::Exhausted,
            health_list: HEALTH_LIST_1,
            generation: 2,
            version: 2,
            max_rejected: 2,
            digest: digest(2, 0)[..TRIAL_DIGEST_LEN].try_into().unwrap(),
        }
        .encode(),
    );
    rejected.generation = Some(2);
    for store in [
        Store::provisioned(1, 1),
        Store::pending(1, 2, false),
        Store::pending(1, 2, true),
        rejected,
    ] {
        for confirmed in [false, true] {
            let disk = [Some((1, 0)), Some((2, 0))];
            let obs = observe(&store, &disk, 0, Dev::Verified);
            let plan = product_step(&obs, HEALTH_LIST_1, true, &[None; 2], 0, confirmed);
            assert_eq!(
                copy_target(&obs, &plan, &obs.slots.map(|v| v.ok_or(Reject::Digest))),
                None
            );
        }
    }
    for passed in [false, true] {
        let store = Store::pending(1, 2, passed);
        let obs = observe(&store, &[Some((1, 0)), None], 0, Dev::Verified);
        let plan = product_step(&obs, HEALTH_LIST_1, true, &[None; 2], 0, true);
        assert!(matches!(plan.outcome, Outcome::Handover(h) if h.version == 1));
        let slots = [obs.slots[0].ok_or(Reject::Digest), Err(Reject::Digest)];
        assert_eq!(copy_target(&obs, &plan, &slots), None);
    }
}

/// Class × floor state × slot validity × recovery availability, both hints,
/// enrolled or not, two compiled-in minimums, and an extend failure.
#[test]
fn exhaustive_product_classes() {
    let stores = stores();
    let disks = disk_options();
    let recs = recovery_options();
    let mut n = 0usize;
    let mut copies = 0usize;
    for store in &stores {
        for &a in &disks {
            for &b in &disks {
                for hint in 0..2 {
                    for dev in DEVS {
                        for enrolled in [false, true] {
                            for &ra in &recs {
                                for &rb in &recs {
                                    for min in [0, 2] {
                                        let c = Case {
                                            store,
                                            disk: [a, b],
                                            hint,
                                            dev,
                                            enrolled,
                                            recovery: [view(ra), view(rb)],
                                            min,
                                        };
                                        let obs = observe(store, &c.disk, hint, dev);
                                        let plan = product_step(
                                            &obs,
                                            HEALTH_LIST_1,
                                            enrolled,
                                            &c.recovery,
                                            min,
                                            true,
                                        );
                                        check(&c, &plan);
                                        copies += usize::from(check_copy(&c, &plan));
                                        let unconfirmed = product_step(
                                            &obs,
                                            HEALTH_LIST_1,
                                            enrolled,
                                            &c.recovery,
                                            min,
                                            false,
                                        );
                                        check_unconfirmed(&c, &plan, &unconfirmed);
                                        n += 1;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(n > 1_000_000, "{n}");
    assert!(copies > 0);
}

/// 25 November 2026 finding: no TPM, a rejected v2 above the floor and the
/// header hint on B. The floor slot boots; v2 is held.
#[test]
fn rejected_trial_above_the_floor_never_boots_without_a_verified_tpm() {
    let store = Store::provisioned(1, 1);
    let disk: Disk = [Some((1, 0)), Some((2, 0))];
    for dev in [Dev::Absent, Dev::Fault, Dev::PcrDirty] {
        let obs = observe(&store, &disk, 1, dev);
        let plan = product_step(&obs, HEALTH_LIST_1, false, &[None, None], 1, true);
        let Outcome::Handover(h) = plan.outcome else {
            panic!("{plan:?}")
        };
        assert_eq!((h.slot, h.version, h.mode), (0, 1, Mode::KnownGood));
        assert!(has(&plan, Marker::TrialRefused(2)));
        assert!(plan.writes.is_empty());
    }
}

/// Fault-class re-step: after every write prefix of a Verified plan (trial
/// start, finalization, heal), the TPM fails. The product boots the slot at
/// the then-current UEFI floor. Only starts with UEFI at or above `FLOOR`
/// check `FLOOR`: a UEFI copy behind `FLOOR` before the heal boots the slot
/// at the lower UEFI value when the TPM is lost (the floor-slot definition).
#[test]
fn tpm_fault_after_every_write_prefix_boots_at_or_above_floor() {
    let disks = disk_options();
    let mut checked = 0;
    for start in stores() {
        for &a in &disks {
            for &b in &disks {
                let disk: Disk = [a, b];
                let plan = step(&observe(&start, &disk, 0, Dev::Verified), HEALTH_LIST_1);
                let mut s = start.clone();
                let ws: Vec<Write> = plan.writes.iter().copied().collect();
                for k in 0..=ws.len() {
                    if k > 0 {
                        s.apply(&ws[k - 1]);
                    }
                    for dev in [Dev::Fault, Dev::Absent, Dev::PcrDirty] {
                        let p = product_step(
                            &observe(&s, &disk, 0, dev),
                            HEALTH_LIST_1,
                            true,
                            &[None, None],
                            0,
                            true,
                        );
                        assert!(p.writes.is_empty());
                        if let Outcome::Handover(h) = p.outcome {
                            assert_eq!(h.version, s.uefi, "{s:?} {disk:?} {p:?}");
                            // Heal and F1 write UEFI before FLOOR (REL-05 7.3).
                            if start.uefi >= start.floor_value() {
                                assert!(h.version >= s.floor_value(), "{s:?} {disk:?}");
                            }
                        }
                        checked += 1;
                    }
                }
            }
        }
    }
    assert!(checked > 1000);
}

#[test]
fn product_marker_strings() {
    let cases = [
        (
            Marker::Tpm(TpmClass::AbsentEnrolled),
            "BOOT:TPM:ABSENT:ENROLLED",
        ),
        (
            Marker::Recovery {
                slot: 1,
                version: 3,
            },
            "BOOT:MODE:RECOVERY:SLOT:1:VERSION:3",
        ),
        (
            Marker::RecoveryNotInstalled(2),
            "BOOT:RECOVERY:NOT_INSTALLED:2",
        ),
        (
            Marker::RecoveryUnconfirmed(2),
            "BOOT:RECOVERY:UNCONFIRMED:2",
        ),
    ];
    for (m, s) in cases {
        assert_eq!(m.to_string(), s);
    }
    for (halt, marker) in [
        (Halt::NoValidSlot, Marker::FailNoValidSlot),
        (Halt::TpmExtend, Marker::FailTpmExtend),
        (Halt::TpmIdentity, Marker::FailTpmIdentity),
        (Halt::TpmUnenrolled, Marker::FailTpmUnenrolled),
        (Halt::UefiFloorMissing, Marker::FailUefiFloorMissing),
        (Halt::UefiFloorWrite, Marker::FailUefiFloorWrite),
        (Halt::TpmAnchor, Marker::FailTpmAnchor),
    ] {
        assert_eq!(marker.to_string(), format!("BOOT:FAIL:{}", halt.reason()));
    }
}

// ---------------------------------------------------------------------------
// Two recovery slots (ADR item 2: Qualifying, Selection, Install, Verify,
// Activate, Retire, Power loss, Interrupted install).

fn rec_options() -> Vec<Option<SlotView>> {
    let mut v = vec![None];
    for x in 0..=MAX_VERSION {
        v.push(view(Some((x, 0))));
        v.push(view(Some((x, 1))));
    }
    v
}

#[test]
fn recovery_selection_install_and_retire_rules() {
    let opts = rec_options();
    for &a in &opts {
        for &b in &opts {
            let slots = [a, b];
            for uefi in [None, Some(1), Some(2), Some(3), Some(4)] {
                for min in 0..=3 {
                    let floor = uefi.unwrap_or(0).max(min).max(1);
                    let q: Vec<(u64, u8)> = slots
                        .iter()
                        .enumerate()
                        .filter_map(|(i, s)| {
                            s.filter(|s| s.version >= floor)
                                .map(|s| (s.version, i as u8))
                        })
                        .collect();
                    let sel = select_recovery(&slots, uefi, min);
                    // Lowest qualifying version, ties to the lower index.
                    assert_eq!(sel.map(|(i, s)| (s.version, i)), q.iter().copied().min());
                    for v in 0..=MAX_VERSION + 1 {
                        let t = install_target(&slots, uefi, min, v);
                        match sel {
                            // Strictly newer only, and never the selected slot.
                            Some((i, s)) => {
                                assert_eq!(slots[usize::from(i)], Some(s));
                                assert_eq!(t, (v > s.version).then_some(i ^ 1));
                            }
                            // No qualifying slot: the lower index.
                            None => assert_eq!(t, Some(0)),
                        }
                        // `None`: a qualifying slot already has a version >= v.
                        if t.is_none() {
                            assert!(sel.is_some_and(|(_, s)| s.version >= v));
                        }
                    }
                    for to in 0..=MAX_VERSION + 1 {
                        let lowered = uefi.is_some_and(|u| to < u);
                        let qualifies = slots
                            .iter()
                            .flatten()
                            .any(|s| s.version >= to.max(min).max(1));
                        assert_eq!(
                            may_raise_floor(&slots, uefi, min, to),
                            !lowered && qualifies
                        );
                    }
                    // Retire: a verifying slot below the UEFI floor, only while
                    // the other slot qualifies at that floor; never a qualifying
                    // slot, never anything without a UEFI floor.
                    let r = retire_target(&slots, uefi);
                    let at = |i: usize, below: bool| {
                        slots[i].is_some_and(|s| uefi.is_some_and(|u| (s.version < u) == below))
                    };
                    assert_eq!(
                        r,
                        (0..2u8)
                            .find(|&i| at(usize::from(i), true) && at(usize::from(i ^ 1), false))
                    );
                    if let Some(i) = r {
                        assert!(q.iter().all(|&(_, j)| j != i), "retired a qualifying slot");
                        assert!(at(usize::from(i ^ 1), false), "no qualifying image left");
                    }
                    if uefi.is_some() && !at(0, false) && !at(1, false) {
                        assert_eq!(r, None, "retire without a qualifying slot");
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rec {
    slots: [Option<SlotView>; 2],
    uefi: Option<u64>,
    /// TPM `FLOOR`, written at F2 where a Verified TPM exists.
    tpm: u64,
}

const MIN: u64 = 1;

/// Stages of one floor raise to `to`: 0 the write starts (a cut leaves an
/// image that fails verification), 1 written and read back, 2 F1 (commit),
/// 3 Retire, 4 F2. `cut`: power is lost after that stage. `bad`: the written
/// image fails a qualifying check. A re-run after F1 completes Retire, then F2.
fn raise(mut r: Rec, to: u64, cut: Option<usize>, bad: bool) -> Rec {
    let stop = |k: usize| cut == Some(k);
    if r.uefi != Some(to) {
        let Some(target) = install_target(&r.slots, r.uefi, MIN, to) else {
            return r; // refused: not newer than the selected image
        };
        let selected = select_recovery(&r.slots, r.uefi, MIN).map(|s| s.0);
        assert_ne!(Some(target), selected, "selected written: {r:?}");
        let target = usize::from(target);
        r.slots[target] = None;
        if stop(0) {
            return r;
        }
        r.slots[target] = (!bad).then(|| view(Some((to, 0))).unwrap());
        if stop(1) || !may_raise_floor(&r.slots, r.uefi, MIN, to) {
            return r; // a failed verify stops the raise
        }
        r.uefi = Some(to);
        if stop(2) {
            return r;
        }
    }
    r = retire(r);
    if stop(3) {
        return r;
    }
    r.tpm = to;
    r
}

/// Retire right after F1, or its boot-time completion (P2).
fn retire(mut r: Rec) -> Rec {
    if let Some(i) = retire_target(&r.slots, r.uefi) {
        assert_ne!(
            select_recovery(&r.slots, r.uefi, MIN).map(|s| s.0),
            Some(i),
            "{r:?}"
        );
        r.slots[usize::from(i)] = None;
    }
    r
}

fn starts() -> Vec<Rec> {
    let v = |x| view(Some((x, 0)));
    let rec = |slots, f| Rec {
        slots,
        uefi: Some(f),
        tpm: f,
    };
    vec![
        rec([v(1), None], 1),
        rec([None, v(1)], 1),
        rec([v(2), v(1)], 2), // slot 1: an unfinished retire
        rec([v(1), v(2)], 2),
        rec([v(2), v(3)], 2), // a newer image written, not committed
    ]
}

/// The residual compound fault (a cut between F1 and Retire, then an NVRAM
/// reset), in every class: the older image is selectable at the compiled-in
/// minimum, and every boot reports `BOOT:FAIL:UEFI_FLOOR_MISSING`.
fn residual_is_reported(r: &Rec, to: u64) {
    let older = select_recovery(&r.slots, None, MIN).unwrap();
    assert!(older.1.version < to, "{r:?}");
    let disk: Disk = [Some((to, 0)), None];
    for dev in DEVS {
        let stores = match dev {
            Dev::Verified => vec![Store::provisioned(to, 0), Store::cleared(0)],
            _ => vec![Store::provisioned(to, 0)],
        };
        for store in stores {
            let obs = observe(&store, &disk, 0, dev);
            let plan = product_step(&obs, HEALTH_LIST_1, true, &r.slots, MIN, true);
            assert!(has(&plan, Marker::FailUefiFloorMissing), "{dev:?} {plan:?}");
            match plan.outcome {
                Outcome::Handover(h) => {
                    assert_eq!(
                        (h.mode, h.slot, h.version),
                        (Mode::Recovery, older.0, older.1.version)
                    )
                }
                // A Verified TPM with an intact FLOOR keeps the REL-05 halt.
                Outcome::Halt(h) => assert_eq!((dev, h), (Dev::Verified, Halt::UefiFloorMissing)),
            }
        }
    }
}

#[test]
fn recovery_install_survives_power_loss_at_every_stage() {
    for start in starts() {
        let old = select_recovery(&start.slots, start.uefi, MIN).unwrap();
        let to = start
            .slots
            .iter()
            .flatten()
            .map(|s| s.version)
            .max()
            .unwrap()
            + 1;
        let floor = start.uefi.unwrap();
        // Before the new image is installed the raise is refused.
        assert!(!may_raise_floor(&start.slots, start.uefi, MIN, to));
        // Equal or lower versions are refused and change nothing.
        for v in 0..=old.1.version {
            assert_eq!(install_target(&start.slots, start.uefi, MIN, v), None);
            // (`raise` to the current floor would model a resume after F1.)
            if Some(v) != start.uefi {
                assert_eq!(raise(start, v, None, false), start);
            }
        }
        for cut in 0..=4 {
            let r = raise(start, to, Some(cut), false);
            let sel = select_recovery(&r.slots, r.uefi, MIN)
                .unwrap_or_else(|| panic!("no recovery image: {r:?}"));
            assert!(r.uefi >= start.uefi && r.tpm >= start.tpm, "lowered: {r:?}");
            assert!(sel.1.version >= r.uefi.unwrap(), "below floor: {r:?}");
            if cut < 2 {
                // Before F1: the old image stays selected, even when written.
                assert_eq!((sel, r.uefi), (old, start.uefi), "{r:?}");
            } else {
                // After F1: the new image is the only qualifying slot.
                assert_eq!(sel.1.version, to, "{r:?}");
                let q = r.slots.iter().flatten().filter(|s| s.version >= to).count();
                assert_eq!(q, 1, "{r:?}");
            }
            if cut == 2 {
                // Between F1 and Retire: the older image survives below the
                // floor; the next boot retires it. An NVRAM reset first is
                // the residual, reported in every class.
                assert_eq!(r.slots[usize::from(old.0)], Some(old.1), "{r:?}");
                assert_eq!(retire_target(&r.slots, r.uefi), Some(old.0), "{r:?}");
                let mut reset = r;
                reset.uefi = None;
                assert_eq!(select_recovery(&reset.slots, None, MIN), Some(old));
                residual_is_reported(&reset, to);
                let next = retire(r);
                assert_eq!(next.slots[usize::from(old.0)], None, "{next:?}");
                assert_eq!(select_recovery(&next.slots, next.uefi, MIN), Some(sel));
            }
            if cut == 3 {
                // Between Retire and F2: retired, TPM FLOOR not yet raised;
                // the next boot resumes at F2.
                assert_eq!(r.slots[usize::from(old.0)], None, "{r:?}");
                assert_eq!((r.uefi, r.tpm), (Some(to), start.tpm), "{r:?}");
                assert_eq!(retire_target(&r.slots, r.uefi), None, "{r:?}");
            }
            // Re-run: restarts at Install, or resumes after F1, and completes.
            if cut >= 2 {
                assert_eq!(raise(r, to, None, false).slots, retire(r).slots);
            }
            let done = raise(r, to, None, false);
            let fin = select_recovery(&done.slots, done.uefi, MIN).unwrap();
            assert_eq!((done.uefi, done.tpm, fin.1.version), (Some(to), to, to));
            assert_eq!(fin.0, old.0 ^ 1, "the selected slot was rewritten");
            // After Retire: only the new image exists, so an NVRAM reset can
            // never select the older one.
            assert_eq!(retire_target(&done.slots, done.uefi), None, "{done:?}");
            assert_eq!(done.slots[usize::from(old.0)], None, "{done:?}");
            assert_eq!(select_recovery(&done.slots, None, MIN), Some(fin));
        }
        // A written image that fails verification stops the raise unchanged.
        let r = raise(start, to, None, true);
        assert_eq!((r.uefi, r.tpm), (start.uefi, start.tpm));
        assert_eq!(select_recovery(&r.slots, r.uefi, MIN), Some(old));
        // Two raises in a row keep a qualifying image at every floor.
        let twice = raise(raise(start, to, None, false), to + 1, None, false);
        let fin = select_recovery(&twice.slots, twice.uefi, MIN).unwrap();
        assert_eq!((twice.uefi, fin.1.version), (Some(to + 1), to + 1));
        assert!(floor < to);
    }
}

/// Review F1 (owner decision 4): a confirmed trial whose release has no
/// recovery image is not finalized; nothing is written and v1 boots. With
/// the recovery image installed, REL-05 finalization runs unchanged.
#[test]
fn finalization_waits_for_a_qualifying_recovery_image() {
    let store = Store::pending(1, 2, true);
    let disk: Disk = [Some((1, 0)), Some((2, 0))];
    let obs = observe(&store, &disk, 0, Dev::Verified);
    let rec_old = [view(Some((1, 0))), None];
    let plan = product_step(&obs, HEALTH_LIST_1, true, &rec_old, 1, true);
    assert!(plan.writes.is_empty(), "{plan:?}");
    assert!(has(&plan, Marker::RecoveryNotInstalled(2)), "{plan:?}");
    let Outcome::Handover(h) = plan.outcome else {
        panic!("{plan:?}")
    };
    assert_eq!(
        (h.slot, h.version, h.mode, h.class),
        (0, 1, Mode::KnownGood, None)
    );
    let rec_new = [view(Some((1, 0))), view(Some((2, 0)))];
    let plan = product_step(&obs, HEALTH_LIST_1, true, &rec_new, 1, true);
    assert_eq!(plan, step(&obs, HEALTH_LIST_1));
    assert!(plan.writes.iter().any(|w| *w == Write::UefiFloor(2)));
    // A trial start to v2 from IDLE waits the same way.
    let idle = Store::provisioned(1, 1);
    let obs = observe(&idle, &disk, 0, Dev::Verified);
    let plan = product_step(&obs, HEALTH_LIST_1, true, &rec_old, 1, true);
    assert!(plan.writes.is_empty() && has(&plan, Marker::RecoveryNotInstalled(2)));
    assert!(
        matches!(plan.outcome, Outcome::Handover(h) if h.mode == Mode::KnownGood && h.version == 1)
    );
}

/// Review N2: `Tpm::Fault` covers an ACPI `TPM2` table without TCG2, where
/// the executor cannot extend and reports the extend as failed. That ends
/// in `BOOT:FAIL:TPM_EXTEND`: no write, no handover.
#[test]
fn fault_with_a_failed_extend_halts_without_a_write() {
    let store = Store::provisioned(1, 1);
    let disk: Disk = [Some((1, 0)), None];
    let mut plan = product_step(
        &observe(&store, &disk, 0, Dev::Fault),
        HEALTH_LIST_1,
        false,
        &[view(Some((1, 0))), None],
        1,
        true,
    );
    assert!(matches!(plan.outcome, Outcome::Handover(h) if h.extend == Some(Phase::Closed)));
    plan.extend_failed();
    assert_eq!(plan.outcome, Outcome::Halt(Halt::TpmExtend));
    assert!(has(&plan, Marker::FailTpmExtend) && plan.writes.is_empty());
}

/// Review N3 and N6: a version-0 recovery image never qualifies, even with a
/// compiled-in minimum of 0; an already installed version is not rewritten.
#[test]
fn recovery_floor_is_at_least_one_and_installs_are_not_repeated() {
    let zero = [view(Some((0, 0))), None];
    assert_eq!(select_recovery(&zero, None, 0), None);
    assert!(!may_raise_floor(&zero, None, 0, 0));
    let installed = [None, view(Some((2, 0)))];
    assert_eq!(install_target(&installed, Some(2), 1, 2), None);
    assert!(may_raise_floor(&installed, Some(1), 1, 2));
}

/// Delta review D1 and D2: a held raise still heals a committed FLOOR, and a
/// held trial without a bootable slot runs the recovery image.
#[test]
fn held_boots_heal_the_floor_and_fall_back_to_recovery() {
    // FLOOR 3, UEFI 2: the heal is not a new floor and is never held.
    let store = Store::provisioned(3, 2);
    let disk: Disk = [Some((3, 0)), Some((2, 0))];
    let obs = observe(&store, &disk, 0, Dev::Verified);
    for rec in [[view(Some((2, 0))), None], [None, None]] {
        let plan = product_step(&obs, HEALTH_LIST_1, true, &rec, 1, true);
        assert_eq!(
            plan.writes.iter().copied().collect::<Vec<_>>(),
            [Write::UefiFloor(3)],
            "{plan:?}"
        );
        assert!(
            matches!(plan.outcome, Outcome::Handover(h) if h.version == 3 && h.mode == Mode::KnownGood)
        );
    }
    // A held raise (confirmed v4, no v4 recovery image) still heals FLOOR 3.
    let mut store = Store::pending(3, 4, true);
    store.uefi = 2;
    let disk: Disk = [Some((3, 0)), Some((4, 0))];
    let obs = observe(&store, &disk, 0, Dev::Verified);
    let rel = step(&obs, HEALTH_LIST_1);
    assert!(
        rel.writes.iter().any(|w| *w == Write::UefiFloor(4)),
        "{rel:?}"
    );
    let plan = product_step(
        &obs,
        HEALTH_LIST_1,
        true,
        &[view(Some((3, 0))), None],
        1,
        true,
    );
    let writes: Vec<Write> = plan.writes.iter().copied().collect();
    assert_eq!(writes, [Write::UefiFloor(3)], "{plan:?}");
    assert!(has(&plan, Marker::RecoveryNotInstalled(4)), "{plan:?}");
    assert!(
        matches!(plan.outcome, Outcome::Handover(h) if h.version == 3 && h.mode == Mode::KnownGood)
    );
    // Idle, FLOOR 1, UEFI 1, only v2 on disk, recovery v1: no trial, recovery.
    let store = Store::provisioned(1, 1);
    let disk: Disk = [None, Some((2, 0))];
    let obs = observe(&store, &disk, 0, Dev::Verified);
    let plan = product_step(
        &obs,
        HEALTH_LIST_1,
        true,
        &[view(Some((1, 0))), None],
        1,
        true,
    );
    assert!(plan.writes.is_empty(), "{plan:?}");
    assert!(has(&plan, Marker::RecoveryNotInstalled(2)), "{plan:?}");
    let Outcome::Handover(h) = plan.outcome else {
        panic!("{plan:?}")
    };
    assert_eq!(
        (h.slot, h.version, h.mode, h.class),
        (0, 1, Mode::Recovery, None)
    );
    // The same fallback still heals FLOOR 3 first, as REL-05 does.
    let store = Store::provisioned(3, 2);
    let disk: Disk = [None, Some((4, 0))];
    let obs = observe(&store, &disk, 0, Dev::Verified);
    assert_eq!(
        step(&obs, HEALTH_LIST_1).writes.iter().next(),
        Some(&Write::UefiFloor(3))
    );
    let plan = product_step(
        &obs,
        HEALTH_LIST_1,
        true,
        &[view(Some((3, 0))), None],
        1,
        true,
    );
    let writes: Vec<Write> = plan.writes.iter().copied().collect();
    assert_eq!(writes, [Write::UefiFloor(3)], "{plan:?}");
    assert!(has(&plan, Marker::RecoveryNotInstalled(4)), "{plan:?}");
    assert!(
        matches!(plan.outcome, Outcome::Handover(h) if h.mode == Mode::Recovery && h.version == 3 && h.class.is_none())
    );
}

#[test]
fn a_verified_machine_without_a_release_starts_recovery() {
    // Both releases lost, or hidden after too many failed starts. FLOOR 3, UEFI 3.
    let store = Store::provisioned(3, 3);
    let obs = observe(&store, &[None, None], 0, Dev::Verified);
    assert_eq!(
        step(&obs, HEALTH_LIST_1).outcome,
        Outcome::Halt(Halt::NoValidSlot)
    );
    let plan = product_step(
        &obs,
        HEALTH_LIST_1,
        true,
        &[view(Some((3, 0))), None],
        1,
        true,
    );
    assert!(plan.writes.is_empty(), "{plan:?}");
    let Outcome::Handover(h) = plan.outcome else {
        panic!("{plan:?}")
    };
    assert_eq!(
        (h.slot, h.version, h.mode, h.extend, h.class),
        (0, 3, Mode::Recovery, Some(Phase::Recovery), None)
    );
    // A recovery image below the floor does not qualify, and neither does none.
    for rec in [[view(Some((2, 0))), None], [None, None]] {
        let plan = product_step(&obs, HEALTH_LIST_1, true, &rec, 1, true);
        assert_eq!(plan.outcome, Outcome::Halt(Halt::NoValidSlot), "{plan:?}");
        assert!(has(&plan, Marker::RecoveryRequired), "{plan:?}");
        assert!(plan.writes.is_empty(), "{plan:?}");
    }
    // FLOOR 3, UEFI 2: the heal is kept, and the recovery image must meet FLOOR.
    let store = Store::provisioned(3, 2);
    let obs = observe(&store, &[None, None], 0, Dev::Verified);
    let plan = product_step(
        &obs,
        HEALTH_LIST_1,
        true,
        &[view(Some((3, 0))), None],
        1,
        true,
    );
    assert_eq!(
        plan.writes.iter().copied().collect::<Vec<_>>(),
        [Write::UefiFloor(3)],
        "{plan:?}"
    );
    assert!(matches!(plan.outcome, Outcome::Handover(h) if h.mode == Mode::Recovery));
    let plan = product_step(
        &obs,
        HEALTH_LIST_1,
        true,
        &[view(Some((2, 0))), None],
        1,
        true,
    );
    assert_eq!(plan.outcome, Outcome::Halt(Halt::NoValidSlot), "{plan:?}");
}

#[test]
fn an_abandoned_trial_stays_rejected_after_a_recovery_start() {
    // FLOOR 2, UEFI 2, trial v4 pending in slot 1, which now holds another image:
    // the trial is abandoned, that image may not run as one, and recovery starts.
    let rec = [view(Some((4, 0))), None];
    for confirmed in [false, true] {
        for other in [(3, 0), (4, 1)] {
            let mut store = Store::pending(2, 4, confirmed);
            let obs = observe(&store, &[None, Some(other)], 0, Dev::Verified);
            let plan = product_step(&obs, HEALTH_LIST_1, true, &rec, 1, true);
            assert!(
                matches!(plan.outcome, Outcome::Handover(h) if h.mode == Mode::Recovery),
                "{plan:?}"
            );
            assert!(
                plan.writes
                    .iter()
                    .any(|w| matches!(w, Write::Trial(r) if r.state == TrialState::Rejected)),
                "{plan:?}"
            );
            assert!(has(&plan, Marker::TrialAbandoned(4)), "{plan:?}");
            for write in plan.writes.iter() {
                store.apply(write);
            }
            // The trial image returns to its slot: it stays rejected (I4), with
            // or without a confirmation, and nothing is raised.
            let obs = observe(&store, &[None, Some((4, 0))], 0, Dev::Verified);
            let plan = product_step(&obs, HEALTH_LIST_1, true, &rec, 1, true);
            assert!(
                matches!(plan.outcome, Outcome::Handover(h) if h.mode == Mode::Recovery),
                "{plan:?}"
            );
            assert!(plan.writes.is_empty(), "{plan:?}");
            assert_eq!((store.uefi, store.floor_value()), (2, 2));
        }
    }
}

/// Issue #1617: a held trial start abandons nothing. FLOOR 2, UEFI 2, trial v4
/// pending in slot 1, recovery v4. Start 1 finds v5 in that slot, start 2 finds
/// what came back.
#[test]
fn a_held_trial_start_abandons_nothing() {
    let rec = [view(Some((4, 0))), None];
    for release in [None, Some((2, 0))] {
        for confirmed in [false, true] {
            let held = Store::pending(2, 4, confirmed);
            let obs = observe(&held, &[release, Some((5, 0))], 0, Dev::Verified);
            // On its own REL-05 would record the abandonment and start v5.
            assert!(has(&step(&obs, HEALTH_LIST_1), Marker::TrialAbandoned(4)));
            let plan = product_step(&obs, HEALTH_LIST_1, true, &rec, 1, true);
            assert!(plan.writes.is_empty(), "{plan:?}");
            assert!(has(&plan, Marker::RecoveryNotInstalled(5)), "{plan:?}");
            assert!(!has(&plan, Marker::TrialAbandoned(4)), "{plan:?}");
            let Outcome::Handover(h) = plan.outcome else {
                panic!("{plan:?}")
            };
            let expect = match release {
                None => (Mode::Recovery, 4),
                Some(_) => (Mode::KnownGood, 2),
            };
            assert_eq!((h.mode, h.version), expect, "{plan:?}");

            // The trial image returns: its own trial goes on, and the attempt
            // already made counts.
            let mut store = held.clone();
            let obs = observe(&store, &[release, Some((4, 0))], 0, Dev::Verified);
            let plan = product_step(&obs, HEALTH_LIST_1, true, &rec, 1, true);
            for write in plan.writes.iter() {
                store.apply(write);
            }
            let Outcome::Handover(h) = plan.outcome else {
                panic!("{plan:?}")
            };
            assert_eq!((h.version, h.digest), (4, digest(4, 0)), "{plan:?}");
            if confirmed {
                assert_eq!(h.mode, Mode::KnownGood, "{plan:?}");
                assert_eq!((store.uefi, store.floor_value()), (4, 4));
            } else {
                assert!(
                    matches!(h.mode, Mode::Trial(b) if b.attempt == 2),
                    "{plan:?}"
                );
                assert_eq!((store.uefi, store.floor_value()), (2, 2));
            }

            // Another image of the same version is no part of that trial: it does
            // not run, no confirmation counts for it, and the trial ends.
            let mut store = held.clone();
            let obs = observe(&store, &[release, Some((4, 1))], 0, Dev::Verified);
            let plan = product_step(&obs, HEALTH_LIST_1, true, &rec, 1, true);
            for write in plan.writes.iter() {
                store.apply(write);
            }
            assert!(has(&plan, Marker::TrialAbandoned(4)), "{plan:?}");
            let Outcome::Handover(h) = plan.outcome else {
                panic!("{plan:?}")
            };
            assert_eq!((h.mode, h.version), expect, "{plan:?}");
            assert_ne!(h.digest, digest(4, 1), "{plan:?}");
            assert_eq!((store.uefi, store.floor_value()), (2, 2));
        }
    }
}

/// Item 10 of ADR-B03-RECOVERY-SLOTS-20261222 over every store, release slot, TPM and state of
/// both recovery slots: only a settled start without a usable image restores, never into a slot
/// that cannot be read, and the plan made again after it writes nothing.
#[test]
fn a_missing_recovery_image_comes_back_only_in_a_settled_start() {
    let mut found: Vec<Result<SlotView, Reject>> = vec![Err(Reject::Read), Err(Reject::Digest)];
    found.extend((0..=MAX_VERSION).map(|v| Ok(view(Some((v, 0))).unwrap())));
    let (mut restored, mut unreadable) = (0, 0);
    for store in &stores() {
        for a in disk_options() {
            for b in disk_options() {
                for dev in DEVS {
                    let obs = observe(store, &[a, b], 0, dev);
                    for &x in &found {
                        for &y in &found {
                            for confirmed in [false, true] {
                                let mut slots = [x.ok(), y.ok()];
                                let make = |slots: &_| {
                                    product_step(&obs, HEALTH_LIST_1, true, slots, MIN, confirmed)
                                };
                                let plan = make(&slots);
                                let target = restore_target(&obs, &plan, &[x, y], MIN);
                                let settled = dev == Dev::Verified
                                    && store.uefi != 0
                                    && store.uefi == store.floor_value()
                                    && plan.writes.is_empty()
                                    && !matches!(plan.outcome, Outcome::Handover(h) if matches!(h.mode, Mode::Trial(_)))
                                    && !has_held(&plan);
                                let lost = select_recovery(&slots, Some(store.uefi), MIN).is_none();
                                assert_eq!(target.is_some(), settled && lost, "{obs:?} {plan:?}");
                                let Some(target) = target else { continue };
                                let Ok(slot) = target else {
                                    assert_eq!([x, y], [Err(Reject::Read); 2]);
                                    unreadable += 1;
                                    continue;
                                };
                                assert_ne!([x, y][usize::from(slot)], Err(Reject::Read));
                                // The inbox may also be newer than the floor.
                                for version in store.uefi.max(MIN)..=MAX_VERSION + 1 {
                                    slots[usize::from(slot)] = view(Some((version, 0)));
                                    let again = make(&slots);
                                    assert!(again.writes.is_empty(), "{again:?}");
                                    match (plan.outcome, again.outcome) {
                                        (Outcome::Handover(old), Outcome::Handover(new)) => {
                                            assert_eq!(old, new)
                                        }
                                        (_, Outcome::Handover(new)) => assert_eq!(
                                            (new.mode, new.slot, new.version),
                                            (Mode::Recovery, slot, version)
                                        ),
                                        (_, halt) => panic!("{halt:?}"),
                                    }
                                    restored += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(
        restored > 1000 && unreadable > 100,
        "{restored} {unreadable}"
    );
}

fn has_held(plan: &Plan) -> bool {
    plan.markers.iter().any(|m| {
        matches!(
            m,
            Marker::RecoveryNotInstalled(_) | Marker::RecoveryUnconfirmed(_)
        )
    })
}
