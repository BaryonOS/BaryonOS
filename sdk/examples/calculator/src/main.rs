#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! Actual CPL3 executable. Only six endpoint grants, no document/Key/network/
//! raw-input/display grant, host backend, heap allocator or prepared results.
#[path = "../../system/src/support.rs"]
mod support;
#[path = "../../window-session/src/probe.rs"]
mod window_probe;
use nieuw_os_calculator::{app::App, bootstrap::Bootstrap, idle};
use nieuw_os_input_client::{Binding, NativeTransport, Session as Input};
use nieuw_os_sdk_runtime::{native, Outgoing, Received, SendEndpoint};
use nieuw_os_surface_protocol::{
    client::Session as Surface, Geometry, RESIZE_CONTROL, RESIZE_EPOCH,
};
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
    jne .Lcalculator_bad_entry
    jmp calculator_main
.Lcalculator_bad_entry:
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
/// The grants of a replaced display. Everything else stays as it was.
#[inline(never)]
fn replacement(config: &Bootstrap) -> Bootstrap {
    let next = Bootstrap::read(support::word).unwrap_or_else(|| fail(14));
    if next.registry != config.registry
        || next.control != config.control
        || next.self_pid != config.self_pid
        || next.init_pid != config.init_pid
        || next.compositor_pid == config.compositor_pid
    {
        fail(15);
    }
    next
}
/// Failure code `code` when it does not open, `code + 1` without a geometry.
#[inline(never)]
fn open_surface(
    config: &Bootstrap,
    code: u64,
) -> Result<(Surface<NativeTransport>, Geometry), u64> {
    let mut surface = Surface::new(
        NativeTransport,
        config.compositor_pid,
        config.surface_epoch,
        config.surface_send,
        config.surface_receive,
        POLLS,
    )
    .map_err(|_| code)?;
    let geometry = surface.geometry().map_err(|_| code + 1)?;
    Ok((surface, geometry))
}
#[inline(never)]
fn open_input(config: &Bootstrap, geometry: Geometry, code: u64) -> Input<NativeTransport> {
    Input::new(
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
    .unwrap_or_else(|_| fail(code))
}
fn done(config: &Bootstrap, supervisor_stop: bool) -> ! {
    if supervisor_stop {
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
pub extern "C" fn calculator_main() -> ! {
    let idle_mode = native::abi_info()
        .ok()
        .and_then(idle::Mode::from_abi)
        .unwrap_or_else(|| fail(1));
    let mut config = Bootstrap::read(support::word).unwrap_or_else(|| fail(2));
    support::open_language_file(|file| {
        nieuw_os_graphics::text::labels::open_languages(file).is_ok()
    });
    send(config.registry, 1);
    let mut go = false;
    for _ in 0..POLLS {
        if let Some(message) = control(&config) {
            if message.payload() == [5] {
                config
                    .close_unstarted(native::close)
                    .unwrap_or_else(|_| fail(10));
                done(&config, true);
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
    let (mut surface, geometry) = open_surface(&config, 5).unwrap_or_else(|code| fail(code));
    if support::word(664) == 1 {
        let count = window_probe::run(
            &mut surface,
            config.input_send,
            config.input_receive,
            config.compositor_pid,
            config.input_epoch,
            config.input_client,
        )
        .unwrap_or_else(|e| fail(80 + e.code()));
        support::put(672, count);
    }
    let window_session = support::word(656) == 1;
    let input = open_input(&config, geometry, 7);
    let input = if window_session {
        input.with_window_theme()
    } else {
        input
    };
    let mut app = App::new(input, surface, geometry, config.scale).unwrap_or_else(|_| fail(8));
    app.enable_clipboard();
    if window_session {
        app.enable_retained().unwrap_or_else(|_| fail(8));
        app.enable_cursor().unwrap_or_else(|_| fail(20));
    }
    let mut paused = false;
    loop {
        if !paused {
            match app.step() {
                Err(
                    nieuw_os_calculator::app::Error::Counter
                    | nieuw_os_calculator::app::Error::Binding,
                ) => fail(12),
                Err(nieuw_os_calculator::app::Error::Surface(_)) if !window_session => fail(12),
                _ => {}
            }
        }
        let e = app.evidence();
        let model = app.model();
        // Diagnostic only, never a security/integrity primitive. The probe
        // observer binds this to the real retained expression, beyond length.
        let expression_sum = model
            .expression()
            .bytes()
            .fold(0xcbf29ce484222325u64, |sum, byte| {
                (sum ^ u64::from(byte)).wrapping_mul(0x100000001b3)
            });
        support::put(400, 0);
        for (at, value) in [
            (408, e.frames),
            (416, e.tiles),
            (424, e.keys),
            (432, e.mice),
            (440, e.input_acks),
            (448, e.errors),
            (456, e.presented_generation),
            (464, model.evaluations()),
            (472, model.failures()),
            (480, model.expression().len() as u64),
            (488, u64::from(model.current())),
            (496, u64::from(model.answer().is_some_and(|a| a.rounded))),
            (504, model.caret() as u64),
            (512, u64::from(model.active())),
            (632, u64::from(config.scale)),
            (680, expression_sum),
        ] {
            support::put(at, value);
        }
        let raw = model
            .answer()
            .map_or(0, |answer| answer.value.raw())
            .to_le_bytes();
        support::put(520, u64::from_le_bytes(raw[..8].try_into().unwrap()));
        support::put(528, u64::from_le_bytes(raw[8..].try_into().unwrap()));
        support::put(536, u64::from(model.answer().is_some()));
        support::put(400, u64::from(e.ready));
        let message = control(&config);
        let control_empty = message.is_none();
        if let Some(message) = message {
            if window_session && message.payload() == [7] && !paused {
                app.detach_presentation().unwrap_or_else(|_| fail(13));
                paused = true;
                send(config.registry, 7);
                continue;
            }
            // RESIZE_CONTROL is another window size: the same display and endpoints, a later
            // epoch. A display that ends meanwhile is replaced through [7] and [8].
            let resized = message.payload() == [RESIZE_CONTROL];
            if window_session && (resized && !paused || message.payload() == [8] && paused) {
                let old = config;
                if resized {
                    if !app.release_presentation() {
                        continue;
                    }
                    config.surface_epoch += RESIZE_EPOCH;
                    config.input_epoch += RESIZE_EPOCH;
                } else {
                    config = replacement(&config);
                }
                let (mut surface, geometry) = match open_surface(&config, 16) {
                    Ok(opened) => opened,
                    // shortcut: without a surface the app keeps its work but draws no
                    // more until the display is replaced; ask init for a new one then.
                    Err(_) if resized => continue,
                    Err(code) => fail(code),
                };
                if !resized && support::word(664) == 1 {
                    let stale = window_probe::stale(&[
                        old.input_send.handle(),
                        old.input_receive.handle(),
                        old.surface_send.handle(),
                        old.surface_receive.handle(),
                    ])
                    .unwrap_or_else(|e| fail(80 + e.code()));
                    let refused = window_probe::run(
                        &mut surface,
                        config.input_send,
                        config.input_receive,
                        config.compositor_pid,
                        config.input_epoch,
                        config.input_client,
                    )
                    .unwrap_or_else(|e| fail(80 + e.code()));
                    let count = support::word(672)
                        .checked_add(stale + refused)
                        .unwrap_or_else(|| fail(98));
                    support::put(672, count);
                }
                let input = open_input(&config, geometry, 18);
                let bound = app.rebind_presentation(input.with_window_theme(), surface, geometry);
                if bound.is_err() && !resized {
                    fail(19);
                }
                paused = false;
                send(config.registry, if resized { RESIZE_CONTROL } else { 8 });
                continue;
            }
            if message.payload() == [12] {
                // Authenticated init UI-close, not a supervisor STOP or Escape.
                app.stop_clean().unwrap_or_else(|_| fail(10));
                done(&config, false);
            }
            if message.payload() != [5] {
                fail(9)
            }
            app.stop_clean().unwrap_or_else(|_| fail(10));
            done(&config, true);
        }
        if idle_mode == idle::Mode::Wait && !paused && control_empty && app.can_idle() {
            let now = native::monotonic_ticks().unwrap_or_else(|_| fail(96));
            let poll = idle::Poll::new(now, config.control).unwrap_or_else(|| fail(96));
            poll.park(native::ipc_wait).unwrap_or_else(|_| fail(97));
        } else {
            native::yield_now().unwrap_or_else(|_| fail(97));
        }
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    fail(99)
}
