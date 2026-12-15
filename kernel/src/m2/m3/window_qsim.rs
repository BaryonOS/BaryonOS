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
}

/// Only aggregate reference-suite counters, observed once after the
/// compositor accepted the reply. Never interpret a report as authority.
pub(super) fn observe(s: &State) {
    use core::sync::atomic::{AtomicU64, Ordering::Relaxed};
    static LAST: AtomicU64 = AtomicU64::new(0);
    if [COMP, CALLER, SERVICE]
        .iter()
        .any(|&i| s.processes[i].status == Status::Dead)
    {
        return;
    }
    let count = word(s, COMP, 920);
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
}

pub(super) fn finish(s: &mut State) {
    for slot in [CALLER, SERVICE] {
        if s.processes[slot].status != Status::Dead {
            let pid = s.processes[slot].pid;
            m4::engine().process_died(pid, PROCESS_KILLED, 0);
            s.processes[slot].status = Status::Dying;
            s.cleanup(slot);
        }
    }
    serial::write(b"QSIMJOB:CLEANUP:PASS\n");
}
