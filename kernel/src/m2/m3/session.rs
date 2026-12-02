//! A03 session principal syscalls `0xD0`–`0xD4` (GOLF K-KERNEL K1c;
//! docs/implementation/A03-SESSION-KERNEL-FIXTURE.md). Authority lives in
//! `capability_core`; this layer only validates arguments, copies the fixed
//! 40-byte record out and ends the processes a retirement names.
//!
//! Single-CPU only: `reap` ends every process bound to a retiring session
//! synchronously through the non-SMP termination path (as `reap_orphans`
//! does), so the engine completes retirement step 3 before `session_retire`
//! returns. The SMP path (asynchronous step 3) is not built.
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

pub(super) fn retire_kills() -> u64 {
    // SAFETY: Single CPU with IF=0 in the kernel; the only writer is
    // `retire` below under the same serialised syscall path.
    unsafe { ptr::addr_of!(RETIRE_KILLS).read() }
}

pub(super) fn syscall(state: &mut State, slot: usize, number: u64, args: [u64; 6]) -> (i64, u64) {
    match call(state, slot, number, args) {
        Ok(value) => (0, value),
        Err(error) => (error.code(), 0),
    }
}

fn call(state: &mut State, slot: usize, number: u64, args: [u64; 6]) -> Result<u64, Error> {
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
            let record = if number == SESSION_OF {
                engine.session_of(pid, args[0], args[1])?
            } else {
                engine.session_query(pid, args[0], args[1])?
            };
            let mut bytes = [0u8; 320];
            for (index, value) in [
                record.key,
                record.user,
                u64::from(record.state),
                u64::from(record.unlock_epoch),
                u64::from(record.switch_epoch),
            ]
            .into_iter()
            .enumerate()
            {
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
