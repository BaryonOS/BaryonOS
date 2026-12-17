//! Host model checks for the product mode of the REL-05 decision
//! (`update_core::trial::product_step`, ADR-B03-PRODUCT-TPM-20261217 item 2
//! and slice P1) and the two-slot recovery selection. Pure host evidence: no
//! loader, kernel, TPM, UEFI or QEMU.
use std::sync::OnceLock;

use update_core::trial::*;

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
    let rec_floor = uefi.unwrap_or(0).max(c.min);
    let selected = select_recovery(&c.recovery, uefi, c.min);
    let rel05 = (c.dev == Dev::Verified).then(|| step(&obs, HEALTH_LIST_1));
    // Verified identity with an intact anchor: REL-05 unchanged, bit for bit.
    if let Some(rel) = rel05 {
        if rel.outcome != Outcome::Halt(Halt::TpmAnchor) {
            assert_eq!(*plan, rel, "Verified differs from REL-05: {}", ctx());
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
        Dev::Unenrolled => Some(TpmClass::Unenrolled),
        Dev::Mismatch => Some(TpmClass::Mismatch),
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
        None => assert!(
            matches!(named, Some(TpmClass::AnchorLost | TpmClass::AnchorBehind)),
            "{}",
            ctx()
        ),
    }
    let identity_class = matches!(c.dev, Dev::Verified | Dev::Unenrolled | Dev::Mismatch);
    let floor_slot_class = !identity_class;
    match plan.outcome {
        Outcome::Handover(h) => {
            // PCR 13: CLOSED wherever TCG2 may be present; never OPEN.
            let extend = (c.dev != Dev::Absent).then_some(Phase::Closed);
            assert_eq!(h.extend, extend, "PCR 13 rule: {}", ctx());
            assert_eq!(h.mode, Mode::KnownGood, "{}", ctx());
            if h.recovery {
                // Lowest qualifying recovery slot, never below the recovery floor.
                let v = c.recovery[usize::from(h.slot)].unwrap_or_else(|| panic!("{}", ctx()));
                assert_eq!((v.version, v.digest), (h.version, h.digest), "{}", ctx());
                assert!(h.version >= rec_floor, "recovery below floor: {}", ctx());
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
            let (expect, fail) = match c.dev {
                Dev::Verified => (Halt::TpmAnchor, Marker::FailTpmAnchor),
                Dev::Unenrolled => (Halt::TpmUnenrolled, Marker::FailTpmUnenrolled),
                Dev::Mismatch => (Halt::TpmIdentity, Marker::FailTpmIdentity),
                _ if uefi.is_none() => (Halt::UefiFloorMissing, Marker::FailUefiFloorMissing),
                _ => (Halt::NoValidSlot, Marker::FailNoValidSlot),
            };
            assert_eq!(halt, expect, "{}", ctx());
            assert!(has(plan, fail), "{}", ctx());
            let mut failed = *plan;
            failed.extend_failed();
            assert_eq!(failed, *plan, "extend on a halt: {}", ctx());
        }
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
                                        );
                                        check(&c, &plan);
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
}

/// 25 November 2026 finding: no TPM, a rejected v2 above the floor and the
/// header hint on B. The floor slot boots; v2 is held.
#[test]
fn rejected_trial_above_the_floor_never_boots_without_a_verified_tpm() {
    let store = Store::provisioned(1, 1);
    let disk: Disk = [Some((1, 0)), Some((2, 0))];
    for dev in [Dev::Absent, Dev::Fault, Dev::PcrDirty] {
        let obs = observe(&store, &disk, 1, dev);
        let plan = product_step(&obs, HEALTH_LIST_1, false, &[None, None], 1);
        let Outcome::Handover(h) = plan.outcome else {
            panic!("{plan:?}")
        };
        assert_eq!((h.slot, h.version, h.recovery), (0, 1, false));
        assert!(has(&plan, Marker::TrialRefused(2)));
        assert!(plan.writes.is_empty());
    }
}

/// Fault-class re-step: after every write prefix of a Verified plan (trial
/// start, finalization, heal), the TPM fails. The product boots the slot at
/// the then-current UEFI floor, never below the last readable `FLOOR`.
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
        (Marker::Tpm(TpmClass::Unenrolled), "BOOT:TPM:UNENROLLED"),
        (Marker::Tpm(TpmClass::Mismatch), "BOOT:TPM:MISMATCH"),
        (
            Marker::Recovery {
                slot: 1,
                version: 3,
            },
            "BOOT:MODE:RECOVERY:B:VERSION:3",
        ),
    ];
    for (m, s) in cases {
        assert_eq!(m.to_string(), s);
    }
}

// ---------------------------------------------------------------------------
// Two recovery slots (ADR item 2: Qualifying, Selection, Install, Verify,
// Activate, Power loss, Interrupted install).

fn rec_options() -> Vec<Option<SlotView>> {
    let mut v = vec![None];
    for x in 0..=MAX_VERSION {
        v.push(view(Some((x, 0))));
        v.push(view(Some((x, 1))));
    }
    v
}

