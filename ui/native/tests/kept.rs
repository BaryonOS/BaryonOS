//! Unsaved text of an earlier run: the question, both answers and what the app keeps.
//! Host evidence with the real volume service on a volume of format 7.
#[allow(dead_code)]
mod common;
use common::*;
use nieuw_os_document_session::{volume::Buffers, EditMode};
use nieuw_os_graphics::{probe, text::labels::UI};
use nieuw_os_input_core::Event;
use nieuw_os_materiaal::{
    controller::{Controller, Error, Focus, InputEnvelope, Screen, Status},
    render::{Frame, SemanticId, SemanticNode, MAX_SEMANTIC_NODES},
    Scale, Viewport, TILE_PIXELS,
};
use std::{cell::RefCell, rc::Rc};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, MouseButtons, MouseEvent, PhysicalKey};

/// One run of the app. It ends as in a power cut: without any goodbye.
fn start(host: &Rc<RefCell<Host>>, mode: EditMode, test: impl FnOnce(&mut Controller<'_, Port>)) {
    assert!(host.borrow_mut().start_large());
    let (mut draft, mut original, mut staging) = ([0; 1024], [0; 1024], [0; 1024]);
    let mut ui = controller(
        host,
        mode,
        Buffers {
            draft: &mut draft,
            original: &mut original,
            staging: &mut staging,
        },
    );
    test(&mut ui);
}

fn run(test: impl FnOnce(&Rc<RefCell<Host>>) + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(move || {
            let host = Host::large();
            host.borrow_mut().seed_named(0, b"Letter", b"Original");
            test(&host);
        })
        .unwrap()
        .join()
        .unwrap();
}

/// A run that ends with unsaved text in Letter, and in a new document.
fn leave(host: &Rc<RefCell<Host>>, texts: &[(u64, &'static str)]) {
    for (object, text) in texts {
        start(host, EditMode::ReadWrite, |ui| {
            if *object == 0 {
                ui.open(0).unwrap();
            } else {
                ui.create().unwrap();
            }
            ui.insert(text).unwrap();
            ui.keep_unsaved(0);
        });
    }
}

fn activate(ui: &mut Controller<'_, Port>, id: SemanticId) -> Result<(), Error> {
    ui.activate_semantic(id, ui.view().generation)
}

fn key(ui: &mut Controller<'_, Port>, sequence: u64, key: PhysicalKey) {
    ui.deliver(InputEnvelope {
        epoch: INPUT_EPOCH,
        sequence,
        generation: 1,
        event: Event::Key(KeyboardEvent {
            key,
            action: KeyAction::Press,
            modifiers: KeyboardModifiers::default(),
        }),
    })
    .unwrap();
}

fn mouse(ui: &mut Controller<'_, Port>, sequence: u64, x: u32, y: u32, down: bool, click: bool) {
    ui.deliver(InputEnvelope {
        epoch: INPUT_EPOCH,
        sequence,
        generation: 1,
        event: Event::Mouse {
            input: MouseEvent {
                dx: 0,
                dy: 0,
                buttons: MouseButtons::checked(u8::from(down)).unwrap(),
                changed: MouseButtons::checked(u8::from(click)).unwrap(),
                x_overflow: false,
                y_overflow: false,
            },
            x,
            y,
        },
    })
    .unwrap();
}

/// Name and reason in the question, as a screen reader gets them.
fn question(ui: &Controller<'_, Port>) -> (String, String) {
    let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
    let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
    let find = |id| nodes[..count].iter().find(|n| n.id == id).unwrap();
    let dialog = find(SemanticId::CloseDialog);
    assert_eq!(dialog.label, UI.kept_title());
    assert!(!nodes[..count]
        .iter()
        .any(|n| n.id == SemanticId::KeepEditing));
    (
        find(SemanticId::Heading).label.to_owned(),
        dialog.value.unwrap().to_owned(),
    )
}

#[test]
fn restore_opens_the_text_unsaved_and_a_save_ends_the_question() {
    run(|host| {
        leave(host, &[(0, "Mine ")]);
        start(host, EditMode::ReadWrite, |ui| {
            ui.refresh().unwrap();
            assert_eq!(ui.view().screen, Screen::Kept);
            assert_eq!(ui.view().focus, Focus::SaveAndBack);
            assert_eq!(question(ui), ("Letter".into(), UI.kept_why().into()));
            // Escape is no answer, and Tab goes round the two answers.
            key(ui, 1, PhysicalKey::Escape);
            assert_eq!(ui.view().screen, Screen::Kept);
            key(ui, 2, PhysicalKey::Tab);
            assert_eq!(ui.view().focus, Focus::Discard);
            key(ui, 3, PhysicalKey::Tab);
            assert_eq!(ui.view().focus, Focus::SaveAndBack);
            key(ui, 4, PhysicalKey::Enter);
            let view = ui.view();
            assert_eq!(view.screen, Screen::Editor);
            assert_eq!(view.contents, Some("Mine Original"));
            assert_eq!(view.status, Status::Dirty);
            assert!(view.document_dirty && view.can_save);
            assert_eq!(host.borrow_mut().bytes(0), b"Original");
            ui.save().unwrap();
            while !ui.advance_save().unwrap() {}
            ui.keep_unsaved(0);
        });
        assert_eq!(host.borrow_mut().bytes(0), b"Mine Original");
        start(host, EditMode::ReadWrite, |ui| {
            ui.refresh().unwrap();
            assert_eq!(ui.view().screen, Screen::Material);
        });
    });
}

#[test]
fn restored_text_that_is_not_saved_is_asked_about_again() {
    run(|host| {
        leave(host, &[(0, "Mine ")]);
        for _ in 0..2 {
            start(host, EditMode::ReadWrite, |ui| {
                ui.refresh().unwrap();
                activate(ui, SemanticId::SaveAndBack).unwrap();
                assert_eq!(ui.view().contents, Some("Mine Original"));
            });
        }
        // The person gives the changes up after a look at them.
        start(host, EditMode::ReadWrite, |ui| {
            ui.refresh().unwrap();
            activate(ui, SemanticId::SaveAndBack).unwrap();
            ui.request_back().unwrap();
            activate(ui, SemanticId::Discard).unwrap();
            assert_eq!(ui.view().screen, Screen::Material);
            ui.close_clean().unwrap();
        });
        start(host, EditMode::ReadWrite, |ui| {
            ui.refresh().unwrap();
            assert_eq!(ui.view().screen, Screen::Material);
        });
        assert_eq!(host.borrow_mut().bytes(0), b"Original");
    });
}

#[test]
fn discard_keeps_the_document_and_then_the_next_text_is_asked_about() {
    run(|host| {
        // The second run begins before anyone answered about the first text.
        leave(host, &[(0, "Mine "), (1, "New text")]);
        start(host, EditMode::ReadWrite, |ui| {
            ui.refresh().unwrap();
            assert_eq!(question(ui).0, "Letter");
            activate(ui, SemanticId::Discard).unwrap();
            assert_eq!(ui.view().screen, Screen::Kept);
            assert_eq!(question(ui).1, UI.kept_missing());
            activate(ui, SemanticId::Discard).unwrap();
            assert_eq!(ui.view().screen, Screen::Material);
            assert_eq!(ui.view().objects.len(), 1);
            assert!(ui.view().contents.is_none());
        });
        assert_eq!(host.borrow_mut().bytes(0), b"Original");
        start(host, EditMode::ReadWrite, |ui| {
            ui.refresh().unwrap();
            assert_eq!(ui.view().screen, Screen::Material);
        });
    });
}

#[test]
fn an_unanswered_question_does_not_stop_the_app_and_comes_back() {
    run(|host| {
        leave(host, &[(0, "Mine ")]);
        start(host, EditMode::ReadWrite, |ui| {
            ui.refresh().unwrap();
            ui.request_app_close().unwrap();
            assert!(ui.app_close_ready());
            ui.close_clean().unwrap();
        });
        // Without the right to write there is no answer to give.
        start(host, EditMode::ReadOnly, |ui| {
            ui.refresh().unwrap();
            assert_eq!(ui.view().screen, Screen::Material);
        });
        start(host, EditMode::ReadWrite, |ui| {
            ui.refresh().unwrap();
            assert_eq!(ui.view().screen, Screen::Kept);
        });
    });
}

#[test]
fn an_answer_that_fails_loses_nothing() {
    for restore in [true, false] {
        run(move |host| {
            leave(host, &[(0, "Mine ")]);
            start(host, EditMode::ReadWrite, |ui| {
                ui.refresh().unwrap();
                if restore {
                    host.borrow_mut().disk.fail_reads = true;
                } else {
                    host.borrow_mut().disk.fail = true;
                }
                let answer = if restore {
                    SemanticId::SaveAndBack
                } else {
                    SemanticId::Discard
                };
                assert!(activate(ui, answer).is_err());
                assert_eq!(ui.view().screen, Screen::Material);
                assert!(matches!(ui.view().status, Status::Failed(_)));
                host.borrow_mut().disk.fail_reads = false;
                host.borrow_mut().disk.fail = false;
            });
            start(host, EditMode::ReadWrite, |ui| {
                ui.refresh().unwrap();
                activate(ui, SemanticId::SaveAndBack).unwrap();
                assert_eq!(ui.view().contents, Some("Mine Original"));
            });
        });
    }
}

/// The next question has its Discard in the same place: a double click answers one.
#[test]
fn the_second_click_of_a_double_click_gives_up_no_other_text() {
    run(|host| {
        leave(host, &[(0, "Mine "), (1, "New text")]);
        start(host, EditMode::ReadWrite, |ui| {
            ui.refresh().unwrap();
            assert_eq!(question(ui).0, "Letter");
            let place = Frame::new(ui.view()).layout().modal_discard;
            let (x, y) = (place.x + 20, place.y + 20);
            // The answer to the first question is one click after a move.
            mouse(ui, 1, x, y - 60, false, false);
            for (sequence, down) in [(2, true), (3, false), (4, true), (5, false)] {
                mouse(ui, sequence, x, y, down, true);
            }
            assert_eq!(ui.view().screen, Screen::Kept);
            assert_eq!(question(ui).1, UI.kept_missing());
            // After a look and a move, a click answers.
            mouse(ui, 6, x + 40, y, false, false);
            mouse(ui, 7, x + 40, y, true, true);
            mouse(ui, 8, x + 40, y, false, true);
            assert_eq!(ui.view().screen, Screen::Material);
        });
    });
}

#[test]
fn enter_still_answers_after_the_storage_failed() {
    run(|host| {
        leave(host, &[(0, "Mine ")]);
        start(host, EditMode::ReadWrite, |ui| {
            ui.refresh().unwrap();
            host.borrow_mut().disk.fail_reads = true;
            let _ = ui.refresh();
            host.borrow_mut().disk.fail_reads = false;
            assert_eq!(ui.view().screen, Screen::Kept);
            assert_eq!(ui.view().focus, Focus::SaveAndBack);
        });
    });
}

#[test]
fn the_question_fits_every_window() {
    run(|host| {
        leave(host, &[(0, "Mine ")]);
        start(host, EditMode::ReadWrite, |ui| {
            ui.refresh().unwrap();
            for (width, height, scale) in [
                (320, 240, Scale::Percent100),
                (640, 480, Scale::Percent200),
                (880, 510, Scale::Percent100),
            ] {
                ui.resize(Viewport::new(width, height, scale, 1).unwrap())
                    .unwrap();
                let frame = Frame::new(ui.view());
                let mut tile = [0; TILE_PIXELS];
                let drawn = probe::record(|| {
                    for rect in frame.tiles() {
                        frame.render_tile(rect.x, rect.y, &mut tile).unwrap();
                    }
                });
                assert!(drawn.iter().all(|t| t.lost == 0));
                let shown: Vec<_> = drawn.into_iter().map(|t| t.text).collect();
                let shown = shown.join(" ");
                for text in [
                    UI.kept_title(),
                    "Letter",
                    UI.kept_why(),
                    UI.fs_restore(),
                    UI.kept_discard(),
                ] {
                    for word in text.split(' ') {
                        assert!(shown.contains(word), "{word} at {width}x{height}");
                    }
                }
                let (save, discard) = (frame.layout().modal_save, frame.layout().modal_discard);
                assert_eq!((save.x, save.width), (discard.x, discard.width));
                assert!(save.y + save.height < discard.y);
            }
        });
    });
}
