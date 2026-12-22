//! Two fixed L02 roles beyond the product app slots. Neither receives a
//! device, app, storage or launch capability. The service knows only its
//! caller. The caller accepts work only from init and replies to its registry.
use super::*;

pub(super) const SERVICE: usize = BASE + EXTRA_APPS;
pub(super) const CALLER: usize = SERVICE + 1;

pub(super) fn manifest(s: &State, registry_root: u64) {
    let [init, service, caller] = [INIT, SERVICE, CALLER].map(|i| s.processes[i].pid);
    let e = m4::engine();
    let (request_rx, request_tx) = channel(e, service, caller);
    let (reply_rx, reply_tx) = channel(e, caller, service);
    let (run_rx, run_tx) = channel(e, caller, init);
    let result_tx = e
        .bootstrap_delegate(init, registry_root, caller, SEND)
        .unwrap();
    // L02 words 0..120 retain their standalone interpretation. Role 3 is
    // the interactive caller, with a separate init-facing pair at 128/136.
    for (slot, role, peer, request, reply) in [
        (SERVICE, 4, caller, request_rx, reply_tx),
        (CALLER, 3, service, request_tx, reply_rx),
    ] {
        for (offset, value) in [(0, role), (24, peer), (32, request), (40, reply)] {
            put(s, slot, offset, value);
        }
    }
    put(s, CALLER, 120, init);
    put(s, CALLER, 128, run_rx);
    put(s, CALLER, 136, result_tx);
    put(s, INIT, 560, run_tx);
    put(s, INIT, 568, caller);
    require(
        e.process_usage(service).unwrap().handles == 2
            && e.process_usage(caller).unwrap().handles == 4,
        b"QSIM_CAPACITY",
    );
    serial::write(b"QSIMJOB:MANIFEST:PASS\n");
    print_number(b"QSIMJOB:SERVICE_PID:", service);
    print_number(b"QSIMJOB:CLIENT_PID:", caller);
}

/// Only aggregate reference-suite counters, observed once after the
/// compositor accepted the reply. Never interpret a report as authority.
pub(super) fn observe(s: &mut State) {
    use core::sync::atomic::{AtomicU64, Ordering::Relaxed};
    static LAST: AtomicU64 = AtomicU64::new(0);
    static SECOND_AT: AtomicU64 = AtomicU64::new(0);
    // Process teardown runs before this poll. Never read a retired mapping.
    // The pair is fixed by the manifest. No report can select another slot.
    if [CALLER, SERVICE]
        .iter()
        .all(|&i| s.processes[i].status == Status::Dead)
    {
        return;
    }
    let stopped = [CALLER, SERVICE]
        .iter()
        .any(|&i| s.processes[i].status == Status::Dead || word(s, i, 48) >= 0x100);
    let expired = s.processes[INIT].status != Status::Dead && word(s, INIT, 584) == 1;
    if stopped || expired {
        serial::write(b"QSIMJOB:FAIL:JOB\n");
        finish(s);
        return;
    }
    if s.processes[INIT].status == Status::Dead || s.processes[COMP].status == Status::Dead {
        return;
    }
    let count = word(s, COMP, 920);
    // Observe both roles again on a later tick, before the user locks the session.
    let second = SECOND_AT.load(Relaxed);
    if second != 0 && s.ticks > second {
        print_number(b"QSIMJOB:SESSION_ALIVE_TICKS:", s.ticks - second);
        SECOND_AT.store(0, Relaxed);
    }
    // The final IPC reply can reach the desktop before the service
    // publishes its counters. Retry on the next sample without consuming
    // this desktop count or reading the preceding suite's report.
    if word(s, SERVICE, 48) != 1 || word(s, CALLER, 48) != 1 {
        return;
    }
    // The host captures the screen at the marker below, so wait until the desktop
    // has drawn this result: it clears 528 before it publishes the count and
    // sets it again once no damage is left.
    if word(s, COMP, 528) != 1 {
        return;
    }
    if LAST.swap(count, Relaxed) == count || count == 0 {
        return;
    }
    print_number(b"QSIMJOB:DESKTOP:", count);
    for (name, offset) in [
        (b"QSIMJOB:SERVICE_CASES:".as_slice(), 56),
        (b"QSIMJOB:REPLIES:", 64),
        (b"QSIMJOB:REQUESTS:", 72),
        (b"QSIMJOB:MAX_WORK:", 80),
        (b"QSIMJOB:CANCELLATIONS:", 88),
        (b"QSIMJOB:DEADLINES:", 96),
        (b"QSIMJOB:COMPLETED:", 104),
        (b"QSIMJOB:PEAK_ARENA:", 112),
    ] {
        print_number(name, word(s, SERVICE, offset));
    }
    print_number(b"QSIMJOB:CALLER_CASES:", word(s, CALLER, 56));
    print_number(
        b"QSIMJOB:JOB_TICKS:",
        s.ticks.saturating_sub(word(s, INIT, 576)),
    );
    if count == 2 {
        SECOND_AT.store(s.ticks, Relaxed);
    }
}

pub(super) fn finish(s: &mut State) {
    if [CALLER, SERVICE]
        .iter()
        .all(|&i| s.processes[i].status == Status::Dead)
    {
        return;
    }
    let free = s.free_count();
    let mut released = 0;
    for slot in [CALLER, SERVICE] {
        let p = &s.processes[slot];
        if p.status != Status::Dead {
            released += p.count
                + p.kernel_frames.len()
                + p.paging.as_ref().map_or(0, |x| x.owned_table_count());
            let pid = p.pid;
            m4::engine().process_died(pid, PROCESS_KILLED, 0);
            s.processes[slot].status = Status::Dying;
            s.cleanup(slot);
        }
    }
    require(
        free.checked_add(released) == Some(s.free_count()),
        b"QSIM_FRAME_COUNT",
    );
    print_number(b"QSIMJOB:CLEANUP_FRAMES:", released as u64);
    serial::write(b"QSIMJOB:CLEANUP:PASS\n");
}
