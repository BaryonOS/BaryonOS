//! FR-A02 undo/redo over the real controller, document session and v7 volume host
//! harness. Host evidence only; it does not demonstrate a native editor run.
#[allow(dead_code)]
mod common;
use common::*;
use nieuw_os_document_session::{
    volume::{Buffers, Error as StorageError},
    EditMode,
};
use nieuw_os_input_core::Event;
use nieuw_os_materiaal::{
    controller::{Controller, DocumentTool, Error, Focus, InputEnvelope, Screen, Status},
    undo,
};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

struct Keys(u64);
impl Keys {
    fn send(
        &mut self,
        ui: &mut Controller<'_, Port>,
        key: PhysicalKey,
        modifiers: KeyboardModifiers,
    ) -> Result<(), Error> {
        ui.deliver(self.event(key, modifiers, KeyAction::Press))
    }
    fn event(
        &mut self,
        key: PhysicalKey,
        modifiers: KeyboardModifiers,
        action: KeyAction,
    ) -> InputEnvelope {
        self.0 += 1;
        InputEnvelope {
            epoch: INPUT_EPOCH,
            sequence: self.0,
            generation: 1,
            event: Event::Key(KeyboardEvent {
                key,
                action,
                modifiers,
            }),
        }
    }
    fn press(&mut self, ui: &mut Controller<'_, Port>, key: PhysicalKey) {
        self.send(ui, key, KeyboardModifiers::default()).unwrap();
    }
    fn control(&mut self, ui: &mut Controller<'_, Port>, key: PhysicalKey) {
        let modifiers = KeyboardModifiers {
            left_control: true,
            ..KeyboardModifiers::default()
        };
        self.send(ui, key, modifiers).unwrap();
    }
    /// A key that gives `text` on the layout of the person.
    fn typed(
        &mut self,
        ui: &mut Controller<'_, Port>,
        key: PhysicalKey,
        modifiers: KeyboardModifiers,
        text: &str,
    ) {
        let event = self.event(key, modifiers, KeyAction::Press);
        ui.deliver_text(event, text).unwrap();
    }
    fn shift(&mut self, ui: &mut Controller<'_, Port>, key: PhysicalKey) {
        let modifiers = KeyboardModifiers {
            left_shift: true,
            ..KeyboardModifiers::default()
        };
        self.send(ui, key, modifiers).unwrap();
    }
}

