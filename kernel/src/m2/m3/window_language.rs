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
/// One page table holds 2 MiB.
const TABLE_PAGES: usize = 512;
/// Nothing else is mapped in the 4 MiB from `ADDRESS` on.
const TABLES: usize = 2;
const _: () = assert!(PAGES <= TABLES * TABLE_PAGES);

/// sdk/examples/system/src/support.rs reads both.
const ADDRESS: u64 = 0x5000_0000;
const LENGTH_WORD: u64 = 992;
/// On the page of the screen only: the language of the firmware (boot_protocol::language).
/// sdk/examples/window-session/src/boot.rs reads it.
const FIRMWARE_WORD: u64 = 984;

/// The page tables that all readers share. The first process that starts makes them, and
/// they are never freed: no process owns them.
static SHARED: [AtomicU64; TABLES] = [const { AtomicU64::new(0) }; TABLES];
/// The process in each slot whose refusal is not logged yet.
static READERS: [AtomicU64; SLOTS] = [const { AtomicU64::new(0) }; SLOTS];

/// Only the screen and the apps draw text.
fn reads(slot: usize) -> bool {
    slot == COMP || APPS.contains(&slot) || asks_for_secrets(slot)
}
/// ENTRY draws the pages before a session (#1717).
fn asks_for_secrets(slot: usize) -> bool {
    #[cfg(feature = "test-window-session-console")]
    return slot == ENTRY;
    #[cfg(not(feature = "test-window-session-console"))]
    return slot == usize::MAX;
}
/// Each table with its address in a process, its first page and its number of pages. A small
/// file has no pages in the second one: then that is never made, and nobody may have it.
fn tables() -> impl Iterator<Item = (&'static AtomicU64, u64, u64, usize)> {
    SHARED.iter().enumerate().map(|(index, table)| {
        let skipped = index * TABLE_PAGES;
        let start = skipped as u64 * PAGE;
        let first = ptr::addr_of!(FILE) as u64 + start;
        (
            table,
            ADDRESS + start,
            first,
            PAGES.saturating_sub(skipped).min(TABLE_PAGES),
        )
    })
}
/// For every new process, before it runs for the first time.
pub(in super::super) fn link(frames: &mut Frames<FRAME_COUNT>, slot: usize, p: &mut Process) {
    if !reads(slot) {
        return;
    }
    let paging = p.paging.as_mut().unwrap();
    for (table, address, first, count) in tables().filter(|(_, _, _, count)| *count > 0) {
        if table.load(Relaxed) == 0 {
            table.store(paging::build_shared_table(frames, first, count), Relaxed);
        }
        paging.link_shared_table(address, table.load(Relaxed));
    }
    write_word(p.physical(DATA + LENGTH_WORD), LENGTH as u64);
    if slot == COMP || asks_for_secrets(slot) {
        let language = crate::m2::language().word();
        write_word(p.physical(DATA + FIRMWARE_WORD), language);
        // It can say something about the person, so only a native trial prints it.
        if cfg!(feature = "test-window-session-projects-files") {
            print_number(b"LANGUAGE:FIRMWARE:", language);
        }
    }
    READERS[slot].store(p.pid, Relaxed);
}
pub(in super::super) fn audit(frames: &Frames<FRAME_COUNT>) {
    for (table, _, first, count) in tables() {
        let table = table.load(Relaxed);
        if table != 0 {
            paging::audit_shared_table(frames, table, first, count);
        }
    }
}
/// A process has either exactly the shared tables in this place, or nothing.
pub(in super::super) fn audit_process(slot: usize, paging: &Paging) {
    for (table, address, _, _) in tables() {
        let table = if reads(slot) { table.load(Relaxed) } else { 0 };
        assert!(
            paging.has_shared_table(address, table),
            "language file window"
        );
    }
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
