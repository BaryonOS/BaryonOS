//! Application-close decisions over the existing capability engine and volume
//! service. RAM sectors are host regression evidence, not native persistence.
#[allow(dead_code)]
mod common;
use nieuw_os_graphics::text::labels::UI;

use common::{controller, Host, Port, INPUT_EPOCH};
use nieuw_os_document_session::{
    volume::{Buffers, Error as StorageError},
    EditMode,
};
use nieuw_os_input_core::Event;
use nieuw_os_materiaal::{
    controller::{Controller, Error, Focus, InputEnvelope, Screen, Status},
    render::{Frame, SemanticId, SemanticNode, MAX_SEMANTIC_NODES},
    Scale, Viewport, TILE_PIXELS,
};
use std::{cell::RefCell, rc::Rc};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};
use volume_core::{service::Binding, wire};

fn run(
    mode: EditMode,
    test: impl FnOnce(&Rc<RefCell<Host>>, &mut Controller<'_, Port>) + Send + 'static,
) {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(move || {
            let host = Host::new();
            host.borrow_mut().seed(0, b"Original");
            let (mut draft, mut original, mut staging) = ([0; 1024], [0; 1024], [0; 1024]);
            let mut ui = controller(
                &host,
                mode,
                Buffers {
                    draft: &mut draft,
                    original: &mut original,
                    staging: &mut staging,
                },
            );
            test(&host, &mut ui);
        })
        .unwrap()
        .join()
        .unwrap();
}

fn activate(ui: &mut Controller<'_, Port>, id: SemanticId) -> Result<(), Error> {
    ui.activate_semantic(id, ui.view().generation)
}

fn key(ui: &mut Controller<'_, Port>, sequence: u64, key: PhysicalKey, control: bool) {
    ui.deliver(InputEnvelope {
        epoch: INPUT_EPOCH,
        sequence,
        generation: 1,
        event: Event::Key(KeyboardEvent {
            key,
            action: KeyAction::Press,
            modifiers: KeyboardModifiers {
                left_control: control,
                ..KeyboardModifiers::default()
            },
        }),
    })
    .unwrap();
}

fn dirty(ui: &mut Controller<'_, Port>) {
    ui.open(0).unwrap();
    ui.insert("Mine ").unwrap();
    assert_eq!(ui.view().contents, Some("Mine Original"));
}

fn finish_save(ui: &mut Controller<'_, Port>) -> Result<(), Error> {
    for _ in 0..16 {
        if ui.advance_save()? {
            return Ok(());
        }
    }
    panic!("bounded document save did not finish");
}

#[test]
fn clean_library_close_is_explicit_idempotent_and_does_not_read_storage() {
    run(EditMode::ReadWrite, |host, ui| {
        assert!(!ui.app_close_ready());
        let generation = ui.view().generation;
        ui.request_app_close().unwrap();
        assert!(ui.app_close_ready());
        ui.request_app_close().unwrap();
        assert!(ui.app_close_ready());
        assert_eq!(ui.view().generation, generation);
        assert!(host.borrow().requests.is_empty());
        assert!(host.borrow().closed.is_empty());
    });
}

#[test]
fn clean_editor_can_close_without_saving_including_read_only() {
    for mode in [EditMode::ReadWrite, EditMode::ReadOnly] {
        run(mode, |host, ui| {
            ui.open(0).unwrap();
            let requests = host.borrow().requests.len();
            ui.request_app_close().unwrap();
            assert!(ui.app_close_ready());
            assert_eq!(ui.view().screen, Screen::Editor);
            assert_eq!(ui.view().contents, Some("Original"));
            assert_eq!(host.borrow().requests.len(), requests);
            assert!(host.borrow().closed.is_empty());
            ui.close_clean().unwrap();
            assert_eq!(host.borrow().closed.len(), 2);
            assert_eq!(host.borrow_mut().bytes(0), b"Original");
        });
    }
}

#[test]
fn dirty_close_has_safe_focus_named_dialog_and_no_implicit_transaction() {
    run(EditMode::ReadWrite, |host, ui| {
        dirty(ui);
        let requests = host.borrow().requests.len();
        ui.request_app_close().unwrap();
        assert!(!ui.app_close_ready());
        assert_eq!(ui.view().screen, Screen::ConfirmClose);
        assert_eq!(ui.view().focus, Focus::KeepEditing);
        let generation = ui.view().generation;
        ui.request_app_close().unwrap();
        assert_eq!(ui.view().generation, generation);
        assert_eq!(host.borrow().requests.len(), requests);
        let frame = Frame::new(ui.view());
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = frame.semantics(&mut nodes).unwrap();
        let dialog = nodes[..count]
            .iter()
            .find(|node| node.id == SemanticId::CloseDialog)
            .unwrap();
        assert_eq!(dialog.label, UI.editor_close_app());
        for id in [
            SemanticId::SaveAndBack,
            SemanticId::KeepEditing,
            SemanticId::Discard,
        ] {
            assert!(nodes[..count].iter().any(|node| node.id == id));
        }
    });
}

#[test]
fn cancel_and_escape_keep_draft_selection_and_do_not_arm_later_save() {
    for escape in [false, true] {
        run(EditMode::ReadWrite, move |host, ui| {
            dirty(ui);
            key(ui, 1, PhysicalKey::A, true);
            let selection = (ui.view().caret, ui.view().anchor, ui.view().scroll);
            let requests = host.borrow().requests.len();
            ui.request_app_close().unwrap();
            if escape {
                key(ui, 2, PhysicalKey::Escape, false);
            } else {
                activate(ui, SemanticId::KeepEditing).unwrap();
            }
            assert_eq!(ui.view().screen, Screen::Editor);
            assert_eq!(ui.view().contents, Some("Mine Original"));
            assert_eq!(
                (ui.view().caret, ui.view().anchor, ui.view().scroll),
                selection
            );
            assert_eq!(host.borrow().requests.len(), requests);
            assert!(!ui.app_close_ready());
            ui.save().unwrap();
            finish_save(ui).unwrap();
            assert!(
                !ui.app_close_ready(),
                "cancelled intent survived an ordinary save"
            );
        });
    }
}

#[test]
fn save_and_close_waits_for_confirmed_commit_and_does_not_refresh_a_list() {
    run(EditMode::ReadWrite, |host, ui| {
        dirty(ui);
        ui.request_app_close().unwrap();
        let start = host.borrow().requests.len();
        activate(ui, SemanticId::SaveAndBack).unwrap();
        assert!(ui.document().is_saving());
        assert!(!ui.app_close_ready());
        assert!(!ui.advance_save().unwrap());
        assert!(!ui.app_close_ready());
        let generation = ui.view().generation;
        ui.request_app_close().unwrap();
        assert_eq!(ui.view().generation, generation);
        assert!(host.borrow().requests[start..]
            .iter()
            .all(|r| r.operation != wire::COMMIT));
        finish_save(ui).unwrap();
        assert_eq!(ui.view().status, Status::Saved { revision: 2 });
        assert!(ui.app_close_ready());
        assert_eq!(ui.view().screen, Screen::Editor);
        let mut h = host.borrow_mut();
        let operations: Vec<_> = h.requests[start..].iter().map(|r| r.operation).collect();
        assert_eq!(operations, [wire::BEGIN, wire::APPEND, wire::COMMIT]);
        assert_eq!(h.bytes(0), b"Mine Original");
        assert_eq!(h.recover().entries[0].revision, 2);
    });
}

#[test]
fn explicit_discard_closes_without_overwriting_or_refreshing_storage() {
    run(EditMode::ReadWrite, |host, ui| {
        dirty(ui);
        ui.request_app_close().unwrap();
        let requests = host.borrow().requests.len();
        host.borrow_mut().disk.fail_reads = true;
        activate(ui, SemanticId::Discard).unwrap();
        assert!(ui.app_close_ready());
        assert!(!ui.document().is_dirty());
        assert_eq!(host.borrow().requests.len(), requests);
        host.borrow_mut().disk.fail_reads = false;
        let mut h = host.borrow_mut();
        assert_eq!(h.bytes(0), b"Original");
        assert_eq!(h.recover().entries[0].revision, 1);
    });
}

#[test]
fn discarding_a_new_document_creates_no_stored_object() {
    run(EditMode::ReadWrite, |host, ui| {
        ui.create().unwrap();
        ui.insert("Unstored").unwrap();
        let object = ui.document().draft().unwrap().object;
        ui.request_app_close().unwrap();
        let requests = host.borrow().requests.len();
        activate(ui, SemanticId::Discard).unwrap();
        assert!(ui.app_close_ready());
        assert!(ui.document().draft().is_none());
        assert_eq!(host.borrow().requests.len(), requests);
        assert_eq!(
            host.borrow_mut().recover().entries[object as usize].revision,
            0
        );
    });
}

#[test]
fn save_failure_conflict_and_read_only_leave_the_app_and_draft_open() {
    for fault in 0..3 {
        run(EditMode::ReadWrite, move |host, ui| {
            dirty(ui);
            ui.request_app_close().unwrap();
            match fault {
                0 => host.borrow_mut().seed(0, b"Other revision"),
                1 => host.borrow_mut().binding = Binding::ReadOnly,
                _ => host.borrow_mut().disk.fail = true,
            }
            let result = activate(ui, SemanticId::SaveAndBack).and_then(|()| finish_save(ui));
            assert!(result.is_err());
            assert!(!ui.app_close_ready());
            if fault == 0 {
                // The conflict asks for a choice. Making it does not close the app.
                assert_eq!(ui.view().screen, Screen::Conflict);
                activate(ui, SemanticId::FormCancel).unwrap();
                assert!(!ui.app_close_ready());
            }
            assert_eq!(ui.view().screen, Screen::Editor);
            assert_eq!(ui.view().contents, Some("Mine Original"));
            assert!(ui.document().is_dirty());
            assert!(!matches!(ui.view().status, Status::Saved { .. }));
            if fault == 0 {
                assert!(ui.document().is_conflicted());
            }
        });
    }
}

#[test]
fn lost_commit_never_closes_without_a_question_that_says_it_is_unknown() {
    run(EditMode::ReadWrite, |host, ui| {
        dirty(ui);
        ui.request_app_close().unwrap();
        activate(ui, SemanticId::SaveAndBack).unwrap();
        assert!(!ui.advance_save().unwrap());
        host.borrow_mut().drop_commit = true;
        assert!(ui.advance_save().is_err());
        assert!(ui.document().is_uncertain());
        assert!(!ui.app_close_ready());
        assert_eq!(ui.view().contents, Some("Mine Original"));
        key(ui, 1, PhysicalKey::A, true);
        ui.insert("Original").unwrap();
        assert!(!ui.document().is_dirty());
        let requests = host.borrow().requests.len();
        for last in [false, true] {
            ui.request_app_close().unwrap();
            assert!(!ui.app_close_ready());
            assert_eq!(ui.view().screen, Screen::ConfirmClose);
            assert_eq!(ui.view().focus, Focus::KeepEditing);
            assert_eq!(question(ui), Some(UI.fs_answer_unknown().to_owned()));
            assert_eq!(
                ui.view().status,
                Status::Failed(Error::Storage(StorageError::Uncertain))
            );
            if !last {
                activate(ui, SemanticId::KeepEditing).unwrap();
                assert!(!ui.app_close_ready());
                assert_eq!(ui.view().screen, Screen::Editor);
                assert_eq!(ui.view().contents, Some("Original"));
            }
        }
        activate(ui, SemanticId::Discard).unwrap();
        assert!(ui.app_close_ready());
        assert_eq!(host.borrow().requests.len(), requests);
        assert_eq!(host.borrow_mut().bytes(0), b"Mine Original");
    });
}

#[test]
fn explicit_save_cancellation_aborts_upload_and_clears_close_intent() {
    run(EditMode::ReadWrite, |host, ui| {
        dirty(ui);
        ui.insert(&"x".repeat(400)).unwrap();
        let contents = ui.view().contents.unwrap().to_owned();
        ui.request_app_close().unwrap();
        activate(ui, SemanticId::SaveAndBack).unwrap();
        ui.advance_save().unwrap();
        ui.cancel_save().unwrap();
        assert_eq!(ui.view().status, Status::Cancelled);
        assert_eq!(ui.view().contents, Some(contents.as_str()));
        assert!(!ui.app_close_ready());
        assert!(host
            .borrow()
            .requests
            .iter()
            .any(|r| r.operation == wire::ABORT));
        assert!(host
            .borrow()
            .requests
            .iter()
            .all(|r| r.operation != wire::COMMIT));
        assert_eq!(host.borrow_mut().bytes(0), b"Original");
        ui.save().unwrap();
        finish_save(ui).unwrap();
        assert!(!ui.app_close_ready());
    });
}

#[test]
fn close_during_an_unrelated_save_does_not_abort_or_arm_a_later_close() {
    run(EditMode::ReadWrite, |host, ui| {
        dirty(ui);
        ui.save().unwrap();
        let before = (ui.view().generation, ui.view().focus, ui.view().status);
        let requests = host.borrow().requests.len();
        assert_eq!(
            ui.request_app_close(),
            Err(Error::Storage(StorageError::Busy))
        );
        assert_eq!(
            (ui.view().generation, ui.view().focus, ui.view().status),
            before
        );
        assert_eq!(host.borrow().requests.len(), requests);
        assert!(ui.document().is_saving());
        finish_save(ui).unwrap();
        assert!(!ui.app_close_ready());
    });
}

#[test]
fn ordinary_back_save_and_discard_do_not_close_the_app() {
    for discard in [false, true] {
        run(EditMode::ReadWrite, move |_, ui| {
            dirty(ui);
            ui.request_back().unwrap();
            let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
            let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
            assert!(nodes[..count]
                .iter()
                .any(|n| n.id == SemanticId::CloseDialog && n.label == UI.editor_unsaved()));
            if discard {
                activate(ui, SemanticId::Discard).unwrap();
            } else {
                activate(ui, SemanticId::SaveAndBack).unwrap();
                finish_save(ui).unwrap();
            }
            assert_eq!(ui.view().screen, Screen::Material);
            assert!(!ui.app_close_ready());
        });
    }
}

#[test]
fn application_close_reuses_dialog_geometry_at_compact_and_product_scales() {
    for (width, height, scale) in [
        (320, 240, Scale::Percent100),
        (640, 480, Scale::Percent200),
        (880, 510, Scale::Percent100),
    ] {
        run(EditMode::ReadWrite, move |_, ui| {
            ui.resize(Viewport::new(width, height, scale, 1).unwrap())
                .unwrap();
            dirty(ui);
            ui.request_back().unwrap();
            let old = Frame::new(ui.view());
            let bounds = old.layout().modal;
            let mut before = Vec::new();
            let mut tile = [0; TILE_PIXELS];
            for r in old.tiles().filter(|r| {
                r.y < (bounds.y + 96) * scale.factor() && r.y + r.height > bounds.y * scale.factor()
            }) {
                old.render_tile(r.x, r.y, &mut tile).unwrap();
                before.extend_from_slice(&tile);
            }
            let old_buttons = (
                old.layout().modal_save,
                old.layout().modal_cancel,
                old.layout().modal_discard,
            );
            ui.request_app_close().unwrap();
            let new = Frame::new(ui.view());
            assert_eq!(
                (
                    new.layout().modal_save,
                    new.layout().modal_cancel,
                    new.layout().modal_discard
                ),
                old_buttons
            );
            let mut after = Vec::new();
            for r in new.tiles().filter(|r| {
                r.y < (bounds.y + 96) * scale.factor() && r.y + r.height > bounds.y * scale.factor()
            }) {
                new.render_tile(r.x, r.y, &mut tile).unwrap();
                after.extend_from_slice(&tile);
            }
            assert!(
                before != after,
                "app-close explanation did not change painted pixels"
            );
        });
    }
}

/// What the close question says about an answer that never came.
fn question(ui: &Controller<'_, Port>) -> Option<String> {
    let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
    let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
    let dialog = nodes[..count]
        .iter()
        .find(|n| n.id == SemanticId::CloseDialog);
    dialog.unwrap().value.map(str::to_owned)
}

#[test]
fn after_a_lost_commit_back_and_discard_the_app_still_closes_after_a_question() {
    for new in [false, true] {
        run(EditMode::ReadWrite, move |host, ui| {
            if new {
                ui.create().unwrap();
                ui.insert("New").unwrap();
            } else {
                dirty(ui);
            }
            ui.save().unwrap();
            host.borrow_mut().drop_commit = true;
            assert!(finish_save(ui).is_err());
            ui.request_back().unwrap();
            assert_eq!(question(ui), Some(UI.fs_answer_unknown().to_owned()));
            // The list cannot be read any more.
            assert!(activate(ui, SemanticId::Discard).is_err());
            assert_eq!(ui.view().screen, Screen::Material);
            assert!(!ui.app_close_ready());
            ui.request_app_close().unwrap();
            assert_eq!(question(ui), Some(UI.fs_answer_unknown().to_owned()));
            activate(ui, SemanticId::KeepEditing).unwrap();
            // Without a document there is no editor to go back to.
            let screen = if new {
                Screen::Material
            } else {
                Screen::Editor
            };
            assert_eq!(ui.view().screen, screen);
            assert!(!ui.app_close_ready());
            ui.request_app_close().unwrap();
            activate(ui, SemanticId::Discard).unwrap();
            assert!(ui.app_close_ready());
        });
    }
}

#[test]
fn an_ordinary_question_does_not_speak_of_an_unknown_answer() {
    run(EditMode::ReadWrite, |_, ui| {
        dirty(ui);
        ui.request_app_close().unwrap();
        assert_eq!(question(ui), None);
    });
}

#[test]
fn the_question_about_an_unknown_answer_fits_the_smallest_window() {
    use nieuw_os_graphics::probe;
    run(EditMode::ReadWrite, |host, ui| {
        dirty(ui);
        ui.save().unwrap();
        host.borrow_mut().drop_commit = true;
        assert!(finish_save(ui).is_err());
        ui.request_app_close().unwrap();
        for scale in [Scale::Percent100, Scale::Percent200] {
            let s = scale.factor();
            ui.resize(Viewport::new(320 * s, 240 * s, scale, 1).unwrap())
                .unwrap();
            let frame = Frame::new(ui.view());
            let mut tile = [0; nieuw_os_materiaal::TILE_PIXELS];
            let drawn = probe::record(|| {
                for rect in frame.tiles() {
                    frame.render_tile(rect.x, rect.y, &mut tile).unwrap();
                }
            });
            assert!(drawn.iter().all(|t| t.lost == 0));
            let shown: Vec<_> = drawn.into_iter().map(|t| t.text).collect();
            let shown = shown.join(" ");
            for word in UI.fs_answer_unknown().split(' ') {
                assert!(shown.contains(word), "{word} in {shown}");
            }
        }
    });
}

#[test]
fn the_version_line_does_not_appear_under_the_conflict_choice() {
    run(EditMode::ReadWrite, |host, ui| {
        for text in [b"Second".as_slice(), b"Third"] {
            host.borrow_mut().seed(0, text);
        }
        ui.open(0).unwrap();
        ui.insert("Mine ").unwrap();
        host.borrow_mut().seed(0, b"Other revision");
        assert!(ui.save().and_then(|()| finish_save(ui)).is_err());
        assert_eq!(ui.view().screen, Screen::Conflict);
        assert!(ui.view().workspace.metadata().unwrap().history_count > 1);
        ui.resize(Viewport::new(1120, 900, Scale::Percent100, 9).unwrap())
            .unwrap();
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let frame = Frame::new(ui.view());
        let count = frame.semantics(&mut nodes).unwrap();
        let bounds = |id| nodes[..count].iter().find(|n| n.id == id).unwrap().bounds;
        let choice = bounds(SemanticId::UseStored);
        let (top, end) = (
            choice.y + choice.height + 4,
            bounds(SemanticId::HistoryPreview).y - 1,
        );
        assert!(end > top + 5, "{top} {end}");
        let mut tile = [0; TILE_PIXELS];
        let mut panel = None;
        for y in top..end {
            let r = frame.render_tile(choice.x, y, &mut tile).unwrap();
            let at = ((y - r.y) * r.width) as usize;
            let row = &tile[at + (choice.x - r.x) as usize..at + r.width as usize];
            let panel = *panel.get_or_insert(row[0]);
            assert!(row.iter().all(|&p| p == panel), "{y}");
        }
    });
}

#[test]
fn no_control_covers_the_focus_outline_in_a_low_window() {
    run(EditMode::ReadWrite, |host, ui| {
        ui.open(0).unwrap();
        ui.insert("Mine ").unwrap();
        host.borrow_mut()
            .seed(0, "Other line\n".repeat(60).as_bytes());
        assert!(ui.save().and_then(|()| finish_save(ui)).is_err());
        assert_eq!(ui.view().screen, Screen::Conflict);
        ui.resize(Viewport::new(320, 240, Scale::Percent100, 9).unwrap())
            .unwrap();
        let mut controls = Vec::new();
        ui.workspace_controls(|focus, r, _| controls.push((focus, r)));
        assert!(controls.iter().any(|(focus, _)| *focus == Focus::Next));
        for (focus, r) in controls {
            let mut view = ui.view();
            view.focus = focus;
            let frame = Frame::new(view);
            let mut tile = [0; TILE_PIXELS];
            let mut pixel = |x, y| {
                let at = frame.render_tile(x, y, &mut tile).unwrap();
                tile[((y - at.y) * at.width + x - at.x) as usize]
            };
            let (x, y) = (r.x + r.width / 2, r.y + r.height / 2);
            let beside = |pixel: &mut dyn FnMut(u32, u32) -> u32, n| pixel(r.x - n, y);
            let outline = (1..6).find(|&n| {
                beside(&mut pixel, n) == pixel(x, r.y + r.height - 1 + n)
                    && beside(&mut pixel, n) != beside(&mut pixel, 7)
            });
            assert!(outline.is_some(), "{focus:?} {r:?}");
        }
    });
}

#[test]
fn the_question_about_unsaved_changes_grows_with_the_text() {
    for (width, height) in [(320, 240), (640, 480), (640, 676), (890, 510), (1280, 676)] {
        run(EditMode::ReadWrite, move |_, ui| {
            ui.resize(Viewport::new(width, height, Scale::Percent100, 2).unwrap())
                .unwrap();
            dirty(ui);
            ui.request_back().unwrap();
            let size = |ui: &Controller<'_, Port>| {
                let mut buttons = [nieuw_os_materiaal::Rect::default(); 3];
                let page = ui.view().viewport;
                let mut at = 0;
                ui.workspace_controls(|_, bounds, _| {
                    buttons[at] = bounds;
                    at += 1;
                });
                assert_eq!(at, 3);
                for (i, one) in buttons.iter().enumerate() {
                    assert!(one.x + one.width <= page.logical_width());
                    assert!(one.y + one.height <= page.logical_height());
                    for other in &buttons[i + 1..] {
                        assert!(one.x + one.width <= other.x || one.y + one.height <= other.y);
                    }
                }
                // In pixels of the display.
                buttons[0].height * height / page.logical_height()
            };
            let small = size(ui);
            ui.system_look(false, false, 200).unwrap();
            let large = size(ui);
            assert!(large >= small, "{width}x{height}: {small} then {large}");
            assert!(
                width < 640 || large > small,
                "{width}x{height}: {small} then {large}"
            );
        });
    }
}
