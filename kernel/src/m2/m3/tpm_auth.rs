//! Syscall 0x94 AUTH_TPM: runs the fixed operations of `nieuw_os_tpm_crb::o2`
//! for the kernel-pinned AUTH process. Every decision is in
//! `kernel_core::auth_tpm`; this file copies memory and moves at most one
//! command per tick. It writes no log line of its own.
use super::{fault, refuse, Runtime, State, Step};
use crate::{
    m2::m3::{m4, Status},
    serial,
};
use core::ptr;
use kernel_core::{
    auth_signal::{Caller, Holder},
    auth_tpm::{
        changes, enrols, in_recovery, signs_in, AuthTpm, Copy, Denied, Lengths, Outcome, Pcr7,
        MAKE_PAK, REPLACE,
    },
    user::CopyPlan,
};
use nieuw_os_tpm_crb::{
    codec::{self, MAX_COMMAND, MAX_RESPONSE},
    o2::{
        Answer, Exchange, Op, Witness, ANSWER_MAX, LOOK, PHASES, RECOVERY as RECOVERY_START,
        REQUEST_MAX,
    },
    transport::{Failure, Fault, Poll, RawPoll, Ticket},
    zeroize::Zeroizing,
};

const _: () = assert!(
    enrols(Op::CreatePak as u64)
        && enrols(Op::CreateEao as u64)
        && enrols(Op::DefineEpoch as u64)
        && enrols(Op::Seal as u64)
        && enrols(Op::Adopt as u64)
        && enrols(Op::MakeRoom as u64)
        && enrols(Op::Prove as u64)
        && !enrols(Op::Pcrs as u64)
        && !enrols(Op::EpochAdvance as u64)
        && !enrols(Op::EpochRead as u64)
        && enrols(Op::Approve as u64)
        && !enrols(Op::Unseal as u64)
        && enrols(Op::Mark as u64)
        && !enrols(Op::Renew as u64)
        && !enrols(Op::Reapprove as u64)
        && !enrols(Op::Check as u64)
        && !enrols(Op::Interval as u64)
        && in_recovery(Op::Check as u64, Pcr7::Unchecked)
        && in_recovery(Op::Pcrs as u64, Pcr7::Unchecked)
        && in_recovery(Op::EpochRead as u64, Pcr7::Unchecked)
        && in_recovery(Op::Seal as u64, Pcr7::Unchecked)
        && in_recovery(Op::Renew as u64, Pcr7::Unchecked)
        && !in_recovery(Op::CreatePak as u64, Pcr7::Unchecked)
        && !in_recovery(Op::DefineEpoch as u64, Pcr7::Unchecked)
        && !in_recovery(Op::Reapprove as u64, Pcr7::Unchecked)
        && !in_recovery(Op::Adopt as u64, Pcr7::Unchecked)
        && !in_recovery(Op::MakeRoom as u64, Pcr7::Registered)
        && !in_recovery(Op::Prove as u64, Pcr7::Registered)
        && in_recovery(Op::CreateEao as u64, Pcr7::Registered)
        && in_recovery(Op::EpochAdvance as u64, Pcr7::Registered)
        && in_recovery(Op::Reapprove as u64, Pcr7::Registered)
        && in_recovery(Op::Adopt as u64, Pcr7::Registered)
        && in_recovery(Op::MakeRoom as u64, Pcr7::Unregistered)
        && in_recovery(Op::Prove as u64, Pcr7::Unregistered)
        && !in_recovery(Op::Approve as u64, Pcr7::Unregistered)
        && !in_recovery(Op::Mark as u64, Pcr7::Unregistered)
        && !in_recovery(Op::Unseal as u64, Pcr7::Unregistered)
        && !in_recovery(Op::Interval as u64, Pcr7::Unregistered)
        && signs_in(Op::Unseal as u64)
        && enrols(Op::SealShare as u64)
        && signs_in(Op::Share as u64)
        && MAKE_PAK == Op::CreatePak as u64
        && REPLACE == Op::Replace as u64
        && changes(Op::CreatePak as u64)
        && changes(Op::Seal as u64)
        && changes(Op::SealShare as u64)
        && changes(Op::Check as u64)
        && changes(Op::Change as u64)
        && changes(Op::Replace as u64)
        && !changes(Op::CreateEao as u64)
        && !changes(Op::DefineEpoch as u64)
        && !changes(Op::Approve as u64)
        && !changes(Op::Mark as u64)
        && !changes(Op::Renew as u64)
);
/// Only a profile that makes accounts launches AUTH with the enrolment right.
const ENROL: bool = cfg!(any(
    feature = "test-window-session-auth-tpm",
    feature = "native-sign-in"
));
/// The size of one checked user copy, and how many the longest request takes.
const BLOCK: usize = 320;
const BLOCKS: usize = LOOK.div_ceil(BLOCK);
const _: () = assert!(REQUEST_MAX <= LOOK && ANSWER_MAX <= BLOCK);

