//! TEST only (feature `test-window-session-key-gates`): both gates of an unlock
//! without a TPM. The kernel calls the real handlers in the place of init and of the
//! sign-in service, and talks to the real Key Service and the real project service.
//!
//! - Run 0 is the first use: a LOCK before init has stored the empty state, and then
//!   the same start again, which stores it and never opens.
//! - Runs 1 to 20 unlock and lock. Run 1 makes the three project keys, run 2 locks
//!   while random bytes are under way, run 3 locks between the gates.
//! - In runs 4 to 20 the new project service answers Files, the shell answers a
//!   question of the service, and the volume service gets a save of it (`save`), which a LOCK meets at another moment
//!   in every run. Every second LOCK comes twice.
//! - Runs 21 to 24 end the Key Service on its own, at each step of an unlock.
//! - In run 23 Calculator ends as well, and then the compositor. Calculator starts again
//!   (window_reopen.rs) only while the session is unlocked, with the rights that init has
//!   on the new compositor.
//! - Run 25 meets the limit of such ends, and then the sign-in service ends between
//!   the gates.
use super::*;
use capability_core::Message;
use system_journal::ServiceIdentity;

const KEY_PROCESS: u64 = ServiceIdentity::Keyring.init_process_word().unwrap();
const NET_PROCESS: u64 = ServiceIdentity::Network.init_process_word().unwrap();

const LAST_CYCLE: u64 = 20;
const LIMIT_RUN: u64 = 25;
/// Files has ended before this run, and the projects still open without it.
const NO_FILES: u64 = 23;
const FIRST_SAVE: u64 = 4;
/// The run that starts Calculator again.
const APP_RUN: u64 = NO_FILES;
const CALCULATOR: usize = 1;
/// An object of the project service, in two parts. Each of its bytes is its revision.
const OBJECT: u64 = 31;
/// An object that stays free.
const FREE_OBJECT: u8 = 24;
const PART: usize = 160;
const VOLUME_TAG: u64 = 0x4d36_454c_4b00_0007;
const STAT: u16 = 1;
const BEGIN: u16 = 2;
const APPEND: u16 = 3;
const COMMIT: u16 = 4;
const READ: u16 = 6;
/// Files counts the rounds of its loop here.
const FILES_ROUNDS: u64 = 8;
/// Time in which the project service has nothing to do.
const QUIET: u64 = 20;
const TAG: u64 = 0x4b45_5931;
const CONTROL: u64 = 0x5359_5354_454d_0001;
const VOLUME_ID: [u8; 16] = *b"NOS-SYSTEM-VOL01";
/// Public, so nothing that this image seals is secret.
pub(super) const SECRET: [u8; 32] = [0x5a; 32];
/// The account that signs in.
const ACCOUNT: u64 = 1;
const HEADER: usize = 16;
/// RESTORE: the volume, the account, the secret and the generation, before the sealed state.
const RESTORE: usize = 64;
/// What still fits behind them in one message of 256 bytes.
const MAX_STATE: usize = 256 - HEADER - RESTORE;
const fn fits(length: usize) -> bool {
    length <= MAX_STATE
}
const _: () = assert!(fits(176) && !fits(177));
const RESTORE_PERSISTENT: u8 = 12;
const SUPPLY_SECRET: u8 = 13;
const COMMIT_KEYSTATE: u8 = 14;
/// Unused part of the sign-in service's page, for its random bytes.
const AUTH_BYTES: u64 = 960;
/// The same in the page of the Key Service, which ends right after.
const KEY_BYTES: u64 = 2048;
/// Longer than each delay before a counted start (2 s).
const PATIENCE: u64 = 3000;

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Boot,
    Locked,
    Opening,
    Answer,
    Open,
    Keys,
    Serving,
    Save,
    Lock,
    Ended,
    SignIn,
    SignInEnded,
    Done,
}
struct Test {
    step: Step,
    run: u64,
    since: u64,
    epoch: u64,
    generation: u64,
    state: [u8; MAX_STATE],
    length: usize,
    commits: u64,
    /// The sign-in service's entropy handle and ticket.
    entropy: (u64, u64),
    /// Random bytes that hold a LOCK off, or 0.
    key_ticket: u64,
    /// The limit of counted starts was met.
    limited: bool,
    held: [usize; 7],
    /// Run 0 met its LOCK before the state was stored.
    early: bool,
    /// The volume service, Files and the compositor, which no LOCK ends.
    others: [u64; 3],
    /// Steps of `ended_app`, and the old right of init on the compositor.
    app: (u8, u64),
    /// Last locked prerequisite; fixed labels only, emitted solely on failure.
    locked_wait: &'static [u8],
    /// Tick and processor clock of the first run, to turn clock counts into time.
    clock: (u64, u64),
    save: Save,
}
#[derive(Clone, Copy)]
struct Save {
    stage: u8,
    request: u64,
    token: u32,
    /// The revision that was found last, and whether the next one was asked for.
    revision: u64,
    asked: bool,
    since: u64,
    entries: u64,
    /// Rounds of Files when the new project service was in its place.
    files: u64,
}
static mut TEST: Test = Test {
    step: Step::Boot,
    run: 0,
    since: 0,
    epoch: 0,
    generation: 0,
    state: [0; MAX_STATE],
    length: 0,
    commits: 0,
    entropy: (0, 0),
    key_ticket: 0,
    limited: false,
    held: [0; 7],
    early: false,
    others: [0; 3],
    app: (0, 0),
    locked_wait: b"NOT_POLLED",
    clock: (0, 0),
    save: Save {
        stage: 0,
        request: 0,
        token: 0,
        revision: 0,
        asked: false,
        since: 0,
        entries: 0,
        files: 0,
    },
};

