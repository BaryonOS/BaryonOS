//! Syscall 0x94 AUTH_TPM: runs the fixed operations of `nieuw_os_tpm_crb::o2`
//! for the kernel-pinned AUTH process. Every decision is in
//! `kernel_core::auth_tpm`; this file copies memory and moves one command per
//! poll. It writes no log line of its own.
use super::{fault, refuse, Runtime, State, Step};
use crate::m2::m3::{m4, Status};
use core::ptr;
use kernel_core::{
    auth_signal::{Caller, Holder},
    auth_tpm::{enrols, AuthTpm, Copy, Denied, Lengths, Outcome},
    user::CopyPlan,
};
use nieuw_os_tpm_crb::{
    codec::{MAX_COMMAND, MAX_RESPONSE},
    o2::{Answer, Exchange, Op, REPLY_MAX, REQUEST_MAX},
    transport::{Failure, Fault, Poll, RawPoll, Ticket},
    zeroize::{Zeroize, Zeroizing},
};

const _: () = assert!(
    enrols(Op::CreatePak as u64)
        && enrols(Op::CreateEao as u64)
        && enrols(Op::DefineEpoch as u64)
        && enrols(Op::Seal as u64)
        && !enrols(Op::Pcrs as u64)
        && !enrols(Op::EpochAdvance as u64)
        && !enrols(Op::EpochRead as u64)
        && !enrols(Op::Approve as u64)
        && !enrols(Op::Unseal as u64)
);
/// Only the TEST profile launches AUTH with the enrolment right.
const ENROL: bool = cfg!(feature = "test-window-session-auth-tpm");
/// The size of one checked user copy, and how many the longest request takes.
const BLOCK: usize = 320;
const BLOCKS: usize = REQUEST_MAX.div_ceil(BLOCK);
const _: () = assert!(REPLY_MAX <= REQUEST_MAX);

#[derive(Clone, core::marker::Copy)]
pub enum Stage {
    Acquire,
    Decoded,
    Raw,
    Release,
}

struct Service {
    core: AuthTpm,
    /// Request and reply, from the submit until the core needs them no longer.
    exchange: Option<Exchange>,
    /// A command of this operation got no answer.
    unanswered: bool,
}
static mut SERVICE: Service = Service {
    core: AuthTpm::new(),
    exchange: None,
    unanswered: false,
};

fn service() -> &'static mut Service {
    // SAFETY: Used only by the AUTH launch, the 0x94 call and the selection
    // hook, each with KERNEL held and IF=0. None of them calls another one, and
    // no borrow outlives the function that took it.
    unsafe { &mut *ptr::addr_of_mut!(SERVICE) }
}

impl Service {
    /// Dropping the exchange wipes it.
    fn settle(&mut self) {
        if !self.core.needs_data() {
            self.exchange = None;
        }
    }

    fn finish(&mut self, outcome: Outcome) {
        self.core.finish(outcome);
        self.settle();
    }

    fn lost(&mut self, error: Failure) -> Step {
        self.finish(Outcome::Unavailable);
        fault(error)
    }
}

pub(in crate::m2::m3) fn launched(pid: u64) {
    service().core.launched(pid, ENROL);
}

/// Before each selection, so before AUTH or a successor runs again.
pub(in crate::m2::m3) fn supervise(holder: Option<Holder>, now: u64) {
    let service = service();
    service.core.supervise(holder, now);
    service.settle();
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
        request: op.request_len(),
        reply: op.reply_len(),
    });
    let service = service();
    let exchange = &mut service.exchange;
    let result = service
        .core
        .call(holder, args, lengths, state.ticks, |copy| match copy {
            Copy::Request => {
                let op = op.ok_or(Denied::Invalid)?;
                let plans = plans(state, slot, args[1], op.request_len(), false)?;
                let exchange = exchange.insert(Exchange::new(op));
                let blocks = exchange.request_mut().chunks_mut(BLOCK);
                for (bytes, plan) in blocks.zip(plans.iter().flatten()) {
                    let mut block = m4::read_plan(plan);
                    bytes.copy_from_slice(&block[..bytes.len()]);
                    block.zeroize();
                }
                exchange.start().map_err(|_| Denied::Invalid)
            }
            Copy::Reply => {
                let reply = exchange
                    .as_ref()
                    .and_then(|exchange| exchange.outcome().ok());
                let reply = reply.ok_or(Denied::Unavailable)?;
                let plans = plans(state, slot, args[1], reply.len(), true)?;
                for (bytes, plan) in reply.chunks(BLOCK).zip(plans.iter().flatten()) {
                    let mut block = Zeroizing::new([0; BLOCK]);
                    block[..bytes.len()].copy_from_slice(bytes);
                    m4::write_plan(plan, &block);
                }
                Ok(())
            }
        });
    service.settle();
    #[cfg(feature = "test-window-session-auth-tpm")]
    report(state, slot, result);
    result
}

