#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! TEST (#1717, step 2): stands for the process that will ask for every secret. It draws one
//! band, keeps the keys that it gets while it has the console, and lets Enter open the
//! "session" with a TEST call. It authenticates nobody.
#[path = "console.rs"]
mod console;
#[path = "../../system/src/support.rs"]
mod support;
use console::Channel;
use nieuw_os_display_client::{wire::Rectangle, DisplayClient, DisplaySource, NativeTransport};
use nieuw_os_input_client::{Binding, Event, Peek, Session};
use nieuw_os_sdk_runtime::{native, Handle, ReceiveEndpoint, SendEndpoint};
use ui_core::{KeyAction, PhysicalKey};

/// Public colour of the band, for the picture that the runner takes.
const BAND: u32 = nieuw_os_graphics::theme::ORBITAAL_DARK.accent;
/// Startup words with which the runner follows this process.
const SHOWN: u64 = 400;
const KEYS: u64 = 408;

/// The control of the memory search: what a sign-in page would keep, and the two messages in
/// which a key travels. It goes at the end of the turn.
static mut KEPT: [[u8; 64]; 3] = [[0; 64]; 3];
fn kept(at: usize, bytes: &[u8]) {
    // SAFETY: one thread, and the range is checked.
    unsafe {
        let row = &raw mut KEPT[at / 64];
        for (index, byte) in bytes.iter().enumerate() {
            (&raw mut (*row)[at % 64 + index]).write_volatile(*byte);
        }
    }
}
fn keep(count: u64, key: PhysicalKey) {
    kept((count % 64) as usize, &[key as u8]);
    kept(64, b"INP1\x01\0\x02\0");
    kept(64 + 32, &[0x25]);
    kept(128, b"INP1\x01\0\x30\x80");
    kept(128 + 40, &[1, 1, key as u8]);
}
fn forget() {
    for row in 0..3 {
        kept(row * 64, &[0; 64]);
    }
}

fn fail(code: u64) -> ! {
    support::put(488, code);
    native::exit(code)
}
fn handle(at: u64) -> Handle {
    Handle::from_raw(support::word(at)).unwrap_or_else(|_| fail(1))
}

#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start() -> ! {
    run()
}
// The section of `_start` holds one page.
#[inline(never)]
fn run() -> ! {
    if native::check_abi().is_err() || support::word(32) != u64::from_le_bytes(*b"NOSENTR1") {
        fail(1);
    }
    let mut session = None;
    let mut keys = 0u64;
    loop {
        if let Some((number, new)) = console::begin(true) {
            if new {
                forget();
                (session, keys) = (None, 0);
                support::put(KEYS, 0);
                match turn() {
                    Some(input) => {
                        session = Some(input);
                        support::put(SHOWN, number);
                    }
                    None => console::lose(),
                }
            }
        }
        if let Some(input) = &mut session {
            match read(input) {
                Ok(None) => {}
                Ok(Some(PhysicalKey::Enter)) => {
                    // A refusal means that a lock came first.
                    let _ = native::console_open_test();
                }
                // As many keys as came before this one choose who ends, and when.
                Ok(Some(PhysicalKey::F1)) => {
                    native::console_end_test(keys).unwrap_or_else(|_| fail(9));
                }
                Ok(Some(key)) => {
                    keep(keys, key);
                    keys += 1;
                    support::put(KEYS, keys);
                }
                Err(()) if console::over() => {
                    forget();
                    session = None;
                }
                Err(()) => fail(3),
            }
        }
        if let Err(attempt) = console::powerless(
            handle(48),
            &[SendEndpoint::from_handle(handle(56))],
            &[ReceiveEndpoint::from_handle(handle(64))],
            true,
        ) {
            fail(900 + attempt);
        }
        let now = native::monotonic_ticks().unwrap_or_else(|_| fail(2));
        if native::ipc_wait(&[], now + 2).is_err() {
            fail(4);
        }
    }
}
/// `None`: the turn ended again.
fn turn() -> Option<Session<Channel>> {
    let mut display = DisplayClient::new(NativeTransport, DisplaySource::from_handle(handle(48)));
    let geometry = match display.geometry() {
        Ok(geometry) => geometry,
        Err(_) if console::over() => return None,
        Err(_) => fail(5),
    };
    let mut pixels = [0u8; 1024];
    for pixel in pixels.as_chunks_mut::<4>().0 {
        *pixel = BAND.to_le_bytes();
    }
    for at in 0..geometry.width / 32 {
        let tile = Rectangle {
            x: at * 32,
            y: 0,
            width: 32,
            height: 8,
        };
        match display.blit(tile, &pixels) {
            Ok(_) => {}
            Err(_) if console::over() => return None,
            Err(_) => fail(6),
        }
    }
    let binding = Binding {
        epoch: support::word(80),
        service_pid: support::word(72),
        client_id: 101,
        width: geometry.width,
        height: geometry.height,
        send: SendEndpoint::from_handle(handle(56)),
        receive: ReceiveEndpoint::from_handle(handle(64)),
    };
    Some(Session::new(Channel, binding, 100_000).unwrap_or_else(|_| fail(7)))
}
/// The next key that went down.
fn read(input: &mut Session<Channel>) -> Result<Option<PhysicalKey>, ()> {
    loop {
        let Peek::Offer(offer) = input.peek().map_err(|_| ())? else {
            return Ok(None);
        };
        input.ack(&offer).map_err(|_| ())?;
        if let Event::Key(key) = offer.event() {
            if key.action == KeyAction::Press {
                return Ok(Some(key.key));
            }
        }
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    native::exit(99)
}
