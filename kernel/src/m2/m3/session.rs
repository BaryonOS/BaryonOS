//! A03 session principal syscalls `0xD0`–`0xD4` (GOLF K-KERNEL K1c;
//! docs/implementation/A03-SESSION-KERNEL-FIXTURE.md). Authority lives in
//! `capability_core`; this layer only validates arguments, copies the fixed
//! 40-byte record out and ends the processes a retirement names.
//!
//! Single-CPU only: `reap` ends every process bound to a retiring session
//! synchronously through the non-SMP termination path (as `reap_orphans`
//! does), so the engine completes retirement step 3 before `session_retire`
//! returns. The SMP path (asynchronous step 3) is not built.
//!
//! Profiles: `test-session-principal` has all five calls. In
//! `native-task-grant-volume` (A03 slice K, #536) the manifest binds the
//! sessions and no process holds `SESSION_ISSUE`, so only `0xD0` and `0xD1`
//! exist there; `0xD2`–`0xD4` answer `NoSys` before argument validation.
//! A profile may set one issuer record (B I1, #536; B C1/C2, #844): the live
//! process with the recorded slot and PID also passes that gate for
//! `0xD2`–`0xD4`. The task-grant fixture registers its service (slot 5).
//! Native sign-in registers INIT and checks the lock epoch before opening
//! or reactivating a session. Other slots still get `NoSys`.
//!
//! `0xD5 assist_of` (U04 S3b, ADR-U04-ASSIST-RIGHTS-20261209 item 5) exists
//! only in `test-session-assist`, the window-session TEST leaf
//! `test-window-session-assist` and the product with a sign-in (#1309); every other
//! profile answers `NoSys` before argument validation. It is not counted in
//! `CALLS`/`NOSYS`, whose shape other profiles read. In the window leaf every session
//! call other than `0xD5` answers `NoSys`. With a sign-in only `0xD0`/`0xD1` do, for
//! everybody, because they carry the user ID. The compositor does learn the session key,
//! from `0xD5`; a key opens nothing without the right of init.
use super::*;
use capability_core::{
    Engine, Error, DERIVE, MAX_PROCESSES, PROCESS_KILLED, SESSION_OBSERVE, TRANSFER,
};

pub(super) const SESSION_OF: u64 = 0xd0;
pub(super) const SESSION_QUERY: u64 = 0xd1;
pub(super) const SESSION_OPEN: u64 = 0xd2;
pub(super) const SESSION_SET_STATE: u64 = 0xd3;
pub(super) const SESSION_RETIRE: u64 = 0xd4;
pub(super) const ASSIST_OF: u64 = 0xd5;
const RECORD_BYTES: u64 = 40;

/// Processes ended by session retirement since boot (diagnostic evidence only).
static mut RETIRE_KILLS: u64 = 0;

#[cfg_attr(not(feature = "test-session-principal"), allow(dead_code))]
pub(super) fn retire_kills() -> u64 {
    // SAFETY: Single CPU with IF=0 in the kernel; the only writer is
    // `retire` below under the same serialised syscall path.
    unsafe { ptr::addr_of!(RETIRE_KILLS).read() }
}

/// The issuer record: boot slot and never-reused PID. `None` until the active
/// profile's manifest sets it, once; the PID becomes 0 when the issuer ends.
static mut ISSUER: Option<(usize, u64)> = None;
/// Per slot and call `0xD0..=0xD4`: dispatched calls and `NoSys` answers.
static mut CALLS: [[u32; 5]; MAX] = [[0; 5]; MAX];
static mut NOSYS: [[u32; 5]; MAX] = [[0; 5]; MAX];

// SAFETY (the three statics above): single CPU with IF=0 in the kernel; they
// are written only on the serialised manifest, syscall and poll paths, which
// never run concurrently, and every access is a plain copy.
// Profiles that set no issuer never call the setter or the readers, hence
// their `allow(dead_code)`.
pub(super) fn issuer() -> u64 {
    // SAFETY: See above.
    unsafe { ptr::addr_of!(ISSUER).read() }.map_or(0, |(_, pid)| pid)
}

