//! Explicit compatibility shim for the current fixed startup page (FR-I01 bootmanifest and K05 worker layout). It is
//! not a new OS bootstrap ABI and gives this app no ability to create handles.
use core::arch::global_asm;

const STARTUP: u64 = 0x40020000;

global_asm!(
    r#"
.section .app.startup,"aw",@progbits
.balign 8
.global app_startup
app_startup:
.zero 1024
"#
);

pub fn word(offset: u64) -> u64 {
    assert!(offset < 1024 && offset.is_multiple_of(8));
    // SAFETY: The app linker reserves the fixed private 1024-byte startup area;
    // all callers use aligned in-range offsets. The kernel supplies metadata.
    unsafe { ((STARTUP + offset) as *const u64).read_volatile() }
}

pub fn put(offset: u64, value: u64) {
    assert!(offset < 1024 && offset.is_multiple_of(8));
    // SAFETY: Same app-owned writable startup range, one process thread.
    unsafe {
        ((STARTUP + offset) as *mut u64).write_volatile(value);
    }
}

/// The length of the language file, or 0 without one.
const LANGUAGE_FILE_LENGTH: u64 = 992;
const LANGUAGE_FILE: *const u8 = (0x5_0000usize << 12) as *const u8;

/// Hands the language file to `open`. When `open` refuses it, the length becomes 0,
/// so that the kernel can see that this app does without the file.
#[allow(dead_code)] // Not every program with a startup page draws text.
pub fn open_language_file(open: impl FnOnce(&'static [u8]) -> bool) {
    let length = word(LANGUAGE_FILE_LENGTH) as usize;
    if length == 0 {
        return;
    }
    // SAFETY: A length other than 0 is the promise of the kernel that so many bytes
    // are mapped at this fixed address, read-only and until this process ends.
    let file = unsafe { core::slice::from_raw_parts(LANGUAGE_FILE, length) };
    if !open(file) {
        put(LANGUAGE_FILE_LENGTH, 0);
    }
}

// Compiler-required memory intrinsics. Explicit instructions or volatile accesses
// prevent the compiler from generating recursive calls to these functions.
#[no_mangle]
pub unsafe extern "C" fn memcpy(
    dst: *mut core::ffi::c_void,
    src: *const core::ffi::c_void,
    n: usize,
) -> *mut core::ffi::c_void {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: The caller supplies n readable and writable nonoverlapping bytes.
    // x86-64 accepts unaligned words. Process only complete words and the exact
    // tail. The inout registers cannot overlap the still-needed tail count.
    unsafe {
        core::arch::asm!(
            "cld",
            // Small buffers need only one REP and no count reload.
            "cmp rcx, 32",
            "jb 2f",
            "shr rcx, 3",
            "rep movsq",
            "mov rcx, {tail}",
            "2:",
            "rep movsb",
            tail = in(reg) n % 8,
            inout("rdi") dst => _,
            inout("rsi") src => _,
            inout("rcx") n => _,
            options(nostack),
        );
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        let dst = dst.cast::<u8>();
        let src = src.cast::<u8>();
        for i in 0..n {
            // SAFETY: C intrinsic caller guarantees n readable/writable bytes and
            // nonoverlap; no pointer outside those ranges is dereferenced.
            unsafe {
                dst.add(i).write_volatile(src.add(i).read_volatile());
            }
        }
    }
    dst
}

#[no_mangle]
pub unsafe extern "C" fn memmove(
    dst: *mut core::ffi::c_void,
    src: *const core::ffi::c_void,
    n: usize,
) -> *mut core::ffi::c_void {
    let dst = dst.cast::<u8>();
    let src = src.cast::<u8>();
    if dst as usize <= src as usize {
        for i in 0..n {
            // SAFETY: Caller supplies valid ranges; ascending copy handles this
            // overlap direction without retaining references to either range.
            unsafe {
                dst.add(i).write_volatile(src.add(i).read_volatile());
            }
        }
    } else {
        for i in (0..n).rev() {
            // SAFETY: Descending copy preserves source bytes under overlap.
            unsafe {
                dst.add(i).write_volatile(src.add(i).read_volatile());
            }
        }
    }
    dst.cast()
}

#[no_mangle]
pub unsafe extern "C" fn memset(
    dst: *mut core::ffi::c_void,
    value: i32,
    n: usize,
) -> *mut core::ffi::c_void {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: The caller supplies n writable bytes. Repeat the low byte of value.
    // x86-64 accepts unaligned words. Process only complete words and the exact
    // tail. The inout registers cannot overlap the still-needed tail count.
    unsafe {
        core::arch::asm!(
            "cld",
            // Small buffers need only one REP and no count reload.
            "cmp rcx, 32",
            "jb 2f",
            "shr rcx, 3",
            "rep stosq",
            "mov rcx, {tail}",
            "2:",
            "rep stosb",
            tail = in(reg) n % 8,
            inout("rdi") dst => _,
            in("rax") u64::from_ne_bytes([value as u8; 8]),
            inout("rcx") n => _,
            options(nostack),
        );
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        let dst = dst.cast::<u8>();
        for i in 0..n {
            // SAFETY: Caller supplies n writable bytes.
            unsafe {
                dst.add(i).write_volatile(value as u8);
            }
        }
    }
    dst
}

#[no_mangle]
pub unsafe extern "C" fn memcmp(
    a: *const core::ffi::c_void,
    b: *const core::ffi::c_void,
    n: usize,
) -> i32 {
    let a = a.cast::<u8>();
    let b = b.cast::<u8>();
    for i in 0..n {
        // SAFETY: Caller supplies n readable bytes for both ranges.
        let (x, y) = unsafe { (a.add(i).read_volatile(), b.add(i).read_volatile()) };
        if x != y {
            return i32::from(x) - i32::from(y);
        }
    }
    0
}
