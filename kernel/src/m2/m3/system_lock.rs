//! B01-LOCK (ADR-KEYRING-LOCK-20261126, issue #564): syscall 0x92 LOCK ends the
//! Key Service instance through the kernel's process teardown (KL3) and scrubs
//! the unused service stack (KL4). Only this path sets LOCKED (KL1), and only
//! once the exit-path scrub has read the whole stack back as zero (`latch`;
//! project-owner decision of 26 November 2026: F1 holds only after the stack
//! and buffer erasure is complete). An exit or fault of the instance stays
//! `UNEXPECTED_EXIT`. LOCK may follow a LOCK, an instance that ended on its own
//! or a new instance; each one proves its own erasure. SUSPEND (KL2) and UNLOCK
//! are separate changes.
use super::*;
#[cfg(feature = "test-system-lock")]
use capability_core::Message;

#[cfg(not(any(
    feature = "native-system-lock",
    feature = "native-window-session-keylock"
)))]
compile_error!("select a LOCK profile with an init POWER capability");
#[cfg(feature = "native-smp-m3")]
compile_error!("LOCK does not handle a quarantined teardown yet (B01-KEYRING-LOCK §6)");
#[cfg(all(feature = "test-system-lock", feature = "test-system-s3"))]
compile_error!("the LOCK fixture runs on the S5 power flow, not the S3 flow");

/// Key Service startup words that `finish` reads after the instance is gone.
/// Counters and handles only; no key material lives in the startup area.
const KEY_WORDS: [u64; 12] = [48, 192, 224, 232, 240, 248, 256, 384, 392, 400, 408, 416];
/// Usable service stack below `arch::service_stack()`; guard pages bound it.
const STACK_BYTES: u64 = 32768;
#[cfg(feature = "test-system-lock")]
const TAG: u64 = 0x4b45_5931;
/// Labelled residue canary (A10). It travels only in the request id of one
/// KEY1 administrative request; the Key Service echoes it in its reply. The
/// later LOCKs have no such request, so the fixture leaves it on the stack.
#[cfg(feature = "test-system-lock")]
const CANARY: [u8; 8] = *b"B01LKCNY";
/// A6 app startup words (system app `after_lock`): the kernel's probe and go
/// flags, then the app's send and receive codes on its KEY1 endpoint pair.
#[cfg(feature = "test-system-lock")]
pub(super) const APP_PROBE: u64 = 824;
#[cfg(feature = "test-system-lock")]
const APP_GO: u64 = 832;
#[cfg(feature = "test-system-lock")]
const APP_CODES: [u64; 2] = [840, 848];
/// Unused part of the app's startup page, for random bytes given while LOCKED.
#[cfg(feature = "test-system-lock")]
const APP_BYTES: u64 = 960;
/// A6: teardown revoked the app's SEND handle to the dead instance (-10), and
/// no reply is queued for it (-8).
#[cfg(feature = "test-system-lock")]
const APP_REFUSED: [u64; 2] = [10, 8];

/// The processes a LOCK ends, wipes and proves erased, in this order. Every
/// service that holds an unwrapped key belongs here. The protected project
/// service holds document keys and open text.
#[cfg(not(feature = "test-window-session-projects"))]
const ERASED: [usize; 1] = [KEY];
#[cfg(feature = "test-window-session-projects")]
const ERASED: [usize; 2] = [KEY, window_session::PROJECTS];

// Read and written by `m3_restore` (arch.rs) only when this module is built.
#[no_mangle]
static mut m3_scrub_pending: u8 = 0;
#[no_mangle]
static mut m3_scrubs: u64 = 0;
#[no_mangle]
static mut m3_scrub_residue: u64 = 0;

/// One second: an idle kernel that leaves a scrub for longer stops the machine.
#[cfg(feature = "native-key-gates")]
const SCRUB_TICKS: u64 = 100;