/// B C1 (#844): set once at manifest time, before any ring-3 instruction; a
/// second set or PID 0 ends the run.
#[allow(dead_code)]
pub(super) fn set_issuer(slot: usize, pid: u64) {
    // SAFETY: See above.
    if unsafe { ptr::addr_of!(ISSUER).read() }.is_some() || pid == 0 {
        serial::fail(b"SESSION_ISSUER_RECORD");
    }
    // SAFETY: See above.
    unsafe { ptr::addr_of_mut!(ISSUER).write(Some((slot, pid))) };
}

/// The issuer ended (or the profile's own teardown): the slot stays recorded,
/// so the record can never be set again.
#[allow(dead_code)]
pub(super) fn clear_issuer() {
    // SAFETY: See above.
    unsafe {
        if let Some((slot, _)) = ptr::addr_of!(ISSUER).read() {
            ptr::addr_of_mut!(ISSUER).write(Some((slot, 0)));
        }
    }
}

/// B I1 and C2: `0xD2`-`0xD4` pass the slot gate only for the live process in
/// the recorded slot, identified by its never-reused PID.
pub(super) fn issuer_slot(state: &State, slot: usize) -> bool {
    // SAFETY: See above.
    unsafe { ptr::addr_of!(ISSUER).read() }.is_some_and(|(issuer_slot, issuer)| {
        slot == issuer_slot
            && issuer != 0
            && state.processes[slot].pid == issuer
            && state.processes[slot].status != Status::Dead
    })
}

fn count(slot: usize, number: u64, rax: i64) {
    let Some(call) = number.checked_sub(0xd0).filter(|call| *call < 5) else {
        return;
    };
    let call = call as usize;
    let nosys = u32::from(rax == Error::NoSys.code());
    // SAFETY: See above.
    unsafe {
        if slot < MAX {
            // Now counted in every profile: saturate, never wrap or panic.
            let calls = &mut (*ptr::addr_of_mut!(CALLS))[slot][call];
            *calls = calls.saturating_add(1);
            let nosys_count = &mut (*ptr::addr_of_mut!(NOSYS))[slot][call];
            *nosys_count = nosys_count.saturating_add(nosys);
        }
    }
}

/// The per-slot counts: dispatched calls and `NoSys` answers.
#[allow(dead_code)]
pub(super) fn calls() -> ([[u32; 5]; MAX], [[u32; 5]; MAX]) {
    // SAFETY: See above.
    unsafe { (ptr::addr_of!(CALLS).read(), ptr::addr_of!(NOSYS).read()) }
}

/// Moves one slot's counts out (kernel-injected calls are kept apart).
#[allow(dead_code)]
pub(super) fn take_calls(slot: usize) -> [[u32; 5]; 2] {
    // SAFETY: See above.
    unsafe {
        let taken = [(*ptr::addr_of!(CALLS))[slot], (*ptr::addr_of!(NOSYS))[slot]];
        (*ptr::addr_of_mut!(CALLS))[slot] = [0; 5];
        (*ptr::addr_of_mut!(NOSYS))[slot] = [0; 5];
        taken
    }
}

#[allow(dead_code)]
pub(super) fn holds(e: &Engine, right: u64, pid: u64) -> bool {
    let mut pids = [0u64; MAX_PROCESSES];
    let (holders, _) = e.right_holders(right, &mut pids);
    pids[..holders].contains(&pid)
}

/// B I2 at every holder check: exactly one `SESSION_ISSUE` node, held by the
/// issuer, without TRANSFER or DERIVE; none once the issuer is gone.
#[allow(dead_code)]
pub(super) fn issue_ok(e: &Engine, issue: (usize, usize), first: u64) -> bool {
    let issuer = issuer();
    if issuer == 0 {
        return issue == (0, 0);
    }
    issue == (1, 1) && first == issuer && !holds(e, DERIVE, issuer) && !holds(e, TRANSFER, issuer)
}

