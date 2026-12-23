#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! Real CPL3 adapter. Only IPC endpoints are owned here; the compositor owns
//! display, the isolated source owns raw PS/2, the volume service owns disk.
#[path = "../../system/src/support.rs"]
mod support;
#[path = "../../window-session/src/probe.rs"]
mod window_probe;
use core::{arch::global_asm, cell::UnsafeCell, mem::MaybeUninit};
use nieuw_os_catalog_client::NativeTransport;
use nieuw_os_document_session::{
    volume::{Buffers, Error as StorageError, VolumeSession},
    EditMode,
};
use nieuw_os_input_client::{Binding, Session as Input};
use nieuw_os_materiaal::{controller::Controller, Viewport};
use nieuw_os_materiaal_app::{
    bootstrap::{Bootstrap, Projects},
    idle, App, Evidence, Observation,
};
use nieuw_os_sdk_runtime::{
    native,
    peer::{Peer, Storage},
    NativeReplyWait, Outgoing, ReceiveEndpoint, Received, SendEndpoint,
};
use nieuw_os_surface_protocol::{client::Session as Surface, Geometry};

const TAG: u64 = 0x5359_5354_454d_0001;
const POLL: usize = 100_000;
const CAPACITY: usize = 64 * 1024;
struct CallerBuffers(UnsafeCell<[[u8; CAPACITY]; 3]>);
// SAFETY: Single application thread, acquired once in the nonreturning entry.
// Kernel preemption switches private address spaces and never reenters Rust.
unsafe impl Sync for CallerBuffers {}
#[no_mangle]
static materiaal_document_buffers: CallerBuffers =
    CallerBuffers(UnsafeCell::new([[0; CAPACITY]; 3]));
// Damage tiles live outside the 64 KiB user stack, like the document buffers.
struct DamageTiles(UnsafeCell<[u64; nieuw_os_materiaal_app::DAMAGE_TILES]>);
// SAFETY: Same single-thread, acquire-once rule as `CallerBuffers`.
unsafe impl Sync for DamageTiles {}
static MATERIAAL_DAMAGE: DamageTiles =
    DamageTiles(UnsafeCell::new([0; nieuw_os_materiaal_app::DAMAGE_TILES]));

type FilesApp = App<'static, NativeTransport, NativeTransport, NativeReplyWait>;
// The app takes more than half of the user stack, so it is not on it.
struct AppMemory(UnsafeCell<MaybeUninit<FilesApp>>);
// SAFETY: Same single-thread, acquire-once rule as `CallerBuffers`.
unsafe impl Sync for AppMemory {}
static APP: AppMemory = AppMemory(UnsafeCell::new(MaybeUninit::uninit()));

global_asm!(
    r#"
.section .text.entry,"ax",@progbits
.global _start
_start:
    cld
    // Kernel C-entry RSP is STACK_END-8. Do not push another return address.
    mov rax, rsp
    and eax, 15
    cmp eax, 8
    jne .Lmateriaal_bad_entry_alignment
    jmp materiaal_main
.Lmateriaal_bad_entry_alignment:
    ud2
"#
);