struct LockState {
    /// The last instance started in each slot of `ERASED`. A slot forgets the
    /// PID when its process ends, but messages of that PID can still be queued.
    pids: [u64; ERASED.len()],
    /// LOCK was asked for and no new instance started since.
    asked: bool,
    /// LOCK ended the instance, or found none, and no new one started since.
    gone: bool,
    /// LOCKED: `gone` and the exit-path stack scrub read back zero (F1).
    locked: bool,
    locks: u64,
    /// Scrubs of the service stack that were requested, for a LOCK or by Gate 2.
    wipes: u64,
    /// The sign-in service ended between the gates: the instance that it opened
    /// ends as well, as soon as no random bytes are under way to it.
    #[cfg(feature = "native-key-gates")]
    revoked: bool,
    /// Ticks that a scrub waits because no process is ready to run, and the most so far.
    #[cfg(feature = "native-key-gates")]
    idle: (u64, u64),
    /// The scrubs that had run when one still waited at the last event.
    #[cfg(feature = "native-key-gates")]
    waited: Option<u64>,
    log: [i64; 8],
    logged: usize,
    dropped: u64,
    words: [u64; KEY_WORDS.len()],
    entropy: (usize, usize),
    /// Canary copies on the whole service stack: the fewest that any LOCK found
    /// before its scrub, and those left one tick after the last LOCK.
    canary: (u64, u64),
    #[cfg(feature = "test-system-lock")]
    owned: [u64; FRAME_COUNT.div_ceil(64)],
    #[cfg(feature = "test-system-lock")]
    frames: u64,
    /// A6: the app's send and receive codes after LOCK, as magnitudes.
    #[cfg(feature = "test-system-lock")]
    app: [u64; 2],
    #[cfg(feature = "test-system-lock")]
    fixture: Fixture,
}
#[cfg(feature = "test-system-lock")]
#[derive(Clone, Copy)]
struct Fixture {
    stage: u8,
    holds: u64,
    deadline: u64,
    /// The app's entropy handle and ticket.
    other: (u64, u64),
    done: bool,
}
static mut LOCK_STATE: LockState = LockState {
    pids: [0; ERASED.len()],
    asked: false,
    gone: false,
    locked: false,
    locks: 0,
    wipes: 0,
    #[cfg(feature = "native-key-gates")]
    revoked: false,
    #[cfg(feature = "native-key-gates")]
    idle: (0, 0),
    #[cfg(feature = "native-key-gates")]
    waited: None,
    log: [0; 8],
    logged: 0,
    dropped: 0,
    words: [0; KEY_WORDS.len()],
    entropy: (0, 0),
    canary: (0, 0),
    #[cfg(feature = "test-system-lock")]
    owned: [0; FRAME_COUNT.div_ceil(64)],
    #[cfg(feature = "test-system-lock")]
    frames: 0,
    #[cfg(feature = "test-system-lock")]
    app: [0; 2],
    #[cfg(feature = "test-system-lock")]
    fixture: Fixture {
        stage: 0,
        holds: 0,
        deadline: 0,
        other: (0, 0),
        done: false,
    },
};
fn state() -> &'static mut LockState {
    // SAFETY: One CPU (native-smp-m3 is excluded), IF=0, KERNEL held. Each
    // borrow ends before any call that takes another one (`word` → `gone`,
    // `lock`, `live`, `erased`), and before a syscall or scheduling.
    unsafe { &mut *ptr::addr_of_mut!(LOCK_STATE) }
}