pub(super) fn syscall(state: &mut State, slot: usize, number: u64, args: [u64; 6]) -> (i64, u64) {
    let mut record = [0u64; 5];
    let (rax, rdx) = match call(state, slot, number, args, &mut record) {
        Ok(value) => (0, value),
        Err(error) => (error.code(), 0),
    };
    // Every attempted mutation is checked in this same KERNEL hold, including
    // a switch by another issuer and any engine refusal that changed lifetime.
    #[cfg(feature = "native-sign-in")]
    if matches!(number, SESSION_OPEN | SESSION_SET_STATE | SESSION_RETIRE) {
        super::window_session::preferences::poll(state);
        // Only init moves a session, and a reader never ends inside a call of its own.
        if issuer_slot(state, slot) {
            super::window_session::reader::follow(state);
        }
    }
    count(slot, number, rax);
    #[cfg(feature = "test-window-session-assist")]
    super::window_session::assist_seen(state, slot, number, args, rax, record);
    #[cfg(feature = "test-task-grant-volume-ask")]
    super::system::n7_count(state, slot, number, args, rax);
    #[cfg(any(
        feature = "test-task-grant-volume-session-observe",
        feature = "native-system-nas-probe"
    ))]
    {
        let args = [args[0], args[1]];
        #[cfg(feature = "test-task-grant-volume-session-observe")]
        let serve = super::system::serve_call(state, slot, number, args, rax, record);
        #[cfg(not(feature = "test-task-grant-volume-session-observe"))]
        let serve = false;
        probe_log::push(slot, number, args, rax, record, serve);
    }
    (rax, rdx)
}

/// TEST: what `slot` is told when it asks for `number`, without an effect of a real call.
#[cfg(feature = "test-window-session-sign-in")]
pub(super) fn told(state: &mut State, slot: usize, number: u64, args: [u64; 6]) -> Option<Error> {
    call(state, slot, number, args, &mut [0; 5]).err()
}

