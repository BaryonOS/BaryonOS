//! Real capability/volume-service contract checks. RAM sectors are host proof.
#[allow(dead_code)]
mod common;
use common::*;
use nieuw_os_document_session::{
    volume::{Buffers, Error as StorageError},
    EditMode,
};
use nieuw_os_graphics::text::{labels::UI, Font, Size, Weight};
use nieuw_os_input_core::Event;
use nieuw_os_materiaal::{
    controller::{Controller, DocumentTool, Error, Focus, InputEnvelope, Screen, Status},
    render::{Frame, Layout, SemanticId, SemanticNode, MAX_SEMANTIC_NODES},
    Scale, Viewport, TILE_PIXELS,
};
use std::{cell::RefCell, rc::Rc};
use ui_core::{
    KeyAction, KeyboardEvent, KeyboardModifiers, MouseButtons, MouseEvent, PhysicalKey, Ps2Mouse,
};
use volume_core::wire;

fn run(f: fn()) {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap();
}
fn send(ui: &mut Controller<'_, Port>, seq: &mut u64, event: Event) {
    *seq += 1;
    ui.deliver(InputEnvelope {
        epoch: INPUT_EPOCH,
        sequence: *seq,
        generation: 1,
        event,
    })
    .unwrap();
}
fn key(ui: &mut Controller<'_, Port>, seq: &mut u64, physical: PhysicalKey) {
    send(
        ui,
        seq,
        Event::Key(KeyboardEvent {
            key: physical,
            action: KeyAction::Press,
            modifiers: KeyboardModifiers::default(),
        }),
    );
}
fn mouse(x: u32, y: u32, buttons: u8, changed: u8) -> Event {
    Event::Mouse {
        x,
        y,
        input: MouseEvent {
            dx: 0,
            dy: 0,
            buttons: MouseButtons::checked(buttons).unwrap(),
            changed: MouseButtons::checked(changed).unwrap(),
            x_overflow: false,
            y_overflow: false,
        },
    }
}
fn saved(ui: &mut Controller<'_, Port>, contents: &str) {
    ui.create().unwrap();
    ui.insert(contents).unwrap();
    ui.save().unwrap();
    while !ui.advance_save().unwrap() {}
}
fn mutations(host: &Host) -> usize {
    host.requests
        .iter()
        .filter(|h| {
            matches!(
                h.operation,
                wire::BEGIN
                    | wire::COMMIT
                    | wire::COLLECTION
                    | wire::META
                    | wire::RESTORE
                    | wire::RENAME
            )
        })
        .count()
}

#[test]
fn localized_creation_preserves_the_title_and_contents_of_an_existing_document() {
    run(|| {
        for original in [b"Nieuw document".as_slice(), b"Sketch 17".as_slice()] {
            let host = Host::new();
            host.borrow_mut().seed_named(0, original, b"Original");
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
            saved(&mut ui, "Second");
            assert_eq!(ui.document().draft().unwrap().object, 1);
            ui.request_back().unwrap();
            ui.open(1).unwrap();
            assert_eq!(ui.view().title, UI.new_document().as_bytes());
            assert_eq!(ui.view().contents, Some("Second"));
            ui.request_back().unwrap();
            ui.open(0).unwrap();
            assert_eq!(ui.view().title, original);
            assert_eq!(ui.view().contents, Some("Original"));
        }
    });
}

#[test]
fn cancelled_names_and_stale_semantic_actions_preserve_document_and_disk() {
    run(|| {
        let host = Host::new();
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
        saved(&mut ui, "Werk blijft bewaard.");
        let before = mutations(&host.borrow());
        ui.begin_rename().unwrap();
        let generation = ui.view().generation;
        ui.set_semantic_value(SemanticId::FormInput, generation, "Reisnotities")
            .unwrap();
        let mut seq = 0;
        key(&mut ui, &mut seq, PhysicalKey::Escape);
        assert_eq!(ui.view().screen, Screen::Editor);
        assert_eq!(ui.view().title, UI.new_document().as_bytes());
        assert_eq!(ui.view().contents, Some("Werk blijft bewaard."));
        assert_eq!(
            ui.activate_semantic(SemanticId::FormConfirm, generation),
            Err(Error::StaleInput)
        );
        assert_eq!(mutations(&host.borrow()), before);
        ui.begin_rename().unwrap();
        ui.set_form_value("Reisnotities").unwrap();
        ui.confirm_form().unwrap();
        assert!(ui.document().is_dirty());
        assert_eq!(mutations(&host.borrow()), before);
    });
}

#[test]
fn a_held_confirm_button_cannot_cross_into_a_different_workspace_dialog() {
    run(|| {
        let host = Host::new();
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
        saved(&mut ui, "Draft");
        ui.begin_rename().unwrap();
        let old = Layout::for_screen(ui.view().viewport, Screen::Rename).form_confirm;
        let mut mouse = Ps2Mouse::new();
        let mut seq = 0;
        let mut down = None;
        for b in [0x09, 0, 0] {
            if let Some(event) = mouse.feed(b).unwrap() {
                down = Some(event);
            }
        }
        send(
            &mut ui,
            &mut seq,
            Event::Mouse {
                input: down.unwrap(),
                x: old.x + 8,
                y: old.y + 8,
            },
        );
        key(&mut ui, &mut seq, PhysicalKey::Escape);
        ui.begin_organize().unwrap();
        ui.set_form_value("Reis").unwrap();
        let new = Layout::for_screen(ui.view().viewport, Screen::Organize).form_confirm;
        let before = mutations(&host.borrow());
        let mut up = None;
        for b in [0x08, 0, 0] {
            if let Some(event) = mouse.feed(b).unwrap() {
                up = Some(event);
            }
        }
        send(
            &mut ui,
            &mut seq,
            Event::Mouse {
                input: up.unwrap(),
                x: new.x + 8,
                y: new.y + 8,
            },
        );
        assert_eq!(mutations(&host.borrow()), before);
        assert_eq!(ui.view().screen, Screen::Organize);
    });
}

#[test]
fn renaming_back_to_the_saved_name_does_not_ask_for_a_save() {
    run(|| {
        let host = Host::new();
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
        saved(&mut ui, "Original");
        let saved_title = ui.view().title.to_vec();
        let before = mutations(&host.borrow());
        let rename = |ui: &mut Controller<'_, Port>, name: &[u8]| {
            ui.begin_rename().unwrap();
            ui.set_form_value(core::str::from_utf8(name).unwrap())
                .unwrap();
            ui.confirm_form().unwrap();
        };
        rename(&mut ui, b"Reis");
        assert!(ui.document().is_dirty());
        assert_eq!(ui.view().status, Status::Renamed);
        rename(&mut ui, &saved_title);
        assert!(!ui.document().is_dirty());
        assert_eq!(ui.view().title, &saved_title[..]);
        assert_eq!(ui.view().status, Status::Opened);
        // Unsaved content keeps the save request even when the name is back.
        ui.insert("!").unwrap();
        rename(&mut ui, b"Reis");
        rename(&mut ui, &saved_title);
        assert!(ui.document().is_dirty());
        assert_eq!(ui.view().status, Status::Renamed);
        // A rename only changes the draft; nothing reached the service.
        assert_eq!(mutations(&host.borrow()), before);
    });
}

#[test]
fn collection_success_followed_by_stale_object_failure_is_truthful_and_nonreplaying() {
    run(|| {
        let host = Host::new();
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
        saved(&mut ui, "Original");
        ui.begin_organize().unwrap();
        ui.set_form_value("Reis").unwrap();
        host.borrow_mut()
            .seed_named(0, b"Nieuw document", b"Concurrent werk");
        assert!(ui.confirm_form().is_err());
        assert_eq!(ui.view().status, Status::CollectionSavedAssignmentFailed);
        assert!(!ui.view().can_save);
        let table = host.borrow_mut().recover();
        assert!(table.collections[0].present);
        assert_eq!(table.entries[0].collection, 0);
        assert_eq!(host.borrow_mut().bytes(0), b"Concurrent werk");
        let before = mutations(&host.borrow());
        assert!(ui.confirm_form().is_err());
        assert_eq!(mutations(&host.borrow()), before);
    });
}

#[test]
fn filtered_creation_uses_the_entire_domain_and_search_reads_names_and_content() {
    run(|| {
        let host = Host::new();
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
        saved(&mut ui, "One");
        ui.begin_rename().unwrap();
        ui.set_form_value("Reisnotities").unwrap();
        ui.confirm_form().unwrap();
        ui.save().unwrap();
        while !ui.advance_save().unwrap() {}
        ui.request_back().unwrap();
        let before = mutations(&host.borrow());
        ui.set_search_query("REIS").unwrap();
        assert_eq!(ui.view().objects.len(), 1);
        ui.set_search_query("onbekend").unwrap();
        assert!(ui.view().objects.is_empty());
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
        assert_eq!(
            nodes[..count]
                .iter()
                .find(|node| node.id == SemanticId::MaterialList)
                .unwrap()
                .label,
            UI.fs_no_matches()
        );
        ui.set_search_query("").unwrap();
        assert_eq!(ui.view().objects.len(), 1);
        assert_eq!(ui.view().objects[0].object, 0);
        assert_eq!(host.borrow_mut().bytes(0), b"One");
        // "one" occurs only in the content of "Reisnotities" (SEARCH, 24).
        ui.set_search_query("one").unwrap();
        assert_eq!(ui.view().objects.len(), 1);
        ui.set_search_query("onbekend").unwrap();
        assert_eq!(mutations(&host.borrow()), before);
        ui.create().unwrap();
        assert_eq!(ui.document().draft().unwrap().object, 1);
        assert_eq!(host.borrow_mut().bytes(0), b"One");
    });
}

#[test]
fn a_failed_content_search_shows_name_matches_and_says_so() {
    run(|| {
        let host = Host::new();
        host.borrow_mut()
            .seed_named(0, b"Boodschappen", b"reis later");
        host.borrow_mut().seed_named(1, b"Reisnotities", b"duinen");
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
        ui.refresh().unwrap();
        // SEARCH fails with an I/O error on the content read (cold cache):
        // name matches only, and the notice.
        host.borrow_mut().disk.fail_reads = true;
        ui.set_search_query("reis").unwrap();
        assert_eq!(ui.view().objects.len(), 1);
        let first = ui.view().objects[0];
        assert_eq!(&first.name[..first.name_length], b"Reisnotities");
        assert_eq!(ui.view().status, Status::SearchNamesOnly);
        assert_eq!(
            nieuw_os_materiaal::render::status_label(ui.view().status),
            UI.fs_search_names_only()
        );
        assert!(nieuw_os_graphics::text::labels::ENGLISH
            .fs_search_names_only()
            .contains("Only names"));
        assert!(nieuw_os_graphics::text::labels::DUTCH
            .fs_search_names_only()
            .contains("alleen namen"));
        // A later search that works finds the content match and clears the notice.
        host.borrow_mut().disk.fail_reads = false;
        ui.set_search_query("reis").unwrap();
        assert_eq!(ui.view().objects.len(), 2, "name and content match");
        assert_eq!(ui.view().status, Status::Ready);
        // Clearing the query after a failed search clears the notice.
        host.borrow_mut().disk.fail_reads = true;
        ui.set_search_query("reis").unwrap();
        assert_eq!(ui.view().status, Status::SearchNamesOnly);
        ui.set_search_query("").unwrap();
        assert_eq!(ui.view().status, Status::Ready);
        // A failed search never hides a status that is not quiet.
        ui.set_search_query("").unwrap();
        assert!(ui.open(1).is_err(), "the content read fails");
        let failed = ui.view().status;
        assert!(matches!(failed, Status::Failed(_)), "{failed:?}");
        ui.set_search_query("reis").unwrap();
        assert_eq!(ui.view().status, failed);
    });
}

fn assert_no_cached_hits(ui: &mut Controller<'_, Port>) {
    assert!(ui.view().objects.is_empty());
    assert!(
        !ui.view().list_loaded,
        "denied access is not a successful empty search"
    );
    let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
    let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
    assert!(nodes[..count]
        .iter()
        .all(|node| !matches!(node.id, SemanticId::Object(_))));
    assert_eq!(
        ui.activate_semantic(SemanticId::Object(0), ui.view().generation),
        Err(Error::InvalidInput)
    );
}

