//! Native ring-3 SSE2 AI job: first exercises two refused requests (over the
//! context limit, and cancelled mid-decode by a kernel-written signal) and a
//! working-memory request over the process quota that the kernel refuses, then runs
//! the decoder fixture repeatedly under PIT preemption and publishes its result
//! bits in the private report page. R5a: each lifetime also runs the
//! reference-forward pass over a synthetic 2-layer model in its heap, timed,
//! and once more with one corrupted weight, and reports the digests.
//! Built for the hard-float `x86_64-unknown-linux-gnu` ABI as a freestanding
//! static ELF (no libc, no Linux syscalls); see build.py for the instruction gate.
#![no_std]
#![no_main]
#![no_builtins]
#![deny(unsafe_op_in_unsafe_fn)]

use baryon_ai_native_job::{
    argmax, digest, forward, request, run, Cancel, Error, Weights, CONTEXT, OUTPUT, STEPS, TOKENS,
    VOCAB,
};
use core::arch::{asm, global_asm};
use core::cell::Cell;
use core::ffi::c_void;
use core::mem::MaybeUninit;

const DATA: usize = 0x4001_0000;
/// Report byte offsets after the kernel-owned words 0..32.
const STATUS: usize = 64;
const ITERATIONS: usize = 72;
const START_TICKS: usize = 80;
const END_TICKS: usize = 88;
const MISMATCHES: usize = 96;
const MACS: usize = 104;
const ARGMAX: usize = 112;
const DIGEST: usize = 120;
const BITS: usize = 128;
/// Job -> kernel: a request is mid-decode and waits for the cancel signal.
const CANCEL_REQUEST: usize = 384;
/// Kernel -> job: the cancel signal, written by the observer.
const CANCEL: usize = 392;
/// Job outcomes: 1 once the request was refused as required, with no output.
const CONTEXT_REFUSED: usize = 400;
const CANCELLED: usize = 408;
/// R9 slice 3: 1 once the kernel refused growth over the quota (-7), and the
/// base the kernel returned for the one page it did grant.
const MEMORY_REFUSED: usize = 416;
const MEMORY_GROWN: usize = 424;
/// R5a forward pass: 1 once every timed repetition agreed and the corrupted
/// weight changed the digest; then the clean digest, packed argmax ids, the
/// corrupted digest, work per pass, PIT ticks around the repetitions and their count.
const FORWARD_STATUS: usize = 432;
const FORWARD_DIGEST: usize = 440;
const FORWARD_ARGMAX: usize = 448;
const FORWARD_CORRUPT_DIGEST: usize = 456;
const FORWARD_MACS: usize = 464;
const FORWARD_START_TICKS: usize = 472;
const FORWARD_END_TICKS: usize = 480;
const FORWARD_REPS: usize = 488;
const REPS: u64 = 128;
/// Kernel `HEAP`: 16 private zeroed writable pages mapped at spawn.
const HEAP: u64 = 0x6000_0000;
/// Mirrors kernel `HEAP` plus its 16 initial heap pages, and `USER_QUOTA`.
const HEAP_GROWN_BASE: u64 = HEAP + 16 * 4096;
const QUOTA_PAGES: u64 = 2048;
const QUOTA_REFUSED: i64 = -7;
/// Budget poll that waits for the kernel's cancel signal: inside the third
/// token of the four-token prompt (a full request polls 556 times).
const CANCEL_AT: u32 = 300;
const MAX_CANCEL_WAIT: u32 = 10_000;
const MIN_ITERATIONS: u64 = 2000;
const MIN_TICKS: u64 = 50;
const YIELD_EVERY: u64 = 64;
// The bit dump must fit the 512-byte header and `as_chunks::<2>` must not drop a logit.
const _: () = assert!(OUTPUT.is_multiple_of(2) && BITS + 8 * (OUTPUT / 2) <= CANCEL_REQUEST);
const _: () = assert!(MEMORY_GROWN < FORWARD_STATUS && FORWARD_REPS + 8 <= 512);

global_asm!(
    r#"
    .section .ai.header,"aw",@progbits
    .balign 8
    .global ai_startup
ai_startup:
    .zero 512
"#
);

fn write(offset: usize, value: u64) {
    // SAFETY: fixed aligned words inside our own private 512-byte report header.
    unsafe { ((DATA + offset) as *mut u64).write_volatile(value) }
}

fn read(offset: usize) -> u64 {
    // SAFETY: fixed aligned words inside our own private 512-byte report header;
    // volatile because the kernel observer writes `CANCEL` while we run.
    unsafe { ((DATA + offset) as *const u64).read_volatile() }
}

fn call(number: u64) -> Result<u64, i64> {
    call_with(number, 0)
}

