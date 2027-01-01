#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! A-FMT-1 table editor: the native format-app shell around the host-tested
//! `Document`. It runs in the existing window-session app slot with the same
//! six endpoint grants as the calculator: no key, network, raw-input or display
//! authority. In an image with document apps it also has a link to the volume
//! service, which gives it only the document that a person opened from Files
//! (ADR-OPEN-DOCUMENT-20261222); init says which one. Only the `sample` test
//! profile has a built-in table.
extern crate alloc;

use nieuw_os_sdk_runtime::app_control;
#[path = "../../system/src/support.rs"]
mod support;
// The app-slot startup words are the window-session slot ABI; reuse its reader.
#[path = "../../calculator/src/bootstrap.rs"]
mod bootstrap;
#[cfg(feature = "send-trees")]
mod full_tree;
#[cfg(feature = "send-trees")]
mod trees;

use bootstrap::{
    presentation::{end_turn, end_turn_until_input, open, resize, Channels},
    Bootstrap,
};
use core::{mem::MaybeUninit, ptr::addr_of_mut};
use nieuw_os_document_session::volume::{Buffers, VolumeSession};
use nieuw_os_heap_allocator::UserAllocator;
use nieuw_os_input_client::{AckOutcome, Event, Peek, Session};
type Input = Session<NativeTransport>;
use nieuw_os_sdk_runtime::{
    native, peer::Storage, Handle, NativeTransport, Outgoing, ReceiveEndpoint, SendEndpoint,
};
use nieuw_os_surface_protocol::RESIZE_CONTROL;
use nieuw_os_table_editor::{
    document::{Ask, Document, Target},
    document_view::View,
};
use volume_core::{
    notice::Notice,
    question::{Kind, Message},
};

const TAG: u64 = 0x5359_5354_454d_0001;
const POLLS: usize = 100_000;
const ARENA_BYTES: usize = 1280 * 1024;

#[global_allocator]
static ALLOCATOR: UserAllocator = UserAllocator::new();
// shortcut: fixed private BSS arena because this profile has no heap-growth
// syscall. Always in use: three document buffers (192 KiB), the largest table
// (256 KiB) and its results in view (80 KiB for 16 columns of 40 rows at
// 1920x1080, the largest surface), and the history of undo (32 KiB, from the first
// change); and once a newer version replaced the table, the one before it for undo
// (256 KiB). On top of these 816 KiB comes one of these: an
// export while it grows (at most 384 KiB), a newer version of the file with its bytes
// and what differs (336 KiB), or a calculation (240 KiB). An insert or a delete
// rewrites formulas in place: longer ones stay within the 256 KiB of the table, and
// a refused one keeps no memory. Cells that grew keep that memory after an undo:
// 13 KiB was measured, and no more than the history remembers (32 KiB). So at most
// 1232 KiB. tests/document.rs measures the largest files. Move to heap_grow
// when the profile has it.
#[cfg(not(feature = "send-trees"))]
const ARENA_SIZE: usize = ARENA_BYTES;
#[cfg(feature = "send-trees")]
const ARENA_SIZE: usize = ARENA_BYTES + trees::BYTES;
static mut ARENA: [MaybeUninit<u8>; ARENA_SIZE] = [MaybeUninit::uninit(); ARENA_SIZE];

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

