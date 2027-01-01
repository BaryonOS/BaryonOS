//! The two operations that the kernel does for itself in a recovery start
//! (ADR-TPM-RECOVERY-PROOF-20270101): room in a TPM without a registration, and the proof.
use crate::swtpm::Swtpm;
use crate::{recover, NEW};
use auth_core::protector::{adopt, reapprove, renew, unlock, Fault, Set, Tpm};
use keyring_core::o2::{records::State, rk::RecoveryKey};
use keyring_core::Drbg;
use nieuw_os_tpm_crb::codec::{self, Auth, NvDefinition, NvIndex, Password, Request, Response};
use nieuw_os_tpm_crb::o2::{BaseRecord, Exchange, Op, ProofIndex, EPOCHS, EPOCH_FIRST, PROOF_LEN};
use update_core::product_policy::{Rank, Record};
use update_core::recovery_proof::{self as proof, written, Proof, POLICY_RECORD};
use update_core::trial::FloorRecord;
use update_core::trial_tpm::{NvSpec, NV_FLOOR, NV_TRIAL};

fn empty() -> Password<'static> {
    Password::new(&[]).unwrap()
}
fn index(spec: &NvSpec) -> NvIndex {
    NvIndex::new(spec.handle).unwrap()
}
fn ask(tpm: &mut Swtpm, request: Request) -> Response {
    let mut bytes = [0; codec::MAX_COMMAND];
    let command = codec::encode(request, &mut bytes).unwrap();
    let response = tpm.submit(command.bytes());
    command.decode(&response).expect("accepted")
}
fn there(tpm: &mut Swtpm, handle: u32) -> bool {
    let index = NvIndex::new(handle).unwrap();
    ask(tpm, Request::NvIndexPresent { index }) == Response::NvIndexPresent(true)
}
fn epochs(tpm: &mut Swtpm) -> Vec<u32> {
    let all = 0..u32::from(EPOCHS);
    all.filter(|n| there(tpm, EPOCH_FIRST + n)).collect()
}
fn undefine(tpm: &mut Swtpm, spec: &NvSpec) {
    if there(tpm, spec.handle) {
        tpm.plain(Request::NvUndefineSpace {
            index: index(spec),
            owner_auth: empty(),
        });
    }
}
fn define(tpm: &mut Swtpm, spec: &NvSpec) {
    tpm.plain(Request::NvDefineSpace {
        owner_auth: empty(),
        public: NvDefinition {
            index: index(spec),
            attributes: spec.attributes,
            auth_policy: spec.auth_policy.as_ref(),
            size: spec.size,
        },
    });
}

/// The next recovery start. Before the loader extends PCR 13 it makes these indices again.
fn start(tpm: &mut Swtpm, base: &[(&NvSpec, Option<[u8; 64]>)]) {
    (tpm.recovery, tpm.checked) = (true, None);
    tpm.cut = None;
    tpm.control(&[0, 0, 0, 2, 0, 0, 0, 0]);
    tpm.plain(Request::Startup(codec::Startup::Clear));
    for (spec, bytes) in base {
        undefine(tpm, spec);
        define(tpm, spec);
        let Some(data) = bytes else { continue };
        let nonce_caller = &[0; 16];
        let started = ask(tpm, Request::StartPolicySession { nonce_caller });
        let Response::Session {
            handle: session, ..
        } = started
        else {
            panic!("{started:?}")
        };
        tpm.plain(Request::PolicyPcr { session, pcr: 13 });
        tpm.plain(Request::PolicyCommandCode {
            session,
            code: 0x137,
        });
        tpm.plain(Request::NvWrite {
            index: index(spec),
            auth: Auth::Policy(session),
            data,
            offset: 0,
        });
    }
    tpm.hand_over();
    let mut pcrs = [0; 64];
    tpm.run(Op::Pcrs, &[], &mut pcrs).unwrap();
    tpm.checked = Some(pcrs[..32].try_into().unwrap());
}

