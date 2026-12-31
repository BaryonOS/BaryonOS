#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! U04 S3: the assistive broker. The kernel binds it to one session and grants
//! `ASSIST_READ`; it holds nothing else and serves nothing yet. It never reads,
//! logs or forwards its own grant. In the product it starts with every session
//! and ends at the lock (kernel `window_reader.rs`).
//!
//! In the TEST leaf the session is a FIXTURE. The broker holds no `SESSION_OBSERVE`,
//! so its one `0xD5` call, with its only handle (pinned by the kernel manifest),
//! must be refused with `Type`; the kernel judges that outcome itself.
// The startup page and memory intrinsics only; the broker reads no word.
#[allow(dead_code)]
#[path = "../../system/src/support.rs"]
mod support;
use nieuw_os_sdk_runtime::native;
#[cfg(feature = "assist-broker")]
use nieuw_os_sdk_runtime::Error;

#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start() -> ! {
    if native::check_abi().is_err() {
        native::exit(1);
    }
    #[cfg(feature = "assist-broker")]
    {
        const OWN_HANDLE: u64 = 1 << 32 | 1;
        const TYPE: i16 = -6;
        if native::assist_of(OWN_HANDLE, 0).err() != Some(Error::Kernel(TYPE)) {
            native::exit(4);
        }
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
