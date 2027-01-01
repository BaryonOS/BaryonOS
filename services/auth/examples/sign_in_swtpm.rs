//! Enrolment and unlock against a disposable local swtpm (TEST only).
//!
//! Usage: `cargo run --example sign_in_swtpm -- <swtpm binary> <empty state dir> [keyed|sha256|rsa]`.
//! With `keyed` every operation runs in a session that is salted to the endorsement key
//! of P-384; with `rsa` to that of RSA-2048, which the TPM stores.
//! Every TPM command comes from `nieuw_os_tpm_crb::o2::Exchange`, the code that
//! the kernel drives, and `orderly::Orderly` decides here as in the kernel when
//! `TPM2_Shutdown` follows. No secret is printed. Output: `CHECK` lines, then
//! `SIGNIN:PASS`, or a panic and a non-zero exit status.
use auth_core::protector::{
    adopt, enrol, reapprove, recover, renew, unlock, Account, Derive, Error, Fault, Secret, Set,
    Tpm,
};
use auth_core::Name;
use keyring_core::o2::records::{set_digests, Approval, Approvals, Blob, Seal, State, RECORD_MAX};
use keyring_core::o2::rk::RecoveryKey;
use keyring_core::o2::sets::{select, Pending, Side, Slots};
use keyring_core::o2::{self, epoch as epoch_secret, policy, recovery, O2Error};
use keyring_core::Drbg;
use nieuw_os_tpm_crb::codec;
use nieuw_os_tpm_crb::o2::{Op, EPOCH_FIRST};
use std::path::Path;
use swtpm::Swtpm;

mod keys;
mod room;
mod swtpm;

const ACCOUNT: u64 = 7;
const SECRET: &[u8] = b"public TEST passphrase";

/// Reports success for every increment without making it, and reads the counter
/// one too low.
struct Stuck<'a>(&'a mut Swtpm);
impl Derive for Stuck<'_> {
    fn derive(&mut self, secret: &[u8], salt: &[u8; 32]) -> Result<Secret, Fault> {
        self.0.derive(secret, salt)
    }
}
impl Tpm for Stuck<'_> {
    fn run(&mut self, op: Op, request: &[u8], reply: &mut [u8]) -> Result<(), Fault> {
        if op == Op::EpochAdvance {
            return Ok(());
        }
        self.0.run(op, request, reply)?;
        if op == Op::EpochRead {
            reply[0] -= 1;
        }
        Ok(())
    }
}

/// Someone who also reaches the TPM puts a counter with an EAO of its own at the number of
/// a new account, before the enrolment reads it.
struct Swapped<'a>(&'a mut Swtpm);
impl Derive for Swapped<'_> {
    fn derive(&mut self, secret: &[u8], salt: &[u8; 32]) -> Result<Secret, Fault> {
        self.0.derive(secret, salt)
    }
}
impl Tpm for Swapped<'_> {
    fn run(&mut self, op: Op, request: &[u8], reply: &mut [u8]) -> Result<(), Fault> {
        if op == Op::EpochRead {
            let auth = [9; 32];
            let mut eao = [0; Op::CreateEao.reply_len()];
            self.0.run(Op::CreateEao, &auth, &mut eao)?;
            let write = policy::epoch_write(&policy::name(&eao[..codec::EAO_PUBLIC]));
            let define = [&write[..], request].concat();
            self.0.run(Op::DefineEpoch, &define, &mut [])?;
            let advance = [&auth[..], &eao, request].concat();
            self.0.run(Op::EpochAdvance, &advance, &mut [])?;
        }
        self.0.run(op, request, reply)
    }
}

/// The kernel confirms the trial before operation `.1`, between two of them.
struct Between<'a>(&'a mut Swtpm, usize);
impl Derive for Between<'_> {
    fn derive(&mut self, secret: &[u8], salt: &[u8; 32]) -> Result<Secret, Fault> {
        self.0.derive(secret, salt)
    }
}
impl Tpm for Between<'_> {
    fn run(&mut self, op: Op, request: &[u8], reply: &mut [u8]) -> Result<(), Fault> {
        if self.1 == 0 {
            self.0.seal_phase();
        }
        self.1 = self.1.wrapping_sub(1);
        self.0.run(op, request, reply)
    }
}

/// The epoch counter goes up while the key of the password is derived.
struct Overtaken<'a>(&'a mut Swtpm, Vec<u8>);
impl<'a> Overtaken<'a> {
    fn new(tpm: &'a mut Swtpm, slots: &Slots, u: &Secret) -> Self {
        let state = State::decode(slots[0].unwrap()).unwrap();
        let seal = Seal::decode(slots[1].unwrap()).unwrap();
        let e = epoch_secret::open(
            &seal.sealed_e,
            &state.enrol_salt,
            u,
            state.account,
            &state.epoch_name,
        )
        .unwrap();
        let private = seal.eao_private.as_slice();
        let mut padded = [0; codec::MAX_PRIVATE];
        padded[..private.len()].copy_from_slice(private);
        let advance = [
            &o2::eao_auth(&state.enrol_salt, &e, state.account)[..],
            seal.eao_public.as_slice(),
            &(private.len() as u16).to_le_bytes(),
            &padded,
            &[(state.epoch_index - EPOCH_FIRST) as u8],
        ];
        Self(tpm, advance.concat())
    }
}
impl Derive for Overtaken<'_> {
    fn derive(&mut self, secret: &[u8], salt: &[u8; 32]) -> Result<Secret, Fault> {
        self.0.run(Op::EpochAdvance, &self.1, &mut [])?;
        self.0.derive(secret, salt)
    }
}
impl Tpm for Overtaken<'_> {
    fn run(&mut self, op: Op, request: &[u8], reply: &mut [u8]) -> Result<(), Fault> {
        self.0.run(op, request, reply)
    }
}

const NEW: &[u8] = b"a new public TEST passphrase";
const OTHER: &[u8] = b"another TEST passphrase";

