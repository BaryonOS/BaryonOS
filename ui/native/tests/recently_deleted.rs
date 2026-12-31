//! FR-O03 "Recent verwijderd" over the real capability/volume-service host
//! harness: delete, restore, purge and their key, pointer and failure paths.
//! RAM sectors are host proof, not native durable storage.
#[allow(dead_code)]
mod common;
use common::*;
use nieuw_os_document_session::{
    volume::{Buffers, Error as StorageError},
    EditMode,
};
use nieuw_os_graphics::text::labels::UI;
use nieuw_os_input_core::Event;
use nieuw_os_materiaal::{
    controller::{Controller, Error, Focus, InputEnvelope, Screen, Status},
    render::{Frame, Layout, SemanticId, SemanticNode, MAX_SEMANTIC_NODES},
    Rect,
};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, MouseButtons, MouseEvent, PhysicalKey};

fn run(f: fn()) {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap();
}

struct Input(u64);
impl Input {
    fn send(&mut self, ui: &mut Controller<'_, Port>, event: Event) -> Result<(), Error> {
        self.0 += 1;
        ui.deliver(InputEnvelope {
            epoch: INPUT_EPOCH,
            sequence: self.0,
            // Input focus stays in this window. A render generation changes
            // between pointer down and up and would cancel the press.
            generation: 1,
            event,
        })
    }
    fn key_with(
        &mut self,
        ui: &mut Controller<'_, Port>,
        key: PhysicalKey,
        action: KeyAction,
        modifiers: KeyboardModifiers,
    ) -> Result<(), Error> {
        self.send(
            ui,
            Event::Key(KeyboardEvent {
                key,
                action,
                modifiers,
            }),
        )
    }
    fn press(&mut self, ui: &mut Controller<'_, Port>, key: PhysicalKey) {
        self.key_with(ui, key, KeyAction::Press, KeyboardModifiers::default())
            .unwrap();
    }
    fn shift(&mut self, ui: &mut Controller<'_, Port>, key: PhysicalKey) {
        let modifiers = KeyboardModifiers {
            left_shift: true,
            ..Default::default()
        };
        self.key_with(ui, key, KeyAction::Press, modifiers).unwrap();
    }
    fn alt_r(&mut self, ui: &mut Controller<'_, Port>) {
        let modifiers = KeyboardModifiers {
            left_alt: true,
            ..Default::default()
        };
        self.key_with(ui, PhysicalKey::R, KeyAction::Press, modifiers)
            .unwrap();
    }
    fn click(&mut self, ui: &mut Controller<'_, Port>, rect: Rect) {
        for buttons in [1, 0] {
            self.button(ui, rect, buttons);
        }
    }
    fn button(&mut self, ui: &mut Controller<'_, Port>, rect: Rect, buttons: u8) {
        let (x, y) = (rect.x + rect.width / 2, rect.y + rect.height / 2);
        let input = MouseEvent {
            dx: 0,
            dy: 0,
            buttons: MouseButtons::checked(buttons).unwrap(),
            changed: MouseButtons::checked(1).unwrap(),
            x_overflow: false,
            y_overflow: false,
        };
        self.send(ui, Event::Mouse { input, x, y }).unwrap();
    }
}

fn seeded() -> std::rc::Rc<std::cell::RefCell<Host>> {
    let host = Host::new();
    host.borrow_mut()
        .seed_named(0, b"Reisnotities", b"Bergen en meren.");
    host.borrow_mut()
        .seed_named(1, b"Boodschappen", b"Brood, kaas.");
    host
}

fn names(ui: &Controller<'_, Port>) -> Vec<String> {
    ui.view()
        .objects
        .iter()
        .map(|e| String::from_utf8(e.name[..e.name_length].to_vec()).unwrap())
        .collect()
}

fn deleted_names(ui: &Controller<'_, Port>) -> Vec<String> {
    ui.view()
        .workspace
        .deleted()
        .iter()
        .map(|e| String::from_utf8(e.name().to_vec()).unwrap())
        .collect()
}

fn node(ui: &Controller<'_, Port>, id: SemanticId) -> Option<(String, Rect, bool)> {
    let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
    let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
    nodes[..count]
        .iter()
        .find(|n| n.id == id)
        .map(|n| (n.label.to_owned(), n.bounds, n.enabled))
}