fn fail(code: u64) -> ! {
    support::put(240, code);
    native::exit(1)
}
fn tick() {
    let next = support::word(8).checked_add(1).unwrap_or_else(|| fail(98));
    support::put(8, next);
}
fn send(to: SendEndpoint, operation: u8) {
    let outgoing = Outgoing::new(TAG, &[operation]).unwrap_or_else(|_| fail(90));
    for _ in 0..POLL {
        tick();
        match native::send(to, &outgoing) {
            Ok(()) => return,
            Err(e) if e.is_again() => {
                let _ = native::yield_now();
            }
            Err(_) => fail(91),
        }
    }
    fail(92)
}
fn control(config: &Bootstrap) -> Option<Received> {
    match native::receive(config.control_receive) {
        Ok(message) => {
            if message.cap_count() != 0 {
                let _ = native::close_received_caps(&message);
                fail(93);
            }
            if message.sender() != config.init_pid
                || message.tag() != TAG
                || message.payload().len() != 1
            {
                fail(94);
            }
            Some(message)
        }
        Err(e) if e.is_again() => None,
        Err(_) => fail(95),
    }
}
/// Failure code `code` when it does not open, `code + 1` without a geometry.
#[inline(never)]
fn open_surface(config: &Bootstrap, abi: u64, code: u64) -> (Surface<NativeReplyWait>, Geometry) {
    let mut surface = Surface::new(
        NativeReplyWait::new(abi),
        config.compositor_pid,
        config.surface_epoch,
        config.surface_send,
        config.surface_receive,
        POLL,
    )
    .unwrap_or_else(|_| fail(code));
    let geometry = surface.geometry().unwrap_or_else(|_| fail(code + 1));
    (surface, geometry)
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
        POLL,
    )
    .unwrap_or_else(|_| fail(code))
}
#[inline(never)]
fn open_volume(config: &Bootstrap, code: u64) -> VolumeSession<NativeTransport> {
    let (send, receive) = (config.document_send, config.document_receive);
    connect(config.document_epoch, config.volume_pid, send, receive).unwrap_or_else(|_| fail(code))
}
#[inline(never)]
fn connect(
    epoch: u64,
    pid: u64,
    send: SendEndpoint,
    receive: ReceiveEndpoint,
) -> Result<VolumeSession<NativeTransport>, StorageError> {
    VolumeSession::new(NativeTransport, epoch, pid, 0, send, receive, POLL)
}
#[inline(never)]
fn publish(e: Evidence, observation: Observation, batch_ticks: u64) {
    // Single CPU: the kernel may observe at a preemption boundary. Publish
    // Ready last, so a partially updated group cannot certify a new snapshot.
    support::put(400, 0);
    for (offset, value) in [
        (408, e.frames),
        (416, e.tiles),
        (424, e.keys),
        (432, e.mice),
        (440, e.saved_revision),
        (448, e.saved_bytes),
        (456, e.saved_checksum),
        (464, e.input_acks),
        (472, e.errors),
        (480, e.save_acks),
        (488, e.superseded),
        (504, observation.screen),
        (512, u64::from(observation.dirty)),
        (520, observation.draft_length),
        (528, observation.draft_checksum),
        (536, observation.object),
        (624, e.presented_generation),
        (632, observation.scale),
        (640, e.f12_presses),
        // R02 L1 B3: longest batched commit, in monotonic ticks.
        (680, batch_ticks),
        (688, e.saved_object),
    ] {
        support::put(offset, value);
    }
    support::put(400, u64::from(e.ready));
}

/// Without a service every request ends at once, and nothing is sent.
fn project_client(p: Projects) -> byuf_client::Client<NativeTransport> {
    let nobody = SendEndpoint::from_handle(p.receive.handle());
    let send = p.service.send().unwrap_or(nobody);
    byuf_client::Client::new(NativeTransport, p.service.pid(), send, p.receive, POLL)
}

/// Stands in for another writer: a session of its own saves over the open file,
/// between the first new edit and the next save. The volume service decides.
#[cfg(feature = "test-save-conflict")]
#[inline(never)]
fn save_from_elsewhere(config: &Bootstrap, object: u64) {
    let volume = open_volume(config, 30);
    let (mut draft, mut original, mut staging) = ([0; 64], [0; 64], [0; 64]);
    let mut other = nieuw_os_document_session::volume::DocumentSession::new(
        volume,
        EditMode::ReadWrite,
        Buffers {
            draft: &mut draft,
            original: &mut original,
            staging: &mut staging,
        },
    )
    .unwrap_or_else(|_| fail(31));
    other.open(object).unwrap_or_else(|_| fail(32));
    other
        .replace_contents(b"from elsewhere")
        .unwrap_or_else(|_| fail(33));
    let _ = other.save().unwrap_or_else(|_| fail(34));
}

/// The conflict fixture never runs in a window session; without the probe it fits its code limit.
const WINDOW_PROBE: bool = cfg!(not(feature = "test-save-conflict"));

#[inline(never)]
fn open_controller(config: &Bootstrap, viewport: Viewport) -> Controller<'static, NativeTransport> {
    let volume = open_volume(config, 9);
    // SAFETY: This is the sole access to this static. The nonreturning entry
    // splits it once into three disjoint borrowed arrays, retained by the sole
    // document owner. No references to kernel/foreign memory or host allocation.
    let buffers = unsafe { &mut *materiaal_document_buffers.0.get() };
    let [draft, original, staging] = buffers;
    Controller::new(
        volume,
        if config.read_only {
            EditMode::ReadOnly
        } else {
            EditMode::ReadWrite
        },
        Buffers {
            draft,
            original,
            staging,
        },
        viewport,
        config.input_epoch,
    )
    .unwrap_or_else(|_| fail(10))
}