/// `record` receives the five record words of a successful `0xD0`/`0xD1`/`0xD5`.
fn call(
    state: &mut State,
    slot: usize,
    number: u64,
    args: [u64; 6],
    record: &mut [u64; 5],
) -> Result<u64, Error> {
    // B I1 (#536): evaluated before any handle lookup and additive to the
    // engine's own SESSION_ISSUE check.
    let issuer = issuer_slot(state, slot);
    // B condition 4 (#536): defence in depth on top of the engine check.
    // P04 box 1: the NAS profile has the same two calls (K1).
    if cfg!(any(
        feature = "native-task-grant-volume",
        feature = "native-system-nas-probe"
    )) && !matches!(number, SESSION_OF | SESSION_QUERY)
        && !issuer
    {
        return Err(Error::NoSys);
    }
    // U04 S3 window leaf (#1309): the compositor holds SESSION_OBSERVE for
    // 0xD5 only; 0xD0/0xD1 would hand it the user ID and session key.
    if cfg!(feature = "test-window-session-assist") && number != ASSIST_OF
        || cfg!(feature = "native-sign-in") && matches!(number, SESSION_OF | SESSION_QUERY)
    {
        return Err(Error::NoSys);
    }
    // ADR item 5: 0xD5 stays under SESSION_OBSERVE only in a profile whose
    // census allows exactly one holder (the window session in the product).
    if number == ASSIST_OF
        && !cfg!(any(
            feature = "test-session-assist",
            feature = "test-window-session-assist",
            feature = "native-sign-in"
        ))
    {
        return Err(Error::NoSys);
    }
    // The lock epoch in which the sign-in began.
    let epoch = usize::from(cfg!(feature = "native-sign-in"));
    let used = match number {
        SESSION_OPEN => 2 + epoch,
        SESSION_SET_STATE if args[2] == 1 => 3 + epoch,
        SESSION_OF | SESSION_QUERY | SESSION_SET_STATE | ASSIST_OF => 3,
        SESSION_RETIRE => 2,
        _ => return Err(Error::NoSys),
    };
    if args[used..].iter().any(|arg| *arg != 0) {
        return Err(Error::Invalid);
    }
    let pid = state.processes[slot].pid;
    // A LOCK between the sign-in and this call wins: the comparison and the opening are
    // one step.
    #[cfg(feature = "native-sign-in")]
    if used == 3 && number == SESSION_OPEN || used == 4 {
        // Nobody else may learn here whether it knows the epoch.
        if !issuer_slot(state, slot) {
            return Err(Error::BadHandle);
        }
        #[cfg(feature = "test-window-session-sign-in")]
        super::window_session::sign_in::lock_in_call(state);
        if !super::window_session::sign_in::may_open(state, args[used - 1]) {
            return Err(Error::Revoked);
        }
    }
    match number {
        SESSION_OF | SESSION_QUERY | ASSIST_OF => {
            // The complete writable output is validated before the engine is
            // read; a refused call writes nothing.
            let copy = m4::plan(state, slot, args[2], RECORD_BYTES, true)?;
            let engine = m4::engine();
            // 0xD0/0xD1 lead with [key, user]; 0xD5 with [mask, key] and
            // never discloses the user ID or any non-ASSIST right.
            let (lead, found) = match number {
                SESSION_OF => {
                    let found = engine.session_of(pid, args[0], args[1])?;
                    ([found.key, found.user], found)
                }
                SESSION_QUERY => {
                    let found = engine.session_query(pid, args[0], args[1])?;
                    ([found.key, found.user], found)
                }
                _ => {
                    // The engine refuses first, so only a valid observer
                    // learns the census result. Native census (ADR item 5,
                    // B): fail closed unless exactly one SESSION_OBSERVE
                    // holder with one node exists.
                    let (mask, found) = engine.assist_of(pid, args[0], args[1])?;
                    let mut holders = [0u64; MAX_PROCESSES];
                    if engine.right_holders(SESSION_OBSERVE, &mut holders) != (1, 1) {
                        return Err(Error::Access);
                    }
                    ([mask, found.key], found)
                }
            };
            *record = [
                lead[0],
                lead[1],
                u64::from(found.state),
                u64::from(found.unlock_epoch),
                u64::from(found.switch_epoch),
            ];
            let mut bytes = [0u8; 320];
            for (index, value) in record.iter().enumerate() {
                bytes[index * 8..index * 8 + 8].copy_from_slice(&value.to_le_bytes());
            }
            m4::write_plan(&copy, &bytes);
            Ok(0)
        }
        // An activation can retire another session whose switch_epoch would
        // overflow (spec 4.1); its processes are ended before returning.
        SESSION_OPEN => {
            let key = m4::engine().session_open(pid, args[0], args[1])?;
            #[cfg(feature = "native-sign-in")]
            super::window_session::sign_in::opened(state);
            #[cfg(feature = "native-sign-in")]
            super::window_session::preferences::opened(state, slot, key);
            reap(state);
            Ok(key)
        }
        SESSION_SET_STATE => {
            let next = u8::try_from(args[2]).map_err(|_| Error::Invalid)?;
            let epoch = m4::engine().session_set_state(pid, args[0], args[1], next)?;
            #[cfg(feature = "native-sign-in")]
            if next == 1 {
                super::window_session::sign_in::opened(state);
                super::window_session::preferences::opened(state, slot, args[1]);
            } else {
                super::window_session::sign_in::closed();
            }
            reap(state);
            Ok(u64::from(epoch))
        }
        _ => {
            let count = m4::engine().session_retire(pid, args[0], args[1])?;
            #[cfg(feature = "native-sign-in")]
            super::window_session::sign_in::closed();
            reap(state);
            Ok(count as u64)
        }
    }
}