/// The kernel's part of both operations.
fn kernel(tpm: &mut Swtpm, op: Op) -> Result<(), Fault> {
    let mut exchange = Exchange::new(op);
    tpm.tell(&mut exchange);
    let opened = tpm.witness.opened();
    if op == Op::MakeRoom {
        let record = |spec: &NvSpec, valid| BaseRecord {
            index: index(spec),
            name: written(*spec),
            valid,
        };
        exchange.base([
            record(&NV_FLOOR, |b| FloorRecord::decode(b).is_some()),
            record(&POLICY_RECORD, |b| Record::decode(b).is_some()),
        ]);
    } else if let (Some(pcr7), Some(opened)) = (tpm.checked, opened) {
        exchange.proof(place(&pcr7), &content(opened).encode());
    }
    exchange.start().map_err(|_| Fault::Unavailable)?;
    tpm.drive(&mut exchange)?;
    assert!(!exchange.leaked());
    tpm.end(&exchange)
}
fn place(pcr7: &[u8; 32]) -> ProofIndex {
    let spec = proof::index(pcr7);
    ProofIndex {
        index: index(&spec),
        attributes: spec.attributes,
        policy: spec.auth_policy.expect("a policy"),
        name: proof::name(pcr7),
    }
}
fn content((epoch, epoch_name): (u8, [u8; 34])) -> Proof {
    Proof {
        ek_name: [7; 50],
        version: 12,
        policy: POLICY,
        epoch,
        epoch_name,
    }
}
const POLICY: Record = Record {
    rank: Rank {
        root_number: 1,
        version: 3,
    },
    digest: [9; 32],
};
/// What the loader reads at the next start.
fn proven(tpm: &mut Swtpm) -> Option<Proof> {
    if !there(tpm, proof::HANDLE) {
        return None;
    }
    let index = NvIndex::new(proof::HANDLE).unwrap();
    let Response::NvPublicArea(area) = ask(tpm, Request::NvReadPublicArea { index }) else {
        panic!("public area")
    };
    if area.name != proof::name(&tpm.checked.expect("checked")) {
        return None;
    }
    let mut bytes = Vec::new();
    while bytes.len() < PROOF_LEN {
        let read = Request::NvRead {
            index,
            auth: empty(),
            size: 64.min(PROOF_LEN - bytes.len()) as u16,
            offset: bytes.len() as u16,
        };
        let Response::Data { len, bytes: part } = ask(tpm, read) else {
            panic!("data")
        };
        bytes.extend_from_slice(&part[..len.into()]);
    }
    Proof::decode(&bytes.try_into().unwrap())
}