fn message(op: u8, request: u64, body: &[u8]) -> Message {
    let mut m = Message::new();
    (m.tag, m.len) = (TAG, 256);
    m.data[0] = op;
    m.data[2..4].copy_from_slice(&(body.len() as u16).to_le_bytes());
    m.data[4..12].copy_from_slice(&request.to_le_bytes());
    m.data[HEADER..HEADER + body.len()].copy_from_slice(body);
    m
}
fn number(m: &Message, at: usize) -> u64 {
    u64::from_le_bytes(m.data[at..at + 8].try_into().unwrap())
}
/// System call 0x53 as init, which keeps the process handle that a start returns.
fn gate(s: &mut State, phase: u64, epoch: u64) -> i64 {
    let process = word(s, INIT, KEY_PROCESS);
    let launch = runtime().group_launch;
    let (code, started) = restart(s, INIT, [launch, process, phase, epoch, 0, 0]);
    if (code, phase) == (0, 2) {
        put(s, INIT, KEY_PROCESS, started);
    }
    code
}
/// The processor clock.
fn clock() -> u64 {
    let (low, high): (u32, u32);
    // SAFETY: RDTSC only reads the time-stamp counter into EDX:EAX.
    unsafe { asm!("rdtsc", out("eax") low, out("edx") high, options(nomem, nostack)) };
    u64::from(high) << 32 | u64::from(low)
}
static mut APP_CLOCK: [u64; 5] = [0; 5];
/// A start has loaded the process, linked it, checked the engine, audited what it
/// changed, or written its two lines to the serial port. The full audit after that is only in images like this one.
pub(super) fn app_clock(part: usize) {
    // SAFETY: KERNEL held, IF=0, nonreentrant syscall path; the borrow ends here.
    unsafe { (*ptr::addr_of_mut!(APP_CLOCK))[part] = clock() };
}
/// System call 0x53 as init, for the app in `place`.
fn start_app(s: &mut State, place: usize) -> i64 {
    let process = runtime().app_process[place];
    let launch = runtime().group_launch;
    restart(s, INIT, [launch, process, 4, 0, 0, 0]).0
}
/// The only rights of `slot` on the compositor's ingress are `wanted`.
fn only(s: &State, slot: usize, handle: u64, wanted: u64) -> bool {
    use capability_core::{DERIVE, REVOKE, TRANSFER};
    let (e, pid) = (m4::engine(), s.processes[slot].pid);
    [SEND, RECV, TRANSFER, DERIVE, REVOKE]
        .into_iter()
        .all(|right| e.check_endpoint(pid, handle, right).is_ok() == (wanted & right != 0))
}
/// Calculator ends and then the compositor, while the session is locked. True once the
/// next compositor is there.
fn ended_app(s: &mut State, t: &mut Test) -> bool {
    let transfer = SEND | capability_core::TRANSFER;
    let control = runtime().compositor_control;
    let slot = APPS[CALCULATOR];
    match t.app.0 {
        0 if !dead(s, slot) => {
            t.locked_wait = if end(s, slot) {
                b"CALC_EXIT"
            } else {
                b"CALC_WAIT"
            };
        }
        0 => {
            require(start_app(s, CALCULATOR) == -28, b"GATES_APP_LOCKED");
            require(only(s, INIT, control, transfer), b"GATES_APP_INIT");
            t.locked_wait = b"COMP_WAIT";
            if end_compositor(s) {
                t.app = (1, control);
                t.locked_wait = b"COMP_EXIT";
            }
        }
        1 => {
            let (e, init) = (m4::engine(), s.processes[INIT].pid);
            let new = s.processes[COMP].pid;
            if dead(s, COMP) {
                t.locked_wait = b"COMP_DEAD";
                return false;
            }
            if new == t.others[2] {
                t.locked_wait = b"COMP_OLD";
                return false;
            }
            if word(s, COMP, 472) != 1 {
                t.locked_wait = b"COMP_BOOTSTRAP";
                return false;
            }
            require(
                control != t.app.1
                    && e.check_endpoint(init, t.app.1, SEND).is_err()
                    && only(s, INIT, control, transfer),
                b"GATES_APP_OLD_RIGHT",
            );
            t.others[2] = new;
            t.app.0 = 2;
            t.locked_wait = b"APP_DONE";
        }
        _ => return true,
    }
    false
}
/// The session is unlocked, so the ended Calculator starts again, once.
fn app_again(s: &mut State, t: &Test) {
    let old = runtime().app_process[CALCULATOR];
    let request = [runtime().group_launch, old, 4, 0, 0, 0];
    let resources = held(s);
    require(
        restart(s, COMP, request) == (-5, 0)
            && dead(s, APPS[CALCULATOR])
            && runtime().app_process[CALCULATOR] == old
            && held(s) == resources,
        b"GATES_APP_CALLER",
    );
    let before = clock();
    let code = restart(s, INIT, request).0;
    if code != 0 {
        print_number(b"WINDOW:GATES:APP_CODE:", code.unsigned_abs());
    }
    require(code == 0, b"GATES_APP_START");
    // SAFETY: as in `app_clock`, which ran in this kernel entry.
    let clocks = unsafe { *ptr::addr_of!(APP_CLOCK) };
    // One tick is 10 ms.
    let tick = (before - t.clock.1) / (s.ticks - t.clock.0);
    let mut last = before;
    for (label, at) in [
        (&b"WINDOW:GATES:APP_US:LOAD:"[..], clocks[0]),
        (b"WINDOW:GATES:APP_US:LINK:", clocks[1]),
        (b"WINDOW:GATES:APP_US:ENGINE:", clocks[2]),
        (b"WINDOW:GATES:APP_US:AUDIT:", clocks[3]),
        (b"WINDOW:GATES:APP_US:SERIAL:", clocks[4]),
    ] {
        print_number(label, (at - last) * 10_000 / tick.max(1));
        last = at;
    }
    let slot = APPS[CALCULATOR];
    let [send, _, input, _] = runtime().app_graphics[CALCULATOR];
    let (e, pid) = (m4::engine(), s.processes[slot].pid);
    for handle in [send, input] {
        require(
            only(s, slot, handle, SEND) && e.check_delegation(pid, handle, SEND).is_err(),
            b"GATES_APP_RIGHTS",
        );
    }
    require(start_app(s, CALCULATOR) == -9, b"GATES_APP_TWICE");
    let again = [runtime().group_launch, old, 4, 0, 0, 0];
    require(restart(s, INIT, again).0 == -5, b"GATES_APP_OLD_HANDLE");
}
/// System call 0x93 as the process in `slot`.
fn signal(s: &mut State, slot: usize, kind: u64, epoch: u64) -> i64 {
    let caller = kernel_core::auth_signal::Caller {
        slot,
        pid: s.processes[slot].pid,
        live: true,
    };
    s.auth.signal(caller, [kind, epoch, 0, 0, 0, 0], s.ticks)
}
/// System call 0x92 as init.
fn lock(s: &mut State) -> i64 {
    let power = word(s, INIT, 160);
    s.lock_keys(INIT, [power, 0, 0, 0, 0, 0])
}
fn dead(s: &State, slot: usize) -> bool {
    s.processes[slot].status == Status::Dead
}
/// Nobody is in a place, and no change of it is under way.
fn vacant(s: &State) -> bool {
    [AUTH_SLOT, VOLUME, MATERIAL, COMP]
        .into_iter()
        .all(|slot| dead(s, slot) || word(s, slot, PLACE) % 2 == 0 && word(s, slot, PLACE + 8) == 0)
}
fn held(s: &State) -> [usize; 7] {
    let e = m4::engine();
    let now = e.stats();
    [
        // The first use of another 2 MiB of memory takes one page for a table of the kernel, for good.
        s.free_count() + s.kernel.owned_table_count(),
        now.processes,
        now.nodes,
        now.handles,
        now.endpoints,
        now.entropy_objects,
        e.available_process_objects(),
    ]
}
/// The counts of `held` in run 2 and now, in its order.
#[cold]
fn leaked(before: &[usize; 7], now: &[usize; 7]) -> ! {
    let mut line = serial::Line::new();
    line.push(b"GATES_LEAK");
    for (was, is) in before.iter().zip(now) {
        line.push(b":")
            .decimal(*was as u64)
            .push(b"/")
            .decimal(*is as u64);
    }
    fail(line.as_bytes());
}
/// A process ends on its own: its saved registers name no code.
fn end(s: &mut State, slot: usize) -> bool {
    let waits = s.processes[slot].status == Status::Waiting;
    if waits {
        s.processes[slot].context[17] = 0;
    }
    waits
}
// TEST compositor retirement must not depend on observing a transient wait.
fn end_compositor(s: &mut State) -> bool {
    if s.processes[COMP].status == Status::Ready {
        // Saved, non-running state still goes through the real return validator and cleanup.
        s.processes[COMP].context[17] = 0;
        true
    } else {
        end(s, COMP)
    }
}
/// Fills the handle table of the Key Service until `left` places are free, with
/// handles from init: the Key Service cannot make an endpoint of its own.
fn fill(s: &State, left: usize) {
    let (e, key) = (m4::engine(), s.processes[KEY].pid);
    let init = s.processes[INIT].pid;
    while e.available_slots(key) > left {
        e.bootstrap_delegate(init, runtime().registry_root, key, SEND)
            .unwrap();
    }
    require(
        e.available_slots(key) == left && e.available_nodes() >= 64,
        b"GATES_FILL",
    );
}
/// Gives the Key Service endpoints until its share has room for `left` more.
/// Returns the last one.
fn own(s: &State, left: usize) -> u64 {
    let (e, key) = (m4::engine(), s.processes[KEY].pid);
    let share = || e.process_usage(key).unwrap().remaining_owned_endpoint_quota;
    let mut last = 0;
    while share() > left {
        last = m4::engine().create_endpoint(key).unwrap();
    }
    require(last != 0 && share() == left, b"GATES_OWN");
    last
}
/// Init stores the sealed state that the Key Service hands it, and says so.
fn store(s: &State, t: &mut Test) {
    let e = m4::engine();
    let [init, key] = [INIT, KEY].map(|slot| s.processes[slot].pid);
    let Ok(m) = e.receive(init, word(s, INIT, 640)) else {
        return;
    };
    let length = usize::from(u16::from_le_bytes([m.data[2], m.data[3]]));
    let next = number(&m, 4);
    require(
        m.sender_pid == key && m.data[0] == COMMIT_KEYSTATE && next == t.generation + 1,
        b"GATES_COMMIT",
    );
    require(fits(length), b"GATES_STATE_LENGTH");
    t.state[..length].copy_from_slice(&m.data[HEADER..HEADER + length]);
    (t.length, t.generation, t.commits) = (length, next, t.commits + 1);
    let done = message(COMMIT_KEYSTATE | 0x80, next, &[]);
    require(
        e.send(init, word(s, INIT, 632), &done).is_ok(),
        b"GATES_COMMITTED",
    );
}
fn command(s: &State, value: u8) {
    let mut m = Message::new();
    (m.tag, m.len, m.data[0]) = (CONTROL, 1, value);
    let init = s.processes[INIT].pid;
    let sent = m4::engine().send(init, word(s, INIT, 600), &m);
    require(sent.is_ok(), b"GATES_COMMAND");
}

