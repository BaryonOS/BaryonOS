#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! A-FMT-1 table editor: the native format-app shell around the host-tested
//! table model. It runs in the existing window-session app slot with the same
//! six endpoint grants as the calculator: no document, volume, key, network,
//! raw-input or display authority. The table is a built-in sample labelled
//! "NOT SAVED"; open/save/reopen through document-session is not done yet.
extern crate alloc;

#[path = "../../system/src/support.rs"]
mod support;
// The app-slot startup words are the window-session slot ABI; reuse its reader.
#[path = "../../calculator/src/bootstrap.rs"]
mod bootstrap;
#[path = "../../window-session/src/rejoin.rs"]
mod rejoin;

use bootstrap::{
    presentation::{open, Channels},
    Bootstrap,
};
use core::{mem::MaybeUninit, ptr::addr_of_mut};
use nieuw_os_heap_allocator::UserAllocator;
use nieuw_os_input_client::{AckOutcome, Event, Peek};
use nieuw_os_sdk_runtime::{native, Outgoing, Received, SendEndpoint};
use nieuw_os_table_editor::{editor::Editor, render::Frame};

const TAG: u64 = 0x5359_5354_454d_0001;
const POLLS: usize = 100_000;
const ARENA_BYTES: usize = 512 * 1024;

#[global_allocator]
static ALLOCATOR: UserAllocator = UserAllocator::new();
// shortcut: fixed private BSS arena because this profile has no heap-growth
// syscall; NATIVE_LIMITS keep the table well inside it. Move to heap_grow
// when the profile has it.
static mut ARENA: [MaybeUninit<u8>; ARENA_BYTES] = [MaybeUninit::uninit(); ARENA_BYTES];

core::arch::global_asm!(
    r#"
.section .text.entry,"ax",@progbits
.global _start
_start:
    cld
    mov rax, rsp
    and eax, 15
    cmp eax, 8
    jne .Ltable_bad_entry
    jmp table_main
.Ltable_bad_entry:
    ud2
"#
);

fn fail(step: u64) -> ! {
    support::put(240, step);
    native::exit(1)
}
fn send(to: SendEndpoint, op: u8) {
    let message = Outgoing::new(TAG, &[op]).unwrap_or_else(|_| fail(90));
    for _ in 0..POLLS {
        match native::send(to, &message) {
            Ok(()) => return,
            Err(error) if error.is_again() => {
                let _ = native::yield_now();
            }
            Err(_) => fail(91),
        }
    }
    fail(92)
}
/// Only init may steer this app; any cap, other sender or shape is refused.
fn control(config: &Bootstrap) -> Option<Received> {
    match native::receive(config.control) {
        Ok(message) => {
            if message.cap_count() != 0 {
                let _ = native::close_received_caps(&message);
                fail(93)
            }
            if message.sender() != config.init_pid
                || message.tag() != TAG
                || message.payload().len() != 1
            {
                fail(94)
            }
            Some(message)
        }
        Err(error) if error.is_again() => None,
        Err(_) => fail(95),
    }
}
fn done(config: &Bootstrap, notify: bool) -> ! {
    if notify {
        send(config.registry, 3);
    }
    let control = native::close(config.control.handle());
    let registry = native::close(config.registry.handle());
    if control.is_err() || registry.is_err() {
        fail(11)
    }
    support::put(40, 1);
    native::exit(0)
}

