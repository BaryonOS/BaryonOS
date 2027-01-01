//! Security keys beside the password of an account, on a simulated TPM. The keys are random
//! answers: no device takes part.
use crate::swtpm::Swtpm;
use crate::{ACCOUNT, NEW, SECRET};
use auth_core::protector::keys::{
    change, finish, reapprove, release, replace, settle, Fresh, Password, Released, Ring,
};
use auth_core::protector::{
    enrol, recover, renew, unlock, Account, Derive, Error, Fault, Secret, Set, Tpm,
};
use auth_core::Name;
use keyring_core::o2::keys::{a_hash, open_slot, opened, unwrap, wrap, Keys, Slot, SLOTS};
use keyring_core::o2::records::{Approvals, Blob, State};
use keyring_core::o2::rk::RecoveryKey;
use keyring_core::o2::{policy, O2Error};
use keyring_core::Drbg;
use nieuw_os_tpm_crb::codec::{self, ObjectHandle, Password as Auth, Request, MAX_COMMAND};
use nieuw_os_tpm_crb::o2::Op;

struct Key {
    number: u8,
    answer: [u8; 32],
    slot: Slot,
}
fn random<const N: usize>(drbg: &mut Drbg) -> [u8; N] {
    let mut bytes = core::array::from_fn(|at| at as u8);
    drbg.fill(&mut bytes);
    bytes
}
fn key(drbg: &mut Drbg, number: u8, u: &[u8; 32]) -> Key {
    let (id, answer) = (random::<48>(drbg), random(drbg));
    let slot = Slot {
        credential: Blob::new(&id).unwrap(),
        point: random(drbg),
        salt: random(drbg),
        name: Name::new(b"spare").unwrap(),
        opened: opened(u, ACCOUNT, number, &id),
        inner: wrap(&answer, ACCOUNT, number, &id, u, drbg),
    };
    Key {
        number,
        answer,
        slot,
    }
}

/// A complete opening with a key: what it gives, or why not.
fn open(tpm: &mut Swtpm, set: &Set, keys: &Keys, key: &Key) -> Result<Secret, Error> {
    let released = release(tpm, &set.slots(), keys)?;
    let number = key.number;
    let sealed = &keys.slots[usize::from(number)];
    let slot = open_slot(sealed, &released.t, &keys.share, ACCOUNT, number)?;
    let slot = slot.ok_or(Error::NotApproved)?;
    let id = slot.credential.as_slice();
    let u = unwrap(&slot.inner, &key.answer, ACCOUNT, number, id)?;
    finish(tpm, &set.slots(), &released, &u)?;
    Ok(u)
}
fn why<T>(out: Result<T, Error>) -> Error {
    out.map(drop).expect_err("refused")
}
fn refused<T>(out: Result<T, Error>) {
    let error = why(out);
    let by_the_tpm = matches!(error, Error::NotApproved | Error::Tpm(Fault::Refused(_)));
    assert!(by_the_tpm, "{error:?}");
}
fn ring(held: [Option<&Key>; SLOTS]) -> [Option<&Slot>; SLOTS] {
    held.map(|key| key.map(|key| &key.slot))
}

