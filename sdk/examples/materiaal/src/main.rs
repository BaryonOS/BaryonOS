#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! Real CPL3 adapter. Only IPC endpoints are owned here; the compositor owns
//! display, the isolated source owns raw PS/2, the volume service owns disk.
use nieuw_os_sdk_runtime::app_control as app_stop;
#[path = "../../system/src/support.rs"]
mod support;
#[cfg(feature = "window-probe")]
#[path = "../../window-session/src/probe.rs"]
mod window_probe;
use core::{
    arch::global_asm,
    cell::UnsafeCell,
    mem::MaybeUninit,
    sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering::Relaxed},
};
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
    memory, native,
    peer::{Peer, Storage},
    Error as RuntimeError, Handle, NativeReplyWait, Outgoing, ReceiveEndpoint, Received,
    SendEndpoint, Transport, WaitCondition,
};
use nieuw_os_surface_protocol::{
    client::Session as Surface, Geometry, RESIZE_CONTROL, RESIZE_EPOCH,
};
use volume_core::question::{Kind, Message};

const TAG: u64 = 0x5359_5354_454d_0001;
const POLL: usize = 100_000;
/// Init asks Files to stop.
const STOP: u8 = 5;
/// Whether init asks Files to stop, or first whether it could.
const fn stops(asked: u8) -> bool {
    matches!(asked, STOP | app_stop::STOP_CHECK)
}
/// The word that says whether Files holds unsaved work, published after every step.
const UNSAVED: u64 = 512;
const CAPACITY: usize = 64 * 1024;
#[repr(align(4096))]
struct CallerBuffers(UnsafeCell<[[u8; CAPACITY]; 3]>);
// SAFETY: Single application thread, acquired once in the nonreturning entry.
// Kernel preemption switches private address spaces and never reenters Rust.
unsafe impl Sync for CallerBuffers {}
#[no_mangle]
static materiaal_document_buffers: CallerBuffers =
    CallerBuffers(UnsafeCell::new([[0; CAPACITY]; 3]));
// Files has no allocator. The first four private heap pages hold tile
// digests. The linker places APP in the remaining twelve zeroed pages.
const TILE_BYTES: u64 = 4 * memory::PAGE_BYTES;
type DamageTiles = [u64; nieuw_os_materiaal_app::DAMAGE_TILES];
const _: () = {
    assert!(size_of::<DamageTiles>() as u64 <= TILE_BYTES);
    assert!(TILE_BYTES + size_of::<AppMemory>() as u64 <= memory::INITIAL_HEAP_BYTES);
    assert!(memory::HEAP_BASE.is_multiple_of(align_of::<DamageTiles>() as u64));
};

type FilesApp = App<'static, StorageWait, NativeTransport, NativeReplyWait>;

/// The request of init that a read found while it waited, until `control` takes it; 0: none.
static INIT_ASKED: AtomicU8 = AtomicU8::new(0);
// Control can arrive during an IPC wait or a display pause, before Files rebinds.
static HELD_OBJECT: AtomicU8 = AtomicU8::new(0);
static HELD_EPOCH: AtomicU64 = AtomicU64::new(0);
/// The last request of init about a question of the system: its first 24 bytes, 0 for none.
/// Files gets no name in it.
static QUESTION: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
/// The question that init ended last. A new request may replace the stop above. 0: none.
static STOPPED: AtomicU32 = AtomicU32::new(0);
/// Issue tick of the pending stop, including when a read took it first.
static INIT_ASKED_AT: AtomicU64 = AtomicU64::new(0);
/// The first and the last time that Files told init that it waits for the disk.
static DISK_FROM: AtomicU64 = AtomicU64::new(0);
static DISK_TOLD: AtomicU64 = AtomicU64::new(0);
/// Whether init still waits for the answer to a request of this tick.
fn waits(sent: u64) -> bool {
    let (from, told) = (DISK_FROM.load(Relaxed), DISK_TOLD.load(Relaxed));
    app_stop::waits(sent, current_ticks(), from, told)
}
/// Another window size that a read found: it waits here, so a stop behind it is still seen.
static RESIZE_ASKED: AtomicBool = AtomicBool::new(false);