#[no_mangle]
pub extern "C" fn table_main() -> ! {
    // SAFETY: ARENA is referenced only here, once, before any allocation; the
    // allocator takes exclusive ownership of this private RW/NX BSS range.
    let arena = unsafe { &mut *addr_of_mut!(ARENA) };
    ALLOCATOR.initialize(arena).unwrap_or_else(|_| fail(1));
    let mut config = Bootstrap::read(support::word).unwrap_or_else(|| fail(2));
    send(config.registry, 1);
    let mut go = false;
    for _ in 0..POLLS {
        if let Some(message) = control(&config) {
            if message.payload() == [5] || (support::word(656) == 1 && message.payload() == [12]) {
                config
                    .close_unstarted(native::close)
                    .unwrap_or_else(|_| fail(10));
                done(&config, message.payload() == [5]);
            }
            if message.payload() != [2] {
                fail(3)
            }
            go = true;
            break;
        }
        let _ = native::yield_now();
    }
    if !go {
        fail(4)
    }
    let window_session = support::word(656) == 1;
    let mut rejoined = false;
    let Channels {
        mut input,
        mut surface,
        mut geometry,
    } = loop {
        match open(&config, window_session, POLLS) {
            Ok(channels) => break channels,
            Err(step) if !window_session => fail(step as u64),
            Err(_) => {}
        }
        rejoin::next_group(|op| send(config.registry, op), || control(&config)).unwrap_or_else(
            |op| match op {
                5 | 12 => done(&config, op == 5),
                _ => fail(9),
            },
        );
        config = Bootstrap::read(support::word)
            .filter(|next| config.accepts_replacement(next))
            .unwrap_or_else(|| fail(62));
        rejoined = true;
    };
    if rejoined {
        send(config.registry, 8);
    }
    let mut editor = Editor::sample().unwrap_or_else(|_| fail(8));
    let (mut frame, mut next_tile, mut presented) = (0u64, 0u64, 0u64);
    let (mut frames, mut tiles, mut keys, mut mice, mut acks) = (0, 0, 0, 0, 0);
    let mut paused = false;
    let mut lost = false;
    let mut wait = bootstrap::RecoveryWait::default();
    loop {
        if (paused || lost) && wait.expired(native::monotonic_ticks().unwrap_or_else(|_| fail(96)))
        {
            fail(67);
        }
        // Only authenticated init control may retire or replace an owner.
        let message = control(&config);
        let gone = message.is_none()
            && window_session
            && !paused
            && rejoin::replaced(support::word, config.compositor_pid);
        if let Some(op) = message
            .as_ref()
            .map(Received::payload)
            .or(gone.then_some(&[7]))
        {
            match op {
                [5] | [12] if window_session || op == [5] => {
                    if !(input.close().is_ok() & surface.close().is_ok()) {
                        fail(10)
                    }
                    done(&config, op == [5]);
                }
                // Init was already sent the pause acknowledgement. A repeated
                // pause cannot retire twice or extend the recovery deadline.
                [7] if window_session && paused => {}
                [7] if window_session => {
                    if !(input.retire().is_ok() & surface.retire().is_ok()) {
                        fail(60)
                    }
                    paused = true;
                    support::put(400, 0);
                    send(config.registry, 7);
                }
                [8] if window_session && paused && support::word(656) == 1 => {
                    let next = Bootstrap::read(support::word).unwrap_or_else(|| fail(61));
                    if !config.accepts_replacement(&next) {
                        fail(62);
                    }
                    let Ok(channels) = open(&next, true, POLLS) else {
                        send(config.registry, 7);
                        continue;
                    };
                    geometry = channels.geometry;
                    surface = channels.surface;
                    input = channels.input;
                    config = next;
                    frame = 0;
                    next_tile = 0;
                    presented = 0;
                    wait = bootstrap::RecoveryWait::default();
                    paused = false;
                    lost = false;
                    send(config.registry, 8);
                }
                _ => fail(9),
            }
            continue;
        }
        if paused || lost {
            native::yield_now().unwrap_or_else(|_| fail(97));
            continue;
        }
        let (width, height) = (
            u32::from(geometry.assigned.width),
            u32::from(geometry.assigned.height),
        );
        let tiles_per_frame = geometry.tiles();
        // At most four input offers per turn, like the calculator slot.
        for _ in 0..4 {
            let offer = match input.peek() {
                Ok(Peek::Empty) => break,
                Ok(Peek::Offer(offer)) => offer,
                Err(
                    nieuw_os_input_client::Error::Interrupted { protocol: None, .. }
                    | nieuw_os_input_client::Error::Closed,
                ) if window_session => {
                    lost = true;
                    break;
                }
                Err(_) => fail(30),
            };
            match input.ack(&offer) {
                Ok(AckOutcome::Acknowledged) => {
                    acks += 1;
                    match offer.event() {
                        Event::Key(key) => {
                            keys += 1;
                            editor.key(key);
                        }
                        Event::Mouse { .. } => mice += 1,
                        _ => {}
                    }
                }
                // Focus/lifecycle cancellation: the editor keeps no pointer
                // or held-modifier state to cancel, and the draft stays open.
                Ok(AckOutcome::Superseded) => {}
                Err(
                    nieuw_os_input_client::Error::Interrupted { protocol: None, .. }
                    | nieuw_os_input_client::Error::Closed,
                ) if window_session => {
                    lost = true;
                    break;
                }
                Err(_) => fail(31),
            }
        }
        // At most eight tile transactions; a frame counts only after every
        // tile of the same generation got its real COMMIT reply.
        if frame != editor.generation() {
            frame = editor.generation();
            next_tile = 0;
        }
        if !lost && presented != frame {
            let view = Frame::new(&editor, width, height, config.scale);
            for _ in 0..8 {
                let r = geometry.rectangle(next_tile).unwrap_or_else(|_| fail(40));
                let mut pixels = [0u32; 256];
                view.tile(
                    r.x,
                    r.y,
                    u32::from(r.width),
                    u32::from(r.height),
                    &mut pixels,
                );
                let mut bytes = [0u8; 1024];
                for (pixel, chunk) in pixels.iter().zip(bytes[..r.bytes()].as_chunks_mut::<4>().0) {
                    chunk.copy_from_slice(&pixel.to_le_bytes());
                }
                match surface.blit(frame, next_tile, r, &bytes[..r.bytes()]) {
                    Ok(()) => {}
                    Err(
                        nieuw_os_surface_protocol::client::Error::Interrupted { .. }
                        | nieuw_os_surface_protocol::client::Error::Closed,
                    ) if window_session => {
                        lost = true;
                        break;
                    }
                    Err(_) => fail(41),
                }
                tiles += 1;
                next_tile += 1;
                if next_tile == tiles_per_frame {
                    frames += 1;
                    presented = frame;
                    break;
                }
            }
        }
        let (row, column) = editor.cursor();
        // Slot evidence words read by the kernel observer (calculator layout,
        // printed under its field names); diagnostics only, never authority.
        support::put(400, 0);
        for (at, value) in [
            (408, frames),
            (416, tiles),
            (424, keys),
            (432, mice),
            (440, acks),
            (456, presented),
            (464, editor.edits()),
            (472, editor.refusals()),
            (488, row as u64),
            (504, column as u64),
            (512, u64::from(editor.draft().is_some())),
            (520, editor.table().rows() as u64),
            (528, editor.table().columns() as u64),
            (632, u64::from(config.scale)),
        ] {
            support::put(at, value);
        }
        support::put(400, u64::from(!lost && presented == editor.generation()));
        native::yield_now().unwrap_or_else(|_| fail(97));
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    fail(99)
}
