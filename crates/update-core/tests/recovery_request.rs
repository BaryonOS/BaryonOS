//! Host checks of the request for one recovery start (issue #1832, D1).
use update_core::recovery_request::{decode, encode, requested};
use update_core::trial::*;
use update_core::SECTOR;

const GENERATION: u64 = 5;
const FLOOR: u64 = 3;

fn view(version: u64) -> Option<SlotView> {
    Some(SlotView {
        version,
        digest: [version as u8; 32],
    })
}

fn trial(state: TrialState) -> TrialRecord {
    TrialRecord {
        state,
        slot: 1,
        attempts: 1,
        generation: 2,
        version: FLOOR + 1,
        ..TrialRecord::provisioned()
    }
}

fn anchor() -> AnchorRead {
    AnchorRead {
        identity: Identity::Verified,
        public_ok: true,
        trial: Some(TrialRecord::provisioned().encode()),
        confirm: None,
        floor: Some(
            FloorRecord {
                revision: 1,
                floor: FLOOR,
                last_generation: 0,
                last_digest: [0; 32],
            }
            .encode(),
        ),
        generation: Some(1),
    }
}

struct Start {
    tpm: Tpm,
    uefi: u64,
    slots: [Option<SlotView>; 2],
    recovery: [Option<SlotView>; 2],
    confirmed: bool,
    request: [u8; SECTOR],
    generation: u64,
}

fn start() -> Start {
    Start {
        tpm: Tpm::Ready(anchor()),
        uefi: FLOOR,
        slots: [view(FLOOR), None],
        recovery: [view(FLOOR), None],
        confirmed: true,
        request: encode(GENERATION),
        generation: GENERATION,
    }
}

impl Start {
    fn run(&self) -> (Plan, Option<Plan>) {
        let obs = Observation {
            tpm: self.tpm,
            uefi_floor: self.uefi,
            slots: self.slots,
            hint: 0,
        };
        let plan = product_step(&obs, HEALTH_LIST_1, true, &self.recovery, 2, self.confirmed);
        let asked = requested(
            &self.request,
            self.generation,
            &obs,
            &plan,
            &self.recovery,
            2,
        );
        (plan, asked)
    }
    fn ignored(&self, why: &str) {
        assert_eq!(self.run().1, None, "{why}");
    }
}

#[test]
fn a_request_starts_the_recovery_image_once_and_writes_nothing() {
    let (plan, asked) = start().run();
    assert!(matches!(
        plan.outcome,
        Outcome::Handover(Handover {
            mode: Mode::KnownGood,
            ..
        })
    ));
    let asked = asked.expect("a recovery start");
    assert!(asked.writes.is_empty());
    let Outcome::Handover(handover) = asked.outcome else {
        panic!("no handover")
    };
    assert_eq!((handover.slot, handover.version), (0, FLOOR));
    assert_eq!(handover.mode, Mode::Recovery);
    // PCR 13 says recovery, so the TPM opens no password there.
    assert_eq!(handover.extend, Some(Phase::Recovery));
    let lines: Vec<_> = asked.markers.iter().map(ToString::to_string).collect();
    assert_eq!(
        lines,
        [
            "BOOT:RECOVERY:REQUESTED",
            "BOOT:MODE:RECOVERY:SLOT:0:VERSION:3"
        ]
    );
}

#[test]
fn a_block_that_is_not_exactly_one_request_for_this_store_asks_nothing() {
    assert_eq!(decode(&encode(GENERATION)), Some(GENERATION));
    assert_eq!(decode(&[0; SECTOR]), None);
    for at in 0..SECTOR {
        let mut s = start();
        s.request[at] ^= 1;
        assert_eq!(decode(&s.request), None, "byte {at}");
        s.ignored("a changed byte");
    }
    for generation in [0, GENERATION - 1, GENERATION + 1] {
        Start {
            generation,
            ..start()
        }
        .ignored("another generation");
    }
    // A header that cannot be used reads as generation 0.
    Start {
        generation: 0,
        request: encode(0),
        ..start()
    }
    .ignored("no header");
}