/// The storage connection of Files. Files answers init only between requests, so a silent
/// service may not hold it. A change keeps its whole time: its result must become known.
struct StorageWait {
    wait: NativeReplyWait,
    control: ReceiveEndpoint,
    registry: SendEndpoint,
    init_pid: u64,
    /// The project service of this connection, which a lock ends at any moment.
    service: Option<Peer>,
}
/// So often a wait looks whether the project service is still there, in ticks.
const LOOK: u64 = 10;
/// While Files waits for storage, init hears it this often, in ticks. One wait can be short:
/// a slow disk also shows in many of them, one after the other.
const TELL: u64 = app_stop::CONTROL_TICKS / 4;
impl StorageWait {
    fn new(config: &Bootstrap, abi: u64) -> Self {
        Self {
            wait: NativeReplyWait::new(abi),
            control: config.control_receive,
            registry: config.registry_send,
            init_pid: config.init_pid,
            service: None,
        }
    }
    /// The end of this turn of a wait; `None`: the service ended, so no answer comes.
    fn turn(&self, deadline: u64) -> Result<Option<u64>, RuntimeError> {
        let look = match self.service {
            None => TELL,
            Some(service) if service != Peer::read(support::word) => return Ok(None),
            Some(_) => LOOK,
        };
        Ok(Some(deadline.min(native::monotonic_ticks()? + look)))
    }
    /// After each turn. With a full queue the next turn tells init.
    fn waited(&self, answer: bool) -> Result<bool, RuntimeError> {
        let (now, told) = (native::monotonic_ticks()?, DISK_TOLD.load(Relaxed));
        if now.saturating_sub(told) >= TELL {
            let message = Outgoing::new(TAG, &[app_stop::DISK_BUSY])?;
            if native::send(self.registry, &message).is_ok() {
                DISK_TOLD.store(now, Relaxed);
                if !app_stop::current(told, now) {
                    DISK_FROM.store(now, Relaxed);
                }
            }
        }
        Ok(answer)
    }
}
impl Transport for StorageWait {
    fn send(&mut self, endpoint: SendEndpoint, message: &Outgoing) -> Result<(), RuntimeError> {
        self.wait.send(endpoint, message)
    }
    fn receive(&mut self, endpoint: ReceiveEndpoint) -> Result<Received, RuntimeError> {
        self.wait.receive(endpoint)
    }
    fn yield_now(&mut self) -> Result<(), RuntimeError> {
        self.wait.yield_now()
    }
    fn close(&mut self, handle: Handle) -> Result<(), RuntimeError> {
        self.wait.close(handle)
    }
    fn reply_deadline(&mut self, ticks: u64) -> Result<Option<u64>, RuntimeError> {
        self.wait.reply_deadline(ticks)
    }
    fn wait_receive(&mut self, from: ReceiveEndpoint, deadline: u64) -> Result<bool, RuntimeError> {
        let Some(turn) = self.turn(deadline)? else {
            return Ok(false);
        };
        let answer = self.wait.wait_receive(from, turn)?;
        Ok(self.waited(answer)? || turn < deadline)
    }
    fn wait_read(&mut self, from: ReceiveEndpoint, deadline: u64) -> Result<bool, RuntimeError> {
        let Some(turn) = self.turn(deadline)? else {
            return Ok(false);
        };
        while INIT_ASKED.load(Relaxed) == 0 {
            let both = [
                WaitCondition::receive(from),
                WaitCondition::receive(self.control),
            ];
            let ready = native::ipc_wait_until(&both, turn)?;
            if ready != 2 {
                return Ok(self.waited(ready != 0)? || turn < deadline);
            }
            match received(self.control, self.init_pid) {
                Some(RESIZE_CONTROL) => RESIZE_ASKED.store(true, Relaxed),
                // Answered here: the read goes on, and only a real stop may cut it off.
                Some(app_stop::STOP_CHECK)
                    if support::word(UNSAVED) == 0
                        && try_send(self.registry, &[app_stop::STOP_CHECK]).is_ok() => {}
                asked => INIT_ASKED.store(asked.unwrap_or(0), Relaxed),
            }
        }
        let end = nieuw_os_materiaal_app::read_wait_end(
            deadline,
            INIT_ASKED.load(Relaxed) == STOP,
            INIT_ASKED_AT.load(Relaxed),
            support::word(UNSAVED) != 0,
        );
        let answer = self.wait.wait_receive(from, end.min(turn))?;
        Ok(self.waited(answer)? || turn < end)
    }
}
// The app takes more than half of the user stack, so it is not on it.
struct AppMemory(UnsafeCell<MaybeUninit<FilesApp>>);
// SAFETY: Same single-thread, acquire-once rule as `CallerBuffers`.
unsafe impl Sync for AppMemory {}
#[link_section = ".files.app"]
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
#[inline(never)]
fn current_ticks() -> u64 {
    native::monotonic_ticks().unwrap_or_else(|_| fail(96))
}
fn tick() {
    let next = support::word(8).checked_add(1).unwrap_or_else(|| fail(98));
    support::put(8, next);
}
fn send(to: SendEndpoint, bytes: &[u8]) {
    try_send(to, bytes).unwrap_or_else(|code| fail(code));
}
fn try_send(to: SendEndpoint, bytes: &[u8]) -> Result<(), u64> {
    let outgoing = Outgoing::new(TAG, bytes).map_err(|_| 90_u64)?;
    for _ in 0..POLL {
        tick();
        match native::send(to, &outgoing) {
            Ok(()) => return Ok(()),
            Err(e) if e.is_again() => {
                let _ = native::yield_now();
            }
            Err(_) => return Err(91),
        }
    }
    Err(92)
}
/// The next request of init.
fn control(config: &Bootstrap) -> Option<u8> {
    match INIT_ASKED.swap(0, Relaxed) {
        0 if RESIZE_ASKED.swap(false, Relaxed) => Some(RESIZE_CONTROL),
        0 => received(config.control_receive, config.init_pid),
        asked => {
            // The display ends, and with it the size that it asked for.
            if asked == 7 {
                RESIZE_ASKED.store(false, Relaxed);
            }
            Some(asked)
        }
    }
}
fn received(from: ReceiveEndpoint, init_pid: u64) -> Option<u8> {
    match native::receive(from) {
        Ok(message) => {
            if message.cap_count() != 0 {
                let _ = native::close_received_caps(&message);
                fail(93);
            }
            if message.sender() != init_pid || message.tag() != TAG {
                fail(94);
            }
            match message.payload() {
                &[asked, ref bytes @ ..] if stops(asked) => {
                    let now = current_ticks();
                    let sent = if support::word(656) == 1 {
                        let at = app_stop::sent(bytes).unwrap_or_else(|| fail(94));
                        // An expired request must not shorten a storage read.
                        if !waits(at) {
                            return None;
                        }
                        at
                    } else if bytes.is_empty() {
                        now
                    } else {
                        fail(94)
                    };
                    INIT_ASKED_AT.store(sent, Relaxed);
                    Some(asked)
                }
                &[asked] if asked != 0 => Some(asked),
                bytes if bytes.len() == Message::SIZE => {
                    let asked = Message::decode(bytes)
                        .filter(|m| matches!(m.kind, Kind::Propose | Kind::Give | Kind::Stop));
                    match asked {
                        Some(m) if m.kind == Kind::Stop => STOPPED.store(m.number, Relaxed),
                        Some(_) => {}
                        None => fail(94),
                    }
                    // A later request makes the one before it useless.
                    for (word, bytes) in QUESTION.iter().zip(bytes.chunks_exact(8)) {
                        word.store(
                            u64::from_le_bytes(bytes.try_into().unwrap_or([0; 8])),
                            Relaxed,
                        );
                    }
                    None
                }
                bytes => {
                    let (object, epoch) =
                        volume_core::notice::confirmation(bytes).unwrap_or_else(|| fail(94));
                    HELD_OBJECT.store(object, Relaxed);
                    HELD_EPOCH.store(epoch, Relaxed);
                    None
                }
            }
        }
        Err(e) if e.is_again() => None,
        Err(_) => fail(95),
    }
}
#[inline(never)]
fn bootstrap(code: u64) -> Bootstrap {
    Bootstrap::read(support::word).unwrap_or_else(|| fail(code))
}

