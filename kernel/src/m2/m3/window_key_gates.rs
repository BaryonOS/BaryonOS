//! TEST only (feature `test-window-session-key-gates`): both gates of an unlock
//! without a TPM. The kernel calls the real handlers in the place of init and of the
//! sign-in service, and talks to the real Key Service and the real project service.
//!
//! - Run 0 is the first use: the Key Service stores an empty state and never opens.
//! - Runs 1 to 20 unlock and lock. Run 1 makes the three project keys, run 2 locks
//!   while random bytes are under way, run 3 locks between the gates.
//! - Runs 21 to 24 end the Key Service on its own, at each step of an unlock.
//! - Run 25 meets the limit of such ends, and then the sign-in service ends between
//!   the gates.
use super::*;
use capability_core::Message;

const LAST_CYCLE: u64 = 20;
const LIMIT_RUN: u64 = 25;
const TAG: u64 = 0x4b45_5931;
const CONTROL: u64 = 0x5359_5354_454d_0001;
const VOLUME_ID: [u8; 16] = *b"NOS-SYSTEM-VOL01";
/// Public, so nothing that this image seals is secret.
const SECRET: [u8; 32] = [0x5a; 32];
const HEADER: usize = 16;
const RESTORE_PERSISTENT: u8 = 12;
const SUPPLY_SECRET: u8 = 13;
const COMMIT_KEYSTATE: u8 = 14;
/// Unused part of the sign-in service's page, for its random bytes.
const AUTH_BYTES: u64 = 960;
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
    state: [u8; 256 - HEADER],
    length: usize,
    commits: u64,
    /// The sign-in service's entropy handle and ticket.
    entropy: (u64, u64),
    /// The limit of counted starts was met.
    limited: bool,
    held: [usize; 7],
}
static mut TEST: Test = Test {
    step: Step::Boot,
    run: 0,
    since: 0,
    epoch: 0,
    generation: 0,
    state: [0; 256 - HEADER],
    length: 0,
    commits: 0,
    entropy: (0, 0),
    limited: false,
    held: [0; 7],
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
    let process = word(s, INIT, 680);
    let launch = runtime().group_launch;
    let (code, started) = restart(s, INIT, [launch, process, phase, epoch, 0, 0]);
    if (code, phase) == (0, 2) {
        put(s, INIT, 680, started);
    }
    code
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
    let power = word(s, INIT, 48);
    s.lock_keys(INIT, [power, 0, 0, 0, 0, 0])
}
fn dead(s: &State, slot: usize) -> bool {
    s.processes[slot].status == Status::Dead
}
/// Nobody is in a place, and no change of it is under way.
fn vacant(s: &State) -> bool {
    [AUTH_SLOT, VOLUME, MATERIAL]
        .into_iter()
        .all(|slot| word(s, slot, PLACE) % 2 == 0 && word(s, slot, PLACE + 8) == 0)
}
fn held(s: &State) -> [usize; 7] {
    let e = m4::engine();
    let now = e.stats();
    [
        s.free_count(),
        now.processes,
        now.nodes,
        now.handles,
        now.endpoints,
        now.entropy_objects,
        e.available_process_objects(),
    ]
}
/// A process ends on its own: its saved registers name no code.
fn end(s: &mut State, slot: usize) -> bool {
    let waits = s.processes[slot].status == Status::Waiting;
    if waits {
        s.processes[slot].context[17] = 0;
    }
    waits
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
    require(
        t.step == Step::Done || s.ticks.saturating_sub(t.since) < PATIENCE || before == Step::Boot,
        b"GATES_STUCK",
    );
}

