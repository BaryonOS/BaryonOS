//! TEST only, never a product path: enrols with public entropy and a public
//! passphrase, then unlocks, over syscall 0x94 and a disposable virtual TPM.
//! The kernel prints a line for each case that this process marks as passed.
use crate::support;
use auth_core::protector::{enrol, unlock, Error, Fault, Tpm};
use keyring_core::o2::{records::Branch, rk::RecoveryKey};
use keyring_core::Drbg;
use nieuw_os_sdk_runtime::{native, Error as Call};
use nieuw_os_tpm_crb::o2::Op;

const ACCOUNT: u64 = 7;
const SECRET: &[u8] = b"public TEST passphrase";
/// The startup word with the cases that passed.
const PASSED: u64 = 704;

struct Kernel;
impl Tpm for Kernel {
    fn run(&mut self, op: Op, request: &[u8], reply: &mut [u8]) -> Result<(), Fault> {
        native::auth_tpm_submit(op as u64, request).map_err(|_| Fault::Unavailable)?;
        loop {
            match native::auth_tpm_collect(op as u64, reply) {
                Ok(result) => return result.map_err(Fault::Refused),
                Err(error) if error.is_again() => {
                    let now = native::monotonic_ticks().map_err(|_| Fault::Unavailable)?;
                    let _ = native::ipc_wait(&[], now + 1);
                }
                Err(_) => return Err(Fault::Unavailable),
            }
        }
    }
}

fn case(number: u64, passed: bool) {
    if !passed {
        native::exit(10 + number);
    }
    support::put(PASSED, support::word(PASSED) | 1 << number);
    // Nothing to collect: a call at which the kernel sees the word.
    let _ = native::auth_tpm_collect(Op::Unseal as u64, &mut [0; Op::Unseal.reply_len()]);
}

// The entry section, which holds the caller, must fit in one page.
#[inline(never)]
pub fn run() {
    let mut drbg = Drbg::from_entropy(b"public TEST entropy, never a product seed");
    let key = RecoveryKey::generate(&mut drbg);
    let mut tpm = Kernel;
    let enrolled = enrol(
        &mut tpm,
        &mut drbg,
        ACCOUNT,
        SECRET,
        (1, &key),
        Branch::Closed,
    );
    case(0, enrolled.is_ok());
    let Ok((set, u)) = enrolled else { return };
    let opens = |tpm: &mut Kernel| unlock(tpm, &set.slots(), SECRET).is_ok_and(|out| *out == *u);
    case(1, opens(&mut tpm));
    let wrong = unlock(&mut tpm, &set.slots(), b"wrong").err();
    // The right secret afterwards: the refusal left nothing in the TPM.
    case(2, wrong == Some(Error::WrongSecret) && opens(&mut tpm));

    let submit = |op: u64, request: &[u8]| native::auth_tpm_submit(op, request).err();
    case(
        3,
        submit(Op::Unseal as u64, &[0]) == Some(Call::Kernel(-11)),
    );
    case(4, submit(10, &[]) == Some(Call::Kernel(-1)));
    let first = native::auth_tpm_submit(Op::Pcrs as u64, &[]);
    let second = submit(Op::Pcrs as u64, &[]);
    let mut reply = [0; Op::Pcrs.reply_len()];
    let mut result = native::auth_tpm_collect(Op::Pcrs as u64, &mut reply);
    while result.is_err_and(|error| error.is_again()) {
        let _ = native::yield_now();
        result = native::auth_tpm_collect(Op::Pcrs as u64, &mut reply);
    }
    let busy = second == Some(Call::Kernel(-7));
    case(5, first.is_ok() && busy && result == Ok(Ok(())));
}