/// The registry and process identities stay fixed when grants change.
#[inline(never)]
fn reread(config: &Bootstrap, replacing_display: bool) -> Bootstrap {
    let next = bootstrap(if replacing_display { 17 } else { 2 });
    if next.registry_send != config.registry_send
        || next.control_receive != config.control_receive
        || next.self_pid != config.self_pid
        || next.init_pid != config.init_pid
        || (replacing_display && next.compositor_pid == config.compositor_pid)
    {
        fail(18);
    }
    next
}
/// Failure code `code` when it does not open, `code + 1` without a geometry.
#[inline(never)]
fn open_surface(
    config: &Bootstrap,
    abi: u64,
    code: u64,
) -> Result<(Surface<NativeReplyWait>, Geometry), u64> {
    let mut surface = Surface::new(
        NativeReplyWait::new(abi),
        config.compositor_pid,
        config.surface_epoch,
        config.surface_send,
        config.surface_receive,
        POLL,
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
        POLL,
    )
    .unwrap_or_else(|_| fail(code))
}
#[inline(never)]
fn open_volume(config: &Bootstrap, abi: u64, code: u64) -> VolumeSession<StorageWait> {
    connect(
        config,
        abi,
        config.document_epoch,
        (
            config.volume_pid,
            config.document_send,
            config.document_receive,
        ),
    )
    .unwrap_or_else(|_| fail(code))
}
#[inline(never)]
fn connect(
    config: &Bootstrap,
    abi: u64,
    epoch: u64,
    (pid, send, receive): (u64, SendEndpoint, ReceiveEndpoint),
) -> Result<VolumeSession<StorageWait>, StorageError> {
    let wait = StorageWait::new(config, abi);
    VolumeSession::new(wait, epoch, pid, 0, send, receive, POLL)
}
#[inline(never)]
fn replace_volume(
    controller: &mut Controller<'_, StorageWait>,
    config: &Bootstrap,
    abi: u64,
    service: &Storage,
) -> bool {
    if let Some(link) = service.there {
        if let Ok(session) = connect(config, abi, service.epoch(), link) {
            return controller.replace_volume(session).is_err();
        }
    }
    controller.volume_ended();
    false
}