pub(super) fn locked() -> bool {
    state().locked
}
pub(super) fn gone() -> bool {
    state().gone
}
/// The entropy broker gives a process that LOCK ends no new bytes from the first
/// LOCK call until a new instance starts. Otherwise a client that keeps the Key
/// Service at work could hold every retry of that LOCK off (-8).
pub(crate) fn asked(slot: usize) -> bool {
    state().asked && reserved(slot)
}
/// No random bytes are under way to a process that LOCK ends.
pub(super) fn quiet() -> bool {
    keyring::broker_quiet(&state().pids)
}
/// The slot of a process that LOCK ends waits for its next instance: `spawn`
/// gives it to nobody else, or the next LOCK would end a stranger.
pub(crate) fn reserved(slot: usize) -> bool {
    ERASED.contains(&slot)
}
/// Every start of a process, in the same KERNEL hold. A process in a slot of
/// `ERASED` ends LOCKED, whoever started it: `erased` must never speak for an
/// instance that lives.
pub(crate) fn started(slot: usize, pid: u64) {
    if let Some(at) = ERASED.iter().position(|ended| *ended == slot) {
        let st = state();
        let ended = core::mem::replace(&mut st.pids[at], pid);
        (st.asked, st.gone, st.locked) = (false, false, false);
        // An instance that ended without a LOCK may have left an unread message;
        // from here on no LOCK knows its PID any more.
        m4::engine().discard_queued_from(ended);
    }
}
/// F1 for SUSPEND (KL2, H05-T5d): LOCKED, every requested scrub ran and read
/// back zero, and the entropy broker holds no bytes for the instance that LOCK ended.
/// It can still hold a request of an earlier one that died on its own while it waited
/// and got a successor before this LOCK: `pids` names only the last one. Those bytes
/// are never delivered, because the broker gives them only to the process that asked.
/// Frame zeroing (`cleanup`'s owner assert) and an empty queue hold since LOCK.
pub(crate) fn erased() -> bool {
    let (scrubs, residue, pending) = scrub_result();
    let st = state();
    kernel_core::keylock::erased(kernel_core::keylock::Erasure {
        locked: st.locked,
        requested: st.wipes,
        scrubs,
        residue,
        scrub_pending: pending != 0,
        broker_quiet: quiet(),
    })
}
/// Every event: after a LOCK, LOCKED latches only once `m3_restore` scrubbed the
/// whole service stack and read it back as zero; a LOCK without that halts.
pub(crate) fn latch() {
    let st = state();
    // A ring-3 0x92 reaches this in its own kernel entry, before m3_restore has
    // run the scrub; LOCKED (and so `erased`) stays false until a later entry.
    if !st.gone || st.locked || scrub_result().2 != 0 {
        return;
    }
    #[cfg(feature = "test-system-lock")]
    {
        // A10: no canary copy is left anywhere on the service stack.
        st.canary.1 = count();
        require(st.canary.1 == 0, b"LOCK_CANARY_RESIDUE");
    }
    // One scrub for each request, so an earlier one never proves a later LOCK.
    require(scrub_result() == (st.wipes, 0, 0), b"LOCK_STACK_RESIDUE");
    st.locked = true;
    serial::write(b"SYSTEM:LOCK:LOCKED\n");
}
/// `word(KEY, ..)` after LOCK: the value the instance held at teardown.
pub(super) fn key_word(offset: u64) -> u64 {
    let index = KEY_WORDS.iter().position(|known| *known == offset);
    state().words[index.unwrap_or_else(|| fail(b"LOCK_WORD"))]
}

/// Syscall 0x92 LOCK(power handle, 0, 0, 0, 0, 0), init only. The reserved
/// arguments (-1) and the POWER authority (-6, -4) are checked before any
/// state; then the only retry precondition (-8): no entropy request of a process
/// that it ends is pending or answered. The device deadline bounds that wait
/// (`asked`). A request of another process does not count. An unread message
/// of the instance never delays LOCK, and LOCK without an instance succeeds.
pub(crate) fn lock(s: &mut State, slot: usize, a: [u64; 6]) -> i64 {
    let code = if a[1..].iter().any(|value| *value != 0) {
        -1
    } else if let Err(error) = m4::engine().check_power(s.processes[slot].pid, a[0]) {
        error.code()
    } else {
        state().asked = true;
        if quiet() {
            0
        } else {
            -8
        }
    };
    if code != 0 {
        let st = state();
        if st.logged < st.log.len() {
            st.log[st.logged] = code;
            st.logged += 1;
        } else {
            st.dropped = st.dropped.saturating_add(1);
        }
        return code;
    }
    teardown(s);
    0
}