#[derive(Clone, core::marker::Copy)]
pub enum Stage {
    Acquire,
    Decoded,
    Raw,
    /// No command is under way: AUTH has to answer first.
    Asked,
    Release,
}

/// The kernel of the recovery environment (ADR-O2-RECOVERY, condition C7).
const RECOVERY: bool = cfg!(feature = "native-window-session-recovery");

struct Service {
    core: AuthTpm,
    /// The kernel's own reading of PCR 13, before the first command of AUTH.
    start: Option<Exchange>,
    /// Request and reply, from the submit until the core needs them no longer.
    exchange: Option<Exchange>,
    /// A command of this operation got no answer.
    unanswered: bool,
    /// What the operations of this holder did in a recovery start.
    witness: Witness<Holder>,
    #[cfg(feature = "test-window-session-auth-tpm")]
    probe: probe::Probe,
}
static mut SERVICE: Service = Service {
    core: AuthTpm::new(RECOVERY),
    start: None,
    exchange: None,
    unanswered: false,
    witness: Witness::new(),
    #[cfg(feature = "test-window-session-auth-tpm")]
    probe: probe::Probe::new(),
};

fn service() -> &'static mut Service {
    // SAFETY: Used only by the AUTH launch, the 0x94 call and the selection
    // hook, each with KERNEL held and IF=0. None of them calls another one, and
    // no borrow outlives the function that took it.
    unsafe { &mut *ptr::addr_of_mut!(SERVICE) }
}

impl Service {
    /// The exchange whose commands go to the TPM now.
    fn active(&self) -> Option<&Exchange> {
        self.start.as_ref().or(self.exchange.as_ref())
    }

    /// Dropping the exchange wipes it.
    fn settle(&mut self) {
        if !self.core.needs_data() {
            self.exchange = None;
        }
    }

    fn finish(&mut self, outcome: Outcome) {
        self.start = None;
        self.core.finish(outcome);
        self.settle();
        #[cfg(feature = "test-window-session-auth-tpm")]
        self.probe.finished();
    }

    fn lost(&mut self, error: Failure) -> Step {
        self.finish(Outcome::Unavailable);
        fault(error)
    }
}

/// The TPM said that the loader started a release here, and not a recovery image.
#[cfg(feature = "native-sign-in")]
pub(in crate::m2::m3) fn ordinary_start() -> bool {
    !RECOVERY && service().core.start_fits()
}

pub(in crate::m2::m3) fn launched(pid: u64) {
    let core = &mut service().core;
    #[cfg(feature = "native-sign-in")]
    core.handed_over(
        crate::m2::recovery_start().map(|start| {
            start.registration == boot_protocol::recovery_start::Registration::Complete
        }),
    );
    core.launched(pid, ENROL);
}

/// Before each selection, so before AUTH or a successor runs again.
pub(in crate::m2::m3) fn supervise(holder: Option<Holder>, now: u64) {
    let service = service();
    service.core.supervise(holder, now);
    service.settle();
    if let Some(exchange) = service.exchange.as_mut().filter(|_| service.core.stop()) {
        exchange.discard();
        #[cfg(feature = "test-window-session-auth-tpm")]
        if now < service.core.deadline() {
            // Every request of the cases has other bytes.
            let wiped = exchange.request_mut().iter().all(|byte| *byte == 0);
            service.probe.discarded(holder.is_some(), wiped);
        }
    }
}