macro_rules! ui {
    ($host:expr, $mode:expr, $ui:ident) => {
        let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
        let mut $ui = controller(
            &$host,
            $mode,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        $ui.refresh().unwrap();
    };
}

#[test]
fn four_tabs_reach_the_first_row_and_recently_deleted_follows_the_rows() {
    run(|| {
        let host = seeded();
        ui!(host, EditMode::ReadWrite, ui);
        let mut input = Input(0);
        assert_eq!(ui.view().focus, Focus::New);
        for _ in 0..4 {
            input.press(&mut ui, PhysicalKey::Tab);
        }
        assert_eq!(ui.view().focus, Focus::Object(0));
        input.press(&mut ui, PhysicalKey::Tab);
        assert_eq!(ui.view().focus, Focus::Object(1));
        input.press(&mut ui, PhysicalKey::Tab);
        assert_eq!(ui.view().focus, Focus::FileVersions(1));
        input.press(&mut ui, PhysicalKey::Tab);
        assert_eq!(ui.view().focus, Focus::FileOpen(1));
        input.press(&mut ui, PhysicalKey::Tab);
        assert_eq!(ui.view().focus, Focus::FileRead(1));
        input.press(&mut ui, PhysicalKey::Tab);
        assert_eq!(ui.view().focus, Focus::RecentlyDeleted);
        input.press(&mut ui, PhysicalKey::Tab);
        assert_eq!(ui.view().focus, Focus::New);
    });
}

#[test]
fn delete_key_restore_with_enter_keeps_identical_bytes() {
    run(|| {
        let host = seeded();
        let original = host.borrow_mut().bytes(0);
        ui!(host, EditMode::ReadWrite, ui);
        let mut input = Input(0);
        for _ in 0..4 {
            input.press(&mut ui, PhysicalKey::Tab);
        }
        // An auto-repeat is never a new activation (ds-1.1 B8).
        input
            .key_with(
                &mut ui,
                PhysicalKey::Delete,
                KeyAction::Repeat,
                KeyboardModifiers::default(),
            )
            .unwrap();
        assert_eq!(names(&ui), ["Reisnotities", "Boodschappen"]);
        input.press(&mut ui, PhysicalKey::Delete);
        assert_eq!(ui.view().screen, Screen::Material);
        assert_eq!(ui.view().status, Status::Deleted);
        assert_eq!(names(&ui), ["Boodschappen"]);
        assert_eq!(
            node(&ui, SemanticId::Status).unwrap().0,
            UI.fs_moved_to_deleted()
        );

        input.alt_r(&mut ui);
        assert_eq!(ui.view().screen, Screen::Deleted);
        assert_eq!(ui.view().focus, Focus::DeletedItem(0));
        assert_eq!(deleted_names(&ui), ["Reisnotities"]);
        let row = node(&ui, SemanticId::DeletedItem(0)).unwrap();
        assert_eq!(row.0, "#0 · Reisnotities");

        input
            .key_with(
                &mut ui,
                PhysicalKey::Enter,
                KeyAction::Repeat,
                KeyboardModifiers::default(),
            )
            .unwrap();
        assert_eq!(ui.view().screen, Screen::Deleted);
        input.press(&mut ui, PhysicalKey::Enter);
        assert_eq!(ui.view().screen, Screen::Material);
        assert_eq!(ui.view().status, Status::Undeleted);
        assert_eq!(node(&ui, SemanticId::Status).unwrap().0, UI.fs_undeleted());
        assert_eq!(names(&ui), ["Reisnotities", "Boodschappen"]);
        assert_eq!(host.borrow_mut().bytes(0), original);
        // Escape from an empty Recent verwijderd returns to Material.
        input.alt_r(&mut ui);
        assert!(deleted_names(&ui).is_empty());
        input.press(&mut ui, PhysicalKey::Escape);
        assert_eq!(ui.view().screen, Screen::Material);
    });
}

#[test]
fn a_deleted_project_stays_in_recently_deleted() {
    run(|| {
        let host = seeded();
        host.borrow_mut()
            .seed_named(0, b"Plan.byuf", b"BYUF\r\n\x1a\nPRV1\xff\xfe");
        ui!(host, EditMode::ReadWrite, ui);
        let mut input = Input(0);
        for _ in 0..4 {
            input.press(&mut ui, PhysicalKey::Tab);
        }
        input.press(&mut ui, PhysicalKey::Delete);
        input.alt_r(&mut ui);
        assert_eq!(deleted_names(&ui), ["Plan.byuf"]);
        input
            .key_with(
                &mut ui,
                PhysicalKey::Enter,
                KeyAction::Press,
                KeyboardModifiers::default(),
            )
            .unwrap_err();
        assert_eq!(ui.view().screen, Screen::Deleted);
        assert_eq!(
            node(&ui, SemanticId::Status).unwrap().0,
            UI.fs_protected_project()
        );
        assert_eq!(deleted_names(&ui), ["Plan.byuf"]);
    });
}

#[test]
fn a_new_document_never_reuses_a_recently_deleted_slot() {
    run(|| {
        let host = seeded();
        ui!(host, EditMode::ReadWrite, ui);
        let mut input = Input(0);
        for _ in 0..4 {
            input.press(&mut ui, PhysicalKey::Tab);
        }
        input.press(&mut ui, PhysicalKey::Delete);
        assert_eq!(names(&ui), ["Boodschappen"]);
        ui.create().unwrap();
        input.press(&mut ui, PhysicalKey::A);
        ui.save().unwrap();
        assert!((0..10_000).any(|_| ui.advance_save().unwrap()));
        // The deleted document is still recoverable; the new one took slot 2.
        assert!(!host.borrow().service.table().entries[0].present);
        assert!(host.borrow().service.table().entries[2].present);
        input.press(&mut ui, PhysicalKey::Escape);
        input.alt_r(&mut ui);
        assert_eq!(deleted_names(&ui), ["Reisnotities"]);
    });
}

#[test]
fn alt_r_on_an_empty_list_focuses_back_and_escape_returns() {
    run(|| {
        let host = seeded();
        ui!(host, EditMode::ReadWrite, ui);
        let mut input = Input(0);
        input.alt_r(&mut ui);
        assert_eq!(ui.view().screen, Screen::Deleted);
        assert_eq!(ui.view().focus, Focus::FormCancel);
        assert_eq!(
            node(&ui, SemanticId::HistoryPreview).unwrap().0,
            UI.fs_deleted_empty()
        );
        assert!(!node(&ui, SemanticId::FormConfirm).unwrap().2);
        input.press(&mut ui, PhysicalKey::Escape);
        assert_eq!(ui.view().screen, Screen::Material);
        assert_eq!(ui.view().focus, Focus::RecentlyDeleted);
        // New -> type -> Ctrl+S is unchanged.
        input.press(&mut ui, PhysicalKey::Tab);
        assert_eq!(ui.view().focus, Focus::New);
        input.press(&mut ui, PhysicalKey::Enter);
        assert_eq!(ui.view().screen, Screen::Editor);
        input.press(&mut ui, PhysicalKey::A);
        let save = KeyboardModifiers {
            left_control: true,
            ..Default::default()
        };
        input
            .key_with(&mut ui, PhysicalKey::S, KeyAction::Press, save)
            .unwrap();
        assert!((0..10_000).any(|_| ui.advance_save().unwrap()));
        assert!(matches!(ui.view().status, Status::Saved { .. }));
    });
}

#[test]
fn shift_delete_cancel_keeps_and_confirm_purges() {
    run(|| {
        let host = seeded();
        ui!(host, EditMode::ReadWrite, ui);
        let mut input = Input(0);
        for _ in 0..4 {
            input.press(&mut ui, PhysicalKey::Tab);
        }
        input.press(&mut ui, PhysicalKey::Delete);
        input.alt_r(&mut ui);

        // Annuleren is the default; Enter on it keeps the document.
        input.shift(&mut ui, PhysicalKey::Delete);
        assert_eq!(ui.view().screen, Screen::ConfirmPurge);
        assert_eq!(ui.view().focus, Focus::FormCancel);
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
        let confirm = nodes[..count]
            .iter()
            .find(|n| n.id == SemanticId::FormConfirm)
            .unwrap();
        assert_eq!(confirm.value, Some("#0 · Reisnotities"));
        let warning = nodes[..count]
            .iter()
            .find(|n| n.id == SemanticId::Heading)
            .unwrap();
        assert_eq!(warning.label, UI.fs_purge_title());
        assert_eq!(warning.value, Some(UI.fs_purge_warning()));
        assert_eq!(
            node(&ui, SemanticId::FormCancel).unwrap().0,
            UI.editor_cancel()
        );
        input.press(&mut ui, PhysicalKey::Enter);
        assert_eq!(ui.view().screen, Screen::Deleted);
        assert_eq!(deleted_names(&ui), ["Reisnotities"]);

        // Escape cancels too.
        input.shift(&mut ui, PhysicalKey::Delete);
        input.press(&mut ui, PhysicalKey::Escape);
        assert_eq!(ui.view().screen, Screen::Deleted);
        assert_eq!(ui.view().focus, Focus::DeletedItem(0));
        assert_eq!(deleted_names(&ui), ["Reisnotities"]);

        input.shift(&mut ui, PhysicalKey::Delete);
        input.press(&mut ui, PhysicalKey::Tab);
        assert_eq!(ui.view().focus, Focus::FormConfirm);
        assert_eq!(node(&ui, SemanticId::FormConfirm).unwrap().0, UI.fs_purge());
        ui.defer_library_changes(true);
        input.press(&mut ui, PhysicalKey::Enter);
        ui.defer_library_changes(false);
        assert_eq!(node(&ui, SemanticId::Status).unwrap().0, UI.fs_saving());
        assert_eq!(deleted_names(&ui), ["Reisnotities"]);
        ui.finish_library_change().unwrap();
        assert_eq!(ui.view().screen, Screen::Deleted);
        assert_eq!(ui.view().status, Status::Purged);
        assert_eq!(node(&ui, SemanticId::Status).unwrap().0, UI.fs_purged());
        assert!(deleted_names(&ui).is_empty());
        assert_eq!(ui.view().focus, Focus::FormCancel);
        input.press(&mut ui, PhysicalKey::Escape);
        assert_eq!(ui.view().screen, Screen::Material);
        assert_eq!(names(&ui), ["Boodschappen"]);
    });
}

#[test]
fn editor_menu_delete_refuses_a_dirty_draft_then_deletes_a_saved_one() {
    run(|| {
        let host = seeded();
        ui!(host, EditMode::ReadWrite, ui);
        let mut input = Input(0);
        ui.open(1).unwrap();
        ui.insert("Nog ").unwrap();
        input.press(&mut ui, PhysicalKey::Menu);
        ui.defer_library_changes(true);
        ui.activate_semantic(SemanticId::DeleteDocument, ui.view().generation)
            .unwrap();
        assert_eq!(ui.view().screen, Screen::Editor);
        assert_eq!(ui.view().status, Status::NeedsSave);
        assert!(!ui.library_change_pending());
        ui.defer_library_changes(false);
        assert_eq!(names(&ui), ["Reisnotities", "Boodschappen"]);

        ui.save().unwrap();
        assert!((0..10_000).any(|_| ui.advance_save().unwrap()));
        // Keyboard path: Menu, then Shift+Tab lands on Annuleren and once
        // more on Verwijderen (reading order Verwijderen, Annuleren).
        input.press(&mut ui, PhysicalKey::Menu);
        input.shift(&mut ui, PhysicalKey::Tab);
        input.shift(&mut ui, PhysicalKey::Tab);
        assert_eq!(ui.view().document_menu.unwrap().selected, 4);
        input.press(&mut ui, PhysicalKey::Enter);
        assert_eq!(ui.view().screen, Screen::Material);
        assert_eq!(ui.view().status, Status::Deleted);
        assert_eq!(names(&ui), ["Reisnotities"]);
        input.alt_r(&mut ui);
        assert_eq!(deleted_names(&ui), ["Boodschappen"]);
    });
}

#[test]
fn pointer_clicks_open_restore_and_purge() {
    run(|| {
        let host = seeded();
        let original = host.borrow_mut().bytes(1);
        ui!(host, EditMode::ReadWrite, ui);
        let mut input = Input(0);
        for _ in 0..5 {
            input.press(&mut ui, PhysicalKey::Tab);
        }
        input.press(&mut ui, PhysicalKey::Delete);
        let button = Layout::new(ui.view().viewport).recently_deleted;
        input.click(&mut ui, button);
        assert_eq!(ui.view().screen, Screen::Deleted);
        let l = Layout::for_screen(ui.view().viewport, Screen::Deleted);
        // A row click only selects; nothing is restored until a footer action.
        input.click(&mut ui, l.deleted_slot(0));
        assert_eq!(ui.view().screen, Screen::Deleted);
        assert_eq!(ui.view().focus, Focus::DeletedItem(0));
        assert_eq!(deleted_names(&ui), ["Boodschappen"]);
        input.click(&mut ui, l.form_restore);
        assert_eq!(ui.view().screen, Screen::Material);
        assert_eq!(ui.view().status, Status::Undeleted);
        assert_eq!(host.borrow_mut().bytes(1), original);

        assert_eq!(ui.view().focus, Focus::RecentlyDeleted);
        input.shift(&mut ui, PhysicalKey::Tab);
        assert_eq!(ui.view().focus, Focus::FileRead(0));
        input.shift(&mut ui, PhysicalKey::Tab);
        assert_eq!(ui.view().focus, Focus::FileOpen(0));
        input.shift(&mut ui, PhysicalKey::Tab);
        assert_eq!(ui.view().focus, Focus::FileVersions(0));
        input.shift(&mut ui, PhysicalKey::Tab);
        assert_eq!(ui.view().focus, Focus::Object(1));
        input.press(&mut ui, PhysicalKey::Delete);
        input.click(&mut ui, button);
        input.click(&mut ui, l.form_confirm);
        assert_eq!(ui.view().screen, Screen::ConfirmPurge);
        let confirm = Layout::for_screen(ui.view().viewport, Screen::ConfirmPurge);
        input.click(&mut ui, confirm.form_cancel);
        assert_eq!(ui.view().screen, Screen::Deleted);
        input.click(&mut ui, l.form_confirm);
        input.click(&mut ui, confirm.form_confirm);
        assert_eq!(ui.view().screen, Screen::Deleted);
        assert_eq!(ui.view().status, Status::Purged);
        assert!(deleted_names(&ui).is_empty());
    });
}

/// Delete both rows, open Recent verwijderd by pointer and select row 1.
fn select_second_deleted_row_by_click(ui: &mut Controller<'_, Port>, input: &mut Input) -> Layout {
    for _ in 0..4 {
        input.press(ui, PhysicalKey::Tab);
    }
    input.press(ui, PhysicalKey::Delete);
    input.press(ui, PhysicalKey::Delete);
    assert!(names(ui).is_empty());
    input.click(ui, Layout::new(ui.view().viewport).recently_deleted);
    assert_eq!(deleted_names(ui), ["Reisnotities", "Boodschappen"]);
    assert_eq!(ui.view().focus, Focus::DeletedItem(0));
    let l = Layout::for_screen(ui.view().viewport, Screen::Deleted);
    input.click(ui, l.deleted_slot(1));
    assert_eq!(ui.view().screen, Screen::Deleted);
    assert_eq!(ui.view().focus, Focus::DeletedItem(1));
    assert_eq!(ui.view().status, Status::Deleted);
    assert_eq!(deleted_names(ui), ["Reisnotities", "Boodschappen"]);
    l
}

#[test]
fn click_row_one_then_definitief_wissen_purges_row_one() {
    run(|| {
        let host = seeded();
        ui!(host, EditMode::ReadWrite, ui);
        let mut input = Input(0);
        let l = select_second_deleted_row_by_click(&mut ui, &mut input);
        input.click(&mut ui, l.form_confirm);
        assert_eq!(ui.view().screen, Screen::ConfirmPurge);
        let confirm = Layout::for_screen(ui.view().viewport, Screen::ConfirmPurge);
        input.click(&mut ui, confirm.form_confirm);
        assert_eq!(ui.view().screen, Screen::Deleted);
        assert_eq!(ui.view().status, Status::Purged);
        assert_eq!(deleted_names(&ui), ["Reisnotities"]);
    });
}

#[test]
fn click_row_one_then_terugzetten_restores_row_one() {
    run(|| {
        let host = seeded();
        let original = host.borrow_mut().bytes(1);
        ui!(host, EditMode::ReadWrite, ui);
        let mut input = Input(0);
        let l = select_second_deleted_row_by_click(&mut ui, &mut input);
        input.click(&mut ui, l.form_restore);
        assert_eq!(ui.view().screen, Screen::Material);
        assert_eq!(ui.view().status, Status::Undeleted);
        assert_eq!(names(&ui), ["Boodschappen"]);
        assert_eq!(host.borrow_mut().bytes(1), original);
        input.alt_r(&mut ui);
        assert_eq!(deleted_names(&ui), ["Reisnotities"]);
    });
}

#[test]
fn a_failed_delete_keeps_its_failure_visible_after_more_input() {
    run(|| {
        let host = seeded();
        ui!(host, EditMode::ReadWrite, ui);
        let mut input = Input(0);
        for _ in 0..4 {
            input.press(&mut ui, PhysicalKey::Tab);
        }
        host.borrow_mut()
            .seed_named(0, b"Reisnotities", b"Nieuwer werk.");
        assert_eq!(
            input.key_with(
                &mut ui,
                PhysicalKey::Delete,
                KeyAction::Press,
                Default::default()
            ),
            Err(Error::Storage(StorageError::Conflict))
        );
        let failed = ui.view().status;
        assert!(matches!(failed, Status::Failed(_)));
        // Navigation must not replace the failure with "Geopend" or "Klaar".
        input.press(&mut ui, PhysicalKey::Tab);
        input.shift(&mut ui, PhysicalKey::Tab);
        assert_eq!(ui.view().screen, Screen::Material);
        assert_eq!(ui.view().status, failed);
        assert!(!ui.document().is_dirty());
        assert!(ui.document().draft().is_none());
        assert_eq!(host.borrow_mut().bytes(0), b"Nieuwer werk.");
    });
}

#[test]
fn a_stale_row_or_storage_failure_shows_failed_and_keeps_lists_consistent() {
    run(|| {
        let host = seeded();
        ui!(host, EditMode::ReadWrite, ui);
        let mut input = Input(0);
        for _ in 0..4 {
            input.press(&mut ui, PhysicalKey::Tab);
        }
        // Another writer changed the row after listing: the listed revision
        // is the CAS token, so the delete is a visible Conflict.
        host.borrow_mut()
            .seed_named(0, b"Reisnotities", b"Nieuwer werk.");
        assert_eq!(
            input.key_with(
                &mut ui,
                PhysicalKey::Delete,
                KeyAction::Press,
                Default::default()
            ),
            Err(Error::Storage(StorageError::Conflict))
        );
        assert!(matches!(ui.view().status, Status::Failed(_)));
        ui.refresh().unwrap();
        assert_eq!(names(&ui), ["Reisnotities", "Boodschappen"]);
        assert_eq!(host.borrow_mut().bytes(0), b"Nieuwer werk.");

        // A failed publish closes this session. Keep the error visible but
        // never present cached names as authoritative after losing access.
        input.press(&mut ui, PhysicalKey::Delete);
        assert_eq!(ui.view().status, Status::Deleted);
        input.alt_r(&mut ui);
        input.shift(&mut ui, PhysicalKey::Delete);
        input.press(&mut ui, PhysicalKey::Tab);
        host.borrow_mut().disk.fail = true;
        assert_eq!(
            input.key_with(
                &mut ui,
                PhysicalKey::Enter,
                KeyAction::Press,
                Default::default()
            ),
            Err(Error::Storage(StorageError::Service(
                volume_core::Status::Unknown
            )))
        );
        assert!(ui.document().is_closed());
        assert!(ui.document().is_uncertain());
        assert_eq!(ui.view().screen, Screen::Material);
        assert!(matches!(ui.view().status, Status::Failed(_)));
        assert!(deleted_names(&ui).is_empty());
        host.borrow_mut().disk.fail = false;
        let table = host.borrow_mut().recover();
        assert!(!table.entries[0].present);
        assert!(table.entries[0].history_count > 0);
    });
}

#[test]
fn a_storage_failure_during_delete_is_shown_not_hidden() {
    run(|| {
        let host = seeded();
        ui!(host, EditMode::ReadWrite, ui);
        let mut input = Input(0);
        for _ in 0..4 {
            input.press(&mut ui, PhysicalKey::Tab);
        }
        host.borrow_mut().disk.fail = true;
        assert_eq!(
            input.key_with(
                &mut ui,
                PhysicalKey::Delete,
                KeyAction::Press,
                Default::default()
            ),
            Err(Error::Storage(StorageError::Service(
                volume_core::Status::Unknown
            )))
        );
        assert!(matches!(ui.view().status, Status::Failed(_)));
        assert_ne!(
            node(&ui, SemanticId::Status).unwrap().0,
            UI.fs_moved_to_deleted()
        );
    });
}

#[test]
fn read_only_grant_refuses_delete_visibly() {
    run(|| {
        let host = seeded();
        ui!(host, EditMode::ReadOnly, ui);
        let mut input = Input(0);
        assert_eq!(ui.view().focus, Focus::Refresh);
        for _ in 0..3 {
            input.press(&mut ui, PhysicalKey::Tab);
        }
        assert_eq!(ui.view().focus, Focus::Object(0));
        assert_eq!(
            input.key_with(
                &mut ui,
                PhysicalKey::Delete,
                KeyAction::Press,
                Default::default()
            ),
            Err(Error::Storage(StorageError::ReadOnly))
        );
        assert!(matches!(ui.view().status, Status::Failed(_)));
        ui.refresh().unwrap();
        assert_eq!(names(&ui), ["Reisnotities", "Boodschappen"]);
    });
}

#[test]
fn a_compact_resize_keeps_the_selected_deleted_row_visible() {
    run(|| {
        use nieuw_os_materiaal::{Scale, Viewport};
        let host = seeded();
        ui!(host, EditMode::ReadWrite, ui);
        let mut input = Input(0);
        select_second_deleted_row_by_click(&mut ui, &mut input);
        ui.resize(Viewport::new(320, 240, Scale::Percent100, 1).unwrap())
            .unwrap();
        assert_eq!(ui.view().focus, Focus::DeletedItem(1));
        assert_eq!(ui.view().workspace.deleted_scroll(), 1);
        let l = Layout::for_screen(ui.view().viewport, Screen::Deleted);
        assert_eq!(l.deleted_rows(), 1);
        assert!(l.deleted_slot(0).y + 44 <= l.form_restore.y);
        assert!(l.form_restore.y + 44 <= l.form_cancel.y);
    });
}

#[test]
fn larger_text_keeps_the_selected_deleted_row_visible() {
    run(|| {
        use nieuw_os_materiaal::{Scale, Viewport};
        let host = seeded();
        ui!(host, EditMode::ReadWrite, ui);
        let mut input = Input(0);
        ui.resize(Viewport::new(640, 480, Scale::Percent100, 1).unwrap())
            .unwrap();
        select_second_deleted_row_by_click(&mut ui, &mut input);
        assert_eq!(ui.view().workspace.deleted_scroll(), 0);
        // The row is the target of the button, also when the button has the focus.
        input.press(&mut ui, PhysicalKey::Tab);
        assert_ne!(ui.view().focus, Focus::DeletedItem(1));
        ui.system_look(false, false, 200).unwrap();
        assert_eq!(ui.view().workspace.deleted_scroll(), 1);
        let row = node(&ui, SemanticId::DeletedItem(1)).unwrap().1;
        for button in [SemanticId::FormCancel, SemanticId::RestoreDeleted] {
            let button = node(&ui, button).unwrap().1;
            assert!(row.y + row.height <= button.y, "{row:?} {button:?}");
        }
    });
}

#[test]
fn up_and_down_move_the_choice_and_stop_at_the_ends() {
    run(|| {
        let host = seeded();
        ui!(host, EditMode::ReadWrite, ui);
        let mut input = Input(0);
        select_second_deleted_row_by_click(&mut ui, &mut input);
        for (key, at) in [
            (PhysicalKey::Down, 1),
            (PhysicalKey::Up, 0),
            (PhysicalKey::Up, 0),
            (PhysicalKey::Down, 1),
        ] {
            input.press(&mut ui, key);
            assert_eq!(ui.view().focus, Focus::DeletedItem(at));
            // A key that is held goes on, and letting it go is no step.
            let none = KeyboardModifiers::default();
            for action in [KeyAction::Repeat, KeyAction::Release] {
                input.key_with(&mut ui, key, action, none).unwrap();
                assert_eq!(ui.view().focus, Focus::DeletedItem(at));
            }
        }
    });
}

#[test]
fn closing_during_purge_forgets_the_target_and_cancels_confirmation() {
    run(|| {
        let host = seeded();
        ui!(host, EditMode::ReadWrite, ui);
        let mut input = Input(0);
        for _ in 0..4 {
            input.press(&mut ui, PhysicalKey::Tab);
        }
        input.press(&mut ui, PhysicalKey::Delete);
        input.alt_r(&mut ui);
        input.shift(&mut ui, PhysicalKey::Delete);
        assert_eq!(ui.view().screen, Screen::ConfirmPurge);
        ui.close_clean().unwrap();
        assert_eq!(ui.view().screen, Screen::Material);
        assert!(deleted_names(&ui).is_empty());
        assert!(node(&ui, SemanticId::FormConfirm).is_none());
        assert!(node(&ui, SemanticId::DeletedItem(0)).is_none());
    });
}

#[test]
fn a_closed_transport_cannot_keep_deleted_names_or_offer_restore() {
    run(|| {
        let host = seeded();
        ui!(host, EditMode::ReadWrite, ui);
        let mut input = Input(0);
        for _ in 0..4 {
            input.press(&mut ui, PhysicalKey::Tab);
        }
        input.press(&mut ui, PhysicalKey::Delete);
        input.alt_r(&mut ui);
        host.borrow_mut().wrong_reply = true;
        assert_eq!(
            input.key_with(
                &mut ui,
                PhysicalKey::Enter,
                KeyAction::Press,
                Default::default()
            ),
            Err(Error::Storage(StorageError::Protocol { cleanup: None }))
        );
        assert!(ui.document().is_closed());
        assert!(deleted_names(&ui).is_empty());
        assert!(names(&ui).is_empty());
        assert!(node(&ui, SemanticId::RestoreDeleted).is_none());
    });
}

#[test]
fn resizing_a_confirmation_keeps_the_target_visible_after_escape() {
    run(|| {
        use nieuw_os_materiaal::{Scale, Viewport};
        let host = seeded();
        ui!(host, EditMode::ReadWrite, ui);
        let mut input = Input(0);
        select_second_deleted_row_by_click(&mut ui, &mut input);
        input.shift(&mut ui, PhysicalKey::Delete);
        ui.resize(Viewport::new(320, 240, Scale::Percent100, 1).unwrap())
            .unwrap();
        assert_eq!(ui.view().focus, Focus::FormCancel);
        input.press(&mut ui, PhysicalKey::Escape);
        assert_eq!(ui.view().focus, Focus::DeletedItem(1));
        assert!(node(&ui, SemanticId::DeletedItem(1)).is_some());
        assert!(node(&ui, SemanticId::DeletedItem(0)).is_none());
    });
}

#[test]
fn read_only_deleted_entries_are_browsable_without_mutation_actions() {
    run(|| {
        let host = seeded();
        {
            ui!(host, EditMode::ReadWrite, ui);
            let mut input = Input(0);
            for _ in 0..4 {
                input.press(&mut ui, PhysicalKey::Tab);
            }
            input.press(&mut ui, PhysicalKey::Delete);
        }
        ui!(host, EditMode::ReadOnly, ui);
        let mut input = Input(0);
        input.alt_r(&mut ui);
        for id in [SemanticId::RestoreDeleted, SemanticId::FormConfirm] {
            assert!(!node(&ui, id).unwrap().2);
        }
        input.press(&mut ui, PhysicalKey::Enter);
        input.shift(&mut ui, PhysicalKey::Delete);
        assert_eq!(ui.view().screen, Screen::Deleted);
        assert_eq!(deleted_names(&ui), ["Reisnotities"]);
        input.press(&mut ui, PhysicalKey::Tab);
        assert_eq!(ui.view().focus, Focus::FormCancel);
    });
}

#[test]
fn a_committed_restore_with_failed_reload_does_not_offer_another_restore() {
    run(|| {
        let host = seeded();
        ui!(host, EditMode::ReadWrite, ui);
        let mut input = Input(0);
        for _ in 0..4 {
            input.press(&mut ui, PhysicalKey::Tab);
        }
        input.press(&mut ui, PhysicalKey::Delete);
        input.alt_r(&mut ui);
        host.borrow_mut().disk.fail_reads = true;
        input.press(&mut ui, PhysicalKey::Enter);
        assert!(matches!(
            ui.view().status,
            Status::RestoreRefreshFailed { .. }
        ));
        assert_eq!(ui.view().screen, Screen::Material);
        assert!(deleted_names(&ui).is_empty());
        host.borrow_mut().disk.fail_reads = false;
        ui.refresh().unwrap();
        assert_eq!(names(&ui), ["Reisnotities", "Boodschappen"]);
    });
}

#[test]
fn a_confirmed_purge_with_failed_refresh_removes_the_stale_action() {
    run(|| {
        let host = seeded();
        ui!(host, EditMode::ReadWrite, ui);
        let mut input = Input(0);
        for _ in 0..4 {
            input.press(&mut ui, PhysicalKey::Tab);
        }
        input.press(&mut ui, PhysicalKey::Delete);
        input.alt_r(&mut ui);
        input.shift(&mut ui, PhysicalKey::Delete);
        input.press(&mut ui, PhysicalKey::Tab);
        host.borrow_mut().deny_domain_stat = true;
        input.press(&mut ui, PhysicalKey::Enter);
        assert_eq!(ui.view().status, Status::PurgeRefreshFailed);
        assert_eq!(ui.view().screen, Screen::Material);
        assert!(deleted_names(&ui).is_empty());
        assert!(node(&ui, SemanticId::RestoreDeleted).is_none());
        let host = host.borrow();
        assert_eq!(host.service.table().entries[0].history_count, 0);
        assert_eq!(
            host.requests
                .iter()
                .filter(|h| h.operation == volume_core::wire::PURGE)
                .count(),
            1
        );
    });
}

#[test]
fn new_draft_can_be_saved_but_not_deleted_until_committed() {
    run(|| {
        let host = seeded();
        ui!(host, EditMode::ReadWrite, ui);
        let mut input = Input(0);
        ui.create().unwrap();
        input.press(&mut ui, PhysicalKey::Menu);
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
        let enabled = |id| {
            nodes[..count]
                .iter()
                .find(|node| node.id == id)
                .unwrap()
                .actions
                .activate
        };
        assert!(enabled(SemanticId::Save));
        assert!(!enabled(SemanticId::DeleteDocument));
        assert_eq!(
            ui.activate_semantic(SemanticId::DeleteDocument, ui.view().generation),
            Err(Error::InvalidInput)
        );
        input.shift(&mut ui, PhysicalKey::Tab);
        input.shift(&mut ui, PhysicalKey::Tab);
        assert_eq!(ui.view().document_menu.unwrap().selected, 2);
        input.press(&mut ui, PhysicalKey::Enter);
        assert!((0..10_000).any(|_| ui.advance_save().unwrap()));
        input.press(&mut ui, PhysicalKey::Menu);
        ui.activate_semantic(SemanticId::DeleteDocument, ui.view().generation)
            .unwrap();
        assert_eq!(ui.view().status, Status::Deleted);
    });
}

#[test]
fn compact_pointer_pages_both_ways_and_restores_only_the_selected_row() {
    use nieuw_os_materiaal::{Scale, Viewport};
    run(|| {
        for scale in [Scale::Percent100, Scale::Percent200] {
            let host = seeded();
            ui!(host, EditMode::ReadWrite, ui);
            let mut input = Input(0);
            select_second_deleted_row_by_click(&mut ui, &mut input);
            let s = scale.factor();
            ui.resize(Viewport::new(320 * s, 240 * s, scale, 1).unwrap())
                .unwrap();
            let requests = host.borrow().requests.len();
            for (id, index) in [(SemanticId::PreviousPage, 0), (SemanticId::NextPage, 1)] {
                let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
                let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
                let arrow = nodes[..count]
                    .iter()
                    .find(|n| n.id == id)
                    .expect("paging button");
                assert!(arrow.enabled && arrow.actions.activate);
                // `.btn` icon squares (36), like the list pagers.
                assert_eq!((arrow.bounds.width, arrow.bounds.height), (36 * s, 36 * s));
                let bounds = arrow.bounds;
                input.click(&mut ui, bounds);
                assert_eq!(ui.view().focus, Focus::DeletedItem(index));
                assert_eq!(ui.view().workspace.deleted_scroll(), index);
                assert_eq!(host.borrow().requests.len(), requests);
                assert_eq!(ui.view().workspace.deleted().len(), 2);
            }
            let layout = Frame::new(ui.view()).layout();
            input.click(&mut ui, layout.form_restore.physical(scale));
            assert_eq!(names(&ui), ["Boodschappen"]);
            input.alt_r(&mut ui);
            assert_eq!(deleted_names(&ui), ["Reisnotities"]);
        }
    });
}

#[test]
fn refused_row_delete_preserves_the_previous_clean_editor_after_return() {
    run(|| {
        let host = seeded();
        ui!(host, EditMode::ReadWrite, ui);
        let mut input = Input(0);
        ui.open(1).unwrap();
        ui.insert("Mijn ").unwrap();
        ui.request_back().unwrap();
        assert_eq!(ui.view().screen, Screen::ConfirmClose);
        input.press(&mut ui, PhysicalKey::Escape);
        assert!(ui.document().is_dirty());
        assert_eq!(ui.view().contents, Some("Mijn Brood, kaas."));
        ui.save().unwrap();
        assert!((0..10_000).any(|_| ui.advance_save().unwrap()));
        ui.request_back().unwrap();
        assert_eq!(ui.view().screen, Screen::Material);
        let saved = ui.document().draft().unwrap();
        assert_eq!(saved.object, 1);
        assert_eq!(saved.contents, b"Mijn Brood, kaas.");
        for _ in 0..4 {
            input.press(&mut ui, PhysicalKey::Tab);
        }
        assert_eq!(ui.view().focus, Focus::Object(0));
        host.borrow_mut()
            .seed_named(0, b"Reisnotities", b"Ander werk.");
        let conflict = Error::Storage(StorageError::Conflict);
        assert_eq!(
            input.key_with(
                &mut ui,
                PhysicalKey::Delete,
                KeyAction::Press,
                Default::default()
            ),
            Err(conflict)
        );
        assert_eq!(ui.view().status, Status::Failed(conflict));
        let saved = ui.document().draft().unwrap();
        assert_eq!(saved.object, 1);
        assert_eq!(saved.contents, b"Mijn Brood, kaas.");
        assert_eq!(host.borrow_mut().bytes(1), b"Mijn Brood, kaas.");
    });
}

#[test]
fn seven_deleted_rows_page_by_three_with_one_row_on_the_last_page() {
    use nieuw_os_materiaal::{Scale, Viewport};
    run(|| {
        for scale in [Scale::Percent100, Scale::Percent200] {
            let host = Host::new();
            for id in 0..7 {
                host.borrow_mut()
                    .seed_named(id, format!("Card {id}").as_bytes(), b"text");
            }
            ui!(host, EditMode::ReadWrite, ui);
            let mut input = Input(0);
            for _ in 0..4 {
                input.press(&mut ui, PhysicalKey::Tab);
            }
            for _ in 0..7 {
                input.press(&mut ui, PhysicalKey::Delete);
            }
            input.alt_r(&mut ui);
            let s = scale.factor();
            let viewport = Viewport::new(800 * s, 416 * s, scale, 1).unwrap();
            assert_eq!(
                Layout::for_screen(viewport, Screen::Deleted).deleted_rows(),
                3
            );
            ui.resize(viewport).unwrap();
            let requests = host.borrow().requests.len();
            for (id, index) in [
                (SemanticId::NextPage, 3),
                (SemanticId::NextPage, 6),
                (SemanticId::PreviousPage, 3),
                (SemanticId::PreviousPage, 0),
            ] {
                let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
                let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
                let node = nodes[..count].iter().find(|n| n.id == id).unwrap();
                assert!(node.enabled && node.actions.activate);
                let bounds = node.bounds;
                input.click(&mut ui, bounds);
                assert_eq!(ui.view().focus, Focus::DeletedItem(index));
                assert_eq!(ui.view().workspace.deleted_scroll(), index);
                if index == 6 {
                    let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
                    let shown = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
                    let visible: Vec<_> = nodes[..shown]
                        .iter()
                        .filter_map(|n| match n.id {
                            SemanticId::DeletedItem(row) => Some(row),
                            _ => None,
                        })
                        .collect();
                    assert_eq!(visible, [6]);
                }
                assert_eq!(ui.view().workspace.deleted().len(), 7);
                assert_eq!(host.borrow().requests.len(), requests);
            }
        }
    });
}

#[test]
fn committed_row_deletion_with_failed_refresh_leaves_no_stale_focus() {
    run(|| {
        let host = seeded();
        ui!(host, EditMode::ReadWrite, ui);
        let mut input = Input(0);
        for _ in 0..5 {
            input.press(&mut ui, PhysicalKey::Tab);
        }
        assert_eq!(ui.view().focus, Focus::Object(1));
        host.borrow_mut().deny_list = true;
        assert!(input
            .key_with(
                &mut ui,
                PhysicalKey::Delete,
                KeyAction::Press,
                Default::default()
            )
            .is_err());
        assert_eq!(ui.view().focus, Focus::Refresh);
        assert!(names(&ui).is_empty());
        assert!(matches!(ui.view().status, Status::Failed(_)));
        assert_eq!(
            host.borrow()
                .requests
                .iter()
                .filter(|h| h.operation == volume_core::wire::DELETE)
                .count(),
            1
        );
    });
}

#[test]
fn editor_delete_with_failed_relist_discards_actions_and_cached_names() {
    run(|| {
        let host = seeded();
        for object in 2..5 {
            host.borrow_mut().seed(object, b"Initial");
        }
        ui!(host, EditMode::ReadWrite, ui);
        let mut input = Input(0);
        ui.open(1).unwrap();
        input.press(&mut ui, PhysicalKey::Menu);
        host.borrow_mut().write_between_list_pages = Some(5);
        assert_eq!(
            ui.activate_semantic(SemanticId::DeleteDocument, ui.view().generation),
            Err(Error::Storage(StorageError::Conflict))
        );
        assert_eq!(ui.view().screen, Screen::Material);
        assert!(matches!(ui.view().status, Status::Failed(_)));
        assert!(!ui.view().list_loaded);
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
        assert!(!nodes[..count]
            .iter()
            .any(|node| matches!(node.id, SemanticId::Object(_))));
        assert!(names(&ui).is_empty());
        ui.set_search_query("").unwrap();
        assert!(names(&ui).is_empty());
        ui.refresh().unwrap();
        assert_eq!(names(&ui).len(), 5);
        assert!(!names(&ui).iter().any(|name| name == "Boodschappen"));
    });
}

#[test]
fn restore_relist_conflict_clears_all_cached_rows() {
    run(|| {
        let host = seeded();
        for object in 2..5 {
            host.borrow_mut().seed(object, b"Initial");
        }
        ui!(host, EditMode::ReadWrite, ui);
        let mut input = Input(0);
        ui.open(1).unwrap();
        input.press(&mut ui, PhysicalKey::Menu);
        ui.activate_semantic(SemanticId::DeleteDocument, ui.view().generation)
            .unwrap();
        input.alt_r(&mut ui);
        assert_eq!(deleted_names(&ui), ["Boodschappen"]);
        host.borrow_mut().write_between_list_pages = Some(5);
        assert_eq!(
            ui.activate_semantic(SemanticId::RestoreDeleted, ui.view().generation),
            Err(Error::Storage(StorageError::Conflict))
        );
        assert_eq!(ui.view().screen, Screen::Material);
        assert!(!ui.view().list_loaded);
        assert!(names(&ui).is_empty());
        assert!(deleted_names(&ui).is_empty());
        ui.set_search_query("").unwrap();
        assert!(names(&ui).is_empty());
        ui.refresh().unwrap();
        assert_eq!(names(&ui).len(), 6);
        assert!(names(&ui).iter().any(|name| name == "Boodschappen"));
        assert_eq!(
            host.borrow()
                .requests
                .iter()
                .filter(|h| h.operation == volume_core::wire::RESTORE)
                .count(),
            1
        );
    });
}

#[test]
fn tab_cancels_the_pressed_footer_action_before_changing_rows() {
    run(|| {
        for purge in [false, true] {
            let host = seeded();
            ui!(host, EditMode::ReadWrite, ui);
            let mut input = Input(0);
            let layout = select_second_deleted_row_by_click(&mut ui, &mut input);
            input.click(&mut ui, layout.deleted_slot(0));
            let target = if purge {
                layout.form_confirm
            } else {
                layout.form_restore
            };
            input.button(&mut ui, target, 1);
            if purge {
                input.shift(&mut ui, PhysicalKey::Tab);
            }
            input.shift(&mut ui, PhysicalKey::Tab);
            assert_eq!(ui.view().focus, Focus::DeletedItem(1));
            input.button(&mut ui, target, 0);
            assert_eq!(ui.view().screen, Screen::Deleted);
            assert_eq!(deleted_names(&ui), ["Reisnotities", "Boodschappen"]);
        }
    });
}

#[test]
fn resize_preserves_enabled_page_focus_until_both_rows_fit() {
    use nieuw_os_materiaal::{Scale, Viewport};
    run(|| {
        for scale in [Scale::Percent100, Scale::Percent200] {
            let host = seeded();
            ui!(host, EditMode::ReadWrite, ui);
            let mut input = Input(0);
            select_second_deleted_row_by_click(&mut ui, &mut input);
            let s = scale.factor();
            let requests = host.borrow().requests.len();
            for (page, row) in [(Focus::Previous, 0), (Focus::Next, 1)] {
                ui.resize(Viewport::new(320 * s, 240 * s, scale, 1).unwrap())
                    .unwrap();
                let layout = Frame::new(ui.view()).layout();
                // Back keeps the footer after two 36 px pagers and their 8 px gaps.
                assert_eq!(layout.form_cancel.width, 184);
                if page == Focus::Previous {
                    for _ in 0..3 {
                        input.press(&mut ui, PhysicalKey::Tab);
                    }
                } else {
                    // Reverse traversal keeps the first row selected, past the
                    // button beside the title and Back.
                    input.shift(&mut ui, PhysicalKey::Tab);
                    input.shift(&mut ui, PhysicalKey::Tab);
                    input.shift(&mut ui, PhysicalKey::Tab);
                }
                assert_eq!(ui.view().focus, page);
                ui.resize(Viewport::new(321 * s, 241 * s, scale, 1).unwrap())
                    .unwrap();
                assert_eq!(ui.view().focus, page);
                input.press(&mut ui, PhysicalKey::Enter);
                assert_eq!(ui.view().focus, Focus::DeletedItem(row));
            }
            for _ in 0..3 {
                input.press(&mut ui, PhysicalKey::Tab);
            }
            assert_eq!(ui.view().focus, Focus::Previous);
            ui.resize(Viewport::new(640 * s, 416 * s, scale, 1).unwrap())
                .unwrap();
            assert_eq!(ui.view().focus, Focus::DeletedItem(1));
            assert_eq!(host.borrow().requests.len(), requests);
        }
    });
}

/// Three rows in Recently deleted, and the question about all of them.
fn asked(host: &std::rc::Rc<std::cell::RefCell<Host>>, ui: &mut Controller<'_, Port>) -> Input {
    for object in 0..3 {
        host.borrow_mut().delete(object);
    }
    let mut input = Input(0);
    input.alt_r(ui);
    assert_eq!(deleted_names(ui).len(), 3);
    // One step before the first row, where the focus starts.
    input.shift(ui, PhysicalKey::Tab);
    assert_eq!(ui.view().focus, Focus::PurgeAll);
    input.press(ui, PhysicalKey::Enter);
    assert_eq!(ui.view().screen, Screen::ConfirmPurge);
    assert_eq!(ui.view().focus, Focus::FormCancel);
    input
}
fn three() -> std::rc::Rc<std::cell::RefCell<Host>> {
    let host = Host::new();
    for (object, name) in [(0, "Een"), (1, "Twee"), (2, "Drie"), (3, "Vier")] {
        host.borrow_mut()
            .seed_named(object, name.as_bytes(), b"tekst");
    }
    host
}
fn purges(host: &std::rc::Rc<std::cell::RefCell<Host>>) -> usize {
    let host = host.borrow();
    host.requests
        .iter()
        .filter(|h| h.operation == volume_core::wire::PURGE)
        .count()
}

#[test]
fn everything_goes_after_one_question_that_names_the_number() {
    run(|| {
        let host = three();
        ui!(host, EditMode::ReadWrite, ui);
        let mut input = asked(&host, &mut ui);
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
        let value = |id| nodes[..count].iter().find(|n| n.id == id).unwrap().value;
        assert_eq!(value(SemanticId::Heading), Some(UI.fs_purge_all_warning()));
        let files = format!("{} 3", UI.fs_purge_count());
        assert_eq!(value(SemanticId::FormConfirm), Some(files.as_str()));

        // Cancel keeps all of them, and a question about one row names that row.
        input.press(&mut ui, PhysicalKey::Enter);
        assert_eq!(ui.view().screen, Screen::Deleted);
        assert_eq!((deleted_names(&ui).len(), purges(&host)), (3, 0));
        input.shift(&mut ui, PhysicalKey::Delete);
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
        let one = nodes[..count]
            .iter()
            .find(|n| n.id == SemanticId::FormConfirm);
        assert_eq!(one.unwrap().value, Some("#0 · Een"));
        input.press(&mut ui, PhysicalKey::Escape);

        // The pointer reaches the same question and the same answer.
        let layout = Frame::new(ui.view()).layout();
        input.click(&mut ui, layout.purge_all);
        assert_eq!(ui.view().screen, Screen::ConfirmPurge);
        let layout = Frame::new(ui.view()).layout();
        input.click(&mut ui, layout.form_confirm);
        assert_eq!(ui.view().screen, Screen::Deleted);
        assert_eq!(ui.view().status, Status::Purged);
        assert_eq!((deleted_names(&ui).len(), purges(&host)), (0, 3));
        // The button has nothing left to do, and the other file is there.
        let (_, _, enabled) = node(&ui, SemanticId::PurgeAll).unwrap();
        assert!(!enabled);
        assert_eq!(host.borrow_mut().bytes(3), b"tekst");
    });
}

#[test]
fn a_failure_halfway_stops_and_lists_what_is_left() {
    run(|| {
        use volume_core::{wire, Status as V};
        for unreadable in [false, true] {
            let host = three();
            ui!(host, EditMode::ReadWrite, ui);
            let mut input = asked(&host, &mut ui);
            host.borrow_mut().refuse.push((wire::PURGE, 1, V::Io));
            if unreadable {
                // Reading the list again fails as well.
                host.borrow_mut().refuse.push((wire::DOMAIN_STAT, 0, V::Io));
            }
            input.press(&mut ui, PhysicalKey::Tab);
            assert!(input
                .key_with(
                    &mut ui,
                    PhysicalKey::Enter,
                    KeyAction::Press,
                    KeyboardModifiers::default()
                )
                .is_err());
            assert_eq!(ui.view().screen, Screen::Deleted);
            assert!(matches!(ui.view().status, Status::Failed(_)));
            assert_eq!(purges(&host), 2, "nothing after the failure is tried");
            assert_eq!(deleted_names(&ui), ["Twee", "Drie"]);
            assert_eq!(ui.view().focus, Focus::DeletedItem(0));
        }
    });
}

#[test]
fn only_what_the_person_saw_goes() {
    run(|| {
        // Another file is deleted while the question is open: it stays.
        let host = three();
        ui!(host, EditMode::ReadWrite, ui);
        let mut input = asked(&host, &mut ui);
        host.borrow_mut().delete(3);
        input.press(&mut ui, PhysicalKey::Tab);
        input.press(&mut ui, PhysicalKey::Enter);
        assert_eq!(deleted_names(&ui), ["Vier"]);

        // A listed file is in use again: it stays, and so does the rest.
        let host = three();
        ui!(host, EditMode::ReadWrite, ui);
        let mut input = asked(&host, &mut ui);
        host.borrow_mut().seed_named(1, b"Twee", b"nieuwe tekst");
        input.press(&mut ui, PhysicalKey::Tab);
        assert!(input
            .key_with(
                &mut ui,
                PhysicalKey::Enter,
                KeyAction::Press,
                KeyboardModifiers::default()
            )
            .is_err());
        assert_eq!(
            ui.view().status,
            Status::Failed(Error::Storage(StorageError::Conflict))
        );
        assert_eq!(deleted_names(&ui), ["Drie"]);
        assert_eq!(host.borrow_mut().bytes(1), b"nieuwe tekst");
    });
}

/// Every text of the question and of the button is whole in the smallest window.
#[test]
fn the_question_about_all_files_fits_the_smallest_window() {
    use nieuw_os_graphics::probe;
    use nieuw_os_materiaal::{Scale, Viewport};
    run(|| {
        for scale in [Scale::Percent100, Scale::Percent200] {
            let host = three();
            ui!(host, EditMode::ReadWrite, ui);
            let s = scale.factor();
            ui.resize(Viewport::new(320 * s, 240 * s, scale, 1).unwrap())
                .unwrap();
            let texts = |ui: &Controller<'_, Port>| {
                let mut tile = [0; nieuw_os_materiaal::TILE_PIXELS];
                let frame = Frame::new(ui.view());
                let drawn = probe::record(|| {
                    for rect in frame.tiles() {
                        frame.render_tile(rect.x, rect.y, &mut tile).unwrap();
                    }
                });
                assert!(drawn.iter().all(|t| t.lost == 0), "{scale:?}");
                let mut all: Vec<_> = drawn.into_iter().map(|t| t.text).collect();
                all.dedup();
                all.join(" ")
            };
            let mut input = asked(&host, &mut ui);
            let question = texts(&ui);
            assert!(question.contains(&format!("{} 3", UI.fs_purge_count())));
            for word in UI.fs_purge_all_warning().split(' ') {
                assert!(question.contains(word), "{word} in {question}");
            }
            // The warning ends above the buttons.
            let layout = Frame::new(ui.view()).layout();
            let font = nieuw_os_graphics::Font::new(
                nieuw_os_graphics::Size::Body,
                nieuw_os_graphics::Weight::Regular,
                scale == Scale::Percent200,
            );
            let width = font.measure(UI.fs_purge_all_warning()) / s;
            assert!(width < 2 * layout.form_input.width - 60, "{width}");
            input.press(&mut ui, PhysicalKey::Escape);
            let list = texts(&ui);
            assert!(list.contains(UI.fs_purge_all()), "{list}");
            assert!(list.contains(UI.fs_recent()) || list.contains(UI.fs_recent_short()));
        }
    });
}