fn with_buffers(size: usize, run: impl FnOnce(Buffers<'_>)) {
    let (mut d, mut o, mut s) = (vec![0; size], vec![0; size], vec![0; size]);
    run(Buffers {
        draft: &mut d,
        original: &mut o,
        staging: &mut s,
    });
}

fn scenario(run: fn()) {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(run)
        .unwrap()
        .join()
        .unwrap();
}

fn alt_gr() -> KeyboardModifiers {
    KeyboardModifiers {
        right_alt: true,
        ..Default::default()
    }
}

#[test]
fn a_document_takes_the_text_of_the_layout_and_saves_it() {
    scenario(|| {
        let host = Host::new();
        host.borrow_mut().seed(0, b"Caf");
        with_buffers(4096, |buffers| {
            let mut ui = controller(&host, EditMode::ReadWrite, buffers);
            let mut keys = Keys(0);
            ui.open(0).unwrap();
            keys.press(&mut ui, PhysicalKey::End);
            // A key that waits for the next letter types nothing and changes nothing.
            keys.typed(&mut ui, PhysicalKey::LeftBracket, Default::default(), "");
            keys.typed(&mut ui, PhysicalKey::Quote, alt_gr(), "");
            assert_eq!(ui.view().contents, Some("Caf"));
            assert!(!ui.view().document_dirty);
            // A joined letter is one step of undo.
            keys.typed(&mut ui, PhysicalKey::E, Default::default(), "é");
            assert_eq!(ui.view().contents, Some("Café"));
            keys.control(&mut ui, PhysicalKey::Z);
            assert_eq!(ui.view().contents, Some("Caf"));
            keys.typed(&mut ui, PhysicalKey::E, Default::default(), "é");
            // AZERTY: a digit with Shift, a sign with AltGr. Then German, Greek and Bulgarian.
            keys.typed(
                &mut ui,
                PhysicalKey::Digit1,
                KeyboardModifiers {
                    left_shift: true,
                    ..Default::default()
                },
                "1",
            );
            keys.typed(&mut ui, PhysicalKey::Digit0, alt_gr(), "@");
            keys.typed(&mut ui, PhysicalKey::LeftBracket, Default::default(), "ü");
            keys.typed(&mut ui, PhysicalKey::Minus, Default::default(), "ß");
            keys.typed(&mut ui, PhysicalKey::D, Default::default(), "δ");
            keys.typed(&mut ui, PhysicalKey::J, Default::default(), "й");
            keys.typed(&mut ui, PhysicalKey::Q, Default::default(), "'q");
            assert_eq!(ui.view().contents, Some("Café1@üßδй'q"));
            keys.control(&mut ui, PhysicalKey::Z);
            keys.control(&mut ui, PhysicalKey::Y);
            assert_eq!(ui.view().contents, Some("Café1@üßδй'q"));
            ui.save().unwrap();
            while !ui.advance_save().unwrap() {}
        });
        assert_eq!(host.borrow_mut().bytes(0), "Café1@üßδй'q".as_bytes());
    });
}

#[test]
fn a_document_that_is_only_read_takes_no_text() {
    scenario(|| {
        let host = Host::new();
        host.borrow_mut().seed(0, b"a");
        with_buffers(4096, |buffers| {
            let mut ui = controller(&host, EditMode::ReadOnly, buffers);
            let mut keys = Keys(0);
            ui.open(0).unwrap();
            for (modifiers, text) in [(alt_gr(), "€"), (Default::default(), "é")] {
                let event = keys.event(PhysicalKey::E, modifiers, KeyAction::Press);
                assert_eq!(
                    ui.deliver_text(event, text),
                    Err(Error::Storage(StorageError::ReadOnly))
                );
            }
            assert_eq!(ui.view().contents, Some("a"));
        });
    });
}

#[test]
fn a_name_and_a_search_take_whole_letters_up_to_their_limit() {
    scenario(|| {
        let host = Host::new();
        host.borrow_mut().seed(0, b"a");
        with_buffers(4096, |buffers| {
            let mut ui = controller(&host, EditMode::ReadWrite, buffers);
            let mut keys = Keys(0);
            ui.refresh().unwrap();
            keys.control(&mut ui, PhysicalKey::F);
            assert_eq!(ui.view().focus, Focus::Search);
            keys.typed(&mut ui, PhysicalKey::E, alt_gr(), "€");
            keys.typed(&mut ui, PhysicalKey::D, Default::default(), "δ");
            assert_eq!(ui.view().workspace.query(), "€δ");
            keys.press(&mut ui, PhysicalKey::Backspace);
            assert_eq!(ui.view().workspace.query(), "€");
            ui.open(0).unwrap();
            ui.begin_rename().unwrap();
            // The first sign replaces the selected name, also with AltGr.
            keys.typed(&mut ui, PhysicalKey::Digit0, alt_gr(), "@");
            keys.typed(&mut ui, PhysicalKey::Quote, Default::default(), "ä");
            keys.typed(&mut ui, PhysicalKey::LeftBracket, Default::default(), "");
            assert_eq!(ui.view().workspace.form(), "@ä");
            keys.press(&mut ui, PhysicalKey::Backspace);
            assert_eq!(ui.view().workspace.form(), "@");
            for _ in 0..volume_core::NAME {
                keys.typed(&mut ui, PhysicalKey::E, alt_gr(), "€");
            }
            let fits = (volume_core::NAME - 1) / "€".len();
            assert_eq!(ui.view().workspace.form(), format!("@{}", "€".repeat(fits)));
        });
    });
}

/// Typed runs, a whole-word unit per Ctrl+Z, and undo back to the loaded
/// bytes returns a clean editor that has nothing to save.
#[test]
fn ctrl_z_reverts_typed_words_to_the_clean_loaded_revision() {
    scenario(|| {
        let host = Host::new();
        host.borrow_mut().seed(0, "Café".as_bytes());
        with_buffers(4096, |buffers| {
            let mut ui = controller(&host, EditMode::ReadWrite, buffers);
            let mut keys = Keys(0);
            ui.open(0).unwrap();
            keys.press(&mut ui, PhysicalKey::End);
            for key in [
                PhysicalKey::Space,
                PhysicalKey::O,
                PhysicalKey::K,
                PhysicalKey::Space,
                PhysicalKey::H,
                PhysicalKey::I,
            ] {
                keys.press(&mut ui, key);
            }
            assert_eq!(ui.view().contents, Some("Café ok hi"));
            assert_eq!(ui.view().status, Status::Dirty);
            keys.control(&mut ui, PhysicalKey::Z);
            assert_eq!(ui.view().contents, Some("Café ok "));
            keys.control(&mut ui, PhysicalKey::Z);
            assert_eq!(ui.view().contents, Some("Café "));
            keys.control(&mut ui, PhysicalKey::Z);
            assert_eq!(ui.view().contents, Some("Café"));
            assert!(!ui.document().is_dirty());
            assert_eq!(ui.view().status, Status::Opened);
            // An empty journal is a silent no-op, never an error or a save.
            keys.control(&mut ui, PhysicalKey::Z);
            assert_eq!(ui.view().contents, Some("Café"));
            assert_eq!(ui.view().status, Status::Opened);
            for expected in ["Café ", "Café ok ", "Café ok hi"] {
                keys.control(&mut ui, PhysicalKey::Y);
                assert_eq!(ui.view().contents, Some(expected));
                assert_eq!(
                    (ui.view().anchor, ui.view().caret),
                    (expected.len(), expected.len())
                );
                assert_eq!(ui.view().status, Status::Dirty);
            }
            keys.control(&mut ui, PhysicalKey::Y);
            assert_eq!(ui.view().contents, Some("Café ok hi"));
            keys.control(&mut ui, PhysicalKey::Z);
            assert_eq!(ui.view().contents, Some("Café ok "));
        });
        assert_eq!(host.borrow_mut().bytes(0), "Café".as_bytes());
    });
}

/// Keyboard selection over multi-byte UTF-8, replacement, undo, then
/// save and reopen persist exactly the undone bytes.
#[test]
fn utf8_selection_replace_and_backspace_undo_then_save_and_reopen() {
    scenario(|| {
        let host = Host::new();
        host.borrow_mut().seed(0, "aé☕z".as_bytes());
        with_buffers(4096, |buffers| {
            let mut ui = controller(&host, EditMode::ReadWrite, buffers);
            let mut keys = Keys(0);
            ui.open(0).unwrap();
            keys.press(&mut ui, PhysicalKey::Right);
            keys.shift(&mut ui, PhysicalKey::Right);
            keys.shift(&mut ui, PhysicalKey::Right);
            assert_eq!((ui.view().anchor, ui.view().caret), (1, 6));
            keys.press(&mut ui, PhysicalKey::X);
            assert_eq!(ui.view().contents, Some("axz"));
            keys.press(&mut ui, PhysicalKey::Backspace);
            keys.press(&mut ui, PhysicalKey::Backspace);
            assert_eq!(ui.view().contents, Some("z"));
            keys.control(&mut ui, PhysicalKey::Z);
            assert_eq!(ui.view().contents, Some("az"));
            assert_eq!((ui.view().anchor, ui.view().caret), (0, 1));
            keys.control(&mut ui, PhysicalKey::Z);
            assert_eq!(ui.view().contents, Some("axz"));
            keys.control(&mut ui, PhysicalKey::Z);
            // The replaced UTF-8 selection returns intact and selected.
            assert_eq!(ui.view().contents, Some("aé☕z"));
            assert_eq!((ui.view().anchor, ui.view().caret), (1, 6));
            keys.control(&mut ui, PhysicalKey::Y);
            assert_eq!(ui.view().contents, Some("axz"));
            assert_eq!((ui.view().anchor, ui.view().caret), (2, 2));
            keys.control(&mut ui, PhysicalKey::Z);
            keys.press(&mut ui, PhysicalKey::Y);
            assert_eq!(ui.view().contents, Some("ayz"));
            keys.control(&mut ui, PhysicalKey::Y);
            assert_eq!(ui.view().contents, Some("ayz"), "new edit drops redo");
            keys.control(&mut ui, PhysicalKey::S);
            while !ui.advance_save().unwrap() {}
            assert!(matches!(ui.view().status, Status::Saved { .. }));
            ui.request_back().unwrap();
            ui.open(0).unwrap();
            assert_eq!(ui.view().contents, Some("ayz"));
            // Reopen starts a fresh journal: the pre-save edits are gone.
            keys.control(&mut ui, PhysicalKey::Z);
            assert_eq!(ui.view().contents, Some("ayz"));
            assert!(!ui.document().is_dirty());
        });
        with_buffers(4096, |buffers| {
            let mut ui = controller(&host, EditMode::ReadOnly, buffers);
            let mut keys = Keys(0);
            ui.open(0).unwrap();
            keys.control(&mut ui, PhysicalKey::A);
            assert_eq!(ui.insert(""), Err(Error::Storage(StorageError::ReadOnly)));
            keys.control(&mut ui, PhysicalKey::Z);
            keys.control(&mut ui, PhysicalKey::Y);
            assert_eq!(ui.view().contents, Some("ayz"));
            assert!(!ui.document().is_dirty());
        });
        assert_eq!(host.borrow_mut().bytes(0), "ayz".as_bytes());
    });
}

/// A refused edit must not leave a phantom journal entry; Ctrl+Z then
/// reverts the last successful edit only.
#[test]
fn refused_oversize_insert_leaves_journal_and_bytes_unchanged() {
    scenario(|| {
        let host = Host::new();
        with_buffers(16, |buffers| {
            let mut ui = controller(&host, EditMode::ReadWrite, buffers);
            let mut keys = Keys(0);
            ui.create().unwrap();
            ui.insert("éé").unwrap();
            keys.control(&mut ui, PhysicalKey::A);
            assert_eq!(
                ui.insert(&"ü".repeat(9)),
                Err(Error::Storage(StorageError::ContentTooLarge))
            );
            assert_eq!(ui.view().contents, Some("éé"));
            keys.control(&mut ui, PhysicalKey::Z);
            assert_eq!(ui.view().contents, Some(""));
            keys.control(&mut ui, PhysicalKey::Z);
            assert_eq!(ui.view().contents, Some(""));
        });
    });
}

/// A large UTF-8 document: an edit that removes more than the bounded
/// journal holds resets history instead of keeping a partial or stale one.
#[test]
fn large_utf8_document_oversize_removal_resets_history() {
    scenario(|| {
        let host = Host::new();
        let large = "é".repeat(volume_core::MAX_LENGTH / 2);
        host.borrow_mut().seed(0, large.as_bytes());
        with_buffers(volume_core::MAX_LENGTH, |buffers| {
            let mut ui = controller(&host, EditMode::ReadWrite, buffers);
            let mut keys = Keys(0);
            ui.open(0).unwrap();
            assert_eq!(ui.view().contents, Some(large.as_str()));
            // A small removal at the far end of 64 KiB still round-trips.
            keys.control(&mut ui, PhysicalKey::A);
            keys.press(&mut ui, PhysicalKey::Right);
            keys.press(&mut ui, PhysicalKey::Backspace);
            assert_eq!(ui.view().contents.unwrap().len(), large.len() - 2);
            keys.control(&mut ui, PhysicalKey::Z);
            assert_eq!(ui.view().contents, Some(large.as_str()));
            keys.press(&mut ui, PhysicalKey::Q);
            keys.control(&mut ui, PhysicalKey::A);
            keys.press(&mut ui, PhysicalKey::Backspace);
            assert_eq!(ui.view().contents, Some(""));
            assert!(large.len() > undo::BYTES);
            keys.control(&mut ui, PhysicalKey::Z);
            assert_eq!(ui.view().contents, Some(""), "no partial or stale undo");
            assert!(ui.document().is_dirty());
            // At the exact byte limit both the removal and the preceding
            // insertion still fit, even in a document with a larger buffer.
            let exact = &large[..undo::BYTES];
            ui.insert(exact).unwrap();
            keys.control(&mut ui, PhysicalKey::A);
            keys.press(&mut ui, PhysicalKey::Backspace);
            assert_eq!(ui.view().contents, Some(""));
            keys.control(&mut ui, PhysicalKey::Z);
            assert_eq!(ui.view().contents, Some(exact));
            keys.control(&mut ui, PhysicalKey::Z);
            assert_eq!(ui.view().contents, Some(""));
            assert!(ui.document().is_dirty());
            keys.press(&mut ui, PhysicalKey::Escape);
            assert_eq!(ui.view().screen, Screen::ConfirmClose);
        });
        assert_eq!(host.borrow_mut().bytes(0), large.as_bytes());
    });
}

/// Read tool, a running save and discarded work never apply journal edits.
#[test]
fn read_tool_saving_and_discard_refuse_or_clear_undo() {
    scenario(|| {
        let host = Host::new();
        host.borrow_mut().seed(0, b"base");
        with_buffers(4096, |buffers| {
            let mut ui = controller(&host, EditMode::ReadWrite, buffers);
            let mut keys = Keys(0);
            ui.open(0).unwrap();
            keys.press(&mut ui, PhysicalKey::A);
            ui.switch_tool().unwrap();
            assert_eq!(ui.view().tool, DocumentTool::Read);
            keys.control(&mut ui, PhysicalKey::Z);
            assert_eq!(ui.undo(), Err(Error::InvalidInput));
            assert_eq!(ui.view().contents, Some("abase"));
            ui.switch_tool().unwrap();

            ui.save().unwrap();
            assert!(matches!(ui.view().status, Status::Saving { .. }));
            keys.control(&mut ui, PhysicalKey::Z);
            assert_eq!(ui.view().contents, Some("abase"));
            assert_eq!(ui.undo(), Err(Error::Storage(StorageError::Busy)));
            assert_eq!(ui.view().contents, Some("abase"));
            ui.cancel_save().unwrap();

            keys.press(&mut ui, PhysicalKey::Escape);
            assert_eq!(ui.view().screen, Screen::ConfirmClose);
            // Only the explicit Discard control may drop the draft.
            while ui.view().focus != Focus::Discard {
                keys.press(&mut ui, PhysicalKey::Tab);
            }
            keys.press(&mut ui, PhysicalKey::Enter);
            assert_eq!(ui.view().screen, Screen::Material);
            ui.open(0).unwrap();
            assert_eq!(ui.view().contents, Some("base"));
            keys.control(&mut ui, PhysicalKey::Z);
            assert_eq!(ui.view().contents, Some("base"));
            assert!(!ui.document().is_dirty());
        });
    });
}

#[test]
fn cut_redo_respects_read_tool_and_reopen() {
    scenario(|| {
        let host = Host::new();
        host.borrow_mut().seed(0, "Café".as_bytes());
        with_buffers(4096, |buffers| {
            let mut ui = controller(&host, EditMode::ReadWrite, buffers);
            let mut keys = Keys(0);
            ui.open(0).unwrap();
            keys.control(&mut ui, PhysicalKey::A);
            assert_eq!(ui.clipboard_selection(), Some("Café"));
            // The native adapter calls insert("") after the copy and input ACK.
            ui.insert("").unwrap();
            keys.control(&mut ui, PhysicalKey::Z);
            assert_eq!(ui.clipboard_selection(), Some("Café"));
            ui.switch_tool().unwrap();
            keys.control(&mut ui, PhysicalKey::Y);
            assert_eq!(ui.view().contents, Some("Café"));
            ui.switch_tool().unwrap();
            keys.control(&mut ui, PhysicalKey::Y);
            assert_eq!(ui.view().contents, Some(""));
            assert_eq!((ui.view().anchor, ui.view().caret), (0, 0));
            assert_eq!(host.borrow_mut().bytes(0), "Café".as_bytes());
            keys.control(&mut ui, PhysicalKey::Z);
            ui.request_back().unwrap();
            ui.open(0).unwrap();
            keys.control(&mut ui, PhysicalKey::Y);
            assert_eq!(ui.view().contents, Some("Café"));
            assert!(!ui.document().is_dirty());
        });
    });
}

#[test]
fn redo_waits_for_explicit_save_and_tracks_the_saved_revision() {
    scenario(|| {
        let host = Host::new();
        with_buffers(4096, |buffers| {
            let mut ui = controller(&host, EditMode::ReadWrite, buffers);
            let mut keys = Keys(0);
            ui.create().unwrap();
            ui.insert("one ").unwrap();
            ui.insert("☕é").unwrap();
            keys.control(&mut ui, PhysicalKey::Z);
            ui.save().unwrap();
            keys.control(&mut ui, PhysicalKey::Y);
            assert_eq!(ui.view().contents, Some("one "));
            while !ui.advance_save().unwrap() {}
            keys.control(&mut ui, PhysicalKey::Y);
            assert_eq!(ui.view().contents, Some("one ☕é"));
            assert!(ui.document().is_dirty());
            keys.control(&mut ui, PhysicalKey::Z);
            assert!(!ui.document().is_dirty());
        });
        assert_eq!(host.borrow_mut().bytes(0), b"one ");
    });
}

#[test]
fn oversized_insert_remains_undoable_and_breaks_the_redo_chain() {
    scenario(|| {
        let host = Host::new();
        with_buffers(4096, |buffers| {
            let mut ui = controller(&host, EditMode::ReadWrite, buffers);
            let mut keys = Keys(0);
            ui.create().unwrap();
            ui.insert("first").unwrap();
            ui.insert(&"x".repeat(undo::BYTES + 1)).unwrap();
            ui.insert("last").unwrap();
            keys.control(&mut ui, PhysicalKey::Z);
            keys.control(&mut ui, PhysicalKey::Z);
            assert_eq!(ui.view().contents, Some("first"));
            keys.control(&mut ui, PhysicalKey::Y);
            assert_eq!(ui.view().contents, Some("first"));
            keys.control(&mut ui, PhysicalKey::Z);
            assert_eq!(ui.view().contents, Some(""));
        });
    });
}

#[test]
fn rejected_replacement_preserves_full_undo_and_pending_redo() {
    scenario(|| {
        let host = Host::new();
        with_buffers(128, |buffers| {
            let mut ui = controller(&host, EditMode::ReadWrite, buffers);
            let mut keys = Keys(0);
            ui.create().unwrap();
            for _ in 0..undo::EDITS {
                ui.insert("é!").unwrap();
            }
            for _ in 0..2 {
                keys.control(&mut ui, PhysicalKey::A);
                assert_eq!(
                    ui.insert(&"x".repeat(129)),
                    Err(Error::Storage(StorageError::ContentTooLarge))
                );
                keys.control(&mut ui, PhysicalKey::Z);
            }
            keys.control(&mut ui, PhysicalKey::Y);
            assert_eq!(
                ui.view().contents,
                Some("é!".repeat(undo::EDITS - 1).as_str())
            );
            keys.control(&mut ui, PhysicalKey::Y);
            assert_eq!(ui.view().contents, Some("é!".repeat(undo::EDITS).as_str()));
            for _ in 0..undo::EDITS {
                keys.control(&mut ui, PhysicalKey::Z);
            }
            assert_eq!(ui.view().contents, Some(""));
        });
    });
}

/// Shift+Ctrl+Z is reserved and must neither undo nor redo.
#[test]
fn shifted_ctrl_z_does_not_undo() {
    scenario(|| {
        let host = Host::new();
        with_buffers(512, |buffers| {
            let mut ui = controller(&host, EditMode::ReadWrite, buffers);
            let mut keys = Keys(0);
            ui.create().unwrap();
            keys.press(&mut ui, PhysicalKey::B);
            let modifiers = KeyboardModifiers {
                left_control: true,
                left_shift: true,
                ..KeyboardModifiers::default()
            };
            keys.send(&mut ui, PhysicalKey::Z, modifiers).unwrap();
            assert_eq!(ui.view().contents, Some("b"));
            keys.control(&mut ui, PhysicalKey::Z);
            keys.send(&mut ui, PhysicalKey::Z, modifiers).unwrap();
            assert_eq!(ui.view().contents, Some(""));
        });
    });
}

#[test]
fn page_selection_and_document_bounds_preserve_utf8_and_undo() {
    scenario(|| {
        let host = Host::new();
        let row = "école\n";
        let text = row.repeat(80) + "fin";
        host.borrow_mut().seed(0, text.as_bytes());
        with_buffers(4096, |buffers| {
            let mut ui = controller(&host, EditMode::ReadWrite, buffers);
            let mut keys = Keys(0);
            ui.open(0).unwrap();
            let rows =
                nieuw_os_materiaal::render::Layout::for_screen(ui.view().viewport, Screen::Editor)
                    .rows();
            let page = rows - 1;
            keys.press(&mut ui, PhysicalKey::Right);
            keys.shift(&mut ui, PhysicalKey::PageDown);
            assert_eq!(ui.view().anchor, 2);
            assert_eq!(ui.view().caret, page * row.len() + 2);
            assert_eq!(ui.view().scroll, page);
            keys.shift(&mut ui, PhysicalKey::PageUp);
            assert_eq!(
                (ui.view().anchor, ui.view().caret, ui.view().scroll),
                (2, 2, 0)
            );
            keys.press(&mut ui, PhysicalKey::End);
            assert_eq!(ui.view().caret, row.len() - 1);
            let extend = KeyboardModifiers {
                left_control: true,
                left_shift: true,
                ..KeyboardModifiers::default()
            };
            keys.send(&mut ui, PhysicalKey::End, extend).unwrap();
            assert_eq!(
                (ui.view().anchor, ui.view().caret),
                (row.len() - 1, text.len())
            );
            assert!(!ui.document().is_dirty());
            keys.press(&mut ui, PhysicalKey::X);
            assert_eq!(ui.view().contents, Some("écolex"));
            keys.control(&mut ui, PhysicalKey::Z);
            assert_eq!(ui.view().contents, Some(text.as_str()));
            keys.control(&mut ui, PhysicalKey::Home);
            assert_eq!((ui.view().caret, ui.view().scroll), (0, 0));
            keys.control(&mut ui, PhysicalKey::End);
            keys.send(&mut ui, PhysicalKey::Home, extend).unwrap();
            assert_eq!((ui.view().anchor, ui.view().caret), (text.len(), 0));
            assert!(!ui.document().is_dirty());
        });
    });
}

#[test]
fn paging_read_only_text_clamps_to_the_document_without_scrolling_past_it() {
    scenario(|| {
        let host = Host::new();
        let text = "é\n".repeat(12) + "end";
        host.borrow_mut().seed(0, text.as_bytes());
        with_buffers(4096, |buffers| {
            let mut ui = controller(&host, EditMode::ReadOnly, buffers);
            let mut keys = Keys(0);
            ui.open(0).unwrap();
            for _ in 0..4 {
                keys.press(&mut ui, PhysicalKey::PageDown);
            }
            assert_eq!(ui.view().caret, text.len());
            let rows =
                nieuw_os_materiaal::render::Layout::for_screen(ui.view().viewport, Screen::Editor)
                    .rows();
            assert_eq!(ui.view().scroll, 13usize.saturating_sub(rows));
            for _ in 0..4 {
                keys.press(&mut ui, PhysicalKey::PageUp);
            }
            assert_eq!((ui.view().caret, ui.view().scroll), (0, 0));
            assert_eq!(ui.view().contents, Some(text.as_str()));
            assert!(!ui.document().is_dirty());
        });
    });
}

#[test]
fn rename_replays_in_order_with_text_and_only_persists_on_save() {
    scenario(|| {
        let host = Host::new();
        host.borrow_mut().seed_named(0, b"Old", b"body");
        with_buffers(4096, |buffers| {
            let mut ui = controller(&host, EditMode::ReadWrite, buffers);
            let mut keys = Keys(0);
            ui.open(0).unwrap();
            keys.press(&mut ui, PhysicalKey::End);
            ui.insert("!").unwrap();
            keys.press(&mut ui, PhysicalKey::F2);
            ui.set_form_value("New").unwrap();
            keys.press(&mut ui, PhysicalKey::Enter);
            ui.insert("?").unwrap();
            keys.control(&mut ui, PhysicalKey::Z);
            assert_eq!(ui.view().contents, Some("body!"));
            assert_eq!(ui.document().draft().unwrap().name, b"New");
            keys.control(&mut ui, PhysicalKey::Z);
            assert_eq!(ui.document().draft().unwrap().name, b"Old");
            assert_eq!(ui.view().contents, Some("body!"));
            keys.control(&mut ui, PhysicalKey::Z);
            assert!(!ui.document().is_dirty());
            keys.control(&mut ui, PhysicalKey::Y);
            keys.control(&mut ui, PhysicalKey::Y);
            assert_eq!(ui.document().draft().unwrap().name, b"New");
            assert_eq!(ui.view().contents, Some("body!"));
            assert_eq!(ui.view().revision, 1);
            ui.save().unwrap();
            while !ui.advance_save().unwrap() {}
            keys.control(&mut ui, PhysicalKey::Z);
            assert_eq!(ui.document().draft().unwrap().name, b"Old");
            assert_eq!(ui.view().revision, 2);
            assert!(ui.document().is_dirty());
            keys.control(&mut ui, PhysicalKey::Y);
            assert!(!ui.document().is_dirty());
        });
    });
}

#[test]
fn rename_collision_rechecks_the_live_domain_and_never_switches_target() {
    scenario(|| {
        let host = Host::new();
        host.borrow_mut().seed_named(0, b"Old", b"mine");
        with_buffers(4096, |buffers| {
            let mut ui = controller(&host, EditMode::ReadWrite, buffers);
            let mut keys = Keys(0);
            ui.refresh().unwrap();
            ui.open(0).unwrap();
            keys.press(&mut ui, PhysicalKey::End);
            ui.insert("!").unwrap();
            ui.begin_rename().unwrap();
            ui.set_form_value("New").unwrap();
            ui.confirm_form().unwrap();
            ui.save().unwrap();
            while !ui.advance_save().unwrap() {}
            host.borrow_mut().seed_named(1, b"Old", b"theirs");
            keys.control(&mut ui, PhysicalKey::Z);
            assert_eq!(ui.view().screen, Screen::Rename);
            assert_eq!(ui.view().focus, Focus::FormInput);
            assert!(ui.view().workspace.form_selected());
            {
                use nieuw_os_graphics::text::labels::UI;
                use nieuw_os_materiaal::{
                    render::{SemanticId, SemanticNode, MAX_SEMANTIC_NODES},
                    sem1,
                };
                use ui_core::semantics::{Node, Role, States};
                let mut scratch = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
                let mut nodes = [Node::default(); MAX_SEMANTIC_NODES];
                let count = sem1::nodes(ui.view(), &mut scratch, &mut nodes).unwrap();
                let node = |id| {
                    nodes[..count]
                        .iter()
                        .find(|n| n.id == sem1::id(id))
                        .unwrap()
                };
                let field = node(SemanticId::FormInput);
                assert_eq!(field.role, Role::TextEditor);
                assert_eq!(field.label, UI.editor_name());
                assert!(field.states.contains(States::FOCUSED));
                let warning = node(SemanticId::Heading);
                assert_eq!(warning.role, Role::Heading);
                assert_eq!(warning.label, UI.editor_name_taken());
            }
            keys.press(&mut ui, PhysicalKey::Escape);
            assert_eq!(ui.view().screen, Screen::Editor);
            assert_eq!(ui.document().draft().unwrap().name, b"New");
            assert!(!ui.document().is_dirty());
            keys.control(&mut ui, PhysicalKey::Z);
            ui.set_form_value("Old").unwrap();
            ui.confirm_form().unwrap();
            assert_eq!(ui.view().screen, Screen::Rename);
            assert!(!ui.document().is_dirty());
            ui.set_form_value("Other").unwrap();
            ui.confirm_form().unwrap();
            assert_eq!(ui.document().draft().unwrap().object, 0);
            assert_eq!(ui.document().draft().unwrap().name, b"Other");
            keys.control(&mut ui, PhysicalKey::Y);
            assert_eq!(ui.document().draft().unwrap().name, b"New");
            keys.control(&mut ui, PhysicalKey::Z);
            assert_eq!(ui.document().draft().unwrap().name, b"Other");
            keys.control(&mut ui, PhysicalKey::Z);
            assert_eq!(ui.view().contents, Some("mine"));
            ui.save().unwrap();
            while !ui.advance_save().unwrap() {}
            ui.open(1).unwrap();
            keys.control(&mut ui, PhysicalKey::Z);
            assert_eq!(ui.document().draft().unwrap().name, b"Old");
            assert_eq!(ui.view().revision, 1);
            assert_eq!(ui.view().contents, Some("theirs"));
            ui.open(0).unwrap();
            assert_eq!(ui.document().draft().unwrap().name, b"Other");
            assert_eq!(ui.view().revision, 3);
            assert_eq!(ui.view().contents, Some("mine"));
        });
    });
}

#[test]
fn rename_undo_refuses_without_a_current_listing() {
    scenario(|| {
        let host = Host::new();
        host.borrow_mut().seed_named(0, b"Old", b"body");
        with_buffers(4096, |buffers| {
            let mut ui = controller(&host, EditMode::ReadWrite, buffers);
            ui.open(0).unwrap();
            ui.begin_rename().unwrap();
            ui.set_form_value("New").unwrap();
            ui.confirm_form().unwrap();
            host.borrow_mut().deny_list = true;
            assert_eq!(
                ui.undo(),
                Err(Error::Storage(StorageError::Service(
                    volume_core::Status::Access
                )))
            );
            assert!(!host
                .borrow()
                .requests
                .iter()
                .any(|r| r.operation == volume_core::wire::BEGIN));
        });
    });
}

#[test]
fn rename_replay_preserves_the_save_conflict() {
    scenario(|| {
        let host = Host::new();
        host.borrow_mut().seed_named(0, b"Original", b"mine");
        with_buffers(4096, |buffers| {
            let mut ui = controller(&host, EditMode::ReadWrite, buffers);
            ui.open(0).unwrap();
            ui.insert("!").unwrap();
            ui.begin_rename().unwrap();
            ui.set_form_value("New").unwrap();
            ui.confirm_form().unwrap();
            host.borrow_mut().seed_named(0, b"Outside", b"other");
            let conflict = Error::Storage(StorageError::Conflict);
            assert_eq!(ui.save(), Err(conflict));
            ui.activate_semantic(
                nieuw_os_materiaal::render::SemanticId::FormCancel,
                ui.view().generation,
            )
            .unwrap();
            ui.undo().unwrap();
            assert_eq!(ui.view().status, Status::Failed(conflict));
            assert!(!ui.view().can_save);
            assert_eq!(host.borrow_mut().bytes(0), b"other");
        });
    });
}

#[test]
fn find_reuses_only_the_current_selection_and_wraps_without_editing() {
    scenario(|| {
        let host = Host::new();
        let document = "É☕ é☕/é☕/é☕";
        host.borrow_mut().seed(0, document.as_bytes());
        with_buffers(4096, |buffers| {
            let mut ui = controller(&host, EditMode::ReadWrite, buffers);
            let mut keys = Keys(0);
            ui.open(0).unwrap();
            keys.control(&mut ui, PhysicalKey::F);
            assert_eq!(ui.view().caret, 0);
            for _ in 0..5 {
                keys.press(&mut ui, PhysicalKey::Right);
            }
            keys.shift(&mut ui, PhysicalKey::Left);
            keys.shift(&mut ui, PhysicalKey::Left);
            assert_eq!(ui.clipboard_selection(), Some("é☕"));
            for (shift, start) in [(false, 12), (false, 18), (false, 6), (true, 18), (true, 12)] {
                keys.send(
                    &mut ui,
                    PhysicalKey::F,
                    KeyboardModifiers {
                        left_control: true,
                        left_shift: shift,
                        ..Default::default()
                    },
                )
                .unwrap();
                assert_eq!((ui.view().anchor, ui.view().caret), (start, start + 5));
                assert_eq!(ui.clipboard_selection(), Some("é☕"));
                assert_eq!(ui.view().contents, Some(document));
                assert!(!ui.view().document_dirty);
            }
            keys.press(&mut ui, PhysicalKey::X);
            assert_eq!(ui.view().contents, Some("É☕ é☕/x/é☕"));
            keys.control(&mut ui, PhysicalKey::Z);
            assert_eq!(ui.view().contents, Some(document));
            assert_eq!((ui.view().anchor, ui.view().caret), (12, 17));
        });
    });
}

#[test]
fn a_long_selection_is_never_shortened_to_a_prefix() {
    scenario(|| {
        let host = Host::new();
        let term = "é".repeat(33);
        let document = format!("{term}/{}x", "é".repeat(32));
        host.borrow_mut().seed(0, document.as_bytes());
        with_buffers(4096, |buffers| {
            let mut ui = controller(&host, EditMode::ReadOnly, buffers);
            let mut keys = Keys(0);
            ui.open(0).unwrap();
            for _ in 0..33 {
                keys.shift(&mut ui, PhysicalKey::Right);
            }
            keys.control(&mut ui, PhysicalKey::F);
            assert_eq!((ui.view().anchor, ui.view().caret), (0, term.len()));
            assert_eq!(ui.clipboard_selection(), Some(term.as_str()));
            assert!(!ui.view().document_dirty);
        });
    });
}