/// Checks the whole range before the first byte is copied.
fn plans(
    state: &State,
    slot: usize,
    pointer: u64,
    length: usize,
    output: bool,
) -> Result<[Option<CopyPlan>; BLOCKS], Denied> {
    let mut plans = [const { None }; BLOCKS];
    for (plan, at) in plans.iter_mut().zip((0..length).step_by(BLOCK)) {
        let pointer = pointer.checked_add(at as u64).ok_or(Denied::Fault)?;
        let size = BLOCK.min(length - at) as u64;
        *plan = Some(m4::plan(state, slot, pointer, size, output).map_err(|_| Denied::Fault)?);
    }
    Ok(plans)
}

pub(in crate::m2::m3) fn call(state: &State, slot: usize, args: [u64; 6]) -> i64 {
    let process = &state.processes[slot];
    let holder = state.auth.held_by(Caller {
        slot,
        pid: process.pid,
        live: matches!(process.status, Status::Ready | Status::Running),
    });
    let op = Op::from_raw(args[0]);
    let lengths = op.map(|op| Lengths {
        request: op.keyed_request().len(),
        reply: LOOK,
        answer: ANSWER_MAX,
    });
    let service = service();
    let (exchange, witness) = (&mut service.exchange, &mut service.witness);
    let result = service
        .core
        .call(holder, args, lengths, state.ticks, |copy| match copy {
            Copy::Request => {
                let op = op.ok_or(Denied::Invalid)?;
                let plans = plans(state, slot, args[1], op.keyed_request().len(), false)?;
                // Never without the session: no authValue and no `U` comes here. The two that
                // the kernel does for itself have none, and nothing of the service.
                let exchange = exchange.insert(match op {
                    Op::MakeRoom | Op::Prove => Exchange::new(op),
                    _ => Exchange::keyed(op, crate::m2::endorsement()),
                });
                witness.begins(holder.ok_or(Denied::Access)?, exchange);
                #[cfg(feature = "native-sign-in")]
                recovery::prepare(exchange, witness.opened());
                let blocks = exchange.request_mut().chunks_mut(BLOCK);
                for (bytes, plan) in blocks.zip(plans.iter().flatten()) {
                    m4::read_plan_into(plan, bytes);
                }
                exchange.start().map_err(|_| Denied::Invalid)
            }
            Copy::Reply => {
                let exchange = exchange.as_mut().ok_or(Denied::Unavailable)?;
                let plans = plans(state, slot, args[1], LOOK, true)?;
                let mut look = [0; LOOK];
                if exchange.look(crate::m2::endorsement(), &mut look).is_err() {
                    if !exchange.waiting() {
                        return Err(Denied::Unavailable);
                    }
                    // An open question that cannot be shown: only the flushes are left.
                    exchange.abort();
                    return Err(Denied::Again);
                }
                for (bytes, plan) in look.chunks(BLOCK).zip(plans.iter().flatten()) {
                    let mut block = [0; BLOCK];
                    block[..bytes.len()].copy_from_slice(bytes);
                    m4::write_plan(plan, &block);
                }
                // A result that the service does not get counts for nothing.
                witness.ended(exchange);
                Ok(())
            }
            Copy::Answer(number) => {
                let exchange = exchange.as_mut().ok_or(Denied::Unavailable)?;
                let plans = plans(state, slot, args[1], args[2] as usize, false)?;
                let mut bytes = [0; BLOCK];
                let bytes = &mut bytes[..args[2] as usize];
                if let Some(plan) = &plans[0] {
                    m4::read_plan_into(plan, bytes);
                }
                // Another number changes nothing. Another length ends the operation, and
                // that is how AUTH gives it up: only the flushes are left.
                match exchange.answer(number, bytes) {
                    Err(_) if exchange.waiting() => Err(Denied::Invalid),
                    _ => Ok(()),
                }
            }
        });
    service.settle();
    #[cfg(feature = "test-window-session-auth-tpm")]
    service.probe.report(state, slot, result);
    result
}

pub(super) fn queued() -> bool {
    service().core.queued()
}

pub(super) fn begin(r: &mut Runtime, now: u64, deadline: u64) -> Step {
    let service = service();
    service.core.begin();
    service.unanswered = false;
    if !matches!(r.step, Step::Ready) {
        service.finish(match r.step {
            Step::Absent => Outcome::Absent,
            _ => Outcome::Unavailable,
        });
        return r.step;
    }
    if crate::m2::endorsement().is_empty() {
        // The loader knows no enrolled key, so nobody could tell this TPM from another one.
        serial::write(b"TPMCRB:SIGN_IN:NO_KEY\n");
        service.finish(Outcome::Unavailable);
        return r.step;
    }
    if service.core.start_unknown() {
        service.start = Some(Exchange::new(Op::Pcrs));
    }
    match r.transport.acquire(now, deadline) {
        Ok(ticket) => Step::Auth(ticket, Stage::Acquire),
        Err(error) => service.lost(error),
    }
}

