//! The kernel side of a trial release (B03 REL-05 sections 7.5 and 9;
//! ADR-B03-KERNEL-TRIAL-CONFIRM-20261222).
//!
//! The loader hands over the binding of the trial in BootInfo. Once `trial_watch` says
//! that the release is kept, the kernel writes `CONFIRM` one time and closes the window
//! (PCR 13 `SEAL`). When it says that the machine does not become good, the release gets
//! only the `SEAL` and a reset, and the loader counts the attempt.
//!
//! No process has a call or a handle for this. The kernel reads the readiness
//! words of its own pinned service slots; the binding never comes from ring 3.
use super::{codec, fail, fault, print_number, report_late, serial, Runtime, Step, LIMIT};
use boot_protocol::trial::{
    TrialHandoff, CONFIRM_INDEX, DIGEST_SEAL, HEALTH_LIST_DESKTOP, TRIAL_OFFSET, TRIAL_SIZE,
};
use boot_protocol::BootInfo;
use codec::{Auth, NvIndex, Password, PolicySession, Request, Response};
use core::ptr;
#[cfg(feature = "native-sign-in")]
use core::sync::atomic::{AtomicBool, Ordering};
use kernel_core::trial_watch::{Verdict, Watch};
use nieuw_os_tpm_crb::transport::{Fault, Poll, Ticket};

const PCR_PHASE: u8 = 13;
const CC_NV_WRITE: u32 = 0x137;

#[derive(Clone, Copy)]
enum State {
    Watching(Watch),
    Decided(bool),
    /// The one use of this boot has started; nothing leads back.
    Used(bool),
}

/// The command whose response is awaited (K1 to K4).
#[derive(Clone, Copy)]
pub enum Stage {
    Session,
    Pcr(PolicySession),
    Command(PolicySession),
    Write(PolicySession),
    /// A refused step left the session loaded.
    Flush,
    Seal,
    /// Only before the reset of an unhealthy trial: the power goes next.
    Clear,
    Read,
    /// The result is known; the locality is on its way back.
    Release,
}

#[cfg(feature = "native-sign-in")]
static STARTED: AtomicBool = AtomicBool::new(false);
static mut TRIAL: Option<(TrialHandoff, State)> = None;

fn trial() -> &'static mut Option<(TrialHandoff, State)> {
    // SAFETY: Written by `take` during single-CPU bootstrap and afterwards used
    // only from the kernel's session and TPM polls, with IF=0 and the kernel
    // held; no borrow outlives one of those calls.
    unsafe { &mut *ptr::addr_of_mut!(TRIAL) }
}

/// Whether the recovery image started because no installed copy of the system verifies.
#[cfg(feature = "native-sign-in")]
static DAMAGED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

#[cfg(feature = "native-sign-in")]
pub fn is_damaged() -> bool {
    DAMAGED.load(core::sync::atomic::Ordering::Relaxed)
}

/// Copy the loader's records during bootstrap.
pub fn take(info: &BootInfo) {
    #[cfg(feature = "native-sign-in")]
    {
        use boot_protocol::recovery::{Reason, RECOVERY_OFFSET, RECOVERY_SIZE};
        let address = info.bootinfo_start + RECOVERY_OFFSET;
        // SAFETY: As for the trial record below.
        let bytes = unsafe { ptr::read_unaligned(address as *const [u8; RECOVERY_SIZE]) };
        let damaged = Reason::from_bytes(&bytes) == Some(Reason::Damaged);
        DAMAGED.store(damaged, core::sync::atomic::Ordering::Relaxed);
    }
    let address = info.bootinfo_start + TRIAL_OFFSET;
    // SAFETY: BootInfo validation established a retained, identity-mapped
    // one-page handoff; the record lies within it (checked in boot-protocol) and
    // is copied by value before parsing. Every other boot left these bytes zero.
    let bytes = unsafe { ptr::read_unaligned(address as *const [u8; TRIAL_SIZE]) };
    // Also a record that this kernel cannot read is no ordinary start.
    #[cfg(feature = "native-sign-in")]
    STARTED.store(bytes != [0; TRIAL_SIZE], Ordering::Relaxed);
    let Some(record) = TrialHandoff::decode(&bytes) else {
        return;
    };
    print_number(b"UPDATE:TRIAL:ATTEMPT:", u64::from(record.attempt));
    if record.health_list != HEALTH_LIST_DESKTOP {
        serial::write(b"UPDATE:TRIAL:HEALTH_LIST_MISMATCH\n");
        return;
    }
    *trial() = Some((record, State::Watching(Watch::new())));
}

