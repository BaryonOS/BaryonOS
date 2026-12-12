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
#[allow(dead_code)] // `self_pid` is only needed for the later rebind ([8]) check.
mod bootstrap;

use bootstrap::Bootstrap;
use core::{mem::MaybeUninit, ptr::addr_of_mut};
use nieuw_os_heap_allocator::UserAllocator;
use nieuw_os_input_client::{AckOutcome, Binding, Event, NativeTransport, Peek, Session as Input};
use nieuw_os_sdk_runtime::{native, Outgoing, Received, SendEndpoint};
use nieuw_os_surface_protocol::client::Session as Surface;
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
pub extern "C" fn table_main() -> ! {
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
        // Window-session peer profile; enables solid tiles only.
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
    let mut editor = Editor::sample().unwrap_or_else(|_| fail(8));
    let (width, height) = (
        u32::from(geometry.assigned.width),
        u32::from(geometry.assigned.height),
    );
    let tiles_per_frame = geometry.tiles();
    let (mut frame, mut next_tile, mut presented) = (0u64, 0u64, 0u64);
    let (mut frames, mut tiles, mut keys, mut mice, mut acks) = (0, 0, 0, 0, 0);
    loop {
        // At most four input offers per turn, like the calculator slot.
        for _ in 0..4 {
            let offer = match input.peek() {
                Ok(Peek::Empty) => break,
                Ok(Peek::Offer(offer)) => offer,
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
                Err(_) => fail(31),
            }
        }
        // At most eight tile transactions; a frame counts only after every
        // tile of the same generation got its real COMMIT reply.
        if frame != editor.generation() {
            frame = editor.generation();
            next_tile = 0;
        }
        if presented != frame {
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
                surface
                    .blit(frame, next_tile, r, &bytes[..r.bytes()])
                    .unwrap_or_else(|_| fail(41));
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
        support::put(400, u64::from(presented == editor.generation()));
        if let Some(message) = control(&config) {
            // shortcut: no detach/rebind ([7]/[8]) yet, so a compositor
            // recovery stops this app; add it before the recovery gate.
            if message.payload() != [5] {
                fail(9)
            }
            let closed = input.close().is_ok() & surface.close().is_ok();
            if !closed {
                fail(10)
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
