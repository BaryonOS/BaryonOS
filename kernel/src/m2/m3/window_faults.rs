//! TEST leaf (`test-window-session-net-recovery`, ADR-SERVICE-RECOVERY-20261222):
//! ends or hangs ring-3 processes of the product net profile at a chosen tick.
//!
//! The host chooses the faults per start through the fw_cfg item
//! `opt/baryonos/fault`: one to four times "SLOT KIND TICK COUNT" in decimal, with
//! ";" between them. KIND is 0 for an exit, 1 for an invalid instruction, 2 for
//! a loop that never answers and 3 for a network device that stops while the
//! process runs. KIND 4, 5 and 6 are the first three again, but wait after TICK
//! until the process has a random-data request pending. KIND 7 is a loop of one
//! second, after which the process goes on where it was. COUNT is how many
//! successive processes in that slot get the fault, at least one; a process gets
//! one fault at most. Equal ticks give failures at the same time. Without the item
//! no fault happens, and only a virtual machine has it. The item outlives a reset,
//! so after an automatic restart the same fault comes again at the same tick.
//!
//! No code page is written (W^X holds): the saved instruction pointer moves to a
//! fitting instruction that the process already contains. `RECOVERY:PLAN:` names
//! the slot of each fault that was read, `RECOVERY:T0:` the slot whose pointer has
//! just moved. The process runs that instruction at its next turn, so a measured
//! time holds the wait for that turn. The later points are lines of the product.
use super::*;
use core::arch::asm;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

#[cfg(any(
    feature = "native-window-session-apps",
    feature = "native-window-session-probe",
    feature = "native-smp"
))]
compile_error!("test-window-session-net-recovery is a TEST profile of its own");

const SELECT: u16 = 0x510;
const NAME: &[u8] = b"opt/baryonos/fault";
/// CF, PF, ZF, SF and OF: every even condition holds except "less" (0x7c).
const ALL_CONDITIONS: u64 = 0x8c5;

static LOADED: AtomicBool = AtomicBool::new(false);
/// Slot, kind, tick, processes left and the last process that got the fault.
static PLANS: [[AtomicU64; 5]; 4] = [const { [const { AtomicU64::new(0) }; 5] }; 4];

/// Process, end tick, instruction pointer and flags of a loop that ends (KIND 7).
static HELD: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// Next byte of the selected fw_cfg item; zero after its end.
fn byte() -> u8 {
    let value: u8;
    // SAFETY: Reading the fw_cfg data port has no effect outside that device.
    // Without the device the port reads as ones. IF=0 on the only CPU.
    unsafe {
        asm!("in al, dx", in("dx") SELECT + 1, out("al") value, options(nomem, nostack, preserves_flags));
    }
    value
}
fn bytes<const N: usize>() -> [u8; N] {
    core::array::from_fn(|_| byte())
}
/// The signature can only be read after a first write to the port. A TEST image
/// runs on a virtual machine only.
fn select(key: u16) {
    crate::m2::power::out16(SELECT, key);
}

fn load() {
    select(0);
    if bytes() != *b"QEMU" {
        return;
    }
    select(0x19);
    let count = u32::from_be_bytes(bytes());
    let found = (0..count.min(256)).find_map(|_| {
        let size = u32::from_be_bytes(bytes());
        let key = u16::from_be_bytes(bytes());
        let _: [u8; 2] = bytes();
        let name: [u8; 56] = bytes();
        (name.starts_with(NAME) && name[NAME.len()] == 0).then_some((size, key))
    });
    let Some((size, key)) = found else { return };
    select(key);
    let text: [u8; 128] = bytes();
    let text = text
        .get(..size as usize)
        .unwrap_or_else(|| fail(b"FAULT_PLAN"));
    let mut cells = PLANS.iter();
    for part in text.split(|b| *b == b';') {
        let plan = parse(part)
            .filter(|[slot, kind, _, count]| *slot < SLOTS as u64 && *kind <= 7 && *count > 0);
        let (Some(plan), Some(cell)) = (plan, cells.next()) else {
            fail(b"FAULT_PLAN")
        };
        print_number(b"RECOVERY:PLAN:", plan[0]);
        for (cell, value) in cell.iter().zip(plan) {
            cell.store(value, Relaxed);
        }
    }
}