/// Open the connections and make the app in its static memory. Not inlined: its
/// copies of the controller leave the stack before the first input arrives.
#[inline(never)]
fn start(config: &Bootstrap, abi: u64) -> &'static mut FilesApp {
    let (mut surface, geometry) = open_surface(config, abi, 5);
    if WINDOW_PROBE && support::word(664) == 1 {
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
    let viewport = Viewport::new(
        u32::from(geometry.assigned.width),
        u32::from(geometry.assigned.height),
        config.scale,
        geometry.epoch,
    )
    .unwrap_or_else(|_| fail(7));
    let window_session = support::word(656) == 1;
    let input = open_input(config, geometry, 8);
    let input = if window_session {
        input.with_window_theme()
    } else {
        input
    };
    let session_preview = support::word(648) == 1;
    let controller = open_controller(config, viewport);
    // Bounded static storage; larger surfaces safely retain dense painting.
    // SAFETY: This is the sole access to this static, acquired once in the
    // nonreturning entry and retained by the sole `App`.
    let damage = unsafe { &mut *MATERIAAL_DAMAGE.0.get() };
    // Keep a single construction path on the 64 KiB stack. An empty
    // cache preserves the dense-frame oracle for diagnostic profiles.
    let cache: &mut [u64] = if session_preview || window_session {
        damage
    } else {
        &mut []
    };
    // SAFETY: This is the sole access to this static, acquired once in the
    // nonreturning entry.
    let app = unsafe { &mut *APP.0.get() }.write(
        App::with_damage_cache(controller, input, surface, geometry, cache)
            .unwrap_or_else(|_| fail(11)),
    );
    let controller = app.controller_mut();
    if let Some(p) = config.projects {
        controller.attach_projects(project_client(p));
    }
    if window_session {
        controller
            .set_compositor_cursor(true)
            .unwrap_or_else(|_| fail(15));
    }
    if session_preview {
        #[cfg(feature = "session-preview")]
        controller.enable_vm_desktop().unwrap_or_else(|_| fail(14));
        #[cfg(not(feature = "session-preview"))]
        fail(14);
    }
    if window_session {
        app.enable_clipboard();
        app.enable_retained().unwrap_or_else(|_| fail(11));
        app.enable_batched().unwrap_or_else(|_| fail(11));
    }
    app
}