#[inline(never)]
fn publish(
    e: Evidence,
    observation: Observation,
    batch_ticks: u64,
    ready_with_list: bool,
    storage_epoch: u64,
) {
    // Single CPU: the kernel may observe at a preemption boundary. Publish
    // Ready last, so a partially updated group cannot certify a new snapshot.
    support::put(400, 0);
    // The offsets are data and not code, for the code budget; the values have their order.
    static AT: [u64; 23] = [
        408, 416, 424, 432, 440, 448, 456, 464, 472, 480, 488, 504, UNSAVED, 520, 528, 536, 624,
        632, 640, 680, 688, 704, 712,
    ];
    for (&offset, value) in AT.iter().zip([
        e.frames,
        e.tiles,
        e.keys,
        e.mice,
        e.saved_revision,
        e.saved_bytes,
        e.saved_checksum,
        e.input_acks,
        e.errors,
        e.save_acks,
        e.superseded,
        observation.screen,
        u64::from(observation.dirty),
        observation.draft_length,
        observation.draft_checksum,
        observation.object,
        e.presented_generation,
        observation.scale,
        e.f12_presses,
        // R02 L1 B3: longest batched commit, in monotonic ticks.
        batch_ticks,
        e.saved_object,
        // Advisory only. Neither word authorises access to the volume.
        u64::from(ready_with_list),
        storage_epoch,
    ]) {
        support::put(offset, value);
    }
    support::put(400, u64::from(e.ready));
}

/// Without a service every request ends at once, and nothing is sent.
fn project_client(config: &Bootstrap, p: Projects, abi: u64) -> byuf_client::Client<StorageWait> {
    let nobody = SendEndpoint::from_handle(p.receive.handle());
    let send = p.service.send().unwrap_or(nobody);
    let mut transport = StorageWait::new(config, abi);
    transport.service = Some(p.service);
    byuf_client::Client::new(transport, p.service.pid(), send, p.receive, POLL)
}

