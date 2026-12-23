#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! A-FMT-1 step 1: the native format-app shell around the host-tested viewer.
//! It runs in the existing window-session app slot with the same six endpoint
//! grants as the calculator: no document, volume, key, network, raw-input or
//! display authority. The opened image is an embedded read-only fixture, not a
//! portal object; an object-only READ portal remains a separate open step.
extern crate alloc;

#[path = "../../system/src/support.rs"]
mod support;
// The app-slot startup words are the window-session slot ABI; reuse its reader.
#[path = "../../calculator/src/bootstrap.rs"]
mod bootstrap;
mod input;
mod lifecycle;
#[path = "../../window-session/src/rejoin.rs"]
mod rejoin;

use bootstrap::{
    presentation::{open, Channels},
    Bootstrap,
};
use core::{mem::MaybeUninit, ptr::addr_of_mut};
use nieuw_os_heap_allocator::UserAllocator;
use nieuw_os_image_codec::{Cancellation, Limits};
use nieuw_os_image_viewer::{Selection, State, Viewer};
use nieuw_os_input_client::{AckOutcome, Peek};
use nieuw_os_sdk_runtime::{native, Outgoing, Received, SendEndpoint};

const TAG: u64 = 0x5359_5354_454d_0001;
const POLLS: usize = 100_000;
const BACKGROUND: u32 = nieuw_os_graphics::theme::ORBITAAL_DARK.background;
/// Same bytes as the runner's host oracle (`alpha.png.rgba`); 128x96 RGBA8.
const FIXTURE: &[u8] = include_bytes!("../../../../services/image-codec/fixtures/alpha.png");
const SELECTION: Selection = Selection {
    object: 1,
    revision: 1,
    byte_budget: 64 * 1024,
    pixel_budget: 256 * 256,
};
const ARENA_BYTES: usize = 1 << 20;
const LIMITS: Limits = Limits {
    input_bytes: 64 * 1024,
    width: 4096,
    height: 4096,
    pixels: 256 * 256,
    // The codec's conservative admission estimate may not exceed the arena.
    work_bytes: ARENA_BYTES,
    metadata_bytes: 4096,
    png_chunks: 1024,
    jpeg_scans: 100,
};

#[global_allocator]
static ALLOCATOR: UserAllocator = UserAllocator::new();
// shortcut: fixed private BSS arena because this profile has no heap-growth
// syscall; size it per format app or move to heap_grow when the profile has it.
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
    jne .Lviewer_bad_entry
    jmp viewer_main