/// TEST only: one line for each case that the AUTH test process marked as
/// passed in its startup page, and for the refusal of another process.
#[cfg(feature = "test-window-session-auth-tpm")]
fn report(state: &State, slot: usize, result: i64) {
    use crate::m2::m3::{read_word, AUTH_SLOT, DATA};
    use core::sync::atomic::{AtomicU64, Ordering};
    const CASES: [&[u8]; 7] = [
        b"WINDOW:AUTHTPM:ENROL:PASS\n",
        b"WINDOW:AUTHTPM:UNLOCK:PASS\n",
        b"WINDOW:AUTHTPM:WRONG_SECRET:PASS\n",
        b"WINDOW:AUTHTPM:WRONG_LENGTH:PASS\n",
        b"WINDOW:AUTHTPM:UNKNOWN_OPERATION:PASS\n",
        b"WINDOW:AUTHTPM:BUSY:PASS\n",
        b"WINDOW:AUTHTPM:FOREIGN_CALLER:PASS\n",
    ];
    static SEEN: AtomicU64 = AtomicU64::new(0);
    let passed = if slot == AUTH_SLOT {
        read_word(state.processes[slot].physical(DATA + 704)) & 63
    } else {
        u64::from(result == Denied::Access as i64) << 6
    };
    let new = passed & !SEEN.fetch_or(passed, Ordering::Relaxed);
    for (number, line) in CASES.iter().enumerate() {
        if new >> number & 1 != 0 {
            crate::serial::write(line);
        }
    }
}

pub(super) fn queued() -> bool {
    service().core.queued()
}

pub(super) fn begin(r: &mut Runtime, now: u64, deadline: u64) -> Step {
    let service = service();
    service.core.begin();
    service.unanswered = false;
    if !matches!(r.step, Step::Ready) {
        service.finish(Outcome::Unavailable);
        return r.step;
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
    if matches!(stage, Stage::Release) {
        return match r.transport.poll_released(ticket, now) {
            Ok(true) => Step::Ready,
            Ok(false) => Step::Auth(ticket, stage),
            Err(error) => fault(error),
        };
    }
    let mut response = Zeroizing::new([0; MAX_RESPONSE]);
    let answer = match stage {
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
        }) => Some(Answer::Refused(code)),
        // Without an answer to a second command, a flush, the TPM is given up.
        Err(error)
            if error.fault == Fault::Timeout
                && !r.transport.is_quarantined()
                && !service.unanswered =>
        {
            service.unanswered = true;
            None
        }
        Err(error) => return service.lost(error),
    };
    let Some(exchange) = &mut service.exchange else {
        return refuse(b"STATE");
    };
    if let Some(answer) = answer {
        // An error aborts the exchange by itself.
        let _ = exchange.accept(answer);
    }
    let stop = service.core.stop() || service.unanswered;
    // The trial confirmation goes first.
    #[cfg(feature = "native-window-session-net")]
    let stop = stop || super::trial::decided();
    // Only between two commands: the answer to a command that is under way
    // still names what the exchange must flush.
    if stop {
        exchange.abort();
    }
    let limit = if stop {
        deadline
    } else {
        service.core.deadline()
    };
    // An encoding error leaves only the flushes, which always encode.
    for _ in 0..2 {
        let mut bytes = Zeroizing::new([0; MAX_COMMAND]);
        let command = match exchange.command(&mut *bytes) {
            Some(Ok(command)) => command,
            Some(Err(_)) => {
                exchange.abort();
                continue;
            }
            None => {
                let outcome = match exchange.outcome() {
                    Ok(_) => Outcome::Reply,
                    Err(Some(code)) => Outcome::Refused(code),
                    Err(None) => Outcome::Unavailable,
                };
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
        return match r.transport.execute(&command, now, limit, 10) {
            Ok(ticket) => Step::Auth(ticket, stage),
            Err(error) => service.lost(error),
        };
    }
    service.finish(Outcome::Unavailable);
    refuse(b"ENCODE")
}
