//! The two gates of an unlock (B01-KEYRING-LOCK.md, "The two gates"). Init asks
//! with syscall 0x53 and names the lock epoch that the sign-in service acts for.
//!
//! - Gate 1 (phase 2, window_services.rs) starts a fresh Key Service. It hears only
//!   the sign-in service, and gives its sealed state only to init.
//! - Gate 2 (phase 3) starts the project service and connects it with the opened
//!   Key Service, the volume service, Files, the compositor and init.
//!
//! The kernel compares the epoch and the signals of both services (auth_signal.rs).
//! So a LOCK in between wins, whatever init asks. The boot ends with a LOCK, so
//! neither service runs before the first unlock.
use super::*;

/// The sign-in service's own ingress for the answers of the Key Service.
const AUTH_INGRESS: u64 = 264;
/// Init's own ingress for sealed states, beside the reply handle (632) and the
/// process number (648) of the Key Service that runs.
const INIT_INGRESS: u64 = 640;
/// The most that Gate 2 takes: six endpoints with their handles, and three more
/// send handles for each receiver that keeps its ingress.
const OPEN_ENDPOINTS: usize = 6;
const OPEN_NODES: usize = 48;

struct Links {
    /// `SEND | TRANSFER` of the sign-in service and of init on their own ingress.
    own: [u64; 2],
    /// What others hold on the endpoints of the two services. A revoked handle
    /// still fills a place in the table of its holder, so LOCK closes them.
    held: [(u64, u64); 6],
    /// Gate 2 opened, and no LOCK came after it.
    open: bool,
}
static mut LINKS: Links = Links {
    own: [0; 2],
    held: [(0, 0); 6],
    open: false,
};
fn links() -> &'static mut Links {
    // SAFETY: KERNEL held, IF=0, nonreentrant boot, syscall and teardown paths; no
    // borrow survives scheduling.
    unsafe { &mut *ptr::addr_of_mut!(LINKS) }
}

/// The lasting ends of the links. After every other manifest.
pub(super) fn manifest(s: &State) {
    let e = m4::engine();
    for (index, (slot, at)) in [(AUTH_SLOT, AUTH_INGRESS), (INIT, INIT_INGRESS)]
        .into_iter()
        .enumerate()
    {
        let pid = s.processes[slot].pid;
        let root = e.create_endpoint(pid).unwrap();
        put(s, slot, at, e.derive(pid, root, RECV).unwrap());
        links().own[index] = e
            .derive(pid, root, SEND | capability_core::TRANSFER)
            .unwrap();
        e.close(pid, root).unwrap();
    }
}

/// Gate 1, before it uses up the signal: everything that `start` takes is there.
/// Both processes can close their own handles; that costs only the unlock.
pub(super) fn ready(s: &State) -> Result<(), i64> {
    let e = m4::engine();
    let whole = [AUTH_SLOT, INIT]
        .into_iter()
        .zip(links().own)
        .all(|(slot, own)| {
            s.processes[slot].status != Status::Dead
                && projects::usable(e, s.processes[slot].pid, own)
        });
    // Init also gets a new process handle.
    let room = e.available_endpoints() >= 2
        && e.available_nodes() >= 16
        && e.available_slots(s.processes[INIT].pid) >= 2;
    if whole && room {
        Ok(())
    } else {
        Err(-7)
    }
}

/// Gate 1, after `t5f1`: the links of the fresh process in slot KEY.
pub(super) fn start(s: &mut State, _epoch: u64) -> Result<(), i64> {
    let [init, key, auth] = [INIT, KEY, AUTH_SLOT].map(|slot| s.processes[slot].pid);
    // Only this instance can give the second signal.
    let _ = s.auth.launched(KEY, key);
    let e = m4::engine();
    let entropy = e.create_entropy(key).unwrap();
    let [to_auth, to_init] = [(auth, 0), (init, 1)].map(|(pid, index)| {
        e.bootstrap_delegate(pid, links().own[index], key, SEND)
            .unwrap()
    });
    let (ingress, request) = channel(e, key, auth);
    let (stored, reply) = channel(e, key, init);
    for (slot, at, value) in [
        (KEY, 32, 1),
        (KEY, 48, entropy),
        (KEY, 96, ingress),
        (KEY, 104, to_auth),
        (KEY, 168, auth),
        (KEY, 176, key),
        (KEY, 496, to_init),
        (KEY, 504, stored),
        (KEY, 512, init),
        (KEY, 528, 1),
        (INIT, 632, reply),
        (INIT, 648, key),
    ] {
        put(s, slot, at, value);
    }
    place(s, AUTH_SLOT, key, request);
    let held = &mut links().held;
    (held[0], held[1]) = ((auth, request), (init, reply));
    Ok(())
}

/// Gate 2. Caller checked: init names the running Key Service by its handle.
/// -9 after a LOCK call or a second time, -7 without room, -28 without the signal
/// of this Key Service in this epoch. Only the last check changes anything.
pub(super) fn open(s: &mut State, epoch: u64) -> Result<u64, i64> {
    if system::lock_asked(KEY) || s.processes[PROJECTS].status != Status::Dead {
        return Err(-9);
    }
    let init = s.processes[INIT].pid;
    let elf = process_elf(PROJECTS);
    let image = user::parse(elf).unwrap_or_else(|_| fail(b"EMBEDDED_IMAGE"));
    let e = m4::engine();
    if user::issue_pid(s.next_pid).is_err()
        || s.free_count() < image.pages + SPAWN_FRAME_MARGIN
        || e.available_processes() < 1
        || e.available_endpoints() < OPEN_ENDPOINTS
        || e.available_nodes() < OPEN_NODES
        || e.available_slots(init) < 1
        || e.check_delegation(init, runtime().registry_root, SEND)
            .is_err()
        || !projects::ready(s)
    {
        return Err(-7);
    }
    match s.auth.t5f2(epoch, s.ticks) {
        0 => {}
        code => return Err(code),
    }
    s.spawn_process_from(PROJECTS, elf);
    e.register(s.processes[PROJECTS].pid).unwrap();
    let [volume, files, own] = projects::connect(s);
    let shell = projects::connect_shell(s);
    links().held[2..].copy_from_slice(&[volume, files, own, shell]);
    links().open = true;
    // The opening passed through the kernel stack.
    system::wipe_stack();
    require(m4::engine().check_invariants(), b"SERVICE_ENGINE");
    s.audit();
    print_number(b"KEYS:OPEN:", epoch);
    Ok(0)
}

/// Between Gate 2 and the first LOCK call after it. A Key Service that ended on its own
/// needs a LOCK too, so that counts as locked.
pub(super) fn unlocked(s: &State) -> bool {
    links().open && !system::lock_asked(KEY) && s.processes[KEY].status != Status::Dead
}

/// A new compositor got its own handle on the project service that runs.
pub(super) fn shell_linked(held: (u64, u64)) {
    links().held[5] = held;
}

/// After every LOCK: nobody is in the place of the two services any more.
pub(super) fn ended(s: &State) {
    links().open = false;
    projects::vacate(s);
    if s.processes[AUTH_SLOT].status != Status::Dead {
        place(s, AUTH_SLOT, 0, 0);
    }
    if s.processes[INIT].status != Status::Dead {
        for at in [592, 600, 632, 648] {
            put(s, INIT, at, 0);
        }
    }
    for (pid, handle) in core::mem::replace(&mut links().held, [(0, 0); 6]) {
        close_recorded(m4::engine(), pid, handle);
    }
}
