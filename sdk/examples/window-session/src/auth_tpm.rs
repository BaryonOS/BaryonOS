//! The link of this process with the TPM operations of the kernel: syscall 0x94. Nothing
//! that passes here is secret; `auth_core::keyed` holds the session and its secrets.
use auth_core::keyed::{Link, Look, ENTROPY};
use auth_core::protector::{Fault, Op};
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