fn advance(s: &mut State, t: &mut Test) {
    match t.step {
        Step::Boot => {
            require(dead(s, KEY) && dead(s, PROJECTS), b"GATES_BOOT_KEYS");
            if word(s, INIT, 440) == 1 && word(s, VOLUME, 192) == 1 {
                let auth = s.processes[AUTH_SLOT].pid;
                t.entropy.0 = m4::engine().create_entropy(auth).unwrap();
                t.step = Step::Locked;
            }
        }
        Step::Locked => locked(s, t),
        Step::Opening => {
            // The Key Service has nobody to serve yet, and init alone opens nothing.
            require(gate(s, 3, t.epoch) == -28, b"GATES_OPEN_EARLY");
            let (init, process) = (s.processes[INIT].pid, word(s, INIT, 680));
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
                message(SUPPLY_SECRET, 1, &SECRET)
            } else {
                let mut body = [0; 256 - HEADER];
                body[..16].copy_from_slice(&VOLUME_ID);
                body[16..48].copy_from_slice(&SECRET);
                body[48..56].copy_from_slice(&t.generation.to_le_bytes());
                body[56..56 + t.length].copy_from_slice(&t.state[..t.length]);
                message(RESTORE_PERSISTENT, 1, &body[..56 + t.length])
            };
            let sent = m4::engine().send(auth, word(s, AUTH_SLOT, PLACE + 16), &m);
            require(sent.is_ok(), b"GATES_OPENING");
            t.step = Step::Answer;
        }
        Step::Answer => {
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
            let named = [(AUTH_SLOT, key), (VOLUME, projects), (MATERIAL, projects)]
                .into_iter()
                .all(|(slot, pid)| {
                    word(s, slot, PLACE) % 2 == 0 && word(s, slot, PLACE + 8) == pid
                });
            require(named, b"GATES_PLACE");
            t.step = if t.run == 23 {
                if !end(s, KEY) {
                    return;
                }
                Step::Ended
            } else {
                Step::Lock
            };
            if t.run == 2 {
                // Random bytes for the Key Service hold the lock off for a moment.
                let request = [word(s, KEY, 48), 32, 0, 0, 0, 0];
                let first = keyring::syscall(s, KEY, 0x60, request).0;
                require(first == 0 && lock(s) == -8, b"GATES_LOCK_PENDING");
                let answer = keyring::syscall(s, KEY, 0x60, request).0;
                require(system::lock_asked(KEY) && answer < 0, b"GATES_KEY_RANDOM");
                require(gate(s, 3, t.epoch) == -9, b"GATES_OPEN_WHILE_LOCKING");
            }
        }
        Step::Ended => {
            if !dead(s, KEY) {
                return;
            }
            // Its own end erased nothing: a LOCK comes before the next start.
            signal(s, AUTH_SLOT, 1, t.epoch);
            require(
                !system::erased() && gate(s, 2, t.epoch) == -9,
                b"GATES_START_UNLOCKED",
            );
            t.step = Step::Lock;
        }
        Step::Lock => match lock(s) {
            0 => {
                require(
                    dead(s, KEY) && dead(s, PROJECTS) && vacant(s),
                    b"GATES_LOCK_LEFT",
                );
                require(gate(s, 3, t.epoch) < 0, b"GATES_OPEN_LOCKED");
                print_number(b"WINDOW:GATES:RUN:", t.run);
                t.run += 1;
                t.step = Step::Locked;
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
                serial::write(b"WINDOW:GATES:PASS\n");
                t.step = Step::Done;
            }
        }
        Step::Done => {}
    }
}

/// Gate 1, from the state that every LOCK leaves.
fn locked(s: &mut State, t: &mut Test) {
    if !system::erased() {
        return;
    }
    t.epoch = signal(s, AUTH_SLOT, 0, 0) as u64;
    if t.run == 2 || t.run == LAST_CYCLE + 1 {
        let now = held(s);
        if t.run == 2 {
            t.held = now;
        }
        require(now == t.held, b"GATES_LEAK");
    }
    if t.run == 3 {
        // The sign-in service gets random bytes while the session is locked.
        let (handle, ticket) = t.entropy;
        if ticket == 0 {
            let (code, ticket) = keyring::syscall(s, AUTH_SLOT, 0x60, [handle, 32, 0, 0, 0, 0]);
            require(code == 0 && system::erased(), b"GATES_AUTH_RANDOM");
            t.entropy.1 = ticket;
            return;
        }
        if ticket != u64::MAX {
            let answer = [handle, ticket, DATA + AUTH_BYTES, 32, 0, 0];
            match keyring::syscall(s, AUTH_SLOT, 0x61, answer) {
                (-8, _) => return,
                result => require(result == (0, 32), b"GATES_AUTH_RANDOM"),
            }
            t.entropy.1 = u64::MAX;
        }
    }
    if t.run == 0 {
        require(gate(s, 2, t.epoch) == -28, b"GATES_START_UNSIGNED");
    }
    require(signal(s, AUTH_SLOT, 1, t.epoch) == 0, b"GATES_SIGNAL");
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
        -8 if matches!(t.run, 23 | 24) => return,
        -7 if t.run == LIMIT_RUN && !t.limited => {
            // Three ends on its own in a row used up the starts. Forgotten here only
            // to reach the last case, which needs one more.
            t.limited = true;
            services::forget();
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
            t.step = Step::Lock;
            return;
        }
        22 => {
            if end(s, KEY) {
                t.step = Step::Ended;
            }
            return;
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