#[no_mangle]
pub extern "C" fn materiaal_main() -> ! {
    let abi = native::abi_info().unwrap_or_else(|_| fail(1));
    let idle_mode = idle::Mode::from_abi(abi).unwrap_or_else(|| fail(1));
    let mut config = Bootstrap::read(support::word).unwrap_or_else(|| fail(2));
    // READY here is bootstrap/ELF readiness, not rendered UI or a saved file.
    send(config.registry_send, 1);
    let mut go = false;
    for _ in 0..POLL {
        tick();
        if let Some(message) = control(&config) {
            if message.payload() != [2] {
                fail(3);
            }
            go = true;
            break;
        }
        let _ = native::yield_now();
    }
    if !go {
        fail(4);
    }
    let app = start(&config, abi);
    // A list failure is a genuine controller error screen, never an empty list
    // substituted for unavailable storage. Keep the application alive.
    let _ = app.controller_mut().refresh();
    let window_session = support::word(656) == 1;
    let session_preview = support::word(648) == 1;
    let mut projects = config.projects;
    let mut storage = Storage::read(support::word);
    let mut paused = false;
    #[cfg(feature = "test-save-conflict")]
    let mut saved_elsewhere = false;
    loop {
        tick();
        #[cfg(feature = "test-save-conflict")]
        if !saved_elsewhere && app.evidence().saved_revision == 1 && app.observation().dirty {
            save_from_elsewhere(&config, app.observation().object);
            saved_elsewhere = true;
        }
        let service = Storage::read(support::word);
        if service != storage && !paused {
            storage = service;
            if let Some((pid, send, receive)) = service.there {
                // A failure is on the screen; the open text stays.
                let _ = connect(service.epoch(), pid, send, receive)
                    .map(|session| app.controller_mut().replace_volume(session));
            }
        }
        if let Some(p) = projects.as_mut().filter(|_| !paused) {
            let service = Peer::read(support::word);
            if service != p.service {
                p.service = service;
                // A failure is on the screen; the open text stays.
                let _ = app.controller_mut().replace_projects(project_client(*p));
            }
        }
        if !paused {
            let _ = if session_preview || window_session {
                app.step_interactive()
            } else {
                app.step()
            };
        }
        publish(
            app.evidence(),
            app.observation(),
            app.surface_counts().max_batch_ticks,
        );
        let message = control(&config);
        let control_empty = message.is_none();
        if let Some(message) = message {
            // STOP is an explicit supervisor request, never an implicit save or
            // discard. A dirty/busy document refuses; all three owners close
            // before DONE. Full OS session/shutdown policy is a separate task.
            if window_session && message.payload() == [7] && !paused {
                app.detach_presentation().unwrap_or_else(|_| fail(16));
                paused = true;
                send(config.registry_send, 7);
                continue;
            }
            if window_session && message.payload() == [8] && paused {
                let next = Bootstrap::read(support::word).unwrap_or_else(|| fail(17));
                if next.document_send != config.document_send
                    || next.document_receive != config.document_receive
                    || next.registry_send != config.registry_send
                    || next.control_receive != config.control_receive
                    || next.self_pid != config.self_pid
                    || next.init_pid != config.init_pid
                    || next.volume_pid != config.volume_pid
                    || next.compositor_pid == config.compositor_pid
                {
                    fail(18);
                }
                let (mut surface, geometry) = open_surface(&next, abi, 19);
                if WINDOW_PROBE && support::word(664) == 1 {
                    let stale = window_probe::stale(&[
                        config.input_send.handle(),
                        config.input_receive.handle(),
                        config.surface_send.handle(),
                        config.surface_receive.handle(),
                    ])
                    .unwrap_or_else(|e| fail(80 + e.code()));
                    let refused = window_probe::run(
                        &mut surface,
                        next.input_send,
                        next.input_receive,
                        next.compositor_pid,
                        next.input_epoch,
                        next.input_client,
                    )
                    .unwrap_or_else(|e| fail(80 + e.code()));
                    let count = support::word(672)
                        .checked_add(stale + refused)
                        .unwrap_or_else(|| fail(98));
                    support::put(672, count);
                }
                let input = open_input(&next, geometry, 21);
                app.rebind_presentation(input.with_window_theme(), surface, geometry)
                    .unwrap_or_else(|_| fail(22));
                config = next;
                paused = false;
                send(config.registry_send, 8);
                continue;
            }
            if message.payload() == [12] {
                // control() authenticated init, SYSTEM, one byte and no caps.
                // Dirty work stays in the ordinary input/save loop. A refused
                // request is not a supervisor shutdown refusal or an exit.
                let _ = app.request_app_close();
            } else if message.payload() == [5] {
                match app.stop_clean() {
                    Ok(()) => {
                        send(config.registry_send, 3);
                        native::exit(0);
                    }
                    Err(nieuw_os_materiaal_app::Error::Unsaved) => {
                        support::put(496, 1);
                        send(config.registry_send, 6);
                        // Files embeds its own preview desktop only outside window sessions.
                        #[cfg(not(feature = "session-preview"))]
                        if window_session && !paused {
                            let _ = app.show_stop_refusal();
                        }
                    }
                    Err(_) => fail(13),
                }
            } else {
                fail(12);
            }
        }
        if app.app_close_ready() {
            app.stop_clean().unwrap_or_else(|_| fail(13));
            let control = native::close(config.control_receive.handle());
            let registry = native::close(config.registry_send.handle());
            if control.is_err() || registry.is_err() {
                fail(23);
            }
            // Init observes the real process exit. Only global STOP sends DONE.
            native::exit(0);
        }
        if idle_mode == idle::Mode::Wait && !paused && control_empty && app.can_idle() {
            let now = native::monotonic_ticks().unwrap_or_else(|_| fail(96));
            let poll = idle::Poll::new(now, config.control_receive).unwrap_or_else(|| fail(96));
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