/// A forgotten password (ADR-O2-RECOVERY, D3). `set` belongs to `ACCOUNT`, and its
/// password opened it last. `other` is a set of another account and its `U`. Leaves the
/// account with `NEW` and the counter one further.
fn forgotten(
    tpm: &mut Swtpm,
    drbg: &mut Drbg,
    rk: &RecoveryKey,
    set: &Set,
    other: (&Set, &Secret),
) {
    let old = set.slots();
    let u = recover(&old, rk).expect("the recovery key");
    let start = |tpm: &mut Swtpm, recovery: bool| {
        tpm.recovery = recovery;
        tpm.rest_and_cut();
    };
    let kept = |tpm: &mut Swtpm| {
        start(tpm, false);
        assert!(*unlock(tpm, &old, SECRET).expect("the old password") == *u);
    };
    let not_approved = |out: Result<Set, Error>| assert_eq!(out.err(), Some(Error::NotApproved));

    // Any other start than a recovery start.
    for trial in [false, true] {
        tpm.trial = trial;
        start(tpm, false);
        not_approved(renew(tpm, drbg, &old, &u, NEW));
    }
    tpm.trial = false;

    // The requests that the service makes, and each with one thing changed. The kernel
    // operation itself refuses: `renew` would not even send most of them.
    let state = State::decode(old[0].unwrap()).unwrap();
    let approval = Approvals::decode(old[2].unwrap()).unwrap().entries()[0];
    let request = |state: &State, u: &Secret, generation: u32, approval: [u8; 32]| {
        let private = state.pak_private.as_slice();
        let mut padded = [0; codec::MAX_PRIVATE];
        padded[..private.len()].copy_from_slice(private);
        [
            &o2::pak_auth(&state.enrol_salt, u, state.account)[..],
            &generation.to_le_bytes(),
            &state.account.to_le_bytes(),
            &state.mark.tss_seq.to_le_bytes(),
            &state.mark.tss_digest,
            &approval,
            &state.mark.mac,
            state.pak_public.as_slice(),
            &(private.len() as u16).to_le_bytes(),
            &padded,
            &[(state.epoch_index - EPOCH_FIRST) as u8],
        ]
        .concat()
    };
    let ask = |tpm: &mut Swtpm, request: &[u8]| {
        let before = (tpm.signs, tpm.limits()[0]);
        let mut reply = [0; Op::Renew.reply_len()];
        let out = tpm.run(Op::Renew, request, &mut reply);
        assert_eq!(tpm.limits()[0], before.1, "no attempt is counted");
        (out.err(), tpm.signs - before.0)
    };
    let right = request(&state, &u, state.generation, approval.mac);
    start(tpm, false);
    assert_eq!(
        ask(tpm, &right),
        (Some(Fault::Unavailable), 0),
        "an ordinary start"
    );
    start(tpm, true);
    assert_eq!(ask(tpm, &right), (None, 5), "the proof and four signatures");

    const SIGNATURE: Option<Fault> = Some(Fault::Refused(0x2DB));
    let mut mark = state;
    mark.mark.tss_seq += 1;
    let mut elsewhere = state;
    elsewhere.account += 1;
    let trial = Approvals::decode(old[2].unwrap()).unwrap().entries()[1];
    for (label, request) in [
        ("made up", request(&state, &u, state.generation, [0xA5; 32])),
        (
            "an older generation",
            request(&state, &u, state.generation - 1, approval.mac),
        ),
        (
            "a later generation",
            request(&state, &u, state.generation + 1, approval.mac),
        ),
        (
            "the approval of a trial start",
            request(&state, &u, state.generation, trial.mac),
        ),
        (
            "another mark",
            request(&mark, &u, state.generation, approval.mac),
        ),
    ] {
        assert_eq!(
            ask(tpm, &request),
            (SIGNATURE, 1),
            "{label}: only the proof"
        );
    }
    // A PAK with a valid approval of its own, but not the one of this `U`.
    let foreign = State::decode(other.0.slots()[0].unwrap()).unwrap();
    let theirs = Approvals::decode(other.0.slots()[2].unwrap())
        .unwrap()
        .entries()[0];
    let with = |u| request(&foreign, u, foreign.generation, theirs.mac);
    assert_eq!(
        ask(tpm, &with(other.1)),
        (None, 5),
        "control: with their own U"
    );
    assert_eq!(
        ask(tpm, &with(&u)),
        (Some(Fault::Refused(0x9A2)), 0),
        "a foreign PAK"
    );
    let request = request(&elsewhere, &u, state.generation, approval.mac);
    assert_eq!(
        ask(tpm, &request),
        (Some(Fault::Refused(0x9A2)), 0),
        "another account"
    );
    tpm.change_pcr7();
    assert_eq!(
        ask(tpm, &right),
        (SIGNATURE, 1),
        "another PCR 7: only the proof"
    );
    not_approved(renew(tpm, drbg, &old, &u, NEW));
    start(tpm, true);
    // An update prepared an approval for the next epoch.
    let mut later = Approvals::decode(old[2].unwrap())
        .unwrap()
        .entries()
        .to_vec();
    later.push(Approval {
        bound: approval.bound + 1,
        ..approval
    });
    let (mut approvals, mut named) = ([0; RECORD_MAX], [0; RECORD_MAX]);
    let length = Approvals::new(&later).unwrap().encode(&mut approvals);
    let mut slots = old;
    slots[2] = Some(&approvals[..length]);
    // Without the new digests in the first record this is a mixed set.
    let mixed = renew(tpm, drbg, &slots, &u, NEW).err();
    assert_eq!(mixed, Some(Error::Records(O2Error::Format)));
    let whole = State {
        set_digests: set_digests(old[1].unwrap(), &approvals[..length], old[3].unwrap()),
        ..state
    };
    let length = whole.encode(&mut named);
    slots[0] = Some(&named[..length]);
    let before = tpm.signs;
    not_approved(renew(tpm, drbg, &slots, &u, NEW));
    assert_eq!(
        tpm.signs, before,
        "nothing is signed beside a pending approval"
    );
    kept(tpm);
    println!("CHECK nothing is renewed without the records, the PCR 7 and the start of now");

    // A power cut at every command, and then the whole renewal twice: the first result
    // never reached the disk.
    start(tpm, true);
    let first = tpm.commands;
    renew(tpm, drbg, &old, &u, NEW).expect("a renewal");
    let total = tpm.commands - first;
    for cut in 0..total {
        tpm.cut = Some(tpm.commands + cut);
        let out = renew(tpm, drbg, &old, &u, NEW).err();
        assert_eq!(out, Some(Error::Tpm(Fault::Unavailable)), "cut {cut}");
        tpm.power_cut(codec::Startup::Clear);
    }
    kept(tpm);
    println!("CHECK {total} power cuts in a renewal leave the old password as it was");
    start(tpm, true);
    let set = renew(tpm, drbg, &old, &u, NEW).expect("a renewal");
    let new = set.slots();
    assert!(*recover(&new, rk).expect("the recovery key") == *u);
    assert_eq!(unlock(tpm, &new, NEW).err(), Some(Error::NotApproved));
    let chosen = select(&old, &new, ACCOUNT, 0).expect("two complete sets");
    assert_eq!(
        (chosen.side, chosen.pending),
        (Side::B, Pending::Resume(Side::A))
    );

    // Until the first sign-in the old set still opens. Then never again.
    kept(tpm);
    assert_eq!(unlock(tpm, &new, SECRET).err(), Some(Error::WrongSecret));
    assert!(*unlock(tpm, &new, NEW).expect("the new password") == *u);
    let bound = State::decode(new[0].unwrap()).unwrap().last_epoch;
    assert_eq!(bound, state.last_epoch + 1);
    for secret in [SECRET, NEW] {
        assert_eq!(unlock(tpm, &old, secret).err(), Some(Error::NotApproved));
    }
    // `unlock` sees that itself. The TPM refuses it as well: `TPM_RC_POLICY` of `PolicyNV`.
    let seal = Seal::decode(old[1].unwrap()).unwrap();
    let private = |bytes: &[u8]| {
        let mut out = (bytes.len() as u16).to_le_bytes().to_vec();
        out.extend(bytes);
        out.resize(2 + codec::MAX_PRIVATE, 0);
        out
    };
    let unseal = [
        &o2::seal_auth(
            &seal.salt,
            &tpm.derive(SECRET, &seal.salt).unwrap(),
            ACCOUNT,
        )[..],
        &approval.approved_policy,
        &o2::a_hash(&approval.approved_policy, state.generation),
        &approval.mac,
        &approval.bound.to_le_bytes(),
        &o2::policy_ref(state.generation),
        state.pak_public.as_slice(),
        &private(state.pak_private.as_slice()),
        seal.blob_public.as_slice(),
        &private(seal.blob_private.as_slice()),
        &[(state.epoch_index - EPOCH_FIRST) as u8],
    ]
    .concat();
    let out = tpm.run(Op::Unseal, &unseal, &mut [0; 32]);
    assert_eq!(
        out,
        Err(Fault::Refused(0x126)),
        "the old password and approval"
    );
    tpm.trial = true;
    start(tpm, false);
    assert!(*unlock(tpm, &new, NEW).expect("a trial start") == *u);
    tpm.trial = false;
    // The old signatures are of an older counter now.
    start(tpm, true);
    assert_eq!(ask(tpm, &right), (SIGNATURE, 1), "one below the counter");
    not_approved(renew(tpm, drbg, &old, &u, NEW));
    renew(tpm, drbg, &new, &u, SECRET).expect("forgotten again");
    start(tpm, false);
    tpm.forget_tries();
    println!("CHECK after the first sign-in with the new password the old one is refused for good");

    // What was read before the derivation only ends an attempt early. The TPM compares again.
    let late = unlock(&mut Overtaken::new(tpm, &new, &u), &new, NEW).err();
    assert_eq!(
        (late, tpm.limits()[0]),
        (Some(Error::Tpm(Fault::Refused(0x126))), 0)
    );
    start(tpm, true);
    let (theirs, their_u) = (other.0.slots(), other.1);
    renew(tpm, drbg, &theirs, their_u, NEW).expect("control: a renewal");
    let before = tpm.signs;
    let mut overtaken = Overtaken::new(tpm, &theirs, their_u);
    not_approved(renew(&mut overtaken, drbg, &theirs, their_u, NEW));
    assert_eq!(tpm.signs - before, 1, "only the proof");
    start(tpm, false);
    tpm.forget_tries();
    println!("CHECK a counter that goes up during a derivation ends the unlock and the renewal");
}