.Lviewer_bad_entry:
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
fn done(config: &Bootstrap, requested: bool) -> ! {
    if requested {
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
pub extern "C" fn viewer_main() -> ! {
    // SAFETY: ARENA is referenced only here, once, before any allocation; the
    // allocator takes exclusive ownership of this private RW/NX BSS range.
    let arena = unsafe { &mut *addr_of_mut!(ARENA) };
    ALLOCATOR.initialize(arena).unwrap_or_else(|_| fail(1));
    let mut config = Bootstrap::read(support::word).unwrap_or_else(|| fail(2));
    send(config.registry, 1);
    let mut go = false;
    for _ in 0..POLLS {
        if let Some(message) = control(&config) {
            if let Some(stop) = lifecycle::Stop::from_control(message.payload()) {
                config
                    .close_unstarted(native::close)
                    .unwrap_or_else(|_| fail(10));
                done(&config, stop.notify_supervisor());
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
        geometry,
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
    let mut viewer = Viewer::new(geometry, config.scale).unwrap_or_else(|_| fail(8));
    let load = viewer.begin(SELECTION).unwrap_or_else(|_| fail(20));
    viewer
        .decode(load, SELECTION, FIXTURE, LIMITS, &Cancellation::default())
        .unwrap_or_else(|_| fail(21));
    let (mut frame, mut next_tile) = (0u64, 0u64);
    let (mut frames, mut tiles, mut keys, mut mice, mut acks, mut presented) = (0, 0, 0, 0, 0, 0);
    let mut paused = false;
    let mut lost = false;
    let mut wait = bootstrap::RecoveryWait::default();
    loop {
        if (paused || lost) && wait.expired(native::monotonic_ticks().unwrap_or_else(|_| fail(96)))
        {
            fail(67);
        }
        // Control precedes new RPCs: the supervisor may already have retired
        // the exact old leaves to unblock an in-flight call after peer death.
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
            if let Some(stop) = lifecycle::Stop::from_control(op) {
                lifecycle::stop(&mut viewer, &mut input, &mut surface).unwrap_or_else(|_| fail(10));
                done(&config, stop.notify_supervisor());
            }
            match op {
                // Init was already sent the pause acknowledgement. A repeated
                // pause cannot retire twice or extend the recovery deadline.
                [7] if window_session && paused => {}
                [7] if window_session => {
                    lifecycle::pause(&mut viewer, &mut input, &mut surface)
                        .unwrap_or_else(|_| fail(60));
                    paused = true;
                    lost = false;
                    presented = 0;
                    support::put(400, 0);
                    send(config.registry, 7);
                    continue;
                }
                [8] if window_session && paused => {
                    let next = Bootstrap::read(support::word).unwrap_or_else(|| fail(61));
                    lifecycle::replacement(&config, &next).unwrap_or_else(|_| fail(62));
                    let Ok(Channels {
                        input: mut replacement_input,
                        surface: mut replacement_surface,
                        geometry,
                    }) = open(&next, true, POLLS)
                    else {
                        send(config.registry, 7);
                        continue;
                    };
                    if lifecycle::resume(&mut viewer, &next, geometry, replacement_input.binding())
                        .is_err()
                    {
                        let _ = replacement_input.close();
                        let _ = replacement_surface.close();
                        fail(66)
                    }
                    input = replacement_input;
                    surface = replacement_surface;
                    config = next;
                    wait = bootstrap::RecoveryWait::default();
                    paused = false;
                    lost = false;
                    frame = 0;
                    next_tile = 0;
                    presented = 0;
                    send(config.registry, 8);
                    continue;
                }
                _ => fail(9),
            }
        }
        // At most four input offers per turn, like the calculator slot.
        for _ in 0..4 {
            if paused || lost {
                break;
            }
            let offer = match input.peek() {
                Ok(Peek::Empty) => break,
                Ok(Peek::Offer(offer)) => offer,
                Err(
                    nieuw_os_input_client::Error::Interrupted { protocol: None, .. }
                    | nieuw_os_input_client::Error::Closed,
                ) if window_session => {
                    viewer.detach_presentation().unwrap_or_else(|_| fail(32));
                    lost = true;
                    presented = 0;
                    break;
                }
                Err(_) => fail(30),
            };
            match input::apply(&mut viewer, &mut input, &offer) {
                Ok(AckOutcome::Acknowledged) => {
                    acks += 1;
                    match offer.event() {
                        nieuw_os_input_client::Event::Key(_) => keys += 1,
                        nieuw_os_input_client::Event::Mouse { .. } => mice += 1,
                        _ => {}
                    }
                }
                Ok(AckOutcome::Superseded) => {}
                Err(input::Error::Session(
                    nieuw_os_input_client::Error::Interrupted { protocol: None, .. }
                    | nieuw_os_input_client::Error::Closed,
                )) if window_session => {
                    viewer.detach_presentation().unwrap_or_else(|_| fail(32));
                    lost = true;
                    presented = 0;
                    break;
                }
                Err(_) => fail(31),
            }
            if viewer.state() == State::Closed {
                // Escape is an acknowledged user close. Release all owners and
                // exit; init observes the typed process exit, not an app word.
                lifecycle::stop(&mut viewer, &mut input, &mut surface).unwrap_or_else(|_| fail(10));
                done(&config, false);
            }
        }
        // At most eight tile transactions; ACK only after the real COMMIT reply.
        for _ in 0..8 {
            if paused || lost || viewer.state() != State::Ready || viewer.semantics().presented {
                break;
            }
            if frame != viewer.generation() {
                frame = viewer.generation();
                next_tile = 0;
            }
            let mut pixels = [0u32; 256];
            let background = if window_session {
                viewer.window_matte()
            } else {
                BACKGROUND
            };
            let tile = viewer
                .render_tile(next_tile, background, &mut pixels)
                .unwrap_or_else(|_| fail(40));
            let r = tile.rectangle();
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
                    viewer.detach_presentation().unwrap_or_else(|_| fail(32));
                    lost = true;
                    presented = 0;
                    break;
                }
                Err(_) => fail(41),
            }
            viewer.acknowledge(tile).unwrap_or_else(|_| fail(42));
            tiles += 1;
            next_tile += 1;
            if viewer.semantics().presented {
                frames += 1;
                presented = frame;
            }
        }
        let ready =
            !paused && !lost && viewer.semantics().presented && presented == viewer.generation();
        // Slot evidence words read by the kernel observer (calculator layout);
        // diagnostics only, never authority or a framebuffer oracle.
        support::put(400, 0);
        for (at, value) in [
            (408, frames),
            (416, tiles),
            (424, keys),
            (432, mice),
            (440, acks),
            (456, presented),
            (632, u64::from(config.scale)),
        ] {
            support::put(at, value);
        }
        support::put(400, u64::from(ready));
        native::yield_now().unwrap_or_else(|_| fail(97));
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    fail(99)
}