pub(super) fn poll(s: &mut State) {
    // SAFETY: KERNEL held, IF=0, nonreentrant poll callback; no other function takes
    // this borrow and it ends before any scheduling.
    let t = unsafe { &mut *ptr::addr_of_mut!(TEST) };
    let before = t.step;
    advance(s, t);
    if t.step != before {
        t.since = s.ticks;
    }
    if before != Step::Boot && t.step != Step::Done && s.ticks.saturating_sub(t.since) >= PATIENCE {
        stuck(t);
    }
}

// The runner keeps only the first failure line. Include test coordinates, never messages.
#[cold]
fn stuck(t: &Test) -> ! {
    let step: &[u8] = match t.step {
        Step::Boot => b"BOOT",
        Step::Locked => b"LOCKED",
        Step::Opening => b"OPENING",
        Step::Answer => b"ANSWER",
        Step::Open => b"OPEN",
        Step::Keys => b"KEYS",
        Step::Serving => b"SERVING",
        Step::Save => b"SAVE",
        Step::Lock => b"LOCK",
        Step::Ended => b"ENDED",
        Step::SignIn => b"SIGN_IN",
        Step::SignInEnded => b"SIGN_IN_ENDED",
        Step::Done => b"DONE",
    };
    let mut line = serial::Line::new();
    line.push(b"GATES_STUCK:RUN:")
        .decimal(t.run)
        .push(b":")
        .push(step);
    if t.step == Step::Save {
        line.push(b":").decimal(u64::from(t.save.stage));
    }
    if t.step == Step::Locked {
        line.push(b":WAIT:").push(t.locked_wait);
    }
    fail(line.as_bytes());
}