/// A firmware update changed PCR 7 (ADR-O2-RECOVERY, amendment of 1 January 2027). `set`
/// belongs to account 9 and no password opened it yet.
fn updated(tpm: &mut Swtpm, drbg: &mut Drbg, rk: &RecoveryKey, set: &Set) {
    let start = |tpm: &mut Swtpm, updates: u8, recovery: bool| {
        (tpm.updates, tpm.recovery, tpm.checked) = (updates, recovery, None);
        tpm.rest_and_cut();
        let mut pcrs = [0; 64];
        tpm.run(Op::Pcrs, &[], &mut pcrs).unwrap();
        <[u8; 32]>::try_from(&pcrs[..32]).unwrap()
    };
    let refused = |out: Result<Set, Error>| out.err().expect("no approval");
    let old = set.slots();
    start(tpm, 0, false);
    let u = unlock(tpm, &old, SECRET).expect("the first sign-in");
    start(tpm, 1, false);
    assert_eq!(unlock(tpm, &old, SECRET).err(), Some(Error::NotApproved));

    // Nothing is signed before the loader checked this PCR 7, and no other one helps.
    let now = start(tpm, 1, true);
    assert_eq!(refused(renew(tpm, drbg, &old, &u, NEW)), Error::NotApproved);
    for checked in [None, Some([0xA5; 32])] {
        for secret in [None, Some(NEW)] {
            tpm.checked = checked;
            let before = tpm.signs;
            let out = reapprove(tpm, drbg, &old, &[None; 4], &u, secret);
            assert_eq!(refused(out), Error::Tpm(Fault::Unavailable));
            assert_eq!(tpm.signs, before, "not even the proof");
        }
    }
    tpm.checked = Some(now);
    // A record that names another PCR 7 than the one that the PAK signed.
    let named = |pcr7: [u8; 32]| {
        let mut entries = Approvals::decode(old[2].unwrap())
            .unwrap()
            .entries()
            .to_vec();
        for entry in &mut entries {
            entry.pcr7 = pcr7;
        }
        let (mut approvals, mut state) = (vec![0; RECORD_MAX], [0; RECORD_MAX]);
        let length = Approvals::new(&entries)
            .unwrap()
            .encode((&mut approvals[..]).try_into().unwrap());
        approvals.truncate(length);
        let length = State {
            set_digests: set_digests(old[1].unwrap(), &approvals, old[3].unwrap()),
            ..State::decode(old[0].unwrap()).unwrap()
        }
        .encode(&mut state);
        (state[..length].to_vec(), approvals)
    };
    for pcr7 in [now, [9; 32]] {
        let (state, approvals) = named(pcr7);
        let slots = [Some(&state[..]), old[1], Some(&approvals[..]), old[3]];
        let before = tpm.signs;
        let out = reapprove(tpm, drbg, &slots, &[None; 4], &u, None);
        assert_eq!(refused(out), Error::NotApproved);
        assert_eq!(tpm.signs - before, 1, "only the proof");
    }
    println!("CHECK after a firmware update nothing is approved without a check and the records");

    let first = tpm.commands;
    reapprove(tpm, drbg, &old, &[None; 4], &u, None).expect("a new approval");
    let total = tpm.commands - first;
    for cut in 0..total {
        tpm.cut = Some(tpm.commands + cut);
        let out = reapprove(tpm, drbg, &old, &[None; 4], &u, None);
        assert_eq!(refused(out), Error::Tpm(Fault::Unavailable), "cut {cut}");
        tpm.power_cut(codec::Startup::Clear);
    }
    let kept = reapprove(tpm, drbg, &old, &[None; 4], &u, None).expect("a new approval");
    let new = kept.slots();
    assert_eq!((new[1], new[3]), (old[1], old[3]), "the same sealed object");
    assert!(*recover(&new, rk).expect("the recovery key") == *u);
    let chosen = select(&old, &new, 9, 0).expect("two complete sets");
    assert_eq!(chosen.side, Side::B);
    // Until the first sign-in the old set opens when the firmware goes back.
    start(tpm, 0, false);
    assert_eq!(unlock(tpm, &new, SECRET).err(), Some(Error::NotApproved));
    unlock(tpm, &old, SECRET).expect("the earlier firmware");
    start(tpm, 1, false);
    assert!(*unlock(tpm, &new, SECRET).expect("the same password") == *u);
    start(tpm, 0, false);
    assert_eq!(unlock(tpm, &old, SECRET).err(), Some(Error::NotApproved));
    println!("CHECK {total} power cuts, and the same password opens after a firmware update");

    // A second update before the first sign-in, and the password is forgotten as well.
    tpm.checked = Some(start(tpm, 2, true));
    let between = reapprove(tpm, drbg, &new, &old, &u, None).expect("a new approval");
    tpm.checked = Some(start(tpm, 3, true));
    let out = reapprove(tpm, drbg, &between.slots(), &new, &u, None);
    assert_eq!(
        refused(out),
        Error::NotApproved,
        "a bound above the counter"
    );
    let last =
        reapprove(tpm, drbg, &new, &between.slots(), &u, Some(NEW)).expect("from the older side");
    // Without a password the next try would bring back the one that `last` replaced.
    let out = reapprove(tpm, drbg, &new, &last.slots(), &u, None);
    assert_eq!(refused(out), Error::NeedsPassword);
    start(tpm, 3, false);
    assert!(*unlock(tpm, &last.slots(), NEW).expect("the new password") == *u);
    let out = unlock(tpm, &last.slots(), SECRET);
    assert_eq!(out.err(), Some(Error::WrongSecret));
    // The limit that the ADR names: a copy of the disk from between both.
    start(tpm, 2, false);
    unlock(tpm, &between.slots(), SECRET).expect("a known limit");
    tpm.forget_tries();
    start(tpm, 0, false);
    println!("CHECK a second update and a forgotten password start from the older side");
}

