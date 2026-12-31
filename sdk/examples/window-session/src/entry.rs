#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! The process that asks for every secret (#1717, ADR-SECRET-ENTRY-20261231): the pages
//! before a session, in a program that holds no app, document, clipboard or network.
//! TEST until the sign-in service stands behind it: only the guest gets in, with a TEST
//! call, and it keeps the keys of a turn for the search of memory by the runner.
#[path = "console.rs"]
mod console;
#[path = "../../system/src/support.rs"]
mod support;
use console::Channel;
use core::{cell::UnsafeCell, mem::MaybeUninit, ops::Range};
use nieuw_os_display_client::{wire::Rectangle, DisplayClient, DisplaySource, NativeTransport};
use nieuw_os_input_client::{AckOutcome, Binding, Event, Peek, Session};
use nieuw_os_sdk_runtime::{native, Handle, ReceiveEndpoint, SendEndpoint};
use nieuw_os_window_session::front::Front;
use ui_core::{KeyAction, PhysicalKey};

/// The startup word with which the runner counts the keys of a turn.
const KEYS: u64 = 408;
/// So many tiles between two looks at the keyboard.
const TILES: usize = 32;
/// The clock on the page is looked at so often.
const CLOCK_TICKS: u64 = 6000;

/// Not on the stack, for the reason in main.rs.
struct Screen(UnsafeCell<MaybeUninit<Front>>);
// SAFETY: one thread, and `front` hands it out once.
unsafe impl Sync for Screen {}
static SCREEN: Screen = Screen(UnsafeCell::new(MaybeUninit::uninit()));
/// # Safety
/// Call this once.
#[inline(never)]
unsafe fn front(width: u32, height: u32) -> &'static mut Front {
    let front = Front::new(width, height, support::word(88) as u32).unwrap_or_else(|_| fail(8));
    // SAFETY: the caller promises that no other reference exists.
    unsafe { (*SCREEN.0.get()).write(front) }
}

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
    support::open_language_file(|file| {
        nieuw_os_graphics::text::labels::open_languages(file).is_ok()
    });
    let mut front: Option<&'static mut Front> = None;
    loop {
        let now = native::monotonic_ticks().unwrap_or_else(|_| fail(2));
        let mut held = 0..0;
        if let Some((_, true)) = console::begin(true) {
            held = turn(&mut front, now);
        }
        native::erase_stack();
        if !erased(held) {
            fail(11);
        }
        if let Err(attempt) = console::powerless(
            handle(48),
            &[SendEndpoint::from_handle(handle(56))],
            &[ReceiveEndpoint::from_handle(handle(64))],
            true,
        ) {
            fail(900 + attempt);
        }
        native::erase_stack();
        if native::ipc_wait(&[], now + 2).is_err() {
            fail(4);
        }
    }
}

/// One turn, from its first look to its end. What was typed is in the frame of this function
/// and below, for `erase_stack` in `run`, and in the two places that this empties. Gives where
/// the state of the turn was.
#[inline(never)]
fn turn(front: &mut Option<&'static mut Front>, mut now: u64) -> Range<usize> {
    forget();
    support::put(KEYS, 0);
    if let Some(front) = front.as_deref_mut() {
        renew(front, now);
    }
    let Some(mut turn) = Turn::begin() else {
        console::lose();
        return 0..0;
    };
    let front = front.get_or_insert_with(|| {
        // SAFETY: only the first turn finds no screen.
        let front = unsafe { self::front(turn.width, turn.height) };
        front.turn(now);
        front
    });
    let mut keys = 0;
    // The session was opened, or the turn ended by itself.
    while !console::over() {
        match turn.pass(front, now, &mut keys) {
            Ok(false) => {}
            Err(code) if !console::over() => fail(code),
            Ok(true) | Err(_) => break,
        }
        let rest = if front.damage.has_pending() { 0 } else { 2 };
        if native::ipc_wait(&[], now + rest).is_err() {
            fail(4);
        }
        now = native::monotonic_ticks().unwrap_or_else(|_| fail(2));
    }
    forget();
    renew(front, now);
    let at = &raw const turn as usize;
    at..at + size_of::<Turn>()
}

/// The new state copies its unused bytes too, and those hold what the stack held.
fn renew(front: &mut Front, now: u64) {
    native::erase_stack();
    front.turn(now);
}