#[test]
fn a_reader_cannot_empty_the_list() {
    run(|| {
        let host = three();
        host.borrow_mut().delete(0);
        ui!(host, EditMode::ReadOnly, ui);
        Input(0).alt_r(&mut ui);
        assert_eq!(ui.view().screen, Screen::Deleted);
        let button = node(&ui, SemanticId::PurgeAll);
        assert!(button.is_none_or(|(_, _, enabled)| !enabled));
        let generation = ui.view().generation;
        assert!(ui
            .activate_semantic(SemanticId::PurgeAll, generation)
            .is_err());
        let button = Frame::new(ui.view()).layout().purge_all;
        Input(100).click(&mut ui, button);
        assert_eq!((ui.view().screen, purges(&host)), (Screen::Deleted, 0));
    });
}

#[test]
fn the_number_counts_the_rows_of_every_page() {
    use nieuw_os_materiaal::{Scale, Viewport};
    run(|| {
        let host = Host::new();
        for object in 0..7 {
            host.borrow_mut().seed(object, b"tekst");
        }
        ui!(host, EditMode::ReadWrite, ui);
        ui.resize(Viewport::new(320, 240, Scale::Percent100, 1).unwrap())
            .unwrap();
        for object in 0..5 {
            host.borrow_mut().delete(object);
        }
        let mut input = Input(0);
        input.alt_r(&mut ui);
        // One row fits; the others are on later pages.
        assert!(node(&ui, SemanticId::DeletedItem(0)).is_some());
        assert!(node(&ui, SemanticId::DeletedItem(1)).is_none());
        let button = Frame::new(ui.view()).layout().purge_all;
        input.click(&mut ui, button);
        // The question keeps its number, and this file is not part of it.
        host.borrow_mut().delete(5);
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
        let asked = nodes[..count]
            .iter()
            .find(|n| n.id == SemanticId::FormConfirm);
        let files = format!("{} 5", UI.fs_purge_count());
        assert_eq!(asked.unwrap().value, Some(files.as_str()));
        input.press(&mut ui, PhysicalKey::Tab);
        input.press(&mut ui, PhysicalKey::Enter);
        assert_eq!(purges(&host), 5);
        let left = ui.view().workspace.deleted();
        assert_eq!(left.iter().map(|e| e.object).collect::<Vec<_>>(), [5]);
        assert_eq!(host.borrow_mut().bytes(6), b"tekst");
    });
}

