#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! U04 S3: the assistive broker. The kernel binds it to one session and grants
//! `ASSIST_READ`. It never reads, logs or forwards its own grant. In the product it
//! starts with every session and ends at the lock (kernel `window_reader.rs`), and holds
//! two handles more: to ask the screen, and for the answers. It asks for the view once,
//! checks it and forgets it: speech and braille are not built yet.
//!
//! With `app-trees` (TEST only) it then asks for the window of the application again and
//! again; see `window`.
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

/// TEST: reads the window of the application, keeps nothing of it, and writes down for
/// `tools/run_window_sign_in.py` what it got. The runner finds the words by their mark in
/// the memory of the virtual machine, and gives its orders there.
#[cfg(all(feature = "app-trees", not(feature = "assist-broker")))]
mod window {
    use super::*;
    use core::ptr::{addr_of_mut, read_volatile, write_volatile};
    use nieuw_os_window_session::view::place;
    use ui_core::semantics::{check, wire::ROOM, Error};

    #[repr(C, align(64))]
    struct Space {
        words: [u64; WORDS],
        room: [u8; ROOM],
    }
    struct Single(core::cell::UnsafeCell<Space>);
    // SAFETY: This process has one thread.
    unsafe impl Sync for Single {}
    static SPACE: Single = Single(core::cell::UnsafeCell::new(Space {
        words: [0; WORDS],
        room: [0; ROOM],
    }));
    const MARKED: u64 = u64::from_le_bytes(*b"SEM1READ");
    const WORDS: usize = 11;
    /// Where each word is; the runner has the same list.
    const MARK: usize = 0;
    const WHOLE: usize = 2;
    const WINDOW: usize = 3;
    const GENERATION: usize = 4;
    const LENGTH: usize = 5;
    const DIGEST: usize = 6;
    /// Answers that were refused, and that there is no window.
    const ENDED: usize = 7;
    /// 1 while it stops halfway a tree.
    const HALF: usize = 8;
    const ASKED: usize = 9;
    const ORDER: usize = 10;
    /// Orders: stop after the next first piece, and ask without waiting for an answer.
    const HOLD: u64 = 1;
    const FLOOD: u64 = 2;

    fn put(at: usize, value: u64) {
        assert!(at < WORDS);
        // SAFETY: In bounds of the static; only these two functions use the words.
        unsafe {
            write_volatile(
                addr_of_mut!((*SPACE.0.get()).words).cast::<u64>().add(at),
                value,
            )
        }
    }
    fn get(at: usize) -> u64 {
        assert!(at < WORDS);
        // SAFETY: As in `put`.
        unsafe { read_volatile(addr_of_mut!((*SPACE.0.get()).words).cast::<u64>().add(at)) }
    }
    fn rest(ticks: u64) {
        let now = native::monotonic_ticks().unwrap_or_else(|_| native::exit(2));
        let _ = native::ipc_wait(&[], now.saturating_add(ticks));
    }

    pub fn follow(ask: SendEndpoint, answers: ReceiveEndpoint) -> ! {
        put(MARK, MARKED);
        put(MARK + 1, !MARKED);
        // SAFETY: Only here, once: this does not return, and the words are apart.
        let room = unsafe { &mut *addr_of_mut!((*SPACE.0.get()).room) };
        let mut reading = Reading::of_window(room);
        loop {
            if let Ok(request) = Outgoing::new(TAG, &reading.request()) {
                if native::send(ask, &request).is_ok() {
                    put(ASKED, get(ASKED) + 1);
                }
            }
            if get(ORDER) == FLOOD {
                let _ = native::yield_now();
                continue;
            }
            let now = native::monotonic_ticks().unwrap_or_else(|_| native::exit(2));
            let _ = native::ipc_wait(&[WaitCondition::receive(answers)], now.saturating_add(100));
            let taken = match native::receive(answers) {
                Ok(message) if message.tag() == TAG => (reading.take(message.payload()))
                    .map(|whole| whole.map(|tree| (place(message.payload()), tree))),
                _ => Err(Error::Sequence),
            };
            match taken {
                Ok(None) => {
                    while get(ORDER) == HOLD {
                        put(HALF, 1);
                        rest(10);
                    }
                    put(HALF, 0);
                    continue;
                }
                Ok(Some(([window, generation], tree)))
                    if check(tree, (u32::MAX, u32::MAX)).is_ok() =>
                {
                    put(WINDOW, window);
                    put(GENERATION, generation);
                    put(LENGTH, tree.len() as u64);
                    // FNV-1a.
                    let digest = tree.iter().fold(0xcbf2_9ce4_8422_2325_u64, |sum, &byte| {
                        (sum ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
                    });
                    put(DIGEST, digest);
                    put(WHOLE, get(WHOLE) + 1);
                }
                // The tree that it had already.
                Err(Error::Stale) => {}
                _ => {
                    put(ENDED, get(ENDED) + 1);
                    put(LENGTH, 0);
                }
            }
            reading.again();
            // Answers to older requests. After the rest, or the one on its way would be taken for
            // the answer to the next request, and so on for ever.
            rest(10);
            while native::receive(answers).is_ok() {}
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
        #[cfg(feature = "app-trees")]
        window::follow(ask, ReceiveEndpoint::from_handle(answers));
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
