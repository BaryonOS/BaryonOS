//! The decisions behind syscall `0x94 AUTH_TPM(op, pointer, length, 0, phase, 0)`,
//! pure so the host tests them. The kernel file `tpm_auth.rs` only copies
//! memory and moves the commands of the operation to the TPM.
//!
//! Phase 0 submits the request, phase 1 collects the reply. The result is 0,
//! the positive response code of a TPM that refused, or a [`Denied`] code.
//! Lengths are fixed per operation. There is one operation at a time; it
//! belongs to one AUTH instance in one lock epoch. From its deadline on its
//! result is `Unavailable`, which AUTH still has to collect before it can
//! submit again. If it still runs then, it first removes its objects from the
//! TPM: some ticks, or up to about 2 s for each command of a slow TPM.
use crate::auth_signal::Holder;

/// 10 s at 100 Hz, from the submit to the collected reply.
pub const TOTAL_TICKS: u64 = 1_000;

/// 50 ms before a command that the TPM did not start is sent again. A hundred quick repeats can
/// be over before a TPM that spares its memory accepts a write.
pub const AGAIN_TICKS: u64 = 5;

/// The values are those of the kernel's call errors (`capability_core::Error`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i64)]
pub enum Denied {
    /// Unknown operation or phase, a non-zero unused argument, or a request
    /// that no TPM can take.
    Invalid = -1,
    /// The user memory is not the caller's.
    Fault = -3,
    /// Nothing of this caller to collect.
    Nothing = -4,
    /// Not the AUTH instance, or no enrolment right.
    Access = -5,
    Busy = -7,
    /// Not finished: collect again.
    Again = -8,
    /// The TPM is quarantined, or did not finish in time. The operation can have
    /// taken effect.
    Unavailable = -9,
    Length = -11,
    /// This computer started without a TPM. Nothing was sent.
    Absent = -12,
    /// Someone signed in, so the enrolment right is over until the next start.
    SignedIn = -13,
}

/// The fixed lengths of one operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lengths {
    pub request: usize,
    /// A question or the end of the operation, always the whole form.
    pub reply: usize,
    /// The longest answer to a question.
    pub answer: usize,
}

/// The Name of a PAK as the TPM computes it: the hash algorithm and the SHA-256 of its area.
pub type PakName = [u8; 34];

/// What the kernel must copy, in full or not at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Copy {
    Request,
    Reply,
    /// AUTH answers the question with this number.
    Answer(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Reply,
    Refused(u32),
    Unavailable,
    Absent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Queued,
    Running,
    /// Runs, and waits for the answer of AUTH. No command is under way.
    Asking,
    Done(Outcome),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Operation {
    number: u64,
    /// None: discarded, runs only to its end.
    holder: Option<Holder>,
    deadline: u64,
    stop: bool,
    stage: Stage,
}

/// Operations that create keys or sign/remove without a stored approval need enrolment.
/// Confirmed ordinary account changes keep their separate rule in [`changes`].
pub const fn enrols(number: u64) -> bool {
    matches!(number, 2 | 3 | 4 | 7 | 8 | 10 | 14 | 19 | 20 | 21)
}

/// The TPM accepts this operation only with the right password of an account, or it gives
/// the share of the security keys.
pub const fn signs_in(number: u64) -> bool {
    matches!(number, 9 | 15)
}

/// What a change of an existing account takes: a new PAK, sealing, the change itself and the
/// check of its result. Nothing that the first ones make has an approval, and the change
/// signs only after the TPM verified what is stored. So they need no enrolment right, but a
/// confirmed ordinary start.
pub const fn changes(number: u64) -> bool {
    matches!(number, MAKE_PAK | 7 | 12 | 14 | 16 | REPLACE)
}
/// Makes a PAK.
pub const MAKE_PAK: u64 = 2;
/// Signs with a new PAK, which the kernel must have seen made.
pub const REPLACE: u64 = 18;

/// All that a recovery environment has: reading the PCRs and an epoch counter, sealing the
/// same `U` under a new password, and renewing the approvals and the mark. An ordinary
/// `Mark` would sign there what no start has proved.
pub const fn in_recovery(number: u64, pcr7: Pcr7) -> bool {
    match pcr7 {
        _ if matches!(number, 1 | 6 | 7 | 11 | 12) => true,
        Pcr7::Unchecked => false,
        _ if unregistered_only(number) => matches!(pcr7, Pcr7::Unregistered),
        _ => makes_keys(number) || checked_only(number),
    }
}
/// Only a recovery environment has these: renewing, and checking the result; for a PCR 7 that the
/// loader checked also approving it, new keys for an account, room in the TPM, and the proof.
const fn renews(number: u64) -> bool {
    matches!(number, 11 | 12) || checked_only(number)
}
/// What a recovery environment has only when the loader checked the PCR 7 of this start
/// (ADR-O2-RECOVERY-20261210, amendments of 1 January 2027): these four, and the operations that
/// make the keys for the second of them.
const fn checked_only(number: u64) -> bool {
    matches!(number, 17 | 19) || unregistered_only(number)
}
/// Of those, what has no purpose in a TPM with a complete registration.
const fn unregistered_only(number: u64) -> bool {
    matches!(number, 20 | 21)
}
const fn makes_keys(number: u64) -> bool {
    matches!(number, 2..=5)
}

/// What the loader says of the PCR 7 of a recovery start. It made the check, or there is none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pcr7 {
    Unchecked,
    /// In a TPM with a complete registration.
    Registered,
    /// In one without.
    Unregistered,
}

