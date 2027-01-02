#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
#[cfg(feature = "console")]
#[path = "console.rs"]
mod console;
#[path = "../../system/src/support.rs"]
mod support;
use core::{cell::UnsafeCell, mem::MaybeUninit};
use nieuw_os_display_client::{
    wire::Rectangle as NativeRect, DisplayClient, FrameToken, NativeTransport,
};
use nieuw_os_graphics::{cursor, Rect};
use nieuw_os_input_client::{
    clipboard as clip, AckOutcome, Binding, Event, Peek, Session as Input,
};
use nieuw_os_input_core::{
    wire::{self, Operation, Request},
    CancelReason,
};
use nieuw_os_native_input_service::{protocol::command_reply, Ipc, NativeIpc};
#[cfg(feature = "sign-in")]
use nieuw_os_sdk_runtime::Handle;
#[cfg(feature = "assist-broker")]
use nieuw_os_sdk_runtime::{decode_return, Error};
use nieuw_os_sdk_runtime::{native, peer::Peer, Outgoing, ReceiveEndpoint, Received, SendEndpoint};
use nieuw_os_settings_volume_example::proto;
use nieuw_os_surface_protocol::{self as sur, Action};
#[cfg(not(feature = "sign-in"))]
use nieuw_os_window_session::app_exit::SESSION_OPEN;
#[cfg(feature = "console")]
use nieuw_os_window_session::shell::Page;
#[cfg(feature = "sign-in")]
use nieuw_os_window_session::{
    app_exit::{session_opened, SESSION_LOCKED},
    auth_broker::{native::Link, Broker},
    boot::{AUTH_AT, READER_AT},
    view::{self, Views},
};
use nieuw_os_window_session::{
    app_exit::{
        CloseRequests, Delivery, APP_CLOSE_REQUEST, OPEN_ANSWER, SHOW_APP, STOP_ANSWERED,
        STOP_REFUSED,
    },
    apps::{APP_SLOTS, MAX_APPS},
    boot::{AppEnd, Bootstrap, CONTROL, STARTED_AT},
    clipboard::{
        copy_gesture, Broker as Clipboard, ClearAction, ClearChord, Pending as ClipboardPending,
    },
    idle::{CompositorState, Idle, NativeIdle, Quiet},
    input::{PrimaryButton, Queue, Shown},
    install::{self, Message, Request as Wish},
    network, no_input, quantum,
    recent_documents::{self, Answered, FILES},
    retirement,
    scene::{AckDecision, Damage, Invalid, Scene, MAX_PIXELS},
    settings,
    shell::Command as ShellCommand,
    surface::TrackedReceiver as Receiver,
    window_size,
};
#[cfg(feature = "app-trees")]
mod app_tree;
#[cfg(feature = "app-trees")]
use app_tree::Trees;
#[cfg(feature = "app-trees")]
use ui_core::semantics::wire::{STALL, TAG as TREE};
use ui_core::{KeyAction, PhysicalKey};

#[cfg(feature = "sign-in")]
struct Single<T>(T);
// SAFETY: This process has one thread, and nothing here runs in a callback.
#[cfg(feature = "sign-in")]
unsafe impl<T> Sync for Single<T> {}
#[cfg(feature = "sign-in")]
static AUTH: Single<Link> = Single(Link::new());
#[cfg(feature = "sign-in")]
static SIGN_IN: Single<Broker<&'static Link>> = Single(Broker::new(&AUTH.0));
#[cfg(feature = "sign-in")]
static VIEWS: Single<core::cell::RefCell<Views>> = Single(core::cell::RefCell::new(Views::new()));
/// The reader of the screen asks for a piece of the view. One attempt to answer: this never
/// waits for it, and it asks again.
#[cfg(feature = "sign-in")]
#[inline(never)]
fn show_reader(
    boot: &Bootstrap,
    opened: bool,
    scene: &Scene,
    window: Option<view::Window>,
    sender: u64,
    request: &[u8],
) {
    let asked = (native::assist_of(boot.observe, sender).ok()).filter(|_| opened);
    let views = &mut VIEWS.0.borrow_mut();
    let answer = scene.answer_reader(views, sender, request, asked, window);
    let to = Handle::from_raw(support::word(READER_AT as u64));
    if let (Some((bytes, length)), Ok(to)) = (answer, to) {
        if let Ok(message) = Outgoing::new(view::TAG, &bytes[..length]) {
            let _ = native::send(SendEndpoint::from_handle(to), &message);
        }
    }
}

/// Tells a reader that waits that there is something else to read: one attempt in each turn,
/// and with a full queue again in the next one.
#[cfg(all(feature = "app-trees", feature = "sign-in"))]
#[inline(never)]
fn wake_reader(boot: &Bootstrap, waiting: &mut view::Waiting, now: Option<u64>) {
    let wake = waiting.due(now, |who| native::assist_of(boot.observe, who).ok());
    let to = Handle::from_raw(support::word(READER_AT as u64));
    if let (Some(wake), Ok(to)) = (wake, to) {
        if let Ok(message) = Outgoing::new(view::TAG, &wake) {
            if !native::send(SendEndpoint::from_handle(to), &message).is_err_and(|e| e.is_again()) {
                waiting.clear();
            }
        }
    }
}

struct Backing(UnsafeCell<[u32; MAX_PIXELS]>);
// SAFETY: One thread acquires this private allocation once in nonreturning
// entry. There is no shared mapping or callback that can reenter this code.
unsafe impl Sync for Backing {}
static BACKING: Backing = Backing(UnsafeCell::new([0; MAX_PIXELS]));
/// State that lives as long as the process. It is not on the stack: with it
/// there, drawing Settings during a search went past the 64 KiB of the stack.
struct Kept<T, const N: usize>(UnsafeCell<MaybeUninit<[T; N]>>);
// SAFETY: As for `Backing`: one thread, and `run` fills each one once.
unsafe impl<T, const N: usize> Sync for Kept<T, N> {}
impl<T, const N: usize> Kept<T, N> {
    const fn new() -> Self {
        Self(UnsafeCell::new(MaybeUninit::uninit()))
    }
    /// Not inlined and one by one, so that these values are not in the frame of
    /// `run`, and never all of them in one frame.
    ///
    /// # Safety
    /// Call this once for each static.
    #[inline(never)]
    #[allow(clippy::mut_from_ref)] // The caller promises the only call.
    unsafe fn fill(&'static self, mut make: impl FnMut(usize) -> T) -> &'static mut [T; N] {
        // SAFETY: The caller promises that no other reference exists. Every
        // element is in bounds and written before the array counts as filled.
        unsafe {
            let slots = &mut *self.0.get();
            for i in 0..N {
                slots.as_mut_ptr().cast::<T>().add(i).write(make(i));
            }
            slots.assume_init_mut()
        }
    }
}
// With its `Result`, so that no second copy of the scene passes over the stack.
static SCENE: Kept<Result<Scene, Invalid>, 1> = Kept::new();
// WINCOMP1 can describe more slots than this image can open. Scene::with_apps
// rejects every unlisted slot before these arrays are indexed.
static SURFACES: Kept<Receiver, { APP_SLOTS.len() }> = Kept::new();
static QUEUES: Kept<Queue, { APP_SLOTS.len() }> = Kept::new();
// Bounded per-app inline slots, no allocator. The enum keeps plaintext Outgoing
// messages structurally separate from the ticket-only clipboard retry state.
#[allow(clippy::large_enum_variant)]
enum ReplyWork {
    Message(SendEndpoint, Outgoing, u64),
    Clipboard(SendEndpoint, ClipboardPending, u64),
}
type PendingReply = Option<ReplyWork>;
struct ReplyContext<'a> {
    boot: &'a Bootstrap,
    clipboard: &'a mut Clipboard,
    scene: &'a Scene,
}
const INPUT_POLL_TICKS: u64 = 2;
/// How often a desktop on which nothing happens looks at what comes without a message: its own
/// slow timers, and the words that the kernel writes. Input and messages wake it at once.
const REST_TICKS: u64 = 10;
/// So long the compositor relies on the input service to call it.
const CALL_TICKS: u64 = 100;
/// Unanswered settings requests count as failed after this many ticks.
const SETTINGS_TIMEOUT_TICKS: u64 = 300;

/// The RTC reading for the status clock. Pixel-oracle gate builds keep
/// `--:--`: their host oracle frames carry no wall clock.
fn wall_clock() -> Option<i64> {
    if cfg!(feature = "fault-injection") {
        return None;
    }
    native::wall_clock_utc().ok().map(|r| r.unix_seconds)
}