#[test]
fn interactive_library_changes_show_saving_before_touching_storage() {
    run(|| {
        let host = seeded();
        ui!(host, EditMode::ReadWrite, ui);
        let mut input = Input(0);
        for _ in 0..4 {
            input.press(&mut ui, PhysicalKey::Tab);
        }
        let wait = |ui: &mut Controller<'_, Port>, input: &mut Input, key| {
            ui.defer_library_changes(true);
            input.press(ui, key);
            ui.defer_library_changes(false);
            assert!(ui.library_change_pending());
            assert_eq!(node(ui, SemanticId::Status).unwrap().0, UI.fs_saving());
            let view = ui.view();
            assert!(ui.presented(view.generation, view.viewport.epoch()));
        };
        wait(&mut ui, &mut input, PhysicalKey::Delete);
        assert_eq!(names(&ui), ["Reisnotities", "Boodschappen"]);
        ui.finish_library_change().unwrap();
        assert_eq!(names(&ui), ["Boodschappen"]);
        input.alt_r(&mut ui);
        let l = Layout::for_screen(ui.view().viewport, Screen::Deleted);
        ui.defer_library_changes(true);
        input.click(&mut ui, l.form_restore);
        ui.defer_library_changes(false);
        assert_eq!(node(&ui, SemanticId::Status).unwrap().0, UI.fs_saving());
        assert_eq!(deleted_names(&ui), ["Reisnotities"]);
        ui.finish_library_change().unwrap();
        assert_eq!(names(&ui).len(), 2);
        assert!(!ui.library_change_pending());
    });
}

#[test]
fn queued_delete_never_follows_a_refreshed_row() {
    run(|| {
        let host = seeded();
        ui!(host, EditMode::ReadWrite, ui);
        let mut input = Input(0);
        for _ in 0..4 {
            input.press(&mut ui, PhysicalKey::Tab);
        }
        ui.defer_library_changes(true);
        input.press(&mut ui, PhysicalKey::Delete);
        ui.defer_library_changes(false);
        ui.refresh().unwrap();
        assert_eq!(ui.finish_library_change(), Err(Error::StaleInput));
        assert_eq!(ui.finish_library_change(), Err(Error::InvalidInput));
        assert_eq!(names(&ui), ["Reisnotities", "Boodschappen"]);
    });
}