/// Whether the loader started this release as a trial, whatever became of it.
#[cfg(feature = "native-sign-in")]
pub fn is_trial() -> bool {
    trial().is_some()
}

/// The same, also when this kernel cannot read that record or does not know its health list.
#[cfg(feature = "native-sign-in")]
pub fn was_started_by_loader() -> bool {
    STARTED.load(Ordering::Relaxed)
}

/// One sample per tick from the session: is the machine good, and is a person signed in?
pub fn observe(now: u64, machine: bool, person: bool) {
    let Some((_, state)) = trial() else { return };
    let State::Watching(watch) = state else {
        return;
    };
    let waited = watch.waits_for_person();
    match watch.step(now, machine, person) {
        Verdict::Keep => *state = State::Decided(true),
        Verdict::Refuse => *state = State::Decided(false),
        Verdict::Wait if !waited && watch.waits_for_person() => {
            serial::write(b"UPDATE:TRIAL:WAITS_FOR_SIGN_IN\n");
        }
        Verdict::Wait => {}
    }
}

pub(super) fn decided() -> bool {
    matches!(trial(), Some((_, State::Decided(_))))
}

/// The verdict and what `CONFIRM` must hold.
fn verdict() -> (bool, [u8; 64]) {
    match trial() {
        Some((record, State::Decided(healthy) | State::Used(healthy))) => {
            (*healthy, record.confirmation())
        }
        _ => fail(b"TRIAL_STATE"),
    }
}

pub(super) fn begin(r: &mut Runtime, now: u64, deadline: u64) -> Step {
    let (healthy, _) = verdict();
    if let Some((_, state)) = trial() {
        *state = State::Used(healthy);
    }
    if !healthy {
        serial::write(b"UPDATE:TRIAL:UNHEALTHY\n");
    }
    if !matches!(r.step, Step::Ready) {
        return end(false, r.step);
    }
    match r.transport.acquire(now, deadline) {
        Ok(ticket) => Step::TrialAcquire(ticket),
        Err(error) => end(false, fault(error)),
    }
}

/// A fault while the locality was requested: nothing was written.
pub(super) fn unavailable(step: Step) -> Step {
    end(false, step)
}

pub(super) fn first(r: &mut Runtime, now: u64, deadline: u64) -> Step {
    let (healthy, record) = verdict();
    if !healthy {
        return seal(r, now, deadline);
    }
    // An unsalted, unbound policy session has no key: its nonce protects nothing
    // and needs no entropy. The policy is the PCR value and the command.
    let nonce_caller = &record[32..48];
    let request = Request::StartPolicySession { nonce_caller };
    submit(r, request, Stage::Session, now, deadline)
}

/// K3. After it no policy session of this boot can satisfy `CONFIRM`.
fn seal(r: &mut Runtime, now: u64, deadline: u64) -> Step {
    let request = Request::PcrExtend {
        pcr: PCR_PHASE,
        auth: empty(),
        digest: &DIGEST_SEAL,
    };
    submit(r, request, Stage::Seal, now, deadline)
}