/// The disk of an account in a computer with another TPM, with only the recovery key left.
fn moved(
    old_tpm: &mut Swtpm,
    drbg: &mut Drbg,
    rk: &RecoveryKey,
    set: &Set,
    dir: &Path,
    other: &dyn Fn(&Path) -> Swtpm,
) {
    let old = set.slots();
    let state = |set: &Set| State::decode(set.slots()[0].unwrap()).unwrap();
    let start = |tpm: &mut Swtpm, recovery: bool| {
        (tpm.recovery, tpm.checked) = (recovery, None);
        tpm.rest_and_cut();
        let mut pcrs = [0; 64];
        tpm.run(Op::Pcrs, &[], &mut pcrs).unwrap();
        tpm.checked = Some(pcrs[..32].try_into().unwrap());
    };
    let refused = |out: Result<Set, Error>| out.err().expect("nothing adopted");
    let gone = |tpm: &mut Swtpm, number: u32| {
        let owner_auth = codec::Password::new(&[]).unwrap();
        let index = codec::NvIndex::new(EPOCH_FIRST + number).unwrap();
        tpm.plain(codec::Request::NvUndefineSpace { index, owner_auth });
    };
    let u = recover(&old, rk).expect("the recovery key");

    // Its own TPM, where the counter says whether the disk is an old copy.
    start(old_tpm, true);
    let before = old_tpm.signs;
    let out = adopt(old_tpm, drbg, &old, &u, NEW, &[]);
    assert_eq!(refused(out), Error::NotApproved);
    assert_eq!(old_tpm.signs, before);
    // A record that names another counter does not get past that.
    let mut record = [0; RECORD_MAX];
    let length = State {
        epoch_name: [0x0B; 34],
        ..State::decode(old[0].unwrap()).unwrap()
    }
    .encode(&mut record);
    let altered = [Some(&record[..length]), old[1], old[2], old[3]];
    assert!(recover(&altered, rk).is_err());
    // A trust state that no TPM here can verify is not signed again, and a mixed set is not
    // made whole.
    let mut state_of_old = State::decode(old[0].unwrap()).unwrap();
    state_of_old.mark.tss_seq = 1;
    let length = state_of_old.encode(&mut record);
    let altered = [Some(&record[..length]), old[1], old[2], old[3]];
    let mixed = [old[0], old[1], old[3], old[3]];
    for slots in [altered, mixed] {
        let out = adopt(old_tpm, drbg, &slots, &u, NEW, &[]);
        assert_eq!(refused(out), Error::Records(O2Error::Format));
    }
    start(old_tpm, false);
    println!("CHECK the same TPM does not take its own account as a new one");

    std::fs::create_dir(dir.join("other")).expect("an empty directory");
    let mut new_tpm = other(&dir.join("other"));
    let tpm = &mut new_tpm;
    start(tpm, false);
    assert!(unlock(tpm, &old, SECRET).is_err(), "only the disk is here");
    assert_eq!(
        refused(adopt(tpm, drbg, &old, &u, NEW, &[])),
        Error::NotApproved
    );
    // Somebody on another disk uses the first number.
    let name = Name::new(b"Bea").unwrap();
    let account = Account {
        number: 77,
        name,
        taken: &[],
    };
    let (theirs, their_u) = enrol(tpm, drbg, &account, OTHER, (1, rk)).expect("enrolment");
    unlock(tpm, &theirs.slots(), OTHER).expect("their sign-in");
    // Without the check of the loader nothing is signed.
    start(tpm, true);
    for checked in [None, Some([0xA5; 32])] {
        tpm.checked = checked;
        let before = tpm.signs;
        let out = adopt(tpm, drbg, &old, &u, NEW, &[]);
        assert_eq!(refused(out), Error::Tpm(Fault::Unavailable));
        assert_eq!(tpm.signs, before);
        gone(tpm, 1);
    }
    println!("CHECK another TPM takes no account in an ordinary start or without a check");

    start(tpm, true);
    let first = tpm.commands;
    let tried = adopt(tpm, drbg, &old, &u, NEW, &[]).expect("another TPM");
    let total = tpm.commands - first;
    assert_eq!(state(&tried).epoch_index, EPOCH_FIRST + 1);
    gone(tpm, 1);
    let mut left = 0;
    for cut in 0..total {
        tpm.cut = Some(tpm.commands + cut);
        let out = adopt(tpm, drbg, &old, &u, NEW, &[]);
        assert_eq!(refused(out), Error::Tpm(Fault::Unavailable), "cut {cut}");
        start(tpm, true);
        // A cut after the counter was made costs one number.
        let mut reply = [0; Op::EpochRead.reply_len()];
        if tpm.run(Op::EpochRead, &[1], &mut reply) != Err(Fault::Refused(0x18B)) {
            left += 1;
            gone(tpm, 1);
        }
    }
    assert!((1..total).contains(&left));
    // Someone on the connection says that the counter of the other disk is not there.
    tpm.change = Some(Box::new(|command, answer| {
        if command[6..14] == [0, 0, 1, 0x69, 1, 0, 0xB3, 0x20] {
            *answer = vec![0x80, 1, 0, 0, 0, 10, 0, 0, 1, 0x8B];
        }
    }));
    let before = tpm.signs;
    let out = adopt(tpm, drbg, &old, &u, NEW, &[]);
    assert!(matches!(refused(out), Error::Tpm(_)));
    assert_eq!(tpm.signs, before);
    tpm.change = None;
    // Nor does a service that asks for that number itself remove it.
    tpm.run(Op::DefineEpoch, &[&[9; 32][..], &[0]].concat(), &mut [])
        .expect_err("a number in use");
    let mut reply = [0; Op::EpochRead.reply_len()];
    tpm.run(Op::EpochRead, &[0], &mut reply).expect("it stays");
    assert_eq!(reply[8..], state(&theirs).epoch_name);
    // An index that was made and never written can be of an enrolment on another disk too.
    tpm.run(Op::DefineEpoch, &[&[9; 32][..], &[1]].concat(), &mut [])
        .expect("an index that nobody writes");
    let past = adopt(tpm, drbg, &old, &u, NEW, &[]).expect("past that one");
    assert_eq!(state(&past).epoch_index, EPOCH_FIRST + 2);
    gone(tpm, 1);
    gone(tpm, 2);
    // All eight in use: nothing is made or removed.
    let mut sets = Vec::new();
    for number in 1..8 {
        let set = adopt(tpm, drbg, &old, &u, NEW, &[]).expect("a free number");
        assert_eq!(state(&set).epoch_index, EPOCH_FIRST + number);
        sets.push(set);
    }
    let before = tpm.signs;
    assert_eq!(refused(adopt(tpm, drbg, &old, &u, NEW, &[])), Error::Full);
    assert_eq!(tpm.signs, before);
    for number in 2..8 {
        gone(tpm, number);
    }
    println!("CHECK {total} power cuts, {left} of them cost a number, and eight are full");

    let kept = &sets[0];
    let new = kept.slots();
    assert_eq!(new[3], old[3], "the same recovery record");
    assert!(*recover(&new, rk).expect("the same recovery key") == *u);
    let (was, is) = (state(set), state(kept));
    assert_eq!((is.account, is.rk_id), (was.account, was.rk_id));
    assert!(is.name == was.name && is.pak_name != was.pak_name);
    assert_eq!(
        select(&old, &new, was.account, 0).expect("both").side,
        Side::B
    );
    assert!(unlock(tpm, &new, NEW).is_err(), "not in a recovery start");
    start(tpm, false);
    let guess = unlock(tpm, &new, SECRET);
    assert_eq!(guess.err(), Some(Error::WrongSecret), "the old password");
    assert!(*unlock(tpm, &new, NEW).expect("the new password") == *u);
    assert!(unlock(tpm, &old, SECRET).is_err());
    assert!(*unlock(tpm, &theirs.slots(), OTHER).expect("the other disk") == *their_u);
    // From now on it is an ordinary account of this TPM.
    start(tpm, true);
    let out = adopt(tpm, drbg, &new, &u, NEW, &[]);
    assert_eq!(refused(out), Error::NotApproved);
    renew(tpm, drbg, &new, &u, SECRET).expect("a forgotten password");
    // The limit that the ADR names: the old computer still opens its own copy of the disk.
    assert!(*unlock(old_tpm, &old, SECRET).expect("a known limit") == *u);
    // Another one: who has the recovery key gets the old copy back in the old TPM by this detour.
    start(old_tpm, true);
    let back = adopt(old_tpm, drbg, &new, &u, NEW, &[]).expect("a known limit");
    start(old_tpm, false);
    assert!(*unlock(old_tpm, &back.slots(), NEW).expect("a known limit") == *u);
    println!("CHECK the account opens in another TPM with a new password, files stay readable");
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (binary, dir) = (
        args.next().expect("swtpm binary"),
        args.next().expect("state dir"),
    );
    let mut tpm = Swtpm::start(&binary, Path::new(&dir));
    let kind = args.next().map(|word| match &*word {
        "keyed" => codec::EkKind::P384,
        "sha256" => codec::EkKind::P384Sha256,
        "rsa" => codec::EkKind::Rsa2048,
        _ => panic!("keyed, sha256 or rsa"),
    });
    let keyed = kind.is_some();
    if keyed {
        tpm.enrolled(kind.expect("keyed"));
    }
    let mut drbg = Drbg::from_entropy(b"public TEST entropy, never a product seed");
    let rk = RecoveryKey::generate(&mut drbg);
    let mut add = |tpm: &mut Swtpm, number: u64, secret: &[u8], taken: &[u32]| {
        let name = Name::new(b"Ada").unwrap();
        let account = Account {
            number,
            name,
            taken,
        };
        enrol(tpm, &mut drbg, &account, secret, (1, &rk))
    };
    let epoch = |tpm: &mut Swtpm| {
        let mut reply = [0; Op::EpochRead.reply_len()];
        tpm.run(Op::EpochRead, &[0], &mut reply).expect("epoch");
        u64::from_le_bytes(reply[..8].try_into().unwrap())
    };
    let mut enrolment = |tpm: &mut Swtpm| add(tpm, ACCOUNT, SECRET, &[]);

    // A power cut at every command of an enrolment: the next one still works.
    let start = tpm.commands;
    enrolment(&mut tpm).expect("enrolment");
    let total = tpm.commands - start;
    for cut in 0..total {
        tpm.cut = Some(tpm.commands + cut);
        let cut_off = enrolment(&mut tpm).err();
        assert_eq!(cut_off, Some(Error::Tpm(Fault::Unavailable)), "cut {cut}");
        tpm.power_cut(codec::Startup::Clear);
    }
    // An enrolment uses no key with dictionary attack protection.
    assert_eq!(tpm.limits()[0], 0);
    println!("CHECK an enrolment after each of {total} power cuts, none of them counted");

    let (set, u) = enrolment(&mut tpm).expect("enrolment");
    let selected = select(&set.slots(), &[None; 4], ACCOUNT, 0).expect("a complete set");
    assert_eq!((selected.side, selected.pending), (Side::A, Pending::None));
    assert!(*unlock(&mut tpm, &set.slots(), SECRET).expect("unlock") == *u);
    tpm.rest_and_cut();
    assert!(*unlock(&mut tpm, &set.slots(), SECRET).expect("unlock") == *u);
    println!("CHECK the same key before and after a restart");
    let rcv = set.slots()[3].unwrap();
    assert!(*recovery::open(rcv, ACCOUNT, &rk).expect("recovery") == *u);
    println!("CHECK the recovery key opens the same key without the TPM");

    let refused =
        |out: Result<_, Error>| out.map(|_: auth_core::protector::Secret| ()).unwrap_err();
    assert_eq!(
        refused(unlock(&mut tpm, &set.slots(), b"wrong")),
        Error::WrongSecret
    );
    assert_eq!(
        refused(unlock(&mut tpm, &set.slots(), b"")),
        Error::Records(O2Error::EmptySecret)
    );
    assert!(*unlock(&mut tpm, &set.slots(), SECRET).expect("unlock") == *u);
    println!("CHECK a wrong and an empty secret are refused, and nothing stays loaded");

    assert_eq!(
        refused(unlock(&mut Stuck(&mut tpm), &set.slots(), SECRET)),
        Error::Tpm(Fault::Unavailable)
    );
    println!("CHECK an increment that did not happen is refused with the right secret");

    tpm.extend_phase();
    assert_eq!(
        refused(unlock(&mut tpm, &set.slots(), SECRET)),
        Error::NotApproved
    );
    println!("CHECK another system state is refused with the right secret");

    // An update: its trial start, a start after the confirmation, and one after the
    // fallback to the release before it. The last two look the same to the TPM.
    let kept = epoch(&mut tpm);
    tpm.trial = true;
    tpm.rest_and_cut();
    assert!(*unlock(&mut tpm, &set.slots(), SECRET).expect("a trial start") == *u);
    assert_eq!(
        refused(unlock(&mut tpm, &set.slots(), b"wrong")),
        Error::WrongSecret
    );
    tpm.forget_tries();
    assert_eq!(enrolment(&mut tpm).err(), Some(Error::NotApproved));
    // The kernel confirms the trial, and the start goes on.
    tpm.seal_phase();
    assert!(*unlock(&mut tpm, &set.slots(), SECRET).expect("after the confirmation") == *u);
    assert_eq!(
        refused(unlock(&mut tpm, &set.slots(), b"wrong")),
        Error::WrongSecret
    );
    tpm.forget_tries();
    assert_eq!(enrolment(&mut tpm).err(), Some(Error::NotApproved));
    assert_eq!(epoch(&mut tpm), kept, "nothing was made in the trial start");
    println!("CHECK a trial start opens before and after its confirmation and makes no account");
    // A second extend, and the same one in an ordinary start.
    for trial in [true, false] {
        if !trial {
            tpm.trial = false;
            tpm.rest_and_cut();
            assert!(*unlock(&mut tpm, &set.slots(), SECRET).expect("an ordinary start") == *u);
        }
        tpm.seal_phase();
        assert_eq!(
            refused(unlock(&mut tpm, &set.slots(), SECRET)),
            Error::NotApproved
        );
    }
    println!("CHECK a second end of a trial, and one after an ordinary start, are refused");

    // The confirmation at every command of an unlock.
    tpm.trial = true;
    tpm.rest_and_cut();
    let start = tpm.commands;
    unlock(&mut tpm, &set.slots(), SECRET).expect("a trial start");
    let total = tpm.commands - start;
    // The restart after the wrong secret above counted too.
    tpm.forget_tries();
    // The commands that read the PCRs. A stored endorsement key is not flushed before them, but it
    // can take one more to find.
    let reading = match kind {
        Some(codec::EkKind::P384 | codec::EkKind::P384Sha256) => 4,
        Some(codec::EkKind::Rsa2048) => 3 + usize::from(tpm.occupied),
        None => 2,
    };
    for at in 0..total {
        tpm.rest_and_cut();
        tpm.confirm = Some(tpm.commands + at);
        let out = unlock(&mut tpm, &set.slots(), SECRET);
        assert_eq!(tpm.confirm, None, "at {at}");
        if at < reading {
            // What PCR 13 was is not known.
            assert_eq!(refused(out), Error::Tpm(Fault::Unavailable), "at {at}");
        } else {
            assert!(*out.unwrap_or_else(|error| panic!("at {at}: {error:?}")) == *u);
        }
        assert_eq!(tpm.limits()[0], 0, "at {at}");
        unlock(&mut tpm, &set.slots(), SECRET).expect("the rest of that start");
        // A wrong secret costs one try of the TPM, also when the refusal comes first.
        tpm.rest_and_cut();
        tpm.confirm = Some(tpm.commands + at);
        let out = refused(unlock(&mut tpm, &set.slots(), b"wrong"));
        let (error, tries) = if at < reading {
            (Error::Tpm(Fault::Unavailable), 0)
        } else {
            (Error::WrongSecret, 1)
        };
        assert_eq!((out, tpm.limits()[0]), (error, tries), "at {at}");
        tpm.confirm = None;
        tpm.rest_and_cut();
        tpm.forget_tries();
    }
    println!("CHECK a confirmation at each of {total} commands of an unlock");
    // PCR 13, epoch, unseal, epoch, epoch.
    for before in 0..5 {
        tpm.rest_and_cut();
        let out = unlock(&mut Between(&mut tpm, before), &set.slots(), SECRET);
        let opened = out.unwrap_or_else(|error| panic!("before {before}: {error:?}"));
        assert!(*opened == *u);
        assert_eq!(tpm.limits()[0], 0, "before {before}");
        if before < 3 {
            tpm.rest_and_cut();
            let out = unlock(&mut Between(&mut tpm, before), &set.slots(), b"wrong");
            assert_eq!(refused(out), Error::WrongSecret, "before {before}");
            assert_eq!(tpm.limits()[0], 1, "before {before}");
            tpm.rest_and_cut();
            tpm.forget_tries();
        }
    }
    println!("CHECK a confirmation between the operations of an unlock");
    tpm.trial = false;
    tpm.rest_and_cut();

    let mut record = [0; RECORD_MAX];
    let genuine = Approvals::decode(set.slots()[2].unwrap())
        .unwrap()
        .entries()[0];
    let forged = Approval {
        bound: epoch(&mut tpm) + 2,
        approved_policy: [0xA5; 32],
        mac: [0xA5; 32],
        ..genuine
    };
    let length = Approvals::new(&[genuine, forged])
        .unwrap()
        .encode(&mut record);
    let mut slots = set.slots();
    slots[2] = Some(&record[..length]);
    assert!(*unlock(&mut tpm, &slots, SECRET).expect("unlock") == *u);
    assert_eq!(epoch(&mut tpm), genuine.bound);
    println!("CHECK a forged approval does not move the counter");

    // The same with the policy digest that fits the running state: the TPM
    // sees this approval and refuses its signature.
    let mut reply = [0; Op::EpochRead.reply_len()];
    tpm.run(Op::EpochRead, &[0], &mut reply).expect("epoch");
    let mut pcrs = [0; Op::Pcrs.reply_len()];
    tpm.run(Op::Pcrs, &[], &mut pcrs).expect("pcrs");
    let (pcr7, pcr13) = (
        pcrs[..32].try_into().unwrap(),
        pcrs[32..].try_into().unwrap(),
    );
    let fitting = Approval {
        approved_policy: policy::approved(
            &pcr7,
            &pcr13,
            reply[8..].try_into().unwrap(),
            forged.bound,
        ),
        ..forged
    };
    let length = Approvals::new(&[genuine, fitting])
        .unwrap()
        .encode(&mut record);
    let mut slots = set.slots();
    slots[2] = Some(&record[..length]);
    // TPM_RC_SIGNATURE for parameter 2 of VerifySignature: no attempt is spent.
    assert_eq!(
        refused(unlock(&mut tpm, &slots, SECRET)),
        Error::Tpm(Fault::Refused(0x2DB))
    );
    assert_eq!(epoch(&mut tpm), genuine.bound);
    assert!(*unlock(&mut tpm, &set.slots(), SECRET).expect("unlock") == *u);
    println!("CHECK a forged approval that fits the state blocks the unlock and nothing else");

    let long = Blob::new(&[0xA5; 128]).unwrap();
    let state = State::decode(set.slots()[0].unwrap()).unwrap();
    let seal = Seal::decode(set.slots()[1].unwrap()).unwrap();
    let long_pak = State {
        pak_public: long,
        pak_name: policy::name(long.as_slice()),
        ..state
    };
    let long_blob = Seal {
        blob_public: long,
        ..seal
    };
    let long_eao = Seal {
        eao_public: long,
        ..seal
    };
    for (slot, area) in ["PAK", "sealed object", "EAO"].into_iter().enumerate() {
        let mut record = [0; RECORD_MAX];
        let length = match slot {
            0 => long_pak.encode(&mut record),
            1 => long_blob.encode(&mut record),
            _ => long_eao.encode(&mut record),
        };
        let mut slots = set.slots();
        slots[slot.min(1)] = Some(&record[..length]);
        assert_eq!(
            refused(unlock(&mut tpm, &slots, SECRET)),
            Error::Records(O2Error::Format),
            "{area}"
        );
    }
    println!("CHECK an over-long public area is a format error");

    let mut damaged = [0; RECORD_MAX];
    let seal = set.slots()[1].unwrap();
    damaged[..seal.len()].copy_from_slice(seal);
    damaged[200] ^= 1; // inside the private area of the sealed object
    let mut slots = set.slots();
    slots[1] = Some(&damaged[..seal.len()]);
    let error = refused(unlock(&mut tpm, &slots, SECRET));
    assert!(
        matches!(error, Error::TpmChanged | Error::Tpm(Fault::Refused(_))),
        "{error:?}"
    );
    println!("CHECK an altered record is refused: {error:?}");

    // A second enrolment replaces the counter, whose name covers the new EAO.
    let (second, _) = enrolment(&mut tpm).expect("second enrolment");
    assert_eq!(
        refused(unlock(&mut tpm, &set.slots(), SECRET)),
        Error::TpmChanged
    );
    unlock(&mut tpm, &second.slots(), SECRET).expect("unlock of the second set");
    println!("CHECK a replaced enrolment no longer opens");

    let mut drbg = Drbg::from_entropy(b"public TEST entropy of a swapped counter");
    let account = Account {
        number: 9,
        name: Name::new(b"Ada").unwrap(),
        taken: &[State::decode(second.slots()[0].unwrap())
            .unwrap()
            .epoch_index],
    };
    let error = enrol(
        &mut Swapped(&mut tpm),
        &mut drbg,
        &account,
        SECRET,
        (1, &rk),
    )
    .err();
    assert_eq!(error, Some(Error::TpmChanged));
    println!("CHECK a counter of someone else at the right number makes no account");

    if keyed {
        // Only the Name field of `NV_ReadPublic`, which the kernel puts into the approvals.
        tpm.change = Some(Box::new(|command, answer| {
            if command[6..10] == [0, 0, 1, 0x69] && answer.len() > 44 {
                *answer.last_mut().unwrap() ^= 1;
            }
        }));
        let error = enrol(&mut tpm, &mut drbg, &account, SECRET, (1, &rk)).err();
        assert_eq!(error, Some(Error::Tpm(Fault::Unavailable)));
        tpm.change = None;
        println!("CHECK a false Name of the counter gets no approval");
    }

    // D3 of issue 1832, with two accounts of their own on a TPM of their own.
    {
        let dir = Path::new(&dir).join("forgotten");
        std::fs::create_dir(&dir).expect("an empty directory");
        let mut tpm = Swtpm::start(&binary, &dir);
        if keyed {
            tpm.enrolled(kind.expect("keyed"));
        }
        let (set, _) = add(&mut tpm, ACCOUNT, SECRET, &[]).expect("enrolment");
        let taken = [State::decode(set.slots()[0].unwrap()).unwrap().epoch_index];
        let (other, u) = add(&mut tpm, 8, b"another TEST passphrase", &taken).expect("another");
        unlock(&mut tpm, &set.slots(), SECRET).expect("unlock");
        let mut drbg = Drbg::from_entropy(b"other public TEST entropy, never a product seed");
        forgotten(&mut tpm, &mut drbg, &rk, &set, (&other, &u));
        let index = |set: &Set| State::decode(set.slots()[0].unwrap()).unwrap().epoch_index;
        let (set, _) = add(&mut tpm, 9, SECRET, &[index(&set), index(&other)]).expect("a third");
        updated(&mut tpm, &mut drbg, &rk, &set);
        let used = [index(&set), index(&other)];
        let (set, _) = add(&mut tpm, 10, SECRET, &used).expect("another");
        let other = |dir: &Path| {
            let mut tpm = Swtpm::start(&binary, dir);
            if let Some(kind) = kind {
                tpm.enrolled(kind);
            }
            tpm
        };
        moved(&mut tpm, &mut drbg, &rk, &set, &dir, &other);
        std::fs::create_dir(dir.join("room")).expect("an empty directory");
        room::room(&mut drbg, &rk, &set, other(&dir.join("room")));
        if kind == Some(codec::EkKind::Rsa2048) {
            tpm.removed();
        }
    }

    // Issue 1741: every account has its own counter.
    let index = |set: &Set| State::decode(set.slots()[0].unwrap()).unwrap().epoch_index;
    let mut taken = vec![index(&second)];
    let other = b"another TEST passphrase";
    let start = tpm.commands;
    let (guest, guest_u) = add(&mut tpm, 8, other, &taken).expect("another account");
    let total = tpm.commands - start;
    assert_ne!(index(&guest), taken[0]);
    tpm.rest_and_cut();
    tpm.forget_tries();
    for cut in 0..total {
        tpm.cut = Some(tpm.commands + cut);
        let cut_off = add(&mut tpm, 8, other, &taken).err();
        assert_eq!(cut_off, Some(Error::Tpm(Fault::Unavailable)), "cut {cut}");
        tpm.power_cut(codec::Startup::Clear);
        unlock(&mut tpm, &second.slots(), SECRET).expect("the first account");
        tpm.rest_and_cut();
    }
    assert_eq!(tpm.limits()[0], 0);
    println!("CHECK {total} power cuts while an account is added leave the first one able to open");
    // The last of those enrolments replaced the index of `guest`, which no
    // stored set named.
    assert_eq!(
        refused(unlock(&mut tpm, &guest.slots(), other)),
        Error::TpmChanged
    );
    let (guest, new_u) = add(&mut tpm, 8, other, &taken).expect("another account");
    assert!(*new_u != *guest_u);
    taken.push(index(&guest));
    assert!(*unlock(&mut tpm, &guest.slots(), other).expect("unlock") == *new_u);
    for (set, secret) in [(&second, &other[..]), (&guest, SECRET)] {
        assert_eq!(
            refused(unlock(&mut tpm, &set.slots(), secret)),
            Error::WrongSecret
        );
    }
    println!("CHECK two accounts open with their own secret and not with the other one");
    for number in 9..15 {
        let (set, _) = add(&mut tpm, number, other, &taken).expect("up to eight accounts");
        assert!(!taken.contains(&index(&set)));
        taken.push(index(&set));
    }
    let before = tpm.commands;
    assert_eq!(add(&mut tpm, 15, other, &taken).err(), Some(Error::Full));
    assert_eq!(tpm.commands, before);
    unlock(&mut tpm, &second.slots(), SECRET).expect("the first account");
    unlock(&mut tpm, &guest.slots(), other).expect("the second account");
    println!("CHECK eight accounts have their own counter, and a ninth is refused");

    // Issue 1675: more stops than the TPM allows failed attempts, each straight
    // after an unlock with the right secret.
    let allowed = tpm.limits()[1];
    type StopKind = fn(&mut Swtpm);
    let stops: [(&str, StopKind); 3] = [
        ("power cuts or automatic resets", Swtpm::rest_and_cut),
        ("power-offs or restarts", Swtpm::power_off),
        ("suspends", Swtpm::suspend),
    ];
    for (name, stop) in stops {
        tpm.forget_tries();
        for round in 0..=allowed {
            unlock(&mut tpm, &second.slots(), SECRET).expect(name);
            stop(&mut tpm);
            assert_eq!(tpm.limits()[0], 0, "{name}, round {round}");
        }
        unlock(&mut tpm, &second.slots(), SECRET).expect(name);
        println!(
            "CHECK the right secret opens after {} {name}, {allowed} attempts allowed",
            allowed + 1
        );
    }

    // No command after a wrong secret, so the stop counts as well. After the
    // right one it is sent again.
    let cut: StopKind = |tpm| tpm.power_cut(codec::Startup::Clear);
    for (name, stop) in [
        ("rest", Swtpm::rest_and_cut as StopKind),
        ("cut", cut),
        stops[1],
    ] {
        for (right_after, tries) in [(false, 2), (true, if name == "cut" { 2 } else { 1 })] {
            tpm.forget_tries();
            assert_eq!(
                refused(unlock(&mut tpm, &second.slots(), b"wrong")),
                Error::WrongSecret
            );
            if right_after {
                unlock(&mut tpm, &second.slots(), SECRET).expect(name);
            }
            stop(&mut tpm);
            assert_eq!(tpm.limits()[0], tries, "{name}, then right: {right_after}");
        }
    }
    println!(
        "CHECK a wrong secret and the stop after it count, and after the right one only the wrong"
    );

    // Control: the same cuts without the command lock the right secret out.
    tpm.forget_tries();
    let mut cuts = 0;
    let lockout = loop {
        match unlock(&mut tpm, &second.slots(), SECRET) {
            Ok(_) if cuts <= allowed => cuts += 1,
            other => break refused(other),
        }
        tpm.power_cut(codec::Startup::Clear);
    };
    assert_eq!((lockout, cuts), (Error::Lockout, allowed));
    println!("CHECK control: without the command {cuts} power cuts lock the right secret out");
    tpm.forget_tries();

    let mut tries = 0;
    let lockout = loop {
        match refused(unlock(&mut tpm, &second.slots(), b"guess")) {
            Error::WrongSecret if tries < 100 => tries += 1,
            other => break other,
        }
    };
    assert_eq!(lockout, Error::Lockout);
    assert_eq!(
        refused(unlock(&mut tpm, &second.slots(), SECRET)),
        Error::Lockout
    );
    println!("CHECK the TPM locks out after {tries} wrong secrets, also for the right one");
    let mut seconds = [0; Op::Interval.reply_len()];
    let told = tpm.run(Op::Interval, &[], &mut seconds);
    let seconds = u32::from_le_bytes(seconds);
    assert_eq!((told, seconds), (Ok(()), tpm.limits()[2]));
    assert_ne!(seconds, 0);
    println!("CHECK a TPM that is locked out tells the {seconds} seconds of one attempt");
    if keyed {
        tpm.forget_tries();
        meddle(&mut tpm, &guest, other, &new_u);
    }
    if let Some(kind) = kind {
        let dir = Path::new(&dir).join("keys");
        std::fs::create_dir(&dir).expect("a second state dir");
        drop(tpm);
        let mut tpm = Swtpm::start(&binary, &dir);
        tpm.enrolled(kind);
        keys::run(&mut tpm);
    }
    println!("SIGNIN:PASS");
}