#[test]
fn a_request_without_a_recovery_image_that_qualifies_leaves_the_ordinary_start() {
    for recovery in [[None; 2], [view(FLOOR - 1), None], [view(1), view(2)]] {
        let s = Start {
            recovery,
            ..start()
        };
        s.ignored("no image qualifies");
        assert!(matches!(s.run().0.outcome, Outcome::Handover(_)));
    }
}

#[test]
fn only_a_verified_tpm_answers_a_request() {
    let unverified = [Identity::Unenrolled, Identity::Mismatch].map(|identity| {
        Tpm::Ready(AnchorRead {
            identity,
            ..anchor()
        })
    });
    for tpm in [Tpm::Absent, Tpm::Fault, Tpm::PcrDirty]
        .into_iter()
        .chain(unverified)
    {
        Start { tpm, ..start() }.ignored("TPM");
    }
}

#[test]
fn a_request_never_touches_a_trial_or_an_unfinished_floor() {
    // A trial starts or goes on, or waits for its recovery image or for the disk.
    let next = [view(FLOOR), view(FLOOR + 1)];
    for (recovery, confirmed) in [
        ([view(FLOOR), view(FLOOR + 1)], true),
        ([view(FLOOR), view(FLOOR + 1)], false),
        ([view(FLOOR), None], true),
    ] {
        Start {
            slots: next,
            recovery,
            confirmed,
            ..start()
        }
        .ignored("a new release");
    }
    let pending = AnchorRead {
        trial: Some(trial(TrialState::Pending).encode()),
        generation: Some(2),
        ..anchor()
    };
    for slots in [next, [view(FLOOR), None]] {
        Start {
            tpm: Tpm::Ready(pending),
            slots,
            ..start()
        }
        .ignored("a pending trial");
    }
    // The confirmed release starts, but this start still has to heal the UEFI floor.
    let heal = Start {
        uefi: FLOOR - 1,
        ..start()
    };
    let plan = heal.run().0;
    assert!(matches!(
        plan.outcome,
        Outcome::Handover(Handover {
            mode: Mode::KnownGood,
            ..
        })
    ));
    let writes: Vec<_> = plan.writes.iter().collect();
    assert_eq!(writes, [&Write::UefiFloor(FLOOR)]);
    heal.ignored("a floor to heal");
    // The UEFI floor was raised and the record in the TPM not yet, or the reverse.
    for uefi in [FLOOR - 1, FLOOR + 1] {
        Start {
            uefi,
            slots: next,
            ..start()
        }
        .ignored("an unfinished floor");
    }
    for lost in [
        AnchorRead {
            floor: None,
            ..anchor()
        },
        AnchorRead {
            trial: None,
            ..anchor()
        },
    ] {
        Start {
            tpm: Tpm::Ready(lost),
            ..start()
        }
        .ignored("a lost record");
    }
}

#[test]
fn a_request_after_a_rejected_trial_is_answered() {
    let rejected = TrialRecord {
        reason: TrialReason::Exhausted,
        max_rejected: FLOOR + 1,
        attempts: 3,
        ..trial(TrialState::Rejected)
    };
    let tpm = Tpm::Ready(AnchorRead {
        trial: Some(rejected.encode()),
        generation: Some(2),
        ..anchor()
    });
    let s = Start {
        tpm,
        slots: [view(FLOOR), view(FLOOR + 1)],
        ..start()
    };
    let (plan, asked) = s.run();
    assert!(plan.writes.is_empty(), "{plan:?}");
    assert!(asked.is_some());
}

#[test]
fn the_bytes_of_a_request_are_those_of_the_host_tools() {
    // The same bytes as in tests/test_update_harness.py.
    let hex: String = encode(5)[..48].iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(
        hex,
        "424f53524543563105000000000000001896d7df50a3c836151eb4e032ea935d8d945ab407bcc1858a145fd0e043bf6e"
    );
    assert!(encode(5)[48..].iter().all(|b| *b == 0));
}