#[test]
fn revoked_search_binding_discards_names_and_hits_without_restoring_them_on_clear() {
    run(|| {
        let host = Host::new();
        host.borrow_mut().seed_named(0, b"Reisnotities", b"duinen");
        host.borrow_mut()
            .seed_named(1, b"Boodschappen", b"reis later");
        let binding = host.borrow_mut().service.open_create_only(0).unwrap();
        host.borrow_mut().binding = volume_core::service::Binding::CreateOnly(binding);
        let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
        let mut ui = controller(
            &host,
            EditMode::ReadOnly,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        ui.refresh().unwrap();
        ui.set_search_query("reis").unwrap();
        assert_eq!(ui.view().objects.len(), 2);
        let before = mutations(&host.borrow());
        // The real service refuses all reads on the ended binding, including SEARCH.
        host.borrow_mut().service.end_binding(binding);
        let denied = Error::Storage(StorageError::Service(volume_core::Status::Access));
        assert_eq!(ui.set_search_query("reis"), Err(denied));
        assert_eq!(ui.view().status, Status::Failed(denied));
        assert_no_cached_hits(&mut ui);
        let requests = host.borrow().requests.len();
        ui.set_search_query("").unwrap();
        assert_no_cached_hits(&mut ui);
        assert_eq!(host.borrow().requests.len(), requests);
        assert_eq!(ui.view().status, Status::Failed(denied));
        assert_eq!(ui.set_search_query("reis"), Err(denied));
        assert_no_cached_hits(&mut ui);
        assert_eq!(mutations(&host.borrow()), before);
    });
}

#[test]
fn lost_search_session_cannot_repopulate_cached_names_after_a_query_is_cleared() {
    run(|| {
        for wrong_reply in [false, true] {
            let host = Host::new();
            host.borrow_mut().seed_named(0, b"Reisnotities", b"duinen");
            let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
            let mut ui = controller(
                &host,
                EditMode::ReadOnly,
                Buffers {
                    draft: &mut d,
                    original: &mut o,
                    staging: &mut s,
                },
            );
            ui.refresh().unwrap();
            ui.set_search_query("reis").unwrap();
            assert_eq!(ui.view().objects.len(), 1);
            if wrong_reply {
                host.borrow_mut().wrong_reply = true;
            } else {
                let root = host.borrow().request_root;
                host.borrow_mut().engine.revoke(2, root).unwrap();
            }
            let failure = ui.set_search_query("reis").unwrap_err();
            if wrong_reply {
                assert!(matches!(
                    failure,
                    Error::Storage(StorageError::Protocol { .. })
                ));
            } else {
                assert!(matches!(
                    failure,
                    Error::Storage(StorageError::Interrupted { .. })
                ));
            }
            assert!(ui.document().is_closed());
            assert_eq!(host.borrow().closed.len(), 2);
            assert_no_cached_hits(&mut ui);
            let sends = host.borrow().sends;
            for query in ["", "reis", ""] {
                assert_eq!(
                    ui.set_search_query(query),
                    Err(Error::Storage(StorageError::Closed))
                );
                assert_no_cached_hits(&mut ui);
            }
            assert_eq!(
                host.borrow().sends,
                sends,
                "a lost session needs fresh grants"
            );
        }
    });
}

#[test]
fn a_failed_refresh_also_discards_search_cache_after_session_loss() {
    run(|| {
        let host = Host::new();
        host.borrow_mut().seed_named(0, b"Reisnotities", b"duinen");
        let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
        let mut ui = controller(
            &host,
            EditMode::ReadOnly,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        ui.refresh().unwrap();
        ui.set_search_query("reis").unwrap();
        host.borrow_mut().wrong_reply = true;
        assert!(matches!(
            ui.refresh(),
            Err(Error::Storage(StorageError::Protocol { .. }))
        ));
        assert_no_cached_hits(&mut ui);
        assert_eq!(
            ui.set_search_query(""),
            Err(Error::Storage(StorageError::Closed))
        );
        assert_no_cached_hits(&mut ui);
    });
}

#[test]
fn closing_a_clean_session_discards_cached_search_results() {
    run(|| {
        let host = Host::new();
        host.borrow_mut().seed_named(0, b"Reisnotities", b"duinen");
        let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
        let mut ui = controller(
            &host,
            EditMode::ReadOnly,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        ui.refresh().unwrap();
        ui.set_search_query("reis").unwrap();
        ui.close_clean().unwrap();
        assert_no_cached_hits(&mut ui);
        assert_eq!(
            ui.set_search_query(""),
            Err(Error::Storage(StorageError::Closed))
        );
        assert_no_cached_hits(&mut ui);
    });
}

fn assert_history_help(view: nieuw_os_materiaal::controller::View<'_>, expected: &str) {
    let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
    let count = Frame::new(view).semantics(&mut nodes).unwrap();
    let heading = nodes[..count]
        .iter()
        .find(|node| node.id == SemanticId::Heading)
        .unwrap();
    assert_eq!(heading.value, Some(expected));
}

#[test]
fn history_readonly_preview_does_not_advertise_or_perform_a_restore() {
    run(|| {
        let host = Host::new();
        host.borrow_mut().seed_named(0, b"Reis", b"Earlier");
        host.borrow_mut().seed_named(0, b"Reis", b"Current");
        let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
        let mut ui = controller(
            &host,
            EditMode::ReadOnly,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        ui.open(0).unwrap();
        ui.begin_history().unwrap();
        assert_history_help(ui.view(), UI.editor_read_only());
        assert_eq!(ui.view().proposed, Some("Earlier"));
        let before = mutations(&host.borrow());
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
        assert!(nodes[..count]
            .iter()
            .any(|n| n.id == SemanticId::RestoreHistory && !n.enabled && !n.actions.activate));
        assert!(ui.restore_selected_history().is_err());
        assert!(ui
            .activate_semantic(SemanticId::DuplicateDocument, ui.view().generation)
            .is_err());
        assert_eq!(mutations(&host.borrow()), before);
    });
}

#[test]
fn read_tool_history_preview_cannot_restore_through_semantics_or_direct_calls() {
    run(|| {
        let host = Host::new();
        host.borrow_mut().seed_named(0, b"Reis", b"Earlier");
        host.borrow_mut().seed_named(0, b"Reis", b"Current");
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
        ui.open(0).unwrap();
        ui.switch_tool().unwrap();
        assert_eq!(ui.view().tool, DocumentTool::Read);
        ui.begin_history().unwrap();
        assert_history_help(ui.view(), UI.editor_read_only());
        assert_eq!(ui.view().screen, Screen::History);
        assert_eq!(ui.view().proposed, Some("Earlier"));
        assert!(!ui.view().can_save);

        let before = mutations(&host.borrow());
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
        assert!(nodes[..count]
            .iter()
            .any(|node| node.id == SemanticId::RestoreHistory
                && !node.enabled
                && !node.actions.activate));
        let generation = ui.view().generation;
        assert_eq!(
            ui.activate_semantic(SemanticId::RestoreHistory, generation),
            Err(Error::InvalidInput)
        );
        assert_eq!(ui.restore_selected_history(), Err(Error::InvalidInput));
        assert_eq!(ui.view().screen, Screen::History);
        assert_eq!(ui.view().tool, DocumentTool::Read);
        assert_eq!(mutations(&host.borrow()), before);
        assert_eq!(host.borrow_mut().bytes(0), b"Current");
    });
}

#[test]
fn new_workspace_controls_stay_visible_and_tab_focus_has_a_semantic_node() {
    run(|| {
        for (w, h, scale) in [
            (320, 240, Scale::Percent100),
            (768, 536, Scale::Percent100),
            (1120, 660, Scale::Percent200),
            (1920, 1080, Scale::Percent200),
        ] {
            let host = Host::new();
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
            ui.resize(Viewport::new(w, h, scale, 2).unwrap()).unwrap();
            saved(&mut ui, "Original");
            ui.insert(" more").unwrap();
            ui.save().unwrap();
            while !ui.advance_save().unwrap() {}
            let mut seq = 0;
            for kind in 0..3 {
                match kind {
                    0 => ui.begin_rename().unwrap(),
                    1 => ui.begin_organize().unwrap(),
                    _ => ui.begin_history().unwrap(),
                }
                for _ in 0..12 {
                    let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
                    let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
                    let controls: Vec<_> = nodes[..count]
                        .iter()
                        .filter(|n| n.actions.activate || n.actions.set_value)
                        .collect();
                    assert!(
                        controls.iter().any(|n| n.focused),
                        "missing focused node at {w}x{h} {:?}",
                        ui.view().focus
                    );
                    for node in &controls {
                        assert!(node.bounds.x + node.bounds.width <= w);
                        assert!(node.bounds.y + node.bounds.height <= h);
                    }
                    for (index, a) in controls.iter().enumerate() {
                        for b in &controls[index + 1..] {
                            assert!(
                                !a.bounds.intersects(b.bounds),
                                "overlap {:?}/{:?} {w}x{h}",
                                a.id,
                                b.id
                            );
                        }
                    }
                    key(&mut ui, &mut seq, PhysicalKey::Tab);
                }
                key(&mut ui, &mut seq, PhysicalKey::Escape);
                assert_eq!(ui.view().screen, Screen::Editor);
            }
            assert_eq!(ui.view().focus, Focus::Document);
        }
    });
}

#[test]
fn history_arrows_preview_adjacent_versions_without_wrapping_or_restoring() {
    run(|| {
        let host = Host::new();
        host.borrow_mut().seed(0, b"First");
        host.borrow_mut().seed(0, b"Second");
        let (mut d, mut o, mut s) = ([0; 512], [0; 512], [0; 512]);
        let mut ui = controller(
            &host,
            EditMode::ReadWrite,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        let mut seq = 0;
        ui.open(0).unwrap();
        ui.begin_history().unwrap();
        let segment = |view: nieuw_os_materiaal::controller::View<'_>| {
            let layout = Layout::for_screen(view.viewport, Screen::History);
            let mut tile = [0; TILE_PIXELS];
            Frame::new(view)
                .render_tile(
                    layout.preview.x + layout.preview.width / 2,
                    layout.preview.y - 8,
                    &mut tile,
                )
                .unwrap();
            tile[0]
        };
        let muted = segment(ui.view());
        // With only one older revision, selector two has no marker.
        ui.select_history(2).unwrap();
        assert_eq!(ui.view().status, Status::PreviewUnavailable);
        assert_eq!(segment(ui.view()), muted);
        ui.select_history(1).unwrap();
        let requests = host.borrow().requests.len();
        key(&mut ui, &mut seq, PhysicalKey::Right);
        assert_ne!(segment(ui.view()), muted);
        assert_eq!(host.borrow().requests.len(), requests);
        key(&mut ui, &mut seq, PhysicalKey::Escape);
        host.borrow_mut().seed(0, b"Third");
        ui.open(0).unwrap();
        ui.begin_history().unwrap();
        let before = mutations(&host.borrow());
        for (arrow, slot, text) in [
            (PhysicalKey::Left, 2, Some("First")),
            (PhysicalKey::Right, 1, Some("Second")),
            (PhysicalKey::Right, 3, None),
        ] {
            key(&mut ui, &mut seq, arrow);
            assert_history_help(
                ui.view(),
                if text.is_some() {
                    UI.editor_restore_help()
                } else {
                    UI.editor_read_only()
                },
            );
            assert_eq!(ui.view().focus, Focus::HistoryVersion(slot));
            assert_eq!(ui.view().proposed, text);
            if slot != 1 {
                let requests = host.borrow().requests.len();
                key(&mut ui, &mut seq, arrow);
                assert_eq!(host.borrow().requests.len(), requests);
                assert_eq!(ui.view().focus, Focus::HistoryVersion(slot));
            }
        }
        assert_eq!(ui.restore_selected_history(), Err(Error::InvalidInput));
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
        let stops: Vec<_> = nodes[..count]
            .iter()
            .filter(|n| matches!(n.id, SemanticId::HistoryVersion(_)))
            .collect();
        assert_eq!(stops.len(), 3);
        for (i, stop) in stops.iter().enumerate() {
            assert_eq!(stop.label, format!("{} {}", UI.editor_revision(), i + 1));
            assert_eq!(stop.value.is_some(), i == 2);
        }
        assert_eq!(stops[2].value, Some(UI.compare_current()));
        assert!(nodes[..count].iter().any(|n| n.value == Some("Third")));
        assert!(
            !nodes[..count]
                .iter()
                .find(|n| n.id == SemanticId::RestoreHistory)
                .unwrap()
                .enabled
        );
        let centers: Vec<_> = stops
            .iter()
            .map(|n| n.bounds.x + n.bounds.width / 2)
            .collect();
        assert!(centers[0] < centers[1] && centers[1] < centers[2]);
        let layout = Layout::for_screen(ui.view().viewport, Screen::History);
        let y = layout.preview.y - 8;
        let marker = |view: nieuw_os_materiaal::controller::View<'_>, at: usize| {
            let mut tile = [0; TILE_PIXELS];
            Frame::new(view)
                .render_tile(centers[at], y - 4, &mut tile)
                .unwrap();
            tile[0]
        };
        let active = marker(ui.view(), 2);
        let rail = |view: nieuw_os_materiaal::controller::View<'_>, at: usize| {
            let mut tile = [0; TILE_PIXELS];
            let x = (centers[at] + centers[at + 1]) / 2;
            Frame::new(view).render_tile(x, y - 2, &mut tile).unwrap();
            tile[0]
        };
        assert_eq!(rail(ui.view(), 1), active);
        key(&mut ui, &mut seq, PhysicalKey::Left);
        key(&mut ui, &mut seq, PhysicalKey::Tab);
        assert_eq!(ui.view().focus, Focus::HistoryVersion(3));
        assert_eq!(ui.view().proposed, Some("Second"));
        assert_eq!(marker(ui.view(), 1), active);
        assert_ne!(active, marker(ui.view(), 2));
        assert_eq!(rail(ui.view(), 0), active);
        assert_ne!(rail(ui.view(), 1), active);
        // Focus is already on the right endpoint, but the preview is not.
        for (endpoint, slot, preview) in [
            (PhysicalKey::End, 3, None),
            (PhysicalKey::Home, 2, Some("First")),
            (PhysicalKey::End, 3, None),
        ] {
            key(&mut ui, &mut seq, endpoint);
            assert_eq!(ui.view().focus, Focus::HistoryVersion(slot));
            assert_eq!(ui.view().proposed, preview);
            let requests = host.borrow().requests.len();
            key(&mut ui, &mut seq, endpoint);
            assert_eq!(host.borrow().requests.len(), requests);
        }
        for (at, text) in [(0, Some("First")), (1, Some("Second")), (2, None)] {
            let x = centers[at];
            send(&mut ui, &mut seq, mouse(x, y, 1, 1));
            send(&mut ui, &mut seq, mouse(x, y, 0, 1));
            assert_eq!(ui.view().proposed, text);
            assert_eq!(marker(ui.view(), at), active);
            for segment in 0..2 {
                assert_eq!(rail(ui.view(), segment) == active, segment < at);
            }
            assert_ne!(marker(ui.view(), (at + 1) % 3), active);
        }
        // A release can carry the last movement across the revision track.
        send(&mut ui, &mut seq, mouse(centers[2], y, 1, 1));
        send(&mut ui, &mut seq, mouse(centers[1], y, 1, 0));
        send(&mut ui, &mut seq, mouse(centers[0], y, 0, 1));
        assert_eq!(ui.view().focus, Focus::HistoryVersion(2));
        assert_eq!(ui.view().proposed, Some("First"));
        for action in [SemanticId::RestoreHistory, SemanticId::DuplicateDocument] {
            let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
            let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
            let button = nodes[..count]
                .iter()
                .find(|n| n.id == action && n.enabled)
                .unwrap()
                .bounds;
            let (x, row) = (button.x + button.width / 2, button.y + button.height / 2);
            send(&mut ui, &mut seq, mouse(centers[1], y, 1, 1));
            send(&mut ui, &mut seq, mouse(x, row, 0, 1));
            send(&mut ui, &mut seq, mouse(x, row, 1, 1));
            send(&mut ui, &mut seq, mouse(centers[1], y, 0, 1));
            assert_eq!(ui.view().proposed, Some("First"));
            assert_eq!(ui.view().screen, Screen::History);
        }
        send(&mut ui, &mut seq, mouse(centers[0], y, 1, 1));
        send(&mut ui, &mut seq, Event::PointerLeave);
        send(&mut ui, &mut seq, mouse(centers[2], y, 0, 1));
        assert_eq!(ui.view().proposed, Some("First"));
        send(&mut ui, &mut seq, mouse(centers[0], y, 1, 1));
        send(&mut ui, &mut seq, mouse(centers[2], y, 0, 1));
        assert_eq!(ui.view().focus, Focus::HistoryVersion(3));
        assert_eq!(ui.view().proposed, None);
        key(&mut ui, &mut seq, PhysicalKey::Escape);
        assert_eq!(ui.view().contents, Some("Third"));
        assert_eq!(mutations(&host.borrow()), before);
    });
}

#[test]
fn history_page_keys_expose_all_wrapped_preview_rows_without_editing() {
    run(|| {
        let host = Host::new();
        let before =
            "Eerste regel\nTweede regel\nDerde regel\nVierde regel\nVijfde regel\nZesde regel";
        host.borrow_mut().seed_named(0, b"Reis", before.as_bytes());
        host.borrow_mut().seed_named(0, b"Reis", b"Current");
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
        ui.resize(Viewport::new(640, 480, Scale::Percent200, 2).unwrap())
            .unwrap();
        ui.open(0).unwrap();
        ui.begin_history().unwrap();
        let count = mutations(&host.borrow());
        let mut seq = 0;
        key(&mut ui, &mut seq, PhysicalKey::PageDown);
        assert!(ui.view().workspace.comparison().top > 0);
        assert_eq!(ui.view().contents, Some("Current"));
        for _ in 0..40 {
            key(&mut ui, &mut seq, PhysicalKey::PageDown);
        }
        let page = ui.view().workspace.comparison();
        assert!(page.top >= 4 && !page.more());
        for _ in 0..40 {
            key(&mut ui, &mut seq, PhysicalKey::PageUp);
        }
        assert_eq!(ui.view().workspace.comparison().top, 0);
        key(&mut ui, &mut seq, PhysicalKey::Escape);
        host.borrow_mut().seed_named(0, b"Reis", before.as_bytes());
        ui.open(0).unwrap();
        ui.begin_history().unwrap();
        key(&mut ui, &mut seq, PhysicalKey::Right);
        let requests = host.borrow().requests.len();
        for _ in 0..40 {
            key(&mut ui, &mut seq, PhysicalKey::PageDown);
        }
        assert!(!ui.view().workspace.comparison().more());
        assert!(compared(&ui).iter().any(|(_, v)| v.contains("Zesde regel")));
        assert_eq!(ui.restore_selected_history(), Err(Error::InvalidInput));
        key(&mut ui, &mut seq, PhysicalKey::Escape);
        assert_eq!(ui.view().contents, Some(before));
        assert_eq!(host.borrow().requests.len(), requests);
        assert_eq!(mutations(&host.borrow()), count);
    });
}

#[test]
fn a_large_earlier_version_is_compared_completely_before_it_is_restored() {
    run(|| {
        let host = Host::new();
        let previous = "Lange reisnotities. Café bij het water.\n".repeat(100);
        host.borrow_mut()
            .seed_named(0, b"Reis", previous.as_bytes());
        host.borrow_mut().seed_named(0, b"Reis", b"Current");
        let (mut d, mut o, mut s) = ([0; 8192], [0; 8192], [0; 8192]);
        let mut ui = controller(
            &host,
            EditMode::ReadWrite,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        ui.open(0).unwrap();
        ui.begin_history().unwrap();
        assert_eq!(ui.view().proposed, Some(previous.as_str()));
        // The notice about a version that is not there ends with the next one.
        ui.select_history(2).unwrap();
        assert_eq!(ui.view().status, Status::PreviewUnavailable);
        assert_eq!(ui.view().proposed, None);
        ui.select_history(1).unwrap();
        assert_eq!(ui.view().status, Status::Opened);
        // 100 lines and the empty one after the last line end.
        assert_eq!(ui.view().workspace.comparison().differences, 101);
        ui.restore_selected_history().unwrap();
        assert_eq!(ui.view().contents, Some(previous.as_str()));
        assert_eq!(host.borrow_mut().bytes(0), previous.as_bytes());
    });
}

/// What a screen reader gets for the comparison: label and value in order.
fn compared(ui: &Controller<'_, Port>) -> Vec<(String, String)> {
    let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
    let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
    nodes[..count]
        .iter()
        .filter(|n| matches!(n.id, SemanticId::HistoryPreview | SemanticId::Comparison(_)))
        .map(|n| (n.label.into(), n.value.unwrap_or("").into()))
        .collect()
}

#[test]
fn the_comparison_reads_the_same_in_columns_and_stacked_and_pages_without_a_keyboard() {
    run(|| {
        let earlier = "Vertrek\nHotel aan zee\nTerug\nOude regel";
        let current = "Vertrek\nHotel in de stad\nTerug\n\nNieuw\nSlot";
        for (width, scale) in [(1120, Scale::Percent100), (480, Scale::Percent100)] {
            let host = Host::new();
            host.borrow_mut().seed_named(0, b"Reis", earlier.as_bytes());
            host.borrow_mut().seed_named(0, b"Reis", current.as_bytes());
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
            ui.resize(Viewport::new(width, 660, scale, 2).unwrap())
                .unwrap();
            ui.open(0).unwrap();
            ui.begin_history().unwrap();
            let mut seen = Vec::new();
            loop {
                for part in compared(&ui) {
                    if !seen.contains(&part) {
                        seen.push(part);
                    }
                }
                let view = ui.view();
                if !view.workspace.comparison().more() {
                    break;
                }
                let generation = view.generation;
                ui.activate_semantic(SemanticId::NextPage, generation)
                    .unwrap();
            }
            // The focus never stays on a control that no longer works.
            assert_eq!(ui.view().focus, Focus::Previous);
            // Each page also says which revisions it compares and where it is.
            let sides = [(UI.compare_current(), 2), (UI.compare_proposed(), 1)]
                .map(|(side, n)| format!("{side} · {} {n}", UI.editor_revision()));
            assert!(sides
                .iter()
                .all(|side| seen.iter().any(|(label, _)| label == side)));
            assert!(seen.iter().any(|(label, _)| label.starts_with("1-")));
            seen.retain(|(label, _)| !sides.contains(label) && !label.contains("PgUp"));
            let part = |label: &str, value: &str| (label.to_string(), value.to_string());
            let line =
                |n: usize, kind: &str| part(&format!("{} {n} · {kind}", UI.compare_line()), "");
            assert_eq!(
                seen,
                [
                    part(UI.compare(), &format!("{} 4", UI.compare_count())),
                    line(2, UI.compare_changed()),
                    part(UI.compare_current(), "Hotel in de stad"),
                    part(UI.compare_proposed(), "Hotel aan zee"),
                    line(4, UI.compare_changed()),
                    part(UI.compare_current(), UI.compare_empty()),
                    part(UI.compare_proposed(), "Oude regel"),
                    line(5, UI.compare_only_current()),
                    part(UI.compare_current(), "Nieuw"),
                    line(6, UI.compare_only_current()),
                    part(UI.compare_current(), "Slot"),
                    part(UI.compare_whole(), ""),
                    part(UI.compare_same(), "Vertrek"),
                    part(UI.compare_same(), "Terug"),
                ],
                "{width}"
            );
            assert_eq!(mutations(&host.borrow()), 0);
        }
    });
}

#[test]
fn a_file_that_changed_is_compared_again_instead_of_restored() {
    run(|| {
        for selecting in [true, false] {
            let host = Host::new();
            host.borrow_mut().seed_named(0, b"Reis", b"Earlier");
            host.borrow_mut().seed_named(0, b"Reis", b"Current");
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
            ui.open(0).unwrap();
            ui.begin_history().unwrap();
            assert_eq!(ui.view().proposed, Some("Earlier"));
            host.borrow_mut().seed_named(0, b"Reis", b"Newer");
            let before = mutations(&host.borrow());
            if selecting {
                ui.select_history(1).unwrap();
            } else {
                ui.restore_selected_history().unwrap();
            }
            // Nothing was restored. The same earlier version, now the second
            // one, stands beside the text that is stored now.
            assert_eq!(mutations(&host.borrow()), before);
            assert_eq!(host.borrow_mut().bytes(0), b"Newer");
            let view = ui.view();
            assert_eq!(view.screen, Screen::History);
            assert_eq!(view.status, Status::ComparedAgain);
            assert_eq!(view.contents, Some("Newer"));
            assert_eq!(view.proposed, Some("Earlier"));
            assert_eq!(view.workspace.selected_history(), 2);
            // The second click of a double click restores nothing.
            let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
            let count = Frame::new(view).semantics(&mut nodes).unwrap();
            assert!(nodes[..count]
                .iter()
                .any(|n| n.id == SemanticId::RestoreHistory && !n.enabled));
            assert!(ui.restore_selected_history().is_err());
            assert_eq!(host.borrow_mut().bytes(0), b"Newer");
            // Another notice in the place of the question does not lift that.
            if selecting {
                ui.rebind_input(INPUT_EPOCH + 1).unwrap();
                assert_eq!(ui.view().status, Status::InputLost);
            } else {
                ui.clipboard_feedback(Status::ClipboardSelection).unwrap();
                assert_eq!(ui.view().status, Status::ClipboardSelection);
            }
            let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
            let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
            assert!(nodes[..count]
                .iter()
                .any(|n| n.id == SemanticId::RestoreHistory && !n.enabled));
            assert!(ui.restore_selected_history().is_err());
            assert_eq!(host.borrow_mut().bytes(0), b"Newer");
            // The renewed decision is about the version that is shown.
            ui.select_history(2).unwrap();
            ui.restore_selected_history().unwrap();
            assert_eq!(host.borrow_mut().bytes(0), b"Earlier");
            assert_eq!(ui.view().screen, Screen::Editor);
            assert_eq!(ui.view().proposed, None);
        }
    });
}

#[test]
fn a_version_that_left_the_history_is_not_replaced_by_another_one() {
    run(|| {
        let host = Host::new();
        for text in ["First", "Second", "Third"] {
            host.borrow_mut().seed_named(0, b"Reis", text.as_bytes());
        }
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
        ui.open(0).unwrap();
        ui.begin_history().unwrap();
        ui.select_history(2).unwrap();
        assert_eq!(ui.view().proposed, Some("First"));
        host.borrow_mut().seed_named(0, b"Reis", b"Fourth");
        let before = mutations(&host.borrow());
        ui.restore_selected_history().unwrap();
        let view = ui.view();
        assert_eq!(view.screen, Screen::History);
        assert_eq!(view.status, Status::VersionGone);
        assert_eq!(view.contents, Some("Fourth"));
        assert_eq!(view.proposed, None);
        assert_eq!(view.focus, Focus::FormCancel);
        assert!(ui.restore_selected_history().is_err());
        assert_eq!(mutations(&host.borrow()), before);
        // The person can still choose one of the versions that are kept.
        ui.select_history(1).unwrap();
        assert_eq!(ui.view().proposed, Some("Third"));
        assert_eq!(ui.view().status, Status::Opened);
        // Leaving the screen ends the view of the earlier text.
        key(&mut ui, &mut 0, PhysicalKey::Escape);
        assert_eq!(ui.view().screen, Screen::Editor);
        assert_eq!(ui.view().proposed, None);
    });
}

#[test]
fn a_restore_shows_the_name_it_brings_back_and_which_version_is_chosen() {
    run(|| {
        let host = Host::new();
        host.borrow_mut().seed_named(0, b"Reis", b"Text");
        host.borrow_mut().seed_named(0, b"Reis 2", b"Text");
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
        ui.open(0).unwrap();
        ui.begin_history().unwrap();
        let has = |ui: &Controller<'_, Port>, label: &str, value: &str| {
            compared(ui).contains(&(label.to_string(), value.to_string()))
        };
        assert!(has(&ui, UI.compare(), &format!("{} 1", UI.compare_count())));
        let name = format!("{} · {}", UI.compare_name(), UI.compare_changed());
        assert!(has(&ui, &name, ""));
        assert!(has(&ui, UI.compare_current(), "Reis 2"));
        assert!(has(&ui, UI.compare_proposed(), "Reis"));
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
        let chosen = nodes[..count]
            .iter()
            .find(|n| n.id == SemanticId::HistoryVersion(1))
            .and_then(|n| n.value)
            .unwrap();
        assert_eq!(
            chosen,
            format!("{} · {} 1", UI.compare_proposed(), UI.editor_revision())
        );
        // A restore takes its version out of the history and leaves a gap; the
        // volume does not name what lies behind it.
        host.borrow_mut().seed_named(0, b"Reis 3", b"Text");
        ui.open(0).unwrap();
        ui.begin_history().unwrap();
        ui.restore_selected_history().unwrap();
        assert_eq!(ui.view().title, b"Reis 2");
        ui.begin_history().unwrap();
        ui.select_history(2).unwrap();
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
        for (slot, revision) in [(2, 1), (1, 3), (3, 4)] {
            let node = nodes[..count]
                .iter()
                .find(|n| n.id == SemanticId::HistoryVersion(slot))
                .unwrap();
            assert_eq!(node.label, format!("{} {revision}", UI.editor_revision()));
            assert_eq!(node.value.is_some(), slot == 2);
        }
        let name = format!("{} · {}", UI.compare_name(), UI.compare_unknown());
        assert!(has(&ui, &name, ""), "{:?}", compared(&ui));
    });
}

#[test]
fn growing_the_window_moves_the_focus_from_a_page_button_that_disappears() {
    run(|| {
        let host = Host::new();
        host.borrow_mut().seed_named(0, b"Reis", b"a\nb");
        host.borrow_mut().seed_named(0, b"Reis", b"a\nc");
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
        ui.resize(Viewport::new(320, 240, Scale::Percent100, 2).unwrap())
            .unwrap();
        ui.open(0).unwrap();
        ui.begin_history().unwrap();
        let generation = ui.view().generation;
        ui.activate_semantic(SemanticId::NextPage, generation)
            .unwrap();
        let focus = ui.view().focus;
        assert!(matches!(focus, Focus::Next | Focus::Previous), "{focus:?}");
        ui.resize(Viewport::new(1120, 900, Scale::Percent100, 3).unwrap())
            .unwrap();
        let page = ui.view().workspace.comparison();
        assert!(page.top == 0 && !page.more());
        assert_eq!(ui.view().focus, Focus::FormCancel);
    });
}

#[test]
fn search_operates_on_the_visible_page_and_new_queries_start_at_the_top() {
    run(|| {
        for enter in [true, false] {
            let host = Host::new();
            for i in 0..6 {
                host.borrow_mut().seed_named(
                    i,
                    format!("Report {i}").as_bytes(),
                    &[b'A' + i as u8],
                );
            }
            let (mut d, mut o, mut s) = ([0; 512], [0; 512], [0; 512]);
            let mut ui = controller(
                &host,
                EditMode::ReadOnly,
                Buffers {
                    draft: &mut d,
                    original: &mut o,
                    staging: &mut s,
                },
            );
            ui.resize(Viewport::new(720, 400, Scale::Percent100, 2).unwrap())
                .unwrap();
            ui.refresh().unwrap();
            ui.set_search_query("Rep").unwrap();
            let mut seq = 0;
            key(&mut ui, &mut seq, PhysicalKey::PageDown);
            let first = ui.view().list_scroll;
            assert!(first > 0);
            let expected = ui.view().objects[first].object;
            let find = Event::Key(KeyboardEvent {
                key: PhysicalKey::F,
                action: KeyAction::Press,
                modifiers: KeyboardModifiers {
                    left_control: true,
                    ..Default::default()
                },
            });
            send(&mut ui, &mut seq, find);
            assert_eq!(ui.view().focus, Focus::Search);
            let requests = host.borrow().requests.len();
            key(&mut ui, &mut seq, PhysicalKey::Escape);
            assert_eq!(ui.view().focus, Focus::Filter);
            assert_eq!(ui.view().screen, Screen::Material);
            assert_eq!(ui.view().workspace.query(), "Rep");
            assert_eq!(ui.view().list_scroll, first);
            assert_eq!(host.borrow().requests.len(), requests);
            send(&mut ui, &mut seq, find);
            assert_eq!(ui.view().focus, Focus::Search);
            if enter {
                key(&mut ui, &mut seq, PhysicalKey::Enter);
                assert_eq!(
                    ui.view().contents.unwrap().as_bytes(),
                    &[b'A' + expected as u8]
                );
            } else {
                key(&mut ui, &mut seq, PhysicalKey::Down);
                assert_eq!(ui.view().focus, Focus::Object(first));
                ui.set_search_query("Report").unwrap();
                assert_eq!(ui.view().list_scroll, 0);
            }
        }
    });
}

#[test]
fn listed_search_results_require_a_fresh_selection_after_replacement() {
    run(|| {
        for route in 0..3 {
            let host = Host::new();
            host.borrow_mut().seed_named(0, b"Report", b"Original");
            let (mut d, mut o, mut s) = ([0; 512], [0; 512], [0; 512]);
            let mut ui = controller(
                &host,
                EditMode::ReadOnly,
                Buffers {
                    draft: &mut d,
                    original: &mut o,
                    staging: &mut s,
                },
            );
            ui.refresh().unwrap();
            ui.set_search_query("Report").unwrap();
            let mut seq = 0;
            if route == 1 {
                key(&mut ui, &mut seq, PhysicalKey::Down);
                assert_eq!(ui.view().focus, Focus::Object(0));
            }
            host.borrow_mut().seed_named(0, b"Report", b"Replacement");
            host.borrow_mut().requests.clear();
            let result = if route == 2 {
                ui.activate_semantic(SemanticId::Object(0), ui.view().generation)
            } else {
                ui.deliver(InputEnvelope {
                    epoch: INPUT_EPOCH,
                    sequence: seq + 1,
                    generation: 1,
                    event: Event::Key(KeyboardEvent {
                        key: PhysicalKey::Enter,
                        action: KeyAction::Press,
                        modifiers: KeyboardModifiers::default(),
                    }),
                })
            };
            assert_eq!(
                result,
                Err(Error::Storage(StorageError::Conflict)),
                "route {route}"
            );
            assert_eq!(ui.view().screen, Screen::Material);
            assert_eq!(host.borrow().requests.len(), 1);
            assert_eq!(host.borrow().requests[0].operation, wire::STAT);
            ui.refresh().unwrap();
            ui.activate_semantic(SemanticId::Object(0), ui.view().generation)
                .unwrap();
            assert_eq!(ui.view().contents, Some("Replacement"));
            assert!(!ui.editable());
        }
    });
}

#[test]
fn arrows_browse_read_only_search_results_without_opening_or_reading_again() {
    use nieuw_os_materiaal::sem1;
    use ui_core::semantics as sem;
    use PhysicalKey::{Down, Up};
    run(|| {
        let host = Host::new();
        for i in 0..6 {
            host.borrow_mut()
                .seed_named(i, format!("Reis {i}").as_bytes(), b"Duinen");
        }
        host.borrow_mut().seed_named(1, b"Reis 1", b"Zand");
        let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
        let mut ui = controller(
            &host,
            EditMode::ReadOnly,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        ui.resize(Viewport::new(800, 400, Scale::Percent100, 2).unwrap())
            .unwrap();
        ui.refresh().unwrap();
        // A lone match already has its revision in the side pane.
        let wide_subtitle = |frame: Frame<'_>, row| {
            let bounds = frame.layout().object(row);
            let mut pixels = Vec::new();
            for x in (56..bounds.width - 40).step_by(nieuw_os_materiaal::TILE_WIDTH as usize) {
                let mut tile = [0; TILE_PIXELS];
                frame
                    .render_tile(bounds.x + x, bounds.y + 40, &mut tile)
                    .unwrap();
                pixels.extend(tile);
            }
            pixels
        };
        let original = wide_subtitle(Frame::new(ui.view()), 0);
        // The second row has no side pane of its own. Its catalog metadata
        // should be as useful before filtering as it is in a multi-hit search.
        let requests = host.borrow().requests.len();
        let unfiltered = wide_subtitle(Frame::new(ui.view()), 1);
        let mut entries = ui.view().objects.to_vec();
        let mut changed = ui.view();
        entries[1].revision += 1;
        changed.objects = &entries;
        assert_ne!(wide_subtitle(Frame::new(changed), 1), unfiltered);
        assert_eq!(host.borrow().requests.len(), requests);
        ui.set_search_query("reis 0").unwrap();
        assert_eq!(ui.view().objects.len(), 1);
        assert_eq!(wide_subtitle(Frame::new(ui.view()), 0), original);
        ui.set_search_query("reis").unwrap();
        assert_eq!(ui.view().focus, Focus::Search);
        assert_eq!(ui.view().objects.len(), 6);
        assert_eq!(wide_subtitle(Frame::new(ui.view()), 1), unfiltered);
        let rows = Layout::new(ui.view().viewport).list_rows();
        assert!(rows < 6);
        let requests = host.borrow().requests.len();
        let mut seq = 0;
        for (direction, positions) in [
            (Down, &[0, 1, 2, 3, 4, 5, 5][..]),
            (Up, &[4, 3, 2, 1, 0, 0][..]),
        ] {
            for &expected in positions {
                key(&mut ui, &mut seq, direction);
                let view = ui.view();
                assert_eq!(view.screen, Screen::Material);
                assert_eq!(view.focus, Focus::Object(expected));
                assert!((view.list_scroll..view.list_scroll + rows).contains(&expected));
                assert_eq!(host.borrow().requests.len(), requests);
            }
        }
        // The narrow list describes the focused match without adding detail-pane actions.
        ui.resize(Viewport::new(720, 510, Scale::Percent100, 3).unwrap())
            .unwrap();
        ui.set_search_query("reis").unwrap();
        let requests = host.borrow().requests.len();
        let mut bytes = vec![0; sem::MAX_SNAPSHOT_BYTES];
        for (direction, object, revision, size) in [(Down, 0, 1, 6), (Down, 1, 2, 4), (Up, 0, 1, 6)]
        {
            key(&mut ui, &mut seq, direction);
            let view = ui.view();
            let len = sem1::encode(view, &mut bytes).unwrap();
            let mut nodes = [sem::Node::default(); MAX_SEMANTIC_NODES];
            let n = sem::decode(&bytes[..len], sem1::surface(&view), &mut nodes).unwrap();
            let tree = &nodes[..n];
            for action in [
                SemanticId::History,
                SemanticId::OpenDocument,
                SemanticId::DocumentTool,
            ] {
                assert!(!tree.iter().any(|node| node.id == sem1::id(action)));
            }
            let mut details = tree
                .iter()
                .filter(|node| node.role == sem::Role::ListItem && node.value.is_some());
            let row = details.next().unwrap();
            assert!(details.next().is_none());
            assert_eq!(row.id, sem1::id(SemanticId::Object(object)));
            assert!(row.states.contains(sem::States::FOCUSED));
            let expected = format!(
                "{}  ·  {} {revision}  ·  {size} {}",
                UI.device(),
                UI.editor_revision(),
                UI.fs_bytes()
            );
            assert_eq!(row.value, Some(expected.as_str()));
            // A stale row keeps its name and focus but loses the revision subtitle.
            let frame = Frame::new(view);
            let bounds = frame.layout().object(object as usize);
            let mut stale = view.objects.to_vec();
            stale[object as usize].revision += 1;
            let mut hidden = view;
            hidden.objects = &stale;
            let stale_frame = Frame::new(hidden);
            let subtitle = |frame: &Frame<'_>| {
                let mut tile = [0; TILE_PIXELS];
                frame
                    .render_tile(bounds.x + 56, bounds.y + 40, &mut tile)
                    .unwrap();
                tile
            };
            assert_ne!(subtitle(&frame), subtitle(&stale_frame));
        }
        assert_eq!(host.borrow().requests.len(), requests);
        ui.set_search_query("onbekend").unwrap();
        assert!(ui.view().objects.is_empty());
        let requests = host.borrow().requests.len();
        key(&mut ui, &mut seq, Down);
        assert_eq!(ui.view().focus, Focus::Search);
        key(&mut ui, &mut seq, PhysicalKey::Escape);
        assert_eq!(ui.view().focus, Focus::Filter);
        assert_eq!(ui.view().workspace.query(), "onbekend");
        assert_eq!(host.borrow().requests.len(), requests);
    });
}

#[test]
fn documents_returns_to_the_full_read_only_list_by_semantics_pointer_and_tab() {
    use nieuw_os_document_session::volume::ListFilter;
    use SemanticId::Documents;
    run(|| {
        let host = Host::new();
        host.borrow_mut().seed_named(0, b"Reis", b"Duinen");
        host.borrow_mut().seed_named(1, b"Lijst", b"Brood");
        let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
        let mut ui = controller(
            &host,
            EditMode::ReadOnly,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        ui.refresh().unwrap();
        let button = |ui: &Controller<'_, Port>| {
            let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
            let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
            nodes[..count]
                .iter()
                .find(|n| n.id == Documents && n.actions.activate)
                .map(|n| {
                    assert!(n.enabled);
                    assert_eq!(n.label, UI.documents());
                    (n.focused, n.bounds)
                })
        };
        let mut seq = 0;
        let writes = mutations(&host.borrow());
        assert!(button(&ui).is_none());
        for (route, w, h) in [
            (0, 960, 600),
            (1, 960, 600),
            (2, 960, 600),
            (1, 320, 240),
            (2, 600, 500),
        ] {
            ui.resize(Viewport::new(w, h, Scale::Percent100, 2).unwrap())
                .unwrap();
            if route == 1 {
                for id in [SemanticId::CollectionFilter, SemanticId::FilterSlot(1)] {
                    ui.activate_semantic(id, ui.view().generation).unwrap();
                }
                assert_eq!(ui.view().workspace.filter(), ListFilter::Uncollected);
                assert!(button(&ui).is_some());
            }
            let stale = ui.view().generation;
            ui.set_search_query("reis").unwrap();
            assert_eq!(ui.view().objects.len(), 1);
            let (_, b) = button(&ui).unwrap();
            let folder_tile = |ui: &Controller<'_, Port>| {
                let mut tile = [0; TILE_PIXELS];
                Frame::new(ui.view())
                    .render_tile(b.x + 4, b.y + b.height / 2, &mut tile)
                    .unwrap();
                tile
            };
            let shown = folder_tile(&ui);
            let requests = host.borrow().requests.len();
            assert_eq!(
                ui.activate_semantic(Documents, stale),
                Err(Error::StaleInput)
            );
            assert_eq!(host.borrow().requests.len(), requests);
            assert_eq!(ui.view().workspace.query(), "reis");
            match route {
                0 => ui
                    .activate_semantic(Documents, ui.view().generation)
                    .unwrap(),
                1 => {
                    for down in [1, 0] {
                        send(
                            &mut ui,
                            &mut seq,
                            mouse(b.x + b.width / 2, b.y + b.height / 2, down, 1),
                        );
                    }
                }
                _ => {
                    for _ in 0..MAX_SEMANTIC_NODES {
                        if button(&ui).unwrap().0 {
                            break;
                        }
                        key(&mut ui, &mut seq, PhysicalKey::Tab);
                    }
                    assert!(button(&ui).unwrap().0);
                    key(&mut ui, &mut seq, PhysicalKey::Enter);
                }
            }
            assert_ne!(shown, folder_tile(&ui));
            assert_eq!(ui.view().screen, Screen::Material);
            assert_eq!(ui.view().workspace.filter(), ListFilter::All);
            assert!(ui.view().workspace.query().is_empty());
            assert_eq!(ui.view().objects.len(), 2);
            assert!(!ui.editable());
            assert_eq!(ui.view().focus, Focus::Search);
            let before = host.borrow().requests.len();
            key(&mut ui, &mut seq, PhysicalKey::Down);
            assert_eq!(ui.view().focus, Focus::Object(0));
            assert_eq!(host.borrow().requests.len(), before);
            assert!(button(&ui).is_none());
        }
        for id in [
            SemanticId::CollectionFilter,
            SemanticId::FilterSlot(1),
            Documents,
        ] {
            ui.activate_semantic(id, ui.view().generation).unwrap();
        }
        assert_eq!(ui.view().focus, Focus::Filter);
        ui.set_search_query("reis").unwrap();
        ui.resize(Viewport::new(960, 320, Scale::Percent100, 3).unwrap())
            .unwrap();
        let (_, b) = button(&ui).unwrap();
        assert!(b.x + b.width <= Layout::new(ui.view().viewport).list_previous.x);
        ui.activate_semantic(Documents, ui.view().generation)
            .unwrap();
        assert!(button(&ui).is_none());
        assert_eq!(mutations(&host.borrow()), writes);
    });
}