/// Someone on the connection to the TPM changes one byte of one answer to an unlock. That
/// can stop it. It cannot open with another key.
fn meddle(tpm: &mut Swtpm, set: &Set, secret: &[u8], right: &[u8; 32]) {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    let sizes = Rc::new(RefCell::new(Vec::new()));
    let seen = sizes.clone();
    tpm.change = Some(Box::new(move |_, answer| {
        seen.borrow_mut().push(answer.len())
    }));
    unlock(tpm, &set.slots(), secret).expect("unlock");
    let (mut total, mut harmless) = (0, 0);
    for (target, size) in sizes.take().into_iter().enumerate() {
        // The size field and the response code belong to the transport.
        for byte in (10..size).step_by(7) {
            let at = Cell::new(0);
            tpm.change = Some(Box::new(move |_, answer| {
                if at.replace(at.get() + 1) == target {
                    // After a refusal it can be a shorter one.
                    let last = answer.len() - 1;
                    answer[byte.min(last)] ^= 1;
                }
            }));
            total += 1;
            if let Ok(opened) = unlock(tpm, &set.slots(), secret) {
                assert!(*opened == *right, "answer {target}, byte {byte}");
                harmless += 1;
            }
            tpm.change = None;
            // The change can hide a handle from the kernel, which then gives the TPM up.
            tpm.power_cut(codec::Startup::Clear);
            tpm.forget_tries();
        }
    }
    println!(
        "CHECK {total} changed answers never open with another key, {harmless} change nothing"
    );
}
