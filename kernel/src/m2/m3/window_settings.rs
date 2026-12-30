//! #1198 part D: the resident desktop settings service in the window
//! session's last slot. Its only storage authority is the volume service's
//! system-domain ingress (domain 2); its only client is the current
//! compositor, through a link rebuilt with every group construction. It holds
//! no display, input, network, entropy, block, launch or power grant, and no
//! endpoint of domains 0 or 1. Its exit, fault or invalid return ends only
//! this service (WINDOW:SETTINGS:ENDED): cleanup runs as for an app end, the
//! compositor keeps its local defaults, and nothing restarts it.
use super::*;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};
use system_journal::{Incident, INCIDENT_BYTES};

/// After every role, app, AUTH and qsim slot, so no existing slot moves.
pub(super) const SLOT: usize = SLOTS - 1;
pub(super) const ELF: &[u8] = include_bytes!(env!("NOS_SETTINGS_SERVICE_ELF"));
/// settings-service word 0: volume slot 3 is volume-core's SYSTEM_DOMAIN 2.
const VOLUME_SLOT: u64 = 3;
/// Compositor word 696: the non-zero request epoch the service echoes.
const LINK_EPOCH: u64 = 1;
/// Compositor report word (window-session `settings::REPORT`): the settings
/// record its shell shows from a service reply, 0 before any reply.
const SHOWN: u64 = 928;

/// Service words: how many incidents this session had, and the last `RECENT`
/// of them. The service stores them in the lasting log (264: stored, 272: lost).
const INCIDENTS: u64 = 256;
const INCIDENT: u64 = 512;
const RECENT: u64 = 8;
/// The kernel's own count: the service can write its words.
static REPORTED: AtomicU64 = AtomicU64::new(0);

/// The settings principal's compositor-link handles (72 receive, 80 reply
/// send), closed before the next construction; the last reported
/// (serving, served, dropped) words; the last reported compositor SHOWN; and
/// the last reported (stored, lost) incidents.
static mut STATE: ([u64; 2], [u64; 3], u64, [u64; 2]) = ([0; 2], [u64::MAX; 3], u64::MAX, [0; 2]);
fn state() -> &'static mut ([u64; 2], [u64; 3], u64, [u64; 2]) {
    // SAFETY: KERNEL held, IF=0, nonreentrant manifest/restart/poll callbacks;
    // no borrow survives scheduling and no user pointer is retained.
    unsafe { &mut *ptr::addr_of_mut!(STATE) }
}

/// Every function below touches the slot only while it is alive: a dead
/// slot has no mappings, so even reading its words would panic the kernel.
fn alive(s: &State) -> bool {
    s.processes[SLOT].status != Status::Dead
}

pub(super) fn least_privilege(e: &Engine, pid: u64, handles: &[u64]) {
    for &handle in handles {
        require(
            e.check_display(pid, handle).is_err()
                && e.check_input(pid, handle).is_err()
                && e.check_entropy(pid, handle).is_err()
                && e.check_network(pid, handle).is_err()
                && e.check_block(pid, handle, BLOCK_READ).is_err()
                && e.check_launch(pid, handle).is_err(),
            b"SERVICE_AUTHORITY",
        );
    }
}

/// The volume link; call after the VOLUME words and before `link`.
pub(super) fn manifest(s: &State) {
    let [volume, settings] = [VOLUME, SLOT].map(|slot| s.processes[slot].pid);
    let e = m4::engine();
    let (ingress, request) = channel(e, volume, settings);
    let (receive, reply) = channel(e, settings, volume);
    // Volume words 144/152/184: the third ingress, its reply and its only client.
    for (at, value) in [(144, ingress), (152, reply), (184, settings)] {
        put(s, VOLUME, at, value);
    }
    for (at, value) in [
        (0, VOLUME_SLOT),
        (32, word(s, VOLUME, 32)),
        (56, receive),
        (64, request),
        (176, volume),
    ] {
        put(s, SLOT, at, value);
    }
    least_privilege(e, settings, &[receive, request]);
}

/// What ended the previous session.
pub(super) fn report_previous(s: &State) {
    if let Some(incident) = crate::m2::session::previous() {
        report(s, &incident);
    }
}

pub(super) fn report(s: &State, incident: &Incident) {
    if !alive(s) {
        return;
    }
    let number = REPORTED.fetch_add(1, Relaxed);
    let at = INCIDENT + number % RECENT * INCIDENT_BYTES as u64;
    for (offset, word) in (0..).step_by(8).zip(incident.to_bytes().as_chunks::<8>().0) {
        put(s, SLOT, at + offset, u64::from_le_bytes(*word));
    }
    put(s, SLOT, INCIDENTS, number + 1);
}

