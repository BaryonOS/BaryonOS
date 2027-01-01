//! The link of this process with the TPM operations of the kernel: syscall 0x94. Nothing
//! that passes here is secret; `auth_core::keyed` holds the session and its secrets.
//! Beside it the memory for the derivation, which the kernel gives this process alone
//! (kernel/src/m2/m3/derivation.rs).
use crate::support;
use auth_core::derive;
use auth_core::keyed::{Link, Look, ENTROPY};
use auth_core::protector::{Fault, Op, Secret};
use nieuw_os_sdk_runtime::{native, Error};
use zeroize::Zeroizing;

pub type Entropy = Zeroizing<[u8; ENTROPY]>;

pub struct Line {
    entropy: fn() -> Result<Entropy, Fault>,
    op: u64,
    /// The last question.
    number: u64,
}
impl Line {
    pub fn new(entropy: fn() -> Result<Entropy, Fault>) -> Self {
        Self {
            entropy,
            op: 0,
            number: 0,
        }
    }
}
impl Link for Line {
    fn begin(&mut self, op: Op, request: &[u8]) -> Result<(), Fault> {
        self.op = op as u64;
        loop {
            match native::auth_tpm_submit(self.op, request) {
                // After a lock the keys of the lost operation are still being flushed.
                Err(Error::Kernel(-7)) => {
                    native::yield_now().map_err(|_| Fault::Unavailable)?;
                }
                // Known before the TPM gets anything.
                Err(Error::Kernel(-5)) => return Err(Fault::OtherStart),
                Err(Error::Kernel(-13)) => return Err(Fault::SignedIn),
                result => return result.map_err(|_| Fault::Unavailable),
            }
        }
    }
    fn next(&mut self, look: &mut Look) -> Result<(), Fault> {
        loop {
            match native::auth_tpm_look(self.op, &mut look.0) {
                Ok(result) => {
                    self.number = look.number();
                    return result.map_err(Fault::Refused);
                }
                Err(error) if error.is_again() => {
                    let now = native::monotonic_ticks().map_err(|_| Fault::Unavailable)?;
                    let _ = native::ipc_wait(&[], now + 1);
                }
                Err(Error::Kernel(-5)) => return Err(Fault::OtherStart),
                Err(Error::Kernel(-13)) => return Err(Fault::SignedIn),
                Err(Error::Kernel(-12)) => return Err(Fault::Absent),
                Err(_) => return Err(Fault::Unavailable),
            }
        }
    }
    fn answer(&mut self, number: u64, bytes: &[u8]) -> Result<(), Fault> {
        native::auth_tpm_answer(self.op, number, bytes).map_err(|_| {
            self.abandon();
            Fault::Unavailable
        })
    }
    fn abandon(&mut self) {
        let _ = native::auth_tpm_answer(self.op, self.number, &[]);
        // Until its end is collected the kernel takes no other operation.
        let _ = self.next(&mut Look::new());
    }
    fn entropy(&mut self) -> Result<Entropy, Fault> {
        (self.entropy)()
    }
}

/// The startup word with the address of the memory, or 0 in a computer with too little.
pub const BLOCK: u64 = 160;

pub fn roomy() -> bool {
    support::word(BLOCK) != 0
}

/// The library leaves copies of the password on the stack, and the wait for the TPM and the disk
/// comes after this. So they go here, below this frame, which holds none.
#[inline(never)]
pub fn derive(secret: &[u8], salt: &[u8; 32]) -> Result<Secret, Fault> {
    let key = work(secret, salt);
    native::erase_stack();
    key
}

/// Called from one place at a time: the memory has no other user.
#[inline(never)]
fn work(secret: &[u8], salt: &[u8; 32]) -> Result<Secret, Fault> {
    let address = support::word(BLOCK);
    if address == 0 {
        return Err(Fault::LittleMemory);
    }
    // SAFETY: The kernel gave this process alone `BLOCKS` KiB at this address, aligned to 2 MiB,
    // writable and first wiped. Every bit pattern is a block, this process has one thread and
    // the reference ends with this call.
    let memory = unsafe { core::slice::from_raw_parts_mut(address as *mut _, derive::BLOCKS) };
    derive::key(secret, salt, memory).ok_or(Fault::LittleMemory)
}
