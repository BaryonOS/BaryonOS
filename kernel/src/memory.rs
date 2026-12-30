//! Compiler memory intrinsics, explicitly implemented with instructions to prevent
//! optimizer-created recursive calls. All callers obey the C intrinsic contracts.
use core::arch::asm;

#[no_mangle]
pub unsafe extern "C" fn memcpy(
    dst: *mut core::ffi::c_void,
    src: *const core::ffi::c_void,
    n: usize,
) -> *mut core::ffi::c_void {
    let dst = dst.cast::<u8>();
    let src = src.cast::<u8>();
    // SAFETY: Caller supplies n readable/writable, valid nonoverlapping bytes;
    // x86 permits unaligned word accesses. Only n/8 complete words are copied,
    // then exactly n%8 bytes; neither side is touched beyond its valid range.
    // Separate count/tail registers cannot alias the early-clobbered RSI/RDI/RCX.
    unsafe {
        asm!("cld", "rep movsq", "mov rcx, {tail}", "rep movsb",
            tail = in(reg) n % 8,
            inout("rdi") dst => _, inout("rsi") src => _,
            inout("rcx") n / 8 => _, options(nostack));
    }
    dst.cast()
}

#[no_mangle]
pub unsafe extern "C" fn memset(
    dst: *mut core::ffi::c_void,
    value: i32,
    n: usize,
) -> *mut core::ffi::c_void {
    let dst = dst.cast::<u8>();
    let word = u64::from(value as u8) * 0x0101_0101_0101_0101;
    // SAFETY: Caller supplies n writable bytes. x86 permits unaligned stores;
    // complete words and the exact byte tail stay within n, including n = 0.
    unsafe {
        asm!("cld", "rep stosq", "mov rcx, {tail}", "rep stosb",
            tail = in(reg) n % 8,
            inout("rdi") dst => _, in("rax") word,
            inout("rcx") n / 8 => _, options(nostack));
    }
    dst.cast()
}

#[no_mangle]
pub unsafe extern "C" fn memmove(
    dst: *mut core::ffi::c_void,
    src: *const core::ffi::c_void,
    n: usize,
) -> *mut core::ffi::c_void {
    let dst = dst.cast::<u8>();
    let src = src.cast::<u8>();
    if n == 0 {
        return dst.cast();
    }
    if (dst as usize) <= (src as usize) {
        // SAFETY: Forward order is correct when dst precedes src, even with overlap.
        unsafe {
            asm!("cld", "rep movsb", inout("rdi") dst => _, inout("rsi") src => _, inout("rcx") n => _, options(nostack));
        }
    } else {
        // SAFETY: Valid ranges are required by the intrinsic contract. Starting
        // at the final byte and moving backwards preserves overlapping source.
        unsafe {
            asm!("std", "rep movsb", "cld", inout("rdi") dst.add(n - 1) => _,
                inout("rsi") src.add(n - 1) => _, inout("rcx") n => _, options(nostack));
        }
    }
    dst.cast()
}

#[no_mangle]
pub unsafe extern "C" fn memcmp(
    a: *const core::ffi::c_void,
    b: *const core::ffi::c_void,
    n: usize,
) -> i32 {
    let a = a.cast::<u8>();
    let b = b.cast::<u8>();
    // SAFETY: Clear the direction flag even for an empty range; no memory is
    // accessed. The kernel ABI requires DF=0 on return.
    unsafe {
        asm!("cld", options(nomem, nostack));
    }
    let mut i = 0;
    while n - i >= 8 {
        let (x, y): (u64, u64);
        // SAFETY: i+8 <= n, so both exact eight-byte loads stay within the
        // caller's readable regions. Unaligned loads are valid on x86-64. Inline
        // instructions prevent optimizer-recognition/recursive memcmp calls.
        unsafe {
            asm!("mov {x}, qword ptr [{a}]", "mov {y}, qword ptr [{b}]",
                x = out(reg) x, y = out(reg) y,
                a = in(reg) a.add(i), b = in(reg) b.add(i),
                options(readonly, nostack, preserves_flags));
        }
        if x != y {
            // x86-64 is little endian. The least significant differing bit
            // identifies the FIRST differing byte in address order; comparing
            // whole words numerically would give the wrong lexicographic sign.
            let shift = (x ^ y).trailing_zeros() & !7;
            return i32::from((x >> shift) as u8) - i32::from((y >> shift) as u8);
        }
        i += 8;
    }
    while i < n {
        // SAFETY: Only the remaining 0..7 bytes are read. Volatile loads keep
        // this tail from becoming a recursive compiler-created memcmp call.
        let (x, y) = unsafe { (a.add(i).read_volatile(), b.add(i).read_volatile()) };
        if x != y {
            return i32::from(x) - i32::from(y);
        }
        i += 1;
    }
    0
}