pub struct AuthTpm {
    /// This kernel is a recovery environment.
    recovery: bool,
    pcr7: Pcr7,
    /// The TPM said that this start is of the kind that this kernel is for.
    fits: Option<bool>,
    /// A confirmed ordinary start, in a kernel that changes accounts.
    confirmed: bool,
    enroller: Option<u64>,
    /// Someone signed in: the enrolment right is worth nothing until the next start.
    signed_in: bool,
    operation: Option<Operation>,
    polled: Option<u64>,
    /// No look at the TPM before this tick, unless the operation must stop.
    again: u64,
}

impl AuthTpm {
    pub const fn new(recovery: bool) -> Self {
        Self {
            recovery,
            pcr7: Pcr7::Unchecked,
            fits: None,
            confirmed: false,
            enroller: None,
            signed_in: false,
            operation: None,
            polled: None,
            again: 0,
        }
    }

    /// Before AUTH runs: with a PCR 7 that the loader checked, whether this TPM has a complete
    /// registration.
    pub fn handed_over(&mut self, registered: Option<bool>) {
        self.pcr7 = match registered {
            None => Pcr7::Unchecked,
            Some(true) => Pcr7::Registered,
            Some(false) => Pcr7::Unregistered,
        };
    }

    /// Kernel launch path of AUTH: the only source of the enrolment right. A
    /// launch without it takes the right from the earlier instance.
    pub fn launched(&mut self, pid: u64, enrol: bool) {
        self.enroller = enrol.then_some(pid);
    }

    /// Nobody asked the TPM yet which start this is, or it did not answer. No command of
    /// AUTH goes out before the kernel has read it.
    pub fn start_unknown(&self) -> bool {
        self.fits.is_none()
    }

    /// The TPM said that this start is of the kind that this kernel is for.
    pub fn start_fits(&self) -> bool {
        self.fits == Some(true)
    }

    /// What PCR 13 says of this start, read by the kernel. Only a recovery environment in a
    /// recovery start has the call, and only another kernel in another start. It is final:
    /// no process can extend PCR 13, and an extend never leads back.
    ///
    /// `confirmed`: it is the value of a confirmed ordinary start, and this kernel changes
    /// accounts. Before this reading nothing is changed.
    pub fn start_known(&mut self, recovery_start: bool, confirmed: bool) -> bool {
        if self.fits.is_none() {
            self.confirmed = confirmed && !recovery_start && !self.recovery;
        }
        *self.fits.get_or_insert(recovery_start == self.recovery)
    }

    /// The whole call. `holder` is the calling process if it is the AUTH
    /// instance, `lengths` those of operation `args[0]` if it exists. State
    /// changes only after `copy` succeeded.
    pub fn call(
        &mut self,
        holder: Option<Holder>,
        args: [u64; 6],
        lengths: Option<Lengths>,
        now: u64,
        copy: impl FnOnce(Copy) -> Result<(), Denied>,
    ) -> i64 {
        self.checked(holder, args, lengths, now, copy)
            .unwrap_or_else(|denied| denied as i64)
    }

    fn checked(
        &mut self,
        holder: Option<Holder>,
        args: [u64; 6],
        lengths: Option<Lengths>,
        now: u64,
        copy: impl FnOnce(Copy) -> Result<(), Denied>,
    ) -> Result<i64, Denied> {
        // First: another process gets one answer, whatever it passes.
        let holder = holder.ok_or(Denied::Access)?;
        let [number, _, length, question, phase @ 0..=2, 0] = args else {
            return Err(Denied::Invalid);
        };
        if question != 0 && phase != 2 {
            return Err(Denied::Invalid);
        }
        let lengths = lengths.ok_or(Denied::Invalid)?;
        let offered = if self.recovery {
            in_recovery(number, self.pcr7)
        } else {
            !renews(number) && !matches!(number, 16 | REPLACE)
        };
        if !(self.confirmed && changes(number)) {
            if !offered || enrols(number) && self.enroller != Some(holder.pid) {
                return Err(Denied::Access);
            }
            if enrols(number) && self.signed_in {
                return Err(Denied::SignedIn);
            }
        }
        let runs = matches!(
            self.stage(),
            Some(Stage::Queued | Stage::Running | Stage::Asking)
        );
        if self.fits == Some(false) && !runs {
            self.operation = None;
            return Err(Denied::Access);
        }
        let fits = match phase {
            0 => length == lengths.request as u64,
            1 => length == lengths.reply as u64,
            _ => length <= lengths.answer as u64,
        };
        if !fits {
            return Err(Denied::Length);
        }
        if phase == 0 {
            if self.operation.is_some() {
                return Err(Denied::Busy);
            }
            copy(Copy::Request)?;
            self.operation = Some(Operation {
                number,
                holder: Some(holder),
                deadline: now.saturating_add(TOTAL_TICKS),
                stop: false,
                stage: Stage::Queued,
            });
            return Ok(0);
        }
        let operation = self
            .operation
            .filter(|o| o.holder == Some(holder) && o.number == number)
            .ok_or(Denied::Nothing)?;
        if phase == 2 {
            if operation.stage != Stage::Asking || operation.stop {
                return Err(Denied::Nothing);
            }
            copy(Copy::Answer(question))?;
            self.begin();
            return Ok(0);
        }
        let result = match operation.stage {
            Stage::Queued | Stage::Running => return Err(Denied::Again),
            // The end of the operation comes, and only that one may be collected.
            Stage::Asking if operation.stop => return Err(Denied::Again),
            // The question stays open: only an answer or the end closes it.
            Stage::Asking => {
                let copied = copy(Copy::Reply);
                if copied == Err(Denied::Again) {
                    // The kernel cannot show it and gave the operation up: its end comes.
                    self.begin();
                }
                return copied.map(|()| 0);
            }
            Stage::Done(Outcome::Reply) => match copy(Copy::Reply) {
                Err(Denied::Unavailable) => Denied::Unavailable as i64,
                copied => copied.map(|()| 0)?,
            },
            Stage::Done(Outcome::Refused(code)) => i64::from(code),
            Stage::Done(Outcome::Unavailable) => Denied::Unavailable as i64,
            Stage::Done(Outcome::Absent) => Denied::Absent as i64,
        };
        self.operation = None;
        Ok(result)
    }

