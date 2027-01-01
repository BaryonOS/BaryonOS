//! The memory in which the sign-in service derives a key from a password (#2401): one fixed
//! block above the frame pool, chosen once, before the first process. No other process can
//! have it, no device gets its address and the kernel keeps no mapping of it. The service gets
//! it at its start. It has no call for it and cannot choose a size.
//!
//! The service wipes the block after each use. The kernel does not rely on that: after the end
//! of the service it wipes the block itself, and only then a new one can start.
use super::*;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};
use kernel_core::derivation::{place, ALIGN, FLOOR, LENGTH};

#[cfg(feature = "native-ai-artifact-weights")]
compile_error!("the weight pool must treat the block of the sign-in service as retained");
const _: () = assert!(FLOOR == FRAME_COUNT as u64 * PAGE && ALIGN == 512 * PAGE);

/// Between the heap and the stack. The 2 MiB before and after it stay empty.
const ADDRESS: u64 = 0x6800_0000;
const LEAVES: usize = (LENGTH / ALIGN) as usize;
/// AUTH word: the address of the block, or 0 on a computer with too little memory.
const WORD: u64 = DATA + 160;
/// What one tick wipes.
const PART: u64 = 1 << 20;

/// The physical address, or 0. `choose` writes it once.
static BLOCK: AtomicU64 = AtomicU64::new(0);
/// How much of the block the kernel wiped since a process could last write it.
static WIPED: AtomicU64 = AtomicU64::new(0);
static LOOKED: AtomicU64 = AtomicU64::new(u64::MAX);

/// Before the first process, with every range that the kernel keeps outside its pool and those
/// that the firmware reserved for devices. Without readable tables nobody knows those: no block.
pub(in crate::m2) fn choose(
    map: &boot_protocol::MemoryMap,
    retained: &[kernel_core::Range],
    discovery: &boot_protocol::acpi::Discovery,
) {
    let Some(devices) = discovery.device_memory() else {
        return;
    };
    let kept = (retained.iter().copied())
        .chain(devices.map(|(start, end)| kernel_core::Range { start, end }));
    let ranges = (0..map.len()).map(|index| {
        let d = map.descriptor(index).unwrap();
        let range = kernel_core::Range::pages(d.physical_start, d.number_of_pages).unwrap();
        (range, d.memory_type, d.attributes)
    });
    BLOCK.store(place(ranges, kept).map_or(0, |b| b.start), Relaxed);
}

/// For every new process, before it runs for the first time.
pub(super) fn link(slot: usize, p: &mut Process) {
    let block = BLOCK.load(Relaxed);
    if slot != AUTH_SLOT || block == 0 {
        return;
    }
    let cr4: u64;
    // SAFETY: CPL0; the read changes nothing. Every processor has the same value.
    unsafe { asm!("mov {}, cr4", out(reg) cr4, options(nomem, nostack, preserves_flags)) };
    // Without OSXSAVE no program chooses AVX: the kernel saves no AVX registers, so another
    // process would read what the derivation left in them.
    assert!(cr4 & 1 << 18 == 0, "OSXSAVE");
    // Everything at the first start: what the firmware left. Later `ready` waited for it.
    while !clean() {
        wipe();
    }
    WIPED.store(0, Relaxed);
    p.paging
        .as_mut()
        .unwrap()
        .link_block(ADDRESS, block, LEAVES);
    write_word(p.physical(WORD), ADDRESS);
}

/// The service has exactly the block in this place, and every other process nothing.
pub(super) fn audit_process(slot: usize, paging: &Paging) {
    let block = if slot == AUTH_SLOT {
        BLOCK.load(Relaxed)
    } else {
        0
    };
    assert!(paging.has_block(ADDRESS, block, LEAVES), "derivation block");
}

/// Whether the address space `asid` may have the block at `va`.
pub(in crate::m2) fn covers(asid: u16, va: u64) -> bool {
    asid as usize == AUTH_SLOT + 1 && (ADDRESS..ADDRESS + LENGTH).contains(&va)
}

/// Nothing of an earlier service is left, so a new one can start.
pub(super) fn clean() -> bool {
    BLOCK.load(Relaxed) == 0 || WIPED.load(Relaxed) == LENGTH
}

/// One part at each tick after the end of the service. `cleanup` took the mapping away on
/// every processor before the slot became free.
pub(super) fn poll(s: &State) {
    let p = &s.processes[AUTH_SLOT];
    #[cfg(feature = "native-smp-m3")]
    if p.quarantined {
        return;
    }
    if p.status != Status::Dead || clean() || LOOKED.swap(s.ticks, Relaxed) == s.ticks {
        return;
    }
    #[cfg(feature = "test-window-session-auth-tpm")]
    probe::before();
    wipe();
    #[cfg(feature = "test-window-session-auth-tpm")]
    probe::after();
    #[cfg(feature = "test-window-session-sign-in")]
    if clean() {
        serial::write(b"WINDOW:SIGN_IN:BLOCK_WIPED\n");
    }
}