/// A fresh compositor gets a fresh link; the service re-reads words 72, 80
/// and 184 when word 192 (the group generation) changes. `answers` is the
/// compositor's endpoint for service messages.
pub(super) fn link(s: &State, comp: u64, answers: u64, generation: u64) {
    // Ended: the fresh compositor page keeps 672..696 zero (local-only).
    if !alive(s) {
        return;
    }
    let settings = s.processes[SLOT].pid;
    let e = m4::engine();
    let (from, request) = channel(e, settings, comp);
    let answer = e.derive(comp, answers, RECV).unwrap();
    let to = e.bootstrap_delegate(comp, answers, settings, SEND).unwrap();
    for (at, value) in [
        (672, request),
        (680, answer),
        (688, settings),
        (696, LINK_EPOCH),
    ] {
        put(s, COMP, at, value);
    }
    for (at, value) in [(72, from), (80, to), (184, comp), (192, generation)] {
        put(s, SLOT, at, value);
    }
    state().0 = [from, to];
    // A new compositor reports its own first SHOWN, even if equal to its predecessor's.
    state().2 = u64::MAX;
    least_privilege(e, settings, &[from, to]);
}

/// Restart preflight: room for the new link beside the outgoing one.
pub(super) fn can_relink(s: &State, exiting: &[u64]) -> bool {
    if !alive(s) {
        return true;
    }
    let pid = s.processes[SLOT].pid;
    let e = m4::engine();
    e.available_slots(pid) >= 2
        && e.can_create_owned_endpoints_after_closing(pid, &state().0, 1, exiting)
}

/// Restart commit: the service outlives the group; drop its old link.
pub(super) fn unlink(s: &State) {
    if !alive(s) {
        return;
    }
    let pid = s.processes[SLOT].pid;
    for handle in state().0 {
        close_recorded(m4::engine(), pid, handle);
    }
}

/// The tick of the last look at every report word.
static LOOKED: AtomicU64 = AtomicU64::new(u64::MAX);
/// This runs at every kernel entry, and reading a page of a process is slow. Only the process
/// that just ran can have changed its own words; once per tick all of them are read.
///
/// Prints the service's report words when they change: 40 = 1 once serving,
/// 480 requests answered, 488 requests dropped; and the compositor's SHOWN.
pub(super) fn poll(s: &State) {
    if !alive(s) {
        return;
    }
    let all = LOOKED.swap(s.ticks, Relaxed) != s.ticks;
    if all || s.current == SLOT {
        let now = [40, 480, 488].map(|at| word(s, SLOT, at));
        if now != state().1 {
            state().1 = now;
            print_number(b"WINDOW:SETTINGS:SERVING:", now[0]);
            print_number(b"WINDOW:SETTINGS:SERVED:", now[1]);
            print_number(b"WINDOW:SETTINGS:DROPPED:", now[2]);
        }
        let incidents = [264, 272].map(|at| word(s, SLOT, at));
        if incidents != state().3 {
            state().3 = incidents;
            print_number(b"WINDOW:INCIDENTS:STORED:", incidents[0]);
            print_number(b"WINDOW:INCIDENTS:LOST:", incidents[1]);
        }
    }
    // A dead compositor slot has no mappings; its successor starts at 0.
    if (all || s.current == COMP) && s.processes[COMP].status != Status::Dead {
        let shown = word(s, COMP, SHOWN);
        if shown != state().2 {
            state().2 = shown;
            print_number(b"WINDOW:SETTINGS:SHOWN:", shown);
        }
    }
}

/// Session teardown, as for the other window-session services.
pub(super) fn finish(s: &mut State) {
    if !alive(s) {
        return;
    }
    poll(s);
    print_number(b"WINDOW:SETTINGS:FINAL_STEP:", word(s, SLOT, 240));
    m4::engine().process_died(s.processes[SLOT].pid, PROCESS_KILLED, 0);
    s.processes[SLOT].status = Status::Dying;
    s.cleanup(SLOT);
}
/// Exit, fault or invalid return, from the observer before `State::cleanup`
/// (the page is still mapped). The volume ignores replies it cannot deliver;
/// the compositor's refused send or deadline falls back to local defaults.
pub(super) fn ended(s: &State) {
    poll(s);
    print_number(b"WINDOW:SETTINGS:ENDED:", word(s, SLOT, 240));
    // Cleanup closes these with every other handle the service owned.
    state().0 = [0; 2];
}