/// `deadline` is that of one short command: a flush or a locality change.
pub(super) fn advance(
    r: &mut Runtime,
    ticket: Ticket,
    stage: Stage,
    now: u64,
    deadline: u64,
) -> Step {
    let service = service();
    if !service.core.due(now) {
        return Step::Auth(ticket, stage);
    }
    if matches!(stage, Stage::Release) {
        return match r.transport.poll_released(ticket, now) {
            Ok(true) => {
                #[cfg(feature = "test-window-session-auth-tpm")]
                service.probe.released();
                Step::Ready
            }
            Ok(false) => Step::Auth(ticket, stage),
            Err(error) => fault(error),
        };
    }
    let mut response = Zeroizing::new([0; MAX_RESPONSE]);
    let answer = match stage {
        Stage::Asked => Ok(Some(None)),
        Stage::Decoded => r.transport.poll(ticket, now).map(|poll| match poll {
            Poll::Pending => None,
            Poll::Complete(response) => Some(Some(Answer::Decoded(response))),
        }),
        Stage::Raw => r
            .transport
            .poll_raw(ticket, now, &mut response)
            .map(|poll| match poll {
                RawPoll::Pending => None,
                RawPoll::Complete(length) => Some(Some(Answer::Raw(&response[..length]))),
            }),
        _ => r
            .transport
            .poll_ready(ticket, now)
            .map(|ready| ready.then_some(None)),
    };
    let answer = match answer {
        Ok(None) => return Step::Auth(ticket, stage),
        Ok(Some(answer)) => answer,
        Err(Failure {
            fault: Fault::Tpm(code),
            ..
        }) => {
            // Here and not at the outcome, which a LOCK hides.
            let op = service.active().map(Exchange::op);
            r.orderly.failed(op, Some(code));
            Some(Answer::Refused(code))
        }
        // The TPM is given up without the answer that names a new handle, which
        // nothing could flush then, or to a second command, a flush.
        Err(error)
            if error.fault == Fault::Timeout
                && !r.transport.is_quarantined()
                && !service.unanswered
                && !service.active().is_some_and(Exchange::loading) =>
        {
            service.unanswered = true;
            let op = service.active().map(Exchange::op);
            r.orderly.failed(op, None);
            None
        }
        Err(error) => return service.lost(error),
    };
    let Some(exchange) = service.start.as_mut().or(service.exchange.as_mut()) else {
        return refuse(b"STATE");
    };
    let again = matches!(answer, Some(Answer::Refused(code)) if codec::did_nothing(code));
    if let Some(answer) = answer {
        // An error aborts the exchange by itself.
        if exchange.accept(answer).is_err() {
            r.orderly.failed(Some(exchange.op()), None);
        }
        #[cfg(feature = "test-window-session-auth-tpm")]
        service.probe.answered();
        if exchange.leaked() {
            service.finish(Outcome::Unavailable);
            return refuse(b"FLUSH");
        }
    }
    if again {
        // No command is under way during the pause. A stop ends it.
        service.core.pause(now);
        return Step::Auth(ticket, Stage::Asked);
    }
    let stop = service.core.stop() || service.unanswered;
    // The trial confirmation goes first, but not before the flushes of a program that is
    // over: AUTH would repeat an attempt that the TPM already counted.
    #[cfg(feature = "native-window-session-net")]
    let stop = stop || (super::trial::decided() && !exchange.ended());
    // Only between two commands: the answer to a command that is under way
    // still names what the exchange must flush.
    if stop {
        exchange.abort();
        if matches!(stage, Stage::Asked) {
            // The question is closed: AUTH has to wait for the end.
            service.core.begin();
        }
    }
    let limit = if stop {
        deadline
    } else {
        service.core.deadline()
    };
    // An encoding error leaves only the flushes, which always encode. The reading of
    // PCR 13 comes before the first command of AUTH.
    for _ in 0..3 {
        let Some(exchange) = service.start.as_mut().or(service.exchange.as_mut()) else {
            return refuse(b"STATE");
        };
        if exchange.waiting() {
            service.core.asks();
            return Step::Auth(ticket, Stage::Asked);
        }
        let mut bytes = Zeroizing::new([0; MAX_COMMAND]);
        let command = match exchange.command(&mut *bytes) {
            Some(Ok(command)) => command,
            Some(Err(_)) => {
                exchange.abort();
                continue;
            }
            None => {
                let mut outcome = match exchange.outcome() {
                    Ok(_) => {
                        r.orderly.succeeded(exchange.op());
                        Outcome::Reply
                    }
                    Err(Some(code)) => Outcome::Refused(code),
                    Err(None) => Outcome::Unavailable,
                };
                if let Some(start) = service.start.take() {
                    let fits = start.outcome().is_ok_and(|pcrs| {
                        let pcr13 = &pcrs[pcrs.len() - RECOVERY_START.len()..];
                        let confirmed = cfg!(feature = "security-key") && pcr13 == PHASES[0];
                        let recovery = pcr13 == RECOVERY_START;
                        let fits = service.core.start_known(recovery, confirmed);
                        if !fits {
                            serial::write(b"TPMCRB:SIGN_IN:OTHER_START\n");
                        } else if RECOVERY {
                            serial::write(b"TPMCRB:SIGN_IN:RECOVERY_START\n");
                        }
                        fits
                    });
                    // The answer that ends the reading can come after the verdict on a trial.
                    #[cfg(feature = "native-window-session-net")]
                    let stop = stop || super::trial::decided();
                    if fits && !stop {
                        continue;
                    }
                    outcome = Outcome::Unavailable;
                }
                service.finish(outcome);
                return match r.transport.release(now, deadline) {
                    Ok(ticket) => Step::Auth(ticket, Stage::Release),
                    Err(error) => fault(error),
                };
            }
        };
        let stage = if exchange.raw() {
            Stage::Raw
        } else {
            Stage::Decoded
        };
        return match r.transport.execute(&command, now, limit, super::LIMIT) {
            Ok(ticket) => {
                #[cfg(feature = "test-window-session-auth-tpm")]
                service.probe.sent();
                Step::Auth(ticket, stage)
            }
            Err(error) => service.lost(error),
        };
    }
    service.finish(Outcome::Unavailable);
    refuse(b"ENCODE")
}