/// TEST: nothing is left where the state of a turn was, which held its last key. Inline and in
/// registers, because every call would write there again.
#[inline(always)]
fn erased(place: Range<usize>) -> bool {
    let mut words = place.len() / 8;
    // SAFETY: reads words of this process's only stack, which `turn` had in its frame.
    unsafe {
        core::arch::asm!(
            "2: test {words}, {words}",
            "jz 3f",
            "mov {word}, [{at}]",
            // Zero or all ones, see `erase_stack`.
            "inc {word}",
            "cmp {word}, 1",
            "ja 3f",
            "add {at}, 8",
            "dec {words}",
            "jmp 2b",
            "3:",
            words = inout(reg) words,
            at = inout(reg) place.start => _,
            word = out(reg) _,
            options(nostack, readonly),
        );
    }
    words == 0
}

/// What this process has only while the console is here.
struct Turn {
    display: DisplayClient<NativeTransport>,
    input: Session<Channel>,
    width: u32,
    height: u32,
    clock_at: u64,
}
impl Turn {
    /// `None`: the turn ended again.
    fn begin() -> Option<Self> {
        let mut display =
            DisplayClient::new(NativeTransport, DisplaySource::from_handle(handle(48)));
        let geometry = match display.geometry() {
            Ok(geometry) => geometry,
            Err(_) if console::over() => return None,
            Err(_) => fail(5),
        };
        let (width, height) = (geometry.width, geometry.height);
        let binding = Binding {
            epoch: support::word(80),
            service_pid: support::word(72),
            client_id: 101,
            width,
            height,
            send: SendEndpoint::from_handle(handle(56)),
            receive: ReceiveEndpoint::from_handle(handle(64)),
        };
        let input = Session::new(Channel, binding, 100_000).unwrap_or_else(|_| fail(7));
        Some(Self {
            display,
            input,
            width,
            height,
            clock_at: 0,
        })
    }
    /// Whether the session was opened. `Err`: the turn is over, or a fault with this number.
    // Not in the frame of `turn`, which stays as deep as it is.
    #[inline(never)]
    fn pass(&mut self, front: &mut Front, now: u64, keys: &mut u64) -> Result<bool, u64> {
        for _ in 0..8 {
            let Peek::Offer(offer) = self.input.peek().map_err(|_| 3u64)? else {
                break;
            };
            let known = self.input.ack(&offer).map_err(|_| 3u64)?;
            if known == AckOutcome::Superseded {
                continue;
            }
            if let Event::Key(key) = offer.event() {
                match key.key {
                    _ if key.action != KeyAction::Press => {}
                    PhysicalKey::Enter => {}
                    // As many keys as came before this one choose who ends, and when.
                    PhysicalKey::F1 => native::console_end_test(*keys).map_err(|_| 9u64)?,
                    key => {
                        keep(*keys, key);
                        *keys += 1;
                        support::put(KEYS, *keys);
                    }
                }
            }
            // TEST: this profile has no way to stop the computer from here.
            let _ = front.input(offer.event(), now);
        }
        let clock = (self.clock_at <= now).then(|| {
            self.clock_at = now + CLOCK_TICKS;
            native::wall_clock_utc().ok().map(|time| time.unix_seconds)
        });
        front.pass(now, clock);
        // shortcut: tiles go to the screen one by one; whole frames as in main.rs come with
        // the first profile that people see.
        for _ in 0..TILES {
            let Some(rect) = front.damage.next_tile() else {
                break;
            };
            let mut colors = [0u32; 256];
            front.render(rect, &mut colors).map_err(|_| 6u64)?;
            let length = (rect.width * rect.height * 4) as usize;
            let mut bytes = [0u8; 1024];
            for (color, to) in colors.iter().zip(bytes[..length].as_chunks_mut::<4>().0) {
                *to = color.to_le_bytes();
            }
            let tile = Rectangle {
                x: rect.x as u32,
                y: rect.y as u32,
                width: rect.width as u16,
                height: rect.height as u16,
            };
            self.display
                .blit(tile, &bytes[..length])
                .map_err(|_| 6u64)?;
        }
        if !front.opens() {
            return Ok(false);
        }
        if native::console_open_test().is_ok() {
            return Ok(true);
        }
        // A refusal means that a lock came first.
        renew(front, now);
        Ok(false)
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    native::exit(99)
}