fn advance(s: &mut State, t: &mut Test) {
    match t.step {
        Step::Boot => {
            require(dead(s, KEY) && dead(s, PROJECTS), b"GATES_BOOT_KEYS");
            require(
                !dead(s, MATERIAL) && word(s, MATERIAL, 472) == 0,
                b"GATES_BOOT_FILES",
            );
            // Only a return to user mode can wipe the stack the idle loop uses.
            if s.current == MAX && !system::wipe_waits() && system::longest_scrub_wait() == 0 {
                system::wipe_stack();
            }
            if system::longest_scrub_wait() != 0
                && system::erased()
                && word(s, INIT, 440) == 1
                && word(s, VOLUME, 192) == 1
                // Files has its first list.
                && word(s, MATERIAL, 400) == 1
            {
                let auth = s.processes[AUTH_SLOT].pid;
                t.entropy.0 = m4::engine().create_entropy(auth).unwrap();
                t.others = [VOLUME, MATERIAL, COMP].map(|slot| s.processes[slot].pid);
                t.clock = (s.ticks, clock());
                t.step = Step::Locked;
            }
        }
        Step::Locked => locked(s, t),
        Step::Opening => {
            // The Key Service has nobody to serve yet, and init alone opens nothing.
            require(gate(s, 3, t.epoch) == -28, b"GATES_OPEN_EARLY");
            // No app starts either, although this Key Service lives and no LOCK is asked.
            require(start_app(s, CALCULATOR) == -28, b"GATES_APP_EARLY");
            let (init, process) = (s.processes[INIT].pid, word(s, INIT, KEY_PROCESS));
            require(
                m4::engine().check_process(init, process, KILL).is_err(),
                b"GATES_KILL",
            );
            if matches!(t.run, 21 | 24) {
                if end(s, KEY) {
                    t.step = Step::Ended;
                }
                return;
            }
            let auth = s.processes[AUTH_SLOT].pid;
            let m = if t.run == 0 {
                let mut body = [0; 40];
                body[..8].copy_from_slice(&ACCOUNT.to_le_bytes());
                body[8..].copy_from_slice(&SECRET);
                message(SUPPLY_SECRET, 1, &body)
            } else {
                let mut body = [0; RESTORE + MAX_STATE];
                body[..16].copy_from_slice(&VOLUME_ID);
                body[16..24].copy_from_slice(&ACCOUNT.to_le_bytes());
                body[24..56].copy_from_slice(&SECRET);
                body[56..RESTORE].copy_from_slice(&t.generation.to_le_bytes());
                body[RESTORE..RESTORE + t.length].copy_from_slice(&t.state[..t.length]);
                message(RESTORE_PERSISTENT, 1, &body[..RESTORE + t.length])
            };
            let sent = m4::engine().send(auth, word(s, AUTH_SLOT, PLACE + 16), &m);
            require(sent.is_ok(), b"GATES_OPENING");
            t.step = Step::Answer;
        }
        Step::Answer => {
            if !t.early {
                if m4::engine().queued_from(s.processes[KEY].pid) != 0 {
                    t.step = Step::Lock;
                }
                return;
            }
            store(s, t);
            let auth = s.processes[AUTH_SLOT].pid;
            let Ok(m) = m4::engine().receive(auth, word(s, AUTH_SLOT, 264)) else {
                return;
            };
            require(
                m.sender_pid == s.processes[KEY].pid
                    && m.data[0] & 0x80 != 0
                    && m.data[12..16] == [0; 4],
                b"GATES_OPENING_REFUSED",
            );
            t.step = Step::Open;
        }
        Step::Open => open(s, t),
        Step::Keys => {
            store(s, t);
            if t.commits == 4 {
                command(s, 2);
                t.step = Step::Serving;
            }
        }
        Step::Serving => {
            if word(s, PROJECTS, 40) != 1 {
                return;
            }
            let [key, projects] = [KEY, PROJECTS].map(|slot| s.processes[slot].pid);
            let named = [
                (AUTH_SLOT, key),
                (VOLUME, projects),
                (MATERIAL, projects),
                (COMP, projects),
            ]
            .into_iter()
            .all(|(slot, pid)| {
                slot == MATERIAL && t.run == NO_FILES && dead(s, slot)
                    || word(s, slot, PLACE) % 2 == 0 && word(s, slot, PLACE + 8) == pid
            });
            require(named, b"GATES_PLACE");
            if t.run == APP_RUN && t.app.0 == 2 {
                // This init knows nothing of a second start and would end the session. It
                // sleeps from here on; the kernel takes its place anyway.
                if s.processes[INIT].status != Status::Waiting {
                    return;
                }
                s.processes[INIT].wait = None;
                app_again(s, t);
                t.app.0 = 3;
            }
            t.step = if t.run == 23 {
                if !end(s, KEY) {
                    return;
                }
                Step::Ended
            } else if (FIRST_SAVE..=LAST_CYCLE).contains(&t.run) {
                (t.save.stage, t.save.since) = (0, s.ticks);
                t.save.files = word(s, MATERIAL, FILES_ROUNDS);
                Step::Save
            } else {
                Step::Lock
            };
            if t.run == 2 {
                // Random bytes for the Key Service hold the lock off for a moment.
                let request = [word(s, KEY, 48), 32, 0, 0, 0, 0];
                let (first, ticket) = keyring::syscall(s, KEY, 0x60, request);
                // The app lives, so only the lock can give another answer than -9.
                require(start_app(s, CALCULATOR) == -9, b"GATES_APP_LIVES");
                require(first == 0 && lock(s) == -8, b"GATES_LOCK_PENDING");
                require(start_app(s, CALCULATOR) == -28, b"GATES_APP_LOCKING");
                t.key_ticket = ticket;
            }
        }
        Step::Save => save(s, t),
        Step::Ended => {
            if !dead(s, KEY) {
                return;
            }
            // Its own end erased nothing: a LOCK comes before the next start.
            require(start_app(s, CALCULATOR) == -28, b"GATES_APP_NO_KEYS");
            signal(s, AUTH_SLOT, 1, t.epoch);
            require(
                !system::erased() && gate(s, 2, t.epoch) == -9,
                b"GATES_START_UNLOCKED",
            );
            t.step = Step::Lock;
        }
        Step::Lock if t.key_ticket != 0 => {
            let handle = word(s, KEY, 48);
            let answer = [handle, t.key_ticket, DATA + KEY_BYTES, 32, 0, 0];
            match keyring::syscall(s, KEY, 0x61, answer) {
                (-8, _) => return,
                result => require(result == (0, 32), b"GATES_KEY_RANDOM"),
            }
            t.key_ticket = 0;
            // The device is idle now, so only the LOCK that waits can refuse.
            let again = keyring::syscall(s, KEY, 0x60, [handle, 32, 0, 0, 0, 0]).0;
            require(again == -8, b"GATES_KEY_RANDOM");
        }
        Step::Lock => match lock(s) {
            0 => {
                require(
                    dead(s, KEY) && dead(s, PROJECTS) && vacant(s),
                    b"GATES_LOCK_LEFT",
                );
                require(gate(s, 3, t.epoch) < 0, b"GATES_OPEN_LOCKED");
                let others = [VOLUME, MATERIAL, COMP].map(|slot| s.processes[slot].pid);
                if t.run == NO_FILES {
                    t.others[1] = 0;
                }
                require(others == t.others, b"GATES_OTHERS");
                if t.run % 2 == 0 {
                    require(lock(s) == 0 && vacant(s), b"GATES_LOCK_TWICE");
                }
                t.step = Step::Locked;
                if !t.early {
                    t.early = true;
                    return;
                }
                print_number(b"WINDOW:GATES:RUN:", t.run);
                t.run += 1;
            }
            // Random bytes are still under way to the Key Service.
            code => require(code == -8, b"GATES_LOCK"),
        },
        Step::SignIn => {
            if end(s, AUTH_SLOT) {
                t.step = Step::SignInEnded;
            }
        }
        Step::SignInEnded => {
            if dead(s, AUTH_SLOT) && system::erased() {
                require(
                    dead(s, KEY) && s.auth.holder().is_none(),
                    b"GATES_SIGN_IN_ENDED",
                );
                print_number(b"WINDOW:GATES:SCRUB_WAIT:", system::longest_scrub_wait());
                serial::write(b"WINDOW:GATES:PASS\n");
                t.step = Step::Done;
            }
        }
        Step::Done => {}
    }
}

