#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! U04 S3: the assistive broker. The kernel binds it to one session and grants
//! `ASSIST_READ`. It never reads, logs or forwards its own grant. In the product it
//! starts with every session and ends at the lock (kernel `window_reader.rs`), and holds
//! two handles more: to ask the screen, and for the answers. It asks for the view once,
//! checks it and forgets it: speech and braille are not built yet.
//!
//! In the TEST leaf the session is a FIXTURE. The broker holds no `SESSION_OBSERVE`,
//! so its one `0xD5` call, with its only handle (pinned by the kernel manifest),
//! must be refused with `Type`; the kernel judges that outcome itself.
#[allow(dead_code)]
#[path = "../../system/src/support.rs"]
mod support;
use nieuw_os_sdk_runtime::native;
#[cfg(not(feature = "assist-broker"))]
use nieuw_os_sdk_runtime::{Handle, Outgoing, ReceiveEndpoint, SendEndpoint, WaitCondition};
#[cfg(not(feature = "assist-broker"))]
use nieuw_os_window_session::{
    scene::sem1::MAX_SHELL_NODES,
    view::{Reading, ROOM, TAG},
};
#[cfg(not(feature = "assist-broker"))]
use ui_core::semantics::{decode, Node};

/// Startup words from the kernel: the handle to ask the screen, and that for its answers.
/// Then 1 from here when a whole view arrived: never what is in it.
#[cfg(not(feature = "assist-broker"))]
const ASK: u64 = 48;
#[cfg(not(feature = "assist-broker"))]
const ANSWERS: u64 = 56;
#[cfg(not(feature = "assist-broker"))]
const READ: u64 = 64;

/// Not on the stack, which is 64 KiB for everything.
#[cfg(not(feature = "assist-broker"))]
struct Room(core::cell::UnsafeCell<[u8; ROOM]>);
// SAFETY: One thread, and `_start` takes the only reference, once.
#[cfg(not(feature = "assist-broker"))]
unsafe impl Sync for Room {}
#[cfg(not(feature = "assist-broker"))]
static VIEW: Room = Room(core::cell::UnsafeCell::new([0; ROOM]));

/// Asks until a whole view came; `true` when it is valid. The screen does not answer while
/// it shows something that is not for this process, or that it cannot describe.
#[cfg(not(feature = "assist-broker"))]
fn read(ask: SendEndpoint, answers: ReceiveEndpoint, room: &mut [u8]) -> bool {
    let mut reading = Reading::new(room);
    loop {
        if let Ok(request) = Outgoing::new(TAG, &reading.request()) {
            let _ = native::send(ask, &request);
        }
        let now = native::monotonic_ticks().unwrap_or_else(|_| native::exit(2));
        let answer = [WaitCondition::receive(answers)];
        let _ = native::ipc_wait(&answer, now.saturating_add(100));
        let taken = match native::receive(answers) {
            Ok(message) if message.tag() == TAG => reading.take(message.payload()).ok(),
            _ => None,
        };
        match taken {
            Some(Some(view)) => {
                let mut nodes = [Node::default(); MAX_SHELL_NODES];
                // The first node is the screen itself, so the bounds need no other limit.
                return decode(view, (u32::MAX, u32::MAX), &mut nodes).is_ok();
            }
            Some(None) => {}
            None => reading.again(),
        }
    }
}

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
        if native::assist_of(OWN_HANDLE, 0).err() != Some(nieuw_os_sdk_runtime::Error::Kernel(TYPE))
        {
            native::exit(4);
        }
    }
    #[cfg(not(feature = "assist-broker"))]
    if let [Ok(ask), Ok(answers)] = [ASK, ANSWERS].map(|at| Handle::from_raw(support::word(at))) {
        // SAFETY: The only reference to this static, in a process with one thread.
        let room = unsafe { &mut *VIEW.0.get() };
        let ask = SendEndpoint::from_handle(ask);
        if read(ask, ReceiveEndpoint::from_handle(answers), room) {
            support::put(READ, 1);
        }
        room.fill(0);
        core::hint::black_box(&room);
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
