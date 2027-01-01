//! Which epoch index each account gets and uses. The TPM here only records the
//! requests; `examples/sign_in_swtpm.rs` runs the same against a disposable swtpm.
use auth_core::protector::{
    enrol, recover, unlock, Account, Derive, Error, Fault, Secret, Set, Tpm,
};
use auth_core::Name;
use keyring_core::o2::records::{Approval, Approvals, Branch, State, EPOCH_INDICES, RECORD_MAX};
use keyring_core::o2::{policy, rk::RecoveryKey, O2Error};
use keyring_core::Drbg;
use nieuw_os_tpm_crb::codec::{EAO_PUBLIC, PAK_PUBLIC, SEALED_PUBLIC};
use nieuw_os_tpm_crb::o2::{wrapped, Op};

const FIRST: u32 = *EPOCH_INDICES.start();
const NAME: &[u8] = "Zoë".as_bytes();

#[derive(Default)]
struct Recorder {
    asked: Vec<(Op, u8)>,
    /// The values of the indices.
    counters: [u64; 8],
    /// Their write policies.
    policies: [[u8; 32]; 8],
    /// Changes the name of every index.
    made: u8,
    sealed: [u8; 32],
    /// PCR 13 at each read, the last one again after that; none is `Closed`.
    phases: Vec<[u8; 32]>,
    /// The number of operations before each derivation.
    derived: Vec<usize>,
    /// Nobody waits any more at the end of a derivation.
    withdrawn: bool,
    /// How many times `Unseal` gets no answer.
    unavailable: usize,
}
impl Derive for Recorder {
    /// Quick, for a TEST only.
    fn derive(&mut self, secret: &[u8], salt: &[u8; 32]) -> Result<Secret, Fault> {
        self.derived.push(self.asked.len());
        if self.withdrawn {
            return Err(Fault::Unavailable);
        }
        let mut key = Secret::new(*salt);
        for (index, byte) in secret.iter().enumerate() {
            key[index % 32] = key[index % 32].rotate_left(3) ^ byte;
        }
        Ok(key)
    }
}
impl Tpm for Recorder {
    fn run(&mut self, op: Op, request: &[u8], reply: &mut [u8]) -> Result<(), Fault> {
        assert_eq!(
            (request.len(), reply.len()),
            (op.request_len(), op.reply_len())
        );
        let number = request.last().copied().unwrap_or(0);
        self.asked.push((op, number));
        match op {
            Op::Pcrs => {
                let closed = Branch::Closed.pcr13();
                reply[32..].copy_from_slice(self.phases.first().unwrap_or(&closed));
                if self.phases.len() > 1 {
                    self.phases.remove(0);
                }
            }
            // One private byte.
            Op::CreatePak => reply[PAK_PUBLIC] = 1,
            Op::CreateEao => reply[EAO_PUBLIC] = 1,
            Op::DefineEpoch => {
                self.policies[usize::from(number)].copy_from_slice(&request[..32]);
            }
            Op::EpochAdvance => self.counters[usize::from(number)] += 1,
            Op::Unseal if self.unavailable > 0 => {
                self.unavailable -= 1;
                return Err(Fault::Unavailable);
            }
            Op::Unseal => reply.copy_from_slice(&self.sealed),
            Op::Seal => {
                self.sealed.copy_from_slice(&request[64..]);
                reply[SEALED_PUBLIC] = 1;
                reply[wrapped(SEALED_PUBLIC) + 1] = 0x0b;
            }
            Op::EpochRead => {
                reply[..8].copy_from_slice(&self.counters[usize::from(number)].to_le_bytes());
                let policy = &self.policies[usize::from(number)];
                reply[8..].copy_from_slice(&policy::epoch_name(FIRST + u32::from(number), policy));
                reply[11] ^= self.made;
            }
            _ => {}
        }
        Ok(())
    }
}
impl Recorder {
    /// The numbers in the requests that name an epoch index.
    fn numbers(&mut self) -> Vec<u8> {
        let named = [Op::DefineEpoch, Op::EpochAdvance, Op::EpochRead, Op::Unseal];
        let all = self.asked.drain(..).filter(|(op, _)| named.contains(op));
        all.map(|(_, number)| number).collect()
    }
}

