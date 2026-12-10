#![no_std]
#![no_main]

//! L01 S1 artifact probe (`native-ai-artifact`). One ELF for the verifier,
//! holder and peer slots. It is a bounded command interpreter: the kernel
//! writes one command into the DATA page, the probe executes it once and
//! reports raw results. The kernel owns the script and every verdict, so the
//! probe holds no artifact constant except the public pattern formula: as the
//! verifier it computes the SHA-256 (sha2 0.10.9, force-soft) of the bytes it
//! read and submits that digest, never a kernel-supplied one.
//!
//! DATA (0x40020000): +8 loop counter, +16 kernel canary (never written),
//! +32 command sequence, +40 number, +48..+88 six arguments, +96 done
//! sequence, +104..+136 five result words, +0x200..+0x220 own digest.
use core::arch::{asm, global_asm};
use core::ptr::{read_volatile, write_volatile};
use sha2::{Digest, Sha256};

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

const DATA: u64 = 0x4002_0000;
/// The verifier's own digest of the last complete `READALL`.
const DIGEST: u64 = 0x200;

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
fn read_le(address: u64, length: u64) -> u64 {
    let mut value = 0;
    for i in 0..length {
        value |= u64::from(byte(address + i)) << (8 * i);
    }
    value
}

/// A completed block reply is a canonical, capability-free Message320.
fn block_reply(address: u64, ticket: u64, length: u64) -> bool {
    read_le(address, 8) == 0
        && read_le(address + 8, 8) == ticket
        && read_le(address + 16, 4) == length
        && read_le(address + 20, 4) == 0
        && (24..64).all(|offset| byte(address + offset) == 0)
        && (64 + length..320).all(|offset| byte(address + offset) == 0)
}

/// `[address, address + length)` of this probe's own mapped memory.
fn bytes(address: u64, length: u64) -> &'static [u8] {
    // SAFETY: Kernel-chosen, non-null range inside this probe's own mapped
    // DATA or buffer pages (a fault would be the observed outcome); u8 needs
    // no alignment; no Rust reference to these pages exists, and the kernel
    // only writes them inside a system call, before this short-lived borrow.
    unsafe { core::slice::from_raw_parts(address as *const u8, length as usize) }
}
fn words(digest: &[u8]) -> [u64; 4] {
    let mut out = [0u64; 4];
    for (word, chunk) in out.iter_mut().zip(digest.chunks_exact(8)) {
        let mut le = [0u8; 8];
        le.copy_from_slice(chunk);
        *word = u64::from_le_bytes(le);
    }
    out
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
        // chunk a2, starting offset a3, length a4. The hash covers the a3
        // bytes already read to a5 first, then every chunk; at the end the
        // digest goes to DATA+DIGEST.
        0x1004 => {
            let (mut total, mut calls, mut bad) = (0u64, 0u64, 0u64);
            let mut hasher = Sha256::new();
            if a[3] != 0 {
                hasher.update(bytes(a[5], a[3]));
            }
            loop {
                let (rax, rdx) = syscall(0xA2, [a[0], a[1], a[2], 0, 0, 0]);
                calls += 1;
                if rax != 0 || rdx == 0 {
                    if rax == 0 {
                        for (i, word) in words(&hasher.finalize()).iter().enumerate() {
                            wr(DIGEST + 8 * i as u64, *word);
                        }
                    }
                    return [rax, total, calls, bad, 0];
                }
                hasher.update(bytes(a[1], rdx));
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
        // SHA-256 of [a0, a0+a1) as four little-endian words (known answers).
        0x1009 => {
            let [w0, w1, w2, w3] = words(&Sha256::digest(bytes(a[0], a[1])));
            [0, w0, w1, w2, w3]
        }
        // Read a disposable block artifact into this process's private buffer,
        // then fill through 0xA4. No pattern bytes are generated by this path.
        // a0 fill cap, a1 scoped block cap, a2 buffer, a3 chunk, a4 exact length.
        0x100B => {
            if a[3] == 0 || a[3] > 65536 || a[3] % 8 != 0 || a[4] % 8 != 0 {
                return [u64::MAX, 0, 0, 0, 0];
            }
            // A READ-only handle cannot reach the M5 write/flush broker in
            // this separate M4 TEST profile. Check from ring 3 before reading.
            let (write_status, write_value) = syscall(0x42, [a[1], 0, a[2], 128, 0, 0]);
            if write_status != (-2i64 as u64) || write_value != 0 {
                return [u64::MAX, 0, 0, 0, 0];
            }
            let (flush_status, flush_value) = syscall(0x43, [a[1], 0, 0, 0, 0, 0]);
            if flush_status != (-2i64 as u64) || flush_value != 0 {
                return [u64::MAX, 0, 0, 0, 0];
            }
            let reply = a[2] + a[3];
            let (mut total, mut writes, mut reads) = (0u64, 0u64, 0u64);
            while total < a[4] {
                let chunk = (a[4] - total).min(a[3]);
                let mut filled = 0;
                while filled < chunk {
                    let position = total + filled;
                    let sector = position / 512;
                    let offset = position % 512;
                    let length = (chunk - filled).min(128).min(512 - offset);
                    let (code, ticket) = syscall(0x40, [a[1], sector, offset, length, 0, 0]);
                    if code != 0 {
                        return [code, total, writes, reads, 0];
                    }
                    let mut pending = 0;
                    loop {
                        let (code, amount) = syscall(0x41, [a[1], ticket, reply, 320, 0, 0]);
                        if code == 0 {
                            if amount != length || !block_reply(reply, ticket, length) {
                                return [u64::MAX, total, writes, reads, 0];
                            }
                            break;
                        }
                        if code != (-8i64 as u64) || pending >= 100_000 {
                            return [code, total, writes, reads, 0];
                        }
                        pending += 1;
                        syscall(1, [0; 6]);
                    }
                    for i in 0..length {
                        // SAFETY: The kernel script selects a private mapped
                        // buffer; reply bytes came from the kernel-owned DMA
                        // bounce page and were copied to this process by 0x41.
                        unsafe {
                            write_volatile((a[2] + filled + i) as *mut u8, byte(reply + 64 + i))
                        };
                    }
                    filled += length;
                    reads += 1;
                }
                let (code, amount) = syscall(0xA4, [a[0], a[2], chunk, 0, 0, 0]);
                writes += 1;
                if code != 0 || amount != chunk {
                    return [
                        if code == 0 { u64::MAX } else { code },
                        total,
                        writes,
                        reads,
                        0,
                    ];
                }
                total += chunk;
            }
            [0, total, writes, reads, 2]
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