#[test]
fn projects_navigation_tracks_the_active_filter_and_returns_focus() {
    run(|| {
        let host = Host::new();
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
        saved(&mut ui, "In the project");
        ui.begin_organize().unwrap();
        ui.set_form_value("Reis").unwrap();
        ui.confirm_form().unwrap();
        ui.request_back().unwrap();
        saved(&mut ui, "Separate");
        ui.request_back().unwrap();
        let before = mutations(&host.borrow());
        let mut seq = 0;
        for (generation, width, scale) in [
            (2, 888, Scale::Percent100),
            (3, 800, Scale::Percent200),
            (4, 600, Scale::Percent100),
        ] {
            let factor = scale.factor();
            ui.resize(Viewport::new(width * factor, 520 * factor, scale, generation).unwrap())
                .unwrap();
            for (slot, expected) in [(2, 0), (1, 1)] {
                ui.activate_semantic(SemanticId::CollectionFilter, ui.view().generation)
                    .unwrap();
                ui.activate_semantic(SemanticId::FilterSlot(slot), ui.view().generation)
                    .unwrap();
                assert_eq!(ui.view().objects.len(), 1);
                assert_eq!(ui.view().objects[0].object, expected);
                ui.activate_semantic(SemanticId::CollectionFilter, ui.view().generation)
                    .unwrap();
                assert_eq!(ui.view().focus, Focus::FilterSlot(slot));
                let frame = Frame::new(ui.view());
                let layout = frame.layout();
                assert!(layout.filter_slot(0).y >= layout.workspace_panel.y + 76);
                let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
                let count = frame.semantics(&mut nodes).unwrap();
                assert!(nodes[..count]
                    .iter()
                    .any(|node| node.id == SemanticId::Heading && node.label == UI.projects()));
                assert!(nodes[..count]
                    .iter()
                    .any(|node| node.id == SemanticId::FilterSlot(slot) && node.focused));
                key(&mut ui, &mut seq, PhysicalKey::Escape);
                assert_eq!(ui.view().focus, Focus::Filter);
                assert_eq!(ui.view().objects[0].object, expected);
            }
            ui.activate_semantic(SemanticId::CollectionFilter, ui.view().generation)
                .unwrap();
            ui.activate_semantic(SemanticId::FilterSlot(0), ui.view().generation)
                .unwrap();
            assert_eq!(ui.view().objects.len(), 2);
        }
        assert_eq!(mutations(&host.borrow()), before);
    });
}

