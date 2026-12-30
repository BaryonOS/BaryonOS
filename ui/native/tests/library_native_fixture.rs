//! Source-bound host app-body oracles, never native or durable-disk evidence.
#[allow(dead_code)]
mod common;
use common::{controller, Host, Port, EPOCH, INPUT_EPOCH};
use nieuw_os_document_session::{
    volume::{Buffers, Error as StorageError},
    EditMode,
};
use nieuw_os_input_core::Event;
use nieuw_os_materiaal::{
    controller::{Controller, Error, Focus, InputEnvelope, Status},
    render::Frame,
    Scale, Viewport, TILE_HEIGHT, TILE_PIXELS, TILE_WIDTH,
};
use std::{io::Write, path::Path};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};
use volume_core::{service::Service, Status as VolumeStatus};

const ORIGINAL: &str = "een week aan de kust\n\nwe reizen met de trein en fietsen door de duinen\nhet huisje ligt vlak bij zee";
/// U03 writable rename; still matches the "reis" search of the later legs.
const RENAMED: &str = "Reisverslag";
/// FR-O07: occurs in ORIGINAL only, never in a document name.
const BODY_WORD: &str = "duinen";
const EDITED: &str = "een week aan de kust\n\nwe vertrekken op zaterdag en nemen de fiets mee\nhet huisje ligt vlak bij zee";

fn key(
    ui: &mut Controller<'_, Port>,
    sequence: &mut u64,
    key: PhysicalKey,
    control: bool,
    shift: bool,
    alt: bool,
) {
    for action in [KeyAction::Press, KeyAction::Release] {
        *sequence += 1;
        ui.deliver(InputEnvelope {
            epoch: INPUT_EPOCH,
            sequence: *sequence,
            generation: 1,
            event: Event::Key(KeyboardEvent {
                key,
                action,
                modifiers: KeyboardModifiers {
                    left_control: control,
                    left_shift: shift,
                    left_alt: alt,
                    ..KeyboardModifiers::default()
                },
            }),
        })
        .unwrap();
    }
}
/// Like `key`, for a key whose service call is expected to be refused: the
/// refusal is the point of the read-only oracles, so the error is returned.
fn refused(
    ui: &mut Controller<'_, Port>,
    sequence: &mut u64,
    physical: PhysicalKey,
    control: bool,
) -> Result<(), Error> {
    let mut outcome = Ok(());
    for action in [KeyAction::Press, KeyAction::Release] {
        *sequence += 1;
        let result = ui.deliver(InputEnvelope {
            epoch: INPUT_EPOCH,
            sequence: *sequence,
            generation: 1,
            event: Event::Key(KeyboardEvent {
                key: physical,
                action,
                modifiers: KeyboardModifiers {
                    left_control: control,
                    ..KeyboardModifiers::default()
                },
            }),
        });
        outcome = outcome.and(result.map(|_| ()));
    }
    outcome
}
fn plain(ui: &mut Controller<'_, Port>, sequence: &mut u64, physical: PhysicalKey) {
    key(ui, sequence, physical, false, false, false);
}
fn ctrl(ui: &mut Controller<'_, Port>, sequence: &mut u64, physical: PhysicalKey) {
    key(ui, sequence, physical, true, false, false);
}
fn text(ui: &mut Controller<'_, Port>, sequence: &mut u64, value: &str) {
    for ch in value.chars() {
        let physical = match ch.to_ascii_lowercase() {
            'a' => PhysicalKey::A,
            'b' => PhysicalKey::B,
            'c' => PhysicalKey::C,
            'd' => PhysicalKey::D,
            'e' => PhysicalKey::E,
            'f' => PhysicalKey::F,
            'g' => PhysicalKey::G,
            'h' => PhysicalKey::H,
            'i' => PhysicalKey::I,
            'j' => PhysicalKey::J,
            'k' => PhysicalKey::K,
            'l' => PhysicalKey::L,
            'm' => PhysicalKey::M,
            'n' => PhysicalKey::N,
            'o' => PhysicalKey::O,
            'p' => PhysicalKey::P,
            'q' => PhysicalKey::Q,
            'r' => PhysicalKey::R,
            's' => PhysicalKey::S,
            't' => PhysicalKey::T,
            'u' => PhysicalKey::U,
            'v' => PhysicalKey::V,
            'w' => PhysicalKey::W,
            'x' => PhysicalKey::X,
            'y' => PhysicalKey::Y,
            'z' => PhysicalKey::Z,
            ' ' => PhysicalKey::Space,
            '\n' => PhysicalKey::Enter,
            _ => panic!("unsupported test input"),
        };
        key(
            ui,
            sequence,
            physical,
            false,
            ch.is_ascii_uppercase(),
            false,
        );
    }
}
fn save(ui: &mut Controller<'_, Port>, sequence: &mut u64) {
    ctrl(ui, sequence, PhysicalKey::S);
    assert!(ui.document().is_saving());
    let mut complete = false;
    for _ in 0..8 {
        if ui.advance_save().unwrap() {
            complete = true;
            break;
        }
    }
    assert!(complete);
    assert!(!ui.document().is_dirty());
}
/// Shift+F10, and the fourth item of the document menu.
fn duplicate(ui: &mut Controller<'_, Port>, sequence: &mut u64) {
    key(ui, sequence, PhysicalKey::F10, false, true, false);
    for _ in 0..3 {
        plain(ui, sequence, PhysicalKey::Down);
    }
    plain(ui, sequence, PhysicalKey::Enter);
    while ui.document().is_saving() {
        ui.advance_save().unwrap();
    }
    assert!(matches!(ui.view().status, Status::Saved { .. }));
}
fn snapshot(ui: &Controller<'_, Port>, name: &str, directory: Option<&Path>) {
    let view = ui.view();
    assert!(view.desktop.is_none());
    assert!(!view.draw_pointer);
    let (width, height) = (view.viewport.width(), view.viewport.height());
    let frame = Frame::for_files(view);
    let mut pixels = vec![0; (width * height * 3) as usize];
    let mut tile = [0; TILE_PIXELS];
    for y in (0..height).step_by(TILE_HEIGHT as usize) {
        for x in (0..width).step_by(TILE_WIDTH as usize) {
            let rect = frame.render_tile(x, y, &mut tile).unwrap();
            for row in 0..rect.height {
                for column in 0..rect.width {
                    let pixel = tile[(row * rect.width + column) as usize];
                    let offset = (((rect.y + row) * width + rect.x + column) * 3) as usize;
                    pixels[offset..offset + 3].copy_from_slice(&[
                        (pixel >> 16) as u8,
                        (pixel >> 8) as u8,
                        pixel as u8,
                    ]);
                }
            }
        }
    }
    if let Some(directory) = directory {
        let mut file =
            std::fs::File::create_new(directory.join(format!("{width}x{height}-{name}.ppm")))
                .unwrap();
        write!(file, "P6\n{width} {height}\n255\n").unwrap();
        file.write_all(&pixels).unwrap();
        file.sync_all().unwrap();
    }
}