fn call_with(number: u64, argument: u64) -> Result<u64, i64> {
    let (mut primary, mut secondary) = (number, 0u64);
    // SAFETY: the native int80 ABI with one scalar argument; no memory is passed.
    unsafe {
        asm!("int 0x80", inout("rax") primary, in("rdi") argument, in("rsi") 0u64,
             inout("rdx") secondary, in("r10") 0u64, in("r8") 0u64, in("r9") 0u64,
             options(nostack));
    }
    match (primary as i64, secondary) {
        (0, value) => Ok(value),
        (code, _) => Err(code),
    }
}

fn fail(code: u64) -> ! {
    write(STATUS, 0x100 + code);
    loop {
        let _ = call(1);
    }
}

fn ticks() -> u64 {
    call(3).unwrap_or_else(|_| fail(1))
}

/// Counts budget polls; at poll `at` it announces it is mid-decode and yields
/// until the kernel writes the cancel signal, which every later poll reports.
struct KernelCancel {
    polls: Cell<u32>,
    at: u32,
}

impl KernelCancel {
    fn new(at: u32) -> Self {
        Self {
            polls: Cell::new(0),
            at,
        }
    }
}

impl Cancel for KernelCancel {
    fn cancelled(&self) -> bool {
        let poll = self.polls.get() + 1;
        self.polls.set(poll);
        if poll == self.at {
            write(CANCEL_REQUEST, 1);
            let mut waits = 0;
            while read(CANCEL) == 0 {
                waits += 1;
                if waits > MAX_CANCEL_WAIT || call(1).is_err() {
                    fail(8);
                }
            }
        }
        poll >= self.at && read(CANCEL) != 0
    }
}

/// R9 failure paths: each refused request must leave its output untouched.
fn refusals(weights: &Weights) {
    let never = KernelCancel::new(u32::MAX);
    let over: [u32; CONTEXT + 1] = core::array::from_fn(|i| TOKENS[i % STEPS]);
    let mut long = [0f32; (CONTEXT + 1) * VOCAB];
    if request(weights, &over, &never, &mut long) != Err(Error::ContextLimit)
        || never.polls.get() != 0
        || long.iter().any(|v| v.to_bits() != 0)
    {
        fail(6);
    }
    write(CONTEXT_REFUSED, 1);
    let cancel = KernelCancel::new(CANCEL_AT);
    let mut partial = [0f32; OUTPUT];
    if request(weights, &TOKENS, &cancel, &mut partial) != Err(Error::Cancelled)
        || cancel.polls.get() != CANCEL_AT
        || partial.iter().any(|v| v.to_bits() != 0)
    {
        fail(7);
    }
    write(CANCELLED, 1);
    memory();
}

/// R9 slice 3: working memory comes only from kernel heap growth (syscall 4).
/// A request for more pages than the process quota is refused by the kernel
/// before any frame is allocated, so no decoding starts and nothing is
/// published; one page within the quota is granted, zeroed and usable.
fn memory() {
    if call_with(4, QUOTA_PAGES) != Err(QUOTA_REFUSED) {
        fail(9);
    }
    write(MEMORY_REFUSED, 1);
    let base = call_with(4, 1).unwrap_or_else(|_| fail(10));
    let page = base as *mut u64;
    // SAFETY: the kernel just mapped this private writable page at `base`;
    // volatile so the zero check and write-back reach the real mapping.
    let usable = base == HEAP_GROWN_BASE
        && unsafe { page.add(511).read_volatile() } == 0
        && unsafe {
            page.add(511).write_volatile(base);
            page.add(511).read_volatile()
        } == base;
    if !usable {
        fail(10);
    }
    write(MEMORY_GROWN, base);
}

/// R5a: the real reference-forward pass on generated weights in the initial
/// heap, repeated `REPS` times for timing; every repetition must agree. Then
/// one weight is corrupted and the output must change: nothing is a fixed answer.
fn forward_pass() {
    // SAFETY: the kernel maps 16 private, zeroed, writable heap pages at HEAP
    // when it spawns the job (64 KiB >= BYTES, asserted in `forward`); nothing
    // else in the job references them, and heap growth only adds pages above.
    let weights = unsafe { &mut *(HEAP as *mut [u8; forward::BYTES]) };
    forward::fill(weights);
    let (mut clean, mut again) = ([0f32; forward::OUTPUT], [0f32; forward::OUTPUT]);
    let start = ticks();
    let macs = forward::run(weights, &mut clean).unwrap_or_else(|_| fail(11));
    let expected = digest(&clean);
    for _ in 1..REPS {
        if forward::run(weights, &mut again).unwrap_or_else(|_| fail(11)) != macs
            || digest(&again) != expected
        {
            fail(12);
        }
    }
    let end = ticks();
    forward::corrupt(weights);
    forward::run(weights, &mut again).unwrap_or_else(|_| fail(11));
    let corrupt = digest(&again);
    if corrupt == expected {
        fail(13);
    }
    write(FORWARD_DIGEST, expected);
    write(FORWARD_ARGMAX, forward::argmax(&clean));
    write(FORWARD_CORRUPT_DIGEST, corrupt);
    write(FORWARD_MACS, macs);
    write(FORWARD_START_TICKS, start);
    write(FORWARD_END_TICKS, end);
    write(FORWARD_REPS, REPS);
    write(FORWARD_STATUS, 1);
}

