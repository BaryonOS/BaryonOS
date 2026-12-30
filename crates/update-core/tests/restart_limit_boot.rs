//! The restart limit (`boot_protocol::session`) and the boot decision
//! (`update_core::trial::product_step`) in one bounded state space.
//!
//! Real code: `start`, `Record::exhausted`, `Previous::read` and `product_step`.
//! Model: [`load`] repeats the skip and restore steps of `product` in
//! `boot/loader/src/signed.rs`, which needs firmware and cannot run here. Not
//! covered: that loader code itself, the page in real memory, the watchdog, and
//! the installation and removal of recovery images. Host evidence only.
//!
//! Updates are installed as REL-05 section 7 requires: a newer image, in the
//! slot that does not run, and never while a trial is pending. The result
//! depends on that last rule, and on both releases being readable. Without them a
//! skip can write the rejection of a release whose version is already the floor,
//! which refuses nothing; a second run covers those two cases.
use boot_protocol::session::{
    beat, image_name, start, Code, Previous, Record, State as End, BEAT_OFFSET, MAX_RESTARTS,
    MAX_TOTAL, PAGE_USED, RECORD_SIZE, STABLE_SECONDS,
};
use std::collections::{HashSet, VecDeque};
use update_core::trial::*;

/// Version and variant of an image; recovery images have their own variant.
type Image = (u64, u8);
const RECOVERY: u8 = 9;
const GEN_CAP: u64 = 4;

fn digest(image: Image) -> [u8; 32] {
    let mut d = [0x5a; 32];
    (d[0], d[1]) = (image.0 as u8, image.1);
    d
}
/// The name of a release in the record; recovery passes its role itself.
fn id(image: Image) -> u64 {
    image_name(&digest(image), false)
}
fn view(image: Option<Image>) -> Option<SlotView> {
    image.map(|i| SlotView {
        version: i.0,
        digest: digest(i),
    })
}