#[test]
fn native_library_walkthrough_and_cold_controller_oracles() {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            let directory =
                std::env::var_os("OS_WINDOW_FIXTURE_DIRECTORY").map(std::path::PathBuf::from);
            for (width, height, scale) in [
                (880, 510, Scale::Percent100),
                (1120, 660, Scale::Percent200),
            ] {
                let host = Host::new();
                let (mut draft, mut original, mut staging) = ([0; 4096], [0; 4096], [0; 4096]);
                let viewport = Viewport::new(width, height, scale, 1).unwrap();
                let mut ui = controller(
                    &host,
                    EditMode::ReadWrite,
                    Buffers {
                        draft: &mut draft,
                        original: &mut original,
                        staging: &mut staging,
                    },
                );
                ui.resize(viewport).unwrap();
                ui.set_compositor_cursor(true).unwrap();
                ui.refresh().unwrap();
                let mut seq = 0;
                snapshot(&ui, "library-empty", directory.as_deref());
                plain(&mut ui, &mut seq, PhysicalKey::Enter);
                plain(&mut ui, &mut seq, PhysicalKey::F2);
                text(&mut ui, &mut seq, "Reisnotities");
                plain(&mut ui, &mut seq, PhysicalKey::Enter);
                text(&mut ui, &mut seq, ORIGINAL);
                assert_eq!(ui.view().title, b"Reisnotities");
                assert_eq!(ui.view().contents, Some(ORIGINAL));
                snapshot(&ui, "library-named-draft", directory.as_deref());
                save(&mut ui, &mut seq);
                snapshot(&ui, "library-saved", directory.as_deref());
                ctrl(&mut ui, &mut seq, PhysicalKey::G);
                text(&mut ui, &mut seq, "Reis");
                plain(&mut ui, &mut seq, PhysicalKey::Enter);
                snapshot(&ui, "library-organized", directory.as_deref());
                ctrl(&mut ui, &mut seq, PhysicalKey::A);
                text(&mut ui, &mut seq, EDITED);
                assert_eq!(ui.view().contents, Some(EDITED));
                snapshot(&ui, "library-edited", directory.as_deref());
                save(&mut ui, &mut seq);
                snapshot(&ui, "library-revision-saved", directory.as_deref());
                key(&mut ui, &mut seq, PhysicalKey::H, false, false, true);
                snapshot(&ui, "library-history", directory.as_deref());
                // One earlier version: Version, Cancel, Restore (reading order, #447).
                plain(&mut ui, &mut seq, PhysicalKey::Tab);
                plain(&mut ui, &mut seq, PhysicalKey::Tab);
                assert_eq!(ui.view().focus, Focus::RestoreHistory);
                plain(&mut ui, &mut seq, PhysicalKey::Enter);
                assert_eq!(ui.view().contents, Some(ORIGINAL));
                assert!(!ui.document().is_dirty());
                snapshot(&ui, "library-restored", directory.as_deref());
                plain(&mut ui, &mut seq, PhysicalKey::Escape);
                ctrl(&mut ui, &mut seq, PhysicalKey::F);
                text(&mut ui, &mut seq, "reis");
                snapshot(&ui, "library-search", directory.as_deref());
                plain(&mut ui, &mut seq, PhysicalKey::Enter);
                snapshot(&ui, "library-opened", directory.as_deref());
                assert_eq!(ui.view().contents, Some(ORIGINAL));
                assert_eq!(host.borrow_mut().bytes(0), ORIGINAL.as_bytes());
                // Rename the saved document, then save: the service commits a new
                // revision under the new name (U03 writable rename).
                let commits = host.borrow_mut().service.counters.commits;
                plain(&mut ui, &mut seq, PhysicalKey::F2);
                text(&mut ui, &mut seq, RENAMED);
                plain(&mut ui, &mut seq, PhysicalKey::Enter);
                assert_eq!(ui.view().status, Status::Renamed);
                assert!(ui.document().is_dirty());
                save(&mut ui, &mut seq);
                assert_eq!(ui.view().title, RENAMED.as_bytes());
                assert_eq!(ui.view().contents, Some(ORIGINAL));
                assert_eq!(host.borrow_mut().service.counters.commits, commits + 1);
                snapshot(&ui, "library-renamed-saved", directory.as_deref());
                duplicate(&mut ui, &mut seq);
                assert_eq!(host.borrow_mut().bytes(1), ORIGINAL.as_bytes());
                snapshot(&ui, "library-duplicated", directory.as_deref());
                drop(ui);
                // Fresh controller state over the SAME real service/table, not a
                // seeded UI list. Actual cold VM/disk proof is the runner's job.
                let mut ui = controller(
                    &host,
                    EditMode::ReadWrite,
                    Buffers {
                        draft: &mut draft,
                        original: &mut original,
                        staging: &mut staging,
                    },
                );
                ui.resize(viewport).unwrap();
                ui.set_compositor_cursor(true).unwrap();
                ui.refresh().unwrap();
                let mut seq = 0;
                snapshot(&ui, "library-cold-list", directory.as_deref());
                ctrl(&mut ui, &mut seq, PhysicalKey::F);
                text(&mut ui, &mut seq, "reis");
                snapshot(&ui, "library-cold-search", directory.as_deref());
                plain(&mut ui, &mut seq, PhysicalKey::Enter);
                assert_eq!(ui.view().contents, Some(ORIGINAL));
                assert_eq!(ui.view().title, RENAMED.as_bytes());
                snapshot(&ui, "library-cold-opened", directory.as_deref());
                key(&mut ui, &mut seq, PhysicalKey::H, false, false, true);
                snapshot(&ui, "library-cold-history", directory.as_deref());
                // FR-O07: a word that occurs only in the body, never in a name,
                // finds the document through SEARCH (24) after the cold reopen.
                plain(&mut ui, &mut seq, PhysicalKey::Escape);
                plain(&mut ui, &mut seq, PhysicalKey::Escape);
                ctrl(&mut ui, &mut seq, PhysicalKey::F);
                // The field keeps the earlier "reis" query; clear it as a user would.
                for _ in 0..4 {
                    plain(&mut ui, &mut seq, PhysicalKey::Backspace);
                }
                assert_eq!(ui.view().workspace.query(), "");
                text(&mut ui, &mut seq, BODY_WORD);
                assert!(
                    !RENAMED.to_lowercase().contains(BODY_WORD) && ORIGINAL.contains(BODY_WORD)
                );
                assert_eq!(ui.view().objects.len(), 2);
                snapshot(&ui, "library-cold-content-search", directory.as_deref());
                plain(&mut ui, &mut seq, PhysicalKey::Enter);
                assert_eq!(ui.view().contents, Some(ORIGINAL));
                assert_eq!(ui.view().title, RENAMED.as_bytes());
                snapshot(&ui, "library-cold-content-opened", directory.as_deref());
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

/// U03-T3 part 2: the native read-only profile boots the library image with a
/// read-only volume service. These host oracles run the same real service in
/// read-only mode over a disk written by the writable walkthrough, so every
/// refusal below is a real `Service(Access)`, not a hand-built status.
#[test]
fn native_readonly_refusal_oracles() {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            let directory =
                std::env::var_os("OS_WINDOW_FIXTURE_DIRECTORY").map(std::path::PathBuf::from);
            let (width, height, scale) = (880, 510, Scale::Percent100);
            let host = Host::new();
            let (mut draft, mut original, mut staging) = ([0; 4096], [0; 4096], [0; 4096]);
            let viewport = Viewport::new(width, height, scale, 1).unwrap();
            {
                // The writable library walkthrough that produced the parent disk.
                let mut ui = controller(
                    &host,
                    EditMode::ReadWrite,
                    Buffers {
                        draft: &mut draft,
                        original: &mut original,
                        staging: &mut staging,
                    },
                );
                ui.resize(viewport).unwrap();
                ui.set_compositor_cursor(true).unwrap();
                ui.refresh().unwrap();
                let mut seq = 0;
                plain(&mut ui, &mut seq, PhysicalKey::Enter);
                plain(&mut ui, &mut seq, PhysicalKey::F2);
                text(&mut ui, &mut seq, "Reisnotities");
                plain(&mut ui, &mut seq, PhysicalKey::Enter);
                text(&mut ui, &mut seq, ORIGINAL);
                save(&mut ui, &mut seq);
                ctrl(&mut ui, &mut seq, PhysicalKey::G);
                text(&mut ui, &mut seq, "Reis");
                plain(&mut ui, &mut seq, PhysicalKey::Enter);
                ctrl(&mut ui, &mut seq, PhysicalKey::A);
                text(&mut ui, &mut seq, EDITED);
                save(&mut ui, &mut seq);
                key(&mut ui, &mut seq, PhysicalKey::H, false, false, true);
                plain(&mut ui, &mut seq, PhysicalKey::Tab);
                plain(&mut ui, &mut seq, PhysicalKey::Tab);
                plain(&mut ui, &mut seq, PhysicalKey::Enter);
                assert_eq!(ui.view().contents, Some(ORIGINAL));
                plain(&mut ui, &mut seq, PhysicalKey::Escape);
                ctrl(&mut ui, &mut seq, PhysicalKey::F);
                text(&mut ui, &mut seq, "reis");
                plain(&mut ui, &mut seq, PhysicalKey::Enter);
                plain(&mut ui, &mut seq, PhysicalKey::F2);
                text(&mut ui, &mut seq, RENAMED);
                plain(&mut ui, &mut seq, PhysicalKey::Enter);
                save(&mut ui, &mut seq);
                assert_eq!(ui.view().title, RENAMED.as_bytes());
                duplicate(&mut ui, &mut seq);
            }
            let disk_before = {
                let mut h = host.borrow_mut();
                let bytes = h.bytes(0);
                assert_eq!(bytes, ORIGINAL.as_bytes());
                let h = &mut *h;
                h.service = Service::recover(EPOCH, true, &mut h.disk).unwrap();
                bytes
            };
            let mut ui = controller(
                &host,
                EditMode::ReadWrite,
                Buffers {
                    draft: &mut draft,
                    original: &mut original,
                    staging: &mut staging,
                },
            );
            ui.resize(viewport).unwrap();
            ui.set_compositor_cursor(true).unwrap();
            ui.refresh().unwrap();
            let mut seq = 0;
            let access = || Error::Storage(StorageError::Service(VolumeStatus::Access));
            let denied = Status::Failed(access());
            snapshot(&ui, "readonly-list", directory.as_deref());
            ctrl(&mut ui, &mut seq, PhysicalKey::F);
            text(&mut ui, &mut seq, "reis");
            plain(&mut ui, &mut seq, PhysicalKey::Enter);
            assert_eq!(ui.view().contents, Some(ORIGINAL));
            assert_eq!(ui.view().status, Status::Opened);
            snapshot(&ui, "readonly-opened", directory.as_deref());
            // Organize into a new collection: the service refuses the write.
            ctrl(&mut ui, &mut seq, PhysicalKey::G);
            text(&mut ui, &mut seq, "Werk");
            assert_eq!(
                refused(&mut ui, &mut seq, PhysicalKey::Enter, false),
                Err(access())
            );
            assert_eq!(ui.view().status, denied);
            snapshot(&ui, "readonly-organize-denied", directory.as_deref());
            plain(&mut ui, &mut seq, PhysicalKey::Escape);
            assert_eq!(ui.view().status, denied);
            // A draft can still be typed; saving it is refused at BEGIN.
            ctrl(&mut ui, &mut seq, PhysicalKey::A);
            text(&mut ui, &mut seq, "x");
            assert_eq!(ui.view().contents, Some("x"));
            assert_eq!(ui.view().status, Status::Dirty);
            snapshot(&ui, "readonly-edited", directory.as_deref());
            assert_eq!(
                refused(&mut ui, &mut seq, PhysicalKey::S, true),
                Err(access())
            );
            assert_eq!(ui.view().status, denied);
            assert!(!ui.document().is_saving() && ui.document().is_dirty());
            snapshot(&ui, "readonly-save-denied", directory.as_deref());
            // Abandon the edit by typing the original text back: the draft is
            // clean again, which the native app requires before it will quit.
            ctrl(&mut ui, &mut seq, PhysicalKey::A);
            text(&mut ui, &mut seq, ORIGINAL);
            assert_eq!(ui.view().contents, Some(ORIGINAL));
            assert!(!ui.document().is_dirty());
            snapshot(&ui, "readonly-restored", directory.as_deref());
            let rejected = || host.borrow_mut().service.counters.rejected;
            // The refused organize and content save.
            assert_eq!(rejected(), 2);
            // Rename then save: the rename only changes the draft, so the service
            // first sees it at the save, which it refuses like a content save.
            plain(&mut ui, &mut seq, PhysicalKey::F2);
            text(&mut ui, &mut seq, "Vakantie");
            plain(&mut ui, &mut seq, PhysicalKey::Enter);
            assert_eq!(ui.view().status, Status::Renamed);
            assert!(ui.document().is_dirty());
            // A rename alone never reaches the service.
            assert_eq!(rejected(), 2);
            snapshot(&ui, "readonly-renamed", directory.as_deref());
            assert_eq!(
                refused(&mut ui, &mut seq, PhysicalKey::S, true),
                Err(access())
            );
            assert_eq!(ui.view().status, denied);
            assert!(!ui.document().is_saving() && ui.document().is_dirty());
            assert_eq!(rejected(), 3);
            snapshot(&ui, "readonly-rename-save-denied", directory.as_deref());
            // Rename back so the draft is clean and the native app can quit.
            plain(&mut ui, &mut seq, PhysicalKey::F2);
            text(&mut ui, &mut seq, RENAMED);
            plain(&mut ui, &mut seq, PhysicalKey::Enter);
            assert!(!ui.document().is_dirty());
            assert_eq!(ui.view().title, RENAMED.as_bytes());
            // Nothing is left to save, so the status must not ask for a save.
            assert_eq!(ui.view().status, Status::Opened);
            snapshot(&ui, "readonly-rename-restored", directory.as_deref());
            assert_eq!(rejected(), 3);
            assert_eq!(host.borrow_mut().service.counters.commits, 0);
            assert_eq!(host.borrow_mut().bytes(0), disk_before);
        })
        .unwrap()
        .join()
        .unwrap();
}