/// A request of the project service to the volume service
/// (services/volume/src/upload.rs).
fn ask(s: &State, t: &mut Test, operation: u16, revision: u64, at: usize) {
    let save = &mut t.save;
    // One upload keeps the number of its BEGIN.
    save.request += u64::from(!matches!(operation, APPEND | COMMIT));
    let [mut length, mut name, mut count, mut token] = [0; 4];
    let mut m = Message::new();
    (m.tag, m.len) = (VOLUME_TAG, 224);
    match operation {
        BEGIN => {
            (length, name) = (5, 5);
            m.data[64..69].copy_from_slice(b"Gates");
        }
        APPEND => {
            (length, token) = (PART as u32, save.token);
            m.data[64..64 + PART].fill(revision as u8 + 1);
        }
        COMMIT => token = save.token,
        READ => count = PART as u32,
        _ => {}
    }
    m.data[..2].copy_from_slice(&7u16.to_le_bytes());
    m.data[2..4].copy_from_slice(&operation.to_le_bytes());
    for (at, value) in [(4, token), (40, length), (48, name), (52, count)] {
        m.data[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    let epoch = word(s, VOLUME, 32);
    for (at, value) in [
        (8, save.request),
        (16, epoch),
        (24, OBJECT),
        (32, revision),
        (56, at as u64),
    ] {
        m.data[at..at + 8].copy_from_slice(&value.to_le_bytes());
    }
    let service = s.processes[PROJECTS].pid;
    let sent = m4::engine().send(service, word(s, PROJECTS, 88), &m);
    require(sent.is_ok(), b"GATES_SAVE_SEND");
}

/// A message of the project service or to it (sdk/byuf-client/src/wire.rs).
fn project_message(op: u8, part: u8, question: u8) -> Message {
    let mut m = Message::new();
    (m.tag, m.len) = (u64::from_le_bytes(*b"BYUFSV01"), 48);
    (m.data[0], m.data[1], m.data[32]) = (op, part, question);
    if op == 14 {
        (m.data[4], m.data[24]) = (1, FREE_OBJECT);
    }
    m
}

/// The project service saves one revision after another, and a LOCK ends it: after the
/// first part, with COMMIT still unread, ever later while the volume service works, and
/// with the answer unread. The next service finds the old or the new revision, whole,
/// and can save at once.
fn save(s: &mut State, t: &mut Test) {
    let e = m4::engine();
    let [service, volume, comp, files] =
        [PROJECTS, VOLUME, COMP, MATERIAL].map(|slot| s.processes[slot].pid);
    let revision = t.save.revision;
    match t.save.stage {
        // Files is not on the screen, so this asks the new service for its list.
        0 => {
            // Files sees the new service in its next round, and lists its library in the
            // same round. Later it asks for nothing on its own, so the answers that this
            // test takes from its queue are those to the test.
            let rounds = word(s, MATERIAL, FILES_ROUNDS) - t.save.files;
            if rounds < 2 || s.processes[PROJECTS].status != Status::Waiting {
                t.save.since = s.ticks;
            }
            if s.ticks - t.save.since < QUIET {
                return;
            }
            let sent = e.send(
                files,
                word(s, MATERIAL, PLACE + 16),
                &project_message(14, 0, 0),
            );
            require(sent.is_ok(), b"GATES_LIST");
            t.save.stage = 1;
            return;
        }
        1 => {
            // Files asks the volume service on its own, and reads that answer first.
            if e.queued_from(volume) != 0 {
                return;
            }
            let Ok(m) = e.receive(files, word(s, MATERIAL, 56)) else {
                return;
            };
            let answer = (m.sender_pid, m.data[0], m.data[2], m.data[4]);
            require(answer == (service, 14, 0, 1), b"GATES_LIST");
            let sent = e.send(service, word(s, PROJECTS, 80), &project_message(21, 3, 1));
            require(sent.is_ok(), b"GATES_QUESTION");
            t.save.stage = 9;
            return;
        }
        // Question 1 of every service gets one answer, from the shell to this service.
        9 => {
            let Ok(m) = e.receive(service, word(s, PROJECTS, 56)) else {
                return;
            };
            let answer = (m.sender_pid, m.data[0], m.data[32]);
            require(answer == (comp, 22, 1), b"GATES_QUESTION");
            ask(s, t, STAT, 0, 0);
            t.save.stage = 2;
            return;
        }
        // COMMIT is under way.
        7 => {
            t.save.entries += 1;
            if match t.run {
                19 => e.queued_from(volume) != 0,
                run => t.save.entries >= 1 << (run - FIRST_SAVE - 2),
            } {
                t.step = Step::Lock;
            }
            return;
        }
        _ => {}
    }
    let Ok(m) = e.receive(service, word(s, PROJECTS, 96)) else {
        return;
    };
    require(
        m.sender_pid == volume && number(&m, 8) == t.save.request,
        b"GATES_SAVE_ANSWER",
    );
    let status = i32::from_le_bytes(m.data[44..48].try_into().unwrap());
    let missing = t.save.stage == 2 && revision == 0 && status == -19;
    require(status == 0 || missing, b"GATES_SAVE");
    match t.save.stage {
        2 => {
            let found = number(&m, 32);
            let new = found != revision;
            let expected = match t.run {
                // The volume service never read the COMMIT of run 5, and had answered
                // that of run 19.
                6 => !new,
                20 => new,
                _ => true,
            };
            require(
                expected && (!new || t.save.asked && found == revision + 1),
                b"GATES_SAVE_REVISION",
            );
            (t.save.revision, t.save.asked) = (found, false);
            ask(
                s,
                t,
                if found == 0 { BEGIN } else { READ },
                found,
                2 * PART * usize::from(found == 0),
            );
            t.save.stage = if found == 0 { 4 } else { 3 };
        }
        3 | 8 => {
            let whole = m.data[64..64 + PART].iter().all(|b| *b == revision as u8);
            require(whole, b"GATES_SAVE_MIXED");
            if t.save.stage == 3 {
                ask(s, t, READ, revision, PART);
                t.save.stage = 8;
            } else if t.run == LAST_CYCLE {
                t.step = Step::Lock;
            } else {
                ask(s, t, BEGIN, revision, 2 * PART);
                t.save.stage = 4;
            }
        }
        4 => {
            t.save.token = u32::from_le_bytes(m.data[4..8].try_into().unwrap());
            ask(s, t, APPEND, revision, 0);
            t.save.stage = 5;
        }
        5 => {
            if t.run == FIRST_SAVE {
                t.step = Step::Lock;
                return;
            }
            ask(s, t, APPEND, revision, PART);
            t.save.stage = 6;
        }
        _ => {
            ask(s, t, COMMIT, revision, 2 * PART);
            (t.save.stage, t.save.asked, t.save.entries) = (7, true, 0);
            if t.run == FIRST_SAVE + 1 {
                // In this kernel entry, so the volume service has not seen it.
                t.step = Step::Lock;
                advance(s, t);
            }
        }
    }
}

/// Gate 1, from the state that every LOCK leaves.
fn locked(s: &mut State, t: &mut Test) {
    if !system::erased() {
        t.locked_wait = b"ERASURE";
        return;
    }
    if t.run == NO_FILES && !dead(s, MATERIAL) {
        t.locked_wait = if end(s, MATERIAL) {
            b"FILES_EXIT"
        } else {
            b"FILES_WAIT"
        };
        return;
    }
    if t.run == APP_RUN && !ended_app(s, t) {
        return;
    }
    let counted = t.run == 2 || t.run == LAST_CYCLE + 1;
    // Until a frame is complete, the display keeps a page for each four changed tiles.
    if counted && display::drawing() {
        t.locked_wait = b"FRAME";
        return;
    }
    t.epoch = signal(s, AUTH_SLOT, 0, 0) as u64;
    if counted {
        let now = held(s);
        if t.run == 2 {
            t.held = now;
        }
        if now != t.held {
            leaked(&t.held, &now);
        }
    }
    if t.run == 3 {
        // The sign-in service gets random bytes while the session is locked.
        let (handle, ticket) = t.entropy;
        if ticket == 0 {
            let (code, ticket) = keyring::syscall(s, AUTH_SLOT, 0x60, [handle, 32, 0, 0, 0, 0]);
            require(code == 0 && system::erased(), b"GATES_AUTH_RANDOM");
            t.entropy.1 = ticket;
            t.locked_wait = b"ENTROPY_REQUESTED";
            return;
        }
        if ticket != u64::MAX {
            let answer = [handle, ticket, DATA + AUTH_BYTES, 32, 0, 0];
            match keyring::syscall(s, AUTH_SLOT, 0x61, answer) {
                (-8, _) => {
                    t.locked_wait = b"ENTROPY_PENDING";
                    return;
                }
                result => require(result == (0, 32), b"GATES_AUTH_RANDOM"),
            }
            t.entropy.1 = u64::MAX;
        }
    }
    if t.run == 0 {
        require(gate(s, 2, t.epoch) == -28, b"GATES_START_UNSIGNED");
    }
    require(signal(s, AUTH_SLOT, 1, t.epoch) == 0, b"GATES_SIGNAL");
    if t.run == 1 {
        let [launch, process] = [runtime().group_launch, word(s, INIT, KEY_PROCESS)];
        for bad in [
            [launch, process, 0, t.epoch, 0, 0],
            [launch, process, 1, t.epoch, 0, 0],
            [launch, process, 5, t.epoch, 0, 0],
            [launch, process, u64::MAX, t.epoch, 0, 0],
            [launch, process, 2, t.epoch, 1, 0],
            [launch, process, 3, t.epoch, 0, 1],
            // Another service has no gates.
            [launch, word(s, INIT, NET_PROCESS), 3, t.epoch, 0, 0],
        ] {
            require(restart(s, INIT, bad).0 == -1, b"GATES_ARGUMENT");
        }
        for bad in [[process, process], [launch, launch], [launch, 0]] {
            let bad = [bad[0], bad[1], 2, t.epoch, 0, 0];
            require(restart(s, INIT, bad).0 == -5, b"GATES_ARGUMENT");
        }
        // Phase 4 starts an app, and a service is none.
        let args = [launch, process, 4, 0, 0, 0];
        require(restart(s, INIT, args).0 == -5, b"GATES_ARGUMENT");
        let args = [launch, process, 2, t.epoch, 0, 0];
        require(restart(s, AUTH_SLOT, args).0 < 0, b"GATES_ARGUMENT");
    }
    if t.run <= 1 {
        // The caller must name the epoch of the signal, which survives the refusals.
        for (epoch, code) in [
            (0, -1),
            (t.epoch - 1, -28),
            (t.epoch + 1, -28),
            (u64::MAX, -28),
        ] {
            let code = if epoch == 0 { -1 } else { code };
            require(gate(s, 2, epoch) == code, b"GATES_START_EPOCH");
        }
    }
    match gate(s, 2, t.epoch) {
        0 => {}
        -8 if matches!(t.run, 23 | 24) => {
            t.locked_wait = b"GATE2_BUSY";
            return;
        }
        -7 if t.run == LIMIT_RUN && !t.limited => {
            // A quiet interval resets the counters, never a terminal stop.
            services::forget();
            require(
                services::off(KEY) && gate(s, 2, t.epoch) == -7 && dead(s, KEY),
                b"GATES_STOP_LOST",
            );
            services::reset_key_fixture();
            t.limited = true;
            t.locked_wait = b"KEY_RESET";
            return;
        }
        _ => fail(b"GATES_START"),
    }
    require(t.run != LIMIT_RUN || t.limited, b"GATES_START_UNLIMITED");
    require(gate(s, 2, t.epoch) == -9, b"GATES_START_TWICE");
    t.step = if t.run == LIMIT_RUN {
        Step::SignIn
    } else {
        Step::Opening
    };
}

/// Gate 2, once the Key Service answered.
fn open(s: &mut State, t: &mut Test) {
    if t.run == 0 {
        // The first use stores a state but opens nothing.
        require(
            t.commits == 1 && gate(s, 3, t.epoch) == -28,
            b"GATES_FIRST_USE",
        );
        t.step = Step::Lock;
        return;
    }
    match t.run {
        3 => {
            // Gate 2 has its signal, but a LOCK already waits for random bytes.
            let request = [word(s, KEY, 48), 32, 0, 0, 0, 0];
            let first = keyring::syscall(s, KEY, 0x60, request).0;
            require(first == 0 && lock(s) == -8, b"GATES_LOCK_PENDING");
            require(gate(s, 3, t.epoch) == -9, b"GATES_OPEN_WHILE_LOCKING");
            t.step = Step::Lock;
            return;
        }
        22 => {
            // One endpoint or one place too few: no opening, and no kernel fault.
            let last = own(s, projects::KEY_ENDPOINTS - 1);
            require(gate(s, 3, t.epoch) == -7, b"GATES_OPEN_SHARE");
            let closed = m4::engine().close(s.processes[KEY].pid, last);
            require(closed.is_ok(), b"GATES_OWN");
            fill(s, projects::KEY_SLOTS - 1);
            require(gate(s, 3, t.epoch) == -7, b"GATES_OPEN_FULL");
            if end(s, KEY) {
                t.step = Step::Ended;
            }
            return;
        }
        NO_FILES => {
            own(s, projects::KEY_ENDPOINTS);
            fill(s, projects::KEY_SLOTS);
        }
        _ => {}
    }
    for epoch in [t.epoch - 1, t.epoch + 1, u64::MAX] {
        require(gate(s, 3, epoch) == -28, b"GATES_OPEN_EPOCH");
    }
    require(
        gate(s, 3, t.epoch) == 0 && !dead(s, PROJECTS),
        b"GATES_OPEN",
    );
    require(gate(s, 3, t.epoch) == -9, b"GATES_OPEN_TWICE");
    if t.run == 1 {
        command(s, 1);
        t.step = Step::Keys;
    } else {
        command(s, 2);
        t.step = Step::Serving;
    }
}
