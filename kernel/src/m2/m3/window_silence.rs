//! First sign of a hang (SERVICE-STATE-CONTRACT.md, "Hang detection"): the
//! processor time that a process used since it last called the kernel. It finds a
//! loop, not a service that waits for ever. It only records: nothing is replaced,
//! ended or slowed down, and an app is never reported.
use super::*;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};
use system_journal::{FaultClass, RestartOutcome};

/// Ticks of 10 ms. Provisional: short KVM runs under load stayed far below it.
/// The endurance runs decide the limit per service before anything acts on it.
const LIMIT: u64 = 100;

/// Per slot: processor time at the last kernel call, and the process last reported.
static CALLED: [AtomicU64; SLOTS] = [const { AtomicU64::new(0) }; SLOTS];
static REPORTED: [AtomicU64; SLOTS] = [const { AtomicU64::new(0) }; SLOTS];

/// At every kernel call of the process in `slot` (m3.rs, vector 128), so that the
/// time is counted and not sampled at a tick.
pub(in crate::m2::m3) fn called(slot: usize, cpu_ticks: u64) {
    if let Some(called) = CALLED.get(slot) {
        called.store(cpu_ticks, Relaxed);
    }
}

pub(super) fn poll(s: &State) {
    for (slot, p) in s.processes[..SLOTS].iter().enumerate() {
        let called = CALLED[slot].load(Relaxed);
        // A lower count means a new process in this slot.
        if p.cpu_ticks < called || p.status == Status::Dead {
            CALLED[slot].store(p.cpu_ticks, Relaxed);
            continue;
        }
        let silent = p.cpu_ticks - called;
        #[cfg(feature = "test-window-session-net-recovery")]
        measure(slot, silent);
        if silent < LIMIT || APPS.contains(&slot) || REPORTED[slot].swap(p.pid, Relaxed) == p.pid {
            continue;
        }
        print_number(b"SERVICE:SILENT:", slot as u64);
        if let Some(service) = services::identity(slot) {
            let outcome = RestartOutcome::NotAttempted;
            services::report(s, service, FaultClass::Timeout, outcome);
        }
    }
}

/// The longest time per slot, printed only at a next step so that a hang does not
/// flood the log.
#[cfg(feature = "test-window-session-net-recovery")]
fn measure(slot: usize, silent: u64) {
    static LONGEST: [AtomicU64; SLOTS] = [const { AtomicU64::new(0) }; SLOTS];
    if silent <= LONGEST[slot].fetch_max(silent, Relaxed) {
        return;
    }
    if [1, 2, 3, 5, 10, 20, 50, 100, 200, 500, 1000].contains(&silent) {
        let mut line = serial::Line::new();
        line.push(b"RECOVERY:SILENT:")
            .decimal(slot as u64)
            .push(b":")
            .decimal(silent)
            .push(b"\n");
        serial::write(line.as_bytes());
    }
}
