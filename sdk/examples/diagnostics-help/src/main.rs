#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! FR-A10 native shell around the host-tested diagnostics and help app. It
//! runs in a window-session app slot with the calculator's endpoint grants
//! only: control, registry, surface and input. It holds no journal, document,
//! volume, key, network, raw-input or display authority, so the diagnostics
//! tab truthfully reports that no diagnostics source was granted. A scoped
//! journal-read grant is a separate, reviewed step.

use nieuw_os_sdk_runtime::app_control;
#[path = "../../system/src/support.rs"]
mod support;
// The app-slot startup words are the window-session slot ABI; reuse its reader.
#[path = "../../calculator/src/bootstrap.rs"]
mod bootstrap;
mod input;

use bootstrap::{
    presentation::{end_turn_until_input, open, resize, Channels},
    Bootstrap,
};
use nieuw_os_diagnostics_help::App;
use nieuw_os_input_client::{AckOutcome, Peek};
use nieuw_os_sdk_runtime::{native, Outgoing, SendEndpoint};
use nieuw_os_surface_protocol::RESIZE_CONTROL;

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
    jne .Lhelp_bad_entry
    jmp help_main
.Lhelp_bad_entry:
    ud2
"#
);

fn fail(step: u64) -> ! {
    support::put(240, step);
    native::exit(1)
}
/// Only the window compositor supports these operations after authenticated INFO.
fn window_channels(mut channels: Channels) -> Channels {
    channels.input = channels.input.with_window_look_focus();
    channels
        .surface
        .enable_cursor()
        .unwrap_or_else(|_| fail(43));
    channels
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
fn control(config: &Bootstrap) -> Option<app_control::Command> {
    app_control::receive(
        config.control,
        config.init_pid,
        TAG,
        support::word(656) == 1,
        None,
    )
    .unwrap_or_else(|fault| fail(fault as u64))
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
pub extern "C" fn help_main() -> ! {
    let mut config = Bootstrap::read(support::word).unwrap_or_else(|| fail(2));
    support::open_language_file(|file| {
        nieuw_os_graphics::text::labels::open_languages(file).is_ok()
    });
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
    let channels = open(&config, window_session, POLLS).unwrap_or_else(|step| fail(step as u64));
    let Channels {
        mut input,
        mut surface,
        geometry,
    } = if window_session {
        window_channels(channels)
    } else {
        channels
    };
    let abi = native::abi_info().ok().and_then(|version| {
        nieuw_os_sdk_runtime::validate_abi(version).ok()?;
        Some(((version >> 32) as u32, version as u32))
    });
    let mut app = App::new_with_abi(geometry, config.scale, abi).unwrap_or_else(|_| fail(8));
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
        // Only authenticated init control may retire or replace an owner.
        if let Some(message) = control(&config) {
            match message.payload() {
                [5] | [12] if window_session || message.payload() == [5] => {
                    if !(input.close().is_ok() & surface.close().is_ok()) {
                        fail(10)
                    }
                    done(&config, message.payload() == [5]);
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
                // A pending size belongs to the old display, never to its replacement.
                [RESIZE_CONTROL] if window_session && (paused || lost) => {}
                [RESIZE_CONTROL] if window_session => {
                    // Without channels the app waits for a new display, as after a loss.
                    let next = resize(&mut config, &mut input, &mut surface, POLLS);
                    lost = next.is_none();
                    if let Some(next) = next {
                        // A live but invalid replacement cannot be repaired by waiting for input.
                        app.rebind(next.geometry).unwrap_or_else(|_| fail(66));
                        let next = window_channels(next);
                        (input, surface) = (next.input, next.surface);
                        (frame, next_tile, presented) = (0, 0, 0);
                        send(config.registry, RESIZE_CONTROL);
                    }
                }
                [8] if window_session && paused && support::word(656) == 1 => {
                    let next = Bootstrap::read(support::word).unwrap_or_else(|| fail(61));
                    if !config.accepts_replacement(&next) {
                        fail(62);
                    }
                    let channels =
                        open(&next, true, POLLS).unwrap_or_else(|step| fail(step.reopen_code()));
                    app.rebind(channels.geometry).unwrap_or_else(|_| fail(66));
                    let channels = window_channels(channels);
                    (input, surface) = (channels.input, channels.surface);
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
        // At most four input offers per turn, like the calculator slot.
        let mut input_empty = false;
        let mut handled_input = false;
        let mut shown = None;
        for _ in 0..4 {
            let offer = match input.peek_with_focus() {
                Ok((Peek::Empty, focus)) => {
                    shown = focus;
                    if let Some(focused) = focus {
                        app.set_visual_focus(focused).unwrap_or_else(|_| fail(33));
                    }
                    input_empty = true;
                    break;
                }
                Ok((Peek::Offer(offer), _)) => offer,
                Err(
                    nieuw_os_input_client::Error::Interrupted { protocol: None, .. }
                    | nieuw_os_input_client::Error::Closed,
                ) if window_session => {
                    lost = true;
                    break;
                }
                Err(_) => fail(30),
            };
            match input::apply(&mut app, &mut input, &offer) {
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
                    lost = true;
                    break;
                }
                Err(input::Error::Session(_)) => fail(31),
                Err(input::Error::App(_)) => fail(32),
            }
            handled_input = true;
        }
        // Superseded offers cancel hover. SUR1 sends only on a role change.
        if window_session && handled_input && !lost {
            match surface.set_cursor(app.cursor_role().wire()) {
                Ok(()) => {}
                Err(
                    nieuw_os_surface_protocol::client::Error::Interrupted { .. }
                    | nieuw_os_surface_protocol::client::Error::Closed,
                ) => lost = true,
                Err(_) => fail(44),
            }
        }
        // At most eight tile transactions; ACK only after the real COMMIT reply.
        for _ in 0..8 {
            if lost || app.semantics().presented {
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
            app.acknowledge(tile).unwrap_or_else(|_| fail(42));
            tiles += 1;
            next_tile += 1;
            if app.semantics().presented {
                frames += 1;
                presented = frame;
            }
        }
        let ready = !lost && app.semantics().presented && presented == app.generation();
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
        end_turn_until_input(ready && input_empty, config.control, &mut input, shown)
            .unwrap_or_else(|_| fail(97));
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    fail(99)
}
