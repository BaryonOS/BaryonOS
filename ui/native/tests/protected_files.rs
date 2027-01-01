//! Protected files in Files: the same editor and the same keys as documents,
//! with another owner of the bytes.
#[allow(dead_code)]
mod common;
use byuf_client::wire::{outcome, Status as Refusal};
use common::{projects::client, *};
use nieuw_os_document_session::{
    volume::{Buffers, Error as StorageError},
    EditMode,
};
use nieuw_os_graphics::text::labels::UI;
use nieuw_os_input_core::Event;
use nieuw_os_materiaal::{
    controller::{Controller, Error, Focus, InputEnvelope, Screen, Status},
    render::{Frame, Layout, SemanticId, SemanticNode, MAX_SEMANTIC_NODES},
    Rect, Scale, Viewport,
};
use std::{cell::RefCell, rc::Rc};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};
use volume_core::{
    question::{Kind, Message, OTHER, REFUSED},
    wire,
};

const PROTECTED: usize = volume_core::COLLECTIONS + 2;
type Ui<'a> = Controller<'a, Port>;

/// Files with one document, one protected file and the protected list shown.
fn shown(test: impl FnOnce(&mut Ui, &Rc<RefCell<Host>>) + Send + 'static) {
    with(true, |ui, host| {
        ui.activate_semantic(SemanticId::CollectionFilter, ui.view().generation)
            .unwrap();
        ui.choose_filter(PROTECTED).unwrap();
        test(ui, host);
    });
}
fn with(attach: bool, test: impl FnOnce(&mut Ui, &Rc<RefCell<Host>>) + Send + 'static) {
    let body = move || {
        let host = Host::new();
        host.borrow_mut().seed_named(0, b"Journey", b"plain");
        host.borrow_mut()
            .projects
            .add(24, "Orchard.byuf", b"secret");
        let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
        let mut ui = controller(
            &host,
            EditMode::ReadWrite,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        if attach {
            ui.attach_projects(client(Port(host.clone())));
        }
        ui.refresh().unwrap();
        test(&mut ui, &host);
    };
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(body)
        .unwrap()
        .join()
        .unwrap();
}
fn names(ui: &Ui) -> Vec<String> {
    let name = |e: &wire::ListEntry| String::from_utf8(e.name[..e.name_length].to_vec()).unwrap();
    ui.view().objects.iter().map(name).collect()
}
fn act(ui: &mut Ui, id: SemanticId) {
    let generation = ui.view().generation;
    ui.activate_semantic(id, generation).unwrap();
}
fn label(ui: &Ui, id: SemanticId) -> Option<String> {
    let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
    let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
    let node = nodes[..count].iter().find(|n| n.id == id)?;
    Some(node.label.to_owned())
}
fn finish(ui: &mut Ui) {
    assert!((0..100).any(|_| ui.advance_save().unwrap()));
}
fn text(host: &Rc<RefCell<Host>>, object: u64) -> String {
    String::from_utf8(host.borrow().projects.stored[&object].text.clone()).unwrap()
}
/// The user answers the question of the system.
fn answer(host: &Rc<RefCell<Host>>, outcome: u8) {
    let question = &mut host.borrow_mut().projects.question;
    question.as_mut().unwrap().1 = outcome;
}
/// No request for the volume wrote anything since `from` or named a project.
fn no_document_writes(host: &Rc<RefCell<Host>>, from: usize) {
    for h in &host.borrow().requests[from..] {
        // Or the places for unsaved text, which has no protected file in it.
        assert!(
            h.object < 24 || volume_core::KEPT.contains(&h.object),
            "{h:?}"
        );
        assert!(
            matches!(
                h.operation,
                wire::STAT
                    | wire::LIST
                    | wire::READ
                    | wire::DOMAIN_STAT
                    | wire::VERSION_STAT
                    | wire::COLLECTION_STAT
                    | wire::SPACE
            ),
            "{h:?}"
        );
    }
}

#[test]
fn every_way_to_save_goes_to_the_project_service_only() {
    let control_s = |ui: &mut Ui| {
        let event = Event::Key(KeyboardEvent {
            key: PhysicalKey::S,
            action: KeyAction::Press,
            modifiers: KeyboardModifiers {
                left_control: true,
                ..Default::default()
            },
        });
        ui.deliver(InputEnvelope {
            epoch: INPUT_EPOCH,
            sequence: 1,
            generation: 1,
            event,
        })
        .unwrap();
    };
    type Way = (&'static str, fn(&mut Ui));
    let ways: [Way; 5] = [
        ("button", |ui| act(ui, SemanticId::Save)),
        ("keys", control_s),
        ("menu", |ui| {
            act(ui, SemanticId::DocumentMenu);
            act(ui, SemanticId::Save);
        }),
        ("back", |ui| {
            ui.request_back().unwrap();
            act(ui, SemanticId::SaveAndBack);
        }),
        ("close", |ui| {
            ui.request_app_close().unwrap();
            act(ui, SemanticId::SaveAndBack);
        }),
    ];
    for (name, way) in ways {
        shown(move |ui, host| {
            assert_eq!(names(ui), ["Orchard.byuf"]);
            act(ui, SemanticId::Object(24));
            assert_eq!(ui.view().contents, Some("secret"));
            let from = host.borrow().requests.len();
            ui.insert("more ").unwrap();
            way(ui);
            finish(ui);
            assert_eq!(text(host, 24), "more secret", "{name}");
            assert_eq!(ui.view().status, Status::Saved { revision: 2 }, "{name}");
            assert_eq!(ui.app_close_ready(), name == "close");
            no_document_writes(host, from);
        });
    }
}

#[test]
fn a_new_protected_file_is_made_renamed_and_deleted() {
    shown(|ui, host| {
        act(ui, SemanticId::NewDocument);
        assert_eq!(ui.view().screen, Screen::Editor);
        ui.insert("private").unwrap();
        act(ui, SemanticId::Rename);
        ui.set_form_value("Pears").unwrap();
        ui.confirm_form().unwrap();
        assert_eq!(ui.view().title, b"Pears.byuf");
        act(ui, SemanticId::Save);
        finish(ui);
        // Undoing the name is one more change, and it is stored as well.
        ui.begin_rename().unwrap();
        // The limit counts bytes: ten of the second sign take thirty.
        for long in ["x".repeat(28), "\u{20ac}".repeat(10)] {
            ui.set_form_value(&long).unwrap();
            assert_eq!(
                ui.confirm_form(),
                Err(Error::Storage(StorageError::NameTooLong))
            );
            assert_eq!(
                label(ui, SemanticId::Status).unwrap(),
                UI.fs_name_too_long()
            );
        }
        ui.set_form_value("Plums").unwrap();
        ui.confirm_form().unwrap();
        ui.save().unwrap();
        finish(ui);
        ui.request_back().unwrap();
        assert_eq!(names(ui), ["Orchard.byuf", "Plums.byuf"]);
        assert_eq!(text(host, 25), "private");

        act(ui, SemanticId::Object(25));
        act(ui, SemanticId::DocumentMenu);
        act(ui, SemanticId::DeleteDocument);
        assert_eq!(names(ui), ["Orchard.byuf"]);
        ui.open_deleted().unwrap();
        assert_eq!(ui.view().workspace.deleted().len(), 1);
        act(ui, SemanticId::RestoreDeleted);
        assert_eq!(names(ui), ["Orchard.byuf", "Plums.byuf"]);
        act(ui, SemanticId::Object(25));
        assert_eq!(ui.view().contents, Some("private"));
        ui.request_back().unwrap();

        // The documents have their own list and their own trash.
        ui.activate_semantic(SemanticId::CollectionFilter, ui.view().generation)
            .unwrap();
        ui.choose_filter(0).unwrap();
        assert_eq!(names(ui), ["Journey"]);
        ui.open_deleted().unwrap();
        assert!(ui.view().workspace.deleted().is_empty());
        no_document_writes(host, 0);
    });
}

#[test]
fn a_service_that_ended_leaves_the_documents_usable() {
    shown(|ui, host| {
        act(ui, SemanticId::Object(24));
        ui.insert("more ").unwrap();
        host.borrow_mut().projects.ended = true;
        assert!(ui.save().is_err() || (0..100).any(|_| ui.advance_save().is_err()));
        let gone = Error::Storage(StorageError::ProjectsUnavailable);
        assert_eq!(ui.view().status, Status::Failed(gone));
        assert_eq!(ui.view().contents, Some("more secret"));
        // Leaving asks first. Then the list says what is wrong, without rows.
        ui.request_back().unwrap();
        assert_eq!(ui.view().screen, Screen::ConfirmClose);
        assert_eq!(
            ui.activate_semantic(SemanticId::Discard, ui.view().generation),
            Err(gone)
        );
        assert_eq!(ui.view().screen, Screen::Material);
        assert!(names(ui).is_empty() && !ui.view().list_loaded);
        assert_eq!(
            label(ui, SemanticId::Status).unwrap(),
            UI.fs_protected_unavailable()
        );

        act(ui, SemanticId::CollectionFilter);
        ui.choose_filter(0).unwrap();
        assert_eq!(names(ui), ["Journey"]);
        act(ui, SemanticId::Object(0));
        ui.insert("still ").unwrap();
        ui.save().unwrap();
        finish(ui);
        assert_eq!(ui.view().contents, Some("still plain"));
    });
}

#[test]
fn a_service_that_answers_again_takes_its_message_away() {
    shown(|ui, host| {
        host.borrow_mut().projects.refuse = Some(Refusal::Unavailable);
        let gone = Error::Storage(StorageError::ProjectsUnavailable);
        assert_eq!(ui.refresh(), Err(gone));
        assert_eq!(ui.view().status, Status::Failed(gone));
        host.borrow_mut().projects.refuse = None;
        ui.refresh().unwrap();
        assert!(!names(ui).is_empty());
        assert!(!matches!(ui.view().status, Status::Failed(_)));
    });
}

#[test]
fn a_failing_list_shows_no_rows_of_the_documents() {
    with(true, |ui, host| {
        assert_eq!(names(ui), ["Journey"]);
        host.borrow_mut().projects.ended = true;
        act(ui, SemanticId::CollectionFilter);
        assert!(ui.choose_filter(PROTECTED).is_err());
        assert!(names(ui).is_empty());
        ui.set_search_query("Jour").unwrap();
        assert!(names(ui).is_empty());
    });
}

#[test]
fn without_a_service_there_is_no_choice_of_protected_files() {
    with(false, |ui, _| {
        act(ui, SemanticId::CollectionFilter);
        assert_eq!(label(ui, SemanticId::FilterSlot(PROTECTED)), None);
        assert_eq!(ui.choose_filter(PROTECTED), Err(Error::InvalidInput));
    });
    with(true, |ui, _| {
        act(ui, SemanticId::CollectionFilter);
        let slot = SemanticId::FilterSlot(PROTECTED);
        assert_eq!(label(ui, slot).unwrap(), UI.fs_protected());
        // The keyboard reaches it, and it lies inside the panel.
        let mut reached = false;
        ui.workspace_controls(|focus, rect, enabled| {
            if focus == Focus::FilterSlot(PROTECTED) {
                reached = enabled;
                let panel = Layout::new(ui.view().viewport).workspace_panel;
                assert!(rect.x >= panel.x && rect.x + rect.width <= panel.x + panel.width);
                assert!(rect.y + rect.height <= panel.y + panel.height);
            }
        });
        assert!(reached);
    });
}

#[test]
fn a_refusal_names_its_reason_and_keeps_the_text() {
    for (refusal, message) in [
        (Refusal::NotDurable, UI.fs_protected_read_only()),
        (Refusal::Damaged, UI.fs_protected_damaged()),
        (Refusal::TooLarge, UI.fs_content_too_large()),
        (Refusal::Stale, UI.fs_conflict()),
        (Refusal::Full, UI.fs_full()),
    ] {
        shown(move |ui, host| {
            act(ui, SemanticId::Object(24));
            ui.insert("more ").unwrap();
            host.borrow_mut().projects.refuse = Some(refusal);
            assert!(ui.save().is_err() || (0..100).any(|_| ui.advance_save().is_err()));
            assert_eq!(label(ui, SemanticId::Status).unwrap(), message);
            assert_eq!(ui.view().contents, Some("more secret"));
            assert!(ui.view().document_dirty && !ui.view().saving);
        });
    }
}

/// The service ends and a new one takes its place, as after a lock.
fn restart(ui: &mut Ui, host: &Rc<RefCell<Host>>) {
    host.borrow_mut().projects.restart();
    ui.replace_projects(client(Port(host.clone()))).unwrap();
}

#[test]
fn a_text_without_a_service_says_so_until_a_new_one_starts() {
    for (saving, asking) in [(false, false), (true, false), (false, true)] {
        shown(move |ui, host| {
            host.borrow_mut().projects.delay = 5;
            act(ui, SemanticId::Object(24));
            if asking {
                ui.begin_organize().unwrap();
            } else {
                ui.insert("more ").unwrap();
            }
            if saving {
                ui.save().unwrap();
            }
            host.borrow_mut().projects.ended = true;
            ui.replace_projects(common::projects::nobody(Port(host.clone())))
                .unwrap();
            let gone = Error::Storage(StorageError::ProjectsUnavailable);
            assert_eq!(ui.view().status, Status::Failed(gone));
            assert!(!ui.view().saving);
            restart(ui, host);
            let status = if asking {
                Status::Opened
            } else {
                Status::Dirty
            };
            assert_eq!(ui.view().status, status);
        });
    }
}

#[test]
fn a_project_save_defers_the_replacement_grant_to_sheets() {
    with(true, |ui, host| {
        host.borrow_mut().seed_named(1, b"table.csv", b"a;b\n1;2\n");
        ui.offer_sheets();
        ui.refresh().unwrap();
        ui.open(1).unwrap();
        act(ui, SemanticId::DocumentMenu);
        act(ui, SemanticId::OpenInSheets);
        let first = ui.take_handover().unwrap();
        ui.handed_over(first, true).unwrap();
        act(ui, SemanticId::CollectionFilter);
        ui.choose_filter(PROTECTED).unwrap();
        host.borrow_mut().projects.delay = 5;
        act(ui, SemanticId::Object(24));
        ui.insert("more ").unwrap();
        ui.save().unwrap();
        assert!(!ui.advance_save().unwrap());
        let next = replacement(host);
        ui.replace_volume(volume(&next)).unwrap();
        assert!(ui.take_handover().is_none());
        finish(ui);
        assert_eq!(ui.view().status, Status::Saved { revision: 2 });
        let renewed = ui.take_handover().unwrap();
        assert!(renewed.again);
        assert_eq!(renewed.object, first.object);
        ui.handed_over(renewed, true).unwrap();
        assert!(ui.take_handover().is_none());
        let next = next.borrow();
        let mut grants = next.requests.iter().filter(|h| h.operation == wire::GRANT);
        assert_eq!(grants.next().unwrap().object, first.object);
        assert!(grants.next().is_none());
    });
}

#[test]
fn losing_the_volume_does_not_drop_a_pending_project_reply() {
    shown(|ui, host| {
        host.borrow_mut().projects.delay = 5;
        act(ui, SemanticId::Object(24));
        ui.insert("more ").unwrap();
        ui.save().unwrap();
        assert!(!ui.advance_save().unwrap());
        assert_eq!(host.borrow().projects.stored[&24].revision, 2);
        let requests = host.borrow().requests.len();
        ui.volume_ended();
        finish(ui);
        assert_eq!(ui.view().status, Status::Saved { revision: 2 });
        assert!(!ui.view().document_dirty);
        assert_eq!(host.borrow().projects.stored[&24].revision, 2);
        assert_eq!(host.borrow().requests.len(), requests);
    });
}

#[test]
fn a_new_service_that_refuses_first_is_asked_again() {
    shown(|ui, host| {
        host.borrow_mut().projects.delay = 5;
        act(ui, SemanticId::Object(24));
        ui.insert("more ").unwrap();
        ui.save().unwrap();
        assert!(!ui.advance_save().unwrap());
        assert_eq!(host.borrow().projects.stored[&24].revision, 2);
        host.borrow_mut().projects.restart();
        host.borrow_mut().projects.refuse = Some(Refusal::Busy);
        let uncertain = Status::Failed(Error::Storage(StorageError::Uncertain));
        assert!(ui.replace_projects(client(Port(host.clone()))).is_err());
        assert!(ui.settle_projects().is_err());
        assert_eq!(ui.view().status, uncertain);
        assert_eq!(ui.view().contents, Some("more secret"));
        host.borrow_mut().projects.refuse = None;
        ui.settle_projects().unwrap();
        assert_eq!(ui.view().status, Status::Opened);
        ui.insert("and ").unwrap();
        ui.save().unwrap();
        finish(ui);
        assert_eq!(host.borrow().projects.stored[&24].text, b"more and secret");
    });
}

#[test]
fn an_unsaved_text_is_saved_through_a_new_service() {
    // The old service ends before, during and after the text was sent to it.
    for steps in 0..3 {
        shown(move |ui, host| {
            host.borrow_mut().projects.delay = 5;
            act(ui, SemanticId::Object(24));
            ui.insert("more ").unwrap();
            if steps > 0 {
                ui.request_app_close().unwrap();
                act(ui, SemanticId::SaveAndBack);
            }
            for _ in 1..steps {
                assert!(!ui.advance_save().unwrap());
            }
            let stored = host.borrow().projects.stored[&24].revision == 2;
            assert_eq!(stored, steps == 2);
            restart(ui, host);
            assert_eq!(ui.view().contents, Some("more secret"));
            assert!(!ui.view().saving && !ui.app_close_ready());
            let status = if stored {
                Status::Opened
            } else {
                Status::Dirty
            };
            assert_eq!(ui.view().status, status);
            ui.insert("and ").unwrap();
            ui.save().unwrap();
            finish(ui);
            assert!(text(host, 24).contains("and "));
            let older = &host.borrow().projects.stored[&24].older;
            assert_eq!(older.len(), 1 + usize::from(stored));
        });
    }
}

#[test]
fn a_new_service_never_overwrites_a_version_that_the_text_does_not_know() {
    for asked_to_store in [false, true] {
        shown(move |ui, host| {
            act(ui, SemanticId::Object(24));
            ui.insert("more ").unwrap();
            if asked_to_store {
                host.borrow_mut().projects.delay = 5;
                ui.save().unwrap();
                assert!(!ui.advance_save().unwrap());
            }
            {
                let stored = &mut host.borrow_mut().projects.stored;
                let file = stored.get_mut(&24).unwrap();
                (file.revision, file.text) = (7, b"other".to_vec());
            }
            restart(ui, host);
            if !asked_to_store {
                ui.save().unwrap_err();
            }
            let conflict = Error::Storage(StorageError::Conflict);
            assert_eq!(ui.view().status, Status::Failed(conflict));
            assert_eq!(ui.save(), Err(conflict));
            assert_eq!(ui.view().contents, Some("more secret"));
            assert_eq!(text(host, 24), "other");
        });
    }
}

#[test]
fn a_new_file_survives_a_new_service_before_and_after_its_first_save() {
    for stored in [false, true] {
        shown(move |ui, host| {
            act(ui, SemanticId::NewDocument);
            ui.insert("private").unwrap();
            host.borrow_mut().projects.delay = 5;
            ui.save().unwrap();
            assert!(!ui.advance_save().unwrap());
            if !stored {
                host.borrow_mut().projects.stored.remove(&25);
            }
            restart(ui, host);
            assert_eq!(ui.view().contents, Some("private"));
            ui.insert("very ").unwrap();
            ui.save().unwrap();
            finish(ui);
            let revision = host.borrow().projects.stored[&25].revision;
            assert_eq!(revision, 1 + u64::from(stored));
            assert!(text(host, 25).contains("very "));
        });
    }
}

#[test]
fn a_new_service_ends_a_question_and_fills_the_list_again() {
    shown(|ui, host| {
        host.borrow_mut().projects.ended = true;
        ui.refresh().unwrap_err();
        assert!(names(ui).is_empty());
        restart(ui, host);
        assert_eq!(names(ui), ["Orchard.byuf"]);
        act(ui, SemanticId::Object(24));
        ui.begin_organize().unwrap();
        assert_eq!(ui.view().status, Status::Asking);
        assert!(ui.is_asking());
        // A question of the system does not take the place of this one.
        ui.offer_sheets();
        ui.question(Message {
            value: OTHER,
            ..Message::new(Kind::Give, 7)
        });
        assert_eq!(ui.take_answer().unwrap().value, REFUSED);
        assert!(ui.is_asking() && !ui.is_choosing());
        restart(ui, host);
        assert!(!ui.is_asking());
        let gone = Error::Storage(StorageError::ProjectsUnavailable);
        assert_eq!(ui.view().status, Status::Failed(gone));
        assert_eq!(ui.view().contents, Some("secret"));
        assert_eq!(names(ui).len(), 1);
    });
}

#[test]
fn waiting_for_the_service_paints_nothing_and_cannot_be_cancelled() {
    shown(|ui, host| {
        host.borrow_mut().projects.delay = 5;
        act(ui, SemanticId::Object(24));
        ui.insert("more ").unwrap();
        ui.save().unwrap();
        assert!(!ui.advance_save().unwrap());
        let generation = ui.view().generation;
        assert!(!ui.advance_save().unwrap());
        assert!(!ui.advance_save().unwrap());
        assert_eq!(ui.view().generation, generation);
        assert_eq!(ui.cancel_save(), Err(Error::Storage(StorageError::Busy)));
        assert!(ui.view().saving);
        finish(ui);
        assert_eq!(text(host, 24), "more secret");
    });
}

#[test]
fn search_finds_names_and_text() {
    shown(|ui, host| {
        host.borrow_mut().projects.add(25, "Pears.byuf", b"damaged");
        ui.refresh().unwrap();
        // The message of an earlier failure does not hide a skipped file.
        let generation = ui.view().generation;
        let opened = ui.activate_semantic(SemanticId::Object(25), generation);
        assert!(opened.is_err());
        assert_eq!(ui.view().status, DAMAGED);
        for (query, found, status) in [
            ("ecre", &["Orchard.byuf"][..], Status::DamagedNotSearched),
            ("orch", &["Orchard.byuf"], Status::DamagedNotSearched),
            ("plain", &[], Status::DamagedNotSearched),
            ("byuf", &["Orchard.byuf", "Pears.byuf"], Status::Ready),
            ("", &["Orchard.byuf", "Pears.byuf"], Status::Ready),
        ] {
            ui.set_search_query(query).unwrap();
            assert_eq!(
                (names(ui), ui.view().status),
                (found.iter().map(|n| n.to_string()).collect(), status),
                "{query}"
            );
        }
        // Without the service there is no list, and it says so.
        host.borrow_mut().projects.ended = true;
        assert!(ui.set_search_query("secret").is_err());
        assert!(names(ui).is_empty());
        let gone = Error::Storage(StorageError::ProjectsUnavailable);
        assert_eq!(ui.view().status, Status::Failed(gone));
    });
}

#[test]
fn typing_a_search_keeps_the_message_of_an_unknown_result() {
    shown(|ui, host| {
        act(ui, SemanticId::Object(24));
        act(ui, SemanticId::DocumentMenu);
        host.borrow_mut().projects.refuse = Some(Refusal::Uncertain);
        let generation = ui.view().generation;
        let unknown = Error::Storage(StorageError::Uncertain);
        let deleted = ui.activate_semantic(SemanticId::DeleteDocument, generation);
        assert_eq!(deleted.err(), Some(unknown));
        host.borrow_mut().projects.refuse = None;
        ui.request_back().unwrap();
        ui.set_search_query("orch").unwrap();
        assert_eq!(ui.view().status, Status::Failed(unknown));
    });
}

#[test]
fn the_list_says_where_a_new_file_goes() {
    shown(|ui, _| {
        assert_eq!(ui.view().status, Status::Ready);
        for id in [SemanticId::Heading, SemanticId::MaterialList] {
            assert_eq!(label(ui, id).as_deref(), Some(UI.fs_protected()));
        }
        act(ui, SemanticId::CollectionFilter);
        ui.choose_filter(0).unwrap();
        for id in [SemanticId::Heading, SemanticId::MaterialList] {
            assert_eq!(label(ui, id).as_deref(), Some(UI.files()));
            assert_eq!(ui.view().status, Status::Ready);
        }
    });
}
fn overlap(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}
#[test]
fn the_choice_of_protected_files_fits_every_screen() {
    for (width, height, scale) in [
        (320, 240, Scale::Percent100),
        (640, 480, Scale::Percent200),
        (720, 359, Scale::Percent100),
        (800, 600, Scale::Percent100),
        (1920, 1080, Scale::Percent200),
    ] {
        let viewport = Viewport::new(width, height, scale, 1).unwrap();
        let l = Layout::for_screen(viewport, Screen::Filter);
        let (slot, panel) = (l.filter_slot(PROTECTED), l.workspace_panel);
        let at = format!("{width}x{height} {slot:?} {panel:?} {:?}", l.form_cancel);
        let beside = slot == l.form_confirm;
        assert!(beside || slot.y + slot.height <= l.form_cancel.y, "{at}");
        assert!(slot.x >= l.form_cancel.x + l.form_cancel.width || !beside);
        assert!(
            (0..PROTECTED).all(|i| !overlap(slot, l.filter_slot(i))),
            "{at}"
        );
        assert!(slot.x + slot.width <= panel.x + panel.width, "{at}");
    }
}

#[test]
fn an_older_version_comes_back_only_after_the_user_allowed_it() {
    shown(|ui, host| {
        let answer = |outcome| answer(host, outcome);
        act(ui, SemanticId::Object(24));
        for word in ["two ", "three "] {
            ui.insert(word).unwrap();
            ui.save().unwrap();
            finish(ui);
        }
        assert_eq!(text(host, 24), "two three secret");
        let from = host.borrow().requests.len();
        ui.begin_history().unwrap();
        assert_eq!(ui.view().screen, Screen::History);
        assert_eq!(ui.view().proposed, Some("two secret"));
        ui.select_history(2).unwrap();
        assert_eq!(ui.view().proposed, Some("secret"));

        // Waiting paints nothing and changes nothing.
        act(ui, SemanticId::RestoreHistory);
        assert_eq!(ui.view().status, Status::Asking);
        let generation = ui.view().generation;
        ui.advance_question().unwrap();
        assert_eq!(ui.view().generation, generation);
        assert_eq!(text(host, 24), "two three secret");
        // No is no, and so is a question that the system took back.
        for (no, says) in [
            (outcome::REFUSED, StorageError::NotAllowed),
            (outcome::WITHDRAWN, StorageError::NotAllowed),
            (outcome::LATER, StorageError::AskLater),
        ] {
            answer(no);
            assert!(ui.advance_question().is_err());
            assert_eq!(ui.view().status, Status::Failed(Error::Storage(says)));
            assert_eq!(ui.view().screen, Screen::History);
            assert_eq!(text(host, 24), "two three secret");
            ui.restore_selected_history().unwrap();
        }
        // Another choice gives the question up. A late yes does nothing.
        ui.select_history(1).unwrap();
        assert_eq!(ui.view().status, Status::Opened);
        answer(outcome::ALLOWED);
        ui.advance_question().unwrap();
        assert_eq!(text(host, 24), "two three secret");
        // The same for leaving the versions.
        ui.restore_selected_history().unwrap();
        act(ui, SemanticId::FormCancel);
        answer(outcome::ALLOWED);
        ui.advance_question().unwrap();
        assert_eq!(text(host, 24), "two three secret");

        // Opening the versions gives up an export, and its notice goes too.
        ui.begin_organize().unwrap();
        assert_eq!(ui.view().status, Status::Asking);
        ui.begin_history().unwrap();
        assert_eq!(ui.view().status, Status::Opened);
        answer(outcome::REFUSED);
        ui.advance_question().unwrap();
        assert_eq!(ui.view().status, Status::Opened);
        ui.select_history(2).unwrap();
        ui.restore_selected_history().unwrap();
        answer(outcome::ALLOWED);
        ui.advance_question().unwrap();
        assert_eq!(text(host, 24), "secret");
        assert_eq!(ui.view().status, Status::Restored { revision: 4 });
        assert_eq!(ui.view().screen, Screen::Editor);
        assert_eq!(ui.view().contents, Some("secret"));
        ui.insert("four ").unwrap();
        ui.save().unwrap();
        finish(ui);
        assert_eq!(text(host, 24), "four secret");
        no_document_writes(host, from);
    });
}

#[test]
fn a_yes_for_a_file_that_changed_meanwhile_restores_nothing() {
    shown(|ui, host| {
        act(ui, SemanticId::Object(24));
        ui.insert("two ").unwrap();
        ui.save().unwrap();
        finish(ui);
        ui.begin_history().unwrap();
        assert_eq!(ui.view().proposed, Some("secret"));
        ui.restore_selected_history().unwrap();
        assert_eq!(ui.view().status, Status::Asking);
        // Another writer saves while the system asks, and then the user agrees.
        {
            let mut host = host.borrow_mut();
            let stored = host.projects.stored.get_mut(&24).unwrap();
            stored.older.insert(0, (2, b"two secret".to_vec()));
            stored.text = b"newer".to_vec();
            stored.revision = 3;
        }
        answer(host, outcome::ALLOWED);
        ui.advance_question().unwrap();
        assert_eq!(text(host, 24), "newer");
        assert_eq!(ui.view().status, Status::ComparedAgain);
        assert_eq!(ui.view().contents, Some("newer"));
        assert_eq!(ui.view().proposed, Some("secret"));
        // That yes counts for nothing now, and no notice makes a new question possible.
        ui.clipboard_feedback(Status::ClipboardSelection).unwrap();
        assert!(ui.restore_selected_history().is_err());
        let asked = host.borrow().projects.question;
        assert_ne!(asked.map(|q| q.1), Some(outcome::WAITING));
        ui.advance_question().unwrap();
        assert_eq!(text(host, 24), "newer");
        // Only a new choice leads to a new question.
        ui.select_history(2).unwrap();
        ui.restore_selected_history().unwrap();
        assert_eq!(text(host, 24), "newer");
        answer(host, outcome::ALLOWED);
        ui.advance_question().unwrap();
        assert_eq!(text(host, 24), "secret");
    });
}

#[test]
fn a_damaged_older_version_leaves_the_open_file_alone() {
    shown(|ui, host| {
        host.borrow_mut()
            .projects
            .stored
            .get_mut(&24)
            .unwrap()
            .older = vec![(3, b"damaged".to_vec()), (2, b"good".to_vec())];
        act(ui, SemanticId::Object(24));
        ui.begin_history().unwrap();
        assert_eq!(ui.view().status, Status::PreviewUnavailable);
        assert!(ui.restore_selected_history().is_err());
        ui.select_history(2).unwrap();
        assert_eq!(ui.view().proposed, Some("good"));
        ui.restore_selected_history().unwrap();
        assert_eq!(ui.view().status, Status::Asking);
        // Leaving the screen gives the question up, and its message goes too.
        act(ui, SemanticId::FormCancel);
        ui.advance_question().unwrap();
        assert_eq!(ui.view().status, Status::Ready);
        ui.insert("more ").unwrap();
        ui.save().unwrap();
        finish(ui);
        assert_eq!(text(host, 24), "more secret");
    });
}

const DAMAGED: Status = Status::Failed(Error::Storage(StorageError::ProjectDamaged));

#[test]
fn opening_a_damaged_file_offers_its_older_versions_one_by_one() {
    shown(|ui, host| {
        let mut stored = host.borrow().projects.stored[&24].clone();
        stored.text = b"damaged".to_vec();
        stored.older = vec![(3, b"damaged".to_vec()), (2, b"good".to_vec())];
        host.borrow_mut().projects.stored.insert(24, stored.clone());
        let from = host.borrow().requests.len();
        let asked = || host.borrow().projects.question.unwrap().0;
        let generation = ui.view().generation;
        for no in [outcome::REFUSED, outcome::WITHDRAWN] {
            act(ui, SemanticId::Object(24));
            assert_eq!((ui.view().status, asked()), (Status::Asking, 3));
            ui.advance_question().unwrap();
            assert_eq!(ui.view().status, Status::Asking);
            answer(host, no);
            assert!(ui.advance_question().is_err());
            assert_eq!(ui.view().status, DAMAGED);
            assert_eq!(ui.view().screen, Screen::Material);
            assert_eq!(host.borrow().projects.stored[&24], stored);
        }
        assert_ne!(ui.view().generation, generation);
        // The newest older version is damaged as well: a new question.
        act(ui, SemanticId::Object(24));
        answer(host, outcome::ALLOWED);
        ui.advance_question().unwrap();
        assert_eq!((ui.view().status, asked()), (Status::Asking, 2));
        assert_eq!(host.borrow().projects.stored[&24], stored);
        answer(host, outcome::ALLOWED);
        ui.advance_question().unwrap();
        assert_eq!(ui.view().screen, Screen::Editor);
        assert_eq!(ui.view().contents, Some("good"));
        assert_eq!(ui.view().status, Status::Restored { revision: 2 });
        ui.insert("so ").unwrap();
        ui.save().unwrap();
        finish(ui);
        assert_eq!(text(host, 24), "so good");
        no_document_writes(host, from);
    });
}

#[test]
fn a_file_of_a_newer_version_is_named_so_and_no_older_one_is_offered() {
    shown(|ui, host| {
        let set = |text: &[u8], older: Vec<(u64, Vec<u8>)>| {
            let mut host = host.borrow_mut();
            let stored = host.projects.stored.get_mut(&24).unwrap();
            (stored.text, stored.older) = (text.to_vec(), older);
        };
        set(b"other layout", vec![(1, b"good".to_vec())]);
        let generation = ui.view().generation;
        assert!(ui
            .activate_semantic(SemanticId::Object(24), generation)
            .is_err());
        let newer = Status::Failed(Error::Storage(StorageError::ProjectNewer));
        assert_eq!(ui.view().status, newer);
        assert_eq!(ui.view().screen, Screen::Material);
        assert!(host.borrow().projects.question.is_none());
        // A damaged file skips an older version that this one cannot read.
        set(
            b"damaged",
            vec![(3, b"other layout".to_vec()), (2, b"good".to_vec())],
        );
        act(ui, SemanticId::Object(24));
        answer(host, outcome::ALLOWED);
        ui.advance_question().unwrap();
        assert_eq!(ui.view().status, Status::Asking);
        assert_eq!(host.borrow().projects.question.unwrap().0, 2);
        answer(host, outcome::ALLOWED);
        ui.advance_question().unwrap();
        assert_eq!(ui.view().contents, Some("good"));
    });
}

#[test]
fn a_damaged_file_without_a_good_version_or_an_answer_stays_closed() {
    shown(|ui, host| {
        let set = |older: Vec<(u64, Vec<u8>)>| {
            let mut host = host.borrow_mut();
            let stored = host.projects.stored.get_mut(&24).unwrap();
            (stored.text, stored.older) = (b"damaged".to_vec(), older);
        };
        let open = |ui: &mut Ui| {
            let generation = ui.view().generation;
            ui.activate_semantic(SemanticId::Object(24), generation)
        };
        set(Vec::new());
        assert!(open(ui).is_err());
        assert_eq!(ui.view().status, DAMAGED);
        set(vec![(1, b"damaged".to_vec())]);
        open(ui).unwrap();
        answer(host, outcome::ALLOWED);
        assert!(ui.advance_question().is_err());
        assert_eq!(ui.view().status, DAMAGED);
        // A healthy version is never replaced.
        set(vec![(1, b"good".to_vec())]);
        open(ui).unwrap();
        {
            let mut host = host.borrow_mut();
            host.projects.stored.get_mut(&24).unwrap().text = b"healthy".to_vec();
        }
        answer(host, outcome::ALLOWED);
        assert!(ui.advance_question().is_err());
        assert_eq!(text(host, 24), "healthy");
        // Another file ends the question. A late yes does nothing.
        host.borrow_mut().projects.add(25, "Pear.byuf", b"pear");
        ui.refresh().unwrap();
        set(vec![(1, b"good".to_vec())]);
        open(ui).unwrap();
        act(ui, SemanticId::Object(25));
        answer(host, outcome::ALLOWED);
        ui.advance_question().unwrap();
        assert_eq!(ui.view().contents, Some("pear"));
        assert_eq!(text(host, 24), "damaged");
    });
}

#[test]
fn an_export_is_an_ordinary_copy_after_the_user_allowed_it() {
    shown(|ui, host| {
        act(ui, SemanticId::Object(24));
        assert_eq!(
            label(ui, SemanticId::Organize).as_deref(),
            Some(UI.editor_export_hint())
        );
        let before = host.borrow().projects.stored[&24].clone();
        let from = host.borrow().requests.len();
        let refused = Status::Failed(Error::Storage(StorageError::NotAllowed));
        act(ui, SemanticId::Organize);
        assert_eq!(ui.view().status, Status::Asking);
        answer(host, outcome::REFUSED);
        assert!(ui.advance_question().is_err());
        assert_eq!(
            (ui.view().status, ui.view().screen),
            (refused, Screen::Editor)
        );
        // Typing gives it up: the user agreed to another text.
        ui.begin_organize().unwrap();
        ui.insert("x").unwrap();
        answer(host, outcome::ALLOWED);
        ui.advance_question().unwrap();
        assert!(ui.view().protected && ui.view().document_dirty);
        ui.begin_organize().unwrap();
        assert_eq!(ui.view().status, Status::NeedsSave);
        no_document_writes(host, from);
        ui.request_back().unwrap();
        act(ui, SemanticId::Discard);

        act(ui, SemanticId::Object(24));
        ui.begin_organize().unwrap();
        answer(host, outcome::ALLOWED);
        ui.advance_question().unwrap();
        finish(ui);
        let view = ui.view();
        assert_eq!(
            (view.title, view.contents),
            (&b"Orchard"[..], Some("secret"))
        );
        assert!(!view.protected && !view.document_dirty);
        assert_eq!(host.borrow().projects.stored[&24], before);
        ui.request_back().unwrap();
        act(ui, SemanticId::CollectionFilter);
        ui.choose_filter(0).unwrap();
        assert_eq!(names(ui), ["Journey", "Orchard"]);
    });
}

#[test]
fn emptying_the_protected_list_leaves_documents_and_later_files_alone() {
    shown(|ui, host| {
        for (object, name) in [(25, "Pears.byuf"), (26, "Plums.byuf"), (27, "Figs.byuf")] {
            host.borrow_mut().projects.add(object, name, b"secret");
        }
        let trash = |object: u64, trash| {
            let mut host = host.borrow_mut();
            let file = host.projects.stored.get_mut(&object).unwrap();
            file.trash = trash;
            file.revision += 1;
        };
        let left = || -> Vec<u64> {
            let mut left: Vec<_> = host.borrow().projects.stored.keys().copied().collect();
            left.sort();
            left
        };
        host.borrow_mut().delete(0);
        trash(24, true);
        trash(25, true);
        let from = host.borrow().requests.len();
        ui.open_deleted().unwrap();
        act(ui, SemanticId::PurgeAll);
        assert_eq!(ui.view().screen, Screen::ConfirmPurge);
        // Deleted while the question is open.
        trash(26, true);
        act(ui, SemanticId::FormConfirm);
        assert_eq!(ui.view().status, Status::Purged);
        assert_eq!(left(), [26, 27]);

        // Back in use while the question is open: it stays.
        act(ui, SemanticId::PurgeAll);
        trash(26, false);
        let generation = ui.view().generation;
        assert!(ui
            .activate_semantic(SemanticId::FormConfirm, generation)
            .is_err());
        assert_eq!(left(), [26, 27]);
        // The deleted document has its own list.
        no_document_writes(host, from);
    });
}

#[test]
fn a_protected_file_shows_no_size() {
    shown(|ui, _| {
        let value = |ui: &Ui, object| {
            let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
            let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
            let node = nodes[..count]
                .iter()
                .find(|n| n.id == SemanticId::Object(object));
            node.unwrap().value.unwrap().to_owned()
        };
        ui.resize(Viewport::new(1280, 720, Scale::Percent100, 2).unwrap())
            .unwrap();
        let bare = format!("{}  ·  {} 1", UI.device(), UI.editor_revision());
        // The list knows only how long the container is.
        assert_eq!(value(ui, 24), bare);
        act(ui, SemanticId::CollectionFilter);
        ui.choose_filter(0).unwrap();
        assert_eq!(value(ui, 0), format!("{bare}  ·  5 {}", UI.fs_bytes()));
    });
}

#[test]
fn versions_of_a_protected_file_opened_from_the_list_leave_no_notice_behind() {
    shown(|ui, host| {
        ui.resize(Viewport::new(1120, 900, Scale::Percent100, 2).unwrap())
            .unwrap();
        let older = |older| {
            let mut host = host.borrow_mut();
            host.projects.stored.get_mut(&24).unwrap().older = older;
        };
        let back = |ui: &mut Ui<'_>| {
            act(ui, SemanticId::FormCancel);
            assert_eq!(ui.view().screen, Screen::Material);
        };
        act(ui, SemanticId::Object(24));
        ui.request_back().unwrap();
        // Without earlier versions there is nothing wrong with the file.
        older(vec![]);
        act(ui, SemanticId::History);
        assert_eq!(ui.view().status, Status::NoVersions);
        back(ui);
        assert_ne!(ui.view().status, Status::NoVersions);
        older(vec![(3, b"damaged".to_vec())]);
        act(ui, SemanticId::History);
        assert_eq!(ui.view().status, Status::PreviewUnavailable);
        back(ui);
        assert_ne!(ui.view().status, Status::PreviewUnavailable);
    });
}