pub fn run(tpm: &mut Swtpm) {
    let drbg = &mut Drbg::from_entropy(b"public TEST entropy, never a product seed");
    let paper = RecoveryKey::generate(drbg);
    let account = Account {
        number: ACCOUNT,
        name: Name::new(b"Ada").unwrap(),
        taken: &[],
    };
    let (plain, _) = enrol(tpm, drbg, &account, SECRET, (1, &paper)).expect("enrolment");
    let u = unlock(tpm, &plain.slots(), SECRET).expect("unlock");
    let (lost, spare) = (key(drbg, 0, &u), key(drbg, 1, &u));

    // Two keys beside the password, after a power cut at every command.
    let fresh = Fresh::new(drbg, ACCOUNT, ring([Some(&lost), Some(&spare), None, None]));
    let first = |tpm: &mut Swtpm, drbg: &mut Drbg| {
        let slots = plain.slots();
        change(
            tpm,
            drbg,
            &slots,
            &u,
            false,
            Password::Kept,
            Ring::New(&fresh),
        )
    };
    let start = tpm.commands;
    first(tpm, drbg).expect("first keys");
    let total = tpm.commands - start;
    for cut in 0..total {
        tpm.cut = Some(tpm.commands + cut);
        let error = why(first(tpm, drbg));
        assert_eq!(error, Error::Tpm(Fault::Unavailable), "cut {cut}");
        tpm.power_cut(codec::Startup::Clear);
    }
    unlock(tpm, &plain.slots(), SECRET).expect("nothing was stored");
    println!("CHECK {total} power cuts while keys are added leave the old set open");

    let (two, two_keys) = first(tpm, drbg).expect("first keys");
    let two_keys = two_keys.expect("keys");
    // Stored, but the counter did not move yet: old and new open.
    let state = |set: &Set| State::decode(set.slots()[0].unwrap()).unwrap();
    assert_eq!(state(&two).generation, state(&plain).generation);
    unlock(tpm, &plain.slots(), SECRET).expect("the old set");
    let start = tpm.commands;
    settle(tpm, &two, &u).expect("settled");
    let total = tpm.commands - start;
    refused(unlock(tpm, &plain.slots(), SECRET));
    for key in [&lost, &spare] {
        assert!(*open(tpm, &two, &two_keys, key).expect("a key") == *u);
    }
    assert!(*unlock(tpm, &two.slots(), SECRET).expect("the password") == *u);
    println!("CHECK both keys and the password open the same account");

    // The share asks for a policy and for nothing else.
    bare(tpm, &two_keys);
    // No signature of the password fits the share, and no old one fits another share.
    let approvals = Approvals::decode(two.slots()[2].unwrap()).unwrap();
    let mut forged = two_keys;
    forged.macs[0] = approvals.entries()[0].mac;
    refused(release(tpm, &two.slots(), &forged));
    let mut renamed = two_keys;
    renamed.share = random(drbg);
    refused(release(tpm, &two.slots(), &renamed));
    println!("CHECK the share opens with its own approval only");

    // The phases of a start.
    tpm.trial = true;
    tpm.rest_and_cut();
    open(tpm, &two, &two_keys, &spare).expect("a trial start");
    let in_trial = change(
        tpm,
        drbg,
        &two.slots(),
        &u,
        false,
        Password::New(NEW),
        Ring::None,
    );
    assert_eq!(why(in_trial), Error::NotApproved);
    tpm.seal_phase();
    open(tpm, &two, &two_keys, &spare).expect("after the confirmation");
    tpm.trial = false;
    tpm.recovery = true;
    tpm.rest_and_cut();
    assert_eq!(
        why(release(tpm, &two.slots(), &two_keys)),
        Error::NotApproved
    );
    let in_recovery = change(
        tpm,
        drbg,
        &two.slots(),
        &u,
        false,
        Password::New(NEW),
        Ring::None,
    );
    assert_eq!(why(in_recovery), Error::NotApproved);
    tpm.recovery = false;
    tpm.rest_and_cut();
    tpm.change_pcr7();
    assert_eq!(
        why(release(tpm, &two.slots(), &two_keys)),
        Error::NotApproved
    );
    stored_approval(tpm, &two, &two_keys);
    tpm.rest_and_cut();
    println!("CHECK the TPM verifies the stored approval of the share when PCR 7 is another");
    println!("CHECK a key opens in every approved start, and only an ordinary one changes keys");

    // `Change` takes neither another account secret nor a share that was not approved.
    let other = Secret::new(random(drbg));
    let foreign = change(
        tpm,
        drbg,
        &two.slots(),
        &other,
        false,
        Password::New(NEW),
        Ring::None,
    );
    assert_eq!(why(foreign), Error::NotApproved);
    let signs = tpm.signs;
    for wrong in [&forged, &renamed] {
        let kept = change(
            tpm,
            drbg,
            &two.slots(),
            &u,
            false,
            Password::New(NEW),
            Ring::Kept(wrong),
        );
        assert_eq!(why(kept), Error::NotApproved);
    }
    assert_eq!(tpm.signs - signs, 2, "only the proof of the PAK, each time");
    println!("CHECK nothing is signed for a share that the TPM did not approve before");

    // A new password, and the keys stay. Each time a power cut at another command of the step
    // that ends the old one.
    let (mut next, mut next_keys) = (two, two_keys);
    let (mut old, mut new) = (NEW, SECRET);
    for cut in 0..=total {
        (old, new) = (new, old);
        let ring = Ring::Kept(&next_keys);
        let made = change(
            tpm,
            drbg,
            &next.slots(),
            &u,
            false,
            Password::New(new),
            ring,
        );
        let (set, keys) = made.expect("a new password");
        let keys = keys.expect("keys");
        assert_eq!(keys.slots, next_keys.slots);
        tpm.cut = Some(tpm.commands + cut);
        assert_eq!(settle(tpm, &set, &u).is_ok(), cut == total);
        tpm.power_cut(codec::Startup::Clear);
        // The new set is stored, so it opens, and an opening finishes what the cut left.
        if cut % 2 == 0 {
            open(tpm, &set, &keys, &spare).expect("the spare");
        } else {
            unlock(tpm, &set.slots(), new).expect("the new password");
        }
        refused(unlock(tpm, &next.slots(), old));
        refused(release(tpm, &next.slots(), &next_keys));
        // A cut straight after a password counts as an attempt, as at every sign-in.
        tpm.forget_tries();
        (next, next_keys) = (set, keys);
    }
    assert_eq!(why(unlock(tpm, &next.slots(), old)), Error::WrongSecret);
    tpm.forget_tries();
    println!("CHECK a new password keeps the keys and ends the old one, after {total} power cuts");

    // The first key is lost. The spare is not asked for anything.
    let fresh = Fresh::new(drbg, ACCOUNT, ring([None, Some(&spare), None, None]));
    let slots = next.slots();
    let (one, one_keys) = change(
        tpm,
        drbg,
        &slots,
        &u,
        false,
        Password::None,
        Ring::New(&fresh),
    )
    .expect("a key ends");
    let one_keys = one_keys.expect("keys");
    settle(tpm, &one, &u).expect("settled");
    assert!(*open(tpm, &one, &one_keys, &spare).expect("the spare") == *u);
    assert_eq!(why(open(tpm, &one, &one_keys, &lost)), Error::NotApproved);
    refused(release(tpm, &next.slots(), &next_keys));
    // Without a password the last key stays: the paper key alone is no way in.
    let empty = Fresh::new(drbg, ACCOUNT, [None; SLOTS]);
    let (slots, commands) = (one.slots(), tpm.commands);
    for (password, ring) in [
        (Password::Kept, Ring::None),
        (Password::Kept, Ring::New(&empty)),
        (Password::None, Ring::None),
        (Password::None, Ring::New(&empty)),
    ] {
        let bare = change(tpm, drbg, &slots, &u, true, password, ring);
        assert_eq!(why(bare), Error::Records(O2Error::Format));
    }
    let bare = change(
        tpm,
        drbg,
        &slots,
        &u,
        false,
        Password::Kept,
        Ring::New(&empty),
    );
    assert_eq!(why(bare), Error::Records(O2Error::Format));
    assert_eq!(tpm.commands, commands);
    for secret in [SECRET, NEW] {
        assert_eq!(why(unlock(tpm, &one.slots(), secret)), Error::WrongSecret);
    }
    tpm.forget_tries();
    // The old share and slots, with the newest signatures.
    let old_with = |macs| Keys { macs, ..next_keys };
    refused(release(tpm, &one.slots(), &old_with(one_keys.macs)));
    println!("CHECK an ended key and a removed password open nothing, the spare still does");

    // Wrong passwords lock the TPM, and the key still opens.
    while why(unlock(tpm, &one.slots(), NEW)) != Error::Lockout {}
    open(tpm, &one, &one_keys, &spare).expect("the spare during a lockout");
    tpm.forget_tries();
    println!("CHECK a key opens while wrong passwords have locked the TPM");

    // Both keys are gone: the paper key gives a password, and no old share comes back, also
    // not with the signatures of the first key after that.
    tpm.recovery = true;
    tpm.rest_and_cut();
    let found = recover(&one.slots(), &paper).expect("the paper key");
    let renewed = renew(tpm, drbg, &one.slots(), &found, SECRET).expect("renewed");
    tpm.recovery = false;
    tpm.rest_and_cut();
    unlock(tpm, &renewed.slots(), SECRET).expect("the new password");
    refused(release(tpm, &renewed.slots(), &one_keys));
    let again = key(drbg, 0, &u);
    let fresh = Fresh::new(drbg, ACCOUNT, ring([Some(&again), None, None, None]));
    let slots = renewed.slots();
    let (last, last_keys) = change(
        tpm,
        drbg,
        &slots,
        &u,
        false,
        Password::Kept,
        Ring::New(&fresh),
    )
    .expect("a first key");
    let last_keys = last_keys.expect("keys");
    settle(tpm, &last, &u).expect("settled");
    open(tpm, &last, &last_keys, &again).expect("the new key");
    for old in [&one_keys, &next_keys] {
        let macs = last_keys.macs;
        refused(release(tpm, &last.slots(), &Keys { macs, ..*old }));
    }
    println!("CHECK after a recovery no share of before opens, also with new signatures");

    // The last key goes, and the password stays.
    let slots = last.slots();
    let (none, no_keys) =
        change(tpm, drbg, &slots, &u, false, Password::Kept, Ring::None).expect("no keys");
    assert!(no_keys.is_none());
    settle(tpm, &none, &u).expect("settled");
    unlock(tpm, &none.slots(), SECRET).expect("the password");
    refused(release(tpm, &none.slots(), &last_keys));
    println!("CHECK without keys the password goes on");
    // The password is not typed for this, and still no wrong signature of it gets out.
    for at in [0, 32, 64] {
        let (tpm, slots) = (&mut Crooked(tpm, at), none.slots());
        let made = change(tpm, drbg, &slots, &u, false, Password::Kept, Ring::None);
        refused(made);
    }
    println!(
        "CHECK each new signature of a password that stays is verified before anything is stored"
    );
    meddle(tpm, drbg, &none, &u);
    renewal(tpm, drbg, &none, &u, &paper);
    updated(tpm, drbg);
}

