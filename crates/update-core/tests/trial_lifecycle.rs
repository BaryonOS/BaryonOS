//! Updates followed from start to start through the stored records: what one
//! start writes is what the next one reads. The other suites check single
//! decisions; the cases here are the ones in which a record that is written
//! but not read back correctly went unnoticed.
//!
//! Host evidence only. Every write succeeds and is applied by the product's own
//! `AnchorRead::apply`; `trial_state_machine.rs` has an independent one and cuts
//! between writes. In the cases without a confirmation the other slot always
//! holds the confirmed version 1, and a refused image is offered four times.
use update_core::trial::*;

fn image(version: u64) -> Option<SlotView> {
    let mut digest = [0x5a; 32];
    digest[0] = version as u8;
    Some(SlotView { version, digest })
}

#[derive(Clone)]
struct Machine {
    uefi: u64,
    anchor: AnchorRead,
    slots: [Option<SlotView>; 2],
    hint: u8,
}
impl Machine {
    /// Version 1 is confirmed; `update` waits in `slot`.
    fn new(slot: usize, update: u64, hint: u8) -> Self {
        let floor = FloorRecord {
            revision: 1,
            floor: 1,
            last_generation: 0,
            last_digest: [0; 32],
        };
        let mut slots = [image(1); 2];
        slots[slot] = image(update);
        Self {
            uefi: 1,
            anchor: AnchorRead {
                public_ok: true,
                trial: Some(TrialRecord::provisioned().encode()),
                confirm: None,
                floor: Some(floor.encode()),
                generation: Some(1),
                identity: Identity::Verified,
            },
            slots,
            hint,
        }
    }
    fn plan(&self, tpm: Tpm, health_list: u16) -> Plan {
        let obs = Observation {
            tpm,
            uefi_floor: self.uefi,
            slots: self.slots,
            hint: self.hint,
        };
        product_step(&obs, health_list, true, &[image(9), None], 1, true)
    }
    fn start(&mut self) -> Plan {
        let plan = self.plan(Tpm::Ready(self.anchor), HEALTH_LIST_1);
        for &write in plan.writes.iter() {
            if let Write::UefiFloor(version) = write {
                self.uefi = version;
            }
            self.anchor.apply(write);
        }
        plan
    }
    /// The trial kernel passed its checks and stored the confirmation.
    fn confirm(&mut self, plan: &Plan) {
        let Mode::Trial(binding) = booted(plan).mode else {
            panic!("no trial: {plan:?}");
        };
        self.anchor.confirm = Some(binding.confirmation().encode());
    }
    fn floors(&self) -> (u64, u64) {
        let floor = FloorRecord::decode(&self.anchor.floor.unwrap()).unwrap();
        (self.uefi, floor.floor)
    }
}

fn booted(plan: &Plan) -> Handover {
    match plan.outcome {
        Outcome::Handover(h) => h,
        Outcome::Halt(_) => panic!("no start: {plan:?}"),
    }
}
/// The confirmed version from this slot, without a complaint about an update.
fn assert_known_good(plan: &Plan, version: u64, slot: usize) {
    let h = booted(plan);
    assert_eq!(
        (h.mode, h.version, usize::from(h.slot)),
        (Mode::KnownGood, version, slot)
    );
    let refused = |m: &Marker| matches!(m, Marker::TrialRefused(_));
    assert!(!plan.markers.iter().any(refused), "{plan:?}");
}

#[test]
fn a_confirmed_update_is_kept_from_either_slot() {
    for (slot, hint) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
        let mut m = Machine::new(slot, 2, hint);
        let trial = m.start();
        assert_eq!(usize::from(booted(&trial).slot), slot);
        m.confirm(&trial);
        assert_known_good(&m.start(), 2, slot);
        assert_eq!(m.floors(), (2, 2));
        let settled = m.start();
        assert_known_good(&settled, 2, slot);
        assert!(settled.writes.is_empty());
        // The version before it is no fallback any more.
        m.slots[slot] = None;
        let old = |h: &Handover| h.version < 2;
        assert!(!matches!(m.start().outcome, Outcome::Handover(h) if old(&h)));
    }
}