/// Every message of the question that is not for an app to send, with the numbers of the
/// first questions, for the first two documents.
#[cfg(feature = "test-asking")]
fn forged(turn: u32) -> Message {
    use volume_core::question::{GIVEN, THIS};
    use Kind::*;
    let (kind, value, document) = [
        (Choice, THIS, true),
        (Given, GIVEN, true),
        (Checked, 1, false),
        (Proposed, 0, true),
        (Give, THIS, true),
        (Stop, 0, false),
        (Remind, 0, false),
    ][turn as usize % 7];
    let turn = turn / 7;
    Message {
        value,
        object: u64::from(document) * u64::from(turn % 2),
        revision: document.into(),
        ..Message::new(kind, if kind == Remind { 0 } else { 1 + turn / 2 % 40 })
    }
}
fn with_look(input: Input) -> Input {
    if cfg!(feature = "send-trees") {
        input.with_window_look_focus()
    } else {
        input.with_window_look()
    }
}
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
fn control(config: &Bootstrap) -> Option<app_control::Command> {
    app_control::receive(
        config.control,
        config.init_pid,
        TAG,
        support::word(656) == 1,
        &[Notice::SIZE, Message::SIZE],
    )
    .unwrap_or_else(|fault| fail(fault as u64))
}
/// The link to the volume service, or none in an image without document apps. It gives
/// no right to a document.
fn volume() -> Option<VolumeSession<NativeTransport>> {
    if support::word(720) == 0 {
        return None;
    }
    let handle = |at| Handle::from_raw(support::word(at)).unwrap_or_else(|_| fail(70));
    Some(link(
        support::word(744),
        support::word(736),
        SendEndpoint::from_handle(handle(720)),
        ReceiveEndpoint::from_handle(handle(728)),
    ))
}
fn link(
    epoch: u64,
    service: u64,
    send: SendEndpoint,
    receive: ReceiveEndpoint,
) -> VolumeSession<NativeTransport> {
    VolumeSession::new(NativeTransport, epoch, service, 0, send, receive, POLLS)
        .unwrap_or_else(|_| fail(71))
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
pub extern "C" fn table_main() -> ! {
    // SAFETY: ARENA is referenced only here, once, before any allocation; the
    // allocator takes exclusive ownership of this private RW/NX BSS range.
    let arena = unsafe { &mut *addr_of_mut!(ARENA) };
    ALLOCATOR.initialize(arena).unwrap_or_else(|_| fail(1));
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
    let Channels {
        mut input,
        mut surface,
        mut geometry,
    } = open(&config, window_session, POLLS).unwrap_or_else(|step| fail(step as u64));
    // Only the window compositor sends the theme.
    if window_session {
        input = with_look(input);
    }
    #[cfg(feature = "send-trees")]
    let mut trees = trees::Trees::new();
    let buffer = || alloc::vec![0; volume_core::MAX_LENGTH].leak();
    let buffers = Buffers {
        draft: buffer(),
        original: buffer(),
        staging: buffer(),
    };
    let mut editor: Document<'_, NativeTransport> = if cfg!(feature = "sample") {
        Document::sample(buffers).unwrap_or_else(|| fail(8))
    } else {
        Document::new(support::word(752) as usize, buffers)
    };
    // Again when the kernel replaced the service between the two reads.
    let (mut storage, session) = loop {
        let storage = Storage::read(support::word);
        // Wait for the first publication in the event loop. Connecting the
        // bootstrap pair now would make reconnect close those same handles.
        if storage.there.is_none() && (storage.configured() || storage.epoch() != 1) {
            break (storage, None);
        }
        let session = volume();
        if Storage::read(support::word) == storage {
            break (storage, session);
        }
    };
    if let Some(session) = session {
        editor.connect(session).unwrap_or_else(|_| fail(72));
    }
    // The person closes the window; it ends when nothing is unsaved any more.
    let mut closing = false;
    // The session wants to stop, and the person has not answered the question yet.
    let mut answering = false;
    let mut confirmed = None;
    // The person wants a document, and init has not heard it yet.
    let mut wish = false;
    #[cfg(feature = "test-asking")]
    let mut turn = 0u32;
    let mut gap = None;
    let mut gap_visible = false;
    let mut target_visible = false;
    let (mut frame, mut next_tile, mut presented) = (0u64, 0u64, 0u64);
    // Turns that the last step of a save waited for the picture.
    let mut save_wait_turns = 0;
    let (mut frames, mut tiles, mut keys, mut mice, mut acks) = (0, 0, 0, 0, 0);
    let mut paused = false;
    let mut lost = false;
    // While init replaces the display there is no time limit here: it would lose unsaved
    // cells, and init has its own. If init sees nothing wrong, nobody can answer a
    // question of this app, so it ends instead of refusing every shutdown.
    let mut wait = bootstrap::RecoveryWait::default();
    loop {
        if lost && !paused && wait.expired(native::monotonic_ticks().unwrap_or_else(|_| fail(96))) {
            fail(67);
        }
        // Before the messages: a right that comes again belongs to the new service.
        let now = Storage::read(support::word);
        if now != storage {
            storage = now;
            if let Some((pid, send, receive)) = now.there {
                // The cells stay. A failure is on the screen.
                let _ = editor.connect(link(now.epoch(), pid, send, receive));
                confirmed = None;
            }
        }
        // Confirm only the table still open, never a request waiting on its save.
        // A full registry must not cost unsaved cells. Retry on the next turn.
        let held = editor.held_object();
        if storage.there.is_some() && held != confirmed {
            if let Some(object) = held {
                let bytes = volume_core::notice::held(object as u8, storage.epoch());
                let message = Outgoing::new(TAG, &bytes).unwrap_or_else(|_| fail(90));
                if native::send(config.registry, &message).is_ok() {
                    confirmed = held;
                }
            } else {
                confirmed = None;
            }
        }
        // A full registry keeps the wish for the next turn.
        wish |= editor.take_wish();
        if wish && window_session {
            let ask = Message {
                save: true,
                ..Message::new(Kind::Ask, 0)
            };
            let message = Outgoing::new(TAG, &ask.encode()).unwrap_or_else(|_| fail(90));
            wish = native::send(config.registry, &message).is_err();
        }
        #[cfg(feature = "test-asking")]
        if window_session {
            turn = turn.wrapping_add(1);
            let send = |m: Message| {
                let message = Outgoing::new(TAG, &m.encode()).unwrap_or_else(|_| fail(90));
                let _ = native::send(config.registry, &message);
            };
            send(Message::new(Kind::Ask, 0));
            send(forged(turn));
        }
        // Only authenticated init control may retire or replace an owner.
        if let Some(message) = control(&config) {
            match message.payload() {
                // The session wants to stop: no, not before the person answers.
                [5] if editor.is_unsaved() || editor.is_saving() => {
                    editor.request_close();
                    send(config.registry, 6);
                    answering = window_session;
                }
                [12] if window_session && editor.is_open() => {
                    editor.request_close();
                    closing = true;
                }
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
                [RESIZE_CONTROL] if window_session && (paused || lost) => {}
                [RESIZE_CONTROL] if window_session => {
                    // Without channels the app waits for a new display, as after a loss.
                    let next = resize(&mut config, &mut input, &mut surface, POLLS);
                    lost = next.is_none();
                    if let Some(next) = next {
                        (input, surface, geometry) =
                            (with_look(next.input), next.surface, next.geometry);
                        (frame, next_tile, presented) = (0, 0, 0);
                        #[cfg(feature = "send-trees")]
                        trees.restart();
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
                    geometry = channels.geometry;
                    surface = channels.surface;
                    input = with_look(channels.input);
                    config = next;
                    frame = 0;
                    next_tile = 0;
                    presented = 0;
                    #[cfg(feature = "send-trees")]
                    trees.restart();
                    wait = bootstrap::RecoveryWait::default();
                    paused = false;
                    lost = false;
                    send(config.registry, 8);
                }
                // The person gave nothing, or the question is still open.
                bytes if bytes.len() == Message::SIZE => {
                    if Message::decode(bytes).is_none_or(|m| m.kind != Kind::None) {
                        fail(9)
                    }
                }
                bytes => {
                    let notice = Notice::decode(bytes).unwrap_or_else(|| fail(9));
                    if notice.again {
                        editor.open_again(notice.object, notice.revision);
                        continue;
                    }
                    editor.open(notice.object, notice.revision, true);
                    // The person went on with a file: a close that waited for a save ends
                    // here, so the window stays to say why that file does not open.
                    closing &= editor.ask().is_some();
                    answering &= editor.ask() == Some(Ask::Close);
                }
            }
            continue;
        }
        if paused || lost {
            native::yield_now().unwrap_or_else(|_| fail(97));
            continue;
        }
        let (width, height) = (
            u32::from(geometry.assigned.width),
            u32::from(geometry.assigned.height),
        );
        let tiles_per_frame = geometry.tiles();
        // At most four input offers per turn, like the calculator slot.
        let mut input_empty = false;
        for _ in 0..4 {
            #[cfg(not(feature = "send-trees"))]
            let peek = input.peek();
            #[cfg(feature = "send-trees")]
            let peek = input.peek_with_focus().map(|(peek, focus)| {
                trees.focus(focus);
                peek
            });
            let offer = match peek {
                Ok(Peek::Empty) => {
                    input_empty = true;
                    break;
                }
                Ok(Peek::Offer(offer)) => offer,
                Err(
                    nieuw_os_input_client::Error::Interrupted { protocol: None, .. }
                    | nieuw_os_input_client::Error::Closed,
                ) if window_session => {
                    lost = true;
                    break;
                }
                Err(_) => fail(30),
            };
            match input.ack(&offer) {
                Ok(AckOutcome::Acknowledged) => {
                    acks += 1;
                    match offer.event() {
                        Event::Key(key) => {
                            keys += 1;
                            editor.set_window_size(width, height, config.scale);
                            if !(gap_visible
                                && presented == editor.generation()
                                && gap.as_ref().is_some_and(|shown| editor.gap_key(shown, key)))
                            {
                                editor.window_key(
                                    key,
                                    target_visible && presented == editor.generation(),
                                );
                            }
                        }
                        Event::Mouse { input, x, y } => {
                            mice += 1;
                            let left = input.changed.left() && input.buttons.left();
                            let right = input.changed.right() && input.buttons.right();
                            // A click answers what the person sees, not a question
                            // that is not drawn yet.
                            if (left || right) && presented == editor.generation() {
                                // The view frees its results before a choice needs memory.
                                let target = View::with_gap(
                                    &editor,
                                    width,
                                    height,
                                    config.scale,
                                    gap.as_ref(),
                                )
                                .hit(x, y);
                                match (target, gap.as_ref()) {
                                    (
                                        Some(choice @ (Target::UseGap | Target::LeaveGap)),
                                        Some(shown),
                                    ) if left && gap_visible => editor.answer_gap(shown, choice),
                                    _ => editor.click(target, !left),
                                }
                            }
                        }
                        Event::Cancel(_) => editor.cancel_input(),
                        Event::Appearance { high_contrast } => {
                            editor.system_theme(high_contrast, offer.light());
                            editor.system_language(offer.language());
                            editor.system_text(offer.text_percent());
                        }
                        Event::PointerLeave | Event::Documents { .. } => {}
                    }
                }
                // The editor keeps no pointer state, and the draft stays open. The
                // cancel itself comes as an event.
                Ok(AckOutcome::Superseded) => {}
                Err(
                    nieuw_os_input_client::Error::Interrupted { protocol: None, .. }
                    | nieuw_os_input_client::Error::Closed,
                ) if window_session => {
                    lost = true;
                    break;
                }
                Err(_) => fail(31),
            }
        }
        // During the last step of a save this process waits for the disk, so the picture
        // first says that the save runs. Input that keeps changing it does not hold it up.
        if editor.commits_next()
            && !lost
            && presented != editor.generation()
            && save_wait_turns < 2 * tiles_per_frame
        {
            save_wait_turns += 1;
        } else {
            save_wait_turns = 0;
            editor.step();
        }
        if answering && !(editor.is_unsaved() || editor.is_saving()) {
            send(config.registry, app_control::STOP_ANSWERED);
            answering = false;
        }
        if closing && !editor.is_open() {
            if !(input.close().is_ok() & surface.close().is_ok()) {
                fail(10)
            }
            done(&config, false);
        }
        // Without a question or a save that is left, the person chose to go on.
        closing &= editor.ask().is_some() || editor.is_saving();
        // Another question means that the save failed: the session goes on.
        answering &= editor.ask() == Some(Ask::Close) || editor.is_saving();
        // At most eight tile transactions; a frame counts only after every
        // tile of the same generation got its real COMMIT reply.
        if frame != editor.generation() {
            frame = editor.generation();
            next_tile = 0;
        }
        if !lost && presented != frame {
            // All tile batches must use the same calculation, including on retry.
            if next_tile == 0 {
                gap = editor.formula_gap();
            }
            let view = View::with_gap(&editor, width, height, config.scale, gap.as_ref());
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
                tiles += 1;
                next_tile += 1;
                if next_tile == tiles_per_frame {
                    frames += 1;
                    target_visible = view.target_visible();
                    gap_visible = view.gap_visible();
                    presented = frame;
                    break;
                }
            }
        }
        #[cfg(feature = "send-trees")]
        if !lost && presented == editor.generation() {
            let view = View::with_gap(&editor, width, height, config.scale, gap.as_ref());
            let draft = editor.cells().draft();
            lost = (trees.step(&config, &view, (width, height), presented, draft)).is_err();
        }
        let cells = editor.cells();
        let (row, column) = cells.cursor();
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
            (464, cells.edits()),
            (472, cells.refusals()),
            (488, row as u64),
            (504, column as u64),
            (512, u64::from(cells.draft().is_some())),
            (520, cells.table().rows() as u64),
            (528, cells.table().columns() as u64),
            (632, u64::from(config.scale)),
        ] {
            support::put(at, value);
        }
        let ready = !lost && presented == editor.generation();
        support::put(400, u64::from(ready));
        // A running save needs the next turn at once.
        let idle = ready && input_empty && !editor.is_saving();
        #[cfg(not(feature = "send-trees"))]
        let shown = None;
        #[cfg(feature = "send-trees")]
        let (idle, shown) = (idle && trees.is_idle(presented), trees.shown());
        if editor.reads_again() {
            end_turn(idle, config.control)
        } else {
            // Another storage service shows within a second, and before any key or message counts.
            end_turn_until_input(idle, config.control, &mut input, shown)
        }
        .unwrap_or_else(|_| fail(97));
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    fail(99)
}
