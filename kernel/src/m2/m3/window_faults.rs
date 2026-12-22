//! TEST leaf (`test-window-session-net-recovery`, ADR-SERVICE-RECOVERY-20261222):
//! ends or hangs ring-3 processes of the product net profile at a chosen tick.
//!
//! The host chooses the faults per start through the fw_cfg item
//! `opt/baryonos/fault`: one to four times "SLOT KIND TICK COUNT" in decimal, with
//! ";" between them. KIND is 0 for an exit, 1 for an invalid instruction, 2 for
//! a loop that never answers and 3 for a network device that stops while the
//! process runs. COUNT is how many successive processes in that slot
//! get the fault. Equal ticks give failures at the same time. Without the item
//! no fault happens, and only a virtual machine has it. The item outlives a reset,
//! so after an automatic restart the same fault comes again at the same tick.
//!
//! No code page is written (W^X holds): the saved instruction pointer moves to a
//! fitting instruction that the process already contains. `RECOVERY:T0:` is
//! printed directly before that. The later points are lines of the product itself.
//!
//! `RECOVERY:SILENT:slot:ticks` records how much processor time a process used
//! since it last called the kernel. It only records; nothing acts on it.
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
/// Per slot: processor time at the last kernel call, and the longest time without one.
static CALLED: [AtomicU64; SLOTS] = [const { AtomicU64::new(0) }; SLOTS];
static SILENT: [AtomicU64; SLOTS] = [const { AtomicU64::new(0) }; SLOTS];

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
        let plan = parse(part).filter(|[slot, kind, ..]| *slot < SLOTS as u64 && *kind <= 3);
        let (Some(plan), Some(cell)) = (plan, cells.next()) else {
            fail(b"FAULT_PLAN")
        };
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

/// Prints only when a process reaches a next step, so that a hang does not flood the log.
fn record_silence(s: &State) {
    for (slot, p) in s.processes[..SLOTS].iter().enumerate() {
        let called = CALLED[slot].load(Relaxed);
        // Vector 128 is a kernel call; a lower count means a new process in this slot.
        if p.context[15] == 128 || p.cpu_ticks < called || p.status == Status::Dead {
            CALLED[slot].store(p.cpu_ticks, Relaxed);
            continue;
        }
        let silent = p.cpu_ticks - called;
        if silent <= SILENT[slot].load(Relaxed) {
            continue;
        }
        SILENT[slot].store(silent, Relaxed);
        if [1, 2, 3, 5, 10, 20, 50, 100, 200, 500, 1000].contains(&silent) {
            let mut line = serial::Line::new();
            line.push(b"RECOVERY:SILENT:")
                .decimal(slot as u64)
                .push(b":")
                .decimal(silent)
                .push(b"\n");
            serial::write(line.as_bytes());
        }
    }
}

pub(super) fn poll(s: &mut State) {
    if !LOADED.swap(true, Relaxed) {
        load();
    }
    record_silence(s);
    for plan in &PLANS {
        inject(s, plan);
    }
}

fn inject(s: &mut State, plan: &[AtomicU64; 5]) {
    let [slot, kind, tick, left, last_pid] = [0, 1, 2, 3, 4].map(|i| plan[i].load(Relaxed));
    let slot = slot as usize;
    // Only a Ready process has a saved context that its next dispatch uses.
    if left == 0
        || s.ticks < tick
        || s.processes[slot].status != Status::Ready
        || s.processes[slot].pid == last_pid
    {
        return;
    }
    if kind == 3 {
        plan[4].store(s.processes[slot].pid, Relaxed);
        plan[3].store(left - 1, Relaxed);
        print_number(b"RECOVERY:T0:", slot as u64);
        return network::fail_device(s.ticks);
    }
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