/// Stands in for another writer: a session of its own saves over the open file,
/// between the first new edit and the next save. The volume service decides.
#[cfg(feature = "test-save-conflict")]
#[inline(never)]
fn save_from_elsewhere(config: &Bootstrap, abi: u64, object: u64) {
    let volume = open_volume(config, abi, 30);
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

#[inline(never)]
fn open_controller(
    config: &Bootstrap,
    abi: u64,
    viewport: Viewport,
    deferred: bool,
) -> Controller<'static, StorageWait> {
    let mut volume = open_volume(config, abi, 9);
    if deferred {
        volume.defer_initial().unwrap_or_else(|_| fail(9));
    }
    // SAFETY: This is the sole access to this static. The nonreturning entry
    // splits it once into three disjoint borrowed arrays, retained by the sole
    // document owner. No references to kernel/foreign memory or host allocation.
    let buffers = unsafe { &mut *materiaal_document_buffers.0.get() };
    let [draft, original, staging] = buffers;
    let mut controller = Controller::new(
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
    .unwrap_or_else(|_| fail(10));
    if deferred {
        controller.wait_for_initial_list();
    }
    controller
}

/// Open the connections and make the app in its static memory. Not inlined: its
/// copies of the controller leave the stack before the first input arrives.
#[inline(never)]
fn start(config: &Bootstrap, abi: u64, deferred: bool) -> &'static mut FilesApp {
    #[cfg_attr(not(feature = "window-probe"), allow(unused_mut))]
    let (mut surface, geometry) = open_surface(config, abi, 5).unwrap_or_else(|code| fail(code));
    #[cfg(feature = "window-probe")]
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
        input.with_window_text()
    } else {
        input
    };
    let controller = open_controller(config, abi, viewport, deferred);
    let app = install_app(controller, input, surface, geometry, window_session);
    let controller = app.controller_mut();
    if let Some(p) = config.projects {
        controller.attach_projects(project_client(config, p, abi));
    }
    if window_session {
        controller
            .set_compositor_cursor(true)
            .unwrap_or_else(|_| fail(15));
    }
    if window_session {
        app.enable_clipboard();
        app.enable_retained().unwrap_or_else(|_| fail(11));
        app.enable_batched().unwrap_or_else(|_| fail(11));
    }
    app
}

// The conflict fixture needs a separate construction frame after storage
// opens. The ordinary build fits its stack and needs the inlined code size.
#[cfg_attr(feature = "test-save-conflict", inline(never))]
#[cfg_attr(not(feature = "test-save-conflict"), inline(always))]
fn install_app(
    controller: Controller<'static, StorageWait>,
    input: Input<NativeTransport>,
    surface: Surface<NativeReplyWait>,
    geometry: Geometry,
    window_session: bool,
) -> &'static mut FilesApp {
    let cache: &mut [u64] = if window_session {
        // SAFETY: The loader maps the initial heap as zeroed private RW/NX
        // pages before entry. The bounds and alignment are checked above.
        // This nonreturning entry takes the only reference, once, for App.
        unsafe { &mut *(memory::HEAP_BASE as *mut DamageTiles) }
    } else {
        &mut []
    };
    // SAFETY: This is the sole access to this static, acquired once in the
    // nonreturning entry.
    let app = unsafe { &mut *APP.0.get() }
        .write(App::new(controller, input, surface, geometry).unwrap_or_else(|_| fail(11)));
    app.use_damage_cache(cache, geometry);
    app
}

#[inline(never)]
fn rebind(app: &mut FilesApp, config: &mut Bootstrap, abi: u64, resized: bool) -> bool {
    #[cfg(feature = "window-probe")]
    let old = *config;
    if resized {
        if !app.release_presentation() {
            return false;
        }
        config.surface_epoch += RESIZE_EPOCH;
        config.input_epoch += RESIZE_EPOCH;
    } else {
        *config = reread(config, true);
    }
    #[cfg_attr(not(feature = "window-probe"), allow(unused_mut))]
    let (mut surface, geometry) = match open_surface(config, abi, 19) {
        Ok(opened) => opened,
        // shortcut: without a surface the app keeps its work but draws no
        // more until the display is replaced; ask init for a new one then.
        Err(_) if resized => return false,
        Err(code) => fail(code),
    };
    #[cfg(feature = "window-probe")]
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
    let input = open_input(config, geometry, 21);
    let bound = app.rebind_presentation(input.with_window_text(), surface, geometry);
    if bound.is_err() && !resized {
        fail(22);
    }
    true
}

/// What init asked last, once.
fn question() -> Option<Message> {
    let first = QUESTION[0].swap(0, Relaxed);
    let mut bytes = [0; Message::SIZE];
    bytes[..8].copy_from_slice(&first.to_le_bytes());
    bytes[8..16].copy_from_slice(&QUESTION[1].load(Relaxed).to_le_bytes());
    bytes[16..24].copy_from_slice(&QUESTION[2].load(Relaxed).to_le_bytes());
    Message::decode(&bytes)
}

fn unsaved(app: &FilesApp) -> bool {
    let document = app.controller().document();
    document.is_dirty() || document.is_saving()
}

