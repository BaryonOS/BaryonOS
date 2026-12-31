//! Standalone Linux/x86-64 test of the actual kernel and SDK intrinsics, including
//! inaccessible guard pages. No host disk/device access or external crates.
#![deny(unsafe_op_in_unsafe_fn)]
#[cfg_attr(not(sdk_memory), path = "../../kernel/src/memory.rs")]
#[cfg_attr(sdk_memory, path = "../../sdk/examples/system/src/support.rs")]
#[cfg_attr(sdk_memory, allow(dead_code))]
mod memory;
use core::{arch::asm, ptr};
use std::ffi::c_void;

unsafe extern "C" {
    fn mmap(
        address: *mut c_void,
        length: usize,
        prot: i32,
        flags: i32,
        fd: i32,
        offset: isize,
    ) -> *mut c_void;
    fn mprotect(address: *mut c_void, length: usize, prot: i32) -> i32;
    fn munmap(address: *mut c_void, length: usize) -> i32;
}
struct Guarded {
    base: *mut u8,
    writable: usize,
}
impl Guarded {
    fn new() -> Self {
        Self::with_size(4096)
    }
    fn with_size(writable: usize) -> Self {
        assert!(writable > 0 && writable.is_multiple_of(4096));
        // SAFETY: Anonymous private host-test allocation; only the middle page
        // range is writable. Both adjacent pages remain inaccessible.
        let base = unsafe { mmap(ptr::null_mut(), writable + 8192, 0, 2 | 0x20, -1, 0) };
        assert_ne!(base as usize, usize::MAX);
        assert_eq!(
            unsafe { mprotect(base.cast::<u8>().add(4096).cast(), writable, 3) },
            0
        );
        Self {
            base: base.cast(),
            writable,
        }
    }
    fn start(&self) -> *mut u8 {
        unsafe { self.base.add(4096) }
    }
    fn end(&self) -> *mut u8 {
        unsafe { self.base.add(4096 + self.writable) }
    }
}
impl Drop for Guarded {
    fn drop(&mut self) {
        assert_eq!(unsafe { munmap(self.base.cast(), self.writable + 8192) }, 0);
    }
}
fn fill(p: *mut u8, n: usize, seed: usize) {
    for i in 0..n {
        unsafe {
            p.add(i).write_volatile((i.wrapping_mul(37) ^ seed) as u8);
        }
    }
}
fn equal(a: *const u8, b: *const u8, n: usize) {
    for i in 0..n {
        assert_eq!(
            unsafe { a.add(i).read_volatile() },
            unsafe { b.add(i).read_volatile() },
            "byte {i} length {n}"
        );
    }
}
fn oracle(a: &[u8], b: &[u8]) -> i32 {
    for (&x, &y) in a.iter().zip(b) {
        if x != y {
            return i32::from(x) - i32::from(y);
        }
    }
    0
}
#[test]
fn copy_all_alignments_lengths_canaries_and_original_return_pointer() {
    let mut source = [0; 1048];
    let mut output = [0; 1048];
    fill(source.as_mut_ptr(), source.len(), 11);
    for sa in 0..8 {
        for da in 0..8 {
            for n in 0..=1025 {
                output.fill(0xa5);
                let src = unsafe { source.as_ptr().add(8 + sa) };
                let dst = unsafe { output.as_mut_ptr().add(8 + da) };
                assert_eq!(
                    unsafe { memory::memcpy(dst.cast(), src.cast(), n).cast::<u8>() },
                    dst
                );
                equal(src, dst, n);
                assert!(output[..8 + da].iter().all(|&x| x == 0xa5));
                assert!(output[8 + da + n..].iter().all(|&x| x == 0xa5));
                assert_eq!(unsafe { memory::memcmp(src.cast(), dst.cast(), n) }, 0);
            }
        }
    }
}
#[test]
fn guard_pages_exact_ends_starts_empty_inaccessible_and_read_only_source() {
    let a = Guarded::new();
    let b = Guarded::new();
    fill(a.start(), 4096, 51);
    assert_eq!(unsafe { mprotect(a.start().cast(), 4096, 1) }, 0);
    for n in 0..=1025 {
        let src = unsafe { a.end().sub(n) };
        let dst = unsafe { b.end().sub(n) };
        unsafe {
            memory::memcpy(dst.cast(), src.cast(), n).cast::<u8>();
        }
        equal(src, dst, n);
        assert_eq!(unsafe { memory::memcmp(src.cast(), dst.cast(), n) }, 0);
        assert_eq!(unsafe { memory::memcmp(dst.cast(), src.cast(), n) }, 0);
        for alignment in 0..8 {
            let other = unsafe { b.start().add(alignment) };
            unsafe {
                memory::memcpy(other.cast(), src.cast(), n).cast::<u8>();
            }
            equal(src, other, n);
            assert_eq!(unsafe { memory::memcmp(src.cast(), other.cast(), n) }, 0);
            assert_eq!(unsafe { memory::memcmp(other.cast(), src.cast(), n) }, 0);
        }
    }
    // Both arguments are genuinely inaccessible. Zero-length must not load or
    // store, and can never form an unconditional full-word access.
    assert_eq!(
        unsafe { memory::memcpy(b.end().cast(), a.end().cast(), 0).cast::<u8>() },
        b.end()
    );
    assert_eq!(
        unsafe { memory::memcmp(a.end().cast(), b.end().cast(), 0) },
        0
    );
    unsafe {
        memory::memcpy(b.start().cast(), a.start().cast(), 1025).cast::<u8>();
    }
    equal(a.start(), b.start(), 1025);
}
#[test]
fn comparison_first_byte_unsigned_lexicographic_and_word_tail_boundaries() {
    let mut a = [0; 1048];
    let mut b = [0; 1048];
    for aa in 0..8 {
        for ba in 0..8 {
            for n in [1, 2, 7, 8, 9, 15, 16, 17, 31, 32, 33, 255, 256, 257, 1025] {
                for first in 0..n {
                    for (x, y) in [(0x80, 0x7f), (0x00, 0xff), (0xff, 0), (1, 2)] {
                        a.fill(0x55);
                        b.fill(0x55);
                        a[aa + first] = x;
                        b[ba + first] = y;
                        if first + 1 < n {
                            a[aa + first + 1] = y;
                            b[ba + first + 1] = x;
                        }
                        let expected = oracle(&a[aa..aa + n], &b[ba..ba + n]);
                        let got = unsafe {
                            memory::memcmp(a.as_ptr().add(aa).cast(), b.as_ptr().add(ba).cast(), n)
                        };
                        assert_eq!(got, expected, "align {aa}/{ba} n={n} first={first}");
                    }
                }
            }
        }
    }
}
#[test]
fn fill_exact_ends_canaries_low_byte_and_original_pointer() {
    for size in [4096, 8192] {
        let page = Guarded::with_size(size);
        for n in (0..=129)
            .chain([511, 512, 513, 4095, 4096, 8191, 8192])
            .filter(|&n| n <= size)
        {
            for value in [-1, 0, 0x1234] {
                for at in [0, size - n] {
                    // SAFETY: Only the middle page is accessed. At zero length the
                    // destination may point just beyond it and must not be touched.
                    unsafe {
                        let p = page.start().add(at);
                        let canary = !(value as u8);
                        for i in 0..size {
                            page.start().add(i).write_volatile(canary);
                        }
                        assert_eq!(memory::memset(p.cast(), value, n), p.cast());
                        for i in 0..size {
                            let expected = if (at..at + n).contains(&i) {
                                value as u8
                            } else {
                                canary
                            };
                            assert_eq!(page.start().add(i).read_volatile(), expected);
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn copy_and_fill_df_is_cleared_before_return_even_from_deliberate_std_trampoline() {
    let source = [0x73u8; 40];
    let mut output = [0; 40];
    for n in [0, 1, 7, 8, 9, 32, 33] {
        let (flags, returned): (u64, *mut u8);
        // SAFETY: All pointers/ranges valid. STD, the deliberate non-ABI entry,
        // CALL, flag capture and CLD stay in ONE asm block; Rust only resumes
        // with DF=0. Explicit C ABI clobbers model all call-modified registers.
        unsafe {
            asm!("std", "call {routine}", "pushfq", "pop r8", "cld",
                routine = sym memory::memcpy,
                in("rdi") output.as_mut_ptr(), in("rsi") source.as_ptr(), in("rdx") n,
                lateout("rax") returned, lateout("r8") flags, clobber_abi("C"));
        }
        assert_eq!(returned, output.as_mut_ptr());
        assert_eq!(flags & (1 << 10), 0);
        equal(source.as_ptr(), output.as_ptr(), n);

        let (flags, returned): (u64, *mut u8);
        // SAFETY: As above. The same range is writable for the low byte of 0x15a.
        unsafe {
            asm!("std", "call {routine}", "pushfq", "pop r8", "cld",
                routine = sym memory::memset,
                in("rdi") output.as_mut_ptr(), in("esi") 0x15a_i32, in("rdx") n,
                lateout("rax") returned, lateout("r8") flags, clobber_abi("C"));
        }
        assert_eq!(returned, output.as_mut_ptr());
        assert_eq!(flags & (1 << 10), 0);
        assert!(output[..n].iter().all(|&b| b == 0x5a));
    }
}

// Only the kernel comparison promises to accept an entry with DF set.
#[cfg(not(sdk_memory))]
#[test]
fn kernel_compare_clears_df() {
    let source = [0x73u8; 40];
    for n in [0, 1, 7, 8, 9, 32, 33] {
        let (flags, compared): (u64, i32);
        // SAFETY: Equal valid ranges, with DF restored before returning to Rust.
        unsafe {
            asm!("std", "call {routine}", "pushfq", "pop r8", "cld",
                routine = sym memory::memcmp,
                in("rdi") source.as_ptr(), in("rsi") source.as_ptr(), in("rdx") n,
                lateout("eax") compared, lateout("r8") flags, clobber_abi("C"));
        }
        assert_eq!(compared, 0);
        assert_eq!(flags & (1 << 10), 0);
    }
}
#[test]
fn existing_memmove_overlap_behavior_is_preserved() {
    for n in 0..=128 {
        for gap in 0..16 {
            for backwards in [false, true] {
                let mut actual = [0u8; 160];
                fill(actual.as_mut_ptr(), actual.len(), 3);
                let before = actual;
                let (from, to) = if backwards { (0, gap) } else { (gap, 0) };
                let returned = unsafe {
                    memory::memmove(
                        actual.as_mut_ptr().add(to).cast(),
                        actual.as_ptr().add(from).cast(),
                        n,
                    )
                    .cast::<u8>()
                };
                assert_eq!(returned, unsafe { actual.as_mut_ptr().add(to) });
                for i in 0..actual.len() {
                    let expected = if (to..to + n).contains(&i) {
                        before[from + i - to]
                    } else {
                        before[i]
                    };
                    assert_eq!(actual[i], expected);
                }
            }
        }
    }
}
