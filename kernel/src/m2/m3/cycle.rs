//! FR-R02 diagnostic cycle events, TEST feature `diag-cycle-memory` (#749:
//! conditions issuecomment-7378882901, lines issuecomment-7382790798). The
//! profile designates its step-(1) image and step-(4) client at compile time
//! and calls `begin` and `end`; nothing here reads a ring-3 word. Every call
//! holds KERNEL on a single CPU (the m3.rs guard refuses SMP). No syscall,
//! right, IPC tag or object type.
use super::*;
use kernel_core::cycle::Latch;

/// Only reached while holding `lock::KERNEL`.
static mut LATCH: Latch = Latch::new();

fn latch() -> &'static mut Latch {
    // SAFETY: KERNEL held, IF=0, single CPU; every borrow ends inside the call.
    unsafe { &mut *ptr::addr_of_mut!(LATCH) }
}

fn fail(reason: &[u8]) -> ! {
    serial::write(b"CYCLE:FAIL:");
    serial::write(reason);
    serial::write(b"\n");
    serial::exit(0x11)
}

/// A designated step-(1) launch, after every authority and capacity check and
/// before `spawn_process_from`; a relaunch inside the cycle prints nothing.
pub fn begin() {
    match latch().begin() {
        Ok(Some(index)) => print_number(b"CYCLE:BEGIN:", index),
        Ok(None) => {}
        Err(_) => fail(b"COUNTER_OVERFLOW"),
    }
}

/// The kernel-observed exit of the designated step-(4) client, before its
/// engine record dies and before cleanup (it is still counted). `role` gives
/// the launch image the profile recorded at each slot's spawn.
pub fn end(s: &State, role: impl Fn(usize) -> u64) {
    let Ok(index) = latch().end() else {
        serial::write(b"CYCLE:ORDER_FAULT\n");
        return;
    };
    let index = padded(index);
    let free = s.free_count();
    let Some(used) = s.free_baseline.checked_sub(free) else {
        fail(b"BASELINE");
    };
    let mut line = serial::Line::new();
    line.push(b"MEM:CYCLE:")
        .push(&index)
        .push(b":FREE=")
        .decimal(free as u64)
        .push(b":BASE=")
        .decimal(s.free_baseline as u64)
        .push(b":USED=")
        .decimal(used as u64)
        .push(b"\n");
    serial::write(line.as_bytes());
    for (slot, process) in s.processes[..s.amount].iter().enumerate() {
        if process.status == Status::Dead {
            continue;
        }
        let Some(paging) = process.paging.as_ref() else {
            fail(b"MISSING_ADDRESS_SPACE");
        };
        let mut line = serial::Line::new();
        line.push(b"MEM:PROC:")
            .push(&index)
            .push(b":")
            .decimal(slot as u64)
            .push(b":ROLE=")
            .decimal(role(slot))
            .push(b":COMMITTED=")
            .decimal(process.count as u64)
            .push(b":KERNEL=")
            .decimal(process.kernel_frames.len() as u64)
            .push(b":TABLES=")
            .decimal(paging.owned_table_count() as u64)
            .push(b"\n");
        serial::write(line.as_bytes());
    }
}

/// The cycle index in the 20-digit form of `CYCLE:BEGIN`.
fn padded(mut value: u64) -> [u8; 20] {
    let mut digits = [b'0'; 20];
    for digit in digits.iter_mut().rev() {
        *digit = b'0' + (value % 10) as u8;
        value /= 10;
    }
    digits
}