fn add(tpm: &mut Recorder, taken: &[u32]) -> Result<Set, Error> {
    let mut drbg = Drbg::from_entropy(b"public TEST entropy, never a product seed");
    let rk = RecoveryKey::generate(&mut drbg);
    let account = Account {
        number: 7,
        name: Name::new(NAME).unwrap(),
        taken,
    };
    enrol(
        tpm,
        &mut drbg,
        &account,
        b"public TEST passphrase",
        (1, &rk),
    )
    .map(|(set, _)| set)
}
fn state(set: &Set) -> State {
    State::decode(set.slots()[0].unwrap()).unwrap()
}

/// Who reads all of an enrolment on the way to the TPM still needs the user secret.
#[test]
fn an_enrolment_never_gives_the_tpm_the_root_secret() {
    struct Reader(Recorder, Vec<u8>);
    impl Tpm for Reader {
        fn run(&mut self, op: Op, request: &[u8], reply: &mut [u8]) -> Result<(), Fault> {
            self.0.run(op, request, reply)?;
            self.1.extend_from_slice(request);
            self.1.extend_from_slice(reply);
            Ok(())
        }
    }
    impl Derive for Reader {
        fn derive(&mut self, secret: &[u8], salt: &[u8; 32]) -> Result<Secret, Fault> {
            self.0.derive(secret, salt)
        }
    }
    let mut tpm = Reader(Recorder::default(), Vec::new());
    let mut drbg = Drbg::from_entropy(b"public TEST entropy, never a product seed");
    let rk = RecoveryKey::generate(&mut drbg);
    let account = Account {
        number: 7,
        name: Name::new(NAME).unwrap(),
        taken: &[],
    };
    let secret = b"public TEST passphrase";
    let (set, u) = enrol(&mut tpm, &mut drbg, &account, secret, (1, &rk)).unwrap();
    assert!(!tpm.1.windows(32).any(|part| part == &u[..]));
    assert_eq!(*unlock(&mut tpm, &set.slots(), secret).unwrap(), *u);
    assert_eq!(*recover(&set.slots(), &rk).unwrap(), *u);
}

/// The slow step comes once for a password that somebody enters, after all that can be found
/// out without it and before the TPM makes, compares or counts anything.
#[test]
fn a_password_is_derived_once_and_right_before_its_first_use() {
    let secret = b"public TEST passphrase";
    let mut tpm = Recorder::default();
    let set = add(&mut tpm, &[]).unwrap();
    assert_eq!((&tpm.derived[..], tpm.asked[0].0), (&[1][..], Op::Pcrs));
    tpm.withdrawn = true;
    (tpm.asked, tpm.derived) = Default::default();
    let gone = Some(Error::Tpm(Fault::Unavailable));
    assert_eq!(add(&mut tpm, &[]).err(), gone);
    assert_eq!((tpm.asked.len(), tpm.derived.len()), (1, 1));

    // The TPM never sees an attempt that a person or a lock ended meanwhile.
    (tpm.asked, tpm.derived) = Default::default();
    assert_eq!(unlock(&mut tpm, &set.slots(), secret).err(), gone);
    assert_eq!(tpm.derived.len(), 1);
    assert!(tpm.asked.iter().all(|(op, _)| *op != Op::Unseal));
    tpm.withdrawn = false;

    // A trial that is confirmed meanwhile takes two attempts, with one derivation.
    let [open, sealed] = [Branch::Open, Branch::Sealed].map(Branch::pcr13);
    (tpm.asked, tpm.derived, tpm.phases) = (vec![], vec![], vec![open, sealed]);
    tpm.unavailable = 1;
    assert!(unlock(&mut tpm, &set.slots(), secret).is_ok());
    let tries = tpm.asked.iter().filter(|(op, _)| *op == Op::Unseal).count();
    assert_eq!((tries, tpm.derived.len()), (2, 1));

    // A start that no approval is for costs no derivation, and an empty password neither.
    (tpm.derived, tpm.phases) = (vec![], vec![[9; 32]]);
    let refused = unlock(&mut tpm, &set.slots(), secret).err();
    assert_eq!(refused, Some(Error::NotApproved));
    let empty = unlock(&mut tpm, &set.slots(), b"").err();
    assert_eq!(empty, Some(Error::Records(O2Error::EmptySecret)));
    assert!(tpm.derived.is_empty());
}