pub fn room(drbg: &mut Drbg, rk: &RecoveryKey, set: &Set, mut new_tpm: Swtpm) {
    let tpm = &mut new_tpm;
    let old = set.slots();
    let u = recover(&old, rk).expect("the recovery key");
    let floor = FloorRecord {
        revision: 1,
        floor: 5,
        last_generation: 0,
        last_digest: [0; 32],
    }
    .encode();
    let policy = POLICY.encode();
    let whole = [(&NV_FLOOR, Some(floor)), (&POLICY_RECORD, Some(policy))];
    let fill = |tpm: &mut Swtpm| {
        for number in 0..3 {
            if !there(tpm, EPOCH_FIRST + number) {
                let request = [&[9; 32][..], &[number as u8]].concat();
                tpm.run(Op::DefineEpoch, &request, &mut [])
                    .expect("a free number");
            }
        }
    };

    // With both records in place nothing goes.
    start(tpm, &whole);
    fill(tpm);
    kernel(tpm, Op::MakeRoom).expect("nothing to do");
    assert_eq!(epochs(tpm), [0, 1, 2]);
    // Nor in another start, without the check of PCR 7, or with another one.
    start(tpm, &[]);
    undefine(tpm, &NV_FLOOR);
    let checked = tpm.checked;
    for other in [None, Some([0xA5; 32])] {
        tpm.checked = other;
        assert_eq!(kernel(tpm, Op::MakeRoom), Err(Fault::Unavailable));
    }
    (tpm.recovery, tpm.checked) = (false, checked);
    tpm.rest_and_cut();
    assert_eq!(kernel(tpm, Op::MakeRoom), Err(Fault::Unavailable));
    assert_eq!(epochs(tpm), [0, 1, 2]);
    println!("CHECK a registration in place, an ordinary start and a PCR 7 without a check keep every counter");

    // Each record gone, never written, with other content, and with another public area.
    let mut wide = NV_FLOOR;
    wide.attributes |= 1 << 2;
    let mut open = POLICY_RECORD;
    open.attributes |= 1 << 2;
    type Found<'a> = [(&'a NvSpec, Option<[u8; 64]>); 2];
    let damaged: [Found; 6] = [
        [(&NV_FLOOR, None), whole[1]],
        [(&NV_FLOOR, Some([0; 64])), whole[1]],
        [(&wide, Some(floor)), whole[1]],
        [whole[0], (&POLICY_RECORD, None)],
        [whole[0], (&POLICY_RECORD, Some(floor))],
        [whole[0], (&open, Some(policy))],
    ];
    for (case, base) in damaged.iter().enumerate() {
        start(tpm, base);
        fill(tpm);
        kernel(tpm, Op::MakeRoom).unwrap_or_else(|e| panic!("damaged {case}: {e:?}"));
        assert_eq!(epochs(tpm), [], "damaged {case}");
    }
    for gone in [&NV_FLOOR, &POLICY_RECORD] {
        start(tpm, &whole);
        undefine(tpm, gone);
        fill(tpm);
        kernel(tpm, Op::MakeRoom).expect("one is gone");
        assert_eq!(epochs(tpm), []);
    }
    // The TPM computes the Name of this one with SHA-384, which no record has.
    start(tpm, &whole);
    undefine(tpm, &NV_FLOOR);
    let mut command = vec![0x80, 2, 0, 0, 0, 0, 0, 0, 1, 0x2a, 0x40, 0, 0, 1];
    command.extend([0, 0, 0, 9, 0x40, 0, 0, 9, 0, 0, 0, 0, 0, 0, 0, 0, 14]);
    command.extend(NV_FLOOR.handle.to_be_bytes());
    command.extend([0, 0x0c, 0, 4, 0, 4, 0, 0, 0, 64]);
    command[5] = command.len() as u8;
    assert_eq!(tpm.submit(&command)[6..10], [0; 4]);
    fill(tpm);
    kernel(tpm, Op::MakeRoom).expect("another kind of Name");
    assert_eq!(epochs(tpm), []);
    // Another index is not ours to remove here.
    assert!(there(tpm, NV_FLOOR.handle) && !there(tpm, NV_TRIAL.handle));
    println!("CHECK without one of the two records every counter goes, and nothing else");

    // An error at any command before the first removal removes nothing.
    for at in 0..9 {
        start(tpm, &whole);
        undefine(tpm, &POLICY_RECORD);
        fill(tpm);
        let mut count = 0;
        tpm.change = Some(Box::new(move |_, answer| {
            if count == at {
                *answer = vec![0x80, 1, 0, 0, 0, 10, 0, 0, 1, 1];
            }
            count += 1;
        }));
        let out = kernel(tpm, Op::MakeRoom);
        tpm.change = None;
        // The PCRs, both records, and the first counter: 2 + 3 + 1 + 1.
        if at < 7 {
            assert_eq!(out, Err(Fault::Refused(0x101)), "error {at}");
            assert_eq!(epochs(tpm), [0, 1, 2], "error {at}");
        } else {
            assert!(out.is_err(), "error {at}");
        }
    }
    // A cut behind any command: the next start ends it.
    let mut total = 0;
    while {
        start(tpm, &[]);
        fill(tpm);
        tpm.cut = Some(tpm.commands + total);
        let out = kernel(tpm, Op::MakeRoom);
        start(tpm, &[]);
        kernel(tpm, Op::MakeRoom).expect("the next start");
        assert_eq!(epochs(tpm), []);
        out.is_err()
    } {
        total += 1;
    }
    assert!(total > 12);
    println!(
        "CHECK an error removes nothing, and {total} power cuts are made good by the next start"
    );

    // Nothing is proven before the account opened.
    assert_eq!(kernel(tpm, Op::Prove), Err(Fault::Unavailable));
    let adopted = adopt(tpm, drbg, &old, &u, NEW, &[]).expect("a cleared TPM");
    let state = State::decode(adopted.slots()[0].unwrap()).unwrap();
    let right = content((0, state.epoch_name));
    assert_eq!(tpm.witness.opened(), Some((0, state.epoch_name)));
    assert!(proven(tpm).is_none());
    kernel(tpm, Op::Prove).expect("the proof");
    assert_eq!(proven(tpm), Some(right));
    assert_eq!(kernel(tpm, Op::MakeRoom), Err(Fault::Unavailable));
    assert_eq!(epochs(tpm), [0]);
    // The same one again, as after a fault.
    kernel(tpm, Op::Prove).expect("once more");
    assert_eq!(proven(tpm), Some(right));
    println!("CHECK the proof names the account that the recovery key opened");

    // The account is there, and only the variables were lost: the recovery key opens it again.
    let now = adopted.slots();
    (tpm.recovery, tpm.checked) = (false, None);
    tpm.rest_and_cut();
    unlock(tpm, &now, NEW).expect("the new password");
    start(tpm, &[]);
    assert_eq!(tpm.witness.opened(), None);
    renew(tpm, drbg, &now, &u, NEW).expect("the recovery key");
    assert_eq!(tpm.witness.opened(), Some((0, state.epoch_name)));
    // New keys, also when nothing follows: nothing is left to prove.
    let mut reply = [0; Op::CreatePak.reply_len()];
    tpm.run(Op::CreatePak, &[9; 32], &mut reply).expect("a key");
    assert_eq!(tpm.witness.opened(), None);
    assert_eq!(kernel(tpm, Op::Prove), Err(Fault::Unavailable));
    renew(tpm, drbg, &now, &u, NEW).expect("the recovery key");
    let pcr7 = tpm.checked.expect("checked");
    // A cut behind any command, then the whole again.
    let mut total = 0;
    while {
        tpm.cut = Some(tpm.commands + total);
        let out = kernel(tpm, Op::Prove);
        start(tpm, &[]);
        assert!(proven(tpm).is_none_or(|got| got == right), "cut {total}");
        renew(tpm, drbg, &now, &u, NEW).expect("the recovery key");
        out.is_err()
    } {
        total += 1;
    }
    assert!(total > 12);
    kernel(tpm, Op::Prove).expect("the proof");
    assert_eq!(proven(tpm), Some(right));
    println!("CHECK {total} power cuts during the proof leave it whole or absent");

    // After an update of the firmware.
    tpm.updates = 1;
    start(tpm, &[]);
    assert_ne!(tpm.checked, Some(pcr7));
    assert!(proven(tpm).is_none(), "of another PCR 7");
    assert!(renew(tpm, drbg, &now, &u, NEW).is_err());
    assert_eq!(tpm.witness.opened(), None);
    reapprove(tpm, drbg, &now, &[None; 4], &u, None).expect("the recovery key");
    kernel(tpm, Op::Prove).expect("the proof");
    assert_eq!(proven(tpm), Some(right));
    // An ordinary start cannot write it, whatever its kernel does.
    tpm.updates = 0;
    (tpm.recovery, tpm.checked) = (false, Some(pcr7));
    tpm.rest_and_cut();
    unlock(tpm, &now, NEW).expect("the new password");
    let mut exchange = Exchange::new(Op::Prove);
    exchange.checked(pcr7);
    exchange.proof(place(&pcr7), &right.encode());
    exchange.start().expect("well-formed");
    tpm.drive(&mut exchange).expect("no cut");
    assert!(exchange.outcome().is_err() && !exchange.leaked());
    println!("CHECK another PCR 7 needs another proof, and an ordinary start writes none");
}
