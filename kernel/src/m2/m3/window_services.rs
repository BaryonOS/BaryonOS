//! Replacement of system services (SERVICE-STATE-CONTRACT.md, "One mechanism").
//! The table is part of the kernel image. Init asks with syscall 0x53, phase 2,
//! and names a service only by its process handle; the kernel holds the limits.
//! The compositor group has its own transaction (`restart_checked`) and shares
//! the count.
use super::{
    retirement::{authorize, Attempts, Authority},
    *,
};
use system_journal::{FaultClass, Incident, RestartOutcome, ServiceIdentity};

/// A service that may end without ending the session. After its last attempt it
/// stays off, so nothing that the limited state needs belongs here.
struct Service {
    slot: usize,
    identity: ServiceIdentity,
    /// Its devices can serve a new process. -8: not yet; other errors: never.
    ready: fn(&State) -> Result<(), i64>,
    /// Grants, devices and startup page for the process in `slot`. After an
    /// error the process is removed with everything that it already got.
    start: fn(&mut State, u64) -> Result<(), i64>,
}
const SERVICES: &[Service] = &[
    #[cfg(all(
        feature = "native-window-session-net",
        not(any(
            feature = "test-window-session-net-resolve",
            feature = "native-window-session-recovery"
        ))
    ))]
    Service {
        slot: net::NET,
        identity: ServiceIdentity::Network,
        ready: |_| network::reusable(),
        start: net::start,
    },
    #[cfg(feature = "native-key-gates")]
    Service {
        slot: KEY,
        identity: ServiceIdentity::Keyring,
        ready: keys::ready,
        start: keys::start,
    },
    #[cfg(feature = "native-sign-in")]
    Service {
        slot: AUTH_SLOT,
        identity: ServiceIdentity::Authentication,
        ready: sign_in::ready,
        start: sign_in::start,
    },
    // Protected projects still hold links that nothing renews.
    #[cfg(all(
        feature = "native-window-session-net",
        not(any(
            feature = "test-window-session-net-resolve",
            feature = "test-window-session-projects",
            feature = "native-window-session-keystate"
        ))
    ))]
    Service {
        slot: VOLUME,
        identity: ServiceIdentity::ObjectStore,
        ready: volume::ready,
        start: volume::start,
    },
];
// Nothing in these profiles takes frames after the start except a replacement,
// so the frames of the ended process are still there for the next one.
const _: () = assert!(SERVICES.is_empty() || !cfg!(feature = "process-memory"));

// Every enabled service must have its own word, regardless of table order.
const _: () = {
    let mut used = 0u64;
    let mut i = 0;
    while i < SERVICES.len() {
        let at = SERVICES[i].identity.init_process_word().unwrap();
        assert!(at >= 672 && at < 704 && at % 8 == 0);
        let bit = 1 << (at - 672);
        assert!(used & bit == 0);
        used |= bit;
        i += 1;
    }
};

#[derive(Clone, Copy)]
struct Life {
    process: u64,
    pid: u64,
    /// Counts the starts, so an old epoch never names a new process.
    epoch: u64,
    attempts: Attempts,
    /// It ended and nothing starts it again before the next boot.
    off: bool,
}
struct Record {
    all: Attempts,
    group: Attempts,
    lives: [Life; SERVICES.len()],
}
static mut RECORD: Record = Record {
    all: Attempts::NEW,
    group: Attempts::NEW,
    lives: [Life {
        process: 0,
        pid: 0,
        epoch: 1,
        attempts: Attempts::NEW,
        off: false,
    }; SERVICES.len()],
};
fn record() -> &'static mut Record {
    // SAFETY: KERNEL held, IF=0, nonreentrant syscall or boot path; no borrow
    // survives scheduling.
    unsafe { &mut *ptr::addr_of_mut!(RECORD) }
}

/// TEST only: as if every counted start was long ago.
#[cfg(feature = "test-window-session-key-gates")]
pub(super) fn forget() {
    (record().all, record().group) = (Attempts::NEW, Attempts::NEW);
    for life in &mut record().lives {
        life.attempts = Attempts::NEW;
    }
}