    /// Before every selection of a process: an operation whose AUTH instance
    /// or lock epoch is gone is discarded, one past its deadline is over. One
    /// that runs must first take its keys out of the TPM, see [`Self::stop`].
    pub fn supervise(&mut self, current: Option<Holder>, now: u64) {
        let Some(operation) = &mut self.operation else {
            return;
        };
        if operation.holder != current {
            operation.holder = None;
        }
        if operation.holder.is_some() && now < operation.deadline {
            return;
        }
        operation.stop = true;
        if !matches!(operation.stage, Stage::Running | Stage::Asking) {
            self.finish(Outcome::Unavailable);
        }
    }

    /// An operation waits for the TPM.
    pub fn queued(&self) -> bool {
        self.stage() == Some(Stage::Queued)
    }

    /// The TPM works on the queued operation from here on.
    pub fn begin(&mut self) {
        if let Some(operation) = &mut self.operation {
            operation.stage = Stage::Running;
        }
    }

    /// The running operation waits for an answer of AUTH.
    pub fn asks(&mut self) {
        if let Some(operation) = &mut self.operation {
            operation.stage = Stage::Asking;
        }
    }

    /// Whether to look at the TPM now: once per tick, not at every selection
    /// of a process, because one look takes many slow device accesses.
    pub fn due(&mut self, now: u64) -> bool {
        (now >= self.again || self.stop()) && self.polled.replace(now) != Some(now)
    }

    /// The TPM asked for the last command again.
    pub fn pause(&mut self, now: u64) {
        self.again = now.saturating_add(AGAIN_TICKS);
    }

    /// The running operation must send nothing more than its flushes.
    pub fn stop(&self) -> bool {
        self.operation.is_none_or(|operation| operation.stop)
    }

    pub fn deadline(&self) -> u64 {
        self.operation.map_or(0, |operation| operation.deadline)
    }

    /// Nothing of the operation is left in the TPM, or the TPM is lost.
    pub fn finish(&mut self, outcome: Outcome) {
        // Only a refusal says that the password was wrong. A discarded or late exchange
        // ends as `Unavailable`, also after the TPM accepted it. What was still queued never
        // reached the TPM, and what was done has already counted.
        let refused = matches!(outcome, Outcome::Refused(_) | Outcome::Absent);
        let sent = |o: Operation| matches!(o.stage, Stage::Running | Stage::Asking);
        if !refused
            && self
                .operation
                .is_some_and(|o| signs_in(o.number) && sent(o))
        {
            self.signed_in = true;
        }
        self.operation = self.operation.filter(|o| o.holder.is_some());
        if let Some(operation) = &mut self.operation {
            operation.stage = Stage::Done(if operation.stop {
                Outcome::Unavailable
            } else {
                outcome
            });
        }
    }

    /// Whether the kernel still needs the request and the reply. If not, it
    /// erases them at once.
    pub fn needs_data(&self) -> bool {
        matches!(
            self.stage(),
            Some(Stage::Queued | Stage::Running | Stage::Asking | Stage::Done(Outcome::Reply))
        )
    }