type Conflict = fn(&Rc<RefCell<Host>>, &mut Controller<'_, Port>);
/// The document "Trip" is open with unsaved text while another writer stores it.
fn conflict(check: Conflict) {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(move || {
            let host = Host::new();
            host.borrow_mut().seed_named(0, b"Trip", b"Train at nine");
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
            ui.open(0).unwrap();
            ui.insert("Mine. ").unwrap();
            host.borrow_mut().seed_named(0, b"Trip 2", b"Train at ten");
            let before = mutations(&host.borrow());
            assert_eq!(
                try_save(&mut ui),
                Err(Error::Storage(StorageError::Conflict))
            );
            assert_eq!(ui.view().screen, Screen::Conflict);
            assert!(!host
                .borrow()
                .requests
                .iter()
                .skip(before)
                .any(|h| h.operation == wire::COMMIT));
            assert_eq!(ui.view().contents, Some("Mine. Train at nine"));
            check(&host, &mut ui);
        })
        .unwrap()
        .join()
        .unwrap();
}
fn try_save(ui: &mut Controller<'_, Port>) -> Result<(), Error> {
    ui.save()?;
    finish_save(ui)
}
fn finish_save(ui: &mut Controller<'_, Port>) -> Result<(), Error> {
    while ui.view().saving {
        ui.advance_save()?;
    }
    Ok(())
}
/// The controls that work, in the order of the semantic tree.
fn working(ui: &Controller<'_, Port>) -> Vec<SemanticId> {
    let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
    let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
    nodes[..count]
        .iter()
        .filter(|n| n.enabled && n.actions.activate)
        .map(|n| n.id)
        .collect()
}
fn choose(ui: &mut Controller<'_, Port>, id: SemanticId) -> Result<(), Error> {
    ui.activate_semantic(id, ui.view().generation)
}

#[test]
fn a_save_conflict_shows_both_texts_and_nothing_happens_until_a_choice() {
    conflict(|host, ui| {
        assert_eq!(ui.view().proposed, Some("Train at ten"));
        let shown = compared(ui);
        for (label, value) in [
            (UI.conflict_yours(), "Mine. Train at nine"),
            (UI.conflict_theirs(), "Train at ten"),
        ] {
            assert!(shown.contains(&(label.into(), value.into())), "{shown:?}");
        }
        // The draft kept its name, so every choice for this file gives "Trip 2".
        assert!(
            !shown.iter().any(|(_, value)| value.starts_with("Trip")),
            "{shown:?}"
        );
        let works = working(ui);
        for id in [
            SemanticId::KeepMine,
            SemanticId::UseStored,
            SemanticId::FormCancel,
            SemanticId::FormConfirm,
        ] {
            assert!(works.contains(&id), "{id:?}");
        }
        // Enter on the first focus decides nothing and keeps the text.
        let before = mutations(&host.borrow());
        assert_eq!(ui.view().focus, Focus::FormCancel);
        let mut seq = 0;
        key(ui, &mut seq, PhysicalKey::Enter);
        assert_eq!(ui.view().screen, Screen::Editor);
        assert_eq!(ui.view().contents, Some("Mine. Train at nine"));
        assert_eq!(mutations(&host.borrow()), before);
        // Save asks again, and so does Escape followed by Save.
        assert!(working(ui).contains(&SemanticId::Save));
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
        assert!(nodes[..count]
            .iter()
            .any(|n| n.label == UI.conflict_choose()));
        assert!(nodes[..count].iter().all(|n| n.label != UI.editor_save()));
        for _ in 0..2 {
            assert_eq!(
                choose(ui, SemanticId::Save),
                Err(Error::Storage(StorageError::Conflict))
            );
            assert_eq!(ui.view().screen, Screen::Conflict);
            key(ui, &mut seq, PhysicalKey::Escape);
            assert_eq!(ui.view().screen, Screen::Editor);
        }
        assert_eq!(mutations(&host.borrow()), before);
    });
}

#[test]
fn a_narrow_screen_draws_every_line_of_the_warning_that_text_is_lost() {
    conflict(|_, ui| {
        for scale in [Scale::Percent100, Scale::Percent200] {
            let f = scale.factor();
            // Top and bottom of each line of the warning, inside the panel. On the low
            // screen it is in small text, higher than a title. Its length decides per
            // language whether there is a second line.
            for (height, lines, warning) in [
                (240, [(2, 20), (21, 36)], UI.conflict_compact()),
                (480, [(60, 78), (78, 96)], UI.conflict_help()),
            ] {
                let viewport = Viewport::new(320 * f, height * f, scale, 2).unwrap();
                ui.resize(viewport).unwrap();
                let frame = Frame::new(ui.view());
                let l = Layout::for_screen(viewport, Screen::Conflict);
                let panel = l.workspace_panel;
                let right = if height < 360 {
                    l.list_previous.x - 8
                } else {
                    panel.x + panel.width - 16
                };
                let small = Font::new(Size::Small, Weight::Regular, f == 2);
                let both = small.measure(warning).div_ceil(f) > right - panel.x - 16;
                let mut ink = vec![std::collections::BTreeSet::new(); lines.len()];
                let mut tile = [0; TILE_PIXELS];
                for at in frame.tiles() {
                    let at = frame.render_tile(at.x, at.y, &mut tile).unwrap();
                    for (index, pixel) in tile[..(at.width * at.height) as usize].iter().enumerate()
                    {
                        let x = (at.x + index as u32 % at.width) / f;
                        let y = (at.y + index as u32 / at.width) / f;
                        if !(panel.x + 16..right).contains(&x) {
                            continue;
                        }
                        for (line, (top, bottom)) in lines.iter().enumerate() {
                            if (panel.y + top..panel.y + bottom).contains(&y) {
                                ink[line].insert(*pixel);
                            }
                        }
                    }
                }
                // A line without text has the one colour of the panel.
                let found: Vec<_> = ink.iter().map(|line| line.len() > 1).collect();
                assert_eq!(found, [true, both], "{height} {f}: {ink:?}");
            }
        }
    });
}

#[test]
fn keeping_mine_puts_it_on_top_and_leaves_the_other_text_in_the_history() {
    conflict(|host, ui| {
        choose(ui, SemanticId::KeepMine).unwrap();
        finish_save(ui).unwrap();
        assert_eq!(ui.view().screen, Screen::Editor);
        assert!(matches!(ui.view().status, Status::Saved { .. }));
        assert_eq!(host.borrow_mut().bytes(0), b"Mine. Train at nine");
        ui.begin_history().unwrap();
        assert_eq!(ui.view().proposed, Some("Train at ten"));
    });
}

#[test]
fn using_the_stored_version_writes_nothing_and_opens_what_was_compared() {
    conflict(|host, ui| {
        let before = mutations(&host.borrow());
        choose(ui, SemanticId::UseStored).unwrap();
        assert_eq!(ui.view().screen, Screen::Editor);
        assert_eq!(ui.view().status, Status::Opened);
        assert_eq!(ui.view().contents, Some("Train at ten"));
        assert_eq!(ui.view().title, b"Trip 2");
        assert!(!ui.view().document_dirty);
        assert_eq!(mutations(&host.borrow()), before);
        // The next change is a change of that version.
        ui.insert("Later: ").unwrap();
        try_save(ui).unwrap();
        assert_eq!(host.borrow_mut().bytes(0), b"Later: Train at ten");
    });
}

#[test]
fn keeping_both_stores_mine_as_a_second_file() {
    conflict(|host, ui| {
        choose(ui, SemanticId::FormConfirm).unwrap();
        finish_save(ui).unwrap();
        assert_eq!(ui.view().screen, Screen::Editor);
        assert_eq!(
            ui.view().title,
            ["Trip", UI.conflict_copy()].concat().as_bytes()
        );
        assert_eq!(host.borrow_mut().bytes(0), b"Train at ten");
        assert_eq!(host.borrow_mut().bytes(1), b"Mine. Train at nine");
    });
}

#[test]
fn a_file_that_changes_again_is_never_replaced_unseen() {
    conflict(|host, ui| {
        host.borrow_mut().seed_named(0, b"Trip", b"Train at noon");
        let result = choose(ui, SemanticId::KeepMine).and_then(|()| finish_save(ui));
        assert_eq!(result, Err(Error::Storage(StorageError::Conflict)));
        assert_eq!(ui.view().screen, Screen::Conflict);
        assert_eq!(ui.view().proposed, Some("Train at noon"));
        assert_eq!(ui.view().contents, Some("Mine. Train at nine"));
        assert_eq!(host.borrow_mut().bytes(0), b"Train at noon");
    });
}

#[test]
fn a_deleted_file_leaves_only_the_choice_of_a_new_file() {
    conflict(|host, ui| {
        let mut seq = 0;
        key(ui, &mut seq, PhysicalKey::Escape);
        host.borrow_mut().delete(0);
        assert_eq!(try_save(ui), Err(Error::Storage(StorageError::Conflict)));
        assert_eq!(ui.view().screen, Screen::Conflict);
        let works = working(ui);
        assert!(!works.contains(&SemanticId::KeepMine));
        assert!(!works.contains(&SemanticId::UseStored));
        for id in [SemanticId::KeepMine, SemanticId::UseStored] {
            assert_eq!(choose(ui, id), Err(Error::InvalidInput));
        }
        choose(ui, SemanticId::FormConfirm).unwrap();
        finish_save(ui).unwrap();
        assert_eq!(host.borrow_mut().bytes(1), b"Mine. Train at nine");
    });
}

#[test]
fn a_new_file_never_goes_on_top_of_the_file_that_took_its_place() {
    run(|| {
        let host = Host::new();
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
        ui.create().unwrap();
        ui.insert("Mine").unwrap();
        host.borrow_mut().seed_named(0, b"Other", b"Another file");
        assert_eq!(
            try_save(&mut ui),
            Err(Error::Storage(StorageError::Conflict))
        );
        assert!(!working(&ui).contains(&SemanticId::KeepMine));
        choose(&mut ui, SemanticId::FormConfirm).unwrap();
        finish_save(&mut ui).unwrap();
        assert_eq!(host.borrow_mut().bytes(0), b"Another file");
        assert_eq!(host.borrow_mut().bytes(1), b"Mine");
    });
}

#[test]
fn the_second_click_of_a_double_click_on_save_decides_nothing() {
    conflict(|host, ui| {
        let mut seq = 0;
        for slot in [1, 2] {
            key(ui, &mut seq, PhysicalKey::Escape);
            let b = Layout::for_screen(ui.view().viewport, Screen::Conflict).history_slot(slot);
            let (x, y) = (b.x + b.width / 2, b.y + b.height / 2);
            send(ui, &mut seq, mouse(x, y, 0, 0));
            assert!(try_save(ui).is_err());
            let before = mutations(&host.borrow());
            send(ui, &mut seq, mouse(x + 3, y, 1, 1));
            send(ui, &mut seq, mouse(x + 3, y, 0, 1));
            assert_eq!(ui.view().screen, Screen::Conflict);
            assert_eq!(ui.view().contents, Some("Mine. Train at nine"));
            assert_eq!(mutations(&host.borrow()), before);
        }
    });
}

/// Rests the pointer on a choice, saves into the question and clicks there.
fn click_where_the_question_opened(
    ui: &mut Controller<'_, Port>,
    seq: &mut u64,
    slot: usize,
    clicks: usize,
) -> (u32, u32) {
    key(ui, seq, PhysicalKey::Escape);
    let b = Layout::for_screen(ui.view().viewport, Screen::Conflict).history_slot(slot);
    let (x, y) = (b.x + b.width / 2, b.y + b.height / 2);
    send(ui, seq, mouse(x, y, 0, 0));
    assert!(try_save(ui).is_err());
    for _ in 0..clicks {
        send(ui, seq, mouse(x, y, 1, 1));
        send(ui, seq, mouse(x, y, 0, 1));
    }
    (x, y)
}

#[test]
fn clicks_on_one_spot_never_erase_the_draft() {
    conflict(|_, ui| {
        let mut seq = 0;
        // In a small window at 200 % Save lies under Use stored.
        let (x, y) = click_where_the_question_opened(ui, &mut seq, 2, 4);
        assert_eq!(ui.view().screen, Screen::Conflict);
        assert_eq!(ui.view().contents, Some("Mine. Train at nine"));
        // After the pointer has moved the click is a choice.
        send(ui, &mut seq, mouse(x + 12, y, 0, 0));
        send(ui, &mut seq, mouse(x + 12, y, 1, 1));
        send(ui, &mut seq, mouse(x + 12, y, 0, 1));
        assert_eq!(ui.view().contents, Some("Train at ten"));
    });
    // A choice that loses nothing works from the second click.
    conflict(|host, ui| {
        click_where_the_question_opened(ui, &mut 0, 1, 2);
        finish_save(ui).unwrap();
        assert_eq!(host.borrow_mut().bytes(0), b"Mine. Train at nine");
    });
}

#[test]
fn the_names_of_both_sides_fit_before_the_text_in_a_narrow_window() {
    use nieuw_os_graphics::text::{Font, Size, Weight};
    for scale in [1, 2] {
        let font = Font::new(Size::Small, Weight::Regular, scale == 2);
        for name in [
            UI.conflict_yours(),
            UI.conflict_theirs(),
            UI.compare_current(),
            UI.compare_proposed(),
        ] {
            // The text starts 76 px after the name.
            assert!(font.measure(name) <= 74 * scale, "{name}");
        }
    }
}

#[test]
fn keeping_mine_follows_a_name_that_only_the_other_writer_changed() {
    conflict(|host, ui| {
        choose(ui, SemanticId::KeepMine).unwrap();
        finish_save(ui).unwrap();
        assert_eq!(ui.view().title, b"Trip 2");
        assert_eq!(host.borrow_mut().bytes(0), b"Mine. Train at nine");
    });
}

#[test]
fn stored_project_bytes_cannot_replace_the_draft() {
    conflict(|host, ui| {
        key(ui, &mut 0, PhysicalKey::Escape);
        host.borrow_mut().seed_named(0, b"Trip", b"BYUF\r\n\x1a\n");
        assert!(choose(ui, SemanticId::Save).is_err());
        assert_eq!(ui.view().screen, Screen::Conflict);
        assert_eq!(ui.view().proposed, None);
        assert!(choose(ui, SemanticId::UseStored).is_err());
        choose(ui, SemanticId::FormConfirm).unwrap();
        finish_save(ui).unwrap();
        assert_eq!(host.borrow_mut().bytes(1), b"Mine. Train at nine");
    });
}

#[test]
fn every_choice_says_what_it_does() {
    conflict(|_, ui| {
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
        for effect in [
            UI.conflict_mine_help(),
            UI.conflict_help(),
            UI.conflict_both_help(),
        ] {
            assert!(nodes[..count].iter().any(|n| n.value == Some(effect)));
        }
    });
}

#[test]
fn choose_asks_again_when_the_text_equals_what_was_opened() {
    conflict(|_, ui| {
        let mut seq = 0;
        key(ui, &mut seq, PhysicalKey::Escape);
        ui.undo().unwrap();
        assert!(!ui.view().document_dirty);
        assert_eq!(
            choose(ui, SemanticId::Save),
            Err(Error::Storage(StorageError::Conflict))
        );
        assert_eq!(ui.view().screen, Screen::Conflict);
    });
}

#[test]
fn closing_the_app_forgets_the_version_that_was_compared() {
    conflict(|_, ui| {
        assert!(ui.view().proposed.is_some());
        ui.request_app_close().unwrap();
        choose(ui, SemanticId::KeepEditing).unwrap();
        assert_eq!(ui.view().proposed, None);
        assert_eq!(ui.view().contents, Some("Mine. Train at nine"));
    });
}

#[test]
fn the_name_of_the_draft_is_compared_and_not_an_older_one() {
    run(|| {
        let host = Host::new();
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
        // A new file has no stored name at all.
        ui.create().unwrap();
        ui.insert("Mine").unwrap();
        host.borrow_mut().seed_named(0, b"Other", b"Another file");
        assert!(try_save(&mut ui).is_err());
        let shown = compared(&ui);
        for name in [UI.new_document(), "Other"] {
            assert!(shown.iter().any(|(_, value)| value == name), "{shown:?}");
        }
    });
}

#[test]
fn a_stored_file_that_cannot_be_read_still_lets_the_text_become_a_new_file() {
    conflict(|host, ui| {
        let mut seq = 0;
        key(ui, &mut seq, PhysicalKey::Escape);
        // Larger than what the table itself holds.
        host.borrow_mut().seed_named(0, b"Trip", &[b'x'; 3000]);
        host.borrow_mut().disk.fail_reads = true;
        assert!(try_save(ui).is_err());
        host.borrow_mut().disk.fail_reads = false;
        assert_eq!(ui.view().screen, Screen::Conflict);
        assert!(!working(ui).contains(&SemanticId::UseStored));
        choose(ui, SemanticId::FormConfirm).unwrap();
        finish_save(ui).unwrap();
        assert_eq!(host.borrow_mut().bytes(0), [b'x'; 3000]);
        assert_eq!(host.borrow_mut().bytes(1), b"Mine. Train at nine");
    });
}

#[test]
fn using_the_stored_version_resets_the_caret_also_when_its_details_cannot_be_read() {
    conflict(|host, ui| {
        host.borrow_mut().deny_domain_stat = true;
        let _ = choose(ui, SemanticId::UseStored);
        host.borrow_mut().deny_domain_stat = false;
        let view = ui.view();
        assert_eq!((view.screen, view.caret), (Screen::Editor, 0));
        assert_eq!(view.contents, Some("Train at ten"));
        ui.insert("Later: ").unwrap();
        try_save(ui).unwrap();
        assert_eq!(host.borrow_mut().bytes(0), b"Later: Train at ten");
    });
}

#[test]
fn a_small_screen_still_says_what_use_stored_does() {
    use nieuw_os_graphics::{Font, Size, Weight};
    for (width, height, scale) in [(800, 600, Scale::Percent200), (400, 300, Scale::Percent100)] {
        let Ok(viewport) = Viewport::new(width, height, scale, 1) else {
            continue;
        };
        let l = Layout::for_screen(viewport, Screen::Conflict);
        let room = l.list_previous.x - l.workspace_panel.x - 24;
        let font = Font::new(Size::Body, Weight::Semibold, false);
        assert!(viewport.logical_height() < 360);
        let width = font.measure(UI.conflict_compact());
        assert!(width <= room, "{width} of {room}");
    }
}

#[test]
fn returning_to_multiple_matches_restores_only_the_same_document_revision() {
    run(|| {
        for (initial, remaining, replaced, expected_row, namesakes) in [
            (0..6, 4, false, Some(2), false),
            (0..6, 4, false, Some(2), true),
            (0..6, 4, true, None, false),
            (0..6, 4, true, None, true),
            (0..6, 1, false, Some(0), false),
            (4..5, 2, false, None, false),
        ] {
            let host = Host::new();
            let growing = initial.end - initial.start == 1;
            for index in initial {
                host.borrow_mut().seed_named(
                    index,
                    format!("Report {}", if namesakes { 0 } else { index }).as_bytes(),
                    format!("text {index}").as_bytes(),
                );
            }
            let (mut d, mut o, mut s) = ([0; 512], [0; 512], [0; 512]);
            let mut ui = controller(
                &host,
                EditMode::ReadWrite,
                Buffers {
                    draft: &mut d,
                    original: &mut o,
                    staging: &mut s,
                },
            );
            ui.resize(Viewport::new(720, 400, Scale::Percent100, 2).unwrap())
                .unwrap();
            ui.refresh().unwrap();
            ui.set_search_query("Report").unwrap();
            let mut seq = 0;
            let row = if growing { 0 } else { 4 };
            for _ in 0..=row {
                key(&mut ui, &mut seq, PhysicalKey::Down);
            }
            assert_eq!(ui.view().focus, Focus::Object(row));
            let selected = ui.view().objects[row].object;
            key(&mut ui, &mut seq, PhysicalKey::Enter);
            assert_eq!(ui.view().screen, Screen::Editor);
            if namesakes {
                assert_eq!(ui.view().contents, Some("text 4"));
            }
            // A new match can precede the only result, or earlier matches can disappear.
            if growing {
                host.borrow_mut().seed_named(0, b"Report 0", b"text");
            } else {
                host.borrow_mut().seed_named(0, b"Other", b"text");
                host.borrow_mut().seed_named(1, b"Another", b"text");
            }
            if remaining == 1 {
                for index in [2, 3, 5] {
                    host.borrow_mut().seed_named(index, b"Other", b"text");
                }
            }
            if replaced {
                host.borrow_mut().seed_named(
                    selected,
                    if namesakes {
                        b"Report 0"
                    } else {
                        b"Report changed"
                    },
                    b"replacement",
                );
            }
            key(&mut ui, &mut seq, PhysicalKey::Escape);
            let view = ui.view();
            assert_eq!(view.screen, Screen::Material);
            assert_eq!(view.objects.len(), remaining);
            if let Some(row) = expected_row {
                assert_eq!(view.objects[row].object, selected);
                assert_eq!(view.focus, Focus::Object(row));
                assert!((view.list_scroll
                    ..view.list_scroll + Layout::new(view.viewport).list_rows())
                    .contains(&row));
            } else {
                // A sole match becoming ambiguous must not arm a row for Delete.
                assert_eq!(view.focus, Focus::New);
            }
        }
    });
}

#[test]
fn matching_names_show_listed_sizes_before_selection_without_extra_reads() {
    run(|| {
        let host = Host::new();
        host.borrow_mut().seed_named(0, b"Report", b"four");
        host.borrow_mut().seed_named(1, b"Report", b"seven!!");
        let (mut d, mut o, mut s) = ([0; 512], [0; 512], [0; 512]);
        let mut ui = controller(
            &host,
            EditMode::ReadOnly,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        ui.resize(Viewport::new(1024, 600, Scale::Percent100, 2).unwrap())
            .unwrap();
        ui.refresh().unwrap();
        for filtered in [false, true] {
            if filtered {
                ui.set_search_query("report").unwrap();
            }
            let requests = host.borrow().requests.len();
            let view = ui.view();
            if filtered {
                assert_eq!(view.focus, Focus::Search);
            }
            assert_eq!(view.objects.len(), 2);
            let mut other = view.objects.to_vec();
            other[1].length = other[0].length;
            let mut equal = view;
            equal.objects = &other;
            let row = Layout::new(view.viewport).object(1);
            let frame = Frame::new(view);
            let reference = Frame::new(equal);
            assert!((0..256)
                .step_by(nieuw_os_materiaal::TILE_WIDTH as usize)
                .any(|dx| {
                    let paint = |frame: &Frame<'_>| {
                        let mut tile = [0; TILE_PIXELS];
                        frame
                            .render_tile(row.x + 56 + dx, row.y + 40, &mut tile)
                            .unwrap();
                        tile
                    };
                    paint(&frame) != paint(&reference)
                }));
            assert_eq!(host.borrow().requests.len(), requests);
        }

        // Even the revisions match. The name and row number cannot identify the document.
        let mut seq = 0;
        for _ in 0..2 {
            key(&mut ui, &mut seq, PhysicalKey::Down);
        }
        let view = ui.view();
        assert_eq!(view.objects[0].revision, view.objects[1].revision);
        assert_eq!(view.focus, Focus::Object(1));
        key(&mut ui, &mut seq, PhysicalKey::Enter);
        assert_eq!(ui.view().contents, Some("seven!!"));
        host.borrow_mut().seed_named(0, b"Other", b"four");
        key(&mut ui, &mut seq, PhysicalKey::Escape);
        let view = ui.view();
        assert_eq!(view.focus, Focus::Refresh);
        assert_eq!(view.objects.len(), 1);
        // Read-only Back must not arm a match. Enter refreshes the list.
        key(&mut ui, &mut seq, PhysicalKey::Enter);
        assert_eq!(ui.view().screen, Screen::Material);
        ui.set_search_query("repor").unwrap();
        key(&mut ui, &mut seq, PhysicalKey::Down);
        let view = ui.view();
        assert_eq!(view.focus, Focus::Object(0));
        assert_eq!(view.objects[0].object, 1);
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = Frame::new(view).semantics(&mut nodes).unwrap();
        assert!(nodes[..count]
            .iter()
            .any(|node| node.focused && node.id == SemanticId::Object(1) && node.value.is_some()));
        key(&mut ui, &mut seq, PhysicalKey::Enter);
        assert_eq!(ui.view().contents, Some("seven!!"));
    });
}

#[test]
fn versions_return_to_the_same_unfiltered_document() {
    run(|| {
        for replaced in [false, true] {
            let host = Host::new();
            host.borrow_mut().seed(0, b"Other");
            host.borrow_mut().seed_named(1, b"Minutes", b"Earlier");
            host.borrow_mut().seed_named(1, b"Minutes", b"Current");
            let (mut d, mut o, mut s) = ([0; 512], [0; 512], [0; 512]);
            let mut ui = controller(
                &host,
                EditMode::ReadWrite,
                Buffers {
                    draft: &mut d,
                    original: &mut o,
                    staging: &mut s,
                },
            );
            ui.refresh().unwrap();
            ui.activate_semantic(SemanticId::Object(1), ui.view().generation)
                .unwrap();
            ui.begin_history().unwrap();
            assert_eq!(ui.view().proposed, Some("Earlier"));
            fn heading(view: nieuw_os_materiaal::controller::View<'_>) -> &str {
                let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
                let count = Frame::new(view).semantics(&mut nodes).unwrap();
                nodes[..count]
                    .iter()
                    .find(|node| node.id == SemanticId::Heading)
                    .unwrap()
                    .label
            }
            assert_eq!(
                heading(ui.view()),
                format!("Minutes · {}", UI.editor_versions())
            );
            ui.activate_semantic(SemanticId::HistoryVersion(3), ui.view().generation)
                .unwrap();
            assert_eq!(
                heading(ui.view()),
                format!("Minutes · {}", UI.editor_versions())
            );
            assert!(ui
                .activate_semantic(SemanticId::DuplicateDocument, ui.view().generation)
                .is_err());
            let mut stale = ui.view();
            stale.title = b"Another";
            assert_eq!(heading(stale), UI.editor_versions());
            let mut unavailable = ui.view();
            unavailable.can_inspect = false;
            assert_eq!(heading(unavailable), UI.editor_versions());
            let mut seq = 0;
            key(&mut ui, &mut seq, PhysicalKey::Escape);
            assert_eq!(ui.view().contents, Some("Current"));
            if replaced {
                host.borrow_mut().seed(1, b"Replacement");
            }
            let before = mutations(&host.borrow());
            key(&mut ui, &mut seq, PhysicalKey::Escape);
            assert_eq!(ui.view().screen, Screen::Material);
            if replaced {
                assert_eq!(ui.view().focus, Focus::New);
            } else {
                assert_eq!(ui.view().focus, Focus::Object(1));
                ui.activate_semantic(SemanticId::History, ui.view().generation)
                    .unwrap();
                assert_eq!(ui.view().contents, Some("Current"));
                assert_eq!(ui.view().proposed, Some("Earlier"));
            }
            assert_eq!(mutations(&host.borrow()), before);
        }
    });
}

#[test]
fn files_preview_belongs_only_to_the_opened_revision() {
    run(|| {
        let host = Host::new();
        host.borrow_mut().seed(0, b"Previous other");
        host.borrow_mut().seed(0, b"Other");
        host.borrow_mut().seed_named(1, b"Match", b"Earlier match");
        host.borrow_mut()
            .seed_named(1, b"Match", b"Read this line\nSecond line");
        let (mut d, mut o, mut s) = ([0; 512], [0; 512], [0; 512]);
        let mut ui = controller(
            &host,
            EditMode::ReadWrite,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        ui.refresh().unwrap();
        fn tile(view: nieuw_os_materiaal::controller::View<'_>) -> [u32; TILE_PIXELS] {
            line_tile(view, 0)
        }
        fn line_tile(
            view: nieuw_os_materiaal::controller::View<'_>,
            line: u32,
        ) -> [u32; TILE_PIXELS] {
            let scale = view.viewport.scale().factor();
            let frame = Frame::new(view);
            let layout = frame.layout();
            let mut pixels = [0; TILE_PIXELS];
            frame
                .render_tile(
                    (layout.search.x + 19) * scale,
                    (layout.object(1).y + 100 + nieuw_os_materiaal::design::LINE_HEIGHT * line)
                        * scale,
                    &mut pixels,
                )
                .unwrap();
            pixels
        }
        fn subtitle(
            view: nieuw_os_materiaal::controller::View<'_>,
            row: usize,
        ) -> [u32; TILE_PIXELS] {
            let scale = view.viewport.scale().factor();
            let frame = Frame::new(view);
            let bounds = frame.layout().object(row);
            let mut pixels = [0; TILE_PIXELS];
            frame
                .render_tile(
                    (bounds.x + 56) * scale,
                    (bounds.y + 40) * scale,
                    &mut pixels,
                )
                .unwrap();
            pixels
        }
        let empty = tile(ui.view());
        ui.activate_semantic(SemanticId::Object(1), ui.view().generation)
            .unwrap();
        ui.request_back().unwrap();
        let requests = host.borrow().requests.len();
        let view = ui.view();
        assert_ne!(tile(view), empty);
        let mut other = view;
        other.contents = Some("Read this line");
        assert_ne!(line_tile(view, 1), line_tile(other, 1));
        other.contents = Some("Read this line\nSecond line\nThird line\nFourth line");
        assert_ne!(line_tile(view, 2), line_tile(other, 2));
        assert_eq!(line_tile(view, 3), line_tile(other, 3));
        for scale in [Scale::Percent100, Scale::Percent200] {
            let f = scale.factor();
            for (height, lines) in [(410, 1), (520, 3)] {
                other.viewport = Viewport::new(800 * f, height * f, scale, 2).unwrap();
                // A short final visible line still needs a continuation mark
                // when another paragraph exists below the preview.
                let last = |contents| {
                    let mut sample = other;
                    sample.contents = Some(contents);
                    let frame = Frame::new(sample);
                    let l = frame.layout();
                    let mut tile = [0; TILE_PIXELS];
                    let y =
                        l.object(1).y + 100 + (lines - 1) * nieuw_os_materiaal::design::LINE_HEIGHT;
                    frame
                        .render_tile((l.search.x + 19) * f, (y + 8) * f, &mut tile)
                        .unwrap();
                    tile
                };
                let (whole, longer, changed) = if lines == 1 {
                    ("i", "i\nMore", "i\nOther")
                } else {
                    ("A\nB\ni", "A\nB\ni\nMore", "A\nB\ni\nOther")
                };
                assert_ne!(last(whole), last(longer), "{height} at {f}x");
                assert_eq!(last(longer), last(changed));
                let mut blank = other;
                blank.protected = true;
                for line in 0..4 {
                    assert_eq!(
                        line_tile(other, line) != line_tile(blank, line),
                        line < lines,
                        "{height} at {f}x, line {line}"
                    );
                }
            }
        }
        other = view;
        other.contents = Some("This paragraph is deliberately wider than the detail column and continues on the following line.");
        let mut blank = other;
        blank.contents = None;
        assert_ne!(line_tile(other, 1), line_tile(blank, 1));
        other = view;
        other.protected = true;
        assert_eq!(tile(other), empty);
        assert_eq!(subtitle(other, 1), subtitle(blank, 1));
        other = view;
        other.document_dirty = true;
        assert_eq!(tile(other), empty);
        assert_eq!(subtitle(other, 1), subtitle(blank, 1));
        other = view;
        other.saving = true;
        assert_eq!(tile(other), empty);
        assert_eq!(subtitle(other, 1), subtitle(blank, 1));
        other = view;
        other.can_inspect = false;
        assert_eq!(tile(other), empty);
        assert_eq!(subtitle(other, 1), subtitle(blank, 1));
        other = view;
        other.contents = Some("ZZZZZZZZ");
        assert_ne!(subtitle(view, 1), subtitle(other, 1));
        assert_eq!(subtitle(view, 0), subtitle(other, 0));
        let mut next_line = view;
        next_line.contents = Some("Read this line\nDifferent second line");
        assert_eq!(subtitle(view, 1), subtitle(next_line, 1));
        assert_ne!(tile(view), tile(other));
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = Frame::new(other).semantics(&mut nodes).unwrap();
        for node in &nodes[..count] {
            assert!(!node.label.contains("ZZZZ"));
            assert!(!node.value.unwrap_or("").contains("ZZZZ"));
        }
        let mut rows = view.objects.to_vec();
        rows[1].revision += 1;
        other = view;
        other.objects = &rows;
        assert_eq!(tile(other), empty);
        assert_eq!(host.borrow().requests.len(), requests);
        let mut seq = 0;
        key(&mut ui, &mut seq, PhysicalKey::Up);
        assert_eq!(ui.view().focus, Focus::Object(0));
        assert_eq!(tile(ui.view()), empty);
        assert_eq!(host.borrow().requests.len(), requests);
        key(&mut ui, &mut seq, PhysicalKey::Down);
        assert_ne!(tile(ui.view()), empty);
        let selected = tile(ui.view());
        for focus in [
            Focus::FileVersions(1),
            Focus::FileOpen(1),
            Focus::FileRead(1),
        ] {
            key(&mut ui, &mut seq, PhysicalKey::Tab);
            assert_eq!(ui.view().focus, focus);
            assert_eq!(tile(ui.view()), selected);
        }
        key(&mut ui, &mut seq, PhysicalKey::Tab);
        assert_eq!(ui.view().focus, Focus::RecentlyDeleted);
        assert_eq!(tile(ui.view()), empty);
        assert_eq!(host.borrow().requests.len(), requests);
        // A list-level control must not silently retarget Alt+H to the first file.
        send(
            &mut ui,
            &mut seq,
            Event::Key(KeyboardEvent {
                key: PhysicalKey::H,
                action: KeyAction::Press,
                modifiers: KeyboardModifiers {
                    left_alt: true,
                    ..Default::default()
                },
            }),
        );
        assert_eq!(ui.view().screen, Screen::History);
        assert_eq!(ui.view().proposed, Some("Earlier match"));
        key(&mut ui, &mut seq, PhysicalKey::Escape);
        key(&mut ui, &mut seq, PhysicalKey::Escape);
        assert_eq!(ui.view().focus, Focus::Object(1));
        // A newly typed query never inherits an excerpt from an earlier selection.
        ui.set_search_query("Match").unwrap();
        assert_eq!(ui.view().objects.len(), 1);
        assert_eq!(tile(ui.view()), empty);
        key(&mut ui, &mut seq, PhysicalKey::Enter);
        assert_eq!(ui.view().screen, Screen::Editor);
        ui.request_back().unwrap();
        assert_eq!(ui.view().focus, Focus::Search);
        let requests = host.borrow().requests.len();
        assert_ne!(tile(ui.view()), empty);
        assert_eq!(host.borrow().requests.len(), requests);
        let mut no_text = ui.view();
        no_text.contents = None;
        assert_eq!(subtitle(ui.view(), 0), subtitle(no_text, 0));
        ui.set_search_query("Mat").unwrap();
        assert_eq!(ui.view().objects.len(), 1);
        assert_eq!(tile(ui.view()), empty);
        key(&mut ui, &mut seq, PhysicalKey::Down);
        assert_ne!(tile(ui.view()), empty);
        ui.volume_ended();
        let disconnected = ui.view();
        let mut hidden = disconnected;
        hidden.contents = None;
        assert_eq!(tile(disconnected), tile(hidden));
    });
}

#[test]
fn the_next_default_title_accounts_for_names_hidden_by_search() {
    run(|| {
        let host = Host::new();
        let base = UI.new_document();
        host.borrow_mut().seed_named(0, base.as_bytes(), b"First");
        host.borrow_mut()
            .seed_named(1, format!("{base} 2").as_bytes(), b"Second");
        let (mut d, mut o, mut s) = ([0; 512], [0; 512], [0; 512]);
        let mut ui = controller(
            &host,
            EditMode::ReadWrite,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        ui.refresh().unwrap();
        ui.set_search_query("zzq").unwrap();
        assert!(ui.view().objects.is_empty());
        let before = mutations(&host.borrow());
        ui.create().unwrap();
        assert_eq!(ui.view().title, format!("{base} 3").as_bytes());
        assert_eq!(mutations(&host.borrow()), before);
        assert_eq!(ui.document().draft().unwrap().object, 2);
    });
}

#[test]
fn duplicate_from_history_saves_only_the_selected_text_as_a_new_document() {
    run(|| {
        let host = Host::new();
        host.borrow_mut().seed_named(0, b"Minutes", b"Earlier");
        host.borrow_mut().seed_named(0, b"Minutes", b"Current");
        let (mut d, mut o, mut s) = ([0; 512], [0; 512], [0; 512]);
        let mut ui = controller(
            &host,
            EditMode::ReadWrite,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        ui.open(0).unwrap();
        ui.begin_history().unwrap();
        let generation = ui.view().generation;
        let before = mutations(&host.borrow());
        ui.activate_semantic(SemanticId::DuplicateDocument, generation)
            .unwrap();
        assert_eq!(ui.view().contents, Some("Earlier"));
        ui.cancel_save().unwrap();
        assert_eq!(mutations(&host.borrow()), before + 1); // BEGIN only, then ABORT
        assert!(!host
            .borrow()
            .requests
            .iter()
            .any(|h| h.operation == wire::COMMIT));
        assert_eq!(ui.document().draft().unwrap().object, 0);
        assert_eq!(ui.view().contents, Some("Current"));
        ui.begin_history().unwrap();
        assert!(ui
            .activate_semantic(SemanticId::DuplicateDocument, generation)
            .is_err());
        let mut seq = 0;
        for _ in 0..4 {
            key(&mut ui, &mut seq, PhysicalKey::Tab);
        }
        assert_eq!(ui.view().focus, Focus::CopyHistory);
        key(&mut ui, &mut seq, PhysicalKey::Enter);
        assert!(ui.view().saving);
        ui.cancel_save().unwrap();
        ui.begin_history().unwrap();
        let rect = Layout::for_screen(ui.view().viewport, Screen::History).form_restore;
        let (x, y) = (rect.x + rect.width / 2, rect.y + rect.height / 2);
        send(&mut ui, &mut seq, mouse(x, y, 1, 1));
        send(&mut ui, &mut seq, mouse(x, y, 0, 1));
        assert!(ui.view().saving);
        while !ui.advance_save().unwrap() {}
        assert_eq!(ui.view().screen, Screen::Editor);
        assert_eq!(ui.document().draft().unwrap().object, 1);
        assert_ne!(ui.view().title, b"Minutes");
        ui.request_back().unwrap();
        assert_eq!(ui.view().focus, Focus::Object(1));
        assert_eq!(ui.view().objects[1].object, 1);
        assert_eq!(ui.view().objects[1].revision, 1);
        key(&mut ui, &mut seq, PhysicalKey::Enter);
        assert_eq!(ui.view().contents, Some("Earlier"));
        ui.open(0).unwrap();
        assert_eq!(ui.view().revision, 2);
        assert_eq!(ui.view().contents, Some("Current"));
        ui.open(1).unwrap();
        assert_eq!(ui.view().revision, 1);
        assert_eq!(ui.view().contents, Some("Earlier"));
    });
}

#[test]
fn files_read_opens_only_the_selected_revision_without_editing() {
    run(|| {
        for (replaced, keyboard) in [(false, false), (false, true), (true, false)] {
            let host = Host::new();
            host.borrow_mut().seed_named(0, b"Note", b"First");
            host.borrow_mut().seed_named(1, b"Note", b"Second");
            let (mut d, mut o, mut s) = ([0; 512], [0; 512], [0; 512]);
            let mut ui = controller(
                &host,
                EditMode::ReadWrite,
                Buffers {
                    draft: &mut d,
                    original: &mut o,
                    staging: &mut s,
                },
            );
            ui.refresh().unwrap();
            let mut seq = 0;
            ui.resize(Viewport::new(900, 540, Scale::Percent100, 2).unwrap())
                .unwrap();
            for _ in 0..5 {
                key(&mut ui, &mut seq, PhysicalKey::Tab);
            }
            assert_eq!(ui.view().focus, Focus::Object(1));
            let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
            let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
            let read = nodes[..count]
                .iter()
                .find(|n| n.id == SemanticId::DocumentTool)
                .unwrap();
            assert_eq!(read.label, UI.editor_read());
            let r = read.bounds;
            let before = mutations(&host.borrow());
            if replaced {
                host.borrow_mut().seed_named(1, b"Note", b"Replacement");
                assert!(ui
                    .activate_semantic(SemanticId::DocumentTool, ui.view().generation)
                    .is_err());
                assert_eq!(ui.view().screen, Screen::Material);
            } else {
                if keyboard {
                    for _ in 0..3 {
                        key(&mut ui, &mut seq, PhysicalKey::Tab);
                    }
                    assert_eq!(ui.view().focus, Focus::FileRead(1));
                    key(&mut ui, &mut seq, PhysicalKey::Enter);
                } else {
                    for b in [1, 0] {
                        send(
                            &mut ui,
                            &mut seq,
                            mouse(r.x + r.width / 2, r.y + r.height / 2, b, 1),
                        );
                    }
                }
                assert_eq!(ui.view().screen, Screen::Editor);
                assert_eq!(ui.view().tool, DocumentTool::Read);
                assert_eq!(ui.view().contents, Some("Second"));
                assert!(ui.save().is_err());
                key(&mut ui, &mut seq, PhysicalKey::F4);
                assert_eq!(ui.view().tool, DocumentTool::Write);
                assert_eq!(ui.document().draft().unwrap().object, 1);
            }
            assert_eq!(mutations(&host.borrow()), before);
        }
    });
}

#[test]
fn history_actions_fit_the_native_library_surfaces() {
    for (width, height, scale) in [
        (880, 510, Scale::Percent100),
        (1120, 660, Scale::Percent200),
    ] {
        let layout = Layout::for_screen(
            Viewport::new(width, height, scale, 1).unwrap(),
            Screen::History,
        );
        let font = Font::new(Size::Body, Weight::Semibold, scale == Scale::Percent200);
        let mut last = 0;
        for (r, label) in [
            (layout.form_cancel, UI.esc_back()),
            (layout.form_confirm, UI.editor_restore()),
            (layout.form_restore, UI.fs_duplicate()),
        ] {
            assert!(
                r.x > last
                    && r.x + r.width <= layout.workspace_panel.x + layout.workspace_panel.width
            );
            assert!(
                font.measure(label) <= (r.width - 16) * scale.factor(),
                "{width}: {label} needs {} of {}",
                font.measure(label),
                (r.width - 16) * scale.factor()
            );
            last = r.x + r.width;
        }
    }
}

#[test]
fn returning_from_a_copy_requires_its_confirmed_revision() {
    run(|| {
        for replaced in [false, true] {
            let host = Host::new();
            host.borrow_mut().seed_named(0, b"Note", b"First");
            for text in [b"One".as_slice(), b"Two", b"Three"] {
                host.borrow_mut().seed_named(1, b"Note", text);
            }
            let (mut d, mut o, mut s) = ([0; 512], [0; 512], [0; 512]);
            let mut ui = controller(
                &host,
                EditMode::ReadWrite,
                Buffers {
                    draft: &mut d,
                    original: &mut o,
                    staging: &mut s,
                },
            );
            ui.resize(Viewport::new(900, 540, Scale::Percent100, 2).unwrap())
                .unwrap();
            ui.refresh().unwrap();
            ui.activate_semantic(SemanticId::Object(1), ui.view().generation)
                .unwrap();
            ui.begin_history().unwrap();
            ui.activate_semantic(SemanticId::DuplicateDocument, ui.view().generation)
                .unwrap();
            while !ui.advance_save().unwrap() {}
            assert_eq!(ui.document().draft().unwrap().object, 2);
            if replaced {
                host.borrow_mut().seed_named(2, ui.view().title, b"Other");
            }
            let before = mutations(&host.borrow());
            ui.request_back().unwrap();
            if replaced {
                assert_eq!(ui.view().focus, Focus::New);
            } else {
                assert_eq!(ui.view().focus, Focus::Object(2));
                // Versions follows the second row. Only Open and Read follow the third.
                let mut seq = 0;
                for focus in [Focus::FileOpen(2), Focus::FileRead(2)] {
                    key(&mut ui, &mut seq, PhysicalKey::Tab);
                    assert_eq!(ui.view().focus, focus);
                }
                key(&mut ui, &mut seq, PhysicalKey::Enter);
                assert_eq!(ui.view().tool, DocumentTool::Read);
                assert_eq!(ui.document().draft().unwrap().object, 2);
                assert_eq!(ui.view().revision, 1);
                assert_eq!(ui.view().contents, Some("Two"));
                ui.request_back().unwrap();
                ui.activate_semantic(SemanticId::Object(2), ui.view().generation)
                    .unwrap();
                assert_eq!(ui.view().contents, Some("Two"));
            }
            assert_eq!(mutations(&host.borrow()), before);
        }
    });
}

#[cfg(feature = "inter-atlas")]
#[test]
fn history_keeps_long_copy_names_distinguishable() {
    run(|| {
        for (width, height, scale) in [
            (880, 510, Scale::Percent100),
            (1120, 660, Scale::Percent200),
        ] {
            let pixels = |name: &[u8], inspect| {
                let host = Host::new();
                host.borrow_mut().seed_named(0, name, b"Earlier");
                host.borrow_mut().seed_named(0, name, b"Current");
                let (mut d, mut o, mut s) = ([0; 512], [0; 512], [0; 512]);
                let mut ui = controller(
                    &host,
                    EditMode::ReadWrite,
                    Buffers {
                        draft: &mut d,
                        original: &mut o,
                        staging: &mut s,
                    },
                );
                ui.resize(Viewport::new(width, height, scale, 2).unwrap())
                    .unwrap();
                ui.refresh().unwrap();
                ui.open(0).unwrap();
                ui.begin_history().unwrap();
                let mut view = ui.view();
                view.can_inspect = inspect;
                let frame = Frame::new(view);
                let layout = frame.layout();
                let factor = scale.factor();
                let mut result = Vec::new();
                for y in (layout.workspace_panel.y * factor..layout.history_slot(1).y * factor)
                    .step_by(8)
                {
                    for x in (layout.workspace_panel.x * factor..layout.list_previous.x * factor)
                        .step_by(32)
                    {
                        let mut tile = [0; TILE_PIXELS];
                        frame.render_tile(x, y, &mut tile).unwrap();
                        result.push(tile);
                    }
                }
                result
            };
            let first = b"WWWWWWWWWWWWWWWWWWW (copy).txt";
            let second = b"WWWWWWWWWWWWWWWWWWW (copy 2).txt";
            assert!(pixels(first, true) != pixels(second, true));
            assert!(pixels(first, false) == pixels(second, false));
        }
    });
}