/// Everything new: after this nothing that the old root secret, password, key or paper key
/// opened is of use.
fn renewal(tpm: &mut Swtpm, drbg: &mut Drbg, set: &Set, u: &Secret, paper: &RecoveryKey) {
    let (lost, spare) = (key(drbg, 0, u), key(drbg, 1, u));
    let fresh = Fresh::new(drbg, ACCOUNT, ring([Some(&lost), Some(&spare), None, None]));
    let slots = set.slots();
    let (old, old_keys) = change(
        tpm,
        drbg,
        &slots,
        u,
        false,
        Password::Kept,
        Ring::New(&fresh),
    )
    .expect("keys");
    let old_keys = old_keys.expect("keys");
    settle(tpm, &old, u).expect("settled");

    let next_u = Secret::new(random(drbg));
    let next_paper = RecoveryKey::generate(drbg);
    let kept = key(drbg, 1, &next_u);
    let fresh = Fresh::new(drbg, ACCOUNT, ring([None, Some(&kept), None, None]));
    let slots = old.slots();
    let made = |tpm: &mut Swtpm, drbg: &mut Drbg, u: &Secret, password| {
        let paper = &next_paper;
        replace(tpm, drbg, &slots, u, &next_u, password, paper, Some(&fresh))
    };

    // Only who has the old secret, and only what the old PAK signed for now.
    let signs = tpm.signs;
    let stranger = Secret::new(random(drbg));
    let foreign = made(tpm, drbg, &stranger, Some(NEW));
    assert_eq!(why(foreign), Error::Records(O2Error::Auth));
    assert_eq!(tpm.signs, signs);
    // The stored approval, and the stored mark.
    for at in [84, 116] {
        let bent = replace(
            &mut Bent(tpm, at),
            drbg,
            &slots,
            u,
            &next_u,
            Some(NEW),
            &next_paper,
            Some(&fresh),
        );
        assert_eq!(why(bent), Error::NotApproved);
    }
    assert_eq!(
        tpm.signs - signs,
        2,
        "only the proof of the old PAK, each time"
    );
    let empty = Fresh::new(drbg, ACCOUNT, [None; SLOTS]);
    for none in [None, Some(&empty)] {
        let bare = replace(tpm, drbg, &slots, u, &next_u, None, &next_paper, none);
        assert_eq!(why(bare), Error::Records(O2Error::Format));
    }
    println!("CHECK a new PAK signs only after the TPM verified what the old one signed");
    // A PAK that is not of this start, and one that is not the last.
    let signs = tpm.signs;
    for later in [false, true] {
        let stale = replace(
            &mut Stale(tpm, later),
            drbg,
            &slots,
            u,
            &next_u,
            Some(NEW),
            &next_paper,
            Some(&fresh),
        );
        assert_eq!(why(stale), Error::Tpm(Fault::Unavailable));
    }
    assert_eq!(tpm.signs, signs);
    println!("CHECK only the last PAK that the kernel saw made in this start gets signatures");

    let start = tpm.commands;
    made(tpm, drbg, u, Some(NEW)).expect("a renewal");
    let total = tpm.commands - start;
    for cut in 0..total {
        tpm.cut = Some(tpm.commands + cut);
        let error = why(made(tpm, drbg, u, Some(NEW)));
        assert_eq!(error, Error::Tpm(Fault::Unavailable), "cut {cut}");
        tpm.power_cut(codec::Startup::Clear);
        tpm.forget_tries();
    }
    open(tpm, &old, &old_keys, &lost).expect("nothing was stored");
    println!("CHECK {total} power cuts during a renewal leave the old set open");

    let (new, new_keys) = made(tpm, drbg, u, Some(NEW)).expect("a renewal");
    let new_keys = new_keys.expect("keys");
    unlock(tpm, &old.slots(), SECRET).expect("stored, and the counter did not move yet");
    settle(tpm, &new, &next_u).expect("settled");
    refused(unlock(tpm, &old.slots(), SECRET));
    refused(release(tpm, &old.slots(), &old_keys));
    assert_eq!(why(unlock(tpm, &new.slots(), SECRET)), Error::WrongSecret);
    tpm.forget_tries();
    // The old share with the new signatures, and the old slots behind the new share.
    let macs = new_keys.macs;
    refused(release(tpm, &new.slots(), &Keys { macs, ..old_keys }));
    let slots = old_keys.slots;
    refused(
        open(tpm, &new, &Keys { slots, ..new_keys }, &spare).map_err(|error| {
            assert_eq!(error, Error::Records(O2Error::Auth));
            Error::NotApproved
        }),
    );
    assert_eq!(
        why(recover(&new.slots(), paper)),
        Error::Records(O2Error::Auth)
    );
    assert!(*recover(&new.slots(), &next_paper).expect("the new paper key") == *next_u);
    assert!(*unlock(tpm, &new.slots(), NEW).expect("the new password") == *next_u);
    assert!(*open(tpm, &new, &new_keys, &kept).expect("the key that stays") == *next_u);
    let state = |set: &Set| State::decode(set.slots()[0].unwrap()).unwrap();
    let (was, is) = (state(&old), state(&new));
    assert_eq!((was.rk_id + 1, was.epoch_name), (is.rk_id, is.epoch_name));
    assert_ne!(was.pak_name, is.pak_name);
    println!("CHECK after a renewal no old password, key, share or paper key opens the account");

    // The new set is as good as an enrolment: it can change again, also without a password.
    let slots = new.slots();
    let keys = Ring::Kept(&new_keys);
    let (last, last_keys) =
        change(tpm, drbg, &slots, &next_u, false, Password::None, keys).expect("a change");
    settle(tpm, &last, &next_u).expect("settled");
    open(tpm, &last, &last_keys.expect("keys"), &kept).expect("the key that stays");
    // And the old secret proves nothing any more.
    let stale = change(tpm, drbg, &slots, u, false, Password::New(NEW), Ring::None);
    assert_eq!(why(stale), Error::NotApproved);
    println!("CHECK a renewed account changes again");

    // Mistakes of a caller that would leave an old way in.
    let slots = last.slots();
    let signs = tpm.signs;
    let other = Secret::new(random(drbg));
    for (next, paper) in [(&next_u, paper), (&other, &next_paper)] {
        let made = replace(tpm, drbg, &slots, &next_u, next, Some(NEW), paper, None);
        assert_eq!(why(made), Error::Records(O2Error::Format));
    }
    assert_eq!(tpm.signs, signs);
    println!("CHECK a renewal needs another root secret and another paper key");
}