/// Count a rejected leaf, release its pointer grab and hover, and retire it.
fn retire_rejected(
    index: usize,
    rejected: &mut u64,
    pointer: [&mut Option<usize>; 2],
    scene: &mut Scene,
    damage: &mut Damage,
) {
    *rejected += 1;
    for owner in pointer {
        if *owner == Some(index) {
            *owner = None;
        }
    }
    scene
        .retire_leaf(index, damage)
        .unwrap_or_else(|_| fail(40));
}
/// A refused call. Nothing is wrong when the screen and the keyboard went to the other side.
fn refused<E>(error: E) -> Result<(), E> {
    #[cfg(feature = "console")]
    if console::over() {
        return Ok(());
    }
    Err(error)
}
fn fail(code: u64) -> ! {
    support::put(488, code);
    native::exit(code)
}
/// U04 S3 TEST leaf (#1309): one `0xD5` query of the broker plus five
/// refusals. The kernel judges every outcome itself; this process stops on a
/// wrong one and never logs or forwards the mask or the broker PID (ADR C5).
#[cfg(feature = "assist-broker")]
fn check_assist(link: nieuw_os_window_session::boot::AssistLink, boot: &Bootstrap) {
    const ASSIST_READ: u64 = 1 << 22;
    const ACTIVE: u64 = 1;
    const ABSENT_PID: u64 = 0xFFFF;
    const INVALID: i16 = -1;
    const TYPE: i16 = -6;
    const CLOSED: i16 = -9;
    const NOSYS: i16 = -2;
    const BAD_HANDLE: i16 = -4;
    let record = native::assist_of(link.observe, link.broker).unwrap_or_else(|_| fail(43));
    if record[0] != ASSIST_READ || record[2] != ACTIVE {
        fail(44);
    }
    for (pid, code) in [
        (boot.self_pid, TYPE),
        (boot.apps[1].pid, TYPE),
        (ABSENT_PID, CLOSED),
    ] {
        if native::assist_of(link.observe, pid).err() != Some(Error::Kernel(code)) {
            fail(45);
        }
    }
    // A nonzero unused argument is refused before the output is validated.
    if assist_of_extra_arg(link.observe, link.broker) != Err(Error::Kernel(INVALID)) {
        fail(46);
    }
    // A forged observe handle (the next, never-issued generation) is refused.
    if native::assist_of(link.observe.wrapping_add(1 << 32), link.broker).err()
        != Some(Error::Kernel(BAD_HANDLE))
    {
        fail(48);
    }
    // The handle reaches 0xD5 only: no user ID or session key via 0xD0/0xD1.
    if native::session_of(link.observe, link.broker).err() != Some(Error::Kernel(NOSYS))
        || native::session_query(link.observe, 0).err() != Some(Error::Kernel(NOSYS))
    {
        fail(47);
    }
}
/// `0xD5 assist_of(observe, pid)` with a null output pointer and a nonzero
/// unused fifth argument, which the kernel must refuse. The typed SDK wrapper
/// cannot pass that argument, so the one call is hard-wired here.
#[cfg(feature = "assist-broker")]
fn assist_of_extra_arg(observe: u64, pid: u64) -> Result<u64, Error> {
    let mut primary = 0xD5u64;
    let mut secondary = 0u64;
    // SAFETY: Fixed syscall 0xD5 under the SDK `native::call` int80 contract:
    // the kernel preserves every GPR except RAX/RDX. The only pointer argument
    // (RDX, the output record) is null, so the kernel can write no memory of
    // this process; the other arguments are plain integers.
    unsafe {
        core::arch::asm!("int 0x80", inout("rax") primary,
            in("rdi") observe, in("rsi") pid, inout("rdx") secondary,
            in("r10") 0u64, in("r8") 1u64, in("r9") 0u64,
            options(nostack));
    }
    decode_return(primary as i64, secondary)
}
#[cfg(feature = "console")]
struct Screen {
    width: u32,
    height: u32,
    epoch: u64,
}
fn tick() -> u64 {
    native::monotonic_ticks().unwrap_or_else(|_| fail(2))
}
fn send(to: SendEndpoint, message: &Outgoing) {
    let start = tick();
    loop {
        match native::send(to, message) {
            Ok(()) => return,
            Err(e) if e.is_again() && tick().saturating_sub(start) < 200 => {
                let _ = native::yield_now();
            }
            Err(_) => fail(3),
        }
    }
}
fn present(
    scene: &Scene,
    backing: &[u32],
    display: &mut DisplayClient<NativeTransport>,
    rect: Rect,
    frame: Option<&FrameToken>,
) -> Result<(), ()> {
    if rect.x < 0 || rect.y < 0 || rect.width > 32 || rect.height > 8 {
        return Err(());
    }
    let mut colors = [0u32; 256];
    scene.render(rect, &mut colors, backing).map_err(|_| ())?;
    let length = (rect.width * rect.height * 4) as usize;
    let mut bytes = [0u8; 1024];
    for (p, b) in colors.iter().zip(bytes[..length].chunks_exact_mut(4)) {
        b.copy_from_slice(&p.to_le_bytes());
    }
    let tile = NativeRect {
        x: rect.x as u32,
        y: rect.y as u32,
        width: rect.width as u16,
        height: rect.height as u16,
    };
    match frame {
        Some(token) => display.stage_tile(token, tile, &bytes[..length]),
        None => display.blit(tile, &bytes[..length]),
    }
    .map_err(|_| ())
}

#[derive(Default)]
struct Presentation {
    frame: Option<(nieuw_os_window_session::shell::Page, FrameToken)>,
}

impl Presentation {
    fn abort(
        &mut self,
        display: &mut DisplayClient<NativeTransport>,
        damage: &mut Damage,
    ) -> Result<(), ()> {
        if self.frame.take().is_some() {
            damage.abort_batch();
            display.abort_frame().map_err(|_| ()).or_else(refused)?;
        }
        Ok(())
    }

    fn check_cover(
        &mut self,
        scene: &Scene,
        display: &mut DisplayClient<NativeTransport>,
        damage: &mut Damage,
    ) -> Result<(), ()> {
        if self
            .frame
            .as_ref()
            .is_some_and(|(page, _)| Some(*page) != scene.batch_page())
        {
            self.abort(display, damage)?;
            if scene.needs_full_cover() {
                damage.mark(Rect::new(0, 0, scene.width, scene.height));
            }
        }
        Ok(())
    }

    fn publish(
        &mut self,
        scene: &Scene,
        display: &mut DisplayClient<NativeTransport>,
        damage: &mut Damage,
    ) -> Result<(), ()> {
        self.check_cover(scene, display, damage)?;
        if damage.batch_ready() {
            if let Some((_, frame)) = self.frame.take() {
                if display.present_frame(frame).is_err() {
                    damage.abort_batch();
                    let _ = display.abort_frame();
                    return Err(());
                }
            }
            damage.finish_batch();
        } else if damage.restaging_exhausted() {
            self.abort(display, damage)?;
            damage.drain_interrupted();
        }
        Ok(())
    }
}
// Everything on the working screen except the amount completed. Only Stop
// can have focus or be pressed here. Unknown totals have no progress bar.
#[derive(PartialEq)]
struct ProgressFrame {
    stage: install::Stage,
    total: u64,
    scale: u32,
    focused: bool,
    pressed: bool,
}

impl ProgressFrame {
    fn current(installer: &install::Installer, scale: u32) -> Option<Self> {
        let install::Screen::Working(progress) = installer.screen() else {
            return None;
        };
        (progress.total != 0 && !installer.stopping()).then_some(Self {
            stage: progress.stage,
            total: progress.total,
            scale,
            focused: installer.focus().is_some(),
            pressed: installer.pressed().is_some(),
        })
    }

    fn mark(view: install::render::View<'_>, damage: &mut Damage) {
        use install::render::Kind;
        // The amount can wrap. Mark all its lines between the bar and the steps.
        let mut amount = false;
        view.items(&mut |item| match item.kind {
            Kind::Progress { .. } => {
                damage.mark(item.bounds);
                amount = true;
            }
            Kind::Text { .. } if amount => damage.mark(item.bounds),
            _ => amount = false,
        });
    }
}

fn repaint(
    scene: &Scene,
    backing: &[u32],
    display: &mut DisplayClient<NativeTransport>,
    damage: &mut Damage,
    count: usize,
    presentation: &mut Presentation,
) -> Result<(), ()> {
    presentation.check_cover(scene, display, damage)?;
    if presentation.frame.is_none() {
        if let Some(page) = scene.batch_page() {
            if damage.begin_batch() {
                presentation.frame = Some((page, display.begin_frame().map_err(|_| ())?));
            }
        }
    }
    for _ in 0..count {
        let Some(rect) = damage.next_tile() else {
            break;
        };
        let token = presentation.frame.as_ref().map(|(_, token)| token);
        if present(scene, backing, display, rect, token).is_err() {
            presentation.abort(display, damage)?;
            return Err(());
        }
    }
    Ok(())
}
#[cfg(not(feature = "console"))]
fn focus(boot: &Bootstrap) {
    let request = Request {
        operation: Operation::Focus,
        id: 1,
        epoch: boot.policy_epoch,
        arg0: 100,
        arg1: 0,
    };
    send(
        boot.focus,
        &Outgoing::new(wire::TAG, &request.encode()).unwrap_or_else(|_| fail(4)),
    );
    let start = tick();
    loop {
        match native::receive(boot.focus_reply) {
            Ok(reply) => {
                if command_reply(&reply, boot.policy_pid, request) != Ok(0) {
                    fail(5);
                }
                return;
            }
            Err(e) if e.is_again() && tick().saturating_sub(start) < 200 => {
                let _ = native::yield_now();
            }
            Err(_) => fail(6),
        }
    }
}
/// `focus` for a turn, which can end at any moment.
#[cfg(feature = "console")]
fn take_focus(boot: &Bootstrap) -> bool {
    let start = tick();
    let request = Request {
        operation: Operation::Focus,
        id: 1,
        epoch: boot.policy_epoch,
        arg0: 100,
        arg1: 0,
    };
    let message = Outgoing::new(wire::TAG, &request.encode()).unwrap_or_else(|_| fail(4));
    let mut sent = false;
    while !console::over() {
        let result = if sent {
            native::receive(boot.focus_reply).map(Some)
        } else {
            native::send(boot.focus, &message).map(|()| None)
        };
        match result {
            Ok(None) => sent = true,
            Ok(Some(reply)) if command_reply(&reply, boot.policy_pid, request) == Ok(0) => {
                return true;
            }
            Err(e) if e.is_again() && tick().saturating_sub(start) < 200 => {
                let _ = native::yield_now();
            }
            _ => fail(6),
        }
    }
    false
}
fn mark_focus(scene: &Scene, damage: &mut Damage) {
    for index in 0..scene.active_count() {
        damage.mark(scene.paint_bounds(index));
    }
    damage.mark(scene.dock());
}
// #589 B TEST fixture: F11 makes Materiaal's next surface reply count as
// expired, so leaf 0 takes the exact lost-reply retirement path below.
#[cfg(feature = "fault-injection")]
static EXPIRE_MATERIAL: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
/// Only Files can send document names.
fn receiver(index: usize, pid: u64, geometry: sur::Geometry) -> Receiver {
    let mut receiver = Receiver::new(pid, geometry, 200).unwrap_or_else(|_| fail(10));
    if index == FILES {
        receiver.enable_documents();
    }
    receiver
}
fn injected_expiry(index: usize, work: &ReplyWork) -> bool {
    #[cfg(feature = "fault-injection")]
    if index == 0 {
        // Input polling and clipboard replies share this path with SUR1.
        if let ReplyWork::Message(_, message, _) = work {
            return message.as_bytes()[8..16] == sur::TAG.to_le_bytes()
                && EXPIRE_MATERIAL.swap(false, core::sync::atomic::Ordering::Relaxed);
        }
    }
    let _ = (index, work);
    false
}
/// Try a validated reply immediately and use exactly the same path for retry.
/// EAGAIN retains the original deadline and blocks only this app's next RPC.
fn flush_reply(
    index: usize,
    now: u64,
    pending: &mut PendingReply,
    queue: &mut Queue,
    surface: &mut Receiver,
    io: &mut impl Ipc,
    context: &mut ReplyContext<'_>,
) -> bool {
    let Some(mut work) = pending.take() else {
        return false;
    };
    let start = match &work {
        ReplyWork::Message(_, _, start) | ReplyWork::Clipboard(_, _, start) => *start,
    };
    let expired = now.saturating_sub(start) > 200 || injected_expiry(index, &work);
    let failed = if expired {
        true
    } else {
        let result = match &mut work {
            ReplyWork::Message(to, message, _) => {
                if u64::from_le_bytes(message.as_bytes()[8..16].try_into().unwrap()) == wire::TAG {
                    let mut prepared = [0u8; wire::SIZE];
                    prepared.copy_from_slice(&message.as_bytes()[64..64 + wire::SIZE]);
                    let reply = queue
                        .refresh_for_window(&prepared, context.scene.keyboard_focus_visible(index))
                        .unwrap_or_else(|_| fail(34));
                    *message = Outgoing::new(wire::TAG, &reply).unwrap_or_else(|_| fail(35));
                }
                io.send(*to, message)
            }
            ReplyWork::Clipboard(to, request, _) => {
                // Retain no plaintext while a reply queue is full. Every retry
                // obtains a fresh bodyless denial if focus/offer was revoked.
                let reply = context
                    .clipboard
                    .reply(request, context.scene.focused, queue);
                let status = reply.status;
                let message = reply.outgoing().unwrap_or_else(|_| fail(38));
                let result = io.send(*to, &message);
                if result.is_ok() {
                    context
                        .clipboard
                        .delivered(request.header.operation, status);
                }
                result
            }
        };
        match result {
            Ok(()) => {
                if let ReplyWork::Message(_, message, _) = &work {
                    let bytes = message.as_bytes();
                    if bytes[8..16] == wire::TAG.to_le_bytes() {
                        queue.sent(bytes[64..64 + wire::SIZE].try_into().unwrap());
                    }
                }
                false
            }
            Err(e) if e.is_again() => {
                *pending = Some(work);
                return false;
            }
            Err(_) => true,
        }
    };
    if failed {
        release_app(context.boot, index, surface, queue);
        record_retirement(index, context.boot.app_count);
    }
    failed
}
/// Retire one app's surface and input queue and close both reply handles.
fn release_app(boot: &Bootstrap, index: usize, surface: &mut Receiver, queue: &mut Queue) {
    surface.retire();
    queue.retire();
    for endpoint in [boot.apps[index].surface_reply, boot.apps[index].input_reply]
        .into_iter()
        .flatten()
    {
        let _ = native::close(endpoint.handle());
    }
}
fn record_retirement(index: usize, app_count: usize) {
    // The private startup page is zero-initialized and has one writer.
    // This mask is observational only and confers no recovery authority.
    let mask =
        retirement::record_for_apps(support::word(retirement::MASK_OFFSET), index, app_count)
            .unwrap_or_else(|| fail(40));
    support::put(retirement::MASK_OFFSET, mask);
}
/// 1 between two turns. The kernel of a TEST image then looks at the stack
/// (`window_erased_stacks.rs`).
#[cfg(feature = "sign-in")]
const BETWEEN: u64 = 976;
/// The next message of a service, without its handles. An answer of the sign-in service goes
/// to its link; it can hold a recovery key, so it never reaches the frame of `run`.
#[inline(never)]
#[cfg_attr(not(feature = "sign-in"), allow(clippy::never_loop))]
fn service_reply(from: ReceiveEndpoint) -> Option<Received> {
    for _ in 0..4 {
        let reply = native::receive(from).ok()?;
        if reply.cap_count() != 0 {
            let _ = native::close_received_caps(&reply);
        }
        #[cfg(feature = "sign-in")]
        if AUTH.0.take(&reply) {
            continue;
        }
        return Some(reply);
    }
    None
}

