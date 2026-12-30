//! The language file (issue 1625): the texts of the languages and the letter sets that the
//! apps share. It is part of the kernel image, so it was checked together with the kernel.
//! Every process that draws text reads the same pages at one fixed address, read-only and
//! never executable. The file adds no system call and no right.
use super::*;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

const SOURCE: &[u8] = include_bytes!(env!("NOS_LANGUAGE_FILE"));
/// Whole pages, zeros after the file: no other byte of the kernel shares a page with it.
#[repr(C, align(4096))]
struct Pages([u8; SOURCE.len()]);
static FILE: Pages = Pages(*include_bytes!(env!("NOS_LANGUAGE_FILE")));
const PAGES: usize = SOURCE.len() / PAGE as usize;
/// The length without the zeros, from the header (tools/language_resource.py).
const LENGTH: usize = u32::from_le_bytes([SOURCE[8], SOURCE[9], SOURCE[10], SOURCE[11]]) as usize;
const _: () = assert!(LENGTH > 0 && SOURCE.len() == LENGTH.next_multiple_of(PAGE as usize));
// shortcut: one page table holds 2 MiB; a larger file needs a second one.
const _: () = assert!(PAGES <= 512);

/// sdk/examples/system/src/support.rs reads both.
const ADDRESS: u64 = 0x5000_0000;
const LENGTH_WORD: u64 = 992;

/// The one page table that all readers share. The first process that starts makes it, and
/// it is never freed: no process owns it.
static TABLE: AtomicU64 = AtomicU64::new(0);
/// The process in each slot whose refusal is not logged yet.
static READERS: [AtomicU64; SLOTS] = [const { AtomicU64::new(0) }; SLOTS];

/// Only the screen and the apps draw text.
fn reads(slot: usize) -> bool {
    slot == COMP || APPS.contains(&slot)
}
fn first_page() -> u64 {
    ptr::addr_of!(FILE) as u64
}
/// For every new process, before it runs for the first time.
pub(in super::super) fn link(frames: &mut Frames<FRAME_COUNT>, slot: usize, p: &mut Process) {
    if !reads(slot) {
        return;
    }
    if TABLE.load(Relaxed) == 0 {
        let table = paging::build_shared_table(frames, first_page(), PAGES);
        TABLE.store(table, Relaxed);
    }
    let paging = p.paging.as_mut().unwrap();
    paging.link_shared_table(ADDRESS, TABLE.load(Relaxed));
    write_word(p.physical(DATA + LENGTH_WORD), LENGTH as u64);
    READERS[slot].store(p.pid, Relaxed);
}
pub(in super::super) fn audit(frames: &Frames<FRAME_COUNT>) {
    let table = TABLE.load(Relaxed);
    if table != 0 {
        paging::audit_shared_table(frames, table, first_page(), PAGES);
    }
}
/// A process has either exactly the shared table in this place, or nothing.
pub(in super::super) fn audit_process(slot: usize, paging: &Paging) {
    let table = if reads(slot) { TABLE.load(Relaxed) } else { 0 };
    assert!(
        paging.has_shared_table(ADDRESS, table),
        "language file window"
    );
}
/// The tick of the last look at every reader; between two ticks only the process that just
/// ran can have changed its own page.
static LOOKED: AtomicU64 = AtomicU64::new(u64::MAX);
/// An app that refuses the file goes on in English and sets its length to 0.
pub(super) fn poll(s: &State) {
    let all = LOOKED.swap(s.ticks, Relaxed) != s.ticks;
    for (slot, reader) in READERS.iter().enumerate() {
        let p = &s.processes[slot];
        if (all || s.current == slot)
            && reader.load(Relaxed) == p.pid
            && p.status != Status::Dead
            && word(s, slot, LENGTH_WORD) == 0
        {
            reader.store(0, Relaxed);
            print_number(b"LANGUAGE_FILE:FAIL:", slot as u64);
        }
    }
}