/// Without a live instance (an earlier LOCK, an exit or a fault) `cleanup` has
/// already returned and zeroed its frames; the queues and the stack have not
/// been cleared for it yet, so those steps always run.
fn teardown(s: &mut State) {
    // Locals first: `word` reads `gone()`, so no LOCK_STATE borrow may span it.
    let canary = count();
    let entropy = m4::engine().stats().entropy_objects;
    // None for an instance that failed at its start; others can hold some.
    let held = ERASED
        .map(|slot| {
            m4::engine()
                .process_usage(s.processes[slot].pid)
                .map_or(0, |usage| usage.entropy_objects)
        })
        .iter()
        .sum::<usize>();
    let words = (s.processes[KEY].status != Status::Dead)
        .then(|| KEY_WORDS.map(|offset| word(s, KEY, offset)));
    for (slot, pid) in ERASED.into_iter().zip(state().pids) {
        // `Dying` never outlives the kernel entry that set it on one CPU.
        require(
            s.processes[slot].status != Status::Dying,
            b"LOCK_INSTANCE_DYING",
        );
        if s.processes[slot].status != Status::Dead {
            end_instance(s, slot);
        }
        // KL4: an unread message of the instance goes too; its receiver may hang.
        m4::engine().discard_queued_from(pid);
        require(m4::engine().queued_from(pid) == 0, b"LOCK_QUEUE_RESIDUE");
    }
    let st = state();
    // An instance that ended on its own left no words. `finish` then reads zeros,
    // never those of an earlier instance.
    st.words = words.unwrap_or_default();
    st.entropy = (entropy, m4::engine().stats().entropy_objects);
    require(st.entropy.1 + held == st.entropy.0, b"LOCK_TEARDOWN");
    st.canary.0 = if st.locks == 0 {
        canary
    } else {
        st.canary.0.min(canary)
    };
    st.gone = true;
    // The scrub of an earlier LOCK proves nothing about this one.
    st.locked = false;
    st.locks += 1;
    #[cfg(feature = "native-key-gates")]
    {
        st.revoked = false;
    }
    wipe_stack();
    #[cfg(feature = "native-key-gates")]
    window_session::keys_ended(s);
}

/// KL4: `m3_restore` zeroes and verifies the whole service stack before the
/// next ring-3 instruction. The noscrub red controls (S5 and S3) omit only this
/// request. One scrub answers every request of the same kernel entry.
pub(crate) fn wipe_stack() {
    if scrub_result().2 == 0 {
        state().wipes += 1;
    }
    #[cfg(not(any(
        feature = "test-system-lock-noscrub",
        feature = "test-system-s3-lock-noscrub"
    )))]
    // SAFETY: One CPU, IF=0; m3_restore reads it only after this handler.
    unsafe {
        ptr::addr_of_mut!(m3_scrub_pending).write(1)
    };
}

/// Whether a wipe was asked for and has not run yet.
#[cfg(feature = "native-window-session-auth")]
pub(crate) fn wipe_waits() -> bool {
    scrub_result().2 != 0
}

/// TEST: a number at the far end of the service stack, which only `wipe_stack` erases.
#[cfg(feature = "test-window-session-sign-in")]
fn stack_mark() -> *mut u64 {
    (arch::service_stack() - STACK_BYTES) as *mut u64
}
#[cfg(feature = "test-window-session-sign-in")]
pub(crate) fn mark_stack(number: u64) {
    // SAFETY: One CPU, IF=0; mapped service stack, far below the frames in use.
    unsafe { stack_mark().write_volatile(number) };
}
/// TEST: the mark that is still there although no erase waits for the next return to ring 3.
/// Asked at every event, so before a later lock can erase it.
#[cfg(feature = "test-window-session-sign-in")]
pub(crate) fn mark_left() -> u64 {
    if scrub_result().2 != 0 {
        return 0;
    }
    // SAFETY: as in `mark_stack`. Read and taken away, so each one is told once.
    unsafe { stack_mark().replace(0) }
}

/// The boot manifest starts one process in every slot. Those of `ERASED` end here,
/// before they run: each start of one belongs to an unlock.
#[cfg(feature = "native-key-gates")]
pub(crate) fn lock_at_boot(s: &mut State) {
    state().asked = true;
    teardown(s);
}
/// The sign-in service ended between the gates (`State::cleanup`). The epoch has
/// advanced already, so nobody can open this instance any more; `settle` ends it.
#[cfg(feature = "native-key-gates")]
pub(crate) fn revoke() {
    let st = state();
    (st.asked, st.revoked) = (true, true);
}
/// Every event: the LOCK that `revoke` asked for. It waits as a LOCK of init does.
#[cfg(feature = "native-key-gates")]
pub(crate) fn settle(s: &mut State) {
    // An idle kernel keeps the scrub for the next return to ring 3, because its own
    // loop is on that stack. Init waits one tick at a time, so it soon comes. The scrub
    // that waited at the last event is only still there after an idle tick.
    let st = state();
    let (scrubs, _, pending) = scrub_result();
    let waits = (pending != 0).then_some(scrubs);
    st.idle.0 = if waits.is_some() && waits == st.waited {
        st.idle.0 + 1
    } else {
        0
    };
    st.waited = waits;
    st.idle.1 = st.idle.1.max(st.idle.0);
    require(st.idle.0 <= SCRUB_TICKS, b"LOCK_SCRUB_LATE");
    if st.revoked && quiet() {
        teardown(s);
    }
}
/// The longest that a scrub waited for a process that is ready, in ticks.
#[cfg(feature = "test-window-session-key-gates")]
pub(crate) fn longest_scrub_wait() -> u64 {
    state().idle.1
}

