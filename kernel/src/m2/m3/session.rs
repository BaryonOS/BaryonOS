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
//! Under `test-task-grant-volume-ks` only (B I1, #536), the process boot
//! placed in the TEST service slot also passes that gate for `0xD2`–`0xD4`;
//! every other slot still gets `NoSys`, counted per slot by the kernel.
use super::*;
use capability_core::{Error, MAX_PROCESSES, PROCESS_KILLED};

pub(super) const SESSION_OF: u64 = 0xd0;
pub(super) const SESSION_QUERY: u64 = 0xd1;
pub(super) const SESSION_OPEN: u64 = 0xd2;
pub(super) const SESSION_SET_STATE: u64 = 0xd3;
pub(super) const SESSION_RETIRE: u64 = 0xd4;
const RECORD_BYTES: u64 = 40;

/// Processes ended by session retirement since boot (diagnostic evidence only).
static mut RETIRE_KILLS: u64 = 0;

#[cfg_attr(not(feature = "test-session-principal"), allow(dead_code))]
pub(super) fn retire_kills() -> u64 {
    // SAFETY: Single CPU with IF=0 in the kernel; the only writer is
    // `retire` below under the same serialised syscall path.
    unsafe { ptr::addr_of!(RETIRE_KILLS).read() }
}

pub(super) fn syscall(state: &mut State, slot: usize, number: u64, args: [u64; 6]) -> (i64, u64) {
    let mut record = [0u64; 5];
    let (rax, rdx) = match call(state, slot, number, args, &mut record) {
        Ok(value) => (0, value),
        Err(error) => (error.code(), 0),
    };
    #[cfg(feature = "test-task-grant-volume-ks")]
    super::system::ks::count(slot, number, rax);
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

/// `record` receives the five record words of a successful `0xD0`/`0xD1`.
fn call(
    state: &mut State,
    slot: usize,
    number: u64,
    args: [u64; 6],
    record: &mut [u64; 5],
) -> Result<u64, Error> {
    // B I1 (#536): evaluated before any handle lookup and additive to the
    // engine's own SESSION_ISSUE check.
    #[cfg(feature = "test-task-grant-volume-ks")]
    let issuer = super::system::ks::issuer_slot(state, slot);
    #[cfg(not(feature = "test-task-grant-volume-ks"))]
    let issuer = false;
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
    let used = match number {
        SESSION_OF | SESSION_QUERY | SESSION_SET_STATE => 3,
        SESSION_OPEN | SESSION_RETIRE => 2,
        _ => return Err(Error::NoSys),
    };
    if args[used..].iter().any(|arg| *arg != 0) {
        return Err(Error::Invalid);
    }
    let pid = state.processes[slot].pid;
    match number {
        SESSION_OF | SESSION_QUERY => {
            // The complete writable output is validated before the engine is
            // read; a refused call writes nothing.
            let copy = m4::plan(state, slot, args[2], RECORD_BYTES, true)?;
            let engine = m4::engine();
            let found = if number == SESSION_OF {
                engine.session_of(pid, args[0], args[1])?
            } else {
                engine.session_query(pid, args[0], args[1])?
            };
            *record = [
                found.key,
                found.user,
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
            reap(state);
            Ok(key)
        }
        SESSION_SET_STATE => {
            let next = u8::try_from(args[2]).map_err(|_| Error::Invalid)?;
            let epoch = m4::engine().session_set_state(pid, args[0], args[1], next)?;
            reap(state);
            Ok(u64::from(epoch))
        }
        _ => {
            let count = m4::engine().session_retire(pid, args[0], args[1])?;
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
