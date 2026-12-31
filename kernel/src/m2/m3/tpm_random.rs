//! `TPM2_GetRandom` for the entropy broker (ADR-ENTROPY-SOURCES-20261230): one request at
//! a time, at most one command per tick. The bytes go to the broker as the TPM gave them
//! and are wiped here; no log line holds one.
use super::{fault, Runtime, Step};
use core::ptr;
use kernel_core::entropy::{Fault as Bad, Gather};
use nieuw_os_tpm_crb::{
    codec::{self, Request, MAX_COMMAND, MAX_RANDOM, MAX_RESPONSE},
    transport::{Failure, Fault, RawPoll, Ticket},
    zeroize::Zeroizing,
};

/// Between two commands to a TPM that is not ready for one yet, for example because it is
/// still testing itself. The time limit of the broker bounds how often it is asked.
const PAUSE: u64 = 10;

#[derive(Clone, Copy)]
pub enum Stage {
    Acquire,
    Command,
    /// Until this tick, because the TPM asked for that.
    Pause(u64),
    Release,
}

#[derive(Clone, Copy)]
enum Work {
    Idle,
    /// `true`: the TPM works on it.
    Asked(bool),
    /// The broker gave up while the TPM works; the answer is dropped.
    Abandoned,
    Done(Result<(), i64>),
}
static mut WORK: Work = Work::Idle;
/// The answers stay in this one place, so that erasing them leaves no moved copy.
static mut GATHER: Option<Gather> = None;
/// The TPM repeated itself. As for RDSEED, nobody gets its bytes before the next start.
static mut STUCK: bool = false;

fn work() -> &'static mut Work {
    // SAFETY: Used only by the broker calls and the selection hook, each with KERNEL held
    // and IF=0. No borrow outlives the function that took it.
    unsafe { &mut *ptr::addr_of_mut!(WORK) }
}

fn gather() -> &'static mut Option<Gather> {
    // SAFETY: As for `work`.
    unsafe { &mut *ptr::addr_of_mut!(GATHER) }
}

pub(in crate::m2::m3) fn stuck() -> bool {
    // SAFETY: As for `work`; a copy, no borrow.
    unsafe { STUCK }
}

fn wipe() {
    if let Some(gather) = gather() {
        gather.wipe();
    }
}

/// `false`: an earlier request still keeps the TPM.
pub(in crate::m2::m3) fn accept(empty: Gather) -> bool {
    let free = matches!(work(), Work::Idle);
    if free {
        *gather() = Some(empty);
        *work() = Work::Asked(false);
    }
    free
}

/// The finished request, one time: its bytes go into `out`, which has their length.
pub(in crate::m2::m3) fn take(out: &mut [u8]) -> Option<Result<(), i64>> {
    let Work::Done(result) = *work() else {
        return None;
    };
    let result = result.and_then(|()| match gather().as_ref().and_then(Gather::bytes) {
        Some(bytes) if bytes.len() == out.len() => {
            out.copy_from_slice(bytes);
            Ok(())
        }
        _ => Err(-12),
    });
    wipe();
    *work() = Work::Idle;
    Some(result)
}

pub(in crate::m2::m3) fn abandon() {
    *work() = match work() {
        Work::Asked(true) | Work::Abandoned => Work::Abandoned,
        _ => Work::Idle,
    };
    wipe();
}

pub(super) fn queued() -> bool {
    matches!(work(), Work::Asked(false))
}

fn finish(result: Result<(), i64>) {
    *work() = match *work() {
        Work::Asked(_) => Work::Done(result),
        Work::Abandoned => Work::Idle,
        ended => ended,
    };
}

pub(super) fn begin(r: &mut Runtime, now: u64, deadline: u64) -> Step {
    if !matches!(r.step, Step::Ready) {
        finish(Err(-14));
        return r.step;
    }
    if let Work::Asked(started) = work() {
        *started = true;
    }
    match r.transport.acquire(now, deadline) {
        Ok(ticket) => Step::Random(ticket, Stage::Acquire),
        Err(error) => lost(error),
    }
}

fn lost(error: Failure) -> Step {
    finish(Err(-14));
    fault(error)
}

/// The command for the bytes that are still missing, or nothing when the request ended.
fn ask(buffer: &mut [u8; MAX_COMMAND]) -> Option<codec::Command<'_>> {
    if !matches!(work(), Work::Asked(_)) {
        return None;
    }
    let count = gather().as_ref()?.ask(MAX_RANDOM) as u8;
    codec::encode(Request::GetRandom { count }, buffer).ok()
}

pub(super) fn advance(
    r: &mut Runtime,
    ticket: Ticket,
    stage: Stage,
    now: u64,
    deadline: u64,
) -> Step {
    let again = Step::Random(ticket, stage);
    match stage {
        Stage::Release => {
            return match r.transport.poll_released(ticket, now) {
                Ok(true) => Step::Ready,
                Ok(false) => again,
                Err(error) => fault(error),
            }
        }
        Stage::Pause(until) if now < until => return again,
        Stage::Pause(_) => {}
        Stage::Acquire => match r.transport.poll_ready(ticket, now) {
            Ok(true) => {}
            Ok(false) => return again,
            Err(error) => return lost(error),
        },
        Stage::Command => {
            let mut response = Zeroizing::new([0; MAX_RESPONSE]);
            let mut buffer = [0; MAX_COMMAND];
            let bytes: &[u8] = match r.transport.poll_raw(ticket, now, &mut response) {
                Ok(RawPoll::Pending) => return again,
                // The same count as was sent: the request did not change since.
                Ok(RawPoll::Complete(length)) => ask(&mut buffer)
                    .and_then(|command| command.decode_random(&response[..length]).ok())
                    .unwrap_or_else(|| {
                        finish(Err(-12));
                        &[]
                    }),
                Err(Failure {
                    fault: Fault::Tpm(code),
                    ..
                }) => {
                    if codec::asks_again(code) {
                        return Step::Random(ticket, Stage::Pause(now + PAUSE));
                    }
                    finish(Err(-12));
                    &[]
                }
                Err(error) if error.fault == Fault::Timeout && !r.transport.is_quarantined() => {
                    finish(Err(-13));
                    &[]
                }
                Err(error) => return lost(error),
            };
            if let (Work::Asked(_), Some(gather)) = (work(), gather()) {
                match gather.answer(bytes) {
                    Ok(false) => {}
                    Ok(true) => finish(Ok(())),
                    Err(bad) => {
                        // A few equal bytes are chance; 16 or more are a fault of the TPM.
                        if bad == Bad::Stuck && gather.ask(16) == 16 {
                            // SAFETY: As for `work`.
                            unsafe { STUCK = true };
                        }
                        finish(Err(-12));
                    }
                }
            }
        }
    }
    let mut buffer = [0; MAX_COMMAND];
    let Some(command) = ask(&mut buffer) else {
        finish(Err(-12));
        return match r.transport.release(now, deadline) {
            Ok(ticket) => Step::Random(ticket, Stage::Release),
            Err(error) => fault(error),
        };
    };
    match r.transport.execute(&command, now, deadline, super::LIMIT) {
        Ok(ticket) => Step::Random(ticket, Stage::Command),
        Err(error) => lost(error),
    }
}
