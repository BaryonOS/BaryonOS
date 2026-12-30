//! `TPM2_GetRandom` for the entropy broker (ADR-ENTROPY-SOURCES-20261230): one request at
//! a time, at most one command per tick. The bytes go to the broker as the TPM gave them
//! and are wiped here; no log line holds one.
use super::{fault, Runtime, Step};
use core::ptr;
use kernel_core::entropy::Gather;
use nieuw_os_tpm_crb::{
    codec::{self, Request, MAX_COMMAND, MAX_RANDOM, MAX_RESPONSE},
    transport::{Failure, Fault, RawPoll, Ticket},
    zeroize::Zeroizing,
};

#[derive(Clone, Copy)]
pub enum Stage {
    Acquire,
    Command,
    Release,
}

enum Work {
    Idle,
    /// `true`: the TPM works on it.
    Asked(Gather, bool),
    /// The broker gave up while the TPM works; the answer is dropped.
    Abandoned,
    Done(Result<Gather, i64>),
}
static mut WORK: Work = Work::Idle;

fn work() -> &'static mut Work {
    // SAFETY: Used only by the broker calls and the selection hook, each with KERNEL held
    // and IF=0. No borrow outlives the function that took it.
    unsafe { &mut *ptr::addr_of_mut!(WORK) }
}

/// `false`: an earlier request still keeps the TPM.
pub(in crate::m2::m3) fn request(gather: Gather) -> bool {
    let free = matches!(work(), Work::Idle);
    if free {
        *work() = Work::Asked(gather, false);
    }
    free
}

/// The finished request, one time.
pub(in crate::m2::m3) fn take() -> Option<Result<Gather, i64>> {
    if !matches!(work(), Work::Done(_)) {
        return None;
    }
    match core::mem::replace(work(), Work::Idle) {
        Work::Done(result) => Some(result),
        _ => None,
    }
}

pub(in crate::m2::m3) fn abandon() {
    *work() = match work() {
        Work::Asked(_, true) | Work::Abandoned => Work::Abandoned,
        _ => Work::Idle,
    };
}

pub(super) fn queued() -> bool {
    matches!(work(), Work::Asked(_, false))
}

fn finish(result: Result<(), i64>) {
    *work() = match core::mem::replace(work(), Work::Idle) {
        Work::Asked(gather, _) => Work::Done(result.map(|()| gather)),
        Work::Abandoned => Work::Idle,
        ended => ended,
    };
}

pub(super) fn begin(r: &mut Runtime, now: u64, deadline: u64) -> Step {
    if !matches!(r.step, Step::Ready) {
        finish(Err(-14));
        return r.step;
    }
    if let Work::Asked(_, started) = work() {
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
    let Work::Asked(gather, _) = work() else {
        return None;
    };
    let count = gather.ask(MAX_RANDOM) as u8;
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
                    .unwrap_or(&[]),
                // It may say "again" (TPM_RC_RETRY). The rounds bound that.
                Err(Failure {
                    fault: Fault::Tpm(_),
                    ..
                }) => &[],
                Err(error)
                    if error.fault == Fault::Timeout && !r.transport.is_quarantined() =>
                {
                    finish(Err(-13));
                    &[]
                }
                Err(error) => return lost(error),
            };
            if let Work::Asked(gather, _) = work() {
                match gather.answer(bytes) {
                    Ok(false) => {}
                    Ok(true) => finish(Ok(())),
                    Err(_) => finish(Err(-12)),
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
    match r.transport.execute(&command, now, deadline, 10) {
        Ok(ticket) => Step::Random(ticket, Stage::Command),
        Err(error) => lost(error),
    }
}
