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
#[allow(dead_code)] // `self_pid` is only needed for the later rebind ([8]) check.
mod bootstrap;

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
fn done(config: &Bootstrap) -> ! {
    send(config.registry, 3);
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
    let config = Bootstrap::read(support::word).unwrap_or_else(|| fail(2));
    send(config.registry, 1);
    let mut go = false;
    for _ in 0..POLLS {
        if let Some(message) = control(&config) {
            if message.payload() == [5] {
                config
                    .close_unstarted(native::close)
                    .unwrap_or_else(|_| fail(10));
                done(&config);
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
    if support::word(656) == 1 {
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
    loop {
        // At most four input offers per turn, like the calculator slot.
        for _ in 0..4 {
            let offer = match input.peek() {
                Ok(Peek::Empty) => break,
                Ok(Peek::Offer(offer)) => offer,
                Err(_) => fail(30),
            };
            match offer.event() {
                nieuw_os_input_client::Event::Key(_) => keys += 1,
                nieuw_os_input_client::Event::Mouse { .. } => mice += 1,
                _ => {}
            }
            // A closed viewer ignores further input; it never fails the slot.
            let _ = viewer.input(offer.event());
            match input.ack(&offer) {
                Ok(AckOutcome::Acknowledged) => acks += 1,
                Ok(AckOutcome::Superseded) => {
                    let _ = viewer.input(nieuw_os_input_client::Event::Cancel(
                        nieuw_os_input_client::CancelReason::Resync,
                    ));
                }
                Err(_) => fail(31),
            }
        }
        // At most eight tile transactions; ACK only after the real COMMIT reply.
        for _ in 0..8 {
            if viewer.state() != State::Ready || viewer.semantics().presented {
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
            surface
                .blit(frame, next_tile, r, &bytes[..r.bytes()])
                .unwrap_or_else(|_| fail(41));
            viewer.acknowledge(tile).unwrap_or_else(|_| fail(42));
            tiles += 1;
            next_tile += 1;
            if viewer.semantics().presented {
                frames += 1;
                presented = frame;
            }
        }
        let ready = viewer.semantics().presented && presented == viewer.generation();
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
        // shortcut: no detach/rebind ([7]/[8]) yet, so a compositor recovery
        // stops this app; add it before the recovery gate.
        let asked = control(&config).map(|message| message.payload() == [5]);
        if asked == Some(false) {
            fail(9)
        }
        // Init's [5] and the user's Escape (State::Closed) share one close path.
        if asked.is_some() || viewer.state() == State::Closed {
            let closed = input.close().is_ok() & surface.close().is_ok();
            let _ = viewer.close();
            if !closed {
                fail(10)
            }
            // After Escape the window is gone, but only init's [5] ends the
            // process: init's lifecycle has no app-initiated exit.
            if asked.is_none() {
                loop {
                    match control(&config) {
                        Some(message) if message.payload() == [5] => break,
                        Some(_) => fail(9),
                        None => native::yield_now().unwrap_or_else(|_| fail(97)),
                    }
                }
            }
            done(&config);
        }
        native::yield_now().unwrap_or_else(|_| fail(97));
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    fail(99)
}
