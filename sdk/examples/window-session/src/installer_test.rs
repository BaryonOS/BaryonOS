//! TEST only: init's side of an installer start without a person. It asks for one
//! known test disk; `tools/run_installer_kernel.py` decides which disk says to be that.
use super::{fail, native, support, ChildProcess, Handle};
use nieuw_os_sdk_runtime::Error;

const TARGET: &[u8] = b"BARYON-TEST-TARGET";
/// The probe first tries what it may not do yet.
const DELAY: u64 = 300;
/// Between two questions, so that the probe can end before the answer is fetched.
const AGAIN: u64 = 100;

#[derive(Default)]
pub struct Test {
    done: bool,
    next: u64,
}
impl Test {
    pub fn step(&mut self, ticks: u64) {
        let name = support::word(712);
        if self.done || name == 0 || ticks < DELAY.max(self.next) {
            return;
        }
        let installer =
            ChildProcess::from_handle(Handle::from_raw(name).unwrap_or_else(|_| fail(61)));
        for bad in [&[][..], &[b'x'; 65]] {
            if native::grant_install(installer, bad) != Err(Error::Kernel(-1)) {
                fail(62);
            }
        }
        let result = native::grant_install(installer, TARGET);
        if result.is_err_and(|e| e.is_again()) {
            self.next = ticks + AGAIN;
            return;
        }
        self.done = true;
        // One answer in one start, whatever it was.
        for identity in [TARGET, b"BARYON-TEST-OTHER"] {
            match native::grant_install(installer, identity) {
                Err(e) if !e.is_again() => {}
                _ => fail(63),
            }
        }
    }
}