/// TEST only: start the independent sign-in exit case after testing the terminal stop.
#[cfg(feature = "test-window-session-key-gates")]
pub(super) fn reset_key_fixture() {
    let index = SERVICES
        .iter()
        .position(|service| service.slot == KEY)
        .unwrap();
    record().lives[index].off = false;
}

/// A service that only an unlock starts and opens (window_keys.rs).
fn gated(slot: usize) -> bool {
    cfg!(feature = "native-key-gates") && slot == KEY
}
/// Init may learn that a gated service ended, not end it: that is what LOCK does.
fn rights(slot: usize) -> u64 {
    if gated(slot) {
        OBSERVE
    } else {
        capability_core::PROCESS_RIGHTS
    }
}

pub(super) fn survives(slot: usize) -> bool {
    APP_ENDS_SURVIVABLE && SERVICES.iter().any(|service| service.slot == slot)
}

#[cfg(feature = "native-window-session-net")]
pub(super) fn off(slot: usize) -> bool {
    let index = SERVICES.iter().position(|service| service.slot == slot);
    index.is_some_and(|index| record().lives[index].off)
}

pub(super) fn manifest(s: &mut State) {
    for (index, service) in SERVICES.iter().enumerate() {
        let pid = s.processes[service.slot].pid;
        let process = m4::engine()
            .create_process_with(s.processes[INIT].pid, pid, rights(service.slot))
            .unwrap();
        let life = &mut record().lives[index];
        (life.process, life.pid) = (process, pid);
        put(
            s,
            INIT,
            service.identity.init_process_word().unwrap(),
            process,
        );
    }
}

pub(super) fn permit_group(now: u64) -> Result<(), i64> {
    record().group.permit(record().all, now)
}
/// Returns the number of the attempt.
pub(super) fn record_group(now: u64) -> RestartOutcome {
    record().group.record(now);
    record().all.record(now);
    RestartOutcome::Restarted(record().group.count().into())
}

/// How the process behind init's `handle` ended.
pub(super) fn fault(s: &State, handle: u64) -> FaultClass {
    match m4::engine().check_process(s.processes[INIT].pid, handle, 0) {
        Ok(end) if end.state == PROCESS_EXITED => FaultClass::ProcessExit,
        Ok(end) if end.state == PROCESS_FAULTED => match end.code {
            6 => FaultClass::InvalidInstruction,
            13 => FaultClass::ProtectionFault,
            14 => FaultClass::PageFault,
            _ => FaultClass::ServiceFailure,
        },
        _ => FaultClass::ServiceFailure,
    }
}

/// Into the lasting log, which the settings service writes.
pub(super) fn report(
    _s: &State,
    service: ServiceIdentity,
    fault: FaultClass,
    restart: RestartOutcome,
) {
    // A build without the session record has no signed store to name.
    #[cfg(feature = "automatic-reset")]
    let image = crate::m2::session::image();
    #[cfg(not(feature = "automatic-reset"))]
    let image = 0;
    let _incident = Incident {
        fault,
        service: Some(service),
        restart,
        seconds: u32::try_from(_s.ticks / 100).unwrap_or(u32::MAX),
        image,
        code: [0; 32],
    };
    #[cfg(feature = "native-window-session-settings")]
    settings::report(_s, &_incident);
}

/// Nothing starts it again before the next boot.
fn turn_off(_s: &State, index: usize) {
    record().lives[index].off = true;
    #[cfg(all(
        feature = "native-window-session-net",
        not(feature = "test-window-session-net-resolve")
    ))]
    if SERVICES[index].slot == VOLUME {
        volume::stay_off(_s, record().lives[index].epoch);
    }
}

