#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! U04 S3 TEST leaf: the resident assistive broker. The kernel binds it to the
//! FIXTURE session and grants a manifest `ASSIST_READ`; it holds nothing else
//! and serves nothing yet. It never reads, logs or forwards its own grant.
// The startup page and memory intrinsics only; the broker reads no word.
#[allow(dead_code)]
#[path = "../../system/src/support.rs"]
mod support;
use nieuw_os_sdk_runtime::native;

#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start() -> ! {
    if native::check_abi().is_err() {
        native::exit(1);
    }
    loop {
        let now = native::monotonic_ticks().unwrap_or_else(|_| native::exit(2));
        if native::ipc_wait(&[], now.saturating_add(100)).is_err() {
            native::exit(3);
        }
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    native::exit(99)
}
