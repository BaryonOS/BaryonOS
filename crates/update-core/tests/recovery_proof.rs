//! Every state that a TPM and the firmware can be in when a person recovers with the recovery
//! key, with a cut after every write (ADR-TPM-RECOVERY-PROOF-20270101, "Required tests").
use sha2::{Digest, Sha256};
use update_core::product_policy::{Rank, Record};
use update_core::recovery_proof::{
    index, name, next, policy, Found, Name, Next, Place, Proof, Reason, Seen, Step, EPOCHS, LEN,
    STEPS,
};
use update_core::registration::{Index, Indices, Pending, Registered, Variable};
use update_core::trial::{
    product_step, AnchorRead, ConfirmRecord, FloorRecord, Identity, Mode, Observation, Outcome,
    SlotView, Tpm, TrialRecord, TrialState, HEALTH_LIST_1, MAX_ATTEMPTS, RECORD_LEN, VERDICT_PASS,
};
use update_core::trial_tpm::P_RECOVERY;

const EK: [u8; 50] = key(1);
const fn key(byte: u8) -> [u8; 50] {
    let mut name = [byte; 50];
    name[0] = 0;
    name[1] = 0x0c;
    name
}
const OWNER: Name = [0xaa; 34];
const MINE: Name = [0xbb; 34];
const fn rule(version: u64) -> Record {
    Record {
        rank: Rank {
            root_number: 1,
            version,
        },
        digest: [version as u8; 32],
    }
}
const fn release(version: u64) -> Option<SlotView> {
    Some(SlotView {
        version,
        digest: [version as u8; 32],
    })
}
const GOOD: Proof = Proof {
    ek_name: EK,
    version: 5,
    policy: rule(2),
    epoch: 1,
    epoch_name: MINE,
};

/// A computer after the recovery start; `new()` is one with a new TPM.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Computer {
    proof: Seen,
    pcr7: bool,
    pending: Variable<Pending>,
    registered: Variable<Registered>,
    uefi_floor: u64,
    policy_variable: Option<Record>,
    indices: Indices,
    generation: Option<u64>,
    /// A TPM never starts a counter below one that it had before.
    counters: u64,
    policy: Index,
    epochs: [Option<Name>; EPOCHS],
    slots: [Option<SlotView>; 2],
    recovery: [Option<SlotView>; 2],
    inbox: Option<SlotView>,
    minimum: u64,
}
const POLICIES: [Record; 2] = [rule(2), rule(3)];

