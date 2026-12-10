//! FR-L04: the L02 qsim job service and its caller as two extra ring-3
//! processes beside the window session. The kernel only builds the same two
//! endpoint channels as the standalone profile and observes the private report
//! words; parsing, quota policy and simulation stay in ring 3. Any job failure,
//! timeout or exit ends only these two processes, never the session.
//!
//! In this profile this file is the `window_session` module of m3.rs: it wraps
//! the unchanged window session (`session`) and adds the job around each hook,
//! so m3.rs needs only one path attribute and keeps its line numbers.
use super::*;
use capability_core::{PROCESS_EXITED, PROCESS_FAULTED, PROCESS_KILLED, RECV, SEND};
#[path = "window_session.rs"]
mod session;

pub(super) fn process_elf(slot: usize) -> &'static [u8] {
    session::process_elf(slot)
}
pub(super) fn restart(s: &mut State, slot: usize, a: [u64; 6]) -> (i64, u64) {
    session::restart(s, slot, a)
}
pub(super) fn manifest(s: &mut State) {
    session::manifest(s);
    if let Err(reason) = start(s) {
        end(s, Some(reason));
    }
}
/// Before the session poll: a job never outlives the session's own cleanup.
pub(super) fn poll(s: &mut State) {
    job_poll(s);
    session::poll(s);
}
pub(super) fn observe_exit(s: &State, slot: usize, counter: u64) {
    if !observe_end(s, slot, PROCESS_EXITED, s.last_event.code) {
        session::observe_exit(s, slot, counter);
    }
}
pub(super) fn observe_fault(s: &State, slot: usize, context: &[u64; 22], counter: u64) {
    if !observe_end(s, slot, PROCESS_FAULTED, context[15]) {
        session::observe_fault(s, slot, context, counter);
    }
}
pub(super) fn observe_invalid_return(s: &State, slot: usize) {
    if !observe_end(s, slot, PROCESS_FAULTED, 13) {
        session::observe_invalid_return(s, slot);
    }
}
use core::sync::atomic::{AtomicU64, AtomicU8, Ordering::Relaxed};

const ELF: &[u8] = include_bytes!(env!("NOS_QSIM_JOB_ELF"));
// Fixed window-session roles (window_session.rs): user init and compositor.
const INIT: usize = 0;
const COMP: usize = 4;
// The window manifest boots slots 0..8; the job owns the next two.
const SLOTS: [usize; 2] = [8, 9];
const REPORT_WORDS: usize = 15;
// The standalone L02 deadline, counted from the job's own start.
const TIMEOUT_TICKS: u64 = 4000;
const SPAWN_FRAME_MARGIN: usize = 64;

const IDLE: u8 = 0;
const RUNNING: u8 = 1;
const ENDED: u8 = 2;
const REPORTED: u8 = 3;
// KERNEL held, one CPU: atomics only avoid a `static mut`, not a race.
static PHASE: AtomicU8 = AtomicU8::new(IDLE);
static START: AtomicU64 = AtomicU64::new(0);
static END: AtomicU64 = AtomicU64::new(0);
static LEFT: AtomicU8 = AtomicU8::new(0);
const LEFT_REASONS: [&[u8]; 4] = [b"", b"EXIT", b"FAULT", b"INVALID_RETURN"];

fn snapshot(process: &Process) -> [u64; REPORT_WORDS] {
    core::array::from_fn(|word| read_word(process.physical(DATA + word as u64 * 8)))
}