#[link_section = ".text.entry"]
#[no_mangle]
pub extern "C" fn _start() -> ! {
    let weights = Weights::new();
    refusals(&weights);
    forward_pass();
    let (mut first, mut again) = ([0f32; OUTPUT], [0f32; OUTPUT]);
    let start = ticks();
    write(START_TICKS, start);
    let macs = run(&weights, &mut first).unwrap_or_else(|_| fail(2));
    let expected = digest(&first);
    let (mut iterations, mut mismatches) = (1u64, 0u64);
    loop {
        if run(&weights, &mut again).unwrap_or_else(|_| fail(3)) != macs
            || digest(&again) != expected
        {
            mismatches += 1;
        }
        iterations += 1;
        write(ITERATIONS, iterations);
        if iterations % YIELD_EVERY == 0 && call(1).is_err() {
            fail(4);
        }
        if iterations >= MIN_ITERATIONS && ticks().saturating_sub(start) >= MIN_TICKS {
            break;
        }
    }
    write(END_TICKS, ticks());
    write(MISMATCHES, mismatches);
    write(MACS, macs);
    write(
        ARGMAX,
        u64::from_le_bytes({
            let mut b = [0u8; 8];
            b[..4].copy_from_slice(&argmax(&first));
            b
        }),
    );
    write(DIGEST, expected);
    for (i, [low, high]) in first.as_chunks::<2>().0.iter().enumerate() {
        write(
            BITS + 8 * i,
            u64::from(low.to_bits()) | (u64::from(high.to_bits()) << 32),
        );
    }
    write(STATUS, 1);
    // Exit so the observer exercises termination, context wipe and slot reuse.
    let _ = call(2);
    fail(5)
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    fail(0xff)
}

// The hard-float target's precompiled `core` expects these from libc.
// `#![no_builtins]` keeps LLVM from lowering these loops back into calls.
#[no_mangle]
unsafe extern "C" fn memcpy(dest: *mut c_void, src: *const c_void, n: usize) -> *mut c_void {
    // SAFETY: caller contract of memcpy (valid, non-overlapping ranges).
    unsafe { memmove(dest, src, n) }
}

#[no_mangle]
unsafe extern "C" fn memmove(dest: *mut c_void, src: *const c_void, n: usize) -> *mut c_void {
    // MaybeUninit: copied bytes may be uninitialised padding, which a `u8` read must not see.
    let (d, s) = (
        dest.cast::<MaybeUninit<u8>>(),
        src.cast::<MaybeUninit<u8>>(),
    );
    // SAFETY: caller contract of memmove (valid ranges); direction handles overlap.
    unsafe {
        if (d as usize) <= (s as usize) {
            for i in 0..n {
                *d.add(i) = *s.add(i);
            }
        } else {
            for i in (0..n).rev() {
                *d.add(i) = *s.add(i);
            }
        }
    }
    dest
}

#[no_mangle]
unsafe extern "C" fn memset(dest: *mut c_void, value: i32, n: usize) -> *mut c_void {
    let d = dest.cast::<u8>();
    for i in 0..n {
        // SAFETY: caller contract of memset (valid writable range).
        unsafe { *d.add(i) = value as u8 };
    }
    dest
}

#[no_mangle]
unsafe extern "C" fn memcmp(a: *const c_void, b: *const c_void, n: usize) -> i32 {
    let (a, b) = (a.cast::<u8>(), b.cast::<u8>());
    for i in 0..n {
        // SAFETY: caller contract of memcmp (valid readable ranges).
        let (x, y) = unsafe { (*a.add(i), *b.add(i)) };
        if x != y {
            return i32::from(x) - i32::from(y);
        }
    }
    0
}

#[no_mangle]
unsafe extern "C" fn bcmp(a: *const c_void, b: *const c_void, n: usize) -> i32 {
    // SAFETY: same contract as memcmp.
    unsafe { memcmp(a, b, n) }
}

/// Never called: `panic = "abort"`; the precompiled `core` still references it.
#[no_mangle]
extern "C" fn rust_eh_personality() {}