/// An update of the firmware changed PCR 7: the keys open as before.
fn updated(tpm: &mut Swtpm, drbg: &mut Drbg) {
    let start = |tpm: &mut Swtpm, updates: u8, recovery: bool| {
        (tpm.updates, tpm.recovery) = (updates, recovery);
        tpm.rest_and_cut();
        let mut pcrs = [0; 64];
        tpm.run(Op::Pcrs, &[], &mut pcrs).unwrap();
        tpm.checked = Some(pcrs[..32].try_into().unwrap());
    };
    start(tpm, 0, false);
    let paper = RecoveryKey::generate(drbg);
    let account = Account {
        number: ACCOUNT,
        name: Name::new(b"Ada").unwrap(),
        taken: &[],
    };
    let (plain, _) = enrol(tpm, drbg, &account, SECRET, (1, &paper)).expect("enrolment");
    let u = unlock(tpm, &plain.slots(), SECRET).expect("unlock");
    let (lost, spare) = (key(drbg, 0, &u), key(drbg, 1, &u));
    let both = Fresh::new(drbg, ACCOUNT, ring([Some(&lost), Some(&spare), None, None]));
    let slots = plain.slots();
    let keys = Ring::New(&both);
    let (two, two_keys) =
        change(tpm, drbg, &slots, &u, false, Password::Kept, keys).expect("two keys");
    let two_keys = two_keys.expect("keys");
    settle(tpm, &two, &u).expect("settled");
    // The lost key is ended, and that is stored, but nobody signed in with it yet.
    let one = Fresh::new(drbg, ACCOUNT, ring([None, Some(&spare), None, None]));
    let slots = two.slots();
    let keys = Ring::New(&one);
    let (ended, ended_keys) =
        change(tpm, drbg, &slots, &u, false, Password::Kept, keys).expect("one key");
    let ended_keys = ended_keys.expect("keys");

    start(tpm, 1, false);
    refused(open(tpm, &two, &two_keys, &spare));
    start(tpm, 1, true);
    let (old, later) = ((&two.slots(), &two_keys), ended.slots());
    for secret in [None, Some(NEW)] {
        // Also when the record of the later keys cannot be read.
        for keys in [None, Some(&ended_keys)] {
            let made = reapprove(tpm, drbg, old, (&later, keys), &u, secret);
            assert_eq!(why(made), Error::Records(O2Error::Busy));
        }
    }
    println!("CHECK a firmware update does not bring back a key that was ended");

    // The other side is the one of before. Then a second update, with a new password.
    let mut old = (two, two_keys);
    for (updates, secret, password) in [(1, None, SECRET), (2, Some(NEW), NEW)] {
        start(tpm, updates, true);
        let (slots, other) = (old.0.slots(), (&plain.slots(), None));
        let signs = tpm.signs;
        let mut wrong = old.1;
        wrong.macs.iter_mut().for_each(|mac| mac[0] ^= 1);
        let made = reapprove(tpm, drbg, (&slots, &wrong), other, &u, secret);
        assert_eq!(why(made), Error::NotApproved);
        assert_eq!(tpm.signs - signs, 1, "only the proof");
        let checked = tpm.checked.take();
        let made = reapprove(tpm, drbg, (&slots, &old.1), other, &u, secret);
        assert_eq!(why(made), Error::Tpm(Fault::Unavailable), "not checked");
        tpm.checked = checked;
        let new = reapprove(tpm, drbg, (&slots, &old.1), other, &u, secret).expect("approved");
        start(tpm, updates, false);
        for key in [&lost, &spare] {
            assert!(*open(tpm, &new.0, &new.1, key).expect("a key") == *u);
        }
        assert!(*unlock(tpm, &new.0.slots(), password).expect("the password") == *u);
        // And not the firmware of before.
        start(tpm, updates - 1, false);
        refused(open(tpm, &old.0, &old.1, &spare));
        old = new;
    }
    println!("CHECK both keys open the account after each firmware update");
    (tpm.updates, tpm.checked) = (0, None);
}

