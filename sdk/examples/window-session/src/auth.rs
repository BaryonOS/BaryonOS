#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! Resident AUTH principal for the opt-in lock-epoch profile. Only the sign-in profile
//! has a verifier, and an O2 grant; without those this process never asserts E1.
#[cfg(feature = "sign-in")]
mod auth_links;
#[cfg(any(feature = "sign-in", feature = "auth-tpm-test"))]
mod auth_tpm;
#[cfg(feature = "auth-tpm-test")]
mod auth_tpm_test;
#[path = "../../system/src/support.rs"]
mod support;
use nieuw_os_sdk_runtime::native;

/// A counter protects each account. `measure-index` would make it an index that can go back.
const _: () = assert!(*keyring_core::o2::records::EPOCH_INDICES.start() == 0x0100_B320);

#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start() -> ! {
    if native::check_abi().is_err() || native::auth_lock_epoch().is_err() {
        native::exit(1);
    }
    #[cfg(feature = "auth-tpm-test")]
    auth_tpm_test::run();
    #[cfg(feature = "sign-in")]
    auth_links::run();
    #[cfg(not(feature = "sign-in"))]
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