/// Retirement step 2: ends every live process bound to a retiring session
/// (after `session_retire`, or after the issuer's own exit) through the full
/// non-SMP termination path. Each teardown passes `Engine::exit`, which
/// completes step 3 after the last one.
pub(super) fn reap(state: &mut State) {
    loop {
        let mut bound = [0u64; MAX_PROCESSES];
        let count = m4::engine().session_orphans(&mut bound);
        if count == 0 {
            return;
        }
        for target_pid in &bound[..count] {
            let Some(target) = state.processes[..state.amount]
                .iter()
                .position(|process| process.pid == *target_pid && process.status != Status::Dead)
            else {
                // The engine and the scheduler disagree about a live process:
                // fail closed instead of leaving a bound process running.
                panic!("session member without a live kernel process");
            };
            // A spawner's `Process` object, if any, records the kill.
            m4::engine().process_died(*target_pid, PROCESS_KILLED, 0);
            state.processes[target].status = Status::Dying;
            state.cleanup(target);
            // SAFETY: Single CPU, IF=0; see `retire_kills`.
            unsafe { *ptr::addr_of_mut!(RETIRE_KILLS) += 1 };
        }
    }
}

/// Manifest-only (`native-task-grant-volume`, `native-system-nas-probe`): gives
/// the process in `slot` a `SESSION_OBSERVE` handle and writes it to `offset`
/// in its own DATA page. The NAS probe grants one holder; the task-grant ask
/// profiles grant two (BROKER and DIALOG).
#[cfg(any(
    feature = "native-task-grant-volume",
    feature = "native-system-nas-probe"
))]
pub(super) fn grant_observe(state: &mut State, slot: usize, offset: u64) -> Result<u64, Error> {
    let handle = m4::engine().create_session_observe(state.processes[slot].pid)?;
    write_word(state.processes[slot].physical(DATA + offset), handle);
    Ok(handle)
}

// The probe log's `static mut` SAFETY rests on one CPU (K note 2 on #815).
#[cfg(all(
    feature = "native-smp",
    any(
        feature = "test-task-grant-volume-session-observe",
        feature = "native-system-nas-probe"
    )
))]
compile_error!("probe_log assumes a single CPU and excludes native-smp");

/// Kernel evidence for `volume-session-observe`: the first dispatched session
/// calls, as the kernel answered them. The verdict never rests on what ring 3
/// reports about its own calls.
#[cfg(any(
    feature = "test-task-grant-volume-session-observe",
    feature = "native-system-nas-probe"
))]
pub(super) mod probe_log {
    use core::ptr;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(in super::super) struct Call {
        pub slot: usize,
        pub number: u64,
        pub args: [u64; 2],
        pub rax: i64,
        pub record: [u64; 5],
    }
    const EMPTY: Call = Call {
        slot: usize::MAX,
        number: 0,
        args: [0; 2],
        rax: 0,
        record: [0; 5],
    };
    const CAPACITY: usize = 8;
    static mut LOG: [Call; CAPACITY] = [EMPTY; CAPACITY];
    /// Every dispatched call, also those past `CAPACITY`.
    static mut TOTAL: usize = 0;
    /// A03 slice 1 (#536, issuecomment-7384209504): dispatched calls the case
    /// classified as the broker's `serve` session calls with the exact record.
    static mut SERVE_OK: usize = 0;
    /// P04 box 1 (B5) and box 2 (K c7386214864, B n2): once the manifest names
    /// the bounded set of permitted query targets, every call that is not
    /// `session_of` on one of them is FOREIGN, counted per calling slot and
    /// also past `CAPACITY`. No target: nothing is counted.
    const TARGETS: usize = 2;
    const SLOTS: usize = 8;
    static mut TARGET: [u64; TARGETS] = [0; TARGETS];
    static mut FOREIGN: usize = 0;
    static mut FOREIGN_BY_SLOT: [usize; SLOTS] = [0; SLOTS];
    /// Per target, also past `CAPACITY`: `session_of` calls on it, and the
    /// first one's `rax` and record head (key, user, state).
    static mut HITS: [usize; TARGETS] = [0; TARGETS];
    static mut FIRST: [Option<(i64, [u64; 3])>; TARGETS] = [None; TARGETS];

    #[cfg_attr(not(feature = "native-system-nas-probe"), allow(dead_code))]
    pub(in super::super) fn watch(targets: &[u64]) {
        assert!(targets.len() <= TARGETS && targets.iter().all(|t| *t != 0));
        // SAFETY: See `push`; the manifest runs before any ring-3 instruction.
        let target = unsafe { &mut *ptr::addr_of_mut!(TARGET) };
        target[..targets.len()].copy_from_slice(targets);
    }

