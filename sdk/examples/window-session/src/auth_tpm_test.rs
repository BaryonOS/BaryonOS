//! TEST only, never a product path: enrols with public entropy and a public
//! passphrase, then unlocks, over syscall 0x94 and a disposable virtual TPM.
//! The kernel prints a line for each case that this process marks as passed.
use crate::support;
use auth_core::protector::{enrol, unlock, Account, Error, Fault, Tpm};
use keyring_core::o2::{
    records::{Branch, Name},
    rk::RecoveryKey,
};
use keyring_core::Drbg;
use nieuw_os_sdk_runtime::{native, Error as Call};
use nieuw_os_tpm_crb::o2::{Op, EPOCHS};

const ACCOUNT: u64 = 7;
const SECRET: &[u8] = b"public TEST passphrase";
/// The startup word with the cases that passed.
const PASSED: u64 = 704;
/// In the same word: the kernel lets init lock while this operation runs.
const LOCK_NOW: u64 = 1 << 9;
/// Ticks: long enough for the kernel's `TPM2_Shutdown` and a slow host after it.
const REST: u64 = 300;

/// What happens while an unseal, the longest operation, runs.
#[derive(Clone, Copy, PartialEq)]
enum During {
    Nothing,
    Lock,
    Exit,
}
struct Kernel(During);
impl Tpm for Kernel {
    fn run(&mut self, op: Op, request: &[u8], reply: &mut [u8]) -> Result<(), Fault> {
        // After a lock the keys of the lost operation are still being flushed.
        while native::auth_tpm_submit(op as u64, request) == Err(Call::Kernel(-7)) {
            let _ = native::yield_now();
        }
        match self.0 {
            During::Lock if op == Op::Unseal => {
                support::put(PASSED, support::word(PASSED) | LOCK_NOW);
            }
            // After four ticks the first key is made or under way, and most
            // of the fifteen commands are still to come.
            During::Exit if op == Op::Unseal => {
                let now = native::monotonic_ticks().map_err(|_| Fault::Unavailable)?;
                let _ = native::ipc_wait(&[], now + 4);
                native::exit(0)
            }
            _ => {}
        }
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

/// Syscall 0x94 with a pointer that no safe slice can have.
fn at(pointer: u64, op: Op, length: usize, phase: u64) -> i64 {
    let mut result = 0x94u64;
    // SAFETY: int80 preserves every register but RAX and RDX. The kernel
    // refuses each pointer that this test passes before it copies a byte.
    unsafe {
        core::arch::asm!("int 0x80", inout("rax") result,
            in("rdi") op as u64, in("rsi") pointer, inout("rdx") length as u64 => _,
            in("r10") 0u64, in("r8") phase, in("r9") 0u64, options(nostack));
    }
    result as i64
}

/// Refused with -3, and the reply that was not copied is still there.
fn bad_pointers() -> bool {
    // Not mapped, in the kernel half, and past the end of the address space.
    let bad = [0, 0xffff_8000_0000_0000, u64::MAX - 7];
    let (request, length) = (Op::Unseal.request_len(), Op::Pcrs.reply_len());
    let refused = bad.map(|pointer| at(pointer, Op::Unseal, request, 0)) == [-3; 3];
    if !refused || native::auth_tpm_submit(Op::Pcrs as u64, &[]).is_err() {
        return false;
    }
    while at(bad[0], Op::Pcrs, length, 1) == -8 {
        let _ = native::yield_now();
    }
    let mut reply = [0; Op::Pcrs.reply_len()];
    bad.map(|pointer| at(pointer, Op::Pcrs, length, 1)) == [-3; 3]
        && native::auth_tpm_collect(Op::Pcrs as u64, &mut reply) == Ok(Ok(()))
}

fn rest() {
    let start = native::monotonic_ticks().unwrap_or(0);
    while native::monotonic_ticks().is_ok_and(|now| now.wrapping_sub(start) < REST) {
        let _ = native::yield_now();
    }
}

// The entry section, which holds the caller, must fit in one page.
#[inline(never)]
pub fn run() {
    let mut drbg = Drbg::from_entropy(b"public TEST entropy, never a product seed");
    let key = RecoveryKey::generate(&mut drbg);
    let mut tpm = Kernel(During::Nothing);
    let enrolled = enrol(
        &mut tpm,
        &mut drbg,
        &Account {
            number: ACCOUNT,
            name: Name::new(b"Ada").expect("a name"),
            taken: &[],
            branch: Branch::Closed,
        },
        SECRET,
        (1, &key),
    );
    case(0, enrolled.is_ok());
    let Ok((set, u)) = enrolled else { return };
    let opens = |tpm: &mut Kernel| unlock(tpm, &set.slots(), SECRET).is_ok_and(|out| *out == *u);
    case(1, opens(&mut tpm));
    // The session stays signed in and rests: here the runner cuts the power.
    rest();
    let wrong = unlock(&mut tpm, &set.slots(), b"wrong").err();
    // The right secret afterwards: the refusal left nothing in the TPM.
    case(2, wrong == Some(Error::WrongSecret) && opens(&mut tpm));

    let submit = |op: u64, request: &[u8]| native::auth_tpm_submit(op, request).err();
    case(
        3,
        submit(Op::Unseal as u64, &[0]) == Some(Call::Kernel(-11)),
    );
    let unknown = |op, request: &[u8]| submit(op, request) == Some(Call::Kernel(-1));
    // No such operation, and no such epoch index.
    case(
        4,
        unknown(10, &[]) && unknown(Op::EpochRead as u64, &[EPOCHS]),
    );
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
    case(6, bad_pointers());

    // The kernel judges what it did with the operation. Here: no reply for
    // it, a new epoch, and a TPM with room for all keys of the next unlock.
    let epoch = native::auth_lock_epoch();
    let lost = unlock(&mut Kernel(During::Lock), &set.slots(), SECRET).err();
    let lost = lost == Some(Error::Tpm(Fault::Unavailable));
    let locked = lost && native::auth_lock_epoch() != epoch;
    case(7, locked && opens(&mut tpm));
    // The right secret came after the wrong one, so the kernel ends this rest
    // with TPM2_Shutdown again. After the next one it does not.
    rest();
    let _ = unlock(&mut tpm, &set.slots(), b"wrong");
    let _ = unlock(&mut Kernel(During::Exit), &set.slots(), SECRET);
    native::exit(18);
}