impl Computer {
    fn new() -> Self {
        let mut epochs = [None; EPOCHS];
        epochs[1] = Some(MINE);
        Self {
            proof: Seen::Written(GOOD.encode()),
            pcr7: true,
            pending: Variable::Absent,
            registered: Variable::Absent,
            uefi_floor: 0,
            policy_variable: None,
            indices: Indices {
                trial: Index::Absent,
                confirm: Index::Absent,
                floor: Index::Absent,
                generation: Index::Absent,
                other: false,
            },
            generation: None,
            counters: 0,
            policy: Index::Absent,
            epochs,
            slots: [release(5), None],
            recovery: [release(9), None],
            inbox: None,
            minimum: 1,
        }
    }
    /// A complete registration that had updates: floor 5, and version 4 was refused.
    fn running() -> Self {
        let mut c = Self::new();
        c.registered = Variable::Is(Registered {
            token: [7; 32],
            minimum: 3,
            ek_name: EK,
        });
        c.uefi_floor = 5;
        c.policy_variable = Some(rule(2));
        c.indices = Indices {
            trial: Index::Written(
                TrialRecord {
                    generation: 9,
                    version: 5,
                    max_rejected: 4,
                    ..TrialRecord::provisioned()
                }
                .encode(),
            ),
            confirm: Index::Unwritten,
            floor: Index::Written(
                FloorRecord {
                    revision: 3,
                    floor: 5,
                    last_generation: 9,
                    last_digest: [5; 32],
                }
                .encode(),
            ),
            generation: Index::Written([1; RECORD_LEN]),
            other: false,
        };
        c.generation = Some(9);
        c.counters = 9;
        c.policy = Index::Written(rule(2).encode());
        c
    }
    fn found(&self) -> Found<'_> {
        Found {
            proof: self.proof,
            pcr7: self.pcr7,
            ek_name: EK,
            pending: self.pending,
            registered: self.registered,
            uefi_floor: self.uefi_floor,
            policy_variable: self.policy_variable,
            indices: self.indices,
            generation: self.generation,
            policy: self.policy,
            epochs: self.epochs,
            policies: &POLICIES,
            slots: self.slots,
            recovery: self.recovery,
            recovery_inbox: self.inbox,
            health_list: HEALTH_LIST_1,
            minimum: self.minimum,
        }
    }
    fn next(&self) -> Next {
        next(&self.found())
    }
    fn place(&mut self, place: Place) -> &mut Index {
        match place {
            Place::Trial => &mut self.indices.trial,
            Place::Confirm => &mut self.indices.confirm,
            Place::Floor => &mut self.indices.floor,
            Place::Generation => &mut self.indices.generation,
            Place::Policy => &mut self.policy,
        }
    }
    /// What the loader, the firmware and the TPM do for one step. A TPM writes only what is
    /// defined, and only with the right public area.
    fn take(&mut self, step: Step) {
        let write = |index: &mut Index, bytes| {
            assert!(matches!(index, Index::Unwritten | Index::Written(_)));
            *index = Index::Written(bytes);
        };
        match step {
            Step::Remove(place) => {
                if place == Place::Generation {
                    self.generation = None;
                }
                assert_ne!(*self.place(place), Index::Absent);
                *self.place(place) = Index::Absent;
            }
            Step::Define(place) => {
                assert_eq!(*self.place(place), Index::Absent);
                *self.place(place) = Index::Unwritten;
            }
            Step::Generation => {
                self.counters += 1;
                self.generation = Some(self.counters);
                write(&mut self.indices.generation, [1; RECORD_LEN]);
            }
            Step::Trial(r) => write(&mut self.indices.trial, r.encode()),
            Step::Policy(r) => write(&mut self.policy, r.encode()),
            Step::Floor(r) => write(&mut self.indices.floor, r.encode()),
            Step::UefiFloor(version) => self.uefi_floor = version,
            Step::PolicyVariable(r) => self.policy_variable = Some(r),
            Step::Registered(r) => {
                let bytes = r.encode();
                self.registered = Variable::Is(Registered::decode(&bytes).unwrap());
            }
            Step::RecoveryImage(slot) => self.recovery[usize::from(slot)] = self.inbox,
            Step::RemovePending => self.pending = Variable::Absent,
            Step::RemoveRegistered => self.registered = Variable::Absent,
            Step::RemoveOthers => self.indices.other = false,
            Step::RemoveProof => self.proof = Seen::Absent,
        }
    }
    fn tpm_floor(&self) -> u64 {
        match self.indices.floor {
            Index::Written(b) => FloorRecord::decode(&b).map_or(0, |f| f.floor),
            _ => 0,
        }
    }
    fn refused(&self) -> u64 {
        match self.indices.trial {
            // Above the counter it is damaged, and says nothing.
            Index::Written(b) => TrialRecord::decode(&b)
                .filter(|t| self.generation.is_none_or(|now| t.generation <= now))
                .map_or(0, |t| t.max_rejected),
            _ => 0,
        }
    }
    /// The version that an ordinary start of the product runs now.
    fn starts(&self) -> Option<u64> {
        let bytes = |index| match index {
            Index::Written(b) => Some(b),
            _ => None,
        };
        let plan = product_step(
            &Observation {
                tpm: Tpm::Ready(AnchorRead {
                    public_ok: true,
                    trial: bytes(self.indices.trial),
                    confirm: bytes(self.indices.confirm),
                    floor: bytes(self.indices.floor),
                    generation: self.generation,
                    identity: Identity::Verified,
                }),
                uefi_floor: self.uefi_floor,
                slots: self.slots,
                hint: 0,
            },
            HEALTH_LIST_1,
            true,
            &self.recovery,
            1,
            true,
        );
        match plan.outcome {
            Outcome::Handover(h) if h.mode != Mode::Recovery => Some(h.version),
            _ => None,
        }
    }
    /// Every state from here to the end, or the reason why nothing was written.
    fn run(mut self) -> Result<Vec<Self>, Reason> {
        let mut all = vec![self];
        let mut last = None;
        loop {
            match self.next() {
                Next::Ordinary => return Ok(all),
                // Later starts see no other reason: a registration that began can end.
                Next::Recovery(reason) if all.len() == 1 => return Err(reason),
                Next::Recovery(reason) => panic!("{reason:?} after {last:?}: {self:#?}"),
                Next::Do(step) => {
                    assert_ne!(last, Some(step));
                    let (floor, refused) = (self.tpm_floor(), self.refused());
                    let uefi = self.uefi_floor;
                    // FLOOR may go for a moment: the firmware has its value by then.
                    let counts = |c: &Self| c.tpm_floor().max(c.uefi_floor);
                    let counted = counts(&self);
                    self.take(step);
                    assert!(self.tpm_floor() >= floor || step == Step::Remove(Place::Floor));
                    assert!(counts(&self) >= counted && self.uefi_floor >= uefi);
                    assert!(self.refused() >= refused);
                    last = Some(step);
                    all.push(self);
                    assert!(all.len() <= STEPS + 1);
                }
            }
        }
    }
    fn end(self) -> Self {
        *self.run().unwrap().last().unwrap()
    }
    fn reason(self) -> Reason {
        self.run().unwrap_err()
    }
}

#[test]
fn the_index_is_the_one_that_the_tpm_computes() {
    let sha = |parts: &[&[u8]]| -> [u8; 32] { Sha256::digest(parts.concat()).into() };
    let values = sha(&[&[3; 32], &P_RECOVERY]);
    let pcr = sha(&[
        &[0; 32],
        &0x17fu32.to_be_bytes(),
        &[0, 0, 0, 1, 0, 0x0b, 3, 0x80, 0x20, 0],
        &values,
    ]);
    let both = sha(&[&pcr, &0x16cu32.to_be_bytes(), &0x137u32.to_be_bytes()]);
    let spec = index(&[3; 32]);
    assert_eq!(spec.auth_policy, Some(both));
    assert_eq!((spec.handle, usize::from(spec.size)), (0x0100_b307, LEN));
    let digest = sha(&[
        &0x0100_b307u32.to_be_bytes(),
        &[0, 0x0b],
        &(spec.attributes | 1 << 29).to_be_bytes(),
        &[0, 32],
        &both,
        &[0, LEN as u8],
    ]);
    assert_eq!(name(&[3; 32]), *[&[0, 0x0b], &digest[..]].concat());
    assert_ne!(name(&[3; 32]), name(&[4; 32]));
}