/// Every set of numbers that stored accounts can have.
#[test]
fn an_enrolment_never_names_an_index_in_use() {
    let mut tpm = Recorder::default();
    for used in 0..=u8::MAX {
        let mut taken: Vec<_> = EPOCH_INDICES
            .filter(|index| used >> (index - FIRST) & 1 != 0)
            .collect();
        // The order of the stored sets does not matter, nor a second mention.
        taken.reverse();
        taken.extend(taken.clone());
        let result = add(&mut tpm, &taken);
        let numbers = tpm.numbers();
        if used == u8::MAX {
            assert_eq!(result.err(), Some(Error::Full));
            assert_eq!(numbers, [], "the TPM was not asked");
            continue;
        }
        let state = state(&result.unwrap());
        assert!(!taken.contains(&state.epoch_index), "{used:#b}");
        assert_eq!(state.epoch_index, FIRST + used.trailing_ones());
        // Define, advance, read.
        assert_eq!(numbers, [used.trailing_ones() as u8; 3], "{used:#b}");
        assert_eq!(state.name.as_bytes(), NAME);
    }
}

#[test]
fn an_unlock_uses_the_index_of_its_record() {
    let mut tpm = Recorder::default();
    let taken = [FIRST, FIRST + 1, FIRST + 2];
    let set = add(&mut tpm, &taken).unwrap();
    tpm.numbers();
    // An approval that is one ahead, so that the unlock also raises the counter.
    let state_of = state(&set);
    let approval = Approvals::decode(set.slots()[2].unwrap())
        .unwrap()
        .entries()[0];
    let bound = approval.bound + 1;
    let approved_policy = policy::approved(
        &approval.pcr7,
        &approval.branch.pcr13(),
        &state_of.epoch_name,
        bound,
    );
    let ahead = Approval {
        bound,
        approved_policy,
        ..approval
    };
    let mut approvals = [0; RECORD_MAX];
    let length = Approvals::new(&[ahead]).unwrap().encode(&mut approvals);
    let mut slots = set.slots();
    slots[2] = Some(&approvals[..length]);
    assert!(unlock(&mut tpm, &slots, b"public TEST passphrase").is_ok());
    // Read, unseal, read, advance, read.
    assert_eq!(tpm.numbers(), [3; 5]);
    assert_eq!(tpm.counters, [0, 0, 0, bound, 0, 0, 0, 0]);

    // The index of another enrolment under the same number: nothing is unsealed.
    tpm.made += 1;
    let refused = unlock(&mut tpm, &set.slots(), b"public TEST passphrase").err();
    assert_eq!(refused, Some(Error::TpmChanged));
    assert_eq!(tpm.numbers(), [3]);
    tpm.made -= 1;

    // An index of B03, or one after the accounts, on a changed disk.
    let index = state(&set).epoch_index.to_le_bytes();
    let mut record = set.slots()[0].unwrap().to_vec();
    let at = record.windows(4).position(|bytes| bytes == index).unwrap();
    for other in [FIRST - 1, FIRST + 8, 0, u32::MAX] {
        record[at..at + 4].copy_from_slice(&other.to_le_bytes());
        let mut slots = set.slots();
        slots[0] = Some(&record);
        let refused = unlock(&mut tpm, &slots, b"public TEST passphrase").err();
        assert_eq!(refused, Some(Error::Records(O2Error::Format)), "{other:#x}");
        assert_eq!(tpm.numbers(), [], "the TPM was not asked");
    }
}

/// PCR 13 without an extend and after one of neither branch: a start for recovery or
/// the installer has a value of its own.
const OTHER: [[u8; 32]; 2] = [[0; 32], [0x5A; 32]];

#[test]
fn an_enrolment_runs_only_in_an_ordinary_start() {
    let mut tpm = Recorder::default();
    let closed = Branch::Closed.pcr13();
    let trial = [Branch::Open, Branch::Sealed].map(Branch::pcr13);
    for value in [OTHER, trial].concat() {
        tpm.phases = vec![value];
        assert_eq!(add(&mut tpm, &[]).err(), Some(Error::NotApproved));
        assert_eq!(tpm.asked, [(Op::Pcrs, 0)], "nothing was made");
        // The value changes during the enrolment.
        tpm.phases = vec![closed, value];
        assert_eq!(add(&mut tpm, &[]).err(), Some(Error::NotApproved));
        tpm.asked.clear();
    }
}