/// One bit of the request of a `Replace` is wrong.
struct Bent<'a>(&'a mut Swtpm, usize);
impl Derive for Bent<'_> {
    fn derive(&mut self, secret: &[u8], salt: &[u8; 32]) -> Result<Secret, Fault> {
        self.0.derive(secret, salt)
    }
}
impl Tpm for Bent<'_> {
    fn run(&mut self, op: Op, request: &[u8], reply: &mut [u8]) -> Result<(), Fault> {
        let mut request = request.to_vec();
        if op == Op::Replace {
            request[self.1] ^= 1;
        }
        self.0.run(op, &request, reply)
    }
}

/// The kernel did not see the new PAK of a `Replace` made, or it saw another one since.
struct Stale<'a>(&'a mut Swtpm, bool);
impl Derive for Stale<'_> {
    fn derive(&mut self, secret: &[u8], salt: &[u8; 32]) -> Result<Secret, Fault> {
        self.0.derive(secret, salt)
    }
}
impl Tpm for Stale<'_> {
    fn run(&mut self, op: Op, request: &[u8], reply: &mut [u8]) -> Result<(), Fault> {
        if op == Op::Replace {
            self.0
                .tell(&mut nieuw_os_tpm_crb::o2::Exchange::new(Op::Replace));
            if self.1 {
                let mut other = [0; Op::CreatePak.reply_len()];
                self.0.run(Op::CreatePak, &[7; 32], &mut other)?;
            }
        }
        self.0.run(op, request, reply)
    }
}