pub(super) fn advance(
    r: &mut Runtime,
    ticket: Ticket,
    stage: Stage,
    now: u64,
    deadline: u64,
) -> Step {
    if matches!(stage, Stage::Release) {
        return match r.transport.poll_released(ticket, now) {
            Ok(true) => Step::Ready,
            Ok(false) => Step::Trial(ticket, stage),
            Err(error) => fault(error),
        };
    }
    let response = match r.transport.poll(ticket, now) {
        Ok(Poll::Pending) => return Step::Trial(ticket, stage),
        Ok(Poll::Complete(response)) => Some(response),
        // The TPM refused the command; the transport stays usable.
        Err(error) if matches!(error.fault, Fault::Tpm(_)) => None,
        // The outcome of a write is unknown. It is not sent again: the loader
        // reads `CONFIRM` at the next boot.
        Err(error) => {
            report_late(r);
            return end(false, fault(error));
        }
    };
    let (healthy, record) = verdict();
    let index = NvIndex::new(CONFIRM_INDEX).unwrap_or_else(|_| fail(b"ENCODE"));
    let (request, next) = match (stage, response) {
        (Stage::Session, Some(Response::Session { handle, .. })) => (
            Request::PolicyPcr {
                session: handle,
                pcr: PCR_PHASE,
            },
            Stage::Pcr(handle),
        ),
        (Stage::Pcr(session), Some(Response::Empty)) => (
            Request::PolicyCommandCode {
                session,
                code: CC_NV_WRITE,
            },
            Stage::Command(session),
        ),
        (Stage::Command(session), Some(Response::Empty)) => (
            Request::NvWrite {
                index,
                auth: Auth::Policy(session),
                data: &record,
                offset: 0,
            },
            Stage::Write(session),
        ),
        // Written, or no session was made: close the window.
        (Stage::Write(_), Some(_)) | (Stage::Session | Stage::Flush, _) => {
            return seal(r, now, deadline)
        }
        // Refused: only a successful write ends the session by itself.
        (Stage::Pcr(session) | Stage::Command(session) | Stage::Write(session), _) => {
            (Request::FlushContext { session }, Stage::Flush)
        }
        (Stage::Seal, Some(Response::Empty)) if healthy => (
            Request::NvRead {
                index,
                auth: empty(),
                size: 64,
                offset: 0,
            },
            Stage::Read,
        ),
        // Sealed or not, the reset follows, and also when this command fails.
        (Stage::Seal, _) if !healthy && !r.orderly.withheld() => {
            (Request::Shutdown(codec::Startup::Clear), Stage::Clear)
        }
        (Stage::Seal | Stage::Clear | Stage::Read | Stage::Release, response) => {
            if matches!((stage, &response), (Stage::Clear, Some(_))) {
                serial::write(b"TPMCRB:CLEAR\n");
            }
            let confirmed = matches!(
                (stage, response),
                (Stage::Read, Some(Response::Data { len: 64, bytes })) if bytes[..64] == record
            );
            let step = match r.transport.release(now, deadline) {
                Ok(ticket) => Step::Trial(ticket, Stage::Release),
                Err(error) => fault(error),
            };
            return end(confirmed, step);
        }
    };
    submit(r, request, next, now, deadline)
}

fn empty() -> Password<'static> {
    Password::new(&[]).unwrap_or_else(|_| fail(b"ENCODE"))
}

fn submit(r: &mut Runtime, request: Request, next: Stage, now: u64, deadline: u64) -> Step {
    let mut bytes = [0u8; codec::MAX_COMMAND];
    let command = codec::encode(request, &mut bytes).unwrap_or_else(|_| fail(b"ENCODE"));
    match r.transport.execute(&command, now, deadline, LIMIT) {
        Ok(ticket) => Step::Trial(ticket, next),
        Err(error) => end(false, fault(error)),
    }
}

/// Report the result. An unhealthy trial ends the boot here.
fn end(confirmed: bool, step: Step) -> Step {
    let (healthy, _) = verdict();
    if healthy {
        serial::write(if confirmed {
            b"UPDATE:TRIAL:CONFIRMED\n"
        } else {
            b"UPDATE:TRIAL:CONFIRM_UNKNOWN\n"
        });
        return step;
    }
    #[cfg(feature = "native-auth-tpm")]
    crate::m2::m3::derivation::finish();
    // Called with IF=0. Storage is crash-consistent; a machine without a reset
    // register powers off, and one without either keeps an unconfirmed trial.
    #[cfg(feature = "automatic-reset")]
    crate::m2::session::end(boot_protocol::session::State::Failed, b"UNHEALTHY_TRIAL");
    crate::m2::power::reset();
    crate::m2::power::off();
    step
}
