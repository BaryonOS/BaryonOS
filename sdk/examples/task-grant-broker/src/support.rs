//! Explicit compatibility shim for the current fixed M6c startup page. It is
//! not a new OS bootstrap ABI and gives this app no ability to create handles.
use core::arch::global_asm;

use nieuw_os_sdk_runtime::{native, Outgoing, ReceiveEndpoint, Received, SendEndpoint};

const BUDGET: usize = 100_000;

/// Scheduler progress counter at offset 8; the kernel reads it on exit.
pub fn tick() {
    put(8, word(8).wrapping_add(1));
}

/// Receive one message, retrying only `EAGAIN` within a fixed budget.
pub fn receive(endpoint: ReceiveEndpoint) -> Result<Received, ()> {
    for _ in 0..BUDGET {
        tick();
        match native::receive(endpoint) {
            Ok(message) => return Ok(message),
            Err(error) if error.is_again() => native::yield_now().map_err(|_| ())?,
            Err(_) => return Err(()),
        }
    }
    Err(())
}

pub fn send(endpoint: SendEndpoint, tag: u64, payload: &[u8]) -> Result<(), ()> {
    let message = Outgoing::new(tag, payload).map_err(|_| ())?;
    for _ in 0..BUDGET {
        tick();
        match native::send(endpoint, &message) {
            Ok(()) => return Ok(()),
            Err(error) if error.is_again() => native::yield_now().map_err(|_| ())?,
            Err(_) => return Err(()),
        }
    }
    Err(())
}

pub(crate) const STARTUP: u64 = 0x4002_0000;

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

// Compiler-required memory intrinsics. Volatile scalar accesses prevent these
// definitions from being replaced by recursive calls to themselves.
#[no_mangle]
pub unsafe extern "C" fn memcpy(
    dst: *mut core::ffi::c_void,
    src: *const core::ffi::c_void,
    n: usize,
) -> *mut core::ffi::c_void {
    let dst = dst.cast::<u8>();
    let src = src.cast::<u8>();
    for i in 0..n {
        // SAFETY: C intrinsic caller guarantees n readable/writable bytes and
        // nonoverlap; no pointer outside those ranges is dereferenced.
        unsafe {
            dst.add(i).write_volatile(src.add(i).read_volatile());
        }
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
    let dst = dst.cast::<u8>();
    for i in 0..n {
        // SAFETY: Caller supplies n writable bytes.
        unsafe {
            dst.add(i).write_volatile(value as u8);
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
    for i in 0..n {
        // SAFETY: Caller supplies n readable bytes for both ranges.
        let (x, y) = unsafe { (a.add(i).read_volatile(), b.add(i).read_volatile()) };
        if x != y {
            return i32::from(x) - i32::from(y);
        }
    }
    0
}