#[test]
fn every_changed_byte_is_no_proof_or_another_one() {
    let bytes = GOOD.encode();
    assert_eq!(Proof::decode(&bytes), Some(GOOD));
    for at in 0..LEN {
        let mut b = bytes;
        b[at] ^= 0x80;
        assert_ne!(Proof::decode(&b), Some(GOOD), "{at}");
        let free = (8..58).contains(&at) || (64..154).contains(&at);
        assert_eq!(Proof::decode(&b).is_some(), free, "{at}");
    }
    assert_eq!(Proof::decode(&[0; LEN]), None);
}

#[test]
fn a_new_tpm_a_cleared_one_and_lost_variables() {
    // Another computer, or everything gone: the version of the recovery image counts.
    let blank = Computer::new();
    assert_eq!(blank.end().starts(), Some(5));
    assert_eq!(blank.end().tpm_floor(), 5);
    // A new TPM: the firmware remembers the old one and the floor.
    let old = Computer::running();
    let mut replaced = Computer {
        uefi_floor: 5,
        policy_variable: Some(rule(3)),
        registered: Variable::Is(Registered {
            token: [7; 32],
            minimum: 3,
            ek_name: key(2),
        }),
        ..blank
    };
    replaced.proof = Seen::Written(Proof { version: 4, ..GOOD }.encode());
    let end = replaced.end();
    assert_eq!((end.starts(), end.tpm_floor()), (Some(5), 5));
    assert_eq!(end.policy, Index::Written(rule(3).encode()));
    // Cleared: the same key.
    let cleared = Computer {
        registered: old.registered,
        ..replaced
    };
    assert_eq!(cleared.end().starts(), Some(5));
    assert!(matches!(cleared.end().registered, Variable::Is(r) if r.ek_name == EK));
    // Only the variables lost: nothing in the TPM changes, and other accounts stay.
    let mut lost = old;
    lost.registered = Variable::Absent;
    lost.uefi_floor = 0;
    lost.policy_variable = None;
    lost.epochs[0] = Some(OWNER);
    lost.indices.other = true;
    let end = lost.end();
    assert_eq!(end.starts(), Some(5));
    assert_eq!((end.indices, end.policy), (lost.indices, old.policy));
    assert_eq!(end.epochs, lost.epochs);
}