#[test]
fn a_failed_or_replaced_update_never_comes_back() {
    for slot in [0, 1] {
        let mut failed = Machine::new(slot, 2, 0);
        for _ in 0..MAX_ATTEMPTS {
            assert!(matches!(booted(&failed.start()).mode, Mode::Trial(_)));
        }
        let mut replaced = Machine::new(slot, 3, 0);
        replaced.start();
        replaced.slots[slot] = image(2);
        for (mut m, ended) in [(failed, &[2][..]), (replaced, &[2, 3])] {
            for &version in ended.iter().cycle().take(4) {
                m.slots[slot] = image(version);
                let plan = m.start();
                let h = booted(&plan);
                assert_eq!((h.mode, h.version), (Mode::KnownGood, 1), "{plan:?}");
                assert_eq!(m.floors(), (1, 1));
                let refused = plan.markers.iter().filter_map(|k| match k {
                    Marker::TrialRefused(version) => Some(*version),
                    _ => None,
                });
                assert_eq!(refused.collect::<Vec<_>>(), [version]);
            }
            // A newer one is welcome.
            m.slots[slot] = image(4);
            assert_eq!(booted(&m.start()).version, 4);
        }
    }
}

#[test]
fn a_confirmation_counts_only_for_what_was_tried_and_required() {
    for slot in [0, 1] {
        let mut m = Machine::new(slot, 2, 0);
        let trial = m.start();
        m.confirm(&trial);
        let good = m.anchor.confirm.unwrap();
        // Each byte of the record matters.
        for byte in 0..RECORD_LEN {
            let mut other = m.clone();
            let mut record = good;
            record[byte] ^= 1;
            other.anchor.confirm = Some(record);
            other.start();
            assert_eq!(other.floors(), (1, 1), "byte {byte}");
        }
        // The same version with another content was not tried.
        let mut other = m.clone();
        other.slots[slot].as_mut().unwrap().digest[1] ^= 1;
        other.start();
        assert_eq!(other.floors(), (1, 1));
        // This loader requires other checks than the trial was tried with.
        let plan = m.plan(Tpm::Ready(m.anchor), HEALTH_LIST_1 + 1);
        let raises = |w: &Write| matches!(w, Write::UefiFloor(_) | Write::Floor(_));
        assert!(!plan.writes.iter().any(raises), "{plan:?}");
        // The unchanged record is accepted.
        m.start();
        assert_eq!(m.floors(), (2, 2));
    }
}

#[test]
fn the_hint_chooses_between_equal_copies_but_not_for_a_running_trial() {
    for hint in [0, 1] {
        let slot = usize::from(hint);
        let mut same = Machine::new(0, 1, hint);
        assert_known_good(&same.start(), 1, slot);
        assert_known_good(&same.plan(Tpm::Fault, HEALTH_LIST_1), 1, slot);

        let mut trial = Machine::new(0, 2, hint);
        trial.slots = [image(2); 2];
        assert_eq!(booted(&trial.start()).slot, hint);
        trial.hint = 1 - hint;
        assert_eq!(booted(&trial.start()).slot, hint);
    }
}

#[test]
fn recovery_names_the_real_cause() {
    let mut m = Machine::new(0, 1, 0);
    m.uefi = 2;
    let plan = m.start();
    assert_eq!(booted(&plan).class, Some(TpmClass::AnchorBehind));
    let m = Machine {
        slots: [None; 2],
        ..Machine::new(0, 1, 0)
    };
    let plan = m.plan(Tpm::Fault, HEALTH_LIST_1);
    assert_eq!(booted(&plan).mode, Mode::Recovery);
    let missing = |k: &Marker| *k == Marker::FailUefiFloorMissing;
    assert!(!plan.markers.iter().any(missing), "{plan:?}");
}
