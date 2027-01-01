//! TEST only, never a product path: enrols with public entropy and a public
//! passphrase, then unlocks, over syscall 0x94 and a disposable virtual TPM.
//! The kernel prints a line for each case that this process marks as passed.
use crate::auth_tpm::{self, Entropy, Line};
use crate::support;
use auth_core::keyed::{Keyed, Link, Look, ENTROPY};
use auth_core::protector::{enrol, unlock, Account, Derive, Error, Fault, Secret, Tpm};
use keyring_core::o2::{records::Name, rk::RecoveryKey};
use keyring_core::Drbg;
use nieuw_os_sdk_runtime::{native, Error as Call};
use nieuw_os_tpm_crb::o2::{Op, EPOCHS, LOOK};

const ACCOUNT: u64 = 7;
const SECRET: &[u8] = b"public TEST passphrase";
/// The startup word with the cases that passed.
const PASSED: u64 = 704;
/// In the same word: the kernel lets init lock while this operation runs.
const LOCK_NOW: u64 = 1 << 9;
/// The memory for the derivation: the word with its address, or 0 in a small computer.
const BLOCK_WORD: u64 = 160;
const BLOCK: u64 = 1664 << 20;
const BLOCK_WORDS: usize = 64 << 17;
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
impl Derive for Kernel {
    fn derive(&mut self, secret: &[u8], salt: &[u8; 32]) -> Result<Secret, Fault> {
        auth_tpm::derive(secret, salt)
    }
}
impl Tpm for Kernel {
    fn run(&mut self, op: Op, request: &[u8], reply: &mut [u8]) -> Result<(), Fault> {
        let during = if op == Op::Unseal {
            self.0
        } else {
            During::Nothing
        };
        let line = Line::new(entropy);
        Keyed(Watched {
            line,
            during,
            asked: 0,
        })
        .run(op, request, reply)
    }
}

/// Public and always the same, so a TEST only.
fn entropy() -> Result<Entropy, Fault> {
    let mut out = Entropy::new([0; ENTROPY]);
    Drbg::from_entropy(b"public TEST entropy of a session").fill(&mut out[..]);
    Ok(out)
}

struct Watched {
    line: Line,
    during: During,
    asked: u32,
}
impl Link for Watched {
    fn begin(&mut self, op: Op, request: &[u8]) -> Result<(), Fault> {
        self.line.begin(op, request)?;
        if self.during == During::Lock {
            support::put(PASSED, support::word(PASSED) | LOCK_NOW);
        }
        Ok(())
    }
    fn next(&mut self, look: &mut Look) -> Result<(), Fault> {
        self.line.next(look)?;
        self.asked += 1;
        // The session and the keys are in the TPM, and the kernel waits for an answer.
        if self.during == During::Exit && self.asked == 2 {
            // The derivation wiped its own work, and the kernel has to find something to wipe.
            block();
            native::exit(0);
        }
        Ok(())
    }
    fn answer(&mut self, number: u64, bytes: &[u8]) -> Result<(), Fault> {
        self.line.answer(number, bytes)
    }
    fn abandon(&mut self) {
        self.line.abandon();
    }
    fn entropy(&mut self) -> Result<Entropy, Fault> {
        self.line.entropy()
    }
}

fn case(number: u64, passed: bool) {
    if !passed {
        native::exit(10 + number);
    }
    support::put(PASSED, support::word(PASSED) | 1 << number);
    // Nothing to collect: a call at which the kernel sees the word.
    let _ = native::auth_tpm_look(Op::Unseal as u64, &mut [0; LOOK]);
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

/// The first question of `op`, which was handed over before.
fn question(op: Op) -> Result<Look, Call> {
    let mut look = Look::new();
    loop {
        match native::auth_tpm_look(op as u64, &mut look.0) {
            Ok(_) => return Ok(look),
            Err(error) if error.is_again() => {
                let _ = native::yield_now();
            }
            Err(error) => return Err(error),
        }
    }
}

/// Refused with -3, and the question and its answer are still open. Another number
/// changes nothing, and an answer of another length ends the operation.
fn bad_pointers() -> bool {
    // Not mapped, in the kernel half, and past the end of the address space.
    let bad = [0, 0xffff_8000_0000_0000, u64::MAX - 7, BLOCK];
    let request = Op::Unseal.keyed_request().len();
    let refused = bad.map(|pointer| at(pointer, Op::Unseal, request, 0)) == [-3; 4];
    let op = Op::Pcrs as u64;
    if !refused || native::auth_tpm_submit(op, &[]).is_err() {
        return false;
    }
    while at(bad[0], Op::Pcrs, LOOK, 1) == -8 {
        let _ = native::yield_now();
    }
    let Ok(look) = question(Op::Pcrs) else {
        return false;
    };
    let number = look.number();
    bad.map(|pointer| at(pointer, Op::Pcrs, LOOK, 1)) == [-3; 4]
        && bad.map(|pointer| at(pointer, Op::Pcrs, 1, 2)) == [-3; 4]
        && native::auth_tpm_answer(op, number + 1, &[0]) == Err(Call::Kernel(-1))
        && question(Op::Pcrs).is_ok_and(|again| again.number() == number)
        && native::auth_tpm_answer(op, number, &[0]) == Ok(())
        && question(Op::Pcrs).is_err()
}

/// The whole block starts empty and is ours to write. What this leaves in it, the kernel has
/// to wipe. A computer without room for it has no block.
fn block() -> bool {
    let address = support::word(BLOCK_WORD);
    if address != BLOCK {
        return address == 0;
    }
    // SAFETY: The kernel gave this process exactly these 64 MiB and nobody else has them.
    let block = unsafe { core::slice::from_raw_parts_mut(address as *mut u64, BLOCK_WORDS) };
    if block.iter().any(|word| *word != 0) {
        return false;
    }
    for (index, word) in block.iter_mut().enumerate() {
        *word = !(index as u64);
    }
    // No two addresses are the same memory.
    core::hint::black_box(&*block)
        .iter()
        .enumerate()
        .all(|(index, word)| *word == !(index as u64))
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
        unknown(Op::Interval as u64 + 1, &[]) && unknown(Op::EpochRead as u64, &[EPOCHS]),
    );
    let first = native::auth_tpm_submit(Op::Pcrs as u64, &[]);
    let busy = |result| result == Some(Call::Kernel(-7));
    let second = submit(Op::Pcrs as u64, &[]);
    // It is as busy while the kernel waits for an answer.
    let open = question(Op::Pcrs).is_ok();
    let third = submit(Op::Pcrs as u64, &[]);
    // Without an answer the time of the operation ends. Its end can still be collected,
    // and then the TPM is free again.
    while question(Op::Pcrs).is_ok() {}
    let free = native::auth_tpm_submit(Op::Pcrs as u64, &[]).is_ok();
    let next = question(Op::Pcrs)
        .and_then(|look| native::auth_tpm_answer(Op::Pcrs as u64, look.number(), &[]));
    let ends = free && next.is_ok() && question(Op::Pcrs).is_err();
    case(
        5,
        first.is_ok() && busy(second) && open && busy(third) && ends,
    );
    case(6, bad_pointers());
    case(10, block());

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
    let wrong = unlock(&mut tpm, &set.slots(), b"wrong").err();
    case(11, wrong == Some(Error::WrongSecret));
    let _ = unlock(&mut Kernel(During::Exit), &set.slots(), SECRET);
    native::exit(18);
}