/// The client read-only mode must reject edits before reaching the service.
/// This is a host oracle for a separate native leg, not native evidence.
#[test]
fn native_readonly_mode_oracles() {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            use nieuw_os_materiaal::render::{SemanticId, SemanticNode};

            let host = Host::new();
            let (mut draft, mut original, mut staging) = ([0; 4096], [0; 4096], [0; 4096]);
            let viewport = Viewport::new(880, 510, Scale::Percent100, 1).unwrap();
            {
                // The writable library walkthrough that produced the parent disk.
                let mut ui = controller(
                    &host,
                    EditMode::ReadWrite,
                    Buffers {
                        draft: &mut draft,
                        original: &mut original,
                        staging: &mut staging,
                    },
                );
                ui.resize(viewport).unwrap();
                ui.set_compositor_cursor(true).unwrap();
                ui.refresh().unwrap();
                let mut seq = 0;
                plain(&mut ui, &mut seq, PhysicalKey::Enter);
                plain(&mut ui, &mut seq, PhysicalKey::F2);
                text(&mut ui, &mut seq, "Reisnotities");
                plain(&mut ui, &mut seq, PhysicalKey::Enter);
                text(&mut ui, &mut seq, ORIGINAL);
                save(&mut ui, &mut seq);
                ctrl(&mut ui, &mut seq, PhysicalKey::G);
                text(&mut ui, &mut seq, "Reis");
                plain(&mut ui, &mut seq, PhysicalKey::Enter);
                ctrl(&mut ui, &mut seq, PhysicalKey::A);
                text(&mut ui, &mut seq, EDITED);
                save(&mut ui, &mut seq);
                key(&mut ui, &mut seq, PhysicalKey::H, false, false, true);
                plain(&mut ui, &mut seq, PhysicalKey::Tab);
                plain(&mut ui, &mut seq, PhysicalKey::Tab);
                plain(&mut ui, &mut seq, PhysicalKey::Enter);
                assert_eq!(ui.view().contents, Some(ORIGINAL));
                plain(&mut ui, &mut seq, PhysicalKey::Escape);
                ctrl(&mut ui, &mut seq, PhysicalKey::F);
                text(&mut ui, &mut seq, "reis");
                plain(&mut ui, &mut seq, PhysicalKey::Enter);
                plain(&mut ui, &mut seq, PhysicalKey::F2);
                text(&mut ui, &mut seq, RENAMED);
                plain(&mut ui, &mut seq, PhysicalKey::Enter);
                save(&mut ui, &mut seq);
                assert_eq!(ui.view().title, RENAMED.as_bytes());
                duplicate(&mut ui, &mut seq);
            }
            {
                let mut h = host.borrow_mut();
                let h = &mut *h;
                h.service = Service::recover(EPOCH, true, &mut h.disk).unwrap();
            }
            let mut ui = controller(
                &host,
                EditMode::ReadOnly,
                Buffers {
                    draft: &mut draft,
                    original: &mut original,
                    staging: &mut staging,
                },
            );
            ui.resize(Viewport::new(880, 510, Scale::Percent100, 1).unwrap())
                .unwrap();
            ui.set_compositor_cursor(true).unwrap();
            ui.refresh().unwrap();
            let directory =
                std::env::var_os("OS_WINDOW_FIXTURE_DIRECTORY").map(std::path::PathBuf::from);
            let mut seq = 0;
            snapshot(&ui, "readonly-mode-list", directory.as_deref());
            ctrl(&mut ui, &mut seq, PhysicalKey::F);
            text(&mut ui, &mut seq, "reis");
            plain(&mut ui, &mut seq, PhysicalKey::Enter);
            assert_eq!(ui.view().contents, Some(ORIGINAL));
            assert_eq!(ui.view().revision, 5);
            assert_eq!(ui.view().title, RENAMED.as_bytes());
            assert!(!ui.view().editable && !ui.view().can_save);
            snapshot(&ui, "readonly-mode-opened", directory.as_deref());
            let pixels = |view| {
                let frame = Frame::new(view);
                let mut result = Vec::new();
                let mut tile = [0; TILE_PIXELS];
                for rect in frame
                    .tiles()
                    .filter(|rect| rect.y >= 176 && rect.y < 208 && rect.x < 512)
                {
                    let rect = frame.render_tile(rect.x, rect.y, &mut tile).unwrap();
                    result.extend_from_slice(&tile[..(rect.width * rect.height) as usize]);
                }
                result
            };
            let readonly_pixels = pixels(ui.view());
            {
                // Same disk, content, viewport, input sequence and revision;
                // only the client mode differs from the intended native leg.
                let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
                let mut wrong_mode = controller(
                    &host,
                    EditMode::ReadWrite,
                    Buffers {
                        draft: &mut d,
                        original: &mut o,
                        staging: &mut s,
                    },
                );
                wrong_mode
                    .resize(Viewport::new(880, 510, Scale::Percent100, 1).unwrap())
                    .unwrap();
                wrong_mode.set_compositor_cursor(true).unwrap();
                wrong_mode.refresh().unwrap();
                let mut wrong_seq = 0;
                ctrl(&mut wrong_mode, &mut wrong_seq, PhysicalKey::F);
                text(&mut wrong_mode, &mut wrong_seq, "reis");
                plain(&mut wrong_mode, &mut wrong_seq, PhysicalKey::Enter);
                assert_eq!(wrong_mode.view().contents, ui.view().contents);
                assert_eq!(wrong_mode.view().revision, ui.view().revision);
                assert_ne!(
                    pixels(wrong_mode.view()),
                    readonly_pixels,
                    "the mode-dependent opening frame must differ"
                );
            }
            let mut nodes = [SemanticNode::EMPTY; 64];
            let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
            assert!(!nodes[..count]
                .iter()
                .any(|node| node.id == SemanticId::Save && node.actions.activate));
            let document = nodes[..count]
                .iter()
                .find(|node| node.id == SemanticId::Document)
                .expect("document semantic node");
            assert!(document.read_only && !document.actions.set_value);

            let before = host.borrow().sends;
            let rejected = host.borrow().service.counters.rejected;
            let expected = Error::Storage(StorageError::ReadOnly);
            assert_eq!(
                refused(&mut ui, &mut seq, PhysicalKey::X, false),
                Err(expected)
            );
            assert_eq!(host.borrow().sends, before);
            assert_eq!(host.borrow().service.counters.rejected, rejected);
            assert!(!ui.document().is_dirty() && !ui.document().is_saving());
            snapshot(&ui, "readonly-mode-typing-refused", directory.as_deref());
            assert_eq!(
                refused(&mut ui, &mut seq, PhysicalKey::S, true),
                Err(expected)
            );
            assert_eq!(host.borrow().sends, before);
            assert_eq!(host.borrow().service.counters.rejected, rejected);
            assert!(!ui.document().is_dirty() && !ui.document().is_saving());
            snapshot(&ui, "readonly-mode-save-refused", directory.as_deref());
            assert_eq!(
                refused(&mut ui, &mut seq, PhysicalKey::F2, false),
                Err(expected)
            );
            assert_eq!(host.borrow().sends, before);
            assert_eq!(host.borrow().service.counters.rejected, rejected);
            assert!(!ui.document().is_dirty() && !ui.document().is_saving());
            snapshot(&ui, "readonly-mode-rename-refused", directory.as_deref());
            assert_eq!(
                refused(&mut ui, &mut seq, PhysicalKey::G, true),
                Err(expected)
            );
            assert_eq!(host.borrow().sends, before);
            assert_eq!(host.borrow().service.counters.rejected, rejected);
            assert!(!ui.document().is_dirty() && !ui.document().is_saving());
            snapshot(&ui, "readonly-mode-organize-refused", directory.as_deref());
            assert_eq!(ui.view().contents, Some(ORIGINAL));
            assert!(!ui.document().is_dirty() && !ui.document().is_saving());
            assert_eq!(host.borrow().sends, before);
            assert_eq!(host.borrow().service.counters.rejected, rejected);
            assert_eq!(host.borrow().service.counters.commits, 0);
        })
        .unwrap()
        .join()
        .unwrap();
}