/// One bit of a signature from `Change` is wrong, as by a fault of ours.
struct Crooked<'a>(&'a mut Swtpm, usize);
impl Derive for Crooked<'_> {
    fn derive(&mut self, secret: &[u8], salt: &[u8; 32]) -> Result<Secret, Fault> {
        self.0.derive(secret, salt)
    }
}
impl Tpm for Crooked<'_> {
    fn run(&mut self, op: Op, request: &[u8], reply: &mut [u8]) -> Result<(), Fault> {
        self.0.run(op, request, reply)?;
        if op == Op::Change {
            reply[self.1] ^= 1;
        }
        Ok(())
    }
}

fn load(tpm: &mut Swtpm, request: Request) -> ObjectHandle {
    let mut bytes = [0; MAX_COMMAND];
    let command = codec::encode(request, &mut bytes).unwrap();
    let answer = tpm.submit(command.bytes());
    command.decode(&answer).expect("loaded");
    ObjectHandle::new(u32::from_be_bytes(answer[10..14].try_into().unwrap())).unwrap()
}

/// After an update of the firmware PCR 7 is another. The records still hold all that the TPM
/// needs to say that it approved this share before, so a recovery can keep the keys.
fn stored_approval(tpm: &mut Swtpm, set: &Set, keys: &Keys) {
    let [state, _, approvals, _] = set.slots().map(Option::unwrap);
    let state = State::decode(state).unwrap();
    let approvals = Approvals::decode(approvals).unwrap();
    let owner_auth = Auth::new(&[]).unwrap();
    let parent = load(tpm, Request::CreateSrk { owner_auth });
    let private = state.pak_private.as_slice();
    let public = state.pak_public.as_slice().try_into().unwrap();
    let request = Request::LoadPak {
        parent,
        private,
        public,
    };
    let key = load(tpm, request);
    for (entry, signature) in approvals.entries().iter().zip(&keys.macs) {
        let pcr13 = entry.branch.pcr13();
        let approved = |pcr7| policy::approved(pcr7, &pcr13, &state.epoch_name, entry.bound);
        let right = a_hash(&approved(&entry.pcr7), &keys.share);
        let other_start = a_hash(&approved(&[0x5A; 32]), &keys.share);
        let other_share = a_hash(&approved(&entry.pcr7), &[0x5A; 16]);
        for (digest, holds) in [(right, true), (other_start, false), (other_share, false)] {
            let request = Request::VerifySignature {
                key,
                digest: &digest,
                signature,
            };
            let mut bytes = [0; MAX_COMMAND];
            let command = codec::encode(request, &mut bytes).unwrap();
            let answer = tpm.submit(command.bytes());
            assert_eq!(answer[6..10] == [0; 4], holds);
        }
    }
}