fn end_instance(s: &mut State, slot: usize) {
    #[cfg(feature = "test-system-lock")]
    record_frames(s, slot);
    // KL3: the teardown `finish` uses; `cleanup` asserts that no frame or page
    // table still names the instance as owner and zeroes every freed frame.
    // A process handle must show the end, and that it was not a failure.
    m4::engine().process_died(s.processes[slot].pid, capability_core::PROCESS_KILLED, 0);
    s.processes[slot].status = Status::Dying;
    s.cleanup(slot);
    require(s.processes[slot].status == Status::Dead, b"LOCK_TEARDOWN");
    #[cfg(feature = "test-system-lock")]
    check_frames();
}

/// Canary copies on the whole service stack, at any byte offset; 0 outside
/// the fixture.
#[inline(never)]
fn count() -> u64 {
    #[cfg(feature = "test-system-lock")]
    {
        let top = arch::service_stack();
        let mut found = 0;
        let mut at = top - STACK_BYTES;
        while at + 8 <= top {
            // SAFETY: inside the mapped service stack; [u8; 8] has alignment 1.
            if unsafe { ptr::read_volatile(at as *const [u8; 8]) } == CANARY {
                found += 1;
            }
            at += 1;
        }
        found
    }
    #[cfg(not(feature = "test-system-lock"))]
    0
}

/// Completed exit-path scrubs, those that read back a non-zero word, and a
/// request that has not run yet (`m3_restore`).
fn scrub_result() -> (u64, u64, u8) {
    // SAFETY: One CPU, IF=0; m3_restore writes these only outside Rust.
    unsafe {
        (
            ptr::addr_of!(m3_scrubs).read(),
            ptr::addr_of!(m3_scrub_residue).read(),
            ptr::addr_of!(m3_scrub_pending).read(),
        )
    }
}

/// A4 (test only): every frame the instance owned, its kernel stack and its
/// page tables, recorded before teardown and read back as zero after it.
#[cfg(feature = "test-system-lock")]
fn record_frames(s: &State, slot: usize) {
    let st = state();
    st.owned.fill(0);
    let pid = s.processes[slot].pid;
    let table = Owner::PageTable(u16::try_from(slot + 1).unwrap());
    for index in 0..FRAME_COUNT {
        let owner = s.frames.owner(index as u64 * PAGE).unwrap();
        if matches!(owner, Owner::User(owner_pid, _) if owner_pid == pid) || owner == table {
            st.owned[index / 64] |= 1 << (index % 64);
        }
    }
    for pa in s.processes[slot].kernel_frames {
        let index = (pa / PAGE) as usize;
        st.owned[index / 64] |= 1 << (index % 64);
    }
}
#[cfg(feature = "test-system-lock")]
fn check_frames() {
    let st = state();
    st.frames = 0;
    for index in 0..FRAME_COUNT {
        if st.owned[index / 64] & (1 << (index % 64)) == 0 {
            continue;
        }
        let zero = paging::physical_read(index as u64 * PAGE, |page| {
            (0..PAGE as usize)
                // SAFETY: physical_read maps one whole frame for this closure.
                .all(|offset| unsafe { page.add(offset).read_volatile() } == 0)
        });
        require(zero, b"LOCK_FRAME_RESIDUE");
        st.frames += 1;
    }
    require(st.frames != 0, b"LOCK_NO_FRAMES");
}

/// Test only: from the first grant on, init's grant is held (-8, not logged)
/// until the fixture is done; that includes the storage gate's -8 while the
/// fixture's own entropy request keeps the broker busy.
#[cfg(feature = "test-system-lock")]
pub(super) fn hold(code: i64) -> bool {
    let fixture = &mut state().fixture;
    let held = !fixture.done && (code == 0 || code == -8 && fixture.holds != 0);
    if held {
        fixture.holds += 1;
    }
    held
}

#[cfg(feature = "test-system-lock")]
fn live(s: &State) -> bool {
    !state().gone && !matches!(s.processes[KEY].status, Status::Dead | Status::Dying)
}

