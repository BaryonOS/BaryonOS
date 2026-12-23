//! Enrolment and unlock against a disposable local swtpm (TEST only).
//!
//! Usage: `cargo run --example sign_in_swtpm -- <swtpm binary> <empty state dir>`.
//! Every TPM command comes from `nieuw_os_tpm_crb::o2::Exchange`, the code that
//! the kernel drives, and `orderly::Orderly` decides here as in the kernel when
//! `TPM2_Shutdown` follows. No secret is printed. Output: `CHECK` lines, then
//! `SIGNIN:PASS`, or a panic and a non-zero exit status.
use auth_core::protector::{enrol, unlock, Account, Error, Fault, Set, Tpm};
use auth_core::Name;
use keyring_core::o2::records::{Approval, Approvals, Blob, Seal, State, RECORD_MAX};
use keyring_core::o2::rk::RecoveryKey;
use keyring_core::o2::sets::{select, Pending, Side};
use keyring_core::o2::{policy, recovery, O2Error};
use keyring_core::Drbg;
use nieuw_os_tpm_crb::codec;
use nieuw_os_tpm_crb::o2::Op;
use std::path::Path;
use swtpm::Swtpm;

mod swtpm;

const ACCOUNT: u64 = 7;
const SECRET: &[u8] = b"public TEST passphrase";

/// Reports success for every increment without making it, and reads the counter
/// one too low.
struct Stuck<'a>(&'a mut Swtpm);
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

/// The kernel confirms the trial before operation `.1`, between two of them.
struct Between<'a>(&'a mut Swtpm, usize);
impl Tpm for Between<'_> {
    fn run(&mut self, op: Op, request: &[u8], reply: &mut [u8]) -> Result<(), Fault> {
        if self.1 == 0 {
            self.0.seal_phase();
        }
        self.1 = self.1.wrapping_sub(1);
        self.0.run(op, request, reply)
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (binary, dir) = (
        args.next().expect("swtpm binary"),
        args.next().expect("state dir"),
    );
    let mut tpm = Swtpm::start(&binary, Path::new(&dir));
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
    for at in 0..total {
        tpm.rest_and_cut();
        tpm.confirm = Some(tpm.commands + at);
        let out = unlock(&mut tpm, &set.slots(), SECRET);
        assert_eq!(tpm.confirm, None, "at {at}");
        if at < 2 {
            // The two reads of the PCRs: what PCR 13 was is not known.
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
        let (error, tries) = if at < 2 {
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
        r: [0xA5; 32],
        s: [0xA5; 32],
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
    println!("SIGNIN:PASS");
}
