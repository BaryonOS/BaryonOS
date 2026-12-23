//! Which epoch index each account gets and uses. The TPM here only records the
//! requests; `examples/sign_in_swtpm.rs` runs the same against a disposable swtpm.
use auth_core::protector::{enrol, unlock, Account, Error, Fault, Set, Tpm};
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
    /// Part of the name of every index.
    made: u8,
    sealed: [u8; 32],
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
            // One private byte.
            Op::CreatePak => reply[PAK_PUBLIC] = 1,
            Op::CreateEao => reply[EAO_PUBLIC] = 1,
            Op::EpochAdvance => self.counters[usize::from(number)] += 1,
            Op::Unseal => reply.copy_from_slice(&self.sealed),
            Op::Seal => {
                self.sealed.copy_from_slice(&request[64..]);
                reply[SEALED_PUBLIC] = 1;
                reply[wrapped(SEALED_PUBLIC) + 1] = 0x0b;
            }
            Op::EpochRead => {
                reply[..8].copy_from_slice(&self.counters[usize::from(number)].to_le_bytes());
                reply[9..12].copy_from_slice(&[0x0b, number, self.made]);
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
        branch: Branch::Closed,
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
    let approved_policy = policy::approved(&approval.pcr7, &[0; 32], &state_of.epoch_name, bound);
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