#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start() -> ! {
    run()
}
#[inline(never)]
fn run() -> ! {
    let mut idle =
        Idle::new(native::abi_info().unwrap_or_else(|_| fail(1))).unwrap_or_else(|_| fail(1));
    let mut words = core::array::from_fn(|i| support::word(i as u64 * 8));
    let mut boot = Bootstrap::decode(&words).unwrap_or_else(|_| fail(7));
    support::open_language_file(|file| {
        nieuw_os_graphics::text::labels::open_languages(file).is_ok()
    });
    #[cfg(feature = "assist-broker")]
    if let Some(link) = boot.assist {
        check_assist(link, &boot);
    }
    let mut display = DisplayClient::new(NativeTransport, boot.display);
    #[cfg(not(feature = "console"))]
    let geometry = display.geometry().unwrap_or_else(|_| fail(8));
    #[cfg(feature = "console")]
    let geometry = Screen {
        width: boot.screen[0],
        height: boot.screen[1],
        epoch: boot.generation,
    };
    let epochs = boot.apps.map(|a| a.surface_epoch);
    // SAFETY: The only call for this static.
    let [scene] = unsafe {
        SCENE.fill(|_| {
            Scene::with_apps(
                geometry.width,
                geometry.height,
                boot.scale,
                &epochs[..boot.app_count],
                #[cfg(feature = "sign-in")]
                &SIGN_IN.0,
            )
        })
    };
    let Ok(scene) = scene else { fail(9) };
    // SAFETY: Sole access for this process lifetime; no other reference to the
    // static exists. Apps cannot map this userspace process's backing store.
    let backing = unsafe { &mut *BACKING.0.get() };
    scene.initialize_backing(backing);
    scene.shell.hold();
    scene.shell.set_clock(wall_clock());
    scene.shell.propose_language(boot.firmware_language);
    if let Some(link) = boot.settings {
        scene
            .shell
            .connect_settings(link.pid, link.epoch, SETTINGS_TIMEOUT_TICKS, tick());
    }
    #[cfg(feature = "sign-in")]
    let mut pins = nieuw_os_window_session::personal_pins::PersonalPins::new(
        nieuw_os_sdk_runtime::preferences::Native {
            word: support::word,
        },
    );
    let mut projects = boot.projects.map(|link| link.service);
    if let Some(service) = projects {
        scene.shell.connect_projects(service.pid());
    }
    if boot.installer.is_some() {
        let scale = install::render::installer_scale(geometry.width, geometry.height, boot.scale);
        scene
            .shell
            .connect_installer(geometry.width, geometry.height, scale);
    }
    let mut progress_frame = None;
    let mut installer_drawn = ((0, 0), Rect::new(0, 0, geometry.width, geometry.height));
    // Both services write to the same endpoint; the sender tells them apart.
    // A start that installs reads those of its own service.
    let services = (boot.installer.map(|link| link.reply))
        .or(boot.settings.map(|link| link.reply))
        .or(boot.projects.map(|link| link.reply));
    // Inactive capacity uses an inert copy of the first constructor input;
    // only the validated active prefix is ever polled, matched or presented.
    // SAFETY: The only call for this static.
    let surface_slots = unsafe {
        SURFACES.fill(|i| {
            let index = if i < boot.app_count { i } else { 0 };
            receiver(i, boot.apps[index].pid, scene.windows[index].geometry)
        })
    };
    let surfaces = &mut surface_slots[..boot.app_count];
    // SAFETY: The only call for this static.
    let queue_slots = unsafe {
        QUEUES.fill(|i| {
            let app = boot.apps[if i < boot.app_count { i } else { 0 }];
            Queue::new(app.pid, app.client, app.input_epoch).unwrap_or_else(|_| fail(11))
        })
    };
    let queues = &mut queue_slots[..boot.app_count];
    let binding = Binding {
        epoch: boot.policy_epoch,
        service_pid: boot.policy_pid,
        client_id: 100,
        width: geometry.width,
        height: geometry.height,
        send: boot.input,
        receive: boot.input_reply,
    };
    #[cfg(feature = "console")]
    use console::Channel;
    #[cfg(not(feature = "console"))]
    use nieuw_os_input_client::NativeTransport as Channel;
    let mut input = Input::new(Channel, binding, 100_000).unwrap_or_else(|_| fail(12));
    let mut damage = Damage::new(geometry.width, geometry.height).unwrap_or_else(|_| fail(36));
    // Replacement compositors inherit trusted process-end records before the
    // first frame/readiness. No endpoint or first app frame exists for them.
    for (index, app) in boot.active_apps().iter().enumerate() {
        if let Some(ended) = app.ended {
            surfaces[index].retire();
            queues[index].retire();
            match ended {
                AppEnd::Clean => scene
                    .close_leaf(index, &mut damage)
                    .unwrap_or_else(|_| fail(41)),
                AppEnd::Abnormal => {
                    scene
                        .retire_leaf(index, &mut damage)
                        .unwrap_or_else(|_| fail(40));
                    scene.app_stopped(index);
                    record_retirement(index, boot.app_count);
                }
            }
        }
    }
    // Restored clean exits affect the dock width before the first frame.
    scene.refresh_frost(backing).unwrap_or_else(|_| fail(41));
    damage.mark(Rect::new(0, 0, geometry.width, geometry.height));
    // Complete the initial trusted frame before declaring compositor readiness.
    #[cfg(not(feature = "console"))]
    while let Some(rect) = damage.next_tile() {
        present(scene, backing, &mut display, rect, None).unwrap_or_else(|_| fail(13));
        if (rect.y as u32).is_multiple_of(64) {
            let _ = native::yield_now();
        }
    }
    #[cfg(not(feature = "console"))]
    focus(&boot);
    let ready = boot.ready(geometry.epoch).unwrap_or_else(|_| fail(14));
    send(boot.registry, &ready);
    support::put(472, 1);
    let mut opened = false;
    let mut io = NativeIpc;
    let mut presentation = Presentation::default();
    let mut pending_slots: [PendingReply; MAX_APPS] = core::array::from_fn(|_| None);
    let pending = &mut pending_slots[..boot.app_count];
    // SAFETY: Only here, once: `run` does not return.
    #[cfg(feature = "app-trees")]
    let mut trees = unsafe { Trees::new() };
    #[cfg(all(feature = "app-trees", feature = "sign-in"))]
    let mut waiting = view::Waiting::default();
    #[cfg(feature = "app-trees")]
    macro_rules! follow_tree {
        () => {
            if let Some(index) = trees.follow(scene, |index| boot.apps[index].pid) {
                queues[index].lose_focus();
            }
        };
    }
    // Apart from the other replies: a long tree holds up no shortcut, close or deadline.
    #[cfg(feature = "app-trees")]
    let mut tree_answers: [PendingReply; MAX_APPS] = core::array::from_fn(|_| None);
    let mut close_requests = CloseRequests::default();
    let mut clipboard = Clipboard::new();
    let mut clear_chord = ClearChord::default();
    let mut primary = PrimaryButton::default();
    let mut received = 0u64;
    let mut commits = 0u64;
    let mut rejected = 0u64;
    let mut input_events = 0u64;
    let mut last_buttons = 0u64;
    let mut next_input_tick = tick();
    let mut quiet = Quiet::default();
    // The input service promised to say when there is input, so asking for it can wait.
    let mut input_calls = false;
    let mut called_at = 0;
    let mut events_seen = 0;
    let mut app_pointer_capture: Option<usize> = None;
    let mut app_pointer_hover: Option<usize> = None;
    let mut input_backlog = false;
    let mut quantum_results = 0u64;
    let mut clock_tick = tick();
    // Nothing delivered yet: apps may have kept a value from a previous compositor.
    let mut appearance: Option<Shown> = None;
    // Both existing clock samples must revoke old input before delivering
    // replies. Repaint itself can take the turn across the deadline.
    macro_rules! lock_if_idle {
        ($now:expr) => {
            if scene
                .lock_if_idle(
                    $now,
                    &mut damage,
                    [&mut app_pointer_capture, &mut app_pointer_hover],
                    queues,
                    &mut clipboard,
                )
                .unwrap_or_else(|_| fail(23))
            {
                clear_chord = ClearChord::default();
                last_buttons = 0;
                #[cfg(feature = "app-trees")]
                follow_tree!();
            }
        };
    }
    // What was held or under way with the earlier input counts no more.
    macro_rules! resync {
        () => {{
            app_pointer_capture = None;
            app_pointer_hover = None;
            scene.cancel_palette_input(&mut damage);
            scene.cancel_pointer();
            scene.cancel_shell_pointer(&mut damage);
            clear_chord = ClearChord::default();
            for q in queues.iter_mut() {
                q.cancel(CancelReason::Resync).unwrap_or_else(|_| fail(20));
            }
            clipboard.revoke(queues).unwrap_or_else(|_| fail(39));
        }};
    }
    // The project service ends at a lock, and its question with it.
    macro_rules! project_service {
        () => {
            if let Some(service) = &mut projects {
                let now = Peer::read(support::word);
                if now != *service {
                    *service = now;
                    scene.shell.connect_projects(now.pid());
                }
            }
        };
    }
    // Before every use of the names, so none from before a lock counts after it.
    macro_rules! follow_documents {
        () => {
            #[cfg(feature = "sign-in")]
            let only = SIGN_IN.0.only_account();
            #[cfg(not(feature = "sign-in"))]
            let only = None;
            let files = boot.apps[FILES];
            let runs =
                files.ended.is_none() && !scene.is_retired(FILES) && !scene.shell.closed[FILES];
            let source = recent_documents::source(&scene.shell, only, runs.then_some(files.pid));
            if scene
                .shell
                .follow_documents(source, &mut queues[FILES])
                .unwrap_or_else(|_| fail(23))
            {
                damage.mark(Rect::new(0, 0, geometry.width, geometry.height));
            }
        };
    }
    macro_rules! project_question {
        ($message:expr) => {
            scene
                .project_question(
                    $message,
                    &mut damage,
                    [&mut app_pointer_capture, &mut app_pointer_hover],
                    queues,
                    &mut clipboard,
                )
                .unwrap_or_else(|_| fail(23))
        };
    }
    #[cfg(feature = "document-apps")]
    macro_rules! app_question {
        ($message:expr) => {
            scene
                .app_question(
                    $message,
                    tick(),
                    &mut damage,
                    [&mut app_pointer_capture, &mut app_pointer_hover],
                    queues,
                    &mut clipboard,
                )
                .unwrap_or_else(|_| fail(23))
        };
    }
    #[cfg(not(feature = "console"))]
    let ours = true;
    loop {
        // Share the turn clock for the shell and polling. Input ACK and SUR1
        // expiry need fresh samples as IPC can yield to another process.
        let turn_now = tick();
        #[cfg(feature = "console")]
        let ours = match console::begin(false) {
            None => {
                (input_calls, input_backlog) = (false, false);
                if scene.shell.page() != Page::Lock {
                    // Nothing of this turn stays; the apps lose the keyboard below.
                    scene.shell.lock();
                }
                if let Err(attempt) = console::powerless(
                    boot.display.handle(),
                    &[boot.input, boot.focus],
                    &[boot.input_reply, boot.focus_reply],
                    false,
                ) {
                    fail(900 + attempt);
                }
                false
            }
            Some((_, false)) => true,
            Some((_, true)) => {
                // Draw everything again, and keep nothing of an earlier turn.
                (presentation.frame, next_input_tick) = (None, turn_now);
                damage.abort_batch();
                // Also when this program missed the whole turn between.
                clipboard.clear(&queues).unwrap_or_else(|_| fail(23));
                scene.begin_turn(turn_now);
                (primary, last_buttons, input_calls) = (PrimaryButton::default(), 0, false);
                resync!();
                damage.mark(Rect::new(0, 0, geometry.width, geometry.height));
                display = DisplayClient::new(NativeTransport, boot.display);
                input = Input::new(Channel, binding, 100_000).unwrap_or_else(|_| fail(12));
                let same = display
                    .geometry()
                    .map(|now| (now.width, now.height) == (geometry.width, geometry.height));
                if same == Ok(true) {
                    take_focus(&boot)
                } else {
                    refused(()).unwrap_or_else(|()| fail(8));
                    false
                }
            }
        };
        lock_if_idle!(turn_now);
        scene
            .revoke_new_cover(
                &mut damage,
                [&mut app_pointer_capture, &mut app_pointer_hover],
                queues,
                &mut clipboard,
            )
            .unwrap_or_else(|_| fail(23));
        scene.shell.set_time(turn_now);
        // Sign-in counts in milliseconds: its waits, and the end of a request
        // without an answer. A tick is 10 ms.
        let was = (
            scene.shell.blocks_apps(),
            scene.shell.hidden,
            scene.shell_bounds(),
        );
        if scene.shell.advance_time(turn_now.saturating_mul(10)) {
            scene.mark_shell_damage(was, &mut damage);
        }
        if let Some(status) = network::read(support::word, turn_now) {
            if scene.shell.set_network_status(status) {
                // The record may be shown in both the status area and Settings.
                damage.mark(Rect::new(0, 0, geometry.width, geometry.height));
                support::put(network::REPORT, status.state as u64);
            }
        }
        if let Some(report) =
            scene.follow_input(support::word(no_input::FACT), turn_now, &mut damage)
        {
            support::put(no_input::REPORT, report);
        }
        if turn_now.saturating_sub(clock_tick) >= 6000 {
            clock_tick = turn_now;
            if scene.shell.set_clock(wall_clock()) {
                scene.mark_clock_damage(&mut damage);
            }
        }
        // With sign-in also init says that the session is open.
        if opened
            && scene.finish_unlock(
                damage.has_pending(),
                core::array::from_fn::<_, MAX_APPS, _>(|i| {
                    let completed = surfaces.get(i).and_then(Receiver::completed_frame);
                    scene.shown_frame(i, completed)
                }),
            )
        {
            damage.mark(Rect::new(0, 0, geometry.width, geometry.height));
        }
        let mut ingress_empty = false;
        let mut received_this_pass = false;
        // One look each second also ends a promise that got lost.
        if input_calls && turn_now.saturating_sub(called_at) >= CALL_TICKS {
            input_calls = false;
        }
        if ours && !input_calls && turn_now >= next_input_tick {
            next_input_tick = turn_now
                .checked_add(INPUT_POLL_TICKS)
                .unwrap_or_else(|| fail(37));
            input_backlog = true;
            for _ in 0..4 {
                let offer = match input.outstanding() {
                    Some(offer) => Some(offer),
                    None => match input.peek() {
                        Ok(Peek::Empty) => None,
                        Ok(Peek::Offer(o)) => Some(o),
                        Err(error) => {
                            refused(error).unwrap_or_else(|_| fail(15));
                            break;
                        }
                    },
                };
                let keys = scene.preview_keys(offer.as_ref().map(|offer| offer.event()));
                if offer.is_none() && keys.event.is_none() {
                    scene.input_drained(turn_now);
                    input_backlog = false;
                    break;
                }
                // Without an answer the offer comes back after the release.
                let offer = offer.filter(|_| !keys.owed);
                let mut next_primary = primary;
                let right_primary = scene.shell.settings().input.right_primary;
                let event = keys
                    .event
                    .map(|event| next_primary.map(event, right_primary))
                    .and_then(|event| scene.prepare_input(event));
                let mut refuse = false;
                if !scene.shell.blocks_apps() && event.is_some_and(|e| scene.session_action(e)) {
                    match close_requests.before_session_action(
                        turn_now,
                        &queues[scene.focused],
                        pending[scene.focused].is_some(),
                    ) {
                        Delivery::Wait => break,
                        Delivery::Refuse => refuse = true,
                        Delivery::Deliver => {}
                    }
                }
                input_events = input_events.checked_add(1).unwrap_or_else(|| fail(16));
                // Commit shell/window policy only after the input service
                // confirms that this offer was not superseded in the meantime.
                let superseded = offer.is_some_and(|offer| {
                    input
                        .ack(&offer)
                        .or_else(|e| refused(e).map(|()| AckOutcome::Superseded))
                        .unwrap_or_else(|_| fail(24))
                        == AckOutcome::Superseded
                });
                if let Some(struck) = keys.struck.filter(|_| !superseded) {
                    scene.shell.strike(struck);
                }
                scene.set_sticky(
                    if superseded {
                        Default::default()
                    } else {
                        keys.sticky
                    },
                    &mut damage,
                );
                let decision = scene
                    .accept_acknowledged_input(
                        tick(),
                        event.filter(|_| !refuse && !superseded),
                        &mut damage,
                        [&mut app_pointer_capture, &mut app_pointer_hover],
                        queues,
                        &mut clipboard,
                    )
                    .unwrap_or_else(|_| fail(23));
                primary = if superseded {
                    PrimaryButton::default()
                } else {
                    next_primary
                };
                if decision == AckDecision::Locked {
                    clear_chord = ClearChord::default();
                    last_buttons = 0;
                    continue;
                }
                if superseded {
                    resync!();
                    continue;
                }
                let AckDecision::Forward(event) = decision else {
                    continue;
                };
                let previous = scene.focused;
                let previous_mode = scene.workspace_mode();
                let previous_bodies = scene.windows.map(|window| window.body);
                let previous_visible =
                    core::array::from_fn::<_, MAX_APPS, _>(|index| scene.visible(index));
                let queue_generations = core::array::from_fn::<_, MAX_APPS, _>(|i| {
                    queues.get(i).map_or(0, Queue::generation)
                });
                let was_blocked = scene.shell.blocks_apps();
                let was_hidden = scene.shell.hidden;
                let overlay_was_open = scene.overlay_is_open();
                let palette_was_open = scene.palette_is_open() || scene.switcher_is_open();
                let palette_key = match event {
                    Event::Key(key) => {
                        scene
                            .switcher_key(key, &mut damage)
                            .unwrap_or_else(|_| fail(17))
                            || scene
                                .palette_key(key, &mut damage)
                                .unwrap_or_else(|_| fail(17))
                    }
                    _ => false,
                };
                if !palette_was_open && (scene.palette_is_open() || scene.switcher_is_open()) {
                    app_pointer_capture = None;
                    scene.cancel_shell_pointer(&mut damage);
                    clear_chord = ClearChord::default();
                    for queue in queues.iter_mut() {
                        queue
                            .leave(CancelReason::Resync)
                            .unwrap_or_else(|_| fail(20));
                    }
                }
                let switcher_before_shell = scene.switcher_is_open();
                let was_panel = scene.shell_bounds();
                let pass = nieuw_os_window_session::shell::Effect {
                    consumed: false,
                    changed: false,
                    command: ShellCommand::None,
                };
                // Before the shell: the installer's page takes every key.
                #[cfg(feature = "fault-injection")]
                if matches!(event, Event::Key(key)
                    if key.key == PhysicalKey::F12 && key.action == KeyAction::Press)
                {
                    // SAFETY: Deliberate CPL3 fault only in the explicitly
                    // selected acceptance executable; no host instruction.
                    unsafe {
                        core::arch::asm!("ud2", options(noreturn));
                    }
                }
                let effect = match event {
                    Event::Key(_) if palette_key => nieuw_os_window_session::shell::Effect {
                        consumed: true,
                        changed: false,
                        command: ShellCommand::None,
                    },
                    Event::Key(key) => {
                        scene
                            .shell
                            .key(key, geometry.width, geometry.height, scene.scale)
                    }
                    // Veld overlays and their explicit trusted-header control
                    // own their pointer route while apps are uncovered. The
                    // switcher also owns its button-up tail after dismissal.
                    Event::Mouse { x, y, .. } if scene.veld_owns_pointer(x, y) => {
                        nieuw_os_window_session::shell::Effect {
                            consumed: false,
                            changed: false,
                            command: ShellCommand::None,
                        }
                    }
                    Event::Mouse { input: mouse, x, y } => scene.shell.mouse(
                        (x, y),
                        mouse.changed.left() && mouse.buttons.left(),
                        mouse.buttons.left(),
                        geometry.width,
                        geometry.height,
                        scene.scale,
                    ),
                    Event::Cancel(_) | Event::PointerLeave => {
                        scene.cancel_shell_pointer(&mut damage);
                        pass
                    }
                    // Compositor-owned: one from the input service is dropped.
                    Event::Appearance { .. } | Event::Documents { .. } => {
                        nieuw_os_window_session::shell::Effect {
                            consumed: true,
                            changed: false,
                            command: ShellCommand::None,
                        }
                    }
                };
                let power = match effect.command {
                    ShellCommand::Shutdown => Some(9),
                    ShellCommand::Restart => Some(10),
                    _ if !effect.consumed
                        && matches!(event, Event::Key(key)
                        if key.key == PhysicalKey::F10 && !key.modifiers.shift() && key.action == KeyAction::Press) =>
                    {
                        Some(9)
                    }
                    _ => None,
                };
                if let Some(op) = power {
                    scene.ask_stop(op, turn_now);
                }
                if effect.changed || power.is_some() {
                    scene.cancel_pointer();
                    // A key press changes one cap. Only its release can edit the
                    // field, switch layouts or activate the selected result.
                    if let Some(key) =
                        scene
                            .shell
                            .pressed_key_bounds(scene.width, scene.height, scene.scale)
                    {
                        damage.mark(key);
                    } else {
                        let was = (was_blocked, was_hidden, was_panel);
                        scene.mark_shell_damage(was, &mut damage);
                    }
                }
                if effect.consumed {
                    if let Event::Mouse { input: mouse, x, y } = event {
                        scene.update_pointer(x, y, &mut damage);
                        last_buttons = u64::from(mouse.buttons.bits());
                        // The shell owns this pointer: no app keeps a grab or hover.
                        if let Some(captured) = app_pointer_capture.take() {
                            queues[captured]
                                .cancel(CancelReason::Resync)
                                .unwrap_or_else(|_| fail(22));
                        }
                        if let Some(hovered) = app_pointer_hover.take() {
                            queues[hovered]
                                .push(Event::PointerLeave)
                                .unwrap_or_else(|_| fail(22));
                        }
                    }
                }
                match effect.command {
                    ShellCommand::Activate(index) => {
                        scene.select(index).unwrap_or_else(|_| fail(17));
                    }
                    ShellCommand::Notifications => scene.open_notifications(&mut damage),
                    ShellCommand::Windows => scene.show_windows(&mut damage),
                    ShellCommand::Open(index) => scene.ask_open(index),
                    ShellCommand::OpenDocument(line) => scene
                        .shell
                        .documents
                        .open(line, scene.focused, &mut queues[FILES])
                        .unwrap_or_else(|_| fail(23)),
                    ShellCommand::Type(key, modifiers) => {
                        scene.type_into_front(key, modifiers, queues);
                    }
                    ShellCommand::RunQuantum => {
                        if Outgoing::new(CONTROL, &[quantum::RUN])
                            .and_then(|message| native::send(boot.registry, &message))
                            .is_err()
                        {
                            scene.shell.quantum_update(&[quantum::FAILED]);
                        }
                    }
                    _ => {}
                }
                let clear = match event {
                    Event::Key(key) if !palette_key || key.action == KeyAction::Release => {
                        clear_chord.key(key)
                    }
                    _ => ClearAction::Pass,
                };
                if !effect.consumed {
                    match event {
                        Event::Key(_) if clear != ClearAction::Pass => {
                            if clear == ClearAction::Clear {
                                clipboard.clear(queues).unwrap_or_else(|_| fail(39));
                            }
                        }
                        Event::Key(key) if key.key == PhysicalKey::F6 => {
                            if key.action == KeyAction::Press {
                                scene.cycle().unwrap_or_else(|_| fail(17));
                            }
                        }
                        #[cfg(feature = "fault-injection")]
                        Event::Key(key) if key.key == PhysicalKey::F11 => {
                            if key.action == KeyAction::Press {
                                EXPIRE_MATERIAL.store(true, core::sync::atomic::Ordering::Relaxed);
                            }
                        }
                        // Shift+F10 remains the app context-menu chord.
                        Event::Key(key)
                            if key.key == PhysicalKey::F10 && !key.modifiers.shift() => {}
                        Event::Key(key) => {
                            if scene.focused_visible() {
                                if copy_gesture(key) {
                                    clipboard.clear(queues).unwrap_or_else(|_| fail(39));
                                }
                                scene.type_key(key, queues).unwrap_or_else(|_| fail(19));
                            } else {
                                scene.stopped_key(key);
                            }
                        }
                        Event::Cancel(reason) => {
                            last_buttons = 0;
                            app_pointer_capture = None;
                            app_pointer_hover = None;
                            scene.cancel_palette_input(&mut damage);
                            scene.cancel_pointer();
                            for q in queues.iter_mut() {
                                q.cancel(reason).unwrap_or_else(|_| fail(20));
                            }
                        }
                        Event::PointerLeave => {
                            if let Some(captured) = app_pointer_capture.take() {
                                queues[captured]
                                    .cancel(CancelReason::Resync)
                                    .unwrap_or_else(|_| fail(22));
                            } else if let Some(hovered) = app_pointer_hover {
                                queues[hovered]
                                    .push(Event::PointerLeave)
                                    .unwrap_or_else(|_| fail(22));
                            }
                            app_pointer_hover = None;
                        }
                        Event::Appearance { .. } | Event::Documents { .. } => {}
                        Event::Mouse { input: mouse, x, y } => {
                            last_buttons = u64::from(mouse.buttons.bits());
                            let recipient = scene
                                .mouse_with_damage(
                                    x,
                                    y,
                                    mouse.changed.left() && mouse.buttons.left(),
                                    mouse.buttons.left(),
                                    &mut damage,
                                )
                                .unwrap_or_else(|_| fail(21));
                            if let Some(hovered) = app_pointer_hover {
                                if recipient != Some(hovered)
                                    && app_pointer_capture != Some(hovered)
                                    && !scene.overlay_is_open()
                                {
                                    // No outside coordinates or button state cross
                                    // the app boundary; leaving is not focus loss.
                                    queues[hovered]
                                        .push(Event::PointerLeave)
                                        .unwrap_or_else(|_| fail(22));
                                }
                            }
                            app_pointer_hover = recipient;
                            if let Some(index) = recipient {
                                if mouse.changed.left() && mouse.buttons.left() {
                                    app_pointer_capture = Some(index);
                                } else if mouse.changed.left() && !mouse.buttons.left() {
                                    app_pointer_capture = None;
                                }
                                let b = scene.windows[index].body;
                                // Translate only into the immutable assigned app-local
                                // rectangle. Window movement never widens its bounds.
                                queues[index]
                                    .push(Event::Mouse {
                                        input: mouse,
                                        x: x - b.x as u32,
                                        y: y - b.y as u32,
                                    })
                                    .unwrap_or_else(|_| fail(22));
                            } else if let Some(captured) = app_pointer_capture.take() {
                                // Leaving an app body must cancel an app-local press
                                // or selection drag; do not retain an invisible grab.
                                queues[captured]
                                    .cancel(CancelReason::Resync)
                                    .unwrap_or_else(|_| fail(22));
                            }
                        }
                    }
                }
                if let Some(index) = scene.take_close_request() {
                    close_requests.request(index).unwrap_or_else(|_| fail(41));
                }
                if was_blocked != scene.shell.blocks_apps() {
                    // Entering or leaving a trusted cover: close every Veld
                    // overlay, release a swallowed overlay press and end
                    // all app input; a lock also drops what waits and clears copied text.
                    scene
                        .revoke_cover_input(
                            &mut damage,
                            [&mut app_pointer_capture, &mut app_pointer_hover],
                            queues,
                            &mut clipboard,
                        )
                        .unwrap_or_else(|_| fail(23));
                    if was_hidden != scene.shell.hidden {
                        damage.mark(scene.shell_damage(was_blocked, was_hidden, was_panel));
                    }
                } else if was_hidden != scene.shell.hidden {
                    // Hiding an inactive window can restore the original
                    // focused index, so focus-damage alone cannot erase it.
                    // Per-window FocusLost and clipboard revoke follow below;
                    // a minimize keeps copied text for the other window.
                    damage.mark(scene.shell_damage(was_blocked, was_hidden, was_panel));
                }
                // From one page to a stricter one, such as from Search to the lock: no
                // app reads one more key in this turn.
                scene
                    .revoke_new_cover(
                        &mut damage,
                        [&mut app_pointer_capture, &mut app_pointer_hover],
                        queues,
                        &mut clipboard,
                    )
                    .unwrap_or_else(|_| fail(23));
                // Super+Tab already cancelled input above. Search and Orbit open later.
                if (!overlay_was_open && scene.overlay_is_open())
                    || (!switcher_before_shell && scene.switcher_is_open())
                {
                    app_pointer_capture = None;
                    app_pointer_hover = None;
                    scene.cancel_shell_pointer(&mut damage);
                    clear_chord = ClearChord::default();
                    for queue in queues.iter_mut() {
                        queue
                            .leave(CancelReason::Resync)
                            .unwrap_or_else(|_| fail(20));
                    }
                }
                for (index, was_visible) in previous_visible.into_iter().enumerate() {
                    if was_visible && !scene.visible(index) && index != previous {
                        if app_pointer_hover == Some(index) {
                            app_pointer_hover = None;
                        }
                        queues[index]
                            .leave(CancelReason::FocusLost)
                            .unwrap_or_else(|_| fail(23));
                    }
                }
                if previous_visible[previous]
                    && !scene.visible(previous)
                    && scene.focused == previous
                {
                    if app_pointer_capture == Some(previous) {
                        app_pointer_capture = None;
                    }
                    if app_pointer_hover == Some(previous) {
                        app_pointer_hover = None;
                    }
                    queues[previous]
                        .leave(CancelReason::FocusLost)
                        .unwrap_or_else(|_| fail(23));
                    clipboard.revoke(queues).unwrap_or_else(|_| fail(39));
                }
                if scene.workspace_mode() != previous_mode
                    || scene.windows.map(|window| window.body) != previous_bodies
                {
                    if let Some(captured) = app_pointer_capture.take() {
                        queues[captured]
                            .cancel(CancelReason::Resync)
                            .unwrap_or_else(|_| fail(20));
                    }
                    if let Some(hovered) = app_pointer_hover.take() {
                        queues[hovered]
                            .push(Event::PointerLeave)
                            .unwrap_or_else(|_| fail(22));
                    }
                }
                if scene.focused != previous {
                    // A real click into the new body may already own a new grab;
                    // drop only the old focus's capture, never the new title drag.
                    if app_pointer_capture == Some(previous) {
                        app_pointer_capture = None;
                    }
                    if app_pointer_hover == Some(previous) {
                        app_pointer_hover = None;
                    }
                    queues[previous]
                        .leave(CancelReason::FocusLost)
                        .unwrap_or_else(|_| fail(23));
                    mark_focus(scene, &mut damage);
                }
                if queue_generations
                    != core::array::from_fn::<_, MAX_APPS, _>(|i| {
                        queues.get(i).map_or(0, Queue::generation)
                    })
                {
                    clipboard.revoke(queues).unwrap_or_else(|_| fail(39));
                }
            }
        }
        if let Some(op) = scene
            .stop_due(
                support::word(936),
                turn_now,
                &mut damage,
                [&mut app_pointer_capture, &mut app_pointer_hover],
                queues,
                &mut clipboard,
            )
            .unwrap_or_else(|_| fail(17))
        {
            send(
                boot.registry,
                &Outgoing::new(CONTROL, &[op]).unwrap_or_else(|_| fail(18)),
            );
        }
        if scene.shell.repeat_backspace(turn_now) {
            if scene.shell.blocks_apps() {
                damage.mark(scene.shell.panel(scene.width, scene.height, scene.scale));
            } else {
                scene.repeat_into_front(PhysicalKey::Backspace, queues);
            }
        }
        let mut changed = false;
        #[cfg(feature = "sign-in")]
        {
            AUTH.0.set(Peer::read(|word| {
                support::word(AUTH_AT as u64 + word - 1000)
            }));
            changed |= SIGN_IN
                .0
                .pump(turn_now.saturating_mul(10), &mut scene.shell);
            if scene.shell.take_recovery_restart() {
                // As the button Restart, which stays on the page if this has to wait.
                scene.ask_stop(10, turn_now);
            }
            let binding = nieuw_os_sdk_runtime::preferences::Transport::binding(
                &mut nieuw_os_sdk_runtime::preferences::Native {
                    word: support::word,
                },
            );
            changed |= scene.shell.update_personal_pins(&mut pins, binding);
        }
        if let Some(link) = boot.settings {
            changed |= scene.shell.settings_tick(turn_now);
            if let Some(frame) = scene.shell.take_settings_request() {
                let message = Outgoing::new(proto::TAG, &frame).unwrap_or_else(|_| fail(42));
                if native::send(link.send, &message).is_err() {
                    changed |= scene.shell.settings_send_failed();
                }
            }
        }
        #[cfg(feature = "sign-in")]
        scene.cover_view(&mut VIEWS.0.borrow_mut());
        for _ in 0..4 {
            let Some(reply) = services.and_then(service_reply) else {
                break;
            };
            received_this_pass = true;
            let message = (
                reply.sender(),
                reply.cap_count(),
                reply.tag(),
                reply.payload(),
            );
            project_service!();
            if let Some(installer) = (scene.shell.installer())
                .filter(|_| boot.installer.is_some_and(|link| link.pid == message.0))
            {
                if message.1 == 0 {
                    if let Some(wish) = installer.receive(false, message.2, message.3) {
                        *scene.shell.wish() = Some(wish);
                    }
                }
            } else if projects.is_some_and(|service| service.pid() == message.0) {
                project_question!(Some(message));
            } else {
                changed |= (scene.shell).settings_reply(message.0, message.1, message.2, message.3);
                changed |= scene.note_lost_change();
            }
        }
        // After the services, and one question in each turn: a reader that asks without end
        // does not fill their queue and costs one view in each turn.
        #[cfg(feature = "sign-in")]
        if let Ok(question) = native::receive(boot.asked) {
            // A reader that only waits does not keep the screen awake.
            #[cfg(feature = "app-trees")]
            let waits = view::waits(question.payload());
            #[cfg(not(feature = "app-trees"))]
            let waits = false;
            received_this_pass |= !waits;
            if question.cap_count() != 0 {
                let _ = native::close_received_caps(&question);
            } else if question.tag() == view::TAG && waits {
                #[cfg(feature = "app-trees")]
                waiting.keep(
                    question.sender(),
                    question.payload(),
                    native::assist_of(boot.observe, question.sender())
                        .ok()
                        .filter(|_| opened && ours),
                );
            } else if question.tag() == view::TAG {
                #[cfg(not(feature = "app-trees"))]
                let window = None;
                // What came before in this turn may have covered the window.
                #[cfg(feature = "app-trees")]
                follow_tree!();
                #[cfg(feature = "app-trees")]
                let window = trees.window();
                show_reader(
                    &boot,
                    opened && ours,
                    scene,
                    window,
                    question.sender(),
                    question.payload(),
                );
            }
        }
        if changed {
            damage.mark(Rect::new(0, 0, geometry.width, geometry.height));
        }
        if boot.settings.is_some() {
            support::put(settings::REPORT, scene.shell.settings_report());
        }
        project_service!();
        project_question!(None);
        #[cfg(feature = "document-apps")]
        {
            app_question!(None);
            scene.shell.app_answers(|bytes| {
                Outgoing::new(CONTROL, bytes)
                    .is_ok_and(|message| native::send(boot.registry, &message).is_ok())
            });
        }
        let to = projects.and_then(|service| service.send());
        if let (Some(to), Some(questions)) = (to, scene.shell.questions()) {
            // One attempt for each: this never waits for the service.
            while let Some(message) = questions.outgoing() {
                match native::send(to, &message) {
                    Ok(()) => questions.sent(),
                    Err(e) if e.is_again() => break,
                    Err(_) => questions.lost(),
                }
            }
        }
        if scene.shell.installer().is_some() {
            scene.shell.tick_installer(tick());
        }
        if let Some(link) = boot.installer {
            let (to, message) = match scene.shell.wish() {
                Some(Wish::Look) => (link.send, Some(Message::Look)),
                Some(Wish::Inside(list, index, first)) => (
                    link.send,
                    Some(Message::Inside {
                        list: *list,
                        index: *index,
                        first: *first,
                    }),
                ),
                Some(Wish::Again(list, index)) => (
                    link.send,
                    Some(Message::Again {
                        list: *list,
                        index: *index,
                    }),
                ),
                Some(Wish::Stop) => (link.send, Some(Message::Stop)),
                // Init asks the kernel for the right to write; the service only gets it.
                Some(Wish::Install(consent)) => (
                    boot.registry,
                    Some(Message::Install(consent.plan().target().identity)),
                ),
                Some(Wish::Restart | Wish::Shutdown) | None => (link.send, None),
            };
            if let Some(message) = message {
                let message =
                    Outgoing::new(install::TAG, &message.encode()).unwrap_or_else(|_| fail(18));
                // Without an answer the screen says that it does not know.
                if !native::send(to, &message).is_err_and(|e| e.is_again()) {
                    *scene.shell.wish() = None;
                }
            }
        }
        if let Some(installer) = scene.shell.installer() {
            let now = installer.generation();
            let frame = ProgressFrame::current(installer, scene.scale);
            // Pending tiles can already show a different control state, even
            // if it changes back before this frame completes.
            if frame != progress_frame {
                progress_frame = None;
            }
            // Progress waits for the frame that is being drawn: reports that come
            // faster would keep every frame, and so every control, from counting.
            let (drawn, previous) = installer_drawn;
            if now.1 != drawn.1 || now != drawn && !damage.has_pending() {
                let panel = (scene.shell).panel(geometry.width, geometry.height, scene.scale);
                let progress = scene.shell.installer().and_then(|i| {
                    (progress_frame.is_some() && now.1 == drawn.1 && previous == panel)
                        .then(|| {
                            install::render::view(i, geometry.width, geometry.height, scene.scale)
                        })
                        .flatten()
                });
                if let Some(view) = progress {
                    ProgressFrame::mark(view, &mut damage);
                } else {
                    damage.mark(previous);
                    damage.mark(panel);
                }
                progress_frame = frame;
                installer_drawn = (now, panel);
            }
        }
        // Only a confirmed, shown setting can reach app presentation.
        if let Some(shown) = scene.look_change(appearance, &mut damage) {
            scene
                .push_look(&mut queues[..], shown, appearance, tick(), &mut damage)
                .unwrap_or_else(|_| fail(43));
            appearance = Some(shown);
        }
        follow_documents!();
        let before_paint = tick();
        for (index, surface) in surfaces.iter().enumerate() {
            scene.follow_restyle(index, surface.completed_frame(), before_paint, &mut damage);
        }
        scene.appear(before_paint, &mut damage);
        damage.track_title_controls(scene);
        // Without a change on the screen there is no copy time to include: one sample is enough.
        let paints = damage.has_pending();
        #[cfg(feature = "app-trees")]
        follow_tree!();
        if ours {
            #[cfg(feature = "app-trees")]
            trees.picture(scene, |index| boot.apps[index].pid);
            repaint(
                scene,
                backing,
                &mut display,
                &mut damage,
                32,
                &mut presentation,
            )
            .or_else(refused)
            .unwrap_or_else(|_| fail(25));
        }
        // A cover that became due while staging supersedes the unpublished frame.
        let before_present = if paints { tick() } else { before_paint };
        lock_if_idle!(before_present);
        if ours {
            presentation
                .publish(scene, &mut display, &mut damage)
                .or_else(refused)
                .unwrap_or_else(|_| fail(25));
        }
        // Include display copy time in the original reply and idle deadlines.
        let now = if paints { tick() } else { before_present };
        if now != before_present {
            lock_if_idle!(now);
        }
        if !damage.has_pending() {
            scene.question_painted(now);
            if scene.shell.shuts_down(installer_drawn.0)
                && scene
                    .prepare_session_stop(support::word(936))
                    .unwrap_or_else(|_| fail(17))
            {
                send(
                    boot.registry,
                    &Outgoing::new(CONTROL, &[9]).unwrap_or_else(|_| fail(18)),
                );
            }
        }
        for index in 0..scene.active_count() {
            if let Some(to) = boot.apps[index]
                .surface_reply
                .filter(|_| pending[index].is_none())
            {
                if let Some(reply) = surfaces[index].expire(now).unwrap_or_else(|_| fail(30)) {
                    rejected += 1;
                    pending[index] = Some(ReplyWork::Message(
                        to,
                        Outgoing::new(sur::TAG, reply.bytes()).unwrap_or_else(|_| fail(31)),
                        now,
                    ));
                }
            }
            if flush_reply(
                index,
                now,
                &mut pending[index],
                &mut queues[index],
                &mut surfaces[index],
                &mut io,
                &mut ReplyContext {
                    boot: &boot,
                    clipboard: &mut clipboard,
                    scene,
                },
            ) {
                retire_rejected(
                    index,
                    &mut rejected,
                    [&mut app_pointer_capture, &mut app_pointer_hover],
                    scene,
                    &mut damage,
                );
            }
        }
        #[cfg(feature = "app-trees")]
        for (index, answer) in tree_answers[..boot.app_count].iter_mut().enumerate() {
            // The flushes above and those further on retire an app too.
            if scene.is_retired(index) {
                *answer = None;
            }
            if flush_reply(
                index,
                now,
                answer,
                &mut queues[index],
                &mut surfaces[index],
                &mut io,
                &mut ReplyContext {
                    boot: &boot,
                    clipboard: &mut clipboard,
                    scene,
                },
            ) {
                pending[index] = None;
                retire_rejected(
                    index,
                    &mut rejected,
                    [&mut app_pointer_capture, &mut app_pointer_hover],
                    scene,
                    &mut damage,
                );
            }
        }
        // An app that sleeps hears once that something waits; it then asks as always. An end of
        // the app shows at its next answer, so only a full queue counts here.
        for (index, queue) in queues.iter_mut().enumerate() {
            let Some(to) = boot.apps[index]
                .input_reply
                .filter(|_| queue.must_wake(scene.keyboard_focus_visible(index)))
            else {
                continue;
            };
            let message = Outgoing::new(wire::WAKE_TAG, &[]).unwrap_or_else(|_| fail(32));
            if !io.send(to, &message).is_err_and(|e| e.is_again()) {
                queue.woken();
            }
        }
        for _ in 0..16 {
            let message = match io.receive(boot.ingress) {
                Ok(m) => m,
                Err(e) if e.is_again() => {
                    ingress_empty = true;
                    #[cfg(feature = "app-trees")]
                    trees.received(true);
                    break;
                }
                Err(_) => fail(28),
            };
            received = received.checked_add(1).unwrap_or_else(|| fail(29));
            received_this_pass = true;
            #[cfg(feature = "app-trees")]
            trees.received(false);
            if message.cap_count() != 0 {
                let _ = native::close_received_caps(&message);
                rejected += 1;
                continue;
            }
            if message.sender() == boot.init_pid
                && message.tag() == CONTROL
                && message.payload() == [5]
            {
                presentation
                    .abort(&mut display, &mut damage)
                    .unwrap_or_else(|_| fail(25));
                clipboard.clear(queues).unwrap_or_else(|_| fail(39));
                for reply in pending.iter_mut() {
                    *reply = None;
                }
                native::exit(0);
            }
            // Init answers a consent on its own channel, not on that of the installer.
            if message.sender() == boot.init_pid && message.tag() == install::TAG {
                if let Some(installer) = scene.shell.installer() {
                    let _ = installer.receive(true, message.tag(), message.payload());
                    continue;
                }
            }
            // App exit from init (#1041): [11, slot, kind], kind 0 clean, 1 abnormal.
            if message.sender() == boot.init_pid && message.tag() == CONTROL {
                #[cfg(feature = "sign-in")]
                if message.payload() == SESSION_LOCKED {
                    opened = false;
                    VIEWS.0.borrow_mut().clear();
                    #[cfg(feature = "app-trees")]
                    trees.clear();
                    #[cfg(feature = "app-trees")]
                    waiting.clear();
                    // Not a second time after a lock of the person: that asked for this one.
                    presentation
                        .abort(&mut display, &mut damage)
                        .unwrap_or_else(|_| fail(25));
                    if scene.session_locked() {
                        damage.mark(Rect::new(0, 0, geometry.width, geometry.height));
                    }
                    continue;
                }
                #[cfg(feature = "sign-in")]
                let open = session_opened(message.payload()).is_some();
                #[cfg(not(feature = "sign-in"))]
                let open = message.payload() == SESSION_OPEN;
                if open {
                    opened = true;
                    if scene.release() {
                        #[cfg(feature = "session-preview")]
                        scene.shell.open(nieuw_os_window_session::shell::Page::Lock);
                        damage.mark(Rect::new(0, 0, geometry.width, geometry.height));
                    }
                    continue;
                }
                if message.payload() == [STOP_REFUSED, 2] {
                    if scene
                        .stop_waits(
                            &mut damage,
                            [&mut app_pointer_capture, &mut app_pointer_hover],
                            queues,
                            &mut clipboard,
                        )
                        .unwrap_or_else(|_| fail(23))
                    {
                        damage.mark(Rect::new(0, 0, geometry.width, geometry.height));
                    }
                    continue;
                }
                if let [STOP_REFUSED] | [STOP_REFUSED, 1] = message.payload() {
                    if scene
                        .stop_refused(
                            message.payload().len() == 2,
                            &mut damage,
                            [&mut app_pointer_capture, &mut app_pointer_hover],
                            queues,
                            &mut clipboard,
                        )
                        .unwrap_or_else(|_| fail(23))
                    {
                        damage.mark(Rect::new(0, 0, geometry.width, geometry.height));
                    }
                    continue;
                }
                if scene.shell.quantum_update(message.payload()) {
                    if message.payload()[0] == quantum::RESULT {
                        quantum_results = quantum_results.saturating_add(1);
                    }
                    damage.mark(Rect::new(0, 0, geometry.width, geometry.height));
                    continue;
                }
                if message.payload().first() == Some(&quantum::RESULT) {
                    // Repaint the failure notice without counting a completion.
                    rejected += 1;
                    damage.mark(Rect::new(0, 0, geometry.width, geometry.height));
                    continue;
                }
                if let &[OPEN_ANSWER, slot, outcome] = message.payload() {
                    let index = usize::from(slot);
                    let at = STARTED_AT as u64;
                    let started = core::array::from_fn(|i| support::word(at + i as u64 * 8));
                    let previous = scene.focused;
                    if outcome == 0 {
                        support::put(at + 56, 0);
                    }
                    if !scene.is_starting(index) {
                        continue;
                    }
                    let geometry = (outcome == 0
                        && boot.take_started(&mut words, index, started).is_ok())
                    .then(|| boot.apps[index].surface_epoch)
                    .and_then(|epoch| scene.reopen(index, epoch, backing, &mut damage).ok());
                    if let Some(geometry) = geometry {
                        let app = boot.apps[index];
                        surfaces[index] = receiver(index, app.pid, geometry);
                        queues[index] = Queue::new(app.pid, app.client, app.input_epoch)
                            .unwrap_or_else(|_| fail(11));
                        pending[index] = None;
                        #[cfg(feature = "app-trees")]
                        {
                            tree_answers[index] = None;
                        }
                        clipboard.restart(index);
                        if previous != index {
                            // Outside the input loop: keys and a held button of the app
                            // that loses the focus end here.
                            for owner in [&mut app_pointer_capture, &mut app_pointer_hover] {
                                owner.take_if(|slot| *slot == previous);
                            }
                            if scene.focused != previous && boot.apps[previous].ended.is_none() {
                                queues[previous]
                                    .leave(CancelReason::FocusLost)
                                    .unwrap_or_else(|_| fail(23));
                                clipboard.revoke(queues).unwrap_or_else(|_| fail(39));
                            }
                        }
                        // Every app hears the colours again, so the new one does too.
                        appearance = None;
                    } else {
                        scene.open_refused(index, outcome, &mut damage);
                    }
                    continue;
                }
                #[cfg(feature = "document-apps")]
                if app_question!(Some(message.payload())) {
                    continue;
                }
                if let &[STOP_ANSWERED, op @ (9 | 10)] = message.payload() {
                    scene.ask_stop(op, turn_now);
                    continue;
                }
                if let &[SHOW_APP, slot] = message.payload() {
                    scene
                        .show_app(
                            usize::from(slot),
                            &mut damage,
                            [&mut app_pointer_capture, &mut app_pointer_hover],
                            queues,
                            &mut clipboard,
                        )
                        .unwrap_or_else(|_| fail(23));
                    continue;
                }
                if let &[window_size::REFUSED, slot] = message.payload() {
                    scene.refuse_size(usize::from(slot));
                    continue;
                }
                if let &[11, slot, kind @ (0 | 1)] = message.payload() {
                    let index = usize::from(slot);
                    if index < boot.app_count {
                        // Init reconciles ends after replacement readiness,
                        // including those already in the kernel boot record.
                        // Init answers a start before it reports an end, so an app that is
                        // starting hears here of its earlier process.
                        if scene.shell.closed[index] || scene.is_starting(index) {
                            continue;
                        }
                        pending[index] = None;
                        #[cfg(feature = "app-trees")]
                        {
                            tree_answers[index] = None;
                        }
                        if !scene.is_retired(index) {
                            // Every retirement path already released the app once.
                            release_app(&boot, index, &mut surfaces[index], &mut queues[index]);
                        }
                        if kind == 0 {
                            for owner in [&mut app_pointer_capture, &mut app_pointer_hover] {
                                if *owner == Some(index) {
                                    *owner = None;
                                }
                            }
                            scene
                                .close_leaf(index, &mut damage)
                                .unwrap_or_else(|_| fail(41));
                            scene.refresh_frost(backing).unwrap_or_else(|_| fail(41));
                        } else if !scene.is_retired(index) {
                            record_retirement(index, boot.app_count);
                            retire_rejected(
                                index,
                                &mut rejected,
                                [&mut app_pointer_capture, &mut app_pointer_hover],
                                scene,
                                &mut damage,
                            );
                        } else {
                            // Init confirmed an exit after the surface was already retired.
                            // Refresh the existing notice without posting a dismissed one again.
                            damage.mark(scene.paint_bounds(index));
                            damage.mark(scene.clipboard_notice_bounds());
                            damage.mark(scene.notifications_paint_bounds());
                        }
                        if kind != 0 {
                            scene.app_stopped(index);
                        }
                        continue;
                    }
                }
            }
            let Some(index) = boot
                .active_apps()
                .iter()
                .position(|a| a.ended.is_none() && a.pid == message.sender())
            else {
                rejected += 1;
                continue;
            };
            // What came before in this turn may have covered the window.
            #[cfg(feature = "app-trees")]
            follow_tree!();
            #[cfg(feature = "app-trees")]
            if message.tag() == TREE && (pending[index].is_some() || tree_answers[index].is_some())
            {
                trees.extra(message.sender(), now);
                rejected += 1;
                continue;
            }
            if pending[index].is_some() {
                rejected += 1;
                continue;
            }
            let (Some(surface_reply), Some(input_reply)) =
                (boot.apps[index].surface_reply, boot.apps[index].input_reply)
            else {
                rejected += 1;
                continue;
            };
            // The answer goes after the next picture, so one piece of an app counts per turn.
            #[cfg(feature = "app-trees")]
            if message.tag() == TREE {
                if let Some(answer) = trees.accept(message.sender(), now, message.payload()) {
                    let answer = Outgoing::new(TREE, &answer).unwrap_or_else(|_| fail(31));
                    tree_answers[index] = Some(ReplyWork::Message(surface_reply, answer, now));
                } else {
                    rejected += 1;
                }
                continue;
            }
            if message.tag() == sur::TAG {
                let epoch = sur::Header::decode_versioned(message.payload()).map(|(h, _)| h.epoch);
                if let Some(geometry) = epoch.ok().and_then(|e| scene.bind_size(index, e)) {
                    // Another window size: what belongs to the old epoch ends here.
                    surfaces[index] = receiver(index, boot.apps[index].pid, geometry);
                    queues[index].renew();
                    scene.restart_frames(index);
                }
            }
            if message.tag() == clip::TAG {
                let request = match clip::Request::decode(message.payload()) {
                    Ok(request) => request,
                    Err(_) => {
                        rejected += 1;
                        continue;
                    }
                };
                let reply = clipboard.accept(
                    index,
                    scene.focused,
                    message.sender(),
                    &queues[index],
                    request,
                );
                pending[index] = Some(ReplyWork::Clipboard(input_reply, reply, now));
                if flush_reply(
                    index,
                    now,
                    &mut pending[index],
                    &mut queues[index],
                    &mut surfaces[index],
                    &mut io,
                    &mut ReplyContext {
                        boot: &boot,
                        clipboard: &mut clipboard,
                        scene,
                    },
                ) {
                    retire_rejected(
                        index,
                        &mut rejected,
                        [&mut app_pointer_capture, &mut app_pointer_hover],
                        scene,
                        &mut damage,
                    );
                }
                continue;
            }
            if message.tag() == wire::TAG
                && queues[index].sleep(message.sender(), message.payload())
            {
                continue;
            }
            let (tag, payload, to) = if message.tag() == sur::TAG {
                let reply = if let Some(reply) =
                    surfaces[index].expire(now).unwrap_or_else(|_| fail(30))
                {
                    rejected += 1;
                    reply
                } else {
                    match surfaces[index].accept(message.sender(), now, message.payload()) {
                        Ok(Action::Staged) => continue,
                        Ok(
                            Action::Info(reply) | Action::Retain(reply) | Action::Cursor(_, reply),
                        ) => reply,
                        Ok(Action::Documents(list, names, reply)) => {
                            follow_documents!();
                            if scene.shell.documents.take(list, names) {
                                damage.mark(Rect::new(0, 0, geometry.width, geometry.height));
                            }
                            reply
                        }
                        Ok(Action::DocumentOpened(list, line, opened, reply)) => {
                            follow_documents!();
                            let answered = scene
                                .shell
                                .document_opened(
                                    (list, line),
                                    opened,
                                    scene.focused,
                                    &mut queues[FILES],
                                )
                                .unwrap_or_else(|_| fail(23));
                            match answered {
                                Answered::Nothing => {}
                                Answered::Repaint => {
                                    damage.mark(Rect::new(0, 0, geometry.width, geometry.height));
                                }
                                Answered::Front => scene
                                    .show_files(
                                        &mut damage,
                                        [&mut app_pointer_capture, &mut app_pointer_hover],
                                        queues,
                                        &mut clipboard,
                                    )
                                    .unwrap_or_else(|_| fail(23)),
                            }
                            reply
                        }
                        Ok(Action::Commit(token)) => {
                            let Some(result) = surfaces[index]
                                .commit_batched(token, now, |rect, pixels| {
                                    let damaged = scene
                                        .copy_tile(index, rect, pixels, backing)
                                        .map_err(|_| ())?;
                                    if scene.restyle_tile(index, now) || scene.size_is_bound(index)
                                    {
                                        // Not on screen before the whole frame is there.
                                        return Ok(());
                                    }
                                    if scene.switcher_is_open() {
                                        damage.mark(scene.switcher_preview(index).map_err(|_| ())?);
                                    }
                                    // A large desktop frame can outlast the SUR reply deadline.
                                    // Restore its damage before submitting this tile directly.
                                    if presentation.frame.is_some() {
                                        presentation.abort(&mut display, &mut damage)?;
                                        damage.drain_interrupted();
                                    }
                                    present(scene, backing, &mut display, damaged, None)
                                        .or_else(refused)
                                })
                                .unwrap_or_else(|_| fail(30))
                            else {
                                // A deferred batch tile: copied, no reply until
                                // the batch's closing tile.
                                commits += 1;
                                continue;
                            };
                            if surfaces[index].completed_frame().is_some() {
                                scene.finish_size(index, &mut damage);
                            }
                            if result.status().is_ok() {
                                commits += 1;
                            } else {
                                rejected += 1;
                            }
                            result
                        }
                        Err(error) => {
                            rejected += 1;
                            let Some(reply) =
                                surfaces[index].reject(message.sender(), message.payload(), error)
                            else {
                                continue;
                            };
                            reply
                        }
                    }
                };
                (
                    sur::TAG,
                    Outgoing::new(sur::TAG, reply.bytes()).unwrap_or_else(|_| fail(31)),
                    surface_reply,
                )
            } else if message.tag() == wire::TAG {
                let reply = match scene.answer_input(
                    index,
                    &mut queues[index],
                    (message.sender(), message.payload()),
                    surfaces[index].frame(),
                    now,
                ) {
                    Ok(r) => r,
                    Err(_) => {
                        rejected += 1;
                        continue;
                    }
                };
                (
                    wire::TAG,
                    Outgoing::new(wire::TAG, &reply).unwrap_or_else(|_| fail(32)),
                    input_reply,
                )
            } else {
                rejected += 1;
                continue;
            };
            let _ = tag;
            pending[index] = Some(ReplyWork::Message(to, payload, now));
            if flush_reply(
                index,
                now,
                &mut pending[index],
                &mut queues[index],
                &mut surfaces[index],
                &mut io,
                &mut ReplyContext {
                    boot: &boot,
                    clipboard: &mut clipboard,
                    scene,
                },
            ) {
                retire_rejected(
                    index,
                    &mut rejected,
                    [&mut app_pointer_capture, &mut app_pointer_hover],
                    scene,
                    &mut damage,
                );
            }
        }
        for index in 0..boot.app_count {
            if close_requests.take_ready(
                index,
                &queues[index],
                pending[index].is_some(),
                !scene.is_retired(index) && !scene.shell.closed[index],
            ) {
                send(
                    boot.registry,
                    &Outgoing::new(CONTROL, &[APP_CLOSE_REQUEST, index as u8])
                        .unwrap_or_else(|_| fail(18)),
                );
            }
        }
        scene.settle_board(app_pointer_capture.is_some(), &mut damage);
        scene.compact(backing);
        if let Some(request) = scene.take_open_request(&mut damage) {
            let request = Outgoing::new(CONTROL, &request).unwrap_or_else(|_| fail(18));
            send(boot.registry, &request);
        }
        if let Some(request) = scene.take_size_request(|i| {
            surfaces
                .get(i)
                .is_some_and(|s| s.completed_frame().is_some_and(|n| n != 0))
        }) {
            let request = Outgoing::new(CONTROL, &request).unwrap_or_else(|_| fail(18));
            send(boot.registry, &request);
        }
        // ADR-CURSOR-APP-ROLE-20261217 item 7: the pointer recipient's own role,
        // otherwise the compositor's; damage only on change. Over an app that takes
        // no input the pointer waits, whatever the app asked for before.
        let mut unanswered = [false; MAX_APPS];
        for (queue, unanswered) in queues.iter_mut().zip(&mut unanswered) {
            *unanswered = queue.unanswered(now);
        }
        let role = match scene.pointer_recipient() {
            Some(index) if unanswered[index] => cursor::Role::Busy,
            Some(index) => surfaces[index].cursor(),
            None => scene.own_pointer_role(),
        };
        scene.set_pointer_role(role, &mut damage);
        let focused = scene.focused;
        if scene.set_app_is_busy(
            close_requests.app_is_busy(&queues[focused], pending[focused].is_some()),
        ) {
            damage.mark(scene.clipboard_notice_bounds());
        }
        if scene.set_clipboard_notice(clipboard.notice()) {
            damage.mark(scene.clipboard_notice_bounds());
            if scene.notifications_are_open() {
                damage.mark(scene.notifications_paint_bounds());
            }
        }
        // Timer observers may preempt between volatile stores. Retire the
        // previous ready flag before publishing a new page/input counter, then
        // release readiness last, as the two app publishers already do.
        support::put(528, 0);
        let reported = scene.reported_pointer(last_buttons);
        for (at, v) in [
            (400, 1),
            (408, received),
            // From SUR1 version 2 on, COMMITS counts backing copies, including
            // deferred tiles of a batch that later fails: not confirmed tiles.
            (416, commits),
            (424, input_events),
            (432, rejected),
            (440, scene.focused as u64),
            (448, scene.moves),
            (456, scene.switches),
            (464, surfaces[0].completed_frame().unwrap_or(0)),
            (480, surfaces[1].completed_frame().unwrap_or(0)),
            (496, reported[0]),
            (504, reported[1]),
            (512, reported[2]),
            (520, scene.shell.page() as u64),
            // Inside this sequence, so 528 tells whether this result is on screen.
            (920, quantum_results),
            // Drawn cursor role, for the native slice-6 gate.
            (544, u64::from(scene.pointer_role().wire())),
        ] {
            support::put(at, v);
        }
        support::put(
            528,
            u64::from(!damage.has_pending() && !scene.is_appearing()),
        );
        // At the end of the turn: every piece and every page of this turn counts.
        #[cfg(feature = "app-trees")]
        {
            // Long before the longer sleep, which needs no deadline for it.
            const _: () = assert!(STALL < Quiet::AFTER_TICKS);
            trees.expire(now);
            follow_tree!();
            #[cfg(feature = "sign-in")]
            if opened && ours {
                wake_reader(&boot, &mut waiting, trees.now());
            } else {
                waiting.clear();
            }
        }
        let quiescent = CompositorState {
            ingress_empty,
            received: received_this_pass,
            #[cfg(not(feature = "app-trees"))]
            reply_pending: pending.iter().any(Option::is_some),
            #[cfg(feature = "app-trees")]
            reply_pending: pending.iter().chain(&tree_answers).any(Option::is_some),
            input_pending: queues.iter().any(Queue::has_pending) || close_requests.has_pending(),
            input_backlog,
            surface_pending: surfaces.iter().any(Receiver::has_pending),
            damage_pending: ours && (damage.has_pending() || scene.is_appearing()),
        }
        .quiescent();
        let used = core::mem::replace(&mut events_seen, input_events) != input_events;
        if !quiet.follow(quiescent && !used, now) {
            input_calls = false;
        } else if ours && !input_calls {
            input_calls = input
                .wake_compositor()
                .or_else(|e| refused(e).map(|()| false))
                .unwrap_or_else(|_| fail(15));
            called_at = now;
        }
        #[cfg(feature = "sign-in")]
        {
            native::erase_stack();
            support::put(BETWEEN, 1);
        }
        if input_calls {
            let mut from = [boot.ingress; 4];
            from[1] = boot.input_reply;
            let mut count = 2;
            if let Some(services) = services {
                from[count] = services;
                count += 1;
            }
            #[cfg(feature = "sign-in")]
            {
                from[count] = boot.asked;
                count += 1;
            }
            let ready = idle
                .rest(true, &from[..count], REST_TICKS, &mut NativeIdle)
                .unwrap_or_else(|_| fail(33));
            if ready & 2 != 0 {
                input_calls = false;
                next_input_tick = 0;
            }
        } else {
            idle.pause(quiescent, boot.ingress, &mut NativeIdle)
                .unwrap_or_else(|_| fail(33));
        }
        #[cfg(feature = "sign-in")]
        support::put(BETWEEN, 0);
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    fail(99)
}