/// Labelled native fixture (TEST profile only), driven by the real 0x92
/// handler on init's behalf once the app is done and init retries its S5
/// grant: A9 authority, A2 pending entropy, A3 queued reply, A4/A10 LOCK, A11 a
/// LOCK without an instance, A12 a LOCK of a new instance and A6 clients after
/// LOCK (init's ingress and the app's own KEY1 endpoint). The app parks after
/// its DONE until the kernel's go word.
#[cfg(feature = "test-system-lock")]
pub(super) fn fixture(s: &mut State) {
    // A copy: `lock`, `live` and `erased` take their own LOCK_STATE borrows.
    let f = state().fixture;
    if f.done || f.holds == 0 {
        return;
    }
    let power = word(s, INIT, 48);
    let grant = [power, 0, 0, 0, 0, 0];
    match f.stage {
        #[cfg(feature = "test-system-lock-exit")]
        0 => {
            // A5 red control: the instance exits on its own; that must end in
            // UNEXPECTED_EXIT and never count as LOCKED.
            put(s, KEY, 960, 1);
            state().fixture.stage = 9;
        }
        #[cfg(not(feature = "test-system-lock-exit"))]
        0 => {
            let image = word(s, INIT, 56);
            let forged = power + (1 << 32);
            require(
                lock(s, INIT, [power, 1, 0, 0, 0, 0]) == -1
                    && lock(s, INIT, [image, 0, 0, 0, 0, 0]) == -6
                    && lock(s, INIT, [forged, 0, 0, 0, 0, 0]) == -4
                    && live(s),
                b"LOCK_AUTHORITY",
            );
            require(quiet(), b"LOCK_BROKER_BUSY");
            let request = [word(s, KEY, 48), 256, 0, 0, 0, 0];
            let (ticket, _) = keyring::syscall(s, KEY, 0x60, request);
            require(ticket >= 0, b"LOCK_ENTROPY_REQUEST");
            require(
                lock(s, INIT, grant) == -8 && live(s) && !quiet(),
                b"LOCK_ENTROPY_PENDING",
            );
            state().fixture.deadline = s.ticks + 4096;
            state().fixture.stage = 1;
        }
        1 => {
            // Answered, then reclaimed after its lease; never latched (-14).
            if !quiet() {
                require(s.ticks < f.deadline, b"LOCK_BROKER_STUCK");
                return;
            }
            require(keyring::broker_summary().2, b"LOCK_ENTROPY_LATCH");
            // The refused LOCK keeps the instance from asking again, although
            // the broker could serve it now.
            let request = [word(s, KEY, 48), 256, 0, 0, 0, 0];
            require(
                keyring::syscall(s, KEY, 0x60, request).0 == -8 && quiet(),
                b"LOCK_ENTROPY_GIVEN",
            );
            require(admin_request(s), b"LOCK_CANARY_SEND");
            state().fixture.deadline = s.ticks + 4096;
            state().fixture.stage = 2;
        }
        2 => {
            if m4::engine().queued_from(s.processes[KEY].pid) == 0 {
                require(s.ticks < f.deadline, b"LOCK_NO_REPLY");
                return;
            }
            // A3: init never reads the reply that carries the canary. LOCK
            // discards it and does not wait.
            grant_lock(s, grant);
            let reply = m4::engine().receive(s.processes[INIT].pid, word(s, INIT, 112));
            require(!admin_request(s) && reply.is_err(), b"LOCK_CLIENT_SERVED");
            require(state().canary.0 >= 1, b"LOCK_CANARY_ABSENT");
            state().fixture.stage = 3;
        }
        3 => {
            // One event later `latch` found the stack scrubbed (A10, F1). A11:
            // LOCK without an instance succeeds and proves its own scrub.
            require(state().locked && erased(), b"LOCK_NOT_ERASED");
            require(supervisor::free_slot(s) != Some(KEY), b"LOCK_SLOT_GIVEN");
            // Another process still gets random bytes, and its request holds off
            // neither the next LOCK nor the proof of this one.
            let entropy = m4::engine().create_entropy(s.processes[APP].pid).unwrap();
            let request = [entropy, 32, 0, 0, 0, 0];
            let (code, ticket) = keyring::syscall(s, APP, 0x60, request);
            require(code == 0 && erased(), b"LOCK_HOLDS_OTHERS");
            state().fixture.other = (entropy, ticket);
            // The words of the first instance are not evidence for this LOCK. Kept
            // here only because `finish` judges that instance.
            let first = (state().words, state().entropy);
            require(first.0 != [0; KEY_WORDS.len()], b"LOCK_NO_WORDS");
            leave_canary();
            grant_lock(s, grant);
            require(state().canary.0 >= 1, b"LOCK_CANARY_ABSENT");
            require(
                state().words == [0; KEY_WORDS.len()] && state().entropy == (1, 1),
                b"LOCK_OLD_WORDS",
            );
            (state().words, state().entropy) = first;
            state().fixture.deadline = s.ticks + 4096;
            state().fixture.stage = 4;
        }
        4 => {
            // A12: a new instance gets random bytes again. This one ends on its
            // own and leaves a message that init never reads.
            require(state().locked && erased(), b"LOCK_NOT_ERASED");
            let (other, ticket) = f.other;
            let answer = [other, ticket, DATA + APP_BYTES, 32, 0, 0];
            let (code, length) = keyring::syscall(s, APP, 0x61, answer);
            if code == -8 {
                require(s.ticks < f.deadline, b"LOCK_BROKER_STUCK");
                return;
            }
            let given = (0..4).any(|at| word(s, APP, APP_BYTES + at * 8) != 0);
            require((code, length, given) == (0, 32, true), b"LOCK_HOLDS_OTHERS");
            m4::engine().close(s.processes[APP].pid, other).unwrap();
            let (ended, entropy) = start_instance(s);
            let request = [entropy, 32, 0, 0, 0, 0];
            require(
                keyring::syscall(s, KEY, 0x60, request).0 >= 0,
                b"LOCK_ENTROPY_REFUSED",
            );
            let init = s.processes[INIT].pid;
            let root = m4::engine().create_endpoint(init).unwrap();
            let leaf = m4::engine()
                .bootstrap_delegate(init, root, ended, capability_core::SEND)
                .unwrap();
            require(send_canary(ended, leaf), b"LOCK_CANARY_SEND");
            end_instance(s, KEY);
            require(m4::engine().queued_from(ended) == 1, b"LOCK_NO_REPLY");
            state().fixture.deadline = s.ticks + 4096;
            state().fixture.stage = 5;
        }
        5 => {
            // The request of the ended instance has to leave the broker first.
            if !quiet() {
                require(s.ticks < f.deadline, b"LOCK_BROKER_STUCK");
                return;
            }
            // The next start discards the old message, because LOCK knows only the
            // last PID. LOCK ends that instance too, although it holds no entropy
            // object. It never runs, so `finish` still judges the first one.
            let ended = state().pids[0];
            let first = (state().words, state().entropy);
            let (pid, entropy) = start_instance(s);
            m4::engine().close(pid, entropy).unwrap();
            require(
                m4::engine().stats().entropy_objects == 0,
                b"LOCK_ENTROPY_OBJECT",
            );
            require(m4::engine().queued_from(ended) == 0, b"LOCK_OLD_MESSAGE");
            require(
                live(s) && !state().locked && !erased(),
                b"LOCK_SPEAKS_FOR_LIVE",
            );
            leave_canary();
            grant_lock(s, grant);
            require(state().canary.0 >= 1, b"LOCK_CANARY_ABSENT");
            (state().words, state().entropy) = first;
            state().fixture.stage = 6;
        }
        6 => {
            require(state().locked && erased(), b"LOCK_NOT_ERASED");
            put(s, APP, APP_GO, 1);
            state().fixture.deadline = s.ticks + 4096;
            state().fixture.stage = 7;
        }
        7 => {
            // A6: the app asked the dead instance to unseal its record.
            if evidence().app.is_none() {
                require(s.ticks < f.deadline, b"LOCK_APP_STUCK");
                return;
            }
            require(state().app == APP_REFUSED, b"LOCK_APP_SERVED");
            state().fixture.done = true;
        }
        _ => {}
    }
}