/// `Unseal` of the share without a policy: with an empty password, and in an HMAC session.
fn bare(tpm: &mut Swtpm, keys: &Keys) {
    let owner_auth = Auth::new(&[]).unwrap();
    let parent = load(tpm, Request::CreateSrk { owner_auth });
    let (private, public) = (keys.private.as_slice(), &keys.public);
    let item = load(
        tpm,
        Request::LoadSealed {
            parent,
            private,
            public,
        },
    );
    // `StartAuthSession` of an HMAC session without a key, a binding or a salt.
    let mut start = vec![0x80, 1, 0, 0, 0, 43, 0, 0, 1, 0x76];
    start.extend([0x40, 0, 0, 7, 0x40, 0, 0, 7, 0, 16]);
    start.extend([0; 16]);
    start.extend([0, 0, 0, 0, 0x10, 0, 0x0b]);
    let answer = tpm.submit(&start);
    assert_eq!(answer[6..10], [0; 4]);
    for session in [&[0x40, 0, 0, 9][..], &answer[10..14]] {
        let mut unseal = vec![0x80, 2, 0, 0, 0, 27, 0, 0, 1, 0x5e];
        unseal.extend(item.raw().to_be_bytes());
        unseal.extend([0, 0, 0, 9]);
        unseal.extend(session);
        unseal.extend([0; 5]);
        // TPM_RC_AUTH_UNAVAILABLE: no authValue of this object authorizes anything.
        assert_eq!(tpm.submit(&unseal)[6..10], [0, 0, 1, 0x2f]);
    }
    tpm.power_cut(codec::Startup::Clear);
}