#[no_mangle]
pub extern "C" fn materiaal_main() -> ! {
    let abi = native::abi_info().unwrap_or_else(|_| fail(1));
    let idle_mode = idle::Mode::from_abi(abi).unwrap_or_else(|| fail(1));
    let initial = bootstrap(2);
    support::open_language_file(|file| nieuw_os_materiaal::open_languages(file).is_ok());
    // READY here is bootstrap/ELF readiness, not rendered UI or a saved file.
    send(initial.registry_send, &[1]);
    let mut go = false;
    for _ in 0..POLL {
        tick();
        if let Some(message) = control(&initial) {
            if message != 2 {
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
    // Mount can still be in progress when init starts the local UI.
    let (mut storage, mut config) = loop {
        let storage = Storage::read(support::word);
        let config = reread(&initial, false);
        if Storage::read(support::word) != storage {
            continue;
        }
        // Bootstrap owns the validated handles. Projects can rewire the
        // reply endpoint after the storage descriptor was published.
        break (storage, config);
    };
    let mut deferred = storage.configured() && storage.there.is_none();
    let app = start(&config, abi, deferred);
    let mut listed = false;
    let window_session = support::word(656) == 1;
    let mut projects = config.projects;
    let (mut paused, mut unsettled) = (false, false);
    let mut volume_pending = false;
    // Files refused a stop, and the person has not answered its question yet.
    let mut answering = false;
    if window_session && support::word(720) & 1 != 0 {
        app.controller_mut().offer_sheets();
    }
    #[cfg(feature = "test-save-conflict")]
    let mut saved_elsewhere = false;
    loop {
        tick();
        #[cfg(feature = "test-save-conflict")]
        if !saved_elsewhere && app.evidence().saved_revision == 1 && app.observation().dirty {
            save_from_elsewhere(&config, abi, app.observation().object);
            saved_elsewhere = true;
        }
        let service = Storage::read(support::word);
        if service != storage && !paused {
            let epoch = service.epoch();
            let initial = deferred && service.configured() && epoch == storage.epoch();
            storage = service;
            if initial {
                // Incomplete publication must not close the initial handles.
                if let Some((pid, send, receive)) = service.there {
                    deferred = app
                        .controller_mut()
                        .activate_volume(epoch, pid, send, receive)
                        .is_err();
                }
            } else {
                deferred = false;
                volume_pending = replace_volume(app.controller_mut(), &config, abi, &storage);
            }
        } else if volume_pending && !paused && support::word(8).is_multiple_of(256) {
            volume_pending = app.controller_mut().settle_volume().is_err();
        }
        if !paused && storage.there.is_some() {
            let epoch = HELD_EPOCH.swap(0, Relaxed);
            if epoch != 0 {
                app.controller_mut()
                    .sheets_holds(u64::from(HELD_OBJECT.load(Relaxed)), epoch);
            }
        }
        if let Some(p) = projects.as_mut().filter(|_| !paused) {
            let service = Peer::read(support::word);
            if service != p.service {
                p.service = service;
                // A failure is on the screen; the open text stays.
                let next = app
                    .controller_mut()
                    .replace_projects(project_client(&config, *p, abi));
                unsettled = next.is_err();
            } else if unsettled && support::word(8).is_multiple_of(256) {
                // Now and then, so that a service that keeps refusing costs little.
                unsettled = app.controller_mut().settle_projects().is_err();
            }
        }
        if !paused {
            app.controller_mut()
                .question_stopped(STOPPED.swap(0, Relaxed));
            if let Some(asked) = question() {
                app.controller_mut().question(asked);
            }
            app.controller_mut().question_time(current_ticks());
            let _ = if window_session {
                app.step_interactive()
            } else {
                app.step()
            };
        }
        // The service gave the right; init passes the notice on.
        if let Some(notice) = app.controller_mut().take_handover() {
            let sent = try_send(config.registry_send, &notice.encode()).is_ok();
            // The controller shows its own error.
            let _ = app.controller_mut().handed_over(notice, sent);
        }
        if let Some(answer) = app.controller_mut().take_answer() {
            let sent = try_send(config.registry_send, &answer.encode()).is_ok();
            app.controller_mut().answered(answer, sent);
        }
        let observation = app.observation();
        let evidence = app.evidence();
        // Observation encodes the Files list (Screen::Material) as 1.
        if !listed && !deferred && evidence.ready && observation.screen == 1 {
            // The window is on the screen before storage is asked for anything. A list
            // failure is a genuine controller error screen, never an empty list
            // substituted for unavailable storage. Keep the application alive.
            listed = true;
            support::put(UNSAVED, u64::from(observation.dirty));
            let _ = app.controller_mut().refresh();
            continue;
        }
        publish(
            evidence,
            observation,
            app.surface_counts().max_batch_ticks,
            !deferred && app.ready_with_list(),
            storage.epoch(),
        );
        let message = control(&config);
        let control_empty = message.is_none();
        if let Some(message) = message {
            // STOP is an explicit supervisor request, never an implicit save or
            // discard. A dirty/busy document refuses; all three owners close
            // before DONE. Full OS session/shutdown policy is a separate task.
            if window_session && message == 7 && !paused {
                app.detach_presentation().unwrap_or_else(|_| fail(16));
                paused = true;
                send(config.registry_send, &[7]);
                continue;
            }
            // RESIZE_CONTROL is another window size: the same display and endpoints, a later
            // epoch. A display that ends meanwhile is replaced through [7] and [8].
            let resized = message == RESIZE_CONTROL;
            if window_session && (resized && !paused || message == 8 && paused) {
                if !rebind(app, &mut config, abi, resized) {
                    continue;
                }
                paused = false;
                send(
                    config.registry_send,
                    &[if resized { RESIZE_CONTROL } else { 8 }],
                );
                continue;
            }
            if message == 12 {
                // control() authenticated init, SYSTEM, one byte and no caps.
                // Dirty work stays in the ordinary input/save loop. A refused
                // request is not a supervisor shutdown refusal or an exit.
                let _ = app.request_app_close();
            } else if stops(message) {
                // StorageWait may have taken this request long before dispatch.
                if window_session && !waits(INIT_ASKED_AT.load(Relaxed)) {
                    continue;
                }
                if message == STOP && !unsaved(app) {
                    // Saved or discarded text goes from the disk before Files ends, whatever
                    // time the disk needs. The next start finishes it after an error, but when
                    // the first write failed already, that start offers the text again.
                    let _ = app.controller_mut().forget_kept();
                }
                // Closing an open project asks its service, which may be silent.
                let stopped = if message == STOP {
                    INIT_ASKED.store(STOP, Relaxed);
                    let stopped = app.stop_clean();
                    INIT_ASKED.store(0, Relaxed);
                    stopped
                } else if unsaved(app) {
                    Err(nieuw_os_materiaal_app::Error::Unsaved)
                } else {
                    send(config.registry_send, &[app_stop::STOP_CHECK]);
                    continue;
                };
                match stopped {
                    Ok(()) => {
                        send(config.registry_send, &[3]);
                        native::exit(0);
                    }
                    Err(nieuw_os_materiaal_app::Error::Unsaved) => {
                        support::put(496, 1);
                        send(config.registry_send, &[6]);
                        if window_session && !paused {
                            let _ = app.show_stop_refusal();
                            answering = true;
                        }
                    }
                    Err(_) => fail(13),
                }
            } else {
                fail(12);
            }
        }
        if answering {
            let view = app.controller().view();
            let asks =
                view.saving || view.screen == nieuw_os_materiaal::controller::Screen::ConfirmClose;
            let open = unsaved(app);
            if !open {
                send(config.registry_send, &[app_stop::STOP_ANSWERED]);
            }
            // Open without a question: the person cancelled, or the save failed.
            answering = open && asks;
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
        let now = current_ticks();
        if !paused && control_empty {
            app.keep_unsaved(now);
        }
        if idle_mode == idle::Mode::Wait && !paused && control_empty && app.can_idle() {
            // The retries of the storage service count turns, and a message that was taken
            // before its turn wakes nothing any more.
            let more = deferred
                || volume_pending
                || unsettled
                || INIT_ASKED.load(Relaxed) != 0
                || RESIZE_ASKED.load(Relaxed)
                || HELD_EPOCH.load(Relaxed) != 0
                || QUESTION[0].load(Relaxed) != 0;
            app.controller_mut().question_shown(now);
            let input = if more { None } else { app.wake_me() };
            let poll =
                idle::Poll::new(now, config.control_receive, input).unwrap_or_else(|| fail(96));
            if poll.park(native::ipc_wait).unwrap_or_else(|_| fail(97)) {
                continue;
            }
        }
        native::yield_now().unwrap_or_else(|_| fail(97));
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    fail(99)
}
