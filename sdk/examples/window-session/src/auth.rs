#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! Resident AUTH principal for the opt-in lock-epoch profile. No verifier
//! or O2 grant is present, so this process never asserts E1.
#[path = "../../system/src/support.rs"]
mod support;
use nieuw_os_sdk_runtime::native;

#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start() -> ! {
    if native::check_abi().is_err() || native::auth_lock_epoch().is_err() {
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
