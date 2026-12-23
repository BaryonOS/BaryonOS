//! Replacement of system services (SERVICE-STATE-CONTRACT.md, "One mechanism").
//! The table is part of the kernel image. Init asks with syscall 0x53, phase 2,
//! and names a service only by its process handle; the kernel holds the limits.
//! The compositor group has its own transaction (`restart_checked`) and shares
//! the count.
use super::{
    retirement::{authorize, Attempts, Authority},
    *,
};

/// A service that may end without ending the session. After its last attempt it
/// stays off, so nothing that the limited state needs belongs here.
struct Service {
    slot: usize,
    /// Its devices can serve a new process. -8: not yet; other errors: never.
    ready: fn() -> Result<(), i64>,
    /// Grants, devices and startup page for the process in `slot`. After an
    /// error the process is removed with everything that it already got.
    start: fn(&mut State, u64) -> Result<(), i64>,
}
const SERVICES: &[Service] = &[
    #[cfg(all(
        feature = "native-window-session-net",
        not(feature = "test-window-session-net-resolve")
    ))]
    Service {
        slot: net::NET,
        ready: network::reusable,
        start: net::start,
    },
];
// Nothing in these profiles takes frames after the start except a replacement,
// so the frames of the ended process are still there for the next one.
const _: () = assert!(SERVICES.is_empty() || !cfg!(feature = "process-memory"));

/// Process handles for init, one word per table entry; zero without an entry.
/// Words 592 to 664 belong to the protected projects (window_projects.rs).
const INIT_SERVICE: u64 = 672;

#[derive(Clone, Copy)]
struct Life {
    process: u64,
    pid: u64,
    /// Counts the starts, so an old epoch never names a new process.
    epoch: u64,
    attempts: Attempts,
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
    }; SERVICES.len()],
};
fn record() -> &'static mut Record {
    // SAFETY: KERNEL held, IF=0, nonreentrant syscall or boot path; no borrow
    // survives scheduling.
    unsafe { &mut *ptr::addr_of_mut!(RECORD) }
}

pub(super) fn survives(slot: usize) -> bool {
    APP_ENDS_SURVIVABLE && SERVICES.iter().any(|service| service.slot == slot)
}

pub(super) fn manifest(s: &mut State) {
    for (index, service) in SERVICES.iter().enumerate() {
        let pid = s.processes[service.slot].pid;
        let process = m4::engine()
            .create_process(s.processes[INIT].pid, pid)
            .unwrap();
        let life = &mut record().lives[index];
        (life.process, life.pid) = (process, pid);
        put(s, INIT, INIT_SERVICE + index as u64 * 8, process);
    }
}

pub(super) fn permit_group(now: u64) -> Result<(), i64> {
    record().group.permit(record().all, now)
}
pub(super) fn record_group(now: u64) {
    record().group.record(now);
    record().all.record(now);
}

/// Caller checked: a live init that has not finished the session.
pub(super) fn restart(s: &mut State, a: [u64; 6]) -> Result<u64, i64> {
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
    authorize(
        e,
        init,
        &Authority::<0> {
            init,
            launch: runtime().group_launch,
            image: GROUP_IMAGE,
            process: life.process,
            compositor: life.pid,
            apps: [],
        },
        a,
    )?;
    if s.processes[slot].status != Status::Dead {
        return Err(-9);
    }
    // The start of the next Key Service ends that wait, so its slot never waits.
    #[cfg(feature = "keyring-lock-core")]
    let locked = system::lock_asked() && !system::lock_reserved(slot);
    #[cfg(not(feature = "keyring-lock-core"))]
    let locked = false;
    if let Err(code) = life.attempts.permit_service(record().all, s.ticks, locked) {
        if code == -7 {
            print_number(b"SERVICE:LIMIT:", slot as u64);
        }
        return Err(code);
    }
    (service.ready)()?;
    let epoch = life.epoch.checked_add(1).ok_or(-7)?;
    let image = user::parse(process_elf(slot)).unwrap_or_else(|_| fail(b"EMBEDDED_IMAGE"));
    if user::issue_pid(s.next_pid).is_err()
        || s.free_count() < image.pages + SPAWN_FRAME_MARGIN
        || e.available_processes() < 1
        || e.available_process_objects() < 1
        || e.available_slots(init) < 1
    {
        return Err(-7);
    }
    // From here the attempt counts, also if the replacement does not start.
    record().all.record(s.ticks);
    record().lives[index].attempts.record(s.ticks);
    s.spawn_process_from(slot, process_elf(slot));
    let pid = s.processes[slot].pid;
    e.register(pid).unwrap();
    if let Err(code) = (service.start)(s, epoch) {
        e.process_died(pid, PROCESS_KILLED, 0);
        s.processes[slot].status = Status::Dying;
        s.cleanup(slot);
        print_number(b"SERVICE:START_FAILED:", slot as u64);
        return Err(code);
    }
    close_recorded(e, init, life.process);
    let process = e.create_process(init, pid).unwrap();
    let life = &mut record().lives[index];
    (life.process, life.pid, life.epoch) = (process, pid, epoch);
    require(m4::engine().check_invariants(), b"SERVICE_ENGINE");
    s.audit();
    print_number(b"SERVICE:RESTART_SLOT:", slot as u64);
    print_number(b"SERVICE:RESTART_EPOCH:", epoch);
    Ok(process)
}