/// What the kernel adds to an operation of a recovery start (ADR-TPM-RECOVERY-PROOF-20270101).
#[cfg(feature = "native-sign-in")]
mod recovery {
    use super::{Exchange, Op, RECOVERY};
    use crate::serial;
    use nieuw_os_tpm_crb::{
        codec::NvIndex,
        o2::{BaseRecord, ProofIndex},
    };
    use update_core::{
        product_policy::{Rank, Record},
        recovery_proof::{self as proof, Proof, POLICY_RECORD},
        trial::FloorRecord,
        trial_tpm::{NvSpec, NV_FLOOR},
    };

    fn index(spec: &NvSpec) -> NvIndex {
        NvIndex::new(spec.handle).unwrap_or_else(|_| serial::fail_in(b"TPMCRB", b"ENCODE"))
    }

    /// Without what it needs the operation does not start.
    pub fn prepare(exchange: &mut Exchange, opened: Option<(u8, [u8; 34])>) {
        if !RECOVERY {
            return;
        }
        exchange.only_new();
        let Some(start) = crate::m2::recovery_start() else {
            return;
        };
        exchange.checked(start.pcr7);
        match (exchange.op(), opened) {
            (Op::MakeRoom, _) => {
                let record = |spec: &NvSpec, valid| BaseRecord {
                    index: index(spec),
                    name: proof::written(*spec),
                    valid,
                };
                exchange.base([
                    record(&NV_FLOOR, |b| FloorRecord::decode(b).is_some()),
                    record(&POLICY_RECORD, |b| Record::decode(b).is_some()),
                ]);
            }
            (Op::Prove, Some((epoch, epoch_name))) => {
                let spec = proof::index(&start.pcr7);
                let (Ok(ek_name), Some(policy)) =
                    (crate::m2::endorsement().try_into(), spec.auth_policy)
                else {
                    return;
                };
                let proven = Proof {
                    ek_name,
                    version: start.version,
                    policy: Record {
                        rank: Rank {
                            root_number: start.policy_root,
                            version: start.policy_version,
                        },
                        digest: start.policy_digest,
                    },
                    epoch,
                    epoch_name,
                };
                let place = ProofIndex {
                    index: index(&spec),
                    attributes: spec.attributes,
                    policy,
                    name: proof::name(&start.pcr7),
                };
                exchange.proof(place, &proven.encode());
            }
            _ => {}
        }
    }
}