/// Somebody on the connection changes one byte of one answer. That can stop a key, and never
/// gives another share or another signature that holds.
fn meddle(tpm: &mut Swtpm, drbg: &mut Drbg, set: &Set, u: &Secret) {
    use std::{cell::Cell, cell::RefCell, rc::Rc};
    let own = key(drbg, 3, u);
    let fresh = Fresh::new(drbg, ACCOUNT, ring([None, None, None, Some(&own)]));
    let slots = set.slots();
    let sizes = Rc::new(RefCell::new(Vec::new()));
    let seen = sizes.clone();
    tpm.change = Some(Box::new(move |_, answer| {
        seen.borrow_mut().push(answer.len())
    }));
    let whole = change(
        tpm,
        drbg,
        &slots,
        u,
        false,
        Password::Kept,
        Ring::New(&fresh),
    );
    tpm.change = None;
    whole.expect("a key");
    let (mut total, mut harmless) = (0, 0);
    for (target, size) in sizes.take().into_iter().enumerate() {
        for byte in (10..size).step_by(37) {
            let at = Cell::new(0);
            tpm.change = Some(Box::new(move |_, answer| {
                if at.replace(at.get() + 1) == target {
                    let last = answer.len() - 1;
                    answer[byte.min(last)] ^= 1;
                }
            }));
            total += 1;
            let made = change(
                tpm,
                drbg,
                &slots,
                u,
                false,
                Password::Kept,
                Ring::New(&fresh),
            );
            tpm.change = None;
            tpm.power_cut(codec::Startup::Clear);
            if let Ok((set, Some(keys))) = made {
                // It comes back only after it opened, so it opens.
                let Released { t, .. } = release(tpm, &set.slots(), &keys).expect("the share");
                open_slot(&keys.slots[3], &t, &keys.share, ACCOUNT, 3).expect("the slot");
                harmless += 1;
            }
        }
    }
    println!(
        "CHECK {total} changed answers give no key that does not open, {harmless} change nothing"
    );
}
