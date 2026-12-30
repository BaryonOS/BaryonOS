//! TEST only: the processes that handle passwords and keys leave nothing on their stacks.
//!
//! Each of them erases the unused part of its stack at the end of a turn
//! (`native::erase_stack` in the SDK runtime): what earlier calls used is then all ones, and
//! what was never used is still zero. Anything else below its stack pointer, while it waits
//! for its next turn, is what a call left behind, and stops the machine.
use super::*;

#[cfg(feature = "test-window-session-sign-in")]
const SLOTS: [usize; 2] = [AUTH_SLOT, COMP];
#[cfg(not(feature = "test-window-session-sign-in"))]
const SLOTS: [usize; 1] = [KEY];
/// The word that is 1 while a process waits between two turns, not in the middle of one.
const BETWEEN: u64 = 976;
/// In ticks, a tenth of a second.
const PERIOD: u64 = 10;
/// For the calls between the erasure and the wait.
const MARGIN: u64 = 1024;

#[derive(Clone, Copy)]
struct Seen {
    tick: u64,
    /// The runner knows that this process was checked after it had used its stack.
    told: bool,
}
static mut SEEN: [Seen; SLOTS.len()] = [Seen {
    tick: 0,
    told: false,
}; SLOTS.len()];

/// Each process at most once in `PERIOD`: more often slows a guest without KVM down too much.
pub(super) fn poll(s: &State) {
    // SAFETY: KERNEL held, IF=0, nonreentrant; no borrow survives this function.
    let all = unsafe { &mut *ptr::addr_of_mut!(SEEN) };
    for (slot, seen) in SLOTS.into_iter().zip(all) {
        let resting = matches!(s.processes[slot].status, Status::Waiting | Status::Ready);
        if resting && word(s, slot, BETWEEN) == 1 && s.ticks - seen.tick >= PERIOD {
            seen.tick = s.ticks;
            check(s, slot, seen);
        }
    }
}

fn check(s: &State, slot: usize, seen: &mut Seen) {
    let p = &s.processes[slot];
    let end = p.context[20] - MARGIN;
    let (mut left, mut erased) = (0, 0);
    // The place of each page is looked up once.
    let words = (STACK..STACK_END).step_by(PAGE as usize).flat_map(|page| {
        let at = p.physical(page);
        (0..PAGE)
            .step_by(8)
            .map(move |offset| (page + offset, read_word(at + offset)))
    });
    for (_, value) in words.clone().filter(|(va, _)| *va < end) {
        match value {
            0 => {}
            u64::MAX => erased += 1,
            _ => left += 1,
        }
    }
    if left != 0 {
        super::print_number(b"WINDOW:STACK_LEFT:SLOT:", slot as u64);
        super::print_number(b"WINDOW:STACK_LEFT:WORDS:", left);
        require(false, b"STACK_LEFT");
    }
    // Its secret has one place, which also LOCK erases.
    #[cfg(feature = "test-window-session-key-gates")]
    {
        const PART: u64 = u64::from_le_bytes([key_gates::SECRET[0]; 8]);
        let copies = words.filter(|(_, value)| *value == PART);
        let size = key_gates::SECRET.len() / 8;
        require(copies.count() <= size, b"STACK_SECRET_COPIED");
    }
    if erased != 0 && !seen.told {
        seen.told = true;
        super::print_number(b"WINDOW:STACK_ERASED:SLOT:", slot as u64);
    }
}