    fn stage(&self) -> Option<Stage> {
        self.operation.map(|operation| operation.stage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth_signal::{auth_slot, AuthSignal, Caller, KEY_SLOT};
    extern crate std;
    use std::vec::Vec;

    const PCRS: u64 = 1;
    const SEAL: u64 = 7;
    const UNSEAL: u64 = 9;
    const SLOT: usize = auth_slot(false);
    const AUTH: Caller = Caller {
        slot: SLOT,
        pid: 40,
        live: true,
    };
    const NEXT: Caller = Caller { pid: 41, ..AUTH };

    /// The kernel's state and what it copied.
    struct Machine {
        signal: AuthSignal,
        tpm: AuthTpm,
        copies: Vec<Copy>,
        fault: Option<Denied>,
    }
    impl Machine {
        fn new(enrol: bool) -> Self {
            let mut signal = AuthSignal::new(SLOT);
            signal.launched(KEY_SLOT, 2);
            signal.launched(SLOT, AUTH.pid);
            let mut tpm = AuthTpm::new(false);
            tpm.launched(AUTH.pid, enrol);
            Self {
                signal,
                tpm,
                copies: Vec::new(),
                fault: None,
            }
        }
        fn call(&mut self, caller: Caller, args: [u64; 6], now: u64) -> i64 {
            let lengths = match args[0] {
                PCRS => Some((0, 64)),
                SEAL => Some((96, 370)),
                UNSEAL => Some((866, 32)),
                _ => None,
            }
            .map(|(request, reply)| Lengths {
                request,
                reply,
                answer: 100,
            });
            let (copies, fault) = (&mut self.copies, self.fault);
            let holder = self.signal.held_by(caller);
            self.tpm.call(holder, args, lengths, now, |copy| {
                if let Some(fault) = fault {
                    return Err(fault);
                }
                copies.push(copy);
                Ok(())
            })
        }
        fn submit(&mut self, now: u64) -> i64 {
            self.call(AUTH, [UNSEAL, 4096, 866, 0, 0, 0], now)
        }
        fn collect(&mut self, caller: Caller, now: u64) -> i64 {
            self.call(caller, [UNSEAL, 4096, 32, 0, 1, 0], now)
        }
        fn supervise(&mut self, now: u64) {
            self.tpm.supervise(self.signal.holder(), now);
        }
        /// An unseal that runs since tick 0.
        fn running() -> Self {
            let mut m = Self::new(false);
            assert_eq!(m.submit(0), 0);
            assert!(m.tpm.queued());
            m.tpm.begin();
            m
        }
    }

    #[test]
    fn a_reply_is_delivered_once() {
        let mut m = Machine::running();
        assert_eq!(m.collect(AUTH, 1), Denied::Again as i64);
        m.supervise(1);
        assert!(!m.tpm.stop());
        m.tpm.finish(Outcome::Reply);
        assert!(m.tpm.needs_data());
        assert_eq!(m.collect(AUTH, 2), 0);
        assert_eq!(m.copies, [Copy::Request, Copy::Reply]);
        assert!(!m.tpm.needs_data());
        assert_eq!(m.collect(AUTH, 3), Denied::Nothing as i64);
        assert_eq!(m.submit(4), 0);
    }

    #[test]
    fn a_question_waits_for_its_answer_and_no_longer_than_the_operation() {
        let answer = |m: &mut Machine, caller, length, now| {
            m.call(caller, [UNSEAL, 4096, length, 5, 2, 0], now)
        };
        let mut m = Machine::running();
        // The TPM works, so there is nothing to answer.
        assert_eq!(answer(&mut m, AUTH, 64, 1), Denied::Nothing as i64);
        m.tpm.asks();
        assert_eq!(m.submit(1), Denied::Busy as i64);
        assert_eq!(answer(&mut m, NEXT, 64, 1), Denied::Access as i64);
        assert_eq!(answer(&mut m, AUTH, 101, 1), Denied::Length as i64);
        // Looking again changes nothing, and a failed copy leaves the question open.
        assert_eq!([m.collect(AUTH, 1), m.collect(AUTH, 1)], [0, 0]);
        m.fault = Some(Denied::Fault);
        assert_eq!(answer(&mut m, AUTH, 64, 1), Denied::Fault as i64);
        m.fault = None;
        assert!(m.tpm.needs_data());
        assert_eq!(answer(&mut m, AUTH, 64, 1), 0);
        assert_eq!(
            m.copies,
            [Copy::Request, Copy::Reply, Copy::Reply, Copy::Answer(5)]
        );
        assert_eq!(m.collect(AUTH, 2), Denied::Again as i64);
        m.tpm.finish(Outcome::Reply);
        assert_eq!(answer(&mut m, AUTH, 64, 3), Denied::Nothing as i64);
        assert_eq!(m.collect(AUTH, 3), 0);
        // Only an answer names a question.
        for phase in [0, 1, 3] {
            let args = [UNSEAL, 4096, 32, 5, phase, 0];
            assert_eq!(m.call(AUTH, args, 4), Denied::Invalid as i64);
        }

        // Without an answer the end comes as for a TPM that does not answer.
        let mut m = Machine::running();
        m.tpm.asks();
        m.supervise(1);
        assert!(!m.tpm.stop());
        let late = m.tpm.deadline();
        m.supervise(late);
        assert!(m.tpm.stop());
        assert_eq!(answer(&mut m, AUTH, 64, late), Denied::Nothing as i64);
        // The end is still collected, or every later operation would be busy.
        assert_eq!(m.collect(AUTH, late), Denied::Again as i64);
        m.tpm.finish(Outcome::Unavailable);
        assert_eq!(m.submit(late), Denied::Busy as i64);
        assert_eq!(m.collect(AUTH, late), Denied::Unavailable as i64);
        assert_eq!(m.submit(late), 0);
        // A question that the kernel cannot show ends the operation, and that is collected.
        let mut m = Machine::running();
        m.tpm.asks();
        m.fault = Some(Denied::Again);
        assert_eq!(m.collect(AUTH, 1), Denied::Again as i64);
        m.fault = None;
        assert_eq!(answer(&mut m, AUTH, 64, 1), Denied::Nothing as i64);
        assert_eq!(m.collect(AUTH, 1), Denied::Again as i64);
        m.tpm.finish(Outcome::Unavailable);
        assert_eq!(m.collect(AUTH, 2), Denied::Unavailable as i64);
        assert_eq!(m.submit(2), 0);
        // Nor does an end that it cannot show.
        m.tpm.begin();
        m.tpm.finish(Outcome::Reply);
        m.fault = Some(Denied::Unavailable);
        assert_eq!(m.collect(AUTH, 3), Denied::Unavailable as i64);
        m.fault = None;
        assert_eq!(m.submit(3), 0);
        // Nor does the question stay for the next instance.
        let mut m = Machine::running();
        m.tpm.asks();
        m.tpm.supervise(None, 1);
        assert!(m.tpm.stop());
    }

    #[test]
    fn only_the_live_auth_instance_may_call() {
        let others = [
            Caller {
                slot: KEY_SLOT,
                pid: 2,
                live: true,
            },
            Caller {
                slot: 0,
                pid: 1,
                live: true,
            },
            Caller { slot: 0, ..AUTH },
            Caller {
                live: false,
                ..AUTH
            },
            NEXT,
        ];
        for caller in others {
            let mut m = Machine::new(true);
            // One answer for a good call and for nonsense.
            for args in [[UNSEAL, 4096, 866, 0, 0, 0], [99, 0, 1, 2, 3, 4]] {
                assert_eq!(m.call(caller, args, 0), Denied::Access as i64);
            }
            assert!(!m.tpm.queued() && m.copies.is_empty());
            // Nor may it take the result of the AUTH instance.
            let mut m = Machine::running();
            m.tpm.finish(Outcome::Reply);
            assert_eq!(m.collect(caller, 1), Denied::Access as i64);
            assert_eq!(m.copies, [Copy::Request]);
        }
    }

    #[test]
    fn malformed_calls_change_nothing() {
        let mut m = Machine::new(true);
        for (args, denied) in [
            ([0, 4096, 0, 0, 0, 0], Denied::Invalid),
            ([10, 4096, 0, 0, 0, 0], Denied::Invalid),
            ([u64::MAX, 4096, 0, 0, 0, 0], Denied::Invalid),
            ([UNSEAL, 4096, 866, 1, 0, 0], Denied::Invalid),
            ([UNSEAL, 4096, 866, 0, 3, 0], Denied::Invalid),
            ([UNSEAL, 4096, 866, 0, 0, 1], Denied::Invalid),
            ([UNSEAL, 4096, 865, 0, 0, 0], Denied::Length),
            ([UNSEAL, 4096, 867, 0, 0, 0], Denied::Length),
            ([UNSEAL, 4096, (1 << 32) + 866, 0, 0, 0], Denied::Length),
            ([UNSEAL, 4096, 866, 0, 1, 0], Denied::Length),
            ([PCRS, 4096, 1, 0, 0, 0], Denied::Length),
        ] {
            assert_eq!(m.call(AUTH, args, 0), denied as i64, "{args:?}");
        }
        assert!(!m.tpm.queued() && m.copies.is_empty());
    }

    #[test]
    fn a_second_submit_is_busy_until_the_first_is_collected() {
        let mut m = Machine::new(false);
        assert_eq!(m.submit(0), 0);
        assert_eq!(m.submit(0), Denied::Busy as i64);
        m.tpm.begin();
        assert_eq!(m.submit(1), Denied::Busy as i64);
        m.tpm.finish(Outcome::Reply);
        assert_eq!(m.submit(2), Denied::Busy as i64);
        assert_eq!(m.copies, [Copy::Request]);
        // Another operation number does not name this result.
        assert_eq!(
            m.call(AUTH, [PCRS, 4096, 64, 0, 1, 0], 2),
            Denied::Nothing as i64
        );
        assert_eq!(m.collect(AUTH, 2), 0);
    }

    #[test]
    fn a_failed_copy_changes_nothing() {
        let mut m = Machine::new(false);
        m.fault = Some(Denied::Fault);
        assert_eq!(m.submit(0), Denied::Fault as i64);
        assert!(!m.tpm.needs_data());
        m.fault = None;
        assert_eq!(m.submit(0), 0);
        m.tpm.begin();
        m.tpm.finish(Outcome::Reply);
        m.fault = Some(Denied::Fault);
        assert_eq!(m.collect(AUTH, 1), Denied::Fault as i64);
        m.fault = None;
        assert_eq!(m.collect(AUTH, 1), 0);
    }

    /// AUTH ends, is replaced, or the lock epoch changes.
    #[test]
    fn a_lost_holder_discards_the_operation() {
        let changes: [fn(&mut Machine); 3] = [
            |m| _ = m.signal.retired(SLOT),
            |m| _ = m.signal.launched(SLOT, NEXT.pid),
            |m| m.signal.lock(),
        ];
        for change in changes {
            // While it runs: it stops, stays busy until its end, and is gone.
            let mut m = Machine::running();
            change(&mut m);
            m.supervise(1);
            assert!(m.tpm.stop() && m.tpm.needs_data());
            m.signal.launched(SLOT, NEXT.pid);
            assert_eq!(m.collect(NEXT, 1), Denied::Nothing as i64);
            let submit = [UNSEAL, 4096, 866, 0, 0, 0];
            assert_eq!(m.call(NEXT, submit, 1), Denied::Busy as i64);
            m.tpm.finish(Outcome::Reply);
            assert!(!m.tpm.needs_data());
            assert_eq!(m.collect(NEXT, 2), Denied::Nothing as i64);
            assert_eq!(m.call(NEXT, submit, 2), 0);

            // Before it runs, or with an uncollected reply: gone at once.
            for finished in [false, true] {
                let mut m = Machine::new(false);
                assert_eq!(m.submit(0), 0);
                if finished {
                    m.tpm.begin();
                    m.tpm.finish(Outcome::Reply);
                }
                change(&mut m);
                m.supervise(1);
                assert!(!m.tpm.needs_data() && !m.tpm.queued());
                assert_eq!(m.copies, [Copy::Request]);
            }
        }
    }

    /// The change and the collect in one stretch, without a selection between.
    #[test]
    fn a_reply_of_an_earlier_epoch_is_not_collected() {
        let mut m = Machine::running();
        m.tpm.finish(Outcome::Reply);
        m.signal.lock();
        assert_eq!(m.collect(AUTH, 1), Denied::Nothing as i64);
        assert_eq!(m.copies, [Copy::Request]);
    }

    #[test]
    fn a_discarded_operation_never_comes_back() {
        let mut m = Machine::running();
        m.supervise(1);
        m.tpm.supervise(None, 2);
        // The same pid and epoch again, which the kernel never issues.
        m.supervise(3);
        assert!(m.tpm.stop());
        m.tpm.finish(Outcome::Reply);
        assert_eq!(m.collect(AUTH, 4), Denied::Nothing as i64);
    }

    #[test]
    fn enrolment_needs_the_right_of_this_launch() {
        let seal = [SEAL, 4096, 96, 0, 0, 0];
        let mut m = Machine::new(false);
        assert_eq!(m.call(AUTH, seal, 0), Denied::Access as i64);
        assert!(m.copies.is_empty());
        assert_eq!(m.submit(0), 0);

        let mut m = Machine::new(true);
        assert_eq!(m.call(AUTH, seal, 0), 0);
        // A replacement does not inherit it.
        let mut m = Machine::new(true);
        m.signal.launched(SLOT, NEXT.pid);
        assert_eq!(m.call(NEXT, seal, 0), Denied::Access as i64);
        m.tpm.launched(NEXT.pid, false);
        assert_eq!(m.call(NEXT, seal, 0), Denied::Access as i64);

        assert_eq!(
            (1..=22).filter(|n| enrols(*n)).collect::<Vec<_>>(),
            [2, 3, 4, 7, 8, 10, 14, 19, 20, 21]
        );
    }

    #[test]
    fn the_first_sign_in_ends_the_enrolment_right_until_the_next_start() {
        let seal = [SEAL, 4096, 96, 0, 0, 0];
        let sealed = |m: &mut Machine| {
            let result = m.call(AUTH, seal, 0);
            m.tpm.operation = None;
            result
        };
        // A wrong password, no TPM and another operation leave it.
        for (number, outcome) in [
            (UNSEAL, Outcome::Refused(0x98e)),
            (UNSEAL, Outcome::Absent),
            (PCRS, Outcome::Reply),
            (SEAL, Outcome::Reply),
        ] {
            let mut m = Machine::new(true);
            m.tpm.operation = Some(Operation {
                number,
                holder: m.signal.held_by(AUTH),
                deadline: 9,
                stop: false,
                stage: Stage::Running,
            });
            m.tpm.finish(outcome);
            m.tpm.operation = None;
            assert_eq!(sealed(&mut m), 0, "{number} {outcome:?}");
        }
        // Nor does one that never reached the TPM, or a refusal that nobody collected.
        for stage in [Stage::Queued, Stage::Done(Outcome::Refused(0x98e))] {
            let mut m = Machine::new(true);
            m.tpm.operation = Some(Operation {
                number: UNSEAL,
                holder: m.signal.held_by(AUTH),
                deadline: 9,
                stop: false,
                stage,
            });
            m.tpm.supervise(m.signal.held_by(AUTH), 9);
            m.tpm.operation = None;
            assert_eq!(sealed(&mut m), 0, "{stage:?}");
        }
        // Also a sign-in that nobody waits for any more, or that was too late: then the
        // exchange does not tell whether the TPM accepted it.
        for (gone, stop, outcome) in [
            (false, false, Outcome::Reply),
            (true, true, Outcome::Reply),
            (true, true, Outcome::Unavailable),
            (false, true, Outcome::Unavailable),
        ] {
            let mut m = Machine::new(true);
            m.tpm.operation = Some(Operation {
                number: UNSEAL,
                holder: m.signal.held_by(AUTH).filter(|_| !gone),
                deadline: 9,
                stop,
                stage: Stage::Running,
            });
            m.tpm.finish(outcome);
            m.tpm.operation = None;
            assert_eq!(sealed(&mut m), Denied::SignedIn as i64);
            // Nor does an AUTH that starts again get it, and one that never had it learns nothing.
            m.tpm.launched(AUTH.pid, true);
            assert_eq!(sealed(&mut m), Denied::SignedIn as i64);
            assert!(m.copies.is_empty());
            m.tpm.launched(AUTH.pid, false);
            assert_eq!(sealed(&mut m), Denied::Access as i64);
            // Signing in goes on.
            assert_eq!(m.submit(0), 0);
        }
    }

    #[test]
    fn a_recovery_environment_makes_no_account_and_only_it_renews() {
        let mut m = Machine::new(true);
        let lengths = Some(Lengths {
            request: 0,
            reply: 0,
            answer: 0,
        });
        let holder = m.signal.held_by(AUTH);
        let states = [None, Some(true), Some(false)];
        for (recovery, registered) in [true, false]
            .into_iter()
            .flat_map(|r| states.map(|s| (r, s)))
        {
            m.tpm = AuthTpm::new(recovery);
            m.tpm.handed_over(registered);
            m.tpm.launched(AUTH.pid, true);
            for number in 1..=22 {
                let args = [number, 4096, 0, 0, 0, 0];
                let offered = match (recovery, registered) {
                    (true, None) => [1, 6, 7, 11, 12].contains(&number),
                    (true, Some(true)) => [1, 2, 3, 4, 5, 6, 7, 11, 12, 17, 19].contains(&number),
                    (true, Some(false)) => {
                        [1, 2, 3, 4, 5, 6, 7, 11, 12, 17, 19, 20, 21].contains(&number)
                    }
                    (false, _) => !matches!(number, 11 | 12 | 16 | 17 | 18 | 19 | 20 | 21),
                };
                let expected = if offered { 0 } else { Denied::Access as i64 };
                assert_eq!(m.tpm.call(holder, args, lengths, 0, |_| Ok(())), expected);
                m.tpm.operation = None;
            }
        }
    }

    /// Both kernels, in both kinds of start: only the one that fits keeps the call.
    #[test]
    fn a_kernel_has_the_tpm_only_in_its_own_kind_of_start() {
        for (kernel, start) in [(false, false), (false, true), (true, false), (true, true)] {
            let mut m = Machine::new(false);
            m.tpm = AuthTpm::new(kernel);
            assert!(m.tpm.start_unknown());
            let read = |m: &mut Machine, now| m.call(AUTH, [PCRS, 4096, 0, 0, 0, 0], now);
            assert_eq!(
                read(&mut m, 0),
                0,
                "asked before the first command goes out"
            );
            m.tpm.begin();
            assert_eq!(m.tpm.start_known(start, false), kernel == start);
            assert!(!m.tpm.start_unknown());
            if kernel != start {
                m.tpm.finish(Outcome::Unavailable);
                let collect = [PCRS, 4096, 64, 0, 1, 0];
                assert_eq!(m.call(AUTH, collect, 1), Denied::Access as i64);
                let copies = m.copies.len();
                assert_eq!(read(&mut m, 2), Denied::Access as i64);
                assert_eq!(m.copies.len(), copies, "nothing of the request is read");
            }
            // A later reading does not change it.
            assert_eq!(m.tpm.start_known(!start, true), kernel == start);
            assert!(!m.tpm.confirmed);
        }
    }

    const NONE: Lengths = Lengths {
        request: 0,
        reply: 0,
        answer: 0,
    };
    /// Submits `number` and forgets the operation again.
    fn submit(m: &mut Machine, caller: Caller, number: u64) -> i64 {
        let holder = m.signal.held_by(caller);
        let args = [number, 4096, 0, 0, 0, 0];
        let result = m.tpm.call(holder, args, Some(NONE), 0, |_| Ok(()));
        m.tpm.operation = None;
        result
    }

    /// Without the enrolment right and also after a sign-in, but only once the kernel has read
    /// that this start is a confirmed ordinary one.
    #[test]
    fn an_account_changes_only_in_a_confirmed_ordinary_start() {
        for recovery in [false, true] {
            for start in [
                None,
                Some((false, false)),
                Some((false, true)),
                Some((true, true)),
            ] {
                let mut m = Machine::new(false);
                m.tpm = AuthTpm::new(recovery);
                m.tpm.launched(AUTH.pid, false);
                if let Some((recovery_start, confirmed)) = start {
                    m.tpm.start_known(recovery_start, confirmed);
                }
                let confirmed = !recovery && start == Some((false, true));
                for signed_in in [false, true] {
                    m.tpm.signed_in = signed_in;
                    for number in [2, 7, 12, 14, 16, 18] {
                        // A recovery environment checks what it renewed, and seals with the right.
                        let renewed = recovery && number == 12 && m.tpm.fits != Some(false);
                        let expected = match confirmed || renewed {
                            true => 0,
                            false => Denied::Access as i64,
                        };
                        let result = submit(&mut m, AUTH, number);
                        assert_eq!(result, expected, "{recovery} {start:?} {number}");
                    }
                    // What makes an account, or signs without a proof, keeps its own rule.
                    for number in [3, 4, 8, 10, 11] {
                        let result = submit(&mut m, AUTH, number);
                        if number != 11 || !recovery {
                            assert_eq!(result, Denied::Access as i64, "{number}");
                        }
                    }
                }
                assert_eq!(submit(&mut m, NEXT, 7), Denied::Access as i64);
            }
        }
        // The right that is over stays over for what makes an account.
        let mut m = Machine::new(true);
        m.tpm.start_known(false, true);
        m.tpm.signed_in = true;
        for number in [3, 4, 8, 10] {
            assert_eq!(submit(&mut m, AUTH, number), Denied::SignedIn as i64);
        }
        m.tpm.signed_in = false;
        for number in [3, 4, 8, 10] {
            assert_eq!(submit(&mut m, AUTH, number), 0);
        }
        m.tpm.signed_in = true;
        assert_eq!(submit(&mut m, AUTH, 7), 0);
    }

    #[test]
    fn a_share_ends_the_enrolment_right_like_a_password() {
        let mut m = Machine::new(true);
        let holder = m.signal.held_by(AUTH);
        let args = [15, 4096, 0, 0, 0, 0];
        assert_eq!(m.tpm.call(holder, args, Some(NONE), 0, |_| Ok(())), 0);
        m.tpm.begin();
        m.tpm.finish(Outcome::Reply);
        m.tpm.operation = None;
        assert_eq!(submit(&mut m, AUTH, 4), Denied::SignedIn as i64);
    }

    #[test]
    fn key_operations_copy_the_request_and_reply_before_advancing() {
        for number in [MAKE_PAK, REPLACE, 19] {
            let recovery = number == 19;
            let mut m = Machine::new(true);
            m.tpm = AuthTpm::new(recovery);
            m.tpm.launched(AUTH.pid, true);
            m.tpm.start_known(recovery, !recovery);
            m.tpm.handed_over(Some(true));
            let holder = m.signal.held_by(AUTH);
            let mut args = [number, 4096, 0, 0, 0, 0];
            assert_eq!(
                m.tpm.call(holder, args, Some(NONE), 0, |copy| {
                    assert_eq!(copy, Copy::Request);
                    Err(Denied::Fault)
                }),
                Denied::Fault as i64
            );
            assert!(m.tpm.operation.is_none());
            assert_eq!(m.tpm.call(holder, args, Some(NONE), 0, |_| Ok(())), 0);
            m.tpm.begin();
            m.tpm.finish(Outcome::Reply);
            args[4] = 1;
            assert_eq!(
                m.tpm.call(holder, args, Some(NONE), 1, |copy| {
                    assert_eq!(copy, Copy::Reply);
                    Err(Denied::Fault)
                }),
                Denied::Fault as i64
            );
            assert_eq!(m.tpm.stage(), Some(Stage::Done(Outcome::Reply)));
            assert_eq!(m.tpm.call(holder, args, Some(NONE), 1, |_| Ok(())), 0);
            assert!(m.tpm.operation.is_none());
        }
    }

    #[test]
    fn the_deadline_ends_every_stage() {
        for stage in 0..4 {
            let mut m = Machine::new(false);
            assert_eq!(m.submit(5), 0);
            assert_eq!(m.tpm.deadline(), 1_005, "10 s after the submit");
            if stage > 0 {
                m.tpm.begin();
            }
            if stage > 1 {
                m.tpm.finish(if stage == 2 {
                    Outcome::Reply
                } else {
                    Outcome::Refused(0x98e)
                });
            }
            m.supervise(5 + TOTAL_TICKS - 1);
            assert!(!m.tpm.stop());
            m.supervise(5 + TOTAL_TICKS);
            assert!(m.tpm.stop() && !m.tpm.queued());
            if stage == 1 {
                // A reply that comes with the last flush is too late as well.
                assert_eq!(m.collect(AUTH, 5 + TOTAL_TICKS), Denied::Again as i64);
                m.tpm.finish(Outcome::Reply);
            }
            assert!(!m.tpm.needs_data());
            assert_eq!(m.submit(5 + TOTAL_TICKS), Denied::Busy as i64);
            assert_eq!(m.collect(AUTH, 5 + TOTAL_TICKS), Denied::Unavailable as i64);
            assert_eq!(m.copies, [Copy::Request]);
            assert_eq!(m.submit(5 + TOTAL_TICKS), 0);
        }
    }

    #[test]
    fn a_reply_can_be_collected_until_the_deadline() {
        let mut m = Machine::running();
        m.tpm.finish(Outcome::Reply);
        m.supervise(TOTAL_TICKS - 1);
        assert_eq!(m.collect(AUTH, TOTAL_TICKS - 1), 0);
        assert_eq!(TOTAL_TICKS, 1_000);
    }

    #[test]
    fn a_command_that_the_tpm_did_not_start_waits_before_it_goes_again() {
        let mut m = Machine::running();
        m.tpm.pause(10);
        assert!((10..15).all(|now| !m.tpm.due(now)));
        assert!(m.tpm.due(15) && !m.tpm.due(15));
        // Only the flushes are left after the deadline: they do not wait.
        m.tpm.pause(TOTAL_TICKS);
        m.supervise(TOTAL_TICKS);
        assert!(m.tpm.stop() && m.tpm.due(TOTAL_TICKS));
    }

    #[test]
    fn the_tpm_is_looked_at_once_per_tick() {
        let mut tpm = AuthTpm::new(false);
        let looks = [0, 0, 0, 1, 1, 3].map(|now| tpm.due(now));
        assert_eq!(looks, [true, false, false, true, false, true]);
    }

    #[test]
    fn a_refusal_gives_the_code_and_a_lost_tpm_no_success() {
        for (outcome, result) in [
            (Outcome::Refused(0x98e), 0x98e),
            (Outcome::Refused(u32::MAX), i64::from(u32::MAX)),
            (Outcome::Unavailable, -9),
            (Outcome::Absent, -12),
        ] {
            let mut m = Machine::running();
            m.tpm.finish(outcome);
            assert!(!m.tpm.needs_data());
            assert_eq!(m.collect(AUTH, 1), result);
            assert_eq!(m.copies, [Copy::Request]);
            assert_eq!(m.submit(2), 0);
        }
    }
}