fn start(s: &mut State) -> Result<(), &'static [u8]> {
    let pages = user::parse(ELF).map_err(|_| b"IMAGE".as_slice())?.pages;
    let e = m4::engine();
    if SLOTS
        .iter()
        .any(|&slot| s.processes[slot].status != Status::Dead)
        || s.free_count() < 2 * (pages + SPAWN_FRAME_MARGIN)
        || e.available_processes() < 2
        || e.available_endpoints() < 2
    {
        return Err(b"CAPACITY");
    }
    for slot in SLOTS {
        s.spawn_process_from(slot, ELF);
    }
    PHASE.store(RUNNING, Relaxed);
    START.store(s.ticks, Relaxed);
    let [service, client] = SLOTS.map(|slot| s.processes[slot].pid);
    let e = m4::engine();
    e.register(service).map_err(|_| b"REGISTER".as_slice())?;
    e.register(client).map_err(|_| b"REGISTER".as_slice())?;
    // Each side holds exactly one receive and one send leaf; roots are closed.
    let mut channel = |owner: u64, sender: u64| -> Result<(u64, u64), &'static [u8]> {
        let root = e
            .create_endpoint(owner)
            .map_err(|_| b"ENDPOINT".as_slice())?;
        let send = e
            .bootstrap_delegate(owner, root, sender, SEND)
            .map_err(|_| b"SEND".as_slice())?;
        let recv = e
            .derive(owner, root, RECV)
            .map_err(|_| b"RECV".as_slice())?;
        e.close(owner, root).map_err(|_| b"ROOT_CLOSE".as_slice())?;
        Ok((recv, send))
    };
    let (request_recv, request_send) = channel(service, client)?;
    let (reply_recv, reply_send) = channel(client, service)?;
    for (slot, role, peer, own, other) in [
        (SLOTS[0], 1, client, request_recv, reply_send),
        (SLOTS[1], 2, service, request_send, reply_recv),
    ] {
        for (at, value) in [(0, role), (24, peer), (32, own), (40, other)] {
            write_word(s.processes[slot].physical(DATA + at), value);
        }
    }
    for slot in SLOTS {
        let report = snapshot(&s.processes[slot]);
        if report[1] != 0
            || report[2] != s.processes[slot].pattern
            || report[6..].iter().any(|value| *value != 0)
        {
            return Err(b"MANIFEST_REPORT");
        }
    }
    if !m4::engine().check_invariants() {
        return Err(b"MANIFEST_CAPABILITIES");
    }
    serial::write(b"QSIMJOB:MANIFEST:PASS\n");
    Ok(())
}

/// A job process left on its own (exit, fault or invalid return). Record it for
/// the next poll, which ends the rest of the job; the session is not involved.
fn observe_end(s: &State, slot: usize, state: u8, code: u64) -> bool {
    if !SLOTS.contains(&slot) {
        return false;
    }
    print_number(b"QSIMJOB:LEFT_SLOT:", slot as u64);
    m4::engine().process_died(s.processes[slot].pid, state, code);
    let reason = match state {
        PROCESS_EXITED => 1,
        PROCESS_FAULTED if code == 13 && s.last_event.vector == 256 => 3,
        _ => 2,
    };
    LEFT.store(reason, Relaxed);
    true
}

fn job_poll(s: &mut State) {
    match PHASE.load(Relaxed) {
        RUNNING => match check(s) {
            Ok(false) => {}
            Ok(true) => end(s, None),
            Err(reason) => end(s, Some(reason)),
        },
        // Evidence that the session still schedules its own roles after the job.
        ENDED
            if s.ticks > END.load(Relaxed)
                && [INIT, COMP]
                    .iter()
                    .all(|&slot| s.processes[slot].status != Status::Dead) =>
        {
            print_number(b"QSIMJOB:SESSION_ALIVE_TICKS:", s.ticks - END.load(Relaxed));
            serial::write(b"QSIMJOB:SESSION:ALIVE\n");
            PHASE.store(REPORTED, Relaxed);
        }
        _ => {}
    }
}

