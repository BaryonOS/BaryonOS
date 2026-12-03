#![no_std]
#![no_main]

//! L01 S1 artifact probe (`native-ai-artifact`). One ELF for the verifier,
//! holder and peer slots. It is a bounded command interpreter: the kernel
//! writes one command into the DATA page, the probe executes it once and
//! reports raw results. The kernel owns the script and every verdict, so the
//! probe holds no artifact constant except the public pattern formula.
//!
//! DATA (0x40010000): +8 loop counter, +16 kernel canary (never written),
//! +32 command sequence, +40 number, +48..+88 six arguments, +96 done
//! sequence, +104..+136 five result words.
use core::arch::{asm, global_asm};
use core::ptr::{read_volatile, write_volatile};

// SAFETY: Minimal entry using the kernel-provided private stack only; the
// Rust body never returns, and `ud2` stops a broken return.
global_asm!(
    r#"
    .section .text.entry,"ax",@progbits
    .global _start
    .type _start,@function
_start:
    and rsp, -16
    call artifact_main
    ud2
    .size _start, . - _start
"#
);

#[no_mangle]
#[used]
#[link_section = ".data.report"]
#[allow(non_upper_case_globals)]
static mut artifact_report: [u64; 512] = [0; 512];
#[no_mangle]
#[used]
#[link_section = ".bss.buffer"]
#[allow(non_upper_case_globals)]
static mut artifact_buffer: [u8; 0x12000] = [0; 0x12000];
#[no_mangle]
#[used]
#[link_section = ".artifact_guard"]
#[allow(non_upper_case_globals)]
static artifact_guard: [u8; 0x1000] = [0x5a; 0x1000];

const DATA: u64 = 0x4001_0000;

fn rd(offset: u64) -> u64 {
    // SAFETY: In-page aligned word of this process's own writable DATA page.
    unsafe { read_volatile((DATA + offset) as *const u64) }
}
fn wr(offset: u64, value: u64) {
    // SAFETY: In-page aligned word of this process's own writable DATA page;
    // +16 (the kernel canary) is never passed here.
    unsafe { write_volatile((DATA + offset) as *mut u64, value) }
}
fn syscall(number: u64, a: [u64; 6]) -> (u64, u64) {
    let (rax, rdx): (u64, u64);
    // SAFETY: The kernel ABI preserves every other general register; the
    // kernel validates every argument and user pointer.
    unsafe {
        asm!("int 0x80", inout("rax") number => rax, in("rdi") a[0], in("rsi") a[1],
             inout("rdx") a[2] => rdx, in("r10") a[3], in("r8") a[4], in("r9") a[5],
             options(nostack));
    }
    (rax, rdx)
}
/// Public synthetic content: little-endian word `i` of the artifact.
fn pattern(i: u64) -> u64 {
    i.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA5A5_5A5A_C3C3_3C3C
}
fn pattern_byte(offset: u64, length: u64) -> u8 {
    if offset >= length {
        0
    } else {
        (pattern(offset / 8) >> ((offset % 8) * 8)) as u8
    }
}
fn byte(address: u64) -> u8 {
    // SAFETY: Address chosen by the kernel script; a fault is the observed
    // outcome of that command, never a probe-side assumption.
    unsafe { read_volatile(address as *const u8) }
}

fn execute(number: u64, a: [u64; 6]) -> [u64; 5] {
    match number {
        // Write one byte (expected #PF on a read-only mapping).
        0x1000 => {
            // SAFETY: Intentional write to a kernel-chosen address.
            unsafe { write_volatile(a[0] as *mut u8, 0x77) };
            [0; 5]
        }
        // Call into the address (expected #PF on a non-executable mapping).
        0x1001 => {
            // SAFETY: Intentional instruction fetch at a kernel-chosen address.
            unsafe { asm!("call {}", in(reg) a[0], clobber_abi("C")) };
            [0; 5]
        }
        // Load one word.
        0x1002 => {
            // SAFETY: Intentional read of a kernel-chosen aligned address.
            let value = unsafe { read_volatile(a[0] as *const u64) };
            [0, value, 0, 0, 0]
        }
        // Scan [a0, a0+a1) against the pattern and [a0+a1, a2) for zero.
        0x1003 => {
            let (mut bad, mut words, mut tail) = (0, 0, 0);
            let mut at = a[0];
            while at < a[0] + a[1] {
                // SAFETY: Aligned word inside the kernel-reported mapping.
                let value = unsafe { read_volatile(at as *const u64) };
                bad += u64::from(value != pattern(words));
                words += 1;
                at += 8;
            }
            while at < a[2] {
                tail += u64::from(byte(at) != 0);
                at += 1;
            }
            [bad, words, tail, 0, 0]
        }
        // Read the artifact to the end with 0xA2: handle a0, buffer a1,
        // chunk a2, starting offset a3, length a4.
        0x1004 => {
            let (mut total, mut calls, mut bad) = (0u64, 0u64, 0u64);
            loop {
                let (rax, rdx) = syscall(0xA2, [a[0], a[1], a[2], 0, 0, 0]);
                calls += 1;
                if rax != 0 || rdx == 0 {
                    return [rax, total, calls, bad, 0];
                }
                for i in 0..rdx {
                    bad += u64::from(byte(a[1] + i) != pattern_byte(a[3] + total + i, a[4]));
                }
                total += rdx;
                if calls > 4096 {
                    return [u64::MAX, total, calls, bad, 0];
                }
            }
        }
        // Fill [a0, a0+a1) with byte a2.
        0x1005 => {
            for i in 0..a[1] {
                // SAFETY: Kernel-chosen range inside this probe's own buffer.
                unsafe { write_volatile((a[0] + i) as *mut u8, a[2] as u8) };
            }
            [0; 5]
        }
        // Count bytes in [a0, a0+a1) that differ from a2.
        0x1006 => {
            let count = (0..a[1]).filter(|i| byte(a[0] + i) != a[2] as u8).count();
            [count as u64, 0, 0, 0, 0]
        }
        // Exit with code a0.
        0x1007 => {
            syscall(2, [a[0], 0, 0, 0, 0, 0]);
            [u64::MAX; 5]
        }
        // Compare [a0, a0+a1) with artifact bytes from offset a2, length a3.
        0x1008 => {
            let bad = (0..a[1])
                .filter(|i| byte(a[0] + i) != pattern_byte(a[2] + i, a[3]))
                .count();
            [bad as u64, 0, 0, 0, 0]
        }
        // Everything else is one raw system call.
        _ => {
            let (rax, rdx) = syscall(number, a);
            [rax, rdx, 0, 0, 0]
        }
    }
}

#[no_mangle]
extern "C" fn artifact_main() -> ! {
    loop {
        wr(8, rd(8).wrapping_add(1));
        let seq = rd(32);
        if seq != rd(96) {
            let a = [rd(48), rd(56), rd(64), rd(72), rd(80), rd(88)];
            let result = execute(rd(40), a);
            for (i, value) in result.iter().enumerate() {
                wr(104 + 8 * i as u64, *value);
            }
            wr(96, seq);
        }
        syscall(1, [0; 6]);
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // SAFETY: Terminal trap; the kernel reports the fault.
    unsafe { asm!("ud2", options(noreturn)) }
}