fn parse(text: &[u8]) -> Option<[u64; 4]> {
    let mut fields = text
        .split(|b| *b == b' ')
        .map(|f| core::str::from_utf8(f).ok()?.parse().ok());
    let plan = [
        fields.next()??,
        fields.next()??,
        fields.next()??,
        fields.next()??,
    ];
    fields.next().is_none().then_some(plan)
}

/// Address of the first instruction pair in the process that `fits`.
fn find(s: &State, slot: usize, fits: fn(u8, u8) -> bool) -> Option<(u64, u8)> {
    s.processes[slot]
        .mappings()
        .iter()
        .filter(|m| m.executable)
        .find_map(|m| {
            paging::physical_read(m.pa, |page| {
                // SAFETY: `page` maps this process's whole code page for the
                // length of this call, and both offsets stay inside it.
                let at = |i: usize| unsafe { page.add(i).read() };
                (0..PAGE as usize - 1)
                    .find(|&i| fits(at(i), at(i + 1)))
                    .map(|i| (m.va + i as u64, at(i)))
            })
        })
}

pub(super) fn poll(s: &mut State) {
    if !LOADED.swap(true, Relaxed) {
        load();
    }
    for plan in &PLANS {
        inject(s, plan);
    }
    let [pid, end, address, flags] = [0, 1, 2, 3].map(|i| HELD[i].load(Relaxed));
    let held = |p: &&mut Process| p.pid == pid && p.status == Status::Ready;
    if pid != 0 && s.ticks >= end {
        if let Some(process) = s.processes.iter_mut().find(held) {
            (process.context[17], process.context[19]) = (address, flags);
            HELD[0].store(0, Relaxed);
        }
    }
}

fn inject(s: &mut State, plan: &[AtomicU64; 5]) {
    let [slot, kind, tick, left] = [0, 1, 2, 3].map(|i| plan[i].load(Relaxed));
    let slot = slot as usize;
    // Only a Ready process has a saved context that its next dispatch uses.
    if left == 0
        || s.ticks < tick
        || s.processes[slot].status != Status::Ready
        // One process gets one fault, also with two plans for its slot.
        || PLANS.iter().any(|p| p[4].load(Relaxed) == s.processes[slot].pid)
        || (4..7).contains(&kind) && !keyring::entropy_pending(s.processes[slot].pid)
    {
        return;
    }
    if kind == 3 {
        plan[4].store(s.processes[slot].pid, Relaxed);
        plan[3].store(left - 1, Relaxed);
        print_number(b"RECOVERY:T0:", slot as u64);
        return network::fail_device(s.ticks);
    }
    let ends = kind == 7;
    let kind = if ends { 2 } else { kind & 3 };
    let target = match kind {
        0 => find(s, slot, |a, b| (a, b) == (0xcd, 0x80)),
        1 => find(s, slot, |a, b| (a, b) == (0x0f, 0x0b)),
        // A short jump to itself; a conditional one with flags that keep it taken.
        _ => find(s, slot, |a, b| {
            b == 0xfe && (a == 0xeb || (0x70..=0x7f).contains(&a) && a != 0x7c)
        }),
    };
    // A build without the instruction must stop the test, not skip the fault.
    let (address, opcode) = target.unwrap_or_else(|| fail(b"FAULT_INSTRUCTION"));
    plan[4].store(s.processes[slot].pid, Relaxed);
    plan[3].store(left - 1, Relaxed);
    print_number(b"RECOVERY:T0:", slot as u64);
    if ends {
        let context = &s.processes[slot].context;
        let held = [
            s.processes[slot].pid,
            s.ticks + 100,
            context[17],
            context[19],
        ];
        for (cell, value) in HELD.iter().zip(held) {
            cell.store(value, Relaxed);
        }
    }
    let context = &mut s.processes[slot].context;
    context[17] = address;
    match kind {
        0 => {
            // exit(1): the call number and its six arguments, of which the rest is zero.
            for i in [9, 12, 5, 7, 6] {
                context[i] = 0;
            }
            (context[14], context[8]) = (2, 1);
        }
        1 => {}
        _ => context[19] = 0x202 | if opcode & 1 == 0 { ALL_CONDITIONS } else { 0 },
    }
}