/// Each place in each condition, with every floor of the firmware and every kind of record of
/// the registration: whatever is there, the recovery key brings the computer back, or nothing at
/// all is written.
#[test]
fn every_state_ends_in_a_start_or_writes_nothing() {
    /// The releases, and the recovery image in a slot and in the inbox.
    const DISKS: [([u64; 2], [u64; 2]); 4] = [
        ([5, 0], [9, 0]),
        ([6, 5], [5, 0]),
        ([6, 0], [5, 9]),
        ([4, 0], [9, 0]),
    ];
    let good = Computer::running();
    let kinds = |index: Index| {
        [
            index,
            Index::Absent,
            Index::Unwritten,
            Index::Foreign,
            Index::Written([0xff; RECORD_LEN]),
        ]
    };
    let pending = Pending {
        token: [8; 32],
        minimum: 9,
        unfinished: true,
    };
    let other = Registered {
        token: [7; 32],
        minimum: 3,
        ek_name: key(2),
    };
    let (mut ended, mut refused) = (0, 0);
    for trial in kinds(good.indices.trial) {
        for floor in kinds(good.indices.floor) {
            for confirm in [Index::Absent, Index::Unwritten, Index::Foreign] {
                for generation in &kinds(good.indices.generation)[..4] {
                    // A counter that went back to 1, which a real TPM never does.
                    for value in [9, 1] {
                        for policy in kinds(good.policy) {
                            for uefi_floor in [0, 4, 5, 6] {
                                for registered in [
                                    Variable::Absent,
                                    good.registered,
                                    Variable::Is(other),
                                    Variable::Bad,
                                ] {
                                    for pending in [Variable::Absent, Variable::Is(pending)] {
                                        for (slots, recovery) in DISKS {
                                            let mut c = good;
                                            c.indices.trial = trial;
                                            c.indices.floor = floor;
                                            c.indices.confirm = confirm;
                                            c.indices.generation = *generation;
                                            c.generation = matches!(generation, Index::Written(_))
                                                .then_some(value);
                                            c.policy = policy;
                                            c.uefi_floor = uefi_floor;
                                            c.registered = registered;
                                            c.pending = pending;
                                            let on_disk = |v| release(v).filter(|_| v != 0);
                                            c.slots = slots.map(on_disk);
                                            c.recovery = [on_disk(recovery[0]), None];
                                            c.inbox = on_disk(recovery[1]);
                                            match c.run() {
                                                Ok(all) => {
                                                    ended += 1;
                                                    let end = all.last().unwrap();
                                                    let had = c.tpm_floor().max(uefi_floor);
                                                    assert!(end.tpm_floor() >= c.tpm_floor());
                                                    if all.len() == 2 {
                                                        // It was complete: only the proof went.
                                                        let proof = c.proof;
                                                        assert_eq!(Computer { proof, ..*end }, c);
                                                        continue;
                                                    }
                                                    assert!(end.tpm_floor() >= had, "{c:#?}");
                                                    assert!(end.starts().is_some(), "{c:#?}");
                                                    assert_eq!(end.pending, Variable::Absent);
                                                }
                                                Err(reason) => {
                                                    refused += 1;
                                                    assert!(matches!(
                                                        reason,
                                                        Reason::Release(_)
                                                            | Reason::RecoveryImage(_)
                                                    ));
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(ended > 10_000 && refused > 10_000, "{ended} {refused}");
}

#[test]
fn a_false_proof_registers_nothing() {
    let written = |proof: Proof| Seen::Written(proof.encode());
    for (proof, reason) in [
        (Seen::Foreign, Reason::Proof),
        (Seen::Written([0; LEN]), Reason::Proof),
        (
            written(Proof {
                ek_name: key(2),
                ..GOOD
            }),
            Reason::Proof,
        ),
        (written(Proof { epoch: 2, ..GOOD }), Reason::Account),
        (
            written(Proof {
                epoch_name: OWNER,
                ..GOOD
            }),
            Reason::Account,
        ),
        (
            written(Proof {
                policy: rule(4),
                ..GOOD
            }),
            Reason::Policy,
        ),
    ] {
        let c = Computer {
            proof,
            ..Computer::new()
        };
        assert_eq!(c.reason(), reason);
    }
    let c = Computer {
        pcr7: false,
        ..Computer::new()
    };
    assert_eq!(c.reason(), Reason::Pcr7);
    let c = Computer {
        proof: Seen::Absent,
        ..Computer::new()
    };
    assert_eq!(c.next(), Next::Ordinary);
}

#[test]
fn a_registered_computer_removes_any_proof_and_uses_none() {
    let high = Proof {
        version: 99,
        policy: rule(3),
        ..GOOD
    };
    for proof in [
        Seen::Foreign,
        Seen::Written([0; LEN]),
        Seen::Written(high.encode()),
    ] {
        for pcr7 in [false, true] {
            let c = Computer {
                proof,
                pcr7,
                ..Computer::running()
            };
            assert_eq!(c.next(), Next::Do(Step::RemoveProof));
            let mut after = c;
            after.take(Step::RemoveProof);
            assert_eq!(after.next(), Next::Ordinary);
            assert_eq!(after.starts(), Some(5));
            // It cannot be removed: no step but this one ever follows, so nothing starts.
            assert_eq!(c.next(), Next::Do(Step::RemoveProof));
        }
    }
}

#[test]
fn without_a_floor_no_other_account_may_be_there() {
    for floor in [Index::Absent, Index::Unwritten, Index::Written([1; 64])] {
        let mut c = Computer::running();
        c.indices.floor = floor;
        assert!(c.run().is_ok());
        let mut account = c;
        account.epochs[0] = Some(OWNER);
        assert_eq!(account.reason(), Reason::Account);
        // What belongs to no account goes, and the registration still ends complete.
        c.indices.other = true;
        assert!(!c.end().indices.other);
        assert_eq!(c.end().starts(), Some(5));
    }
    // Somebody removes FLOOR between two starts: until it was written again the rule holds.
    let all = Computer::new().run().unwrap();
    for state in &all[..all.len() - 1] {
        let mut c = *state;
        c.epochs[0] = Some(OWNER);
        if c.tpm_floor() == 0 {
            assert_eq!(c.reason(), Reason::Account);
        }
    }
}

#[test]
fn the_version_of_the_recovery_image_counts_on_a_new_tpm() {
    let with = |version, slots: [Option<SlotView>; 2]| Computer {
        proof: Seen::Written(Proof { version, ..GOOD }.encode()),
        slots,
        ..Computer::new()
    };
    // A newer recovery image than the one release: nothing is written.
    assert_eq!(with(6, [release(5), None]).reason(), Reason::Release(6));
    let end = with(6, [release(5), release(6)]).end();
    assert_eq!((end.tpm_floor(), end.starts()), (6, Some(6)));
    assert_eq!(with(5, [None, None]).reason(), Reason::Release(5));
    // The minimum of the loader is above it.
    let mut c = with(3, [release(5), None]);
    c.minimum = 4;
    assert!(c.run().is_ok());
    c.minimum = 6;
    assert_eq!(c.reason(), Reason::Release(6));
}

#[test]
fn a_refused_version_stays_refused() {
    let mut c = Computer::new();
    c.indices.trial = Index::Written(
        TrialRecord {
            max_rejected: 5,
            ..TrialRecord::provisioned()
        }
        .encode(),
    );
    // Nothing says that version 5 ever worked, so only a later one will do.
    assert_eq!(c.reason(), Reason::Release(6));
    c.slots[1] = release(6);
    for cut in c.run().unwrap() {
        let mut gone = cut;
        gone.slots[1] = None;
        assert_ne!(gone.starts(), Some(5));
        if cut.proof != Seen::Absent && cut.next() != Next::Do(Step::RemoveProof) {
            assert_eq!(gone.reason(), Reason::Release(6));
        }
    }
    assert_eq!((c.end().refused(), c.end().starts()), (5, Some(6)));
    let mut later = c;
    later.slots[1] = release(7);
    assert_eq!(
        (later.end().starts(), later.end().tpm_floor()),
        (Some(7), 7)
    );
    later.slots = [release(8), release(7)];
    assert_eq!(later.end().tpm_floor(), 7);
    // Version 6 was refused too.
    let mut both = c;
    both.slots[0] = None;
    both.uefi_floor = 4;
    both.indices.trial = Index::Written(
        TrialRecord {
            max_rejected: 6,
            ..TrialRecord::provisioned()
        }
        .encode(),
    );
    assert_eq!(both.reason(), Reason::Release(7));
    // A floor that is left says it.
    c.slots[1] = None;
    c.uefi_floor = 5;
    assert_eq!(c.end().starts(), Some(5));
}

#[test]
fn two_policies_of_one_version_stop() {
    let twin = Record {
        digest: [9; 32],
        ..rule(2)
    };
    let mut c = Computer::new();
    c.policy_variable = Some(twin);
    assert_eq!(c.reason(), Reason::Policy);
    c.policy_variable = Some(rule(3));
    assert_eq!(policy(&c.found()), Ok(rule(3)));
    // Also when both of them are here.
    c.policy_variable = Some(twin);
    let both = Found {
        policies: &[rule(2), twin],
        ..c.found()
    };
    assert_eq!(policy(&both), Err(Reason::Policy));
}

/// A confirmed update whose last writes were cut is complete, and its next start ends it. When
/// the same floor has no such explanation the TPM is behind, and the recovery key repairs it.
#[test]
fn a_cut_raise_of_the_floor_is_not_behind() {
    let trial = TrialRecord {
        state: TrialState::Pending,
        slot: 1,
        attempts: 1,
        health_list: HEALTH_LIST_1,
        generation: 9,
        version: 6,
        digest: [6; 24],
        ..TrialRecord::provisioned()
    };
    let confirm = ConfirmRecord {
        slot: 1,
        verdict: VERDICT_PASS,
        health_list: HEALTH_LIST_1,
        generation: 9,
        version: 6,
        digest: [6; 32],
    };
    let mut c = Computer::running();
    c.uefi_floor = 6;
    c.slots[1] = release(6);
    c.indices.trial = Index::Written(trial.encode());
    c.indices.confirm = Index::Written(confirm.encode());
    assert_eq!(c.next(), Next::Do(Step::RemoveProof));
    assert_eq!(c.end().starts(), Some(6));
    // At its last attempt, and with the registration lost.
    let mut late = c;
    late.registered = Variable::Absent;
    late.indices.trial = Index::Written(
        TrialRecord {
            attempts: MAX_ATTEMPTS,
            ..trial
        }
        .encode(),
    );
    assert_eq!(late.end().starts(), Some(6));
    // Without FLOOR its confirmation goes, but it is never taken for refused.
    late.indices.floor = Index::Absent;
    for slots in [[release(5), release(6)], [None, release(6)]] {
        for uefi_floor in [0, 5] {
            (late.slots, late.uefi_floor) = (slots, uefi_floor);
            for cut in late.run().unwrap() {
                assert!(cut.proof == Seen::Absent || cut.run().is_ok());
            }
            assert_eq!((late.end().refused(), late.end().starts()), (0, Some(6)));
        }
    }
    c.indices.confirm = Index::Unwritten;
    assert_eq!(c.starts(), None);
    assert_eq!((c.end().tpm_floor(), c.end().starts()), (6, Some(6)));
    // No release for that floor: nothing is written.
    c.slots[1] = None;
    assert_eq!(c.reason(), Reason::Release(6));
}

/// Between two writes: the variables cleared, the proof removed, the disk exchanged.
#[test]
fn a_change_between_two_starts_lowers_nothing() {
    let mut start = Computer::new();
    start.uefi_floor = 5;
    for state in start.run().unwrap() {
        let mut c = state;
        c.proof = Seen::Absent;
        assert_eq!(c.next(), Next::Ordinary);
        let mut c = state;
        c.slots = [release(4), None];
        if c.proof != Seen::Absent && c.next() != Next::Do(Step::RemoveProof) {
            assert_eq!(c.reason(), Reason::Release(5));
        }
        let mut c = state;
        (c.registered, c.uefi_floor, c.policy_variable) = (Variable::Absent, 0, None);
        if c.proof != Seen::Absent {
            assert_eq!(c.end().starts(), Some(5));
            assert!(c.end().tpm_floor() >= state.tpm_floor());
        }
    }
}

#[test]
fn every_damaged_or_missing_record_is_repaired_before_the_proof_goes() {
    let trial = TrialRecord {
        state: TrialState::Pending,
        ..TrialRecord::provisioned()
    };
    let floor = |revision, floor| {
        let record = FloorRecord {
            revision,
            floor,
            last_generation: 0,
            last_digest: [0; 32],
        };
        Index::Written(record.encode())
    };
    let spoilt: [fn(&mut Computer, Index); 4] = [
        |c, index| c.indices.trial = index,
        |c, index| c.indices.floor = index,
        |c, index| c.indices.confirm = index,
        |c, index| c.policy = index,
    ];
    for (place, index) in [
        (0, Index::Written(trial.encode())),
        (1, floor(u64::MAX, 5)),
        (1, floor(1, 0)),
        (2, Index::Absent),
        (2, Index::Foreign),
        (3, Index::Absent),
        (3, Index::Written([1; RECORD_LEN])),
    ] {
        let mut c = Computer::running();
        spoilt[place](&mut c, index);
        assert_ne!(c.next(), Next::Do(Step::RemoveProof), "{place} {index:?}");
        let end = c.end();
        assert_eq!((end.starts(), end.tpm_floor()), (Some(5), 5));
        let again = Computer {
            proof: c.proof,
            ..end
        };
        assert_eq!(again.next(), Next::Do(Step::RemoveProof));
    }
}

#[test]
fn a_false_variable_does_not_reach_the_tpm_and_does_not_help() {
    for uefi_floor in [6, u64::MAX] {
        for floor in [Computer::running().indices.floor, Index::Absent] {
            let mut c = Computer::running();
            c.uefi_floor = uefi_floor;
            c.indices.floor = floor;
            assert_eq!(c.reason(), Reason::Release(uefi_floor));
        }
    }
    let mut c = Computer::running();
    c.uefi_floor = 4;
    c.slots = [release(4), None];
    c.indices.floor = Index::Absent;
    assert_eq!(c.reason(), Reason::Release(5));
}

/// No release starts while a proof is there and the registration is not complete.
#[test]
fn the_registration_is_complete_only_after_the_last_record() {
    let mut c = Computer::running();
    c.indices.floor = Index::Foreign;
    c.pending = Variable::Is(Pending {
        token: [8; 32],
        minimum: 9,
        unfinished: true,
    });
    let all = c.run().unwrap();
    let last = all.len() - 1;
    for (at, state) in all.iter().enumerate() {
        let mine = matches!(state.registered, Variable::Is(_));
        assert_eq!(mine, at == 0 || at + 2 > last, "{at}");
        assert_eq!(state.proof == Seen::Absent, at == last);
        assert_eq!(state.tpm_floor() == 5, at + 3 > last, "{at}");
    }
    assert_eq!(all[last].pending, Variable::Absent);
    // What an earlier system confirmed is gone with the rest.
    c.indices.confirm = Index::Written([1; RECORD_LEN]);
    assert_eq!(c.end().indices.confirm, Index::Unwritten);
}

#[test]
fn a_valid_floor_keeps_every_valid_record_and_without_one_they_are_as_new() {
    let mut c = Computer::running();
    c.uefi_floor = 0;
    c.indices.confirm = Index::Written([1; RECORD_LEN]);
    assert_ne!(c.next(), Next::Do(Step::RemoveProof));
    assert_eq!(c.end().indices, c.indices);
    // Of another TPM, with everything else in place.
    c.uefi_floor = 5;
    c.registered = Variable::Is(Registered {
        token: [7; 32],
        minimum: 3,
        ek_name: key(2),
    });
    assert_eq!(c.next(), Next::Do(Step::RemoveRegistered));
    assert_eq!(c.end().indices, c.indices);

    c.indices.floor = Index::Absent;
    let as_new = TrialRecord {
        max_rejected: 4,
        ..TrialRecord::provisioned()
    };
    let end = c.end().indices;
    assert_eq!(end.trial, Index::Written(as_new.encode()));
    assert_eq!(end.confirm, Index::Unwritten);

    // A record from after the counter of now.
    let mut c = Computer::running();
    c.indices.floor = Index::Written(
        FloorRecord {
            revision: 0,
            floor: 5,
            last_generation: 0,
            last_digest: [0; 32],
        }
        .encode(),
    );
    c.generation = Some(8);
    assert_ne!(c.next(), Next::Do(Step::RemoveProof));
    assert_eq!(c.end().starts(), Some(5));
}

#[test]
fn a_trial_that_failed_every_time_counts_as_refused() {
    let trial = TrialRecord {
        state: TrialState::Pending,
        slot: 1,
        attempts: MAX_ATTEMPTS,
        health_list: HEALTH_LIST_1,
        generation: 9,
        version: 6,
        digest: [6; 24],
        ..TrialRecord::provisioned()
    };
    let mut c = Computer::running();
    c.slots[1] = release(6);
    c.indices.trial = Index::Written(trial.encode());
    assert_eq!(c.starts(), Some(5));
    // The release at the floor is gone, and the refused one does not take its place.
    let mut alone = c;
    alone.registered = Variable::Absent;
    alone.slots[0] = None;
    assert_eq!(alone.reason(), Reason::Release(5));
    // A false variable does not make it good.
    c.uefi_floor = 6;
    assert_eq!(c.reason(), Reason::Release(7));
    c.uefi_floor = 5;
    c.indices.floor = Index::Absent;
    assert_eq!((c.end().starts(), c.end().refused()), (Some(5), 6));
    c.uefi_floor = 0;
    c.proof = Seen::Written(Proof { version: 6, ..GOOD }.encode());
    assert_eq!(c.reason(), Reason::Release(7));
}

#[test]
fn the_highest_policy_that_is_left_counts() {
    let mut c = Computer::running();
    c.registered = Variable::Absent;
    c.policy = Index::Written(rule(3).encode());
    assert_eq!(c.end().policy, c.policy);
    assert_eq!(c.end().policy_variable, Some(rule(3)));
    // A false lower one in the firmware changes nothing.
    c.policy_variable = Some(Record {
        digest: [9; 32],
        ..rule(2)
    });
    assert_eq!(c.end().policy_variable, Some(rule(3)));
    // Only the variables are gone, and the recovery ran under a newer policy.
    let mut c = Computer::running();
    c.uefi_floor = 0;
    c.policy_variable = None;
    c.proof = Seen::Written(
        Proof {
            policy: rule(3),
            ..GOOD
        }
        .encode(),
    );
    assert_eq!(c.end().policy_variable, Some(rule(3)));
}

#[test]
fn at_the_floor_only_the_release_that_the_tpm_remembers_will_do() {
    let mut c = Computer::running();
    c.registered = Variable::Absent;
    c.slots[0] = Some(SlotView {
        version: 5,
        digest: [0xee; 32],
    });
    assert_eq!(c.reason(), Reason::Release(5));
}

/// The system of version 6 confirmed itself, and a false variable says 7.
#[test]
fn a_confirmed_trial_does_not_explain_another_floor() {
    let trial = TrialRecord {
        state: TrialState::Pending,
        slot: 1,
        attempts: 1,
        health_list: HEALTH_LIST_1,
        generation: 9,
        version: 6,
        digest: [6; 24],
        ..TrialRecord::provisioned()
    };
    let confirm = ConfirmRecord {
        slot: 1,
        verdict: VERDICT_PASS,
        health_list: HEALTH_LIST_1,
        generation: 9,
        version: 6,
        digest: [6; 32],
    };
    let mut c = Computer::running();
    c.slots[1] = release(6);
    c.indices.trial = Index::Written(trial.encode());
    c.indices.confirm = Index::Written(confirm.encode());
    c.uefi_floor = 7;
    assert_eq!(c.reason(), Reason::Release(7));
    // A raise counts as a new revision.
    c.slots[0] = release(7);
    let Index::Written(floor) = c.end().indices.floor else {
        panic!()
    };
    let floor = FloorRecord::decode(&floor).unwrap();
    assert_eq!((floor.revision, floor.floor), (4, 7));
}

/// A `REGISTERED` beside the `PENDING` of the same medium is unfinished, at every cut.
#[test]
fn a_registration_that_a_medium_left_unfinished_never_looks_finished() {
    let mut c = Computer::running();
    c.pending = Variable::Is(Pending {
        token: [7; 32],
        minimum: 3,
        unfinished: true,
    });
    assert_eq!(c.next(), Next::Do(Step::RemoveRegistered));
    for state in c.run().unwrap() {
        if state.pending == Variable::Absent && state.registered != Variable::Absent {
            assert_eq!(state.starts(), Some(5));
            assert!(matches!(state.registered, Variable::Is(r) if r.token == [0; 32]));
        }
    }
}

/// Without the policy record an older policy would count, so it is as if FLOOR were gone.
#[test]
fn a_missing_policy_record_is_like_a_missing_floor() {
    for policy in [
        Index::Absent,
        Index::Unwritten,
        Index::Foreign,
        Index::Written([1; RECORD_LEN]),
    ] {
        let mut c = Computer::running();
        (c.policy, c.policy_variable) = (policy, None);
        c.indices.other = true;
        let all = c.run().unwrap();
        for (at, state) in all.iter().enumerate() {
            // FLOOR is gone before the record comes back, so the rule holds until the end.
            let mut owner = *state;
            owner.epochs[0] = Some(OWNER);
            if at + 3 < all.len() {
                assert_eq!(owner.reason(), Reason::Account, "{at}");
            }
        }
        let end = all.last().unwrap();
        assert_eq!((end.starts(), end.tpm_floor()), (Some(5), 5));
        assert_eq!((end.refused(), end.indices.other), (4, false));
        assert_eq!(end.policy, Index::Written(rule(2).encode()));
        // The new FLOOR remembers no digest, so the old one asks for none.
        let mut twin = c;
        twin.slots[0] = Some(SlotView {
            version: 5,
            digest: [0xee; 32],
        });
        assert_eq!(twin.end().starts(), Some(5));
        // The version in the proof counts.
        c.proof = Seen::Written(Proof { version: 6, ..GOOD }.encode());
        assert_eq!(c.reason(), Reason::Release(6));
        c.slots[1] = release(6);
        assert_eq!(c.end().tpm_floor(), 6);
    }
    // With both of them it does not.
    let mut c = Computer::running();
    c.registered = Variable::Absent;
    c.proof = Seen::Written(Proof { version: 6, ..GOOD }.encode());
    assert_eq!(c.end().tpm_floor(), 5);
}

#[test]
fn without_a_recovery_image_at_the_floor_nothing_is_written() {
    let with = |recovery: [u64; 2], inbox: u64| {
        let on_disk = |v| release(v).filter(|_| v != 0);
        let mut c = Computer::running();
        c.registered = Variable::Is(Registered {
            token: [7; 32],
            minimum: 3,
            ek_name: key(2),
        });
        (c.recovery, c.inbox) = (recovery.map(on_disk), on_disk(inbox));
        c
    };
    assert_eq!(with([4, 0], 0).reason(), Reason::RecoveryImage(5));
    assert_eq!(with([0, 4], 4).reason(), Reason::RecoveryImage(5));
    assert_eq!(with([4, 5], 9).next(), Next::Do(Step::RemoveRegistered));
    // From the inbox before the first other write.
    for (recovery, slot) in [([0, 0], 0), ([4, 0], 0), ([0, 4], 0)] {
        let c = with(recovery, 5);
        assert_eq!(c.next(), Next::Do(Step::RecoveryImage(slot)));
        assert_eq!(c.end().starts(), Some(5));
    }
    // Not over the one that runs: the variables are lost, and a cut must leave something.
    let mut c = with([0, 4], 5);
    c.uefi_floor = 0;
    assert_eq!(c.next(), Next::Do(Step::RecoveryImage(0)));
    (c.recovery, c.inbox) = ([release(4), None], release(5));
    assert_eq!(c.next(), Next::Do(Step::RecoveryImage(1)));
    // A release above the floor starts as a trial: only with a recovery image of its version,
    // and only the highest one.
    let mut c = with([5, 0], 0);
    c.slots = [release(6), release(7)];
    assert_eq!(c.reason(), Reason::RecoveryImage(7));
    c.recovery[1] = release(6);
    assert_eq!(c.reason(), Reason::RecoveryImage(7));
    c.recovery[0] = release(7);
    assert_eq!(c.end().starts(), Some(7));
    // Floor 6, and release 6 and its recovery image are both lost.
    let mut c = with([5, 0], 0);
    c.slots = [release(5), release(7)];
    c.uefi_floor = 6;
    assert_eq!(c.reason(), Reason::RecoveryImage(7));
}

#[test]
fn the_longest_registration_takes_every_step() {
    let mut c = Computer::new();
    c.registered = Variable::Bad;
    c.pending = Variable::Bad;
    (c.recovery, c.inbox) = ([None; 2], release(5));
    for place in [
        Place::Trial,
        Place::Confirm,
        Place::Floor,
        Place::Generation,
        Place::Policy,
    ] {
        *c.place(place) = Index::Foreign;
    }
    c.indices.other = true;
    assert_eq!(c.run().unwrap().len() - 1, STEPS);
}

/// The next start would abandon the trial of 7 and refuse everything up to it.
#[test]
fn beside_an_open_trial_of_a_lost_release_a_lower_one_does_not_start() {
    let mut c = Computer::running();
    c.registered = Variable::Absent;
    let trial = TrialRecord {
        state: TrialState::Pending,
        slot: 1,
        attempts: 1,
        health_list: HEALTH_LIST_1,
        generation: 9,
        version: 7,
        digest: [7; 24],
        ..TrialRecord::provisioned()
    };
    c.indices.trial = Index::Written(trial.encode());
    c.slots = [release(6), None];
    assert_eq!(c.reason(), Reason::Release(5));
    for (slot, starts) in [(release(7), Some(7)), (release(8), Some(8))] {
        c.slots[1] = slot;
        assert_eq!(c.end().starts(), starts);
    }
    c.slots[1] = Some(SlotView {
        version: 7,
        digest: [0xee; 32],
    });
    assert_eq!(c.reason(), Reason::Release(5));
    // Without the base TRIAL is written again, and the trial is no longer open.
    c.policy = Index::Absent;
    c.slots = [release(6), None];
    assert_eq!(c.end().starts(), Some(6));
}

#[test]
fn two_releases_of_one_version_are_no_trial() {
    let twin = Some(SlotView {
        version: 6,
        digest: [0xee; 32],
    });
    let mut c = Computer::new();
    c.slots = [release(6), twin];
    assert_eq!(c.reason(), Reason::Release(5));
    c.slots = [release(6), release(6)];
    assert_eq!(c.end().starts(), Some(6));
    // Also when one of them is the release of the open trial.
    let mut c = Computer::running();
    c.registered = Variable::Absent;
    let trial = TrialRecord {
        state: TrialState::Pending,
        slot: 0,
        attempts: 1,
        health_list: HEALTH_LIST_1,
        generation: 9,
        version: 6,
        digest: [6; 24],
        ..TrialRecord::provisioned()
    };
    c.indices.trial = Index::Written(trial.encode());
    c.slots = [release(6), twin];
    assert_eq!(c.reason(), Reason::Release(5));
}

/// Values that no TPM and no release reaches: still no registration that starts nothing.
#[test]
fn the_highest_numbers_stop_before_the_first_write() {
    let refused = TrialRecord {
        max_rejected: u64::MAX,
        ..TrialRecord::provisioned()
    };
    let mut c = Computer::new();
    c.indices.trial = Index::Written(refused.encode());
    c.slots[0] = release(u64::MAX);
    assert_eq!(c.reason(), Reason::Release(u64::MAX));

    let mut c = Computer::running();
    c.registered = Variable::Absent;
    (c.generation, c.counters) = (Some(u64::MAX), u64::MAX);
    assert_eq!(c.end().starts(), Some(5));
    c.slots = [release(6), None];
    assert_eq!(c.reason(), Reason::Release(5));

    let mut c = Computer::running();
    c.epochs[0] = Some(OWNER);
    (c.registered, c.uefi_floor, c.slots) = (Variable::Absent, 6, [release(6), None]);
    let floor = FloorRecord {
        revision: u64::MAX - 1,
        floor: 5,
        last_generation: 9,
        last_digest: [5; 32],
    };
    c.indices.floor = Index::Written(floor.encode());
    assert_eq!(c.end().tpm_floor(), 6);
}