    /// FOREIGN calls over all slots.
    #[cfg_attr(not(feature = "native-system-nas-probe"), allow(dead_code))]
    pub(in super::super) fn foreign() -> usize {
        // SAFETY: See `push`.
        unsafe { *ptr::addr_of!(FOREIGN) }
    }

    /// FOREIGN calls made by one slot.
    #[cfg_attr(not(feature = "native-system-nas-probe"), allow(dead_code))]
    pub(in super::super) fn foreign_of(slot: usize) -> usize {
        // SAFETY: See `push`.
        unsafe { (*ptr::addr_of!(FOREIGN_BY_SLOT))[slot] }
    }

    /// `session_of` calls on `watch`'s target `index`, and the first one.
    #[cfg_attr(not(feature = "native-system-nas-probe"), allow(dead_code))]
    pub(in super::super) fn hits(index: usize) -> (usize, Option<(i64, [u64; 3])>) {
        // SAFETY: See `push`.
        unsafe {
            (
                (*ptr::addr_of!(HITS))[index],
                (*ptr::addr_of!(FIRST))[index],
            )
        }
    }

    pub(super) fn push(
        slot: usize,
        number: u64,
        args: [u64; 2],
        rax: i64,
        record: [u64; 5],
        serve: bool,
    ) {
        // SAFETY: Single CPU with IF=0 in the kernel; the only writer is this
        // function on the serialised syscall path, and readers run in `poll`
        // on the same CPU, never concurrently.
        unsafe {
            let total = *ptr::addr_of!(TOTAL);
            if let Some(entry) = (*ptr::addr_of_mut!(LOG)).get_mut(total) {
                *entry = Call {
                    slot,
                    number,
                    args,
                    rax,
                    record,
                };
            }
            *ptr::addr_of_mut!(TOTAL) = total.saturating_add(1);
            if serve {
                let serve_ok = *ptr::addr_of!(SERVE_OK);
                *ptr::addr_of_mut!(SERVE_OK) = serve_ok.saturating_add(1);
            }
            let targets = *ptr::addr_of!(TARGET);
            if targets[0] != 0 {
                let hit = targets.iter().position(|t| *t != 0 && *t == args[1]);
                match hit.filter(|_| number == super::SESSION_OF) {
                    Some(index) => {
                        let hits = &mut (*ptr::addr_of_mut!(HITS))[index];
                        *hits = hits.saturating_add(1);
                        let mut head = [0; 3];
                        head.copy_from_slice(&record[..3]);
                        (*ptr::addr_of_mut!(FIRST))[index].get_or_insert((rax, head));
                    }
                    None => {
                        *ptr::addr_of_mut!(FOREIGN) = (*ptr::addr_of!(FOREIGN)).saturating_add(1);
                        // A slot past SLOTS still counts in the total above.
                        if let Some(count) = (*ptr::addr_of_mut!(FOREIGN_BY_SLOT)).get_mut(slot) {
                            *count = count.saturating_add(1);
                        }
                    }
                }
            }
        }
    }

    #[cfg_attr(
        not(feature = "test-task-grant-volume-session-observe"),
        allow(dead_code)
    )]
    pub(in super::super) fn serve_ok() -> usize {
        // SAFETY: See `push`; a plain copy.
        unsafe { *ptr::addr_of!(SERVE_OK) }
    }

    /// The calls one slot made, in order, and the total over all slots.
    pub(in super::super) fn of(slot: usize) -> ([Call; CAPACITY], usize, usize) {
        // SAFETY: See `push`; copies out, so no reference outlives the call.
        let (log, total) = unsafe { (*ptr::addr_of!(LOG), *ptr::addr_of!(TOTAL)) };
        let mut mine = [EMPTY; CAPACITY];
        let mut count = 0;
        for call in log.iter().filter(|call| call.slot == slot) {
            mine[count] = *call;
            count += 1;
        }
        (mine, count, total)
    }
}
