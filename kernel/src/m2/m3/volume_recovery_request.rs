//! Syscall 0x95 ASK_RECOVERY (issue #1832, D1): the sign-in service asks for one start of
//! the recovery image. The call has no arguments. What is written and where comes from
//! `update_core::request_job` and from the disk record of the loader; here the steps only
//! go through the queue of that disk, between the requests of the volume service. Both disk
//! drivers clear their buffer before each read, so the last look never sees what was written
//! from here.
use super::*;
use boot_protocol::boot_disk::BootDisk;
use kernel_core::auth_signal::Caller;
use update_core::request_job::{Job, Step};

const DENIED: i64 = -5;

/// No process: its number is never given out, and no handle names this object.
pub(super) const BINDING: Binding = Binding {
    pid: u64::MAX,
    object_key: u64::MAX,
};

struct Request {
    job: Job,
    ticket: u64,
}
static mut REQUEST: Request = Request {
    job: Job::new(),
    ticket: 0,
};
fn request() -> &'static mut Request {
    // SAFETY: Used only by the 0x95 call, the storage state and the broker tick, each with
    // KERNEL held and IF=0. No borrow outlives the function that took it.
    unsafe { &mut *ptr::addr_of_mut!(REQUEST) }
}

/// 0: the block holds the request, and the disk said so. -8: call again. Another value
/// says nothing about the block, except that nobody may take it for asked.
pub(in crate::m2::m3) fn call(s: &State, slot: usize, args: [u64; 6]) -> i64 {
    let live = matches!(s.processes[slot].status, Status::Ready | Status::Running);
    ask(s, slot, live, args)
}
fn ask(s: &State, slot: usize, live: bool, args: [u64; 6]) -> i64 {
    let holder = s.auth.held_by(Caller {
        slot,
        pid: s.processes[slot].pid,
        live,
    });
    if holder.is_none() {
        return DENIED;
    }
    if args != [0; 6] {
        return -1;
    }
    // Only an ordinary start of the confirmed release, as the TPM and the loader's record
    // say, and only while nobody is signed in.
    if super::super::window_session::RECOVERY
        || super::super::window_session::installer::is_installing()
        || super::super::tpm_fixture::trial::was_started_by_loader()
        || !super::super::tpm_fixture::auth::ordinary_start()
        || super::super::window_session::sign_in::signed_in(s)
        || first_sector().is_none()
    {
        return DENIED;
    }
    request()
        .job
        .call(s.ticks, super::super::window_session::ending())
}

/// TEST: the call as the runner orders it, from another process, with bytes in a register,
/// and as it has to be; the answer of each.
#[cfg(feature = "test-window-session-sign-in")]
pub(in crate::m2::m3) fn probe(s: &State, screen: usize, auth: usize) {
    for (label, slot, args) in [
        (b"WINDOW:SIGN_IN:ASK:OTHER:".as_slice(), screen, [0; 6]),
        (b"WINDOW:SIGN_IN:ASK:INIT:", 0, [0; 6]),
        (b"WINDOW:SIGN_IN:ASK:WORDS:", auth, [0, 0, 0, 0, 0, 1]),
        (b"WINDOW:SIGN_IN:ASK:RIGHT:", auth, [0; 6]),
    ] {
        // A process that waits for a message makes no call, but it is there.
        let live = !matches!(s.processes[slot].status, Status::Dead | Status::Dying);
        let code = ask(s, slot, live, args);
        super::super::print_number(label, code.unsigned_abs());
    }
}

/// TEST: the disk has the write now.
#[cfg(feature = "test-window-session-sign-in")]
pub(in crate::m2::m3) fn writes() -> bool {
    request().job.runs() == Some(Step::Write)
}

/// A step runs or waits, so the computer does not stop yet.
pub(super) fn active() -> bool {
    request().job.active()
}

/// The store on the disk that the loader recorded, while that disk is still the one that
/// was checked. A reset of the disk checks it again.
fn first_sector() -> Option<u64> {
    let BootDisk::Captured { store, .. } = crate::m2::disk() else {
        return None;
    };
    let (sector, sectors) = Step::Look.sectors();
    (store.count >= u64::from(sector + sectors) && confirmed_drive().is_some())
        .then_some(store.first)
}

/// After the progress of the disk in this tick.
pub(super) fn proceed(s: &State) {
    let request = request();
    collect(request, s.ticks);
    let Some(step) = request.job.next(s.ticks) else {
        return;
    };
    let lane = &runtime().lanes[0];
    if lane.resetting || lane.error.is_some() || lane.policy.phase() != Phase::Ready {
        // Another request, or a reset, which ends by itself or closes the disk.
        if lane.quarantined {
            request.job.fail(s.ticks);
        }
        return;
    }
    let Some(first) = first_sector() else {
        return request.job.fail(s.ticks);
    };
    let (sector, count) = step.sectors();
    let sector = first + u64::from(sector);
    let block = request.job.block();
    let (operation, input) = match step {
        Step::Flush => (Operation::Flush, None),
        Step::Write => (
            Operation::Write {
                sector,
                count: count.into(),
            },
            Some(&block[..]),
        ),
        Step::Header | Step::Look | Step::Check => (
            Operation::Read {
                sector,
                offset: 0,
                length: u64::from(count) * 512,
            },
            None,
        ),
    };
    match submit(s, 0, BINDING, operation, input) {
        Ok(ticket) => {
            request.ticket = ticket;
            request.job.sent();
        }
        Err(-8) => {}
        Err(_) => request.job.fail(s.ticks),
    }
}

/// The result of the step that runs, as `device_call` gives it to a process.
fn collect(request: &mut Request, now: u64) {
    let lane = &mut runtime().lanes[0];
    if lane.error.is_some_and(|(r, _)| r.binding == BINDING) {
        let failed = lane.error.take().unwrap().0;
        if lane.policy.peek(BINDING, failed.ticket).is_ok() {
            let _ = lane.policy.consume(BINDING, failed.ticket);
        } else if !failed.operation.is_mutating() {
            // The reset that still runs drops it.
            lane.ended_read = Some(failed.ticket);
        }
        request.job.fail(now);
    } else if let Ok(done) = lane.policy.peek(BINDING, request.ticket) {
        let read = match done.operation {
            Operation::Read { .. } => usize::from(done.length),
            _ => 0,
        };
        if done.completion == Some(Completion::Success) {
            request.job.finished(&lane.data[..read], now);
        } else {
            request.job.fail(now);
        }
        let _ = lane.policy.consume(BINDING, request.ticket);
        #[cfg(feature = "test-window-session-sign-in")]
        serial::write(b"WINDOW:SIGN_IN:ASK:STEP\n");
    }
}