fn check(s: &State) -> Result<bool, &'static [u8]> {
    let left = LEFT.load(Relaxed);
    if left != 0 {
        return Err(LEFT_REASONS[usize::from(left)]);
    }
    // Init exits only to end the session; the job must not outlive it.
    if s.processes[INIT].status == Status::Dead {
        return Err(b"SESSION_ENDED");
    }
    if s.ticks.saturating_sub(START.load(Relaxed)) >= TIMEOUT_TICKS {
        return Err(b"TIMEOUT");
    }
    let [service, client] = SLOTS.map(|slot| snapshot(&s.processes[slot]));
    for (slot, report) in SLOTS.into_iter().zip([service, client]) {
        if report[2] != s.processes[slot].pattern || (report[1] == 0 && report[6] != 0) {
            return Err(b"PRIVATE_REPORT");
        }
        if report[6] > 1 {
            return Err(b"APP_FAILURE");
        }
    }
    if service[6] != 1 || client[6] != 1 {
        return Ok(false);
    }
    // The same result oracle as the standalone native-qsim-job profile.
    if service[0] != 1
        || client[0] != 2
        || service[3] != s.processes[SLOTS[1]].pid
        || client[3] != s.processes[SLOTS[0]].pid
        || [service[4], service[5], client[4], client[5], service[10]].contains(&0)
        || service[7] != 15
        || client[7] != 15
        || [service[8], service[9], client[8], client[9]] != [7; 4]
        || [service[11], client[11], service[12], client[12]] != [1; 4]
        || service[13] != 2
        || client[13] != 2
        || !(1..=65536).contains(&service[14])
    {
        return Err(b"RESULT_MISMATCH");
    }
    print_number(b"QSIMJOB:SERVICE_PID:", s.processes[SLOTS[0]].pid);
    print_number(b"QSIMJOB:CLIENT_PID:", s.processes[SLOTS[1]].pid);
    print_number(b"QSIMJOB:SERVICE_MAX_WORK:", service[10]);
    print_number(b"QSIMJOB:SERVICE_PEAK_ARENA:", service[14]);
    print_number(b"QSIMJOB:JOB_TICKS:", s.ticks - START.load(Relaxed));
    serial::write(b"QSIMJOB:BELL:PASS\nQSIMJOB:SIX_QUBIT:PASS\n");
    serial::write(b"QSIMJOB:CANCEL:PASS\nQSIMJOB:WORK_BUDGET:PASS\n");
    serial::write(b"QSIMJOB:RESULT_PAGING:PASS\nQSIMJOB:IPC_AUTHORITY:PASS\n");
    Ok(true)
}

/// End only the job: kill and reclaim its live processes. A clean end must
/// return exactly the job's frames, processes, endpoints and four handles.
fn end(s: &mut State, failure: Option<&[u8]>) {
    if let Some(reason) = failure {
        serial::write(b"QSIMJOB:JOB_FAILED:");
        serial::write(reason);
        serial::write(b"\n");
    }
    let before = m4::engine().stats();
    let free = s.free_count();
    let mut released = 0usize;
    // A refusal before the spawn (IDLE) leaves slots the job never owned untouched.
    let spawned = PHASE.load(Relaxed) == RUNNING;
    for slot in SLOTS.into_iter().filter(|_| spawned) {
        let p = &s.processes[slot];
        if p.status == Status::Dead {
            continue;
        }
        released += p.count
            + p.kernel_frames.len()
            + p.paging.as_ref().map_or(0, |x| x.owned_table_count());
        m4::engine().process_died(p.pid, PROCESS_KILLED, 0);
        s.processes[slot].status = Status::Dying;
        s.cleanup(slot);
    }
    let after = m4::engine().stats();
    PHASE.store(ENDED, Relaxed);
    END.store(s.ticks, Relaxed);
    if failure.is_some() {
        return;
    }
    if s.free_count() != free + released
        || before.processes.checked_sub(after.processes) != Some(2)
        || before.endpoints.checked_sub(after.endpoints) != Some(2)
        || before.handles.checked_sub(after.handles) != Some(4)
        || before.queued_messages != after.queued_messages
        || !m4::engine().check_invariants()
    {
        serial::write(b"QSIMJOB:JOB_FAILED:CLEANUP\n");
        return;
    }
    print_number(b"QSIMJOB:CLEANUP_FRAMES:", released as u64);
    serial::write(b"QSIMJOB:CLEANUP:PASS\nQSIMJOB:PASS\n");
}
