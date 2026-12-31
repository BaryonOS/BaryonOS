//! Call 0x96: packets of 64 bytes between one security key and one process. The kernel never
//! reads them. Only the process that [`launched`] names has the call, and it cannot pass it on.
//!
//! OPEN(0, after): the number of the first key above `after`, or -8. SEND(1, key, pointer, 64)
//! and RECEIVE(2, key, pointer, 64): -8 when it cannot be done yet, -14 when the key left.
//! CLOSE(3, key). A number never returns. The driver takes at most one packet each way between
//! two ticks, so a key cannot slow the keyboard down.
use super::*;
use nieuw_os_usb_core::boot_session::Lifetime;

const PACKET: usize = 64;
const DENIED: i64 = -5;
const AGAIN: i64 = -8;
const INVALID: i64 = -1;
const GONE: i64 = -14;

struct Owner {
    pid: u64,
    key: Option<Lifetime>,
}
static mut OWNER: Owner = Owner { pid: 0, key: None };

fn owner() -> &'static mut Owner {
    // SAFETY: KERNEL held, IF=0, one processor. No borrow outlives the function that took it.
    unsafe { &mut *ptr::addr_of_mut!(OWNER) }
}

fn close() {
    if let (Some(key), Some(keys)) = (owner().key.take(), crate::m2::xhci::keys()) {
        keys.key_forget(key);
    }
}

/// The key service starts. The last one lost the call when it ended.
pub(super) fn launched(pid: u64) {
    close();
    owner().pid = pid;
}

pub(super) fn detach(pid: u64) {
    if owner().pid == pid {
        launched(0);
    }
}

pub(super) fn call(s: &State, slot: usize, a: [u64; 6]) -> Result<u64, i64> {
    let pid = s.processes[slot].pid;
    if pid == 0 || owner().pid != pid {
        return Err(DENIED);
    }
    let [op, number, pointer, length, rest @ ..] = a;
    let copies = matches!(op, 1 | 2);
    if op > 3 || rest != [0; 2] || length != if copies { PACKET as u64 } else { 0 } {
        return Err(INVALID);
    }
    if !copies && pointer != 0 {
        return Err(INVALID);
    }
    if op == 0 {
        if owner().key.is_some() {
            return Err(INVALID);
        }
        let key = crate::m2::xhci::keys()
            .and_then(|keys| keys.key_after(number))
            .ok_or(AGAIN)?;
        owner().key = Some(key);
        serial::write(b"USB:KEY\n");
        return Ok(key.generation);
    }
    let key = owner().key.filter(|key| key.generation == number);
    let key = key.ok_or(GONE)?;
    if op == 3 {
        close();
        return Ok(0);
    }
    // The whole range is checked before the driver does anything.
    let plan = m4::plan(s, slot, pointer, length, op == 2).map_err(|_| -3)?;
    let keys = crate::m2::xhci::keys().ok_or(GONE)?;
    let mut packet = [0; PACKET];
    if op == 1 {
        m4::read_plan_into(&plan, &mut packet);
        return match keys.key_send(key, &packet) {
            Ok(true) => Ok(length),
            Ok(false) => Err(AGAIN),
            Err(_) => Err(GONE),
        };
    }
    packet = keys.key_receive(key).map_err(|_| GONE)?.ok_or(AGAIN)?;
    m4::write_plan(&plan, &packet);
    Ok(length)
}