/// Copies of the canary below the caller, deep enough for LOCK to find some.
#[cfg(feature = "test-system-lock")]
#[inline(never)]
fn leave_canary() {
    let mut copies = [[0u8; 8]; 512];
    for copy in &mut copies {
        // SAFETY: `copy` is a live, exclusive reference; [u8; 8] has alignment 1.
        unsafe { ptr::write_volatile(copy, CANARY) };
    }
}

/// A Key Service that has not run yet: its PID, and the handle of the entropy
/// object that every start gives it in the same kernel hold.
#[cfg(feature = "test-system-lock")]
fn start_instance(s: &mut State) -> (u64, u64) {
    s.spawn_process_from(KEY, process_elf(KEY));
    let pid = s.processes[KEY].pid;
    m4::engine().register(pid).unwrap();
    (pid, m4::engine().create_entropy(pid).unwrap())
}

/// A granted LOCK in the ring-3 0x92 order: the handler, then `poll` → `latch`
/// in the same kernel entry, before m3_restore scrubs. LOCKED must wait for it.
#[cfg(feature = "test-system-lock")]
fn grant_lock(s: &mut State, grant: [u64; 6]) {
    require(lock(s, INIT, grant) == 0, b"LOCK_GRANT");
    latch();
    require(
        state().gone && !state().locked && !erased() && s.processes[KEY].status == Status::Dead,
        b"LOCK_GRANT",
    );
}