/// What the next start reads after a session that ended like this.
fn page(record: Record, state: End, seconds: u32) -> Option<Previous> {
    let mut page = [0; PAGE_USED];
    page[..RECORD_SIZE].copy_from_slice(&Record { state, ..record }.encode());
    page[BEAT_OFFSET..].copy_from_slice(&beat(seconds));
    Previous::read(&page)
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct World {
    uefi: u64,
    anchor: [[u8; RECORD_LEN]; 3],
    generation: u64,
    disk: [Option<Image>; 2],
    recovery: Option<Image>,
    hint: u8,
    /// Image, both counts and whether the session was stable; `None` after a
    /// power cut or an orderly end, which `start` treats alike.
    last: Option<(u64, u8, u8, bool)>,
    /// Independent count: automatic restarts since a person, a stable session
    /// or an orderly end last broke the series.
    series: u8,
}
impl World {
    fn new(disk: [Option<Image>; 2], recovery: Option<Image>) -> Self {
        let floor = FloorRecord {
            revision: 1,
            floor: 1,
            last_generation: 0,
            last_digest: [0; 32],
        };
        Self {
            uefi: 1,
            anchor: [
                TrialRecord::provisioned().encode(),
                [0; RECORD_LEN],
                floor.encode(),
            ],
            generation: 1,
            disk,
            recovery,
            hint: 0,
            last: None,
            series: 0,
        }
    }
    fn previous(&self) -> Option<Previous> {
        let (image, restarts, total, stable) = self.last?;
        let record = Record {
            state: End::Failed,
            restarts,
            total,
            image,
            code: Code::NONE,
        };
        let seconds = if stable { STABLE_SECONDS } else { 5 };
        page(record, End::Failed, seconds)
    }
    fn floor(&self) -> u64 {
        let tpm = FloorRecord::decode(&self.anchor[2]).unwrap().floor;
        self.uefi.max(tpm)
    }
    fn apply(&mut self, writes: &[Write]) {
        for write in writes {
            match *write {
                Write::UefiFloor(v) => self.uefi = v,
                Write::Floor(r) => self.anchor[2] = r.encode(),
                Write::Trial(r) => self.anchor[0] = r.encode(),
                Write::IncrementGen { expect } => self.generation = expect,
            }
        }
    }
}

/// `product` in `boot/loader/src/signed.rs`; `limit` false: without skipping;
/// `unread`: a slot whose release fails its verification in this start.
/// Also returns the image that a slot lost to the restart limit.
fn load(w: &World, tpm: bool, limit: bool, unread: Option<usize>) -> (Plan, Option<Image>) {
    let previous = w.previous();
    let mut slots = w.disk;
    if let Some(slot) = unread {
        slots[slot] = None;
    }
    let mut skipped = [None; 2];
    for (slot, skipped) in slots.iter_mut().zip(&mut skipped) {
        if limit && slot.is_some_and(|i| start(previous.as_ref(), id(i)).restarts > MAX_RESTARTS) {
            *skipped = slot.take();
        }
    }
    let lost = skipped[0].or(skipped[1]);
    let mut recovery = None;
    loop {
        let observation = Observation {
            tpm: if tpm {
                Tpm::Ready(AnchorRead {
                    public_ok: true,
                    trial: Some(w.anchor[0]),
                    confirm: Some(w.anchor[1]),
                    floor: Some(w.anchor[2]),
                    generation: Some(w.generation),
                    identity: Identity::Verified,
                })
            } else {
                Tpm::Fault
            },
            uefi_floor: w.uefi,
            slots: slots.map(view),
            hint: w.hint,
        };
        let plan = product_step(
            &observation,
            HEALTH_LIST_1,
            true,
            &recovery.unwrap_or_default(),
            1,
            recovery.is_some(), // The loader asks the disk just before it reads the slots.
        );
        let halts = matches!(plan.outcome, Outcome::Halt(_));
        let held = |m: &Marker| matches!(m, Marker::RecoveryUnconfirmed(_));
        let raises = |w: &Write| matches!(w, Write::UefiFloor(_));
        if recovery.is_none()
            && (halts || plan.writes.iter().any(raises) || plan.markers.iter().any(held))
        {
            recovery = Some([view(w.recovery), None]);
        } else if halts && skipped != [None; 2] {
            for (slot, skipped) in slots.iter_mut().zip(&mut skipped) {
                *slot = slot.take().or(skipped.take());
            }
        } else {
            return (plan, lost);
        }
    }
}

fn writes(plan: &Plan) -> Vec<Write> {
    plan.writes.iter().copied().collect()
}

/// Every record that a page can hold, against the two rules on which the bound
/// rests. The image is free in each step, so the bound needs no assumption
/// about what the loader prefers.
#[test]
fn every_failure_moves_the_count_to_the_limit() {
    for (restarts, total) in (0..=u8::MAX).flat_map(|r| (0..=u8::MAX).map(move |t| (r, t))) {
        let record = Record {
            state: End::Running,
            restarts,
            total,
            image: 7,
            code: Code::NONE,
        };
        assert!(total < MAX_TOTAL || record.exhausted());
        for (state, image) in [(End::Running, 7), (End::Failed, 7), (End::Failed, 8)] {
            let short = start(page(record, state, STABLE_SECONDS - 1).as_ref(), image);
            assert_eq!(short.total, total.saturating_add(1));
            // A skipped image is free again as soon as another one has started.
            let same = if image == 7 {
                restarts.saturating_add(1)
            } else {
                0
            };
            assert_eq!(short.restarts, same);
            let long = start(page(record, state, STABLE_SECONDS).as_ref(), image);
            assert_eq!((long.restarts, long.total), (u8::from(image == 7), 1));
        }
        let ordered = start(page(record, End::Ordered, 5).as_ref(), 7);
        assert_eq!(ordered, start(None, 7));
    }
}

/// A release is confirmed at its second start and fails later. The TPM is then
/// away for two starts, and the recovery image, the same binary, fails as well.
/// The next start with the TPM must finalize the release, not refuse it.
#[test]
fn a_failing_recovery_image_loses_no_confirmed_release() {
    let mut w = World::new([Some((2, 0)), Some((3, 0))], Some((3, 0)));
    let mut modes = Vec::new();
    for (tpm, healthy) in [
        (true, false),
        (true, true),
        (false, false),
        (false, false),
        (true, false),
    ] {
        let (plan, _) = load(&w, tpm, true, None);
        w.apply(&writes(&plan));
        let Outcome::Handover(h) = plan.outcome else {
            panic!("no start: {w:?}");
        };
        if let (Mode::Trial(binding), true) = (h.mode, healthy) {
            w.anchor[1] = binding.confirmation().encode();
        }
        let image = image_name(&h.digest, h.mode == Mode::Recovery);
        let record = start(w.previous().as_ref(), image);
        w.last = Some((image, record.restarts, record.total, false));
        modes.push((h.version, h.mode == Mode::Recovery));
    }
    let recovery = [false, false, true, true, false];
    assert_eq!(modes, recovery.map(|r| (3, r)));
    assert_eq!(w.floor(), 3);
}

#[test]
fn a_skipped_release_changes_no_update_decision_for_good() {
    explore(false);
}

/// The same with a start in which one release cannot be read, and with an
/// installation by a session that cannot see the pending trial. A skip can then
/// add a write, but it refuses no release that could start without the limit.
#[test]
fn a_skip_refuses_no_release_after_a_fault() {
    explore(true);
}

fn explore(faults: bool) {
    let images = [None, Some((1, 0)), Some((2, 0)), Some((3, 0)), Some((3, 1))];
    let mut queue = VecDeque::new();
    for disk in images.iter().flat_map(|a| images.map(|b| [*a, b])) {
        // The last recovery image is the same binary as a release.
        for recovery in [None, Some((1, RECOVERY)), Some((3, RECOVERY)), Some((3, 0))] {
            queue.push_back(World::new(disk, recovery));
        }
    }
    let mut seen: HashSet<World> = queue.iter().cloned().collect();
    let mut additions = 0;
    let (mut skips, mut returns, mut postponed, mut finalized, mut stops) = (0, 0, 0, 0, 0);
    while let Some(w) = queue.pop_front() {
        let mut push = |w: World| {
            if w.generation <= GEN_CAP && seen.insert(w.clone()) {
                queue.push_back(w);
            }
        };
        for (tpm, unread) in [true, false]
            .into_iter()
            .flat_map(|t| [None, Some(0), Some(1)].map(|u| (t, u)))
            .filter(|(_, unread)| faults || unread.is_none())
        {
            let (plan, lost) = load(&w, tpm, true, unread);
            let (plain, _) = load(&w, tpm, false, unread);
            // A skip is a preference of one start. It must never add a write,
            // such as the rejection of the release that it skipped.
            let (planned, wanted) = (writes(&plan), writes(&plain));
            let added = planned.iter().any(|x| !wanted.contains(x));
            assert!(faults || !added, "write by a skip: {w:?}");
            additions += usize::from(added);
            let refused = |writes: &[Write]| {
                let mut w = w.clone();
                w.apply(writes);
                let trial = TrialRecord::decode(&w.anchor[0]).unwrap();
                (trial.max_rejected > w.floor()).then_some(trial.max_rejected)
            };
            assert!(
                refused(&planned) <= refused(&wanted),
                "refused by a skip: tpm {tpm} unread {unread:?} {w:?}"
            );
            // It can postpone one: power fails after F1, the TPM is away while
            // the confirmed release fails four times, and then it is back. The
            // recovery image runs once and the next start finalizes the update.
            // The same holds when the TPM is there and no other release may run.
            if !faults && planned != wanted {
                postponed += 1;
                let Outcome::Handover(h) = plan.outcome else {
                    panic!("postponed without a start: {w:?}");
                };
                assert_eq!(h.mode, Mode::Recovery);
                assert!(matches!(h.class, None | Some(TpmClass::AnchorBehind)));
                let next = World {
                    last: Some((image_name(&h.digest, true), 0, 5, false)),
                    ..w.clone()
                };
                assert_eq!(
                    writes(&load(&next, tpm, true, unread).0),
                    wanted,
                    "lost: {w:?}"
                );
            }
            let mut after = w.clone();
            // Power fails before a write: the page is gone as well.
            for write in writes(&plan) {
                push(World {
                    last: None,
                    series: 0,
                    ..after.clone()
                });
                after.apply(&[write]);
                // A reset in the loader keeps the page of the last session.
                push(after.clone());
            }
            assert!(after.floor() >= w.floor(), "floor went down: {w:?}");
            let Outcome::Handover(h) = plan.outcome else {
                assert!(
                    matches!(plain.outcome, Outcome::Halt(_)),
                    "the limit alone stops the machine: {w:?}"
                );
                continue;
            };
            assert!(h.version >= after.floor(), "below the floor: {w:?}");
            let image = image_name(&h.digest, h.mode == Mode::Recovery);
            if let Some(lost) = lost {
                skips += 1;
                if image == id(lost) {
                    returns += 1;
                    let qualifies = |r: Image| r.0 >= after.floor();
                    assert!(!w.recovery.is_some_and(qualifies), "no recovery: {w:?}");
                }
            }
            finalized += usize::from(after.floor() > w.floor());
            let record = start(w.previous().as_ref(), image);
            let mut ends = vec![after.clone()];
            if let Mode::Trial(binding) = h.mode {
                after.anchor[1] = binding.confirmation().encode();
                ends.push(after);
            }
            // The session installs an update in the slot that does not run.
            for base in ends.clone() {
                let trial = TrialRecord::decode(&base.anchor[0]).unwrap();
                // Without a TPM the session cannot see that a trial is pending.
                if h.mode == Mode::Recovery
                    || (tpm || !faults) && trial.state == TrialState::Pending
                {
                    continue;
                }
                let slot = 1 - h.slot;
                for new in images.into_iter().flatten().filter(|n| n.0 > h.version) {
                    let mut next = base.clone();
                    next.disk[usize::from(slot)] = Some(new);
                    next.hint = slot;
                    ends.push(next);
                }
            }
            for end in ends {
                push(World {
                    last: None,
                    series: 0,
                    ..end.clone()
                });
                if record.exhausted() {
                    // Stopped until a person comes, who may use the reset button.
                    stops += 1;
                }
                for stable in [false, true] {
                    let series = match (record.exhausted(), stable) {
                        (true, _) => 0,
                        (false, true) => 1,
                        (false, false) => w.series + 1,
                    };
                    assert!(series <= MAX_TOTAL, "restarts without a limit: {w:?}");
                    // Past its limit a higher count changes nothing: `start` only
                    // adds one, and both limits compare with "at least".
                    let restarts = record.restarts.min(MAX_RESTARTS + 1);
                    let total = record.total.min(MAX_TOTAL);
                    push(World {
                        last: Some((image, restarts, total, stable)),
                        series,
                        ..end.clone()
                    });
                }
            }
        }
    }
    println!(
        "faults {faults}: {} worlds, {additions} additions, {skips} skips, {returns} returns, {postponed} postponed, {finalized} finalized, {stops} stops",
        seen.len()
    );
    assert!(skips > 0 && returns > 0 && finalized > 0 && stops > 0);
    assert!(if faults { additions } else { postponed } > 0);
}