/// The first start after an update is a trial, which the kernel confirms while it runs:
/// without an approval of each nobody signs in.
#[test]
fn an_enrolment_approves_every_branch_of_the_running_state() {
    let mut tpm = Recorder::default();
    let set = add(&mut tpm, &[]).unwrap();
    let approvals = Approvals::decode(set.slots()[2].unwrap()).unwrap();
    let approvals = approvals.entries();
    assert!(approvals.iter().map(|a| a.branch).eq(Branch::ALL));
    let name = state(&set).epoch_name;
    for approval in approvals {
        let same = |a: &Approval| (a.generation, a.bound, a.pcr7);
        assert_eq!(same(approval), same(&approvals[0]));
        let pcr13 = approval.branch.pcr13();
        let policy = policy::approved(&approval.pcr7, &pcr13, &name, approval.bound);
        assert_eq!(approval.approved_policy, policy);
        tpm.phases = vec![pcr13];
        assert!(unlock(&mut tpm, &set.slots(), b"public TEST passphrase").is_ok());
    }
    for value in OTHER {
        tpm.phases = vec![value];
        let refused = unlock(&mut tpm, &set.slots(), b"public TEST passphrase").err();
        assert_eq!(refused, Some(Error::NotApproved));
    }
}

/// Only the end of a trial gives a second attempt. Any other change of PCR 13 during a
/// start is an error, also when the set has an approval for the new value.
#[test]
fn an_unlock_tries_again_only_after_the_end_of_a_trial() {
    let mut tpm = Recorder::default();
    let set = add(&mut tpm, &[]).unwrap();
    let approvals = Approvals::decode(set.slots()[2].unwrap()).unwrap();
    for first in Branch::ALL {
        for then in Branch::ALL {
            // Without the approval of `first`, so the first attempt ends without an unseal.
            let mut left = approvals.entries().to_vec();
            left.retain(|approval| approval.branch != first);
            let mut record = [0; RECORD_MAX];
            let length = Approvals::new(&left).unwrap().encode(&mut record);
            let mut slots = set.slots();
            slots[2] = Some(&record[..length]);
            tpm.phases = vec![first.pcr13(), then.pcr13()];
            tpm.asked.clear();
            let opened = unlock(&mut tpm, &slots, b"public TEST passphrase").is_ok();
            let ended = (first, then) == (Branch::Open, Branch::Sealed);
            assert_eq!(opened, ended, "{first:?} to {then:?}");
            let unsealed = tpm.asked.iter().any(|(op, _)| *op == Op::Unseal);
            assert_eq!(unsealed, ended, "{first:?} to {then:?}");
        }
    }
}

/// The digest of each approval here fits the running state, so only the named
/// branch can refuse it.
#[test]
fn an_unlock_takes_only_an_approval_that_names_the_running_phase() {
    let mut tpm = Recorder::default();
    let set = add(&mut tpm, &[]).unwrap();
    let genuine = Approvals::decode(set.slots()[2].unwrap())
        .unwrap()
        .entries()[0];
    let mut open_in = |branch: Branch, pcr13: [u8; 32]| {
        let name = state(&set).epoch_name;
        let approval = Approval {
            branch,
            approved_policy: policy::approved(&genuine.pcr7, &pcr13, &name, genuine.bound),
            ..genuine
        };
        let mut record = [0; RECORD_MAX];
        let length = Approvals::new(&[approval]).unwrap().encode(&mut record);
        let mut slots = set.slots();
        slots[2] = Some(&record[..length]);
        tpm.phases = vec![pcr13];
        tpm.asked.clear();
        let error = unlock(&mut tpm, &slots, b"public TEST passphrase").err();
        (error, tpm.asked.iter().any(|(op, _)| *op == Op::Unseal))
    };
    for branch in Branch::ALL {
        let others = Branch::ALL.into_iter().filter(|other| *other != branch);
        for value in OTHER.into_iter().chain(others.map(Branch::pcr13)) {
            assert_eq!(open_in(branch, value), (Some(Error::NotApproved), false));
        }
        assert_eq!(open_in(branch, branch.pcr13()), (None, true));
    }
}
