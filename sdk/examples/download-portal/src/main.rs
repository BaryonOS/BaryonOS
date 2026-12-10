#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! FR-A05 interim native shell around the host-tested download portal. It
//! runs in a window-session app slot with the calculator's endpoint grants
//! only: control, registry, surface and input. It holds no NET1 session and
//! no save portal, so a fetch request truthfully ends as "no network right".
//! The NET1 destination grant (B review) and S's save step are separate,
//! reviewed steps; the library already maps their outcomes.

#[path = "../../system/src/support.rs"]
mod support;
// The app-slot startup words are the window-session slot ABI; reuse its reader.
#[path = "../../calculator/src/bootstrap.rs"]
#[allow(dead_code)] // `self_pid` is only needed for the later rebind ([8]) check.
mod bootstrap;

use bootstrap::Bootstrap;
use nieuw_os_download_portal::{Action, App, Failure};
use nieuw_os_input_client::{AckOutcome, Binding, NativeTransport, Peek, Session as Input};
use nieuw_os_sdk_runtime::{native, Outgoing, Received, SendEndpoint};
use nieuw_os_surface_protocol::client::Session as Surface;

const TAG: u64 = 0x5359_5354_454d_0001;
const POLLS: usize = 100_000;

core::arch::global_asm!(
    r#"
.section .text.entry,"ax",@progbits
.global _start
_start:
    cld
    mov rax, rsp
    and eax, 15
    cmp eax, 8
    jne .Lportal_bad_entry
    jmp portal_main
.Lportal_bad_entry:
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
pub extern "C" fn portal_main() -> ! {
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
        // Window-session peer profile; enables retained tiles only.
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
    let mut app = App::new(geometry, config.scale).unwrap_or_else(|_| fail(8));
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
            match app.input(offer.event()).unwrap_or_else(|_| fail(32)) {
                // No NET1 session in this slot: refuse, never fake a fetch.
                Action::Fetch => app.failed(Failure::Denied).unwrap_or_else(|_| fail(34)),
                // Nothing is ever fetched here, so there is nothing to save or drop.
                Action::Save => fail(35),
                Action::None | Action::Discard => {}
            }
            match input.ack(&offer) {
                Ok(AckOutcome::Acknowledged) => acks += 1,
                Ok(AckOutcome::Superseded) => {
                    app.input(nieuw_os_input_client::Event::Cancel(
                        nieuw_os_input_client::CancelReason::Resync,
                    ))
                    .unwrap_or_else(|_| fail(33));
                }
                Err(_) => fail(31),
            }
        }
        // At most eight tile transactions; ACK only after the real COMMIT reply.
        for _ in 0..8 {
            if app.semantics().presented {
                break;
            }
            if frame != app.generation() {
                frame = app.generation();
                next_tile = 0;
            }
            let mut pixels = [0u32; 256];
            let tile = app
                .render_tile(next_tile, &mut pixels)
                .unwrap_or_else(|_| fail(40));
            let r = tile.rectangle();
            let mut bytes = [0u8; 1024];
            for (pixel, chunk) in pixels.iter().zip(bytes[..r.bytes()].as_chunks_mut::<4>().0) {
                chunk.copy_from_slice(&pixel.to_le_bytes());
            }
            surface
                .blit(frame, next_tile, r, &bytes[..r.bytes()])
                .unwrap_or_else(|_| fail(41));
            app.acknowledge(tile).unwrap_or_else(|_| fail(42));
            tiles += 1;
            next_tile += 1;
            if app.semantics().presented {
                frames += 1;
                presented = frame;
            }
        }
        let ready = app.semantics().presented && presented == app.generation();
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
        if let Some(message) = control(&config) {
            // shortcut: no detach/rebind ([7]/[8]) yet, so a compositor
            // recovery stops this app; add it before the recovery gate.
            if message.payload() != [5] {
                fail(9)
            }
            if !(input.close().is_ok() & surface.close().is_ok()) {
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
