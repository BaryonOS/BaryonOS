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

use bootstrap::Bootstrap;
use core::{mem::MaybeUninit, ptr::addr_of_mut};
use nieuw_os_heap_allocator::UserAllocator;
use nieuw_os_image_codec::{Cancellation, Limits};
use nieuw_os_image_viewer::{Selection, State, Viewer};
use nieuw_os_input_client::{AckOutcome, Binding, NativeTransport, Peek, Session as Input};
use nieuw_os_sdk_runtime::{native, Outgoing, Received, SendEndpoint};
use nieuw_os_surface_protocol::client::Session as Surface;

const TAG: u64 = 0x5359_5354_454d_0001;
const POLLS: usize = 100_000;
const BACKGROUND: u32 = 0x0020_2020;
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
    let mut surface = Surface::new(
        NativeTransport,
        config.compositor_pid,
        config.surface_epoch,
        config.surface_send,
        config.surface_receive,
        POLLS,
    )
    .unwrap_or_else(|_| fail(5));
    let geometry = surface.geometry().unwrap_or_else(|_| fail(6));
    let window_session = support::word(656) == 1;
    if window_session {
        // Window-session peer profile; enables solid letterbox tiles only.
        surface.enable_retained().unwrap_or_else(|_| fail(6));
    }
    let mut input = Input::new(
        NativeTransport,
        Binding {
            epoch: config.input_epoch,
            service_pid: config.policy_pid,
            client_id: config.input_client,
            width: geometry.width,
            height: geometry.height,
            send: config.input_send,
            receive: config.input_receive,
        },
        POLLS,
    )
    .unwrap_or_else(|_| fail(7));
    let mut viewer = Viewer::new(geometry, config.scale).unwrap_or_else(|_| fail(8));
    let load = viewer.begin(SELECTION).unwrap_or_else(|_| fail(20));
    viewer
        .decode(load, SELECTION, FIXTURE, LIMITS, &Cancellation::default())
        .unwrap_or_else(|_| fail(21));
    let (mut frame, mut next_tile) = (0u64, 0u64);
    let (mut frames, mut tiles, mut keys, mut mice, mut acks, mut presented) = (0, 0, 0, 0, 0, 0);
    let mut paused = false;
    let mut lost = false;
    loop {
        // Control precedes new RPCs: the supervisor may already have retired
        // the exact old leaves to unblock an in-flight call after peer death.
        if let Some(message) = control(&config) {
            if let Some(stop) = lifecycle::Stop::from_control(message.payload()) {
                lifecycle::stop(&mut viewer, &mut input, &mut surface).unwrap_or_else(|_| fail(10));
                done(&config, stop.notify_supervisor());
            }
            match message.payload() {
                [7] if window_session && !paused => {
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
                    let mut replacement_surface = Surface::new(
                        NativeTransport,
                        next.compositor_pid,
                        next.surface_epoch,
                        next.surface_send,
                        next.surface_receive,
                        POLLS,
                    )
                    .unwrap_or_else(|_| fail(63));
                    let geometry = replacement_surface.geometry().unwrap_or_else(|_| fail(64));
                    replacement_surface
                        .enable_retained()
                        .unwrap_or_else(|_| fail(64));
                    let mut replacement_input = Input::new(
                        NativeTransport,
                        Binding {
                            epoch: next.input_epoch,
                            service_pid: next.policy_pid,
                            client_id: next.input_client,
                            width: geometry.width,
                            height: geometry.height,
                            send: next.input_send,
                            receive: next.input_receive,
                        },
                        POLLS,
                    )
                    .unwrap_or_else(|_| fail(65));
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
            let tile = viewer
                .render_tile(next_tile, BACKGROUND, &mut pixels)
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
