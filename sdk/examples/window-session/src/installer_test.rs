//! TEST only: init's side of an installer start without a person. It asks for one
//! known test disk; `tools/run_installer_kernel.py` decides which disk says to be that.
use super::{fail, native, support, ChildProcess, Handle};
use nieuw_os_sdk_runtime::Error;

const TARGET: &[u8] = b"BARYON-TEST-TARGET";
const OTHER: &[u8] = b"BARYON-TEST-OTHER";
/// The probe first tries what it may not do yet.
const DELAY: u64 = 300;
/// Between two questions, so that the probe can end before the answer is fetched.
const AGAIN: u64 = 100;
const GIVEN: Result<(), Error> = Err(Error::Kernel(-17));
/// Sectors of the target, and the sizes that choose another order of questions.
const SECTORS: u64 = 1000;
const SPOILED: u64 = 1024 * 1024 * 1024 / 512 / 2;
const OTHER_FIRST: u64 = SPOILED / 2;

#[derive(Default)]
pub struct Test {
    done: bool,
    next: u64,
}
impl Test {
    pub fn step(&mut self, ticks: u64) {
        let name = support::word(752);
        if self.done || name == 0 || ticks < DELAY.max(self.next) {
            return;
        }
        let installer =
            ChildProcess::from_handle(Handle::from_raw(name).unwrap_or_else(|_| fail(61)));
        let bad =
            || [&[][..], &[b'x'; 65]].map(|identity| native::grant_install(installer, identity));
        let sectors = support::word(SECTORS);
        // -5 to everything: the medium has no token, so no question is even read.
        let refused = Err(Error::Kernel(-5));
        if self.next == 0
            && bad() != [Err(Error::Kernel(-1)); 2]
            && (bad() != [refused; 2] || native::grant_install(installer, TARGET) != refused)
        {
            fail(62);
        }
        // Between the first answer and this question the right was given.
        if self.next != 0
            && sectors == OTHER_FIRST
            && (bad() != [GIVEN; 2] || native::grant_install(installer, OTHER) != GIVEN)
        {
            fail(64);
        }
        let mut result = native::grant_install(installer, TARGET);
        if result.is_err_and(|e| e.is_again()) {
            if sectors != SPOILED {
                self.next = ticks + AGAIN;
                return;
            }
            // A bad question closes the good one before it.
            if bad() != [Err(Error::Kernel(-1)); 2] {
                fail(65);
            }
            result = native::grant_install(installer, TARGET);
        }
        self.done = true;
        // One answer in one start, whatever it was.
        for identity in [TARGET, OTHER] {
            match native::grant_install(installer, identity) {
                again if result.is_ok() && again == GIVEN => {}
                Err(e) if result.is_err() && !e.is_again() && Err(e) != GIVEN => {}
                _ => fail(63),
            }
        }
    }
}