/// Before the computer turns off or restarts: memory keeps its content for a while, and half a
/// derivation lets someone test guesses without its cost. Always ends.
///
/// The service is gone by then, except when an update on trial fails its check (`tpm_trial::end`).
/// Should such a computer neither restart nor turn off, a derivation under way goes on with
/// cleared memory and gives a wrong key: a right password can then cost one attempt at the TPM.
pub(super) fn finish() {
    // TEST: the service wiped its own work, so each page gets something for the kernel to wipe.
    #[cfg(feature = "test-window-session-sign-in")]
    if !clean() {
        watch::soil();
    }
    while !clean() {
        wipe();
    }
    // A computer that cannot turn off goes on, and the service can still write the block.
    WIPED.store(0, Relaxed);
    #[cfg(feature = "test-window-session-sign-in")]
    serial::write(if watch::empty() {
        b"WINDOW:SIGN_IN:BLOCK_WIPED_AT_END\n"
    } else {
        b"WINDOW:SIGN_IN:BLOCK_NOT_WIPED\n"
    });
}

fn wipe() {
    let done = WIPED.load(Relaxed);
    let start = BLOCK.load(Relaxed) + done;
    for pa in (start..start + PART).step_by(PAGE as usize) {
        paging::physical_above(pa, |page| {
            // SAFETY: Exactly one page of the block, which no process has now.
            unsafe { ptr::write_bytes(page, 0, PAGE as usize) };
        });
    }
    WIPED.store(done + PART, Relaxed);
}

/// TEST: how long the service works with the block, in ticks: from its first words until the
/// service wiped them. The desktop runs beside it, as for a person who waits.
#[cfg(feature = "test-window-session-sign-in")]
pub(super) mod watch {
    use super::*;
    static STARTED: AtomicU64 = AtomicU64::new(0);

    fn written(offset: u64) -> bool {
        let block = BLOCK.load(Relaxed);
        // SAFETY: One mapped word of the block. The service may write it: only zero or not counts.
        block != 0
            && paging::physical_above(block + offset, |page| unsafe {
                page.cast::<u64>().read_volatile() != 0
            })
    }
    pub fn soil() {
        let block = BLOCK.load(Relaxed);
        for pa in (block..block + LENGTH).step_by(PAGE as usize) {
            // SAFETY: One page of the block. The service is gone or the computer restarts now.
            paging::physical_above(pa, |page| unsafe {
                page.add(PAGE as usize - 8).cast::<u64>().write_volatile(1)
            });
        }
    }
    pub fn empty() -> bool {
        let block = BLOCK.load(Relaxed);
        block == 0
            || (block..block + LENGTH).step_by(PAGE as usize).all(|pa| {
                // SAFETY: as above.
                paging::physical_above(pa, |page| unsafe {
                    (0..512).all(|at| page.cast::<u64>().add(at).read_volatile() == 0)
                })
            })
    }
    /// The first pass is halfway or further, and nothing is wiped yet.
    pub fn halfway() -> bool {
        written(0) && written(LENGTH / 2)
    }
    pub fn poll(ticks: u64) {
        let started = STARTED.load(Relaxed);
        if written(0) != (started != 0) {
            STARTED.store(if started == 0 { ticks } else { 0 }, Relaxed);
            if started != 0 {
                print_number(b"WINDOW:SIGN_IN:DERIVE_TICKS:", ticks - started);
            }
        }
    }
}

/// The kernel judges the wipe itself: the service left every page of the block written.
#[cfg(feature = "test-window-session-auth-tpm")]
mod probe {
    use super::*;
    static STARTED: AtomicU64 = AtomicU64::new(0);
    static LONGEST: AtomicU64 = AtomicU64::new(0);

    /// The pages of the block with a byte that is not zero.
    fn written() -> u64 {
        let block = BLOCK.load(Relaxed);
        (block..block + LENGTH)
            .step_by(PAGE as usize)
            .filter(|pa| {
                paging::physical_above(*pa, |page| {
                    // SAFETY: One whole mapped page of the block, which nobody writes now.
                    let words = unsafe { core::slice::from_raw_parts(page.cast::<u64>(), 512) };
                    words.iter().any(|word| *word != 0)
                })
            })
            .count() as u64
    }
    pub fn before() {
        if WIPED.load(Relaxed) == 0 {
            assert_eq!(
                written(),
                LENGTH / PAGE,
                "the service did not fill the block"
            );
        }
        STARTED.store(clock(), Relaxed);
    }
    pub fn after() {
        LONGEST.fetch_max(clock() - STARTED.load(Relaxed), Relaxed);
        if clean() {
            assert_eq!(written(), 0, "the block is not wiped");
            print_number(b"WINDOW:AUTHTPM:BLOCK_CYCLES:", LONGEST.load(Relaxed));
            serial::write(b"WINDOW:AUTHTPM:BLOCK_WIPED:PASS\n");
        }
    }
}