/// TEST only: one line for each case, printed by the kernel. It judges itself
/// what it does with an operation whose owner is gone.
#[cfg(feature = "test-window-session-auth-tpm")]
mod probe {
    use super::{Denied, State};
    use crate::{
        m2::m3::{read_word, write_word, AUTH_SLOT, DATA},
        serial,
    };

    /// The first eight and the last two are bits that the AUTH test process sets in its startup
    /// page when a case passed; number 8 is the refusal of another process.
    const CASES: [&[u8]; 12] = [
        b"WINDOW:AUTHTPM:ENROL:PASS\n",
        b"WINDOW:AUTHTPM:UNLOCK:PASS\n",
        b"WINDOW:AUTHTPM:WRONG_SECRET:PASS\n",
        b"WINDOW:AUTHTPM:WRONG_LENGTH:PASS\n",
        b"WINDOW:AUTHTPM:UNKNOWN_OPERATION:PASS\n",
        b"WINDOW:AUTHTPM:BUSY:PASS\n",
        b"WINDOW:AUTHTPM:BAD_POINTER:PASS\n",
        b"WINDOW:AUTHTPM:AFTER_LOCK:PASS\n",
        b"WINDOW:AUTHTPM:FOREIGN_CALLER:PASS\n",
        b"", // LOCK_NOW
        b"WINDOW:AUTHTPM:BLOCK:PASS\n",
        b"WINDOW:AUTHTPM:LAST_WRONG:PASS\n",
    ];
    /// AUTH asks for a LOCK during the operation that it submitted.
    const LOCK_NOW: u64 = 1 << 9;
    const WORD: u64 = DATA + 704;
    const INIT: usize = 0;

    pub struct Probe {
        seen: u64,
        /// To the operation that runs.
        answers: u32,
        gone: Option<&'static [u8]>,
        /// Commands after the owner was gone.
        flushes: u32,
    }
    impl Probe {
        pub const fn new() -> Self {
            Self {
                seen: 0,
                answers: 0,
                gone: None,
                flushes: 0,
            }
        }
        pub fn answered(&mut self) {
            self.answers += 1;
        }
        pub fn finished(&mut self) {
            self.answers = 0;
        }
        /// The first selection without the owner decides: later the abort of
        /// the exchange wipes too, and would hide a missing wipe.
        pub fn discarded(&mut self, lock: bool, wiped: bool) {
            self.gone.get_or_insert(match (wiped, lock) {
                (false, _) => b"WINDOW:AUTHTPM:NOT_WIPED\n",
                (true, true) => b"WINDOW:AUTHTPM:LOCK:PASS\n",
                (true, false) => b"WINDOW:AUTHTPM:AUTH_ENDED:PASS\n",
            });
        }
        pub fn sent(&mut self) {
            self.flushes += u32::from(self.gone.is_some());
        }
        /// The TPM answered everything. Without a flush the owner did not go
        /// while something was loaded, and the case proves nothing.
        pub fn released(&mut self) {
            if let Some(line) = self.gone.take().filter(|_| self.flushes > 0) {
                serial::write(line);
            }
            self.flushes = 0;
        }
        pub fn report(&mut self, state: &State, slot: usize, result: i64) {
            let word = |slot: usize| state.processes[slot].physical(WORD);
            let passed = if slot == AUTH_SLOT {
                let asked = read_word(word(AUTH_SLOT));
                // Init then makes the real call, at a tick at which AUTH has a
                // key in the TPM.
                if asked & LOCK_NOW != 0 && self.answers > 0 && self.seen & LOCK_NOW == 0 {
                    self.seen |= LOCK_NOW;
                    write_word(word(INIT), 1);
                }
                asked & (0xff | 3 << 10)
            } else {
                u64::from(result == Denied::Access as i64) << 8
            };
            let new = passed & !self.seen;
            self.seen |= passed;
            for (number, line) in CASES.iter().enumerate() {
                if new >> number & 1 != 0 {
                    serial::write(line);
                }
            }
        }
    }
}
