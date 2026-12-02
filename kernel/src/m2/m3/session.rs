//! A03 session principal syscalls `0xB0`–`0xB4` (GOLF K-KERNEL K1c;
//! docs/implementation/A03-SESSION-KERNEL-FIXTURE.md). Authority lives in
//! `capability_core`; this layer only validates arguments, copies the fixed
//! 32-byte record out and ends the processes a retirement names.
//!
//! Single-CPU only: `session_retire` ends every bound process synchronously
//! through the non-SMP kill path, so the engine completes retirement step 3
//! before the call returns. The SMP path (asynchronous step 3) is not built.
use super::*;
use capability_core::{Error, MAX_PROCESSES, PROCESS_KILLED};

pub(super) const SESSION_OF: u64 = 0xb0;
pub(super) const SESSION_QUERY: u64 = 0xb1;
pub(super) const SESSION_OPEN: u64 = 0xb2;
pub(super) const SESSION_SET_STATE: u64 = 0xb3;
pub(super) const SESSION_RETIRE: u64 = 0xb4;
const RECORD_BYTES: u64 = 32;

/// Processes ended by `session_retire` since boot (diagnostic evidence only).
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
            ]
            .into_iter()
            .enumerate()
            {
                bytes[index * 8..index * 8 + 8].copy_from_slice(&value.to_le_bytes());
            }
            m4::write_plan(&copy, &bytes);
            Ok(0)
        }
        SESSION_OPEN => m4::engine().session_open(pid, args[0], args[1]),
        SESSION_SET_STATE => {
            let next = u8::try_from(args[2]).map_err(|_| Error::Invalid)?;
            m4::engine()
                .session_set_state(pid, args[0], args[1], next)
                .map(u64::from)
        }
        _ => retire(state, pid, args[0], args[1]),
    }
}

/// Retirement steps 1 and 2 in the engine, then the synchronous non-SMP kill
/// of every bound process. Each teardown passes `Engine::exit`, which
/// completes step 3 after the last one.
fn retire(state: &mut State, pid: u64, issue: u64, key: u64) -> Result<u64, Error> {
    let mut bound = [0u64; MAX_PROCESSES];
    let count = m4::engine().session_retire(pid, issue, key, &mut bound)?;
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
    Ok(count as u64)
}