/// A6, at the app's exit: its codes on the KEY1 endpoint pair after LOCK.
#[cfg(feature = "test-system-lock")]
pub(super) fn app_exit(s: &State) {
    state().app = APP_CODES.map(|at| (word(s, APP, at) as i64).unsigned_abs());
}

/// One KEY1 administrative request from init with an unknown opcode and the
/// canary as request id; the Key Service refuses it and echoes the id.
#[cfg(feature = "test-system-lock")]
fn admin_request(s: &State) -> bool {
    send_canary(s.processes[INIT].pid, word(s, INIT, 104))
}

#[cfg(feature = "test-system-lock")]
#[inline(never)]
fn send_canary(pid: u64, endpoint: u64) -> bool {
    let mut bytes = [0u8; 320];
    bytes[8..16].copy_from_slice(&TAG.to_le_bytes());
    bytes[16..20].copy_from_slice(&256u32.to_le_bytes());
    bytes[64] = 0xee;
    bytes[68..76].copy_from_slice(&CANARY);
    let sent = match Message::decode(&bytes) {
        Ok(mut message) => {
            let sent = m4::engine().send(pid, endpoint, &message).is_ok();
            message.data.fill(0);
            core::hint::black_box(&message);
            sent
        }
        Err(_) => false,
    };
    bytes.fill(0);
    core::hint::black_box(&bytes);
    sent
}

/// `finish`: LOCK evidence. The fixture's refusal log is exact.
pub(super) fn check_and_print() {
    let erased = erased();
    let st = state();
    require(!st.gone || erased, b"LOCK_NOT_ERASED");
    #[cfg(feature = "test-system-lock")]
    require(
        st.fixture.done
            && st.locks == 3
            && st.locked
            && scrub_result() == (3, 0, 0)
            && st.app == APP_REFUSED
            && st.log[..st.logged] == [-1, -6, -4, -8]
            && st.dropped == 0,
        b"LOCK_EVIDENCE",
    );
    for (label, value) in [
        (&b"SYSTEM:LOCK_COUNT:"[..], st.locks),
        (b"SYSTEM:LOCK_REFUSALS:", st.logged as u64),
        (b"SYSTEM:LOCK_STACK_SCRUBS:", scrub_result().0),
        (b"SYSTEM:LOCK_STACK_RESIDUE:", scrub_result().1),
        (b"SYSTEM:LOCK_CANARY_BEFORE:", st.canary.0),
        (b"SYSTEM:LOCK_CANARY_AFTER:", st.canary.1),
        (b"SYSTEM:LOCK_ENTROPY_OBJECTS_BEFORE:", st.entropy.0 as u64),
        (b"SYSTEM:LOCK_ENTROPY_OBJECTS_AFTER:", st.entropy.1 as u64),
    ] {
        print_number(label, value);
    }
    #[cfg(feature = "test-system-lock")]
    {
        print_number(b"SYSTEM:LOCK_FRAMES_ZEROED:", st.frames);
        print_number(b"SYSTEM:LOCK_GRANT_HOLDS:", st.fixture.holds);
        print_number(b"SYSTEM:LOCK_APP_SEND:", st.app[0]);
        print_number(b"SYSTEM:LOCK_APP_RECEIVE:", st.app[1]);
        serial::write(b"SYSTEM:LOCK:PASS\n");
    }
}