#[test]
fn recovery_selection_is_the_lowest_qualifying_slot() {
    let opts = rec_options();
    for &a in &opts {
        for &b in &opts {
            let slots = [a, b];
            for uefi in [None, Some(1), Some(2), Some(3), Some(4)] {
                for min in 0..=3 {
                    let floor = uefi.unwrap_or(0).max(min);
                    let q: Vec<(u64, u8)> = slots
                        .iter()
                        .enumerate()
                        .filter_map(|(i, s)| {
                            s.filter(|s| s.version >= floor)
                                .map(|s| (s.version, i as u8))
                        })
                        .collect();
                    let sel = select_recovery(&slots, uefi, min);
                    assert_eq!(sel.map(|(i, s)| (s.version, i)), q.iter().copied().min());
                    if let Some((i, s)) = sel {
                        assert_eq!(slots[usize::from(i)], Some(s));
                        assert_ne!(install_target(&slots, uefi, min), i, "selected written");
                    }
                    for to in 0..=MAX_VERSION + 1 {
                        let lowered = uefi.is_some_and(|u| to < u);
                        let qualifies = slots.iter().flatten().any(|s| s.version >= to.max(min));
                        assert_eq!(
                            may_raise_floor(&slots, uefi, min, to),
                            !lowered && qualifies
                        );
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

/// One floor raise to `to` with a new recovery image: Install (the write may
/// be cut, leaving an image that fails verification), Verify, F1, F2.
/// `cut`: number of completed stages before power loss (`None`: no cut).
/// `bad`: the written image fails a qualifying check (incompatible).
fn raise(mut r: Rec, to: u64, cut: Option<usize>, bad: bool) -> Rec {
    let selected = select_recovery(&r.slots, r.uefi, MIN);
    let target = usize::from(install_target(&r.slots, r.uefi, MIN));
    assert_ne!(
        Some(target as u8),
        selected.map(|s| s.0),
        "selected written"
    );
    let done = |k: usize| cut.is_some_and(|c| c <= k);
    if r.uefi == Some(to) {
        // Interrupted between F1 and F2: resume at F2 (REL-05 7.3).
        r.tpm = to;
        return r;
    }
    r.slots[target] = None; // write started
    if done(0) {
        return r;
    }
    r.slots[target] = (!bad).then(|| view(Some((to, 0))).unwrap()); // written, read back
    if done(1) || !may_raise_floor(&r.slots, r.uefi, MIN, to) {
        return r; // verify failure stops the raise
    }
    r.uefi = Some(to); // F1, commit point
    if done(2) {
        return r;
    }
    r.tpm = to; // F2
    r
}

fn starts() -> Vec<Rec> {
    let v = |x| view(Some((x, 0)));
    vec![
        Rec {
            slots: [v(1), None],
            uefi: Some(1),
            tpm: 1,
        },
        Rec {
            slots: [None, v(1)],
            uefi: Some(1),
            tpm: 1,
        },
        Rec {
            slots: [v(2), v(1)],
            uefi: Some(2),
            tpm: 2,
        },
        Rec {
            slots: [v(1), v(2)],
            uefi: Some(2),
            tpm: 2,
        },
    ]
}

#[test]
fn recovery_install_survives_power_loss_at_every_stage() {
    for start in starts() {
        let old = select_recovery(&start.slots, start.uefi, MIN).unwrap();
        let to = start.uefi.unwrap() + 1;
        // Without an installed image the raise is refused.
        assert!(!may_raise_floor(&start.slots, start.uefi, MIN, to));
        for cut in 0..=3 {
            let r = raise(start, to, Some(cut), false);
            let sel = select_recovery(&r.slots, r.uefi, MIN)
                .unwrap_or_else(|| panic!("no recovery image: {r:?}"));
            assert!(r.uefi >= start.uefi && r.tpm >= start.tpm, "lowered: {r:?}");
            assert!(sel.1.version >= r.uefi.unwrap(), "below floor: {r:?}");
            if r.uefi == start.uefi {
                // Before F1: the old image stays selected, even when written.
                assert_eq!(sel, old, "{r:?}");
                assert_eq!(install_target(&r.slots, r.uefi, MIN), old.0 ^ 1);
            } else {
                // After F1: the new image is the only qualifying slot.
                assert_eq!(sel.1.version, to, "{r:?}");
                let q = r.slots.iter().flatten().filter(|s| s.version >= to).count();
                assert_eq!(q, 1, "{r:?}");
            }
            // Re-run: restarts at Install (or resumes at F2) and completes.
            let done = raise(r, to, None, false);
            let fin = select_recovery(&done.slots, done.uefi, MIN).unwrap();
            assert_eq!((done.uefi, done.tpm, fin.1.version), (Some(to), to, to));
            assert_eq!(fin.0, old.0 ^ 1, "the selected slot was rewritten");
        }
        // A written image that fails verification stops the raise unchanged.
        let r = raise(start, to, None, true);
        assert_eq!((r.uefi, r.tpm), (start.uefi, start.tpm));
        assert_eq!(select_recovery(&r.slots, r.uefi, MIN), Some(old));
        // Two raises in a row keep a qualifying image at every floor.
        let twice = raise(raise(start, to, None, false), to + 1, None, false);
        let fin = select_recovery(&twice.slots, twice.uefi, MIN).unwrap();
        assert_eq!((twice.uefi, fin.1.version), (Some(to + 1), to + 1));
    }
}