/// Caller checked: a live init that has not finished the session.
pub(super) fn restart(s: &mut State, a: [u64; 6]) -> Result<u64, i64> {
    // Both gates too: an installer start has none of these services.
    if crate::m2::from_medium() {
        return Err(-5);
    }
    let init = s.processes[INIT].pid;
    let index = record()
        .lives
        .iter()
        .position(|life| life.process == a[1])
        .ok_or(-5)?;
    let life = record().lives[index];
    let service = &SERVICES[index];
    let slot = service.slot;
    let e = m4::engine();
    let _phase = authorize(
        e,
        init,
        &Authority::<0> {
            init,
            launch: runtime().group_launch,
            image: GROUP_IMAGE,
            process: life.process,
            compositor: life.pid,
            apps: [],
            gated: gated(slot),
        },
        a,
    )?;
    #[cfg(feature = "native-key-gates")]
    if _phase == retirement::Phase::Open {
        return keys::open(s, a[3]);
    }
    // A quiet interval clears the retry counter, never a terminal stop.
    if life.off {
        return Err(-7);
    }
    if s.processes[slot].status != Status::Dead {
        return Err(-9);
    }
    // After an end on its own, a LOCK must come first.
    #[cfg(feature = "native-key-gates")]
    if gated(slot) && !system::erased() {
        return Err(-9);
    }
    let fault = fault(s, life.process);
    // An unlock replaces what a LOCK ended, and that was no failure.
    let counted = !gated(slot)
        || e.check_process(init, life.process, 0)
            .map_or(true, |end| end.state != PROCESS_KILLED);
    let permit = life.attempts.permit(record().all, s.ticks);
    if let Some(code) = permit.err().filter(|_| counted) {
        if code == -7 {
            report(
                s,
                service.identity,
                fault,
                RestartOutcome::SuppressedByPolicy,
            );
            print_number(b"SERVICE:LIMIT:", slot as u64);
            turn_off(s, index);
        }
        return Err(code);
    }
    let image = user::parse(process_elf(slot)).unwrap_or_else(|_| fail(b"EMBEDDED_IMAGE"));
    // `fault` took the engine itself: take it again.
    let e = m4::engine();
    let room = user::issue_pid(s.next_pid).is_ok()
        && s.free_count() >= image.pages + SPAWN_FRAME_MARGIN
        && e.available_processes() >= 1
        && e.available_process_objects() >= 1
        && e.available_slots(init) >= 1;
    let next =
        (service.ready)(s).and_then(|()| life.epoch.checked_add(1).filter(|_| room).ok_or(-7));
    let epoch = match next {
        Ok(epoch) => epoch,
        Err(code) => {
            // Init asks again after -8. After any other code the service stays off.
            if code != -8 && counted {
                report(s, service.identity, fault, RestartOutcome::Failed);
                turn_off(s, index);
            }
            return Err(code);
        }
    };
    // Gate 1. The last refusal, because it uses up the signal of the sign-in.
    #[cfg(feature = "native-key-gates")]
    if gated(slot) {
        match s.auth.t5f1(a[3], s.ticks) {
            0 => {}
            code => return Err(code),
        }
    }
    // From here the attempt counts, also if the replacement does not start.
    if counted {
        record().all.record(s.ticks);
        record().lives[index].attempts.record(s.ticks);
    }
    s.spawn_process_from(slot, process_elf(slot));
    let pid = s.processes[slot].pid;
    e.register(pid).unwrap();
    let started = (service.start)(s, epoch);
    // The start took the engine itself: take it again.
    let e = m4::engine();
    if let Err(code) = started {
        e.process_died(pid, PROCESS_KILLED, 0);
        s.processes[slot].status = Status::Dying;
        s.cleanup(slot);
        report(s, service.identity, fault, RestartOutcome::Failed);
        print_number(b"SERVICE:START_FAILED:", slot as u64);
        if code != -8 {
            turn_off(s, index);
        }
        return Err(code);
    }
    close_recorded(e, init, life.process);
    let process = e.create_process_with(init, pid, rights(slot)).unwrap();
    let life = &mut record().lives[index];
    (life.process, life.pid, life.epoch) = (process, pid, epoch);
    let outcome = RestartOutcome::Restarted(life.attempts.count().into());
    if counted {
        report(s, service.identity, fault, outcome);
    }
    require(m4::engine().check_invariants(), b"SERVICE_ENGINE");
    s.audit();
    print_number(b"SERVICE:RESTART_SLOT:", slot as u64);
    print_number(b"SERVICE:RESTART_EPOCH:", epoch);
    Ok(process)
}
