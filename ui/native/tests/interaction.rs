mod common;
use common::*;
use nieuw_os_document_session::{
    volume::{Buffers, Error as StorageError},
    EditMode,
};
use nieuw_os_graphics::text::labels::{DUTCH, ENGLISH, UI};
use nieuw_os_input_core::{CancelReason, Event};
use nieuw_os_materiaal::{
    controller::{Error, Focus, InputEnvelope, Screen, Status},
    design,
    render::{Error as RenderError, Frame, Role, SemanticId, SemanticNode, MAX_SEMANTIC_NODES},
    text, Scale, Viewport, TILE_PIXELS,
};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey, Ps2Mouse, Set1Keyboard};
use volume_core::wire;

fn envelope(sequence: u64, generation: u64, event: Event) -> InputEnvelope {
    InputEnvelope {
        epoch: INPUT_EPOCH,
        sequence,
        generation,
        event,
    }
}
fn key(key: PhysicalKey) -> Event {
    Event::Key(KeyboardEvent {
        key,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers::default(),
    })
}
fn control(key: PhysicalKey) -> Event {
    Event::Key(KeyboardEvent {
        key,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers {
            left_control: true,
            ..KeyboardModifiers::default()
        },
    })
}

fn assert_semantic_tree(nodes: &[SemanticNode<'_>], count: usize) {
    assert!(count <= nodes.len());
    for (index, node) in nodes[..count].iter().enumerate() {
        assert_ne!(node.id, SemanticId::Empty);
        if let Some(parent) = node.parent {
            assert!(nodes[..index].iter().any(|ancestor| ancestor.id == parent));
        }
        assert!(nodes[index + 1..count]
            .iter()
            .all(|other| other.id != node.id));
    }
}

fn pending_refresh_keeps_the_library_loading_impl() {
    let host = Host::new();
    host.borrow_mut().seed(0, b"Original");
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut link = volume(&host);
    link.defer_initial().unwrap();
    let mut ui = nieuw_os_materiaal::controller::Controller::new(
        link,
        EditMode::ReadWrite,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
        Viewport::new(800, 600, Scale::Percent100, 1).unwrap(),
        INPUT_EPOCH,
    )
    .unwrap();
    ui.wait_for_initial_list();
    assert!(!ui.view().editable);
    assert_eq!(ui.view().focus, Focus::Refresh);
    assert_eq!(
        ui.deliver(envelope(1, 1, key(PhysicalKey::Enter))),
        Err(Error::Storage(StorageError::Busy))
    );
    let initial = ui.view().status;
    assert_eq!(ui.refresh(), Err(Error::Storage(StorageError::Busy)));
    assert_eq!(ui.create(), Err(Error::Storage(StorageError::Busy)));
    assert_eq!(ui.view().status, initial);
    assert_eq!(ui.view().screen, Screen::Material);
    assert!(!ui.view().list_loaded);
    assert_eq!(host.borrow().sends, 0);
    let (send, receive) = volume_endpoints(&host);
    ui.activate_volume(EPOCH, 2, send, receive).unwrap();
    assert!(host.borrow().closed.is_empty());
    assert_eq!(host.borrow().sends, 0);
    ui.refresh().unwrap();
    assert_eq!(ui.view().screen, Screen::Material);
    assert!(ui.view().editable);
    assert_eq!(ui.view().focus, Focus::New);
    assert_eq!(ui.view().objects.len(), 1);
    ui.open(0).unwrap();
    assert_eq!(ui.view().contents, Some("Original"));
}

fn real_ps2_edit_stream_commit_list_and_reopen_impl() {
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
    ui.refresh().unwrap();
    assert!(ui.view().objects.is_empty());
    ui.create().unwrap();
    let mut keyboard = Set1Keyboard::new();
    let mut sequence = 0;
    for byte in [0x23, 0xa3, 0x17, 0x97] {
        if let Some(event) = keyboard.feed(byte).unwrap() {
            sequence += 1;
            ui.deliver(envelope(sequence, 1, Event::Key(event)))
                .unwrap();
        }
    }
    ui.insert("\nCafé op dit apparaat.").unwrap();
    assert_eq!(ui.view().contents, Some("hi\nCafé op dit apparaat."));
    assert!(ui.document().is_dirty());
    sequence += 1;
    ui.deliver(envelope(sequence, 1, control(PhysicalKey::S)))
        .unwrap();
    assert!(matches!(
        ui.view().status,
        Status::Saving { completed: 0, .. }
    ));
    assert!(!ui.advance_save().unwrap());
    assert!(matches!(ui.view().status,Status::Saving{completed,..} if completed>0));
    assert!(ui.advance_save().unwrap());
    assert_eq!(ui.view().status, Status::Saved { revision: 1 });
    ui.request_back().unwrap();
    assert_eq!(ui.view().screen, Screen::Material);
    assert_eq!(ui.view().objects.len(), 1);
    ui.open(0).unwrap();
    assert_eq!(ui.view().contents, Some("hi\nCafé op dit apparaat."));
    let end = "hi\nCafé op dit apparaat.".len();
    assert_eq!((ui.view().caret, ui.view().anchor), (end, end));
    let mut h = host.borrow_mut();
    assert_eq!(h.bytes(0), "hi\nCafé op dit apparaat.".as_bytes());
    assert_eq!(h.recover().entries[0].revision, 1);
    assert!(h.requests.iter().all(|r| r.epoch == EPOCH));
}

fn abort_retains_draft_and_does_not_publish_an_unsaved_revision_impl() {
    let host = Host::new();
    host.borrow_mut().seed(0, b"Original");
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
    ui.insert(&"Nieuw ".repeat(100)).unwrap();
    let expected = ui.view().contents.unwrap().to_owned();
    ui.save().unwrap();
    ui.advance_save().unwrap();
    assert_eq!(
        ui.insert("verboden"),
        Err(Error::Storage(StorageError::Busy))
    );
    ui.cancel_save().unwrap();
    assert_eq!(ui.view().contents, Some(expected.as_str()));
    assert!(ui.document().is_dirty());
    assert_eq!(ui.view().status, Status::Cancelled);
    let mut h = host.borrow_mut();
    assert!(h.requests.iter().any(|r| r.operation == wire::ABORT));
    assert!(!h.requests.iter().any(|r| r.operation == wire::COMMIT));
    assert_eq!(h.recover().entries[0].revision, 1);
    assert_eq!(h.bytes(0), b"Original");
}

fn lost_commit_never_becomes_saved_or_automatic_replay_impl() {
    let host = Host::new();
    host.borrow_mut().seed(0, b"Old");
    let (mut d, mut o, mut s) = ([0; 1024], [0; 1024], [0; 1024]);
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
    ui.insert("Keep ").unwrap();
    ui.save().unwrap();
    ui.advance_save().unwrap();
    host.borrow_mut().drop_commit = true;
    assert!(ui.advance_save().is_err());
    assert!(ui.document().is_uncertain());
    assert!(ui.document().is_closed());
    assert!(ui.document().is_dirty());
    assert_eq!(
        ui.view().status,
        Status::Failed(Error::Storage(StorageError::Uncertain))
    );
    assert!(!ui.view().can_save);
    let count = host.borrow().requests.len();
    assert_eq!(ui.save(), Err(Error::Storage(StorageError::Uncertain)));
    assert_eq!(count, host.borrow().requests.len());
    ui.rebind_input(99).unwrap();
    assert_eq!(
        ui.view().status,
        Status::Failed(Error::Storage(StorageError::Uncertain))
    );
    assert_eq!(ui.view().contents, Some("Keep Old"));
    // Returning local bytes to the originally loaded value must not turn an
    // unknown commit into a newly confirmed save.
    let mut select = envelope(1, 1, control(PhysicalKey::A));
    select.epoch = 99;
    ui.deliver(select).unwrap();
    ui.insert("Old").unwrap();
    assert!(!ui.document().is_dirty());
    assert_eq!(
        ui.view().status,
        Status::Failed(Error::Storage(StorageError::Uncertain))
    );
    assert_eq!(ui.save(), Err(Error::Storage(StorageError::Uncertain)));
    assert_eq!(count, host.borrow().requests.len());
    let mut h = host.borrow_mut();
    assert_eq!(h.closed.len(), 2);
    assert_eq!(h.recover().entries[0].revision, 2);
    assert_eq!(h.bytes(0), b"Keep Old");
}

fn conflict_revocation_and_io_error_keep_unconfirmed_work_visible_impl() {
    for fault in 0..3 {
        let host = Host::new();
        host.borrow_mut().seed(0, b"Original");
        let (mut d, mut o, mut s) = ([0; 1024], [0; 1024], [0; 1024]);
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
        ui.insert("Mine ").unwrap();
        match fault {
            0 => host.borrow_mut().seed(0, b"Their version"),
            1 => {
                let root = host.borrow().request_root;
                host.borrow_mut().engine.revoke(2, root).unwrap();
            }
            _ => host.borrow_mut().disk.fail = true,
        }
        let result = ui.save().and_then(|()| {
            while !ui.advance_save()? {}
            Ok(())
        });
        assert!(result.is_err());
        assert_eq!(ui.view().contents, Some("Mine Original"));
        assert!(ui.document().is_dirty());
        assert!(!matches!(ui.view().status, Status::Saved { .. }));
        if fault == 0 {
            assert!(ui.document().is_conflicted());
        }
        if fault == 1 {
            assert!(ui.document().is_closed());
        }
    }
}

fn sr06_failed_save_blocks_actions(modal: bool) {
    let mut modal_save_disabled = [false; 2];
    for (fault, disabled) in modal_save_disabled.iter_mut().enumerate() {
        let host = Host::new();
        host.borrow_mut().seed(0, b"Original");
        let (mut d, mut o, mut s) = ([0; 1024], [0; 1024], [0; 1024]);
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
        ui.insert("Mine ").unwrap();
        if fault == 0 {
            host.borrow_mut().seed(0, b"Their version");
        } else {
            let root = host.borrow().request_root;
            host.borrow_mut().engine.revoke(2, root).unwrap();
        }
        assert!(ui
            .save()
            .and_then(|()| {
                while !ui.advance_save()? {}
                Ok(())
            })
            .is_err());
        if fault == 0 {
            assert_eq!(ui.view().screen, Screen::Conflict);
            ui.activate_semantic(SemanticId::FormCancel, ui.view().generation)
                .unwrap();
        }
        assert!(!ui.view().can_save);
        assert_eq!(ui.view().contents, Some("Mine Original"));
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
        let save = nodes[..count]
            .iter()
            .find(|node| node.id == SemanticId::Save)
            .unwrap();
        if fault == 0 {
            // It no longer says Save: it opens the choice between the versions.
            assert_eq!(
                save.label,
                nieuw_os_graphics::text::labels::UI.conflict_choose()
            );
            assert!(save.enabled && !save.focused);
        } else {
            assert!(!save.enabled && !save.actions.activate && !save.focused);
            assert_eq!(
                ui.activate_semantic(SemanticId::Save, ui.view().generation),
                Err(Error::InvalidInput)
            );
        }
        if !modal {
            continue;
        }
        ui.request_back().unwrap();
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
        let save = nodes[..count]
            .iter()
            .find(|node| node.id == SemanticId::SaveAndBack)
            .unwrap();
        *disabled = !save.enabled && !save.actions.activate && !save.focused;
        let requests = host.borrow().requests.len();
        let generation = ui.view().generation;
        assert_eq!(
            ui.activate_semantic(SemanticId::SaveAndBack, generation),
            Err(Error::InvalidInput)
        );
        let layout = Frame::new(ui.view()).layout();
        let mut tile = [0; TILE_PIXELS];
        let rect = Frame::new(ui.view())
            .render_tile(
                layout.modal_save.x + layout.modal_save.width / 2,
                layout.modal_save.y + layout.modal_save.height - 8,
                &mut tile,
            )
            .unwrap();
        assert!(rect.width > 0);
        assert_eq!(tile[0], nieuw_os_graphics::theme::ORBITAAL_DARK.border);
        let mut sequence = 0;
        for reverse in [false, false, true, true] {
            sequence += 1;
            ui.deliver(envelope(
                sequence,
                1,
                Event::Key(KeyboardEvent {
                    key: PhysicalKey::Tab,
                    action: KeyAction::Press,
                    modifiers: KeyboardModifiers {
                        left_shift: reverse,
                        ..KeyboardModifiers::default()
                    },
                }),
            ))
            .unwrap();
            assert_ne!(ui.view().focus, Focus::SaveAndBack);
            assert_eq!(ui.view().screen, Screen::ConfirmClose);
        }
        assert_eq!(ui.view().focus, Focus::KeepEditing);
        let mut mouse = Ps2Mouse::new();
        for flags in [0x09, 0x08] {
            let mut input = None;
            for byte in [flags, 0, 0] {
                input = mouse.feed(byte).unwrap();
            }
            sequence += 1;
            ui.deliver(envelope(
                sequence,
                1,
                Event::Mouse {
                    input: input.unwrap(),
                    x: layout.modal_save.x + 8,
                    y: layout.modal_save.y + 8,
                },
            ))
            .unwrap();
            assert_eq!(ui.view().focus, Focus::KeepEditing);
            assert_eq!(ui.view().screen, Screen::ConfirmClose);
        }
        assert_eq!(
            ui.activate_semantic(SemanticId::SaveAndBack, generation),
            Err(Error::StaleInput)
        );
        for id in [SemanticId::KeepEditing, SemanticId::Discard] {
            let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
            let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
            assert!(nodes[..count]
                .iter()
                .any(|node| node.id == id && node.enabled && node.actions.activate));
        }
        sequence += 1;
        ui.deliver(envelope(sequence, 1, key(PhysicalKey::Enter)))
            .unwrap();
        assert_eq!(ui.view().screen, Screen::Editor);
        assert_eq!(ui.view().contents, Some("Mine Original"));
        assert!(!ui.document().is_saving());
        assert_eq!(host.borrow().requests.len(), requests);
    }
    if modal {
        assert_eq!(
            modal_save_disabled, [true; 2],
            "SR06 unavailable modal SaveAndBack must be disabled after [conflict, revoke]"
        );
    }
}

fn sr06_failed_save_blocks_editor_save_actions_impl() {
    sr06_failed_save_blocks_actions(false);
}

fn sr06_failed_save_blocks_modal_save_actions_impl() {
    sr06_failed_save_blocks_actions(true);
}

fn sr06_fresh_revoke_during_modal_save_restores_document_focus_impl() {
    let host = Host::new();
    host.borrow_mut().seed(0, b"Original");
    let (mut d, mut o, mut s) = ([0; 1024], [0; 1024], [0; 1024]);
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
    ui.insert("Mine ").unwrap();
    ui.request_back().unwrap();
    let generation = ui.view().generation;
    let root = host.borrow().request_root;
    host.borrow_mut().engine.revoke(2, root).unwrap();
    assert!(ui
        .activate_semantic(SemanticId::SaveAndBack, generation)
        .is_err());
    assert_eq!(ui.view().screen, Screen::Editor);
    assert!(!ui.view().can_save);
    assert_eq!(ui.view().focus, Focus::Document);
    assert_eq!(ui.view().contents, Some("Mine Original"));
    assert!(!ui.document().is_saving());
}

fn sr06_read_only_and_io_failures_keep_truthful_editor_state_impl() {
    for read_only in [true, false] {
        let host = Host::new();
        host.borrow_mut().seed(0, b"Original");
        let (mut d, mut o, mut s) = ([0; 1024], [0; 1024], [0; 1024]);
        let mut ui = controller(
            &host,
            if read_only {
                EditMode::ReadOnly
            } else {
                EditMode::ReadWrite
            },
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        ui.open(0).unwrap();
        if read_only {
            assert!(!ui.view().can_save);
            assert_eq!(ui.view().contents, Some("Original"));
            let requests = host.borrow().requests.len();
            assert_eq!(
                ui.activate_semantic(SemanticId::Save, ui.view().generation),
                Err(Error::InvalidInput)
            );
            assert_eq!(
                ui.set_semantic_value(SemanticId::Document, ui.view().generation, "forbidden"),
                Err(Error::InvalidInput)
            );
            assert_eq!(host.borrow().requests.len(), requests);
        } else {
            ui.insert("Mine ").unwrap();
            host.borrow_mut().disk.fail = true;
            assert!(ui
                .save()
                .and_then(|()| {
                    while !ui.advance_save()? {}
                    Ok(())
                })
                .is_err());
            assert_eq!(ui.view().contents, Some("Mine Original"));
            assert!(ui.document().is_dirty());
            assert!(matches!(ui.view().status, Status::Failed(_)));
            assert!(!ui.document().is_saving());
        }
        assert!(!matches!(ui.view().status, Status::Saved { .. }));
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
        let save = nodes[..count]
            .iter()
            .find(|node| node.id == SemanticId::Save)
            .unwrap();
        assert_eq!(save.enabled, ui.view().can_save);
        assert_eq!(save.actions.activate, ui.view().can_save);
        assert!(!save.focused || save.enabled);
        let mut h = host.borrow_mut();
        h.disk.fail = false;
        assert_eq!(h.recover().entries[0].revision, 1);
        assert_eq!(h.bytes(0), b"Original");
        if read_only {
            assert!(!h
                .requests
                .iter()
                .any(|request| request.operation == wire::COMMIT));
        } else {
            assert_eq!(
                h.requests
                    .iter()
                    .filter(|request| request.operation == wire::COMMIT)
                    .count(),
                1
            );
        }
    }
}

fn sr08_uncertain_semantics_never_offer_save_or_replay_impl() {
    let host = Host::new();
    host.borrow_mut().seed(0, b"Old");
    let (mut d, mut o, mut s) = ([0; 1024], [0; 1024], [0; 1024]);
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
    ui.insert("Keep ").unwrap();
    let old_generation = ui.view().generation;
    ui.save().unwrap();
    ui.advance_save().unwrap();
    host.borrow_mut().drop_commit = true;
    assert!(ui.advance_save().is_err());
    let requests = host.borrow().requests.len();
    for stage in 0..3 {
        if stage == 1 {
            ui.rebind_input(99).unwrap();
        } else if stage == 2 {
            let mut select = envelope(1, 1, control(PhysicalKey::A));
            select.epoch = 99;
            ui.deliver(select).unwrap();
            ui.insert("Old").unwrap();
        }
        assert!(ui.document().is_uncertain());
        assert!(!ui.document().is_saving());
        assert!(!ui.view().can_save);
        assert_eq!(
            ui.view().status,
            Status::Failed(Error::Storage(StorageError::Uncertain))
        );
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
        let save = nodes[..count]
            .iter()
            .find(|node| node.id == SemanticId::Save)
            .unwrap();
        assert!(!save.enabled && !save.actions.activate && !save.focused);
        let status = nodes[..count]
            .iter()
            .find(|node| node.id == SemanticId::Status)
            .unwrap();
        assert_eq!(
            status.label,
            nieuw_os_materiaal::render::status_label(Status::Failed(Error::Storage(
                StorageError::Uncertain
            )))
        );
        match UI.language_tag() {
            "nl" => assert_eq!(status.label, "Opslaan onzeker. Je tekst blijft open."),
            "en" => assert_eq!(status.label, "Save uncertain. Text stays open."),
            tag => panic!("Missing uncertain status for {tag}"),
        }
        assert_eq!(status.label, UI.fs_storage_uncertain());
        assert_eq!(
            ENGLISH.fs_storage_uncertain(),
            "Save uncertain. Text stays open."
        );
        assert_eq!(
            DUTCH.fs_storage_uncertain(),
            "Opslaan onzeker. Je tekst blijft open."
        );
        assert!(nodes[..count]
            .iter()
            .all(|node| !node.label.contains("Opnieuw") && !node.label.contains("Retry")));
        assert_eq!(
            ui.activate_semantic(SemanticId::Save, old_generation),
            Err(Error::StaleInput)
        );
        assert_eq!(
            ui.activate_semantic(SemanticId::Save, ui.view().generation),
            Err(Error::InvalidInput)
        );
        assert_eq!(ui.save(), Err(Error::Storage(StorageError::Uncertain)));
        assert_eq!(host.borrow().requests.len(), requests);
    }
    let mut h = host.borrow_mut();
    assert_eq!(
        h.requests
            .iter()
            .filter(|request| request.operation == wire::COMMIT)
            .count(),
        1
    );
    assert_eq!(h.recover().entries[0].revision, 2);
    assert_eq!(h.bytes(0), b"Keep Old");
}

fn wrong_reply_identity_cannot_populate_a_fake_object_list_impl() {
    let host = Host::new();
    host.borrow_mut().seed(0, b"Data");
    host.borrow_mut().wrong_reply = true;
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
    assert!(ui.refresh().is_err());
    assert!(!ui.view().list_loaded);
    assert!(ui.view().objects.is_empty());
    assert_eq!(host.borrow().closed.len(), 2);
}

fn dirty_close_defaults_to_cancel_and_only_explicit_discard_loses_edits_impl() {
    let host = Host::new();
    host.borrow_mut().seed(0, b"Original");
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
    ui.insert("New ").unwrap();
    ui.request_back().unwrap();
    assert_eq!(ui.view().screen, Screen::ConfirmClose);
    assert_eq!(ui.view().focus, Focus::KeepEditing);
    ui.deliver(envelope(1, 1, key(PhysicalKey::Escape)))
        .unwrap();
    assert_eq!(ui.view().screen, Screen::Editor);
    assert_eq!(ui.view().contents, Some("New Original"));
    ui.request_back().unwrap();
    ui.deliver(envelope(2, 1, key(PhysicalKey::Tab))).unwrap();
    assert_eq!(ui.view().focus, Focus::Discard);
    ui.deliver(envelope(3, 1, key(PhysicalKey::Enter))).unwrap();
    assert_eq!(ui.view().screen, Screen::Material);
    assert_eq!(host.borrow_mut().bytes(0), b"Original");
    assert!(!host
        .borrow()
        .requests
        .iter()
        .any(|r| r.operation == wire::COMMIT));
}

fn sr05_escape_preserves_dirty_document_from_every_dialog_focus_impl() {
    for scale in [Scale::Percent100, Scale::Percent200] {
        for (tabs, focus, id) in [
            (0, Focus::KeepEditing, SemanticId::KeepEditing),
            (1, Focus::Discard, SemanticId::Discard),
            (2, Focus::SaveAndBack, SemanticId::SaveAndBack),
        ] {
            let host = Host::new();
            host.borrow_mut().seed(0, b"Original");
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
            ui.resize(Viewport::new(800, 600, scale, 2).unwrap())
                .unwrap();
            ui.open(0).unwrap();
            ui.insert("New ").unwrap();
            let editor_generation = ui.view().generation;
            let request_count = host.borrow().requests.len();
            ui.request_back().unwrap();
            let mut sequence = 0;
            for _ in 0..tabs {
                sequence += 1;
                ui.deliver(envelope(sequence, 1, key(PhysicalKey::Tab)))
                    .unwrap();
            }
            assert_eq!(ui.view().focus, focus);
            {
                let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
                let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
                assert_semantic_tree(&nodes, count);
                let children: Vec<_> = nodes[..count]
                    .iter()
                    .filter(|node| node.parent == Some(SemanticId::CloseDialog))
                    .collect();
                assert_eq!(
                    children.iter().map(|node| node.id).collect::<Vec<_>>(),
                    [
                        SemanticId::SaveAndBack,
                        SemanticId::KeepEditing,
                        SemanticId::Discard
                    ]
                );
                assert!(children.iter().all(|node| {
                    node.role == Role::Button
                        && node.enabled
                        && node.actions.activate
                        && !node.actions.set_value
                }));
                let focused: Vec<_> = nodes[..count]
                    .iter()
                    .filter(|node| node.focused)
                    .map(|node| node.id)
                    .collect();
                assert_eq!(focused, [id]);
                for background in [
                    SemanticId::NewDocument,
                    SemanticId::Refresh,
                    SemanticId::Back,
                    SemanticId::Save,
                    SemanticId::Document,
                    SemanticId::Object(0),
                ] {
                    assert!(!nodes[..count].iter().any(|node| node.id == background));
                }
            }
            let dialog_generation = ui.view().generation;
            assert_eq!(
                ui.activate_semantic(SemanticId::SaveAndBack, editor_generation),
                Err(Error::StaleInput)
            );
            for background in [
                SemanticId::NewDocument,
                SemanticId::Refresh,
                SemanticId::Back,
                SemanticId::Save,
                SemanticId::Document,
                SemanticId::Object(0),
            ] {
                assert_eq!(
                    ui.activate_semantic(background, dialog_generation),
                    Err(Error::InvalidInput)
                );
            }
            assert_eq!(
                ui.set_semantic_value(SemanticId::Document, dialog_generation, "forbidden"),
                Err(Error::InvalidInput)
            );
            assert_eq!(ui.view().focus, focus);
            assert_eq!(ui.view().generation, dialog_generation);
            sequence += 1;
            ui.deliver(envelope(sequence, 1, key(PhysicalKey::Escape)))
                .unwrap();
            assert_eq!(ui.view().screen, Screen::Editor);
            assert_eq!(ui.view().focus, Focus::Document);
            assert_eq!(ui.view().contents, Some("New Original"));
            assert!(ui.document().is_dirty());
            assert!(!ui.document().is_saving());
            assert_eq!(
                ui.activate_semantic(SemanticId::Discard, dialog_generation),
                Err(Error::StaleInput)
            );
            let mut h = host.borrow_mut();
            assert_eq!(h.requests.len(), request_count);
            assert_eq!(h.bytes(0), b"Original");
            assert_eq!(h.recover().entries[0].revision, 1);
            assert!(!h.requests.iter().any(|r| r.operation == wire::COMMIT));
        }
    }
}

fn sr05_dialog_tab_and_shift_tab_wrap_without_leaving_modal_impl() {
    let host = Host::new();
    host.borrow_mut().seed(0, b"Original");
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
    ui.insert("New ").unwrap();
    ui.request_back().unwrap();
    let request_count = host.borrow().requests.len();
    let mut sequence = 0;
    for (reverse, expected) in [
        (false, Focus::Discard),
        (false, Focus::SaveAndBack),
        (false, Focus::KeepEditing),
        (true, Focus::SaveAndBack),
        (true, Focus::Discard),
        (true, Focus::KeepEditing),
    ] {
        sequence += 1;
        let event = Event::Key(KeyboardEvent {
            key: PhysicalKey::Tab,
            action: KeyAction::Press,
            modifiers: KeyboardModifiers {
                left_shift: reverse,
                ..KeyboardModifiers::default()
            },
        });
        ui.deliver(envelope(sequence, 1, event)).unwrap();
        assert_eq!(ui.view().focus, expected);
        assert_eq!(ui.view().screen, Screen::ConfirmClose);
        assert_eq!(ui.view().contents, Some("New Original"));
        assert!(ui.document().is_dirty());
        assert!(!ui.document().is_saving());
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
        assert_eq!(nodes[..count].iter().filter(|node| node.focused).count(), 1);
        assert!(nodes[..count].iter().any(|node| {
            node.focused
                && node.parent == Some(SemanticId::CloseDialog)
                && node.enabled
                && node.actions.activate
        }));
    }
    let mut h = host.borrow_mut();
    assert_eq!(h.requests.len(), request_count);
    assert_eq!(h.bytes(0), b"Original");
    assert!(!h.requests.iter().any(|r| r.operation == wire::COMMIT));
}

fn replay_cancel_and_old_focus_cannot_trigger_a_new_edit_impl() {
    let host = Host::new();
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
    ui.create().unwrap();
    ui.deliver(envelope(1, 3, key(PhysicalKey::A))).unwrap();
    assert_eq!(ui.view().contents, Some("a"));
    assert_eq!(
        ui.deliver(envelope(1, 3, key(PhysicalKey::B))),
        Err(Error::StaleInput)
    );
    ui.deliver(envelope(2, 3, Event::Cancel(CancelReason::FocusLost)))
        .unwrap();
    assert_eq!(
        ui.deliver(envelope(3, 3, key(PhysicalKey::B))),
        Err(Error::StaleInput)
    );
    ui.deliver(envelope(4, 4, key(PhysicalKey::C))).unwrap();
    assert_eq!(ui.view().contents, Some("ac"));
    let mut wrong = envelope(5, 4, key(PhysicalKey::D));
    wrong.epoch += 1;
    assert_eq!(ui.deliver(wrong), Err(Error::InputEpoch));
    assert_eq!(ui.view().contents, Some("ac"));
}

fn mouse_click_uses_real_ps2_buttons_and_release_must_match_impl() {
    let host = Host::new();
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
    let mut mouse = Ps2Mouse::new();
    let mut packet = |flags, dx| {
        mouse.feed(flags).unwrap();
        mouse.feed(dx).unwrap();
        mouse.feed(0).unwrap().unwrap()
    };
    let mut sequence = 0;
    let new_button = Frame::new(ui.view()).layout().new;
    for (flags, x, y) in [
        (0x09, new_button.x + 16, new_button.y + 10),
        (0x08, new_button.x + 16, new_button.y + 10),
    ] {
        let input = packet(flags, 0);
        sequence += 1;
        ui.deliver(envelope(sequence, 1, Event::Mouse { input, x, y }))
            .unwrap();
    }
    assert_eq!(ui.view().screen, Screen::Editor);
    assert!(ui.document().is_dirty());
    // A single PS/2 packet can carry the last movement and button-up together.
    ui.insert("Café").unwrap();
    let layout = Frame::new(ui.view()).layout();
    for cancelled in [false, true] {
        for (flags, dx) in [(0x09, 0), (0x08, 96)] {
            if cancelled && dx != 0 {
                ui.cancel_pointer().unwrap();
            }
            let input = packet(flags, dx);
            sequence += 1;
            ui.deliver(envelope(
                sequence,
                1,
                Event::Mouse {
                    input,
                    x: layout.text_left() + u32::from(dx),
                    y: layout.text_top() + 4,
                },
            ))
            .unwrap();
        }
        assert_eq!(ui.clipboard_selection(), (!cancelled).then_some("Café"));
    }
    // Press Save, cancel input ownership, then release on Save: no BEGIN.
    let save = Frame::new(ui.view()).layout().save;
    for (flags, cancel) in [(0x09, false), (0x08, true)] {
        let input = packet(flags, 0);
        if cancel {
            sequence += 1;
            ui.deliver(envelope(sequence, 1, Event::Cancel(CancelReason::Resync)))
                .unwrap();
        }
        sequence += 1;
        let result = ui.deliver(envelope(
            sequence,
            if cancel { 2 } else { 1 },
            Event::Mouse {
                input,
                x: save.x + 10,
                y: save.y + 10,
            },
        ));
        assert!(result.is_ok());
    }
    assert!(!host
        .borrow()
        .requests
        .iter()
        .any(|r| r.operation == wire::BEGIN));
}

fn readonly_and_unsupported_utf8_do_not_corrupt_bytes_impl() {
    for invalid in [false, true] {
        let host = Host::new();
        host.borrow_mut().seed(0, b"Earlier");
        host.borrow_mut()
            .seed(0, if invalid { &[0xff, b'a'] } else { b"Text" });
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
        if invalid {
            assert_eq!(ui.open(0), Err(Error::InvalidUtf8));
            assert_eq!(ui.view().contents, None);
            assert!(!ui.view().can_save);
            assert!(ui.view().can_inspect);
            ui.begin_history().unwrap();
            assert_eq!(ui.view().proposed, Some("Earlier"));
            assert!(ui.restore_selected_history().is_err());
            assert_eq!(ui.document().draft().unwrap().contents, &[0xff, b'a']);
        } else {
            ui.open(0).unwrap();
            assert_eq!(ui.insert("x"), Err(Error::Storage(StorageError::ReadOnly)));
            assert_eq!(ui.view().contents, Some("Text"));
            assert_eq!(ui.save(), Err(Error::Storage(StorageError::ReadOnly)));
        }
        assert!(!ui.view().can_save);
    }
}

fn explicit_cleanup_refuses_dirty_and_never_reconfirms_closed_work_impl() {
    let host = Host::new();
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
    ui.create().unwrap();
    assert_eq!(
        ui.close_clean(),
        Err(Error::Storage(StorageError::UnsavedChanges))
    );
    assert!(host.borrow().closed.is_empty());
    ui.insert("Keep").unwrap();
    ui.save().unwrap();
    while !ui.advance_save().unwrap() {}
    ui.close_clean().unwrap();
    assert_eq!(host.borrow().closed.len(), 2);
    assert_eq!(ui.save(), Err(Error::Storage(StorageError::Closed)));
    assert!(!matches!(ui.view().status, Status::Saved { .. }));
    assert_eq!(ui.view().contents, Some("Keep"));
}

fn bounded_buffers_full_input_and_64kib_document_are_not_silent_truncation_impl() {
    for size in [8, volume_core::MAX_LENGTH] {
        let host = Host::new();
        let (mut d, mut o, mut s) = (vec![0; size], vec![0; size], vec![0; size]);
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
        let content = "é".repeat(size / 2);
        ui.insert(&content).unwrap();
        assert_eq!(
            ui.insert("x"),
            Err(Error::Storage(StorageError::ContentTooLarge))
        );
        assert_eq!(ui.view().contents, Some(content.as_str()));
        ui.save().unwrap();
        while !ui.advance_save().unwrap() {}
        ui.open(0).unwrap();
        assert_eq!(ui.view().contents, Some(content.as_str()));
    }
}

fn utf8_navigation_wrap_crlf_tabs_and_range_boundaries_are_checked_impl() {
    let text = "aé\tZ\r\nb";
    assert_eq!(text::previous(text, 3), 1);
    assert_eq!(text::next(text, 1), 3);
    assert_eq!(text::next(text, 2), 3);
    assert_eq!(text::boundary(text, usize::MAX), text.len());
    assert_eq!(text::position(text, 6, 8).row, 0);
    assert_eq!(text::position(text, 7, 8).row, 1);
    assert_eq!(text::selection(7, 1), 1..7);
    for columns in 4..40 {
        for byte in 0..=text.len() {
            let at = text::boundary(text, byte);
            let p = text::position(text, at, columns);
            let back = text::byte_at(text, p, columns);
            assert!(text.is_char_boundary(back));
        }
    }
}

fn real_raster_tiles_have_guards_clipping_lowercase_and_semantic_focus_impl() {
    for scale in [Scale::Percent100, Scale::Percent200] {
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
        ui.insert("Café\nabc XYZ\nSelectie blijft UTF-8.").unwrap();
        ui.resize(Viewport::new(803, 603, scale, 4).unwrap())
            .unwrap();
        let frame = Frame::new(ui.view());
        let mut count = 0;
        let mut nonbackground = 0;
        for tile in frame.tiles() {
            let mut pixels = [0xdead_beef; TILE_PIXELS + 2];
            let rendered = frame.render_tile(tile.x, tile.y, &mut pixels[1..]).unwrap();
            assert_eq!(rendered, tile);
            let length = (tile.width * tile.height) as usize;
            assert_eq!(pixels[0], 0xdead_beef);
            assert!(pixels[length + 1..].iter().all(|p| *p == 0xdead_beef));
            assert!(pixels[1..=length].iter().all(|p| p & 0xff00_0000 == 0));
            nonbackground += pixels[1..=length]
                .iter()
                .filter(|p| **p != design::BACKGROUND)
                .count();
            count += length;
        }
        assert_eq!(count, 803 * 603);
        assert!(nonbackground > 1000);
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let n = frame.semantics(&mut nodes).unwrap();
        assert_semantic_tree(&nodes, n);
        assert_eq!(nodes[..n].iter().filter(|n| n.focused).count(), 1);
        assert_eq!(nodes[0].id, SemanticId::Window);
        assert_eq!(nodes[0].role, Role::Window);
        assert_eq!(nodes[0].bounds, ui.view().viewport.bounds());
        let editor = nodes[..n]
            .iter()
            .find(|n| n.id == SemanticId::Document)
            .unwrap();
        assert_eq!(editor.parent, Some(SemanticId::Window));
        assert_eq!(editor.role, Role::TextEditor);
        assert_eq!(editor.bounds, frame.layout().editor.physical(scale));
        assert!(editor.actions.set_value);
        assert!(!editor.actions.activate);
        assert_eq!(editor.value, Some("Café\nabc XYZ\nSelectie blijft UTF-8."));
        assert_eq!(
            editor.selection,
            Some((
                "Café\nabc XYZ\nSelectie blijft UTF-8.".len(),
                "Café\nabc XYZ\nSelectie blijft UTF-8.".len()
            ))
        );
    }
    assert_ne!(
        noto_sans_mono_bitmap::get_raster(
            'a',
            noto_sans_mono_bitmap::FontWeight::Regular,
            noto_sans_mono_bitmap::RasterHeight::Size16
        )
        .unwrap()
        .pixels(),
        noto_sans_mono_bitmap::get_raster(
            'A',
            noto_sans_mono_bitmap::FontWeight::Regular,
            noto_sans_mono_bitmap::RasterHeight::Size16
        )
        .unwrap()
        .pixels()
    );
}

fn semantic_tree_bounds_maximum_material_page_and_dirty_dialog_impl() {
    let host = Host::new();
    for object in 0..volume_core::PER_DOMAIN {
        host.borrow_mut().seed(object as u64, b"x");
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
    ui.refresh().unwrap();
    ui.resize(
        Viewport::new(
            ui_core::MAX_WIDTH,
            ui_core::MAX_HEIGHT,
            Scale::Percent100,
            2,
        )
        .unwrap(),
    )
    .unwrap();
    {
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let frame = Frame::new(ui.view());
        let count = frame.semantics(&mut nodes).unwrap();
        assert_eq!(count, 12 + volume_core::PER_DOMAIN);
        assert_semantic_tree(&nodes, count);
        assert_eq!(
            nodes[..count]
                .iter()
                .filter(|node| node.role == Role::ListItem)
                .count(),
            volume_core::PER_DOMAIN
        );
        assert!(nodes[..count]
            .iter()
            .filter(|node| node.role == Role::ListItem)
            .all(|node| node.parent == Some(SemanticId::MaterialList) && node.actions.activate));
        let mut short = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let short = &mut short[..count - 1];
        assert!(matches!(frame.semantics(short), Err(RenderError::Buffer)));
        assert!(short.iter().all(|node| node.id == SemanticId::Empty));
    }

    // Six visible entries, pagination, search, filter, View versions, Open, Read and
    // Recently deleted. Short output remains untouched on failure.
    ui.resize(Viewport::new(800, 600, Scale::Percent100, 3).unwrap())
        .unwrap();
    {
        let frame = Frame::new(ui.view());
        assert_eq!(frame.layout().list_rows(), 6);
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = frame.semantics(&mut nodes).unwrap();
        assert_eq!(count, 20);
        assert_semantic_tree(&nodes, count);
        assert_eq!(
            nodes[..count]
                .iter()
                .filter(|node| node.role == Role::ListItem)
                .count(),
            6
        );
        for id in [
            SemanticId::PreviousPage,
            SemanticId::NextPage,
            SemanticId::History,
            SemanticId::OpenDocument,
            SemanticId::DocumentTool,
            SemanticId::Status,
        ] {
            assert!(nodes[..count].iter().any(|node| node.id == id));
        }
        assert_eq!(nodes[count].id, SemanticId::Empty);
    }

    ui.resize(Viewport::new(320, 240, Scale::Percent100, 4).unwrap())
        .unwrap();
    {
        let frame = Frame::new(ui.view());
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = frame.semantics(&mut nodes).unwrap();
        assert_semantic_tree(&nodes, count);
        assert_eq!(count, 12);
        let previous = nodes[..count]
            .iter()
            .find(|node| node.id == SemanticId::PreviousPage)
            .unwrap();
        let next = nodes[..count]
            .iter()
            .find(|node| node.id == SemanticId::NextPage)
            .unwrap();
        assert!(!previous.enabled);
        assert!(!previous.actions.activate);
        assert!(next.enabled);
        assert!(next.actions.activate);
    }

    ui.open(0).unwrap();
    ui.insert("y").unwrap();
    ui.request_back().unwrap();
    let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
    let frame = Frame::new(ui.view());
    let count = frame.semantics(&mut nodes).unwrap();
    assert_semantic_tree(&nodes, count);
    assert_eq!(count, 6);
    let dialog = nodes[..count]
        .iter()
        .find(|node| node.id == SemanticId::CloseDialog)
        .unwrap();
    assert_eq!(dialog.role, Role::Dialog);
    assert_eq!(dialog.parent, Some(SemanticId::Window));
    assert!(nodes[..count]
        .iter()
        .filter(|node| node.parent == Some(SemanticId::CloseDialog))
        .all(|node| node.role == Role::Button && node.actions.activate));
}

fn semantic_actions_revalidate_current_controls_and_persist_only_on_save_impl() {
    let host = Host::new();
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
    let material_generation = ui.view().generation;

    assert_eq!(
        ui.activate_semantic(SemanticId::Save, material_generation),
        Err(Error::InvalidInput)
    );
    assert_eq!(
        ui.set_semantic_value(SemanticId::Document, material_generation, "not open"),
        Err(Error::InvalidInput)
    );
    assert_eq!(ui.view().screen, Screen::Material);
    assert_eq!(ui.document().draft(), None);

    ui.deliver(envelope(1, 1, key(PhysicalKey::Enter))).unwrap();
    assert_eq!(
        ui.activate_semantic(SemanticId::Document, material_generation),
        Err(Error::StaleInput)
    );
    ui.set_semantic_value(
        SemanticId::Document,
        ui.view().generation,
        "Accessible value",
    )
    .unwrap();
    assert_eq!(ui.view().contents, Some("Accessible value"));
    assert_eq!(ui.view().caret, "Accessible value".len());
    assert!(ui.document().is_dirty());
    assert_eq!(
        host.borrow_mut().recover(),
        volume_core::table::Table::EMPTY
    );

    let editor_generation = ui.view().generation;
    ui.activate_semantic(SemanticId::Save, editor_generation)
        .unwrap();
    while !ui.advance_save().unwrap() {}
    assert_eq!(ui.view().status, Status::Saved { revision: 1 });
    ui.activate_semantic(SemanticId::Back, ui.view().generation)
        .unwrap();
    assert_eq!(ui.view().screen, Screen::Material);

    let list_generation = ui.view().generation;
    ui.activate_semantic(SemanticId::Object(0), list_generation)
        .unwrap();
    assert_eq!(
        ui.activate_semantic(SemanticId::Object(0), list_generation),
        Err(Error::StaleInput)
    );
    assert_eq!(ui.view().contents, Some("Accessible value"));
    ui.insert("!").unwrap();
    ui.activate_semantic(SemanticId::Back, ui.view().generation)
        .unwrap();
    assert_eq!(ui.view().screen, Screen::ConfirmClose);
    assert_eq!(
        ui.activate_semantic(SemanticId::Save, ui.view().generation),
        Err(Error::InvalidInput)
    );
    ui.activate_semantic(SemanticId::Discard, ui.view().generation)
        .unwrap();
    assert_eq!(ui.view().screen, Screen::Material);
    assert!(!ui.document().is_dirty());
    assert_eq!(
        ui.activate_semantic(SemanticId::Discard, ui.view().generation),
        Err(Error::InvalidInput)
    );
    ui.open(0).unwrap();
    assert_eq!(ui.view().contents, Some("Accessible value"));

    let readonly_host = Host::new();
    let (mut d, mut o, mut s) = ([0; 512], [0; 512], [0; 512]);
    let mut readonly = controller(
        &readonly_host,
        EditMode::ReadOnly,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    readonly.refresh().unwrap();
    assert!(!readonly.view().editable);
    assert_eq!(
        readonly.activate_semantic(SemanticId::NewDocument, readonly.view().generation),
        Err(Error::InvalidInput)
    );
    assert_eq!(
        readonly.set_semantic_value(
            SemanticId::Document,
            readonly.view().generation,
            "read-only",
        ),
        Err(Error::InvalidInput)
    );
    assert_eq!(readonly.document().draft(), None);
}

fn display_epoch_stale_frame_and_failed_present_keep_repaint_pending_impl() {
    let host = Host::new();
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
    let generation = ui.view().generation;
    assert!(!ui.presented(generation, 2));
    assert!(ui.paint_damage().intersects(0, 0, 32, 8));
    assert!(ui.view().dirty);
    ui.resize(Viewport::new(640, 480, Scale::Percent200, 2).unwrap())
        .unwrap();
    assert!(!ui.presented(generation, 1));
    assert!(!ui.presented(generation, 2));
    assert!(ui.paint_damage().intersects(0, 0, 32, 8));
    let generation = ui.view().generation;
    assert!(ui.presented(generation, 2));
    assert!(!ui.paint_damage().intersects(0, 0, 640, 480));
    assert!(Frame::new(ui.view()).tiles().next().is_none());
    ui.refresh().unwrap();
    assert!(ui.view().dirty);
    assert!(ui.paint_damage().intersects(0, 0, 640, 480));
}

fn editor_damage_covers_wrapping_selection_and_superseded_rows_impl() {
    for (width, height, scale) in [
        (800, 600, Scale::Percent100),
        (800, 600, Scale::Percent200),
        (768, 536, Scale::Percent100),
        (768, 536, Scale::Percent200),
        (320, 240, Scale::Percent100),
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
        ui.resize(Viewport::new(width, height, scale, 2).unwrap())
            .unwrap();
        ui.create().unwrap();
        let metrics = Frame::new(ui.view()).layout().text_metrics();
        let mut wrapped = String::new();
        while metrics.position(&wrapped, wrapped.len()).row == 0 {
            wrapped.push('a');
        }
        ui.insert(&wrapped).unwrap();
        let normal = Frame::new(ui.view()).layout().text_font().height();
        for percent in [125, 150, 200, 100] {
            ui.system_look(false, false, percent).unwrap();
            let view = ui.view();
            let l = Frame::new(view).layout();
            let size = l.text_font().height();
            assert_eq!(size > normal, percent > 100);
            let row = l.text_metrics().position(&wrapped, wrapped.len()).row;
            assert!(row >= view.scroll && row < view.scroll + l.rows());
            assert!(l.text_top() + size.div_ceil(scale.factor()) <= l.editor.y + l.editor.height);
            assert_eq!(view.contents, Some(wrapped.as_str()));
            assert_eq!(view.caret, wrapped.len());
        }
        ui.presented(ui.view().generation, 2);
        fn snapshot(view: nieuw_os_materiaal::controller::View<'_>) -> Vec<[u32; TILE_PIXELS]> {
            let frame = Frame::for_files(view);
            let mut pixels = Vec::new();
            for y in (0..view.viewport.height()).step_by(8) {
                for x in (0..view.viewport.width()).step_by(32) {
                    let mut tile = [0; TILE_PIXELS];
                    frame.render_tile(x, y, &mut tile).unwrap();
                    pixels.push(tile);
                }
            }
            pixels
        }
        let before = snapshot(ui.view());
        for value in [None, Some("\nCafé\t"), Some("tail\n"), Some("last")] {
            let old = ui.view().generation;
            if let Some(value) = value {
                ui.insert(value).unwrap();
            } else {
                ui.deliver(envelope(1, 1, key(PhysicalKey::Backspace)))
                    .unwrap();
                assert_eq!(
                    metrics
                        .position(ui.view().contents.unwrap(), ui.view().caret)
                        .row,
                    0
                );
            }
            assert!(!ui.presented(old, 2));
            if value.is_none() && height == 600 && scale == Scale::Percent100 {
                assert!(!ui.paint_damage().intersects(0, 450, width, 8));
            }
            let after = snapshot(ui.view());
            for (index, (a, b)) in before.iter().zip(&after).enumerate() {
                if a != b {
                    assert!(ui.paint_damage().intersects(
                        (index % width.div_ceil(32) as usize) as u32 * 32,
                        (index / width.div_ceil(32) as usize) as u32 * 8,
                        32,
                        8,
                    ));
                }
            }
            // Do not complete these frames: damage must cover every mutation
            // since the last complete frame, not just the latest insertion.
        }
        assert!(ui.presented(ui.view().generation, 2));
        ui.deliver(envelope(2, 1, control(PhysicalKey::A))).unwrap();
        assert!(ui.presented(ui.view().generation, 2));
        let before = snapshot(ui.view());
        ui.insert("short").unwrap();
        let after = snapshot(ui.view());
        for (index, (a, b)) in before.iter().zip(&after).enumerate() {
            if a != b {
                assert!(ui.paint_damage().intersects(
                    (index % width.div_ceil(32) as usize) as u32 * 32,
                    (index / width.div_ceil(32) as usize) as u32 * 8,
                    32,
                    8,
                ));
            }
        }
    }
}

// The existing capability/volume host model is large by value. Match the
// SDK harness stack, without changing the native process-stack contract.
macro_rules! scenario {
    ($name:ident,$implementation:ident) => {
        #[test]
        fn $name() {
            std::thread::Builder::new()
                .stack_size(16 * 1024 * 1024)
                .spawn($implementation)
                .unwrap()
                .join()
                .unwrap();
        }
    };
}
fn project_routing_impl() {
    let host = Host::new();
    let mut project = [0; 2048];
    project[..12].copy_from_slice(b"BYUF\r\n\x1a\nPRV1");
    project[13] = 3;
    project[1536..1544].copy_from_slice(b"BYUFCMT1");
    host.borrow_mut().seed_named(0, b"report.md", &project);
    host.borrow_mut()
        .seed_named(1, b"report.byuf", b"BYUF plain text");
    host.borrow_mut().seed_named(2, b"broken", &project[..128]);
    let (mut d, mut o, mut s) = ([0; 2048], [0; 2048], [0; 2048]);
    let mut ui = controller(
        &host,
        EditMode::ReadWrite,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    let refused = Error::Storage(StorageError::ProtectedProject);
    assert_eq!(ui.open(0), Err(refused));
    assert_eq!(ui.view().screen, Screen::Material);
    assert!(!ui.view().can_save);
    assert!(ui.document().draft().is_none());
    assert_eq!(ui.open(2), Err(refused));
    assert_eq!(host.borrow_mut().bytes(0), project);
    ui.open(1).unwrap();
    assert_eq!(ui.view().contents, Some("BYUF plain text"));
    host.borrow_mut().seed_named(0, b"new", b"New text");
    ui.open(0).unwrap();
    ui.begin_history().unwrap();
    assert_eq!(ui.restore_selected_history(), Err(refused));
    assert_eq!(host.borrow_mut().bytes(0), b"New text");
}
scenario!(
    route_projects_by_bytes_and_protect_history,
    project_routing_impl
);

fn focus_lost_cancels_input_without_input_lost_banner_impl() {
    // Mutation control: the same cancellation with SourceLost must still show
    // InputLost, so the FocusLost assertion cannot pass vacuously (#541).
    for (reason, banner) in [
        (CancelReason::FocusLost, false),
        (CancelReason::Resync, false),
        (CancelReason::SourceLost, true),
    ] {
        let host = Host::new();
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
        ui.create().unwrap();
        ui.deliver(envelope(1, 1, key(PhysicalKey::A))).unwrap();
        let status = ui.view().status;
        assert_ne!(status, Status::InputLost);
        let mut mouse = Ps2Mouse::new();
        let mut pressed = None;
        for byte in [0x09, 0, 0] {
            pressed = mouse.feed(byte).unwrap();
        }
        ui.deliver(envelope(
            2,
            1,
            Event::Mouse {
                input: pressed.unwrap(),
                x: 10,
                y: 10,
            },
        ))
        .unwrap();
        ui.deliver(envelope(3, 1, Event::Cancel(reason))).unwrap();
        assert_eq!(ui.view().cursor, None);
        assert!(ui.view().document_menu.is_none());
        assert_eq!(ui.view().status == Status::InputLost, banner);
        if !banner {
            assert_eq!(ui.view().status, status);
        }
        assert_eq!(ui.view().contents, Some("a"));
        // Returning focus with a newer generation resumes input normally.
        ui.deliver(envelope(4, 2, key(PhysicalKey::B))).unwrap();
        assert_eq!(ui.view().contents, Some("ab"));

        // A second cancellation has no hover or menu to erase. It must still
        // invalidate the old generation and reject input from that focus.
        let before = ui.view().generation;
        assert!(ui.presented(before, ui.viewport().epoch()));
        ui.deliver(envelope(5, 2, Event::Cancel(reason))).unwrap();
        assert_eq!(ui.view().generation, before + 1);
        assert!(ui.presented_generation().is_none());
        assert_eq!(ui.paint_damage().intersects(0, 0, 800, 510), banner);
        assert_eq!(
            ui.deliver(envelope(6, 2, key(PhysicalKey::C))),
            Err(Error::StaleInput)
        );
        assert_eq!(ui.view().contents, Some("ab"));
    }
}
scenario!(
    focus_lost_cancels_input_without_input_lost_banner,
    focus_lost_cancels_input_without_input_lost_banner_impl
);
scenario!(
    editor_damage_covers_wrapping_selection_and_superseded_rows,
    editor_damage_covers_wrapping_selection_and_superseded_rows_impl
);
scenario!(
    sr06_failed_save_blocks_editor_save_actions,
    sr06_failed_save_blocks_editor_save_actions_impl
);
scenario!(
    sr06_read_only_and_io_failures_keep_truthful_editor_state,
    sr06_read_only_and_io_failures_keep_truthful_editor_state_impl
);
scenario!(
    sr06_failed_save_blocks_modal_save_actions,
    sr06_failed_save_blocks_modal_save_actions_impl
);
scenario!(
    sr06_fresh_revoke_during_modal_save_restores_document_focus,
    sr06_fresh_revoke_during_modal_save_restores_document_focus_impl
);
scenario!(
    sr08_uncertain_semantics_never_offer_save_or_replay,
    sr08_uncertain_semantics_never_offer_save_or_replay_impl
);
scenario!(
    sr05_escape_preserves_dirty_document_from_every_dialog_focus,
    sr05_escape_preserves_dirty_document_from_every_dialog_focus_impl
);
scenario!(
    sr05_dialog_tab_and_shift_tab_wrap_without_leaving_modal,
    sr05_dialog_tab_and_shift_tab_wrap_without_leaving_modal_impl
);
scenario!(
    pending_refresh_keeps_the_library_loading,
    pending_refresh_keeps_the_library_loading_impl
);
scenario!(
    real_ps2_edit_stream_commit_list_and_reopen,
    real_ps2_edit_stream_commit_list_and_reopen_impl
);
scenario!(
    abort_retains_draft_and_does_not_publish_an_unsaved_revision,
    abort_retains_draft_and_does_not_publish_an_unsaved_revision_impl
);
scenario!(
    lost_commit_never_becomes_saved_or_automatic_replay,
    lost_commit_never_becomes_saved_or_automatic_replay_impl
);
scenario!(
    conflict_revocation_and_io_error_keep_unconfirmed_work_visible,
    conflict_revocation_and_io_error_keep_unconfirmed_work_visible_impl
);
scenario!(
    wrong_reply_identity_cannot_populate_a_fake_object_list,
    wrong_reply_identity_cannot_populate_a_fake_object_list_impl
);
scenario!(
    dirty_close_defaults_to_cancel_and_only_explicit_discard_loses_edits,
    dirty_close_defaults_to_cancel_and_only_explicit_discard_loses_edits_impl
);
scenario!(
    replay_cancel_and_old_focus_cannot_trigger_a_new_edit,
    replay_cancel_and_old_focus_cannot_trigger_a_new_edit_impl
);
scenario!(
    mouse_click_uses_real_ps2_buttons_and_release_must_match,
    mouse_click_uses_real_ps2_buttons_and_release_must_match_impl
);
scenario!(
    readonly_and_unsupported_utf8_do_not_corrupt_bytes,
    readonly_and_unsupported_utf8_do_not_corrupt_bytes_impl
);
scenario!(
    bounded_buffers_full_input_and_64kib_document_are_not_silent_truncation,
    bounded_buffers_full_input_and_64kib_document_are_not_silent_truncation_impl
);
scenario!(
    utf8_navigation_wrap_crlf_tabs_and_range_boundaries_are_checked,
    utf8_navigation_wrap_crlf_tabs_and_range_boundaries_are_checked_impl
);
scenario!(
    real_raster_tiles_have_guards_clipping_lowercase_and_semantic_focus,
    real_raster_tiles_have_guards_clipping_lowercase_and_semantic_focus_impl
);
scenario!(
    semantic_tree_bounds_maximum_material_page_and_dirty_dialog,
    semantic_tree_bounds_maximum_material_page_and_dirty_dialog_impl
);
scenario!(
    semantic_actions_revalidate_current_controls_and_persist_only_on_save,
    semantic_actions_revalidate_current_controls_and_persist_only_on_save_impl
);
scenario!(
    display_epoch_stale_frame_and_failed_present_keep_repaint_pending,
    display_epoch_stale_frame_and_failed_present_keep_repaint_pending_impl
);
scenario!(
    explicit_cleanup_refuses_dirty_and_never_reconfirms_closed_work,
    explicit_cleanup_refuses_dirty_and_never_reconfirms_closed_work_impl
);

fn actual_raster_scenes_for_manual_host_inspection_impl() {
    let host = Host::new();
    host.borrow_mut().seed_named(0,b"Een document met een lange naam","Vandaag in de tuin\n\nCafé onder de appelboom.\nWe bewaren het werk op dit apparaat.\n\nKruiden en bloemen krijgen ruimte.\n".as_bytes());
    host.borrow_mut()
        .seed_named(1, b"Boodschappen", b"Brood\nAppels\nThee\n");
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
    let output = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../build/native-materiaal-visual");
    std::fs::create_dir_all(&output).unwrap();
    assert!(output.canonicalize().unwrap().starts_with(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .unwrap()
    ));
    let mut records = Vec::new();
    let mut record =
        |name: &str, ui: &nieuw_os_materiaal::controller::Controller<'_, common::Port>| {
            let frame = Frame::new(ui.view());
            let viewport = ui.view().viewport;
            let mut pixels = vec![0u32; (viewport.width() * viewport.height()) as usize];
            for rect in frame.tiles() {
                let mut tile = [0; TILE_PIXELS];
                frame.render_tile(rect.x, rect.y, &mut tile).unwrap();
                for row in 0..rect.height as usize {
                    let from = row * rect.width as usize;
                    let to = (rect.y as usize + row) * viewport.width() as usize + rect.x as usize;
                    pixels[to..to + rect.width as usize]
                        .copy_from_slice(&tile[from..from + rect.width as usize]);
                }
            }
            let mut bytes =
                format!("P6\n{} {}\n255\n", viewport.width(), viewport.height()).into_bytes();
            for color in pixels {
                bytes.extend_from_slice(&[(color >> 16) as u8, (color >> 8) as u8, color as u8]);
            }
            std::fs::write(output.join(format!("{name}.ppm")), &bytes).unwrap();
            records.push(format!(
                "{name}: {}x{}, {} bytes; HOST ONLY",
                viewport.width(),
                viewport.height(),
                bytes.len()
            ));
        };
    ui.refresh().unwrap();
    record("materiaal-100-host", &ui);
    ui.resize(Viewport::new(640, 480, Scale::Percent200, 4).unwrap())
        .unwrap();
    record("materiaal-320logical-host", &ui);
    ui.resize(Viewport::new(800, 600, Scale::Percent100, 5).unwrap())
        .unwrap();
    ui.open(0).unwrap();
    ui.insert("Plan voor vandaag\n").unwrap();
    record("editor-100-host", &ui);
    ui.resize(Viewport::new(800, 600, Scale::Percent200, 2).unwrap())
        .unwrap();
    record("editor-200-host", &ui);
    ui.request_back().unwrap();
    record("dirty-close-200-host", &ui);
    ui.deliver(envelope(1, 1, key(PhysicalKey::Escape)))
        .unwrap();
    ui.resize(Viewport::new(640, 480, Scale::Percent200, 3).unwrap())
        .unwrap();
    record("editor-320logical-host", &ui);
    std::fs::write(
        output.join("HOST-ONLY.txt"),
        records.join("\n")
            + "\nNo native display/input transport or product acceptance is demonstrated.\n",
    )
    .unwrap();
}
scenario!(
    actual_raster_scenes_for_manual_host_inspection,
    actual_raster_scenes_for_manual_host_inspection_impl
);

fn fresh_input_epoch_preserves_draft_and_cannot_inherit_a_pressed_button_impl() {
    let host = Host::new();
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
    ui.create().unwrap();
    ui.insert("Keep ").unwrap();
    let save = Frame::new(ui.view()).layout().save;
    let mut mouse = Ps2Mouse::new();
    let mut pressed = None;
    for byte in [0x09, 0, 0] {
        pressed = mouse.feed(byte).unwrap();
    }
    ui.deliver(envelope(
        100,
        7,
        Event::Mouse {
            input: pressed.unwrap(),
            x: save.x + 10,
            y: save.y + 10,
        },
    ))
    .unwrap();
    assert_eq!(ui.rebind_input(INPUT_EPOCH), Err(Error::InputEpoch));
    assert_eq!(ui.rebind_input(0), Err(Error::InputEpoch));
    ui.rebind_input(99).unwrap();
    assert_eq!(ui.view().contents, Some("Keep "));
    assert!(ui.document().is_dirty());
    assert_eq!(ui.view().status, Status::InputLost);
    let mut released = None;
    for byte in [0x08, 0, 0] {
        released = mouse.feed(byte).unwrap();
    }
    let event = Event::Mouse {
        input: released.unwrap(),
        x: save.x + 10,
        y: save.y + 10,
    };
    assert_eq!(ui.deliver(envelope(101, 7, event)), Err(Error::InputEpoch));
    let mut bad = envelope(
        1,
        1,
        Event::Mouse {
            input: released.unwrap(),
            x: 800,
            y: 0,
        },
    );
    bad.epoch = 99;
    assert_eq!(ui.deliver(bad), Err(Error::InvalidInput));
    assert_eq!(ui.view().status, Status::InputLost);
    let mut fresh = envelope(1, 1, event);
    fresh.epoch = 99;
    ui.deliver(fresh).unwrap();
    assert!(!host
        .borrow()
        .requests
        .iter()
        .any(|r| r.operation == wire::BEGIN));
    fresh.sequence = 2;
    fresh.event = key(PhysicalKey::A);
    // The old button focus remains a control focus, not text focus. Tab to
    // Document, then a new key from the verified fresh epoch edits normally.
    for _ in 0..10 {
        if ui.view().focus == Focus::Document {
            break;
        }
        fresh.event = key(PhysicalKey::Tab);
        fresh.sequence += 1;
        ui.deliver(fresh).unwrap();
    }
    assert_eq!(ui.view().focus, Focus::Document);
    fresh.sequence += 1;
    fresh.event = key(PhysicalKey::A);
    ui.deliver(fresh).unwrap();
    assert_eq!(ui.view().contents, Some("Keep a"));
}
scenario!(
    fresh_input_epoch_preserves_draft_and_cannot_inherit_a_pressed_button,
    fresh_input_epoch_preserves_draft_and_cannot_inherit_a_pressed_button_impl
);

#[test]
fn compact_layout_keeps_a_real_object_and_full_control_targets_visible() {
    for (w, h, scale) in [
        (320, 240, Scale::Percent100),
        (640, 480, Scale::Percent200),
        (800, 600, Scale::Percent200),
        (1920, 1080, Scale::Percent100),
    ] {
        let viewport = Viewport::new(w, h, scale, 1).unwrap();
        let layout = nieuw_os_materiaal::render::Layout::new(viewport);
        let object = layout.object(0);
        assert!(object.y + object.height <= layout.list_bottom);
        assert!(layout.new.y + layout.new.height <= object.y);
        let target = if w / scale.factor() > 720 && h / scale.factor() >= 360 {
            nieuw_os_graphics::tokens::component::horizon_files::TARGET
        } else {
            nieuw_os_materiaal::design::BUTTON_HEIGHT
        };
        assert_eq!(layout.new.height, target);
        assert_eq!(layout.refresh.height, target);
        assert!(target >= 32);
        assert!(layout.new.x + layout.new.width <= layout.refresh.x);
        assert!(layout.list_previous.x + layout.list_previous.width <= layout.list_next.x);
        assert!(layout.list_next.y + layout.list_next.height <= layout.new.y);
        assert!(layout.editor.width > 16);
        assert!(layout.editor.height >= 32);
    }
}

fn files_detail_follows_only_the_visible_authorised_item_impl() {
    use nieuw_os_materiaal::{controller::View, sem1};
    use ui_core::semantics::{self as sem, Actions, States};

    let host = Host::new();
    for object in 0..volume_core::PER_DOMAIN {
        host.borrow_mut().seed(object as u64, b"private body");
    }
    host.borrow_mut().seed_named(1, b"Second", b"private body");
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
    let check = |view: View<'_>, expected: Option<(u64, u64, usize)>| {
        let requests = host.borrow().requests.len();
        let mut bytes = vec![0; sem::MAX_SNAPSHOT_BYTES];
        let len = sem1::encode(view, &mut bytes).unwrap();
        assert!(!bytes[..len].windows(12).any(|s| s == b"private body"));
        let mut nodes = [sem::Node::default(); MAX_SEMANTIC_NODES];
        let count = sem::decode(&bytes[..len], sem1::surface(&view), &mut nodes).unwrap();
        for (id, label) in [
            (SemanticId::History, UI.fs_view_versions()),
            (SemanticId::OpenDocument, UI.open_action()),
            (SemanticId::DocumentTool, UI.editor_read()),
        ] {
            let mut matching = nodes[..count].iter().filter(|n| n.id == sem1::id(id));
            let action = matching.next();
            assert_eq!(action.is_some(), expected.is_some());
            assert!(matching.next().is_none());
            if let Some(action) = action {
                assert_eq!(action.role, sem::Role::Button);
                assert_eq!(action.label, label);
                assert!(action.states.contains(States::ENABLED));
                assert_eq!(action.actions, Actions::ACTIVATE);
                assert_eq!(action.value, None);
            }
        }
        let mut details = nodes[..count]
            .iter()
            .filter(|n| n.role == sem::Role::ListItem && n.value.is_some());
        if let Some((object, revision, size)) = expected {
            let node = details.next().expect("visible Files detail");
            let value = format!(
                "{}  ·  {} {revision}  ·  {size} {}",
                UI.device(),
                UI.editor_revision(),
                UI.fs_bytes()
            );
            assert_eq!(node.id, sem1::id(SemanticId::Object(object)));
            assert_eq!(node.value, Some(value.as_str()));
            assert!(node.states.contains(States::READ_ONLY));
            assert!(node.actions.contains(Actions::ACTIVATE));
            assert!(!node.actions.contains(Actions::SET_VALUE));
            assert_eq!(node.selection, None);
        }
        assert!(details.next().is_none());
        assert_eq!(host.borrow().requests.len(), requests);
    };
    ui.refresh().unwrap();
    check(ui.view(), Some((0, 1, 12)));
    assert_eq!(
        ui.set_semantic_value(SemanticId::Object(0), ui.view().generation, "3"),
        Err(Error::InvalidInput)
    );
    ui.activate_semantic(SemanticId::NextPage, ui.view().generation)
        .unwrap();
    check(ui.view(), Some((6, 1, 12)));
    ui.activate_semantic(SemanticId::PreviousPage, ui.view().generation)
        .unwrap();
    ui.deliver(envelope(1, 1, key(PhysicalKey::Tab))).unwrap();
    assert_eq!(ui.view().focus, Focus::Object(1));
    check(ui.view(), Some((1, 2, 12)));
    let mut hidden = ui.view();
    hidden.focus = Focus::Object(7);
    check(hidden, None);
    let mut stale = ui.view().objects.to_vec();
    stale[1].revision = 0;
    hidden = ui.view();
    hidden.objects = &stale;
    check(hidden, None);
    let stale_revision = revision_tile(hidden);
    hidden = ui.view();
    hidden.list_loaded = false;
    check(hidden, None);
    // Compare the revision line with the unloaded pane, independently of SEM1.
    fn revision_tile(view: View<'_>) -> [u32; TILE_PIXELS] {
        let frame = Frame::new(view);
        let layout = frame.layout();
        let mut tile = [0; TILE_PIXELS];
        frame
            .render_tile(layout.search.x + 16, layout.list_top + 52, &mut tile)
            .unwrap();
        tile
    }
    let empty = revision_tile(hidden);
    assert_eq!(stale_revision, empty);
    assert_ne!(revision_tile(ui.view()), empty);
    host.borrow_mut().disk.fail_reads = true;
    assert!(ui.open(1).is_err());
    check(ui.view(), None);
    assert_eq!(revision_tile(ui.view()), empty);
    ui.set_high_contrast(true).unwrap();
    check(ui.view(), None);
    host.borrow_mut().disk.fail_reads = false;
    host.borrow_mut().seed_named(1, b"Second", b"new body");
    ui.refresh().unwrap();
    check(ui.view(), Some((1, 3, 8)));
    ui.resize(Viewport::new(720, 510, Scale::Percent100, 2).unwrap())
        .unwrap();
    check(ui.view(), None);
    ui.resize(Viewport::new(1600, 1020, Scale::Percent200, 3).unwrap())
        .unwrap();
    check(ui.view(), Some((1, 3, 8)));
    ui.set_search_query("absent").unwrap();
    check(ui.view(), None);
    ui.set_search_query("Second").unwrap();
    check(ui.view(), Some((1, 3, 8)));
    host.borrow_mut().deny_list = true;
    assert!(ui.refresh().is_err());
    check(ui.view(), None);
    ui.set_search_query("").unwrap();
    check(ui.view(), None);
    host.borrow_mut().deny_list = false;
    ui.refresh().unwrap();
    check(ui.view(), Some((0, 1, 12)));
    ui.close_clean().unwrap();
    check(ui.view(), None);
}
scenario!(
    files_detail_follows_only_the_visible_authorised_item,
    files_detail_follows_only_the_visible_authorised_item_impl
);

fn files_versions_rejects_stale_then_opens_the_selected_revision_impl() {
    let host = Host::new();
    host.borrow_mut().seed(0, b"Other");
    host.borrow_mut().seed(1, b"Earlier");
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
    let old = ui.view().generation;
    for seq in 1..=4 {
        ui.deliver(envelope(seq, 1, key(PhysicalKey::Tab))).unwrap();
    }
    assert_eq!(ui.view().focus, Focus::Object(1));
    host.borrow_mut().seed(1, b"Current");
    host.borrow_mut().requests.clear();
    assert_eq!(
        ui.activate_semantic(SemanticId::History, old),
        Err(Error::StaleInput)
    );
    assert!(host.borrow().requests.is_empty());
    assert_eq!(
        ui.activate_semantic(SemanticId::History, ui.view().generation),
        Err(Error::Storage(StorageError::Conflict))
    );
    assert_eq!(host.borrow().requests.len(), 1);
    assert_eq!(host.borrow().requests[0].operation, wire::STAT);
    assert!(ui.document().draft().is_none());
    assert_eq!(ui.view().screen, Screen::Material);
    assert_eq!(ui.view().focus, Focus::Refresh);
    assert_eq!(
        ui.activate_semantic(SemanticId::History, ui.view().generation),
        Err(Error::InvalidInput)
    );
    ui.deliver(envelope(5, 1, key(PhysicalKey::Enter))).unwrap();
    for seq in 6..=10 {
        ui.deliver(envelope(seq, 1, key(PhysicalKey::Tab))).unwrap();
    }
    let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
    let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
    assert!(nodes[..count]
        .iter()
        .any(|n| n.id == SemanticId::History && n.focused));
    host.borrow_mut().requests.clear();
    ui.deliver(envelope(11, 1, key(PhysicalKey::Enter)))
        .unwrap();
    assert_eq!(ui.view().screen, Screen::History);
    assert_eq!(ui.view().focus, Focus::HistoryVersion(1));
    assert_eq!(ui.view().proposed, Some("Earlier"));
    assert_eq!(ui.view().contents, Some("Current"));
    assert!(ui.restore_selected_history().is_err());
    assert!(host
        .borrow()
        .requests
        .iter()
        .all(|r| matches!(r.operation, wire::STAT | wire::READ | wire::VERSION_STAT)));
    ui.deliver(envelope(12, 1, key(PhysicalKey::Escape)))
        .unwrap();
    assert_eq!(ui.view().screen, Screen::Editor);
    assert_eq!(ui.view().focus, Focus::Document);
    ui.request_back().unwrap();
    // The host owns Ctrl+Alt+H. Alt+H acts on the current detail only.
    for (sequence, control) in [(13, true), (14, false)] {
        ui.deliver(envelope(
            sequence,
            1,
            Event::Key(KeyboardEvent {
                key: PhysicalKey::H,
                action: KeyAction::Press,
                modifiers: KeyboardModifiers {
                    left_alt: true,
                    left_control: control,
                    ..KeyboardModifiers::default()
                },
            }),
        ))
        .unwrap();
        if control {
            assert_eq!(ui.view().screen, Screen::Material);
        }
    }
    assert_eq!(ui.view().screen, Screen::History);
    assert_eq!(ui.view().contents, Some("Other"));
    assert_eq!(ui.view().proposed, None);
    assert_eq!(ui.view().status, Status::PreviewUnavailable);
    assert_eq!(ui.view().focus, Focus::FormCancel);
}
scenario!(
    files_versions_rejects_stale_then_opens_the_selected_revision,
    files_versions_rejects_stale_then_opens_the_selected_revision_impl
);

fn files_versions_paints_and_hits_the_advertised_button_impl() {
    use nieuw_os_materiaal::{TILE_HEIGHT, TILE_WIDTH};
    assert_eq!(ENGLISH.fs_view_versions(), "View versions");
    assert_eq!(DUTCH.fs_view_versions(), "Versies bekijken");
    for scale in [Scale::Percent100, Scale::Percent200] {
        let host = Host::new();
        host.borrow_mut().seed(0, b"First");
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
        let f = scale.factor();
        ui.resize(Viewport::new(800 * f, 510 * f, scale, 2).unwrap())
            .unwrap();
        ui.refresh().unwrap();
        host.borrow_mut().requests.clear();
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
        let action = nodes[..count]
            .iter()
            .find(|n| n.id == SemanticId::History)
            .unwrap();
        assert_eq!(action.label, UI.fs_view_versions());
        assert!(action.enabled && action.actions.activate);
        let r = action.bounds;
        assert_eq!(r.height, 32 * f);
        assert!(r.width >= 130 * f && r.x + r.width < 800 * f);
        for contrast in [false, true] {
            ui.set_high_contrast(contrast).unwrap();
            let frame = Frame::new(ui.view());
            // Both the icon and the localized label add ink within the hit bounds.
            let mut tile = [0; TILE_PIXELS];
            frame
                .render_tile(r.x + 5 * f, r.y + 5 * f, &mut tile)
                .unwrap();
            let face = tile[0];
            let mut ink = [false; 2];
            for dy in (0..r.height).step_by(TILE_HEIGHT as usize) {
                for dx in (0..r.width).step_by(TILE_WIDTH as usize) {
                    let rect = frame.render_tile(r.x + dx, r.y + dy, &mut tile).unwrap();
                    for (i, &color) in tile.iter().enumerate() {
                        let x = (dx + i as u32 % rect.width) / f;
                        let y = (dy + i as u32 / rect.width) / f;
                        if color != face
                            && (8..24).contains(&y)
                            && (10..r.width / f - 8).contains(&x)
                        {
                            ink[usize::from(x >= 32)] = true;
                        }
                    }
                }
            }
            assert_eq!(ink, [true; 2]);
        }
        assert!(host.borrow().requests.is_empty());
        let mut mouse = Ps2Mouse::new();
        for (i, flags) in [0x09, 0x08, 0x09, 0x08].into_iter().enumerate() {
            mouse.feed(flags).unwrap();
            mouse.feed(0).unwrap();
            let input = mouse.feed(0).unwrap().unwrap();
            ui.deliver(envelope(
                i as u64 + 1,
                1,
                Event::Mouse {
                    input,
                    x: r.x + r.width / 2,
                    y: r.y + r.height / 2,
                },
            ))
            .unwrap();
            if i == 0 {
                assert_eq!(ui.view().focus, Focus::FileVersions(0));
                host.borrow_mut().seed(0, b"Updated");
                ui.refresh().unwrap();
                host.borrow_mut().requests.clear();
            } else if i == 1 {
                assert_eq!(ui.view().screen, Screen::Material);
                assert!(host.borrow().requests.is_empty());
            }
        }
        assert_eq!(ui.view().screen, Screen::History);
        assert_eq!(ui.view().proposed, Some("First"));
        assert_eq!(ui.view().contents, Some("Updated"));
        assert!(host
            .borrow()
            .requests
            .iter()
            .all(|r| matches!(r.operation, wire::STAT | wire::READ | wire::VERSION_STAT)));
    }
}
scenario!(
    files_versions_paints_and_hits_the_advertised_button,
    files_versions_paints_and_hits_the_advertised_button_impl
);

fn files_open_uses_the_selected_revision_and_keeps_editor_rights_impl() {
    use nieuw_os_materiaal::sem1;
    use ui_core::semantics as sem;
    assert_eq!(ENGLISH.open_action(), "Open");
    assert_eq!(DUTCH.open_action(), "Openen");
    let id = SemanticId::OpenDocument;
    assert_eq!(sem1::id(id), 41 << 24);
    for (mode, scale) in [
        (EditMode::ReadWrite, Scale::Percent100),
        (EditMode::ReadWrite, Scale::Percent200),
        (EditMode::ReadOnly, Scale::Percent100),
        (EditMode::ReadOnly, Scale::Percent200),
    ] {
        let host = Host::new();
        host.borrow_mut().seed(0, b"First");
        host.borrow_mut().seed(1, b"Second");
        let (mut d, mut o, mut s) = ([0; 512], [0; 512], [0; 512]);
        let mut ui = controller(
            &host,
            mode,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        let f = scale.factor();
        ui.resize(Viewport::new(880 * f, 510 * f, scale, 2).unwrap())
            .unwrap();
        ui.refresh().unwrap();
        let old = ui.view().generation;
        let mut sequence = 0;
        for _ in 0..if mode == EditMode::ReadWrite { 7 } else { 6 } {
            sequence += 1;
            ui.deliver(envelope(sequence, 1, key(PhysicalKey::Tab)))
                .unwrap();
        }
        assert_eq!(ui.view().focus, Focus::FileOpen(1));
        let mut bytes = vec![0; sem::MAX_SNAPSHOT_BYTES];
        let len = sem1::encode(ui.view(), &mut bytes).unwrap();
        let mut nodes = [sem::Node::default(); MAX_SEMANTIC_NODES];
        let count = sem::decode(&bytes[..len], sem1::surface(&ui.view()), &mut nodes).unwrap();
        let node = |id| {
            nodes[..count]
                .iter()
                .find(|n| n.id == sem1::id(id))
                .unwrap()
        };
        let r = node(id).bounds;
        let read = node(SemanticId::DocumentTool).bounds;
        assert_eq!((read.x, read.y), (r.x + r.width + 10 * f, r.y));
        assert_eq!((read.width, read.height), (r.width, r.height));
        assert!(read.x + read.width <= 880 * f);
        assert_eq!(
            node(SemanticId::DocumentTool).actions,
            sem::Actions::ACTIVATE
        );
        let versions = node(SemanticId::History).bounds;
        assert_eq!(r.x, versions.x);
        assert_eq!(r.y, versions.y + versions.height + 10 * f);
        assert_eq!((r.width, r.height), (118 * f, 32 * f));
        assert!(node(id).states.contains(sem::States::FOCUSED));
        assert_eq!(node(id).actions, sem::Actions::ACTIVATE);
        assert!(node(SemanticId::Object(1)).value.is_some());
        host.borrow_mut().requests.clear();
        for contrast in [false, true] {
            ui.set_high_contrast(contrast).unwrap();
            let frame = Frame::new(ui.view());
            let mut tile = [0; TILE_PIXELS];
            frame
                .render_tile(r.x + r.width / 2, r.y + 14 * f, &mut tile)
                .unwrap();
            assert!(
                tile.iter().any(|pixel| pixel >> 16 > 160),
                "missing Open ink"
            );
            frame
                .render_tile(read.x + read.width / 2, read.y + 14 * f, &mut tile)
                .unwrap();
            assert!(
                tile.iter().any(|pixel| pixel >> 16 > 160),
                "missing Read ink"
            );
        }
        assert_eq!(ui.activate_semantic(id, old), Err(Error::StaleInput));
        assert!(host.borrow().requests.is_empty());
        host.borrow_mut().seed(1, b"Replacement");
        assert_eq!(
            ui.activate_semantic(id, ui.view().generation),
            Err(Error::Storage(StorageError::Conflict))
        );
        assert_eq!(host.borrow().requests.len(), 1);
        assert_eq!(host.borrow().requests[0].operation, wire::STAT);
        assert_eq!(ui.view().focus, Focus::Refresh);
        assert_eq!(
            ui.activate_semantic(id, ui.view().generation),
            Err(Error::InvalidInput)
        );
        ui.refresh().unwrap();
        for _ in 0..6 {
            sequence += 1;
            ui.deliver(envelope(sequence, 1, key(PhysicalKey::Tab)))
                .unwrap();
        }
        host.borrow_mut().requests.clear();
        let generation = ui.view().generation;
        if mode == EditMode::ReadOnly {
            assert_eq!(ui.view().focus, Focus::FileOpen(1));
            ui.deliver(envelope(sequence + 1, 1, key(PhysicalKey::Enter)))
                .unwrap();
        } else {
            let mut mouse = Ps2Mouse::new();
            for flags in [0x09, 0x08] {
                mouse.feed(flags).unwrap();
                mouse.feed(0).unwrap();
                let input = mouse.feed(0).unwrap().unwrap();
                sequence += 1;
                ui.deliver(envelope(
                    sequence,
                    1,
                    Event::Mouse {
                        input,
                        x: r.x + r.width / 2,
                        y: r.y + r.height / 2,
                    },
                ))
                .unwrap();
                if flags == 0x09 {
                    assert_eq!(ui.view().focus, Focus::FileOpen(1));
                    assert!(host.borrow().requests.is_empty());
                }
            }
        }
        assert_eq!(ui.view().screen, Screen::Editor);
        assert_eq!(ui.view().focus, Focus::Document);
        assert_eq!(ui.view().contents, Some("Replacement"));
        assert_eq!(ui.view().revision, 2);
        assert!(!ui.document().is_dirty());
        if mode == EditMode::ReadOnly {
            assert!(ui.insert("Edit ").is_err());
            assert_eq!(ui.view().contents, Some("Replacement"));
        } else {
            ui.insert("Edit ").unwrap();
            assert_eq!(ui.activate_semantic(id, generation), Err(Error::StaleInput));
            assert_eq!(
                ui.activate_semantic(id, ui.view().generation),
                Err(Error::InvalidInput)
            );
            assert_eq!(ui.view().contents, Some("Edit Replacement"));
            assert!(ui.document().is_dirty());
        }
        assert!(host
            .borrow()
            .requests
            .iter()
            .all(|r| matches!(r.operation, wire::STAT | wire::READ)));
    }
}
scenario!(
    files_open_uses_the_selected_revision_and_keeps_editor_rights,
    files_open_uses_the_selected_revision_and_keeps_editor_rights_impl
);

fn narrow_list_pointer_paging_reaches_real_objects_in_both_directions_impl() {
    let host = Host::new();
    host.borrow_mut().seed_named(0, b"First", b"One");
    host.borrow_mut().seed_named(1, b"Second", b"Two");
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
    ui.resize(Viewport::new(640, 480, Scale::Percent200, 2).unwrap())
        .unwrap();
    let layout = Frame::new(ui.view()).layout();
    assert_eq!(layout.list_rows(), 1);
    let mut mouse = Ps2Mouse::new();
    let mut sequence = 0;
    for (rect, expected) in [(layout.list_next, 1), (layout.list_previous, 0)] {
        for flags in [0x09, 0x08] {
            let mut event = None;
            for byte in [flags, 0, 0] {
                event = mouse.feed(byte).unwrap();
            }
            sequence += 1;
            ui.deliver(envelope(
                sequence,
                1,
                Event::Mouse {
                    input: event.unwrap(),
                    x: (rect.x + 20) * 2,
                    y: (rect.y + 20) * 2,
                },
            ))
            .unwrap();
        }
        assert_eq!(ui.view().list_scroll, expected);
        assert_eq!(ui.view().focus, Focus::Object(expected));
    }
    sequence += 1;
    ui.deliver(envelope(sequence, 1, key(PhysicalKey::PageDown)))
        .unwrap();
    sequence += 1;
    ui.deliver(envelope(sequence, 1, key(PhysicalKey::Enter)))
        .unwrap();
    assert_eq!(ui.view().contents, Some("Two"));
}
scenario!(
    narrow_list_pointer_paging_reaches_real_objects_in_both_directions,
    narrow_list_pointer_paging_reaches_real_objects_in_both_directions_impl
);

fn pointer_only_cancel_requires_fresh_down_after_outside_release_and_reentry_impl() {
    let host = Host::new();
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
    ui.create().unwrap();
    ui.insert("Keep").unwrap();
    let save = Frame::new(ui.view()).layout().save;
    let mut mouse = Ps2Mouse::new();
    let mut sequence = 0;
    let mut event = |flags| {
        let mut result = None;
        for byte in [flags, 0, 0] {
            result = mouse.feed(byte).unwrap();
        }
        result.unwrap()
    };
    sequence += 1;
    ui.deliver(envelope(
        sequence,
        3,
        Event::Mouse {
            input: event(0x09),
            x: save.x + 10,
            y: save.y + 10,
        },
    ))
    .unwrap();
    assert_eq!(ui.view().focus, Focus::Save);
    let selection = (ui.view().anchor, ui.view().caret);
    let generation = ui.view().generation;
    ui.cancel_pointer().unwrap();
    assert_eq!(ui.view().generation, generation + 1);
    let generation = ui.view().generation;
    assert!(ui.presented(generation, 1));
    ui.cancel_pointer().unwrap();
    assert_eq!(ui.view().generation, generation);
    assert!(!ui.view().dirty);
    assert_eq!(ui.view().contents, Some("Keep"));
    assert_eq!(ui.view().focus, Focus::Save);
    assert_eq!((ui.view().anchor, ui.view().caret), selection);
    assert!(ui.view().cursor.is_none());
    // Reenter while still physically held, then release over Save: no press.
    for flags in [0x09, 0x08] {
        sequence += 1;
        ui.deliver(envelope(
            sequence,
            3,
            Event::Mouse {
                input: event(flags),
                x: save.x + 10,
                y: save.y + 10,
            },
        ))
        .unwrap();
    }
    assert!(!host
        .borrow()
        .requests
        .iter()
        .any(|r| r.operation == wire::BEGIN));
    // A genuinely new down/up inside may activate. Focus generation3 is still
    // valid: pointer-only cancellation did not manufacture a focus revoke.
    for flags in [0x09, 0x08] {
        sequence += 1;
        ui.deliver(envelope(
            sequence,
            3,
            Event::Mouse {
                input: event(flags),
                x: save.x + 10,
                y: save.y + 10,
            },
        ))
        .unwrap();
    }
    assert!(ui.document().is_saving());
    assert_eq!(
        host.borrow()
            .requests
            .iter()
            .filter(|r| r.operation == wire::BEGIN)
            .count(),
        1
    );
}
scenario!(
    pointer_only_cancel_requires_fresh_down_after_outside_release_and_reentry,
    pointer_only_cancel_requires_fresh_down_after_outside_release_and_reentry_impl
);

fn vm_desktop_semantic_password_is_write_only_bounded_and_generation_bound_impl() {
    use nieuw_os_materiaal::{
        desktop::{Page, Target},
        session::MAX_PASSWORD_BYTES,
    };
    for scale in [Scale::Percent100, Scale::Percent200] {
        let host = Host::new();
        let (mut a, mut b, mut c) = ([0; 4096], [0; 4096], [0; 4096]);
        let mut ui = controller(
            &host,
            EditMode::ReadWrite,
            Buffers {
                draft: &mut a,
                original: &mut b,
                staging: &mut c,
            },
        );
        ui.resize(Viewport::new(800, 600, scale, 2).unwrap())
            .unwrap();
        ui.enable_vm_desktop().unwrap();
        let password = SemanticId::Desktop(Target::Password);
        assert_eq!(
            ui.set_semantic_value(password, ui.view().generation, "secret"),
            Err(Error::InvalidInput)
        );
        ui.activate_semantic(SemanticId::Desktop(Target::Personal), ui.view().generation)
            .unwrap();
        let old_generation = ui.view().generation;
        ui.set_semantic_value(password, old_generation, "synthetic-password")
            .unwrap();
        assert_eq!(ui.view().desktop.unwrap().password_len(), 18);
        assert_eq!(
            ui.set_semantic_value(password, old_generation, "stale"),
            Err(Error::StaleInput)
        );
        for value in [
            "bad\nvalue",
            "bad\0value",
            &"x".repeat(MAX_PASSWORD_BYTES + 1),
        ] {
            let generation = ui.view().generation;
            assert_eq!(
                ui.set_semantic_value(password, generation, value),
                Err(Error::InvalidInput)
            );
            assert_eq!(ui.view().generation, generation);
            assert_eq!(ui.view().desktop.unwrap().password_len(), 18);
        }
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
        let node = nodes[..count]
            .iter()
            .find(|node| node.id == password)
            .unwrap();
        assert_eq!(node.role, Role::TextEditor);
        assert_eq!(node.label, UI.password());
        let dutch = UI.language_tag() == "nl";
        for (target, english, nl) in [
            (Target::Submit, "Sign in", "Inloggen"),
            (Target::Fingerprint, "Fingerprint", "Vingerafdruk"),
            (Target::Fido2, "FIDO2 security key", "Beveiligingssleutel"),
        ] {
            let expected = if dutch { nl } else { english };
            assert!(nodes[..count]
                .iter()
                .any(|n| n.id == SemanticId::Desktop(target) && n.label == expected));
        }
        assert!(node.enabled && node.actions.set_value && node.focused);
        assert_eq!(node.value, None);
        assert_eq!(node.selection, None);
        assert!(!node.actions.activate);
        assert!(nodes[..count].iter().all(|node| node.value.is_none()));
        ui.set_semantic_value(
            password,
            ui.view().generation,
            &"x".repeat(MAX_PASSWORD_BYTES),
        )
        .unwrap();
        assert_eq!(
            ui.view().desktop.unwrap().password_len(),
            MAX_PASSWORD_BYTES
        );
        ui.set_semantic_value(password, ui.view().generation, "")
            .unwrap();
        assert_eq!(ui.view().desktop.unwrap().password_len(), 0);
        ui.set_semantic_value(password, ui.view().generation, "niet-authentiek")
            .unwrap();
        ui.activate_semantic(SemanticId::Desktop(Target::Submit), ui.view().generation)
            .unwrap();
        let desktop = ui.view().desktop.unwrap();
        assert_eq!(desktop.page(), Page::Login);
        assert!(desktop.unavailable());
        assert_eq!(desktop.password_len(), 0);
        assert!(host.borrow().requests.is_empty());
        ui.activate_semantic(SemanticId::Desktop(Target::Back), ui.view().generation)
            .unwrap();
        ui.activate_semantic(SemanticId::Desktop(Target::Guest), ui.view().generation)
            .unwrap();
        assert_eq!(
            ui.set_semantic_value(password, ui.view().generation, "guest"),
            Err(Error::InvalidInput)
        );
    }
}
scenario!(
    vm_desktop_semantic_password_is_write_only_bounded_and_generation_bound,
    vm_desktop_semantic_password_is_write_only_bounded_and_generation_bound_impl
);
fn vm_desktop_guest_navigation_semantics_and_storage_impl() {
    use nieuw_os_materiaal::desktop::{Page, Target};
    let host = Host::new();
    host.borrow_mut().seed_named(0, b"Prive naam", b"inhoud");
    let (mut a, mut b, mut c) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut ui = controller(
        &host,
        EditMode::ReadWrite,
        Buffers {
            draft: &mut a,
            original: &mut b,
            staging: &mut c,
        },
    );
    ui.enable_vm_desktop().unwrap();
    {
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
        assert_semantic_tree(&nodes, count);
        let dutch = UI.language_tag() == "nl";
        for (target, english, nl) in [
            (Target::Guest, "Guest (VM test)", "Gast (VM-test)"),
            (Target::Personal, "Personal account", "Eigen gebruiker"),
        ] {
            let expected = if dutch { nl } else { english };
            assert!(nodes[..count]
                .iter()
                .any(|n| n.id == SemanticId::Desktop(target) && n.label == expected));
        }
        assert!(!nodes[..count]
            .iter()
            .any(|node| node.label.contains("Prive")));
    }
    let activate = |ui: &mut nieuw_os_materiaal::controller::Controller<'_, Port>, target| {
        ui.activate_semantic(SemanticId::Desktop(target), ui.view().generation)
            .unwrap();
    };
    activate(&mut ui, Target::Guest);
    assert_eq!(ui.view().desktop.unwrap().page(), Page::Login);
    activate(&mut ui, Target::Submit);
    assert_eq!(ui.view().desktop.unwrap().page(), Page::Home);
    activate(&mut ui, Target::Search);
    {
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
        assert_semantic_tree(&nodes, count);
        assert!(nodes[..count]
            .iter()
            .any(|n| n.id == SemanticId::Desktop(Target::SearchField)
                && n.role == Role::TextEditor
                && n.actions.set_value));
    }
    let generation = ui.view().generation;
    ui.set_semantic_value(
        SemanticId::Desktop(Target::SearchField),
        generation,
        "onbekend",
    )
    .unwrap();
    assert!(ui
        .activate_semantic(SemanticId::Desktop(Target::Material), ui.view().generation)
        .is_err());
    assert!(ui
        .set_semantic_value(SemanticId::Desktop(Target::SearchField), generation, "mat")
        .is_err());
    for query in [
        "Files",
        "documents",
        "Folders",
        "mappen",
        "Bestanden",
        "Nebula",
        "mat",
    ] {
        ui.set_semantic_value(
            SemanticId::Desktop(Target::SearchField),
            ui.view().generation,
            query,
        )
        .unwrap();
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
        assert!(
            nodes[..count].iter().any(|n| {
                n.id == SemanticId::Desktop(Target::Material) && n.label == UI.files() && n.enabled
            }),
            "{query}"
        );
    }
    activate(&mut ui, Target::Material);
    assert_eq!(ui.view().desktop.unwrap().page(), Page::Material);
    assert_eq!(ui.view().objects.len(), 1);
    ui.open(0).unwrap();
    ui.insert("extra").unwrap();
    // Escape from an editor must retain its normal unsaved-work dialog.
    ui.deliver(envelope(1, 1, key(PhysicalKey::Escape)))
        .unwrap();
    assert_eq!(ui.view().screen, Screen::ConfirmClose);
    assert!(ui.document().is_dirty());
}
scenario!(
    vm_desktop_guest_navigation_semantics_and_storage,
    vm_desktop_guest_navigation_semantics_and_storage_impl
);

fn vm_desktop_cancel_cannot_release_an_old_account_click_impl() {
    use nieuw_os_materiaal::desktop::{Page, Target};
    for cancellation in [true, false] {
        let host = Host::new();
        let (mut a, mut b, mut c) = ([0; 4096], [0; 4096], [0; 4096]);
        let mut ui = controller(
            &host,
            EditMode::ReadWrite,
            Buffers {
                draft: &mut a,
                original: &mut b,
                staging: &mut c,
            },
        );
        ui.enable_vm_desktop().unwrap();
        let rect = ui
            .view()
            .desktop
            .unwrap()
            .controls(ui.view().viewport)
            .into_iter()
            .flatten()
            .find(|(t, _, _)| *t == Target::Guest)
            .unwrap()
            .1;
        let x = rect.x + 16;
        let y = rect.y + 16;
        let mut mouse = Ps2Mouse::new();
        let mut event = None;
        for byte in [0x09, 0, 0] {
            if let Some(input) = mouse.feed(byte).unwrap() {
                event = Some(Event::Mouse { input, x, y });
            }
        }
        ui.deliver(envelope(1, 1, event.unwrap())).unwrap();
        let mut sequence = 2;
        if cancellation {
            ui.deliver(envelope(
                sequence,
                1,
                Event::Cancel(CancelReason::FocusLost),
            ))
            .unwrap();
            sequence += 1;
        }
        for byte in [0x08, 0, 0] {
            if let Some(input) = mouse.feed(byte).unwrap() {
                event = Some(Event::Mouse { input, x, y });
            }
        }
        ui.deliver(envelope(sequence, 2, event.unwrap())).unwrap();
        assert_eq!(ui.view().desktop.unwrap().page(), Page::Accounts);
    }
}
scenario!(
    vm_desktop_cancel_cannot_release_an_old_account_click,
    vm_desktop_cancel_cannot_release_an_old_account_click_impl
);

#[test]
fn vm_desktop_controls_remain_inside_supported_viewports() {
    use nieuw_os_materiaal::desktop::{Desktop, Target};
    for (width, height, scale) in [
        (320, 240, Scale::Percent100),
        (800, 600, Scale::Percent200),
        (768, 536, Scale::Percent100),
    ] {
        let viewport = Viewport::new(width, height, scale, 1).unwrap();
        let mut desktop = Desktop::new();
        for step in 0..4 {
            for (_, bounds, _) in desktop.controls(viewport).into_iter().flatten() {
                assert!(bounds.x + bounds.width <= viewport.logical_width());
                assert!(bounds.y + bounds.height <= viewport.logical_height());
            }
            match step {
                0 => {
                    desktop.activate(Target::Guest);
                }
                1 => {
                    desktop.activate(Target::Submit);
                }
                2 => {
                    desktop.activate(Target::Search);
                }
                _ => {}
            }
        }
    }
}

fn clipboard_selection_and_paste_keep_utf8_and_storage_state_atomic_impl() {
    let host = Host::new();
    let (mut draft, mut original, mut scratch) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut ui = controller(
        &host,
        EditMode::ReadWrite,
        Buffers {
            draft: &mut draft,
            original: &mut original,
            staging: &mut scratch,
        },
    );
    ui.create().unwrap();
    ui.insert("Café").unwrap();
    assert_eq!(
        ui.clipboard_selection(),
        None,
        "no entire-document fallback"
    );
    ui.deliver(envelope(1, 1, control(PhysicalKey::A))).unwrap();
    assert_eq!(ui.clipboard_selection(), Some("Café"));
    ui.paste_clipboard("2+3").unwrap();
    assert_eq!(ui.view().contents, Some("2+3"));
    assert_eq!(ui.view().caret, 3);
    ui.deliver(envelope(2, 1, control(PhysicalKey::A))).unwrap();
    let before = (ui.view().caret, ui.view().anchor);
    assert!(ui.paste_clipboard(&"a".repeat(4097)).is_err());
    assert_eq!(ui.view().contents, Some("2+3"));
    assert_eq!((ui.view().caret, ui.view().anchor), before);
    ui.clipboard_feedback(Status::ClipboardCopied).unwrap();
    assert_eq!(ui.view().status, Status::ClipboardCopied);
    assert!(
        ui.document().is_dirty(),
        "copy feedback cannot mark a document saved"
    );
    ui.save().unwrap();
    let saving = ui.view().status;
    ui.paste_clipboard("99").unwrap();
    ui.clipboard_feedback(Status::ClipboardEmpty).unwrap();
    assert_eq!(ui.view().contents, Some("2+3"));
    assert_eq!(
        ui.view().status,
        saving,
        "clipboard feedback cannot hide saving"
    );
}
scenario!(
    clipboard_selection_and_paste_keep_utf8_and_storage_state_atomic,
    clipboard_selection_and_paste_keep_utf8_and_storage_state_atomic_impl
);

/// Exactly one semantic node is focused, enabled and has visible bounds.
fn assert_single_live_focus(ui_view: nieuw_os_materiaal::controller::View<'_>) -> SemanticId {
    let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
    let count = Frame::new(ui_view).semantics(&mut nodes).unwrap();
    let mut focused = nodes[..count].iter().filter(|node| node.focused);
    let node = focused.next().expect("one semantic node must be focused");
    assert!(focused.next().is_none(), "only one node may be focused");
    assert!(node.enabled, "focused node {:?} must be enabled", node.id);
    assert!(
        node.bounds.width > 0 && node.bounds.height > 0,
        "focused node {:?} must be visible",
        node.id
    );
    node.id
}

// R113-1: a SaveAndBack BEGIN failure that keeps saving possible (quota)
// must not leave focus on the modal-only SaveAndBack control in the editor.
fn r113_save_and_back_begin_failure_refocuses_editor_control_impl() {
    let host = Host::new();
    host.borrow_mut().seed(0, b"Original");
    let big = vec![b'a'; 4096 * 5];
    for object in 1..7 {
        host.borrow_mut().seed(object, &big);
    }
    host.borrow_mut().seed(7, &vec![b'b'; 4096 * 9]);
    let (mut d, mut o, mut s) = ([0; 1024], [0; 1024], [0; 1024]);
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
    ui.insert("Mine ").unwrap();
    ui.request_back().unwrap();
    ui.deliver(envelope(
        1,
        1,
        Event::Key(KeyboardEvent {
            key: PhysicalKey::Tab,
            action: KeyAction::Press,
            modifiers: KeyboardModifiers {
                left_shift: true,
                ..KeyboardModifiers::default()
            },
        }),
    ))
    .unwrap();
    assert_eq!(ui.view().focus, Focus::SaveAndBack);
    assert_eq!(
        ui.deliver(envelope(2, 1, key(PhysicalKey::Enter))),
        Err(Error::Storage(StorageError::Service(
            volume_core::Status::Quota
        )))
    );
    assert_eq!(ui.view().screen, Screen::Editor);
    assert!(ui.view().can_save);
    assert_ne!(ui.view().focus, Focus::SaveAndBack);
    assert_eq!(ui.view().focus, Focus::Save);
    assert_eq!(assert_single_live_focus(ui.view()), SemanticId::Save);
    // Enter retries the explicit save instead of hitting a dangling node.
    assert_eq!(
        ui.deliver(envelope(3, 1, key(PhysicalKey::Enter))),
        Err(Error::Storage(StorageError::Service(
            volume_core::Status::Quota
        )))
    );
    assert_eq!(assert_single_live_focus(ui.view()), SemanticId::Save);
    assert_eq!(ui.view().contents, Some("Mine Original"));
}
scenario!(
    r113_save_and_back_begin_failure_refocuses_editor_control,
    r113_save_and_back_begin_failure_refocuses_editor_control_impl
);

// R113-2: returning to Material in read-only mode must not focus the
// disabled New control; it uses the read-only initial focus (Refresh).
fn r113_read_only_back_focuses_enabled_refresh_impl() {
    let host = Host::new();
    host.borrow_mut().seed(0, b"Original");
    host.borrow_mut().seed(1, b"Second");
    let (mut d, mut o, mut s) = ([0; 1024], [0; 1024], [0; 1024]);
    let mut ui = controller(
        &host,
        EditMode::ReadOnly,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    assert_eq!(ui.view().focus, Focus::Refresh);
    ui.open(0).unwrap();
    ui.deliver(envelope(1, 1, key(PhysicalKey::Escape)))
        .unwrap();
    assert_eq!(ui.view().screen, Screen::Material);
    assert_eq!(ui.view().focus, Focus::Refresh);
    assert_eq!(assert_single_live_focus(ui.view()), SemanticId::Refresh);
    ui.deliver(envelope(2, 1, key(PhysicalKey::Enter))).unwrap();
    assert_eq!(ui.view().screen, Screen::Material);
    assert_eq!(assert_single_live_focus(ui.view()), SemanticId::Refresh);
}
scenario!(
    r113_read_only_back_focuses_enabled_refresh,
    r113_read_only_back_focuses_enabled_refresh_impl
);

// R113-3: a pending pointer press/drag is bound to the old screen/list and
// must not survive an accepted semantic action that replaces that context.
fn r113_semantic_action_cancels_pending_pointer_gesture_impl() {
    let host = Host::new();
    host.borrow_mut().seed_named(1, b"Een", b"one");
    host.borrow_mut().seed_named(2, b"Twee", b"two");
    let (mut d, mut o, mut s) = ([0; 1024], [0; 1024], [0; 1024]);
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
    let row = Frame::new(ui.view()).layout().object(0);
    let mut mouse = Ps2Mouse::new();
    let mut packet = |flags: u8| {
        let mut input = None;
        for byte in [flags, 0, 0] {
            input = mouse.feed(byte).unwrap();
        }
        input.unwrap()
    };
    let (x, y) = (row.x + 10, row.y + 10);
    ui.deliver(envelope(
        1,
        1,
        Event::Mouse {
            input: packet(0x09),
            x,
            y,
        },
    ))
    .unwrap();
    host.borrow_mut().seed_named(0, b"Nul", b"zero");
    ui.activate_semantic(SemanticId::Refresh, ui.view().generation)
        .unwrap();
    assert_eq!(ui.view().objects.len(), 3);
    ui.deliver(envelope(
        2,
        1,
        Event::Mouse {
            input: packet(0x08),
            x,
            y,
        },
    ))
    .unwrap();
    assert_ne!(
        ui.view().contents,
        Some("zero"),
        "release opened an unpressed object"
    );
    assert_eq!(ui.view().screen, Screen::Material);
    assert_eq!(ui.view().contents, None);

    // A text drag must not keep extending a selection over replaced text.
    ui.open(1).unwrap();
    let editor = Frame::new(ui.view()).layout().editor;
    ui.deliver(envelope(
        3,
        1,
        Event::Mouse {
            input: packet(0x09),
            x: editor.x + 8,
            y: editor.y + 8,
        },
    ))
    .unwrap();
    ui.set_semantic_value(SemanticId::Document, ui.view().generation, "replaced text")
        .unwrap();
    assert_eq!(ui.view().caret, "replaced text".len());
    ui.deliver(envelope(
        4,
        1,
        Event::Mouse {
            input: packet(0x09),
            x: editor.x + 8,
            y: editor.y + 8,
        },
    ))
    .unwrap();
    assert_eq!(
        ui.view().caret,
        ui.view().anchor,
        "stale drag changed the selection"
    );
    assert_eq!(ui.view().caret, "replaced text".len());
}
scenario!(
    r113_semantic_action_cancels_pending_pointer_gesture,
    r113_semantic_action_cancels_pending_pointer_gesture_impl
);

scenario!(scaled_click_after_resize, scaled_click_after_resize_impl);

fn scaled_click_after_resize_impl() {
    let host = Host::new();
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
    ui.create().unwrap();
    ui.insert("one\nCafé\nthree").unwrap();
    let normal = Frame::new(ui.view()).layout().line_height();
    ui.system_look(false, false, 200).unwrap();
    ui.resize(Viewport::new(800, 600, Scale::Percent100, 2).unwrap())
        .unwrap();
    let layout = Frame::new(ui.view()).layout();
    assert!(layout.line_height() > normal);
    let x = layout.text_left() + 1;
    let y = layout.text_top() + layout.line_height() + 2;
    let mut mouse = Ps2Mouse::new();
    for (sequence, flags) in [(1, 0x09), (2, 0x08)] {
        mouse.feed(flags).unwrap();
        mouse.feed(0).unwrap();
        let input = mouse.feed(0).unwrap().unwrap();
        ui.deliver(envelope(sequence, 1, Event::Mouse { input, x, y }))
            .unwrap();
    }
    assert_eq!(ui.view().caret, 4);
    assert_eq!(ui.view().contents, Some("one\nCafé\nthree"));
}

scenario!(
    mixed_endings_are_atomic_and_undo_restores_the_original_bytes,
    mixed_endings_impl
);

fn mixed_endings_impl() {
    use PhysicalKey::*;
    let original = "café\r\nwerk\nnaïef\r\n";
    for (input, events, expected) in [
        (
            original,
            &[key(End), key(Right), key(X)][..],
            "café\r\nxwerk\nnaïef\r\n",
        ),
        (
            original,
            &[key(End), key(Right), key(Backspace)],
            "caféwerk\nnaïef\r\n",
        ),
        (
            original,
            &[key(End), key(Right), key(Left), key(Delete)],
            "caféwerk\nnaïef\r\n",
        ),
        (original, &[key(Enter)], "\r\ncafé\r\nwerk\nnaïef\r\n"),
        ("a\rb\rc\nd", &[key(KeypadEnter)], "\ra\rb\rc\nd"),
        ("a\rb\r\nc\nd", &[key(Enter)], "\na\rb\r\nc\nd"),
        ("a\rb\r\nc", &[key(Enter)], "\r\na\rb\r\nc"),
        (
            "a\rb\nc\nd",
            &[key(End), key(Right), key(Enter)],
            "a\r\r\nb\nc\nd",
        ),
        ("a\nb\rc\rd", &[key(End), key(Enter)], "a\r\n\nb\rc\rd"),
    ] {
        let host = Host::new();
        host.borrow_mut().seed(0, input.as_bytes());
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
        ui.deliver(envelope(1, 1, control(Home))).unwrap();
        for (i, event) in events.iter().enumerate() {
            ui.deliver(envelope(i as u64 + 2, 1, *event)).unwrap();
            let at = ui.view().caret;
            let bytes = ui.view().contents.unwrap().as_bytes();
            assert!(
                at == 0 || bytes.get(at - 1..=at) != Some(b"\r\n"),
                "{event:?} split a line ending"
            );
        }
        assert_eq!(ui.view().contents, Some(expected));
        ui.deliver(envelope(events.len() as u64 + 2, 1, control(Z)))
            .unwrap();
        assert_eq!(ui.view().contents, Some(input));
        ui.deliver(envelope(events.len() as u64 + 3, 1, control(Y)))
            .unwrap();
        assert_eq!(ui.view().contents, Some(expected));
        ui.deliver(envelope(events.len() as u64 + 4, 1, control(S)))
            .unwrap();
        while !ui.advance_save().unwrap() {}
        ui.request_back().unwrap();
        ui.open(0).unwrap();
        assert_eq!(ui.view().contents, Some(expected));
    }
}

scenario!(
    files_resume_preserves_the_visual_end_of_a_wrapped_line,
    files_resume_wrap_impl
);

fn files_resume_wrap_impl() {
    use PhysicalKey::*;
    let host = Host::new();
    let text = [b'W'; 240];
    host.borrow_mut().seed(0, &text);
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
    ui.deliver(envelope(1, 1, control(Home))).unwrap();
    ui.deliver(envelope(2, 1, key(End))).unwrap();
    let end = ui.view().caret;
    assert!((1..text.len()).contains(&end) && ui.view().caret_trailing);
    ui.request_back().unwrap();
    ui.open(0).unwrap();
    assert_eq!((ui.view().caret, ui.view().anchor), (end, end));
    assert!(ui.view().caret_trailing);

    ui.request_back().unwrap();
    host.borrow_mut().seed(0, &text);
    ui.open(0).unwrap();
    assert_eq!(ui.view().caret, 0);
    assert!(!ui.view().caret_trailing);
}

scenario!(
    files_resume_checks_the_document_before_restoring_only_the_caret,
    files_resume_impl
);

scenario!(
    files_resume_search_returns_to_the_same_match,
    files_resume_search_impl
);

fn files_resume_search_impl() {
    use PhysicalKey::*;
    #[derive(Clone, Copy, PartialEq)]
    enum Case {
        Same,
        Changed,
        Multiple,
        ReadOnly,
        Denied,
    }
    for case in [
        Case::Same,
        Case::Changed,
        Case::Multiple,
        Case::ReadOnly,
        Case::Denied,
    ] {
        let host = Host::new();
        host.borrow_mut().seed_named(0, b"Report", b"sample");
        let (mut d, mut o, mut s) = ([0; 512], [0; 512], [0; 512]);
        let mut ui = controller(
            &host,
            if case == Case::ReadOnly {
                EditMode::ReadOnly
            } else {
                EditMode::ReadWrite
            },
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        ui.refresh().unwrap();
        ui.set_search_query("Report").unwrap();
        ui.deliver(envelope(1, 1, key(Enter))).unwrap();
        ui.deliver(envelope(2, 1, control(Home))).unwrap();
        ui.deliver(envelope(3, 1, key(Right))).unwrap();
        match case {
            Case::Changed => host.borrow_mut().seed_named(0, b"Report", b"changed"),
            Case::Multiple => host.borrow_mut().seed_named(1, b"Report 2", b"other"),
            Case::Denied => host.borrow_mut().deny_list = true,
            _ => {}
        }
        let back = ui.deliver(envelope(4, 1, key(Escape)));
        assert_eq!(ui.view().screen, Screen::Material);
        if case == Case::Denied {
            assert!(back.is_err());
            assert!(ui.view().objects.is_empty());
            assert_ne!(ui.view().focus, Focus::Search);
            continue;
        }
        back.unwrap();
        if case != Case::Same {
            assert_eq!(
                ui.view().focus,
                if case == Case::ReadOnly {
                    Focus::Refresh
                } else {
                    Focus::New
                }
            );
            continue;
        }
        assert_eq!(ui.view().focus, Focus::Search);
        ui.deliver(envelope(5, 1, key(Enter))).unwrap();
        assert_eq!(ui.view().contents, Some("sample"));
        assert_eq!(ui.view().caret, 1);
    }
}

fn files_resume_impl() {
    use PhysicalKey::*;
    #[derive(Debug)]
    enum Reopen {
        Changed,
        Other,
        Refused(volume_core::Status),
        Same,
    }
    const TEXT: &str = "café\r\nnext";
    for case in [
        Reopen::Changed,
        Reopen::Other,
        Reopen::Refused(volume_core::Status::Io),
        Reopen::Refused(volume_core::Status::Access),
        Reopen::Same,
    ] {
        let host = Host::new();
        host.borrow_mut().seed(0, TEXT.as_bytes());
        host.borrow_mut().seed(1, TEXT.as_bytes());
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
        ui.deliver(envelope(1, 1, control(Home))).unwrap();
        ui.deliver(envelope(2, 1, key(End))).unwrap();
        ui.deliver(envelope(
            3,
            1,
            Event::Key(KeyboardEvent {
                key: Right,
                action: KeyAction::Press,
                modifiers: KeyboardModifiers {
                    left_shift: true,
                    ..Default::default()
                },
            }),
        ))
        .unwrap();
        let place = "café\r\n".len();
        assert_eq!((ui.view().anchor, ui.view().caret), ("café".len(), place));
        ui.request_back().unwrap();
        assert_eq!(ui.view().screen, Screen::Material);
        match case {
            // Same bytes and name, but a different revision or object.
            Reopen::Changed => host.borrow_mut().seed(0, TEXT.as_bytes()),
            Reopen::Other => {
                ui.open(1).unwrap();
                assert_eq!((ui.view().caret, ui.view().anchor), (0, 0));
                ui.request_back().unwrap();
            }
            Reopen::Refused(status) => {
                host.borrow_mut().refuse.push((wire::READ, 0, status));
                assert_eq!(
                    ui.open(0),
                    Err(Error::Storage(StorageError::Service(status)))
                );
                assert_eq!(ui.view().screen, Screen::Material);
                host.borrow_mut().refuse.clear();
            }
            Reopen::Same => {}
        }
        host.borrow_mut().requests.clear();
        ui.open(0).unwrap();
        let h = host.borrow();
        assert_eq!(h.requests[0].operation, wire::STAT);
        let read = h
            .requests
            .iter()
            .find(|r| r.operation == wire::READ)
            .unwrap();
        assert_eq!(
            read.revision,
            if matches!(case, Reopen::Changed) {
                2
            } else {
                1
            }
        );
        assert_eq!(ui.view().contents, Some(TEXT));
        let expected = if matches!(case, Reopen::Same) {
            place
        } else {
            0
        };
        assert_eq!(
            (ui.view().caret, ui.view().anchor),
            (expected, expected),
            "{case:?}"
        );
        drop(h);
        if matches!(case, Reopen::Same) {
            ui.insert("x").unwrap();
            ui.save().unwrap();
            while !ui.advance_save().unwrap() {}
            assert_eq!(ui.view().status, Status::Saved { revision: 2 });
            ui.request_back().unwrap();
            ui.open(0).unwrap();
            assert_eq!((ui.view().caret, ui.view().anchor), (place + 1, place + 1));
        }
        assert!(!ui.document().is_dirty());
    }
}

scenario!(
    files_resume_does_not_transfer_an_open_text_position_to_a_replacement_volume,
    files_resume_replacement_impl
);

fn files_resume_replacement_impl() {
    let host = Host::new();
    let text = "café\r\nnext";
    host.borrow_mut().seed(0, text.as_bytes());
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
    ui.deliver(envelope(1, 1, control(PhysicalKey::Home)))
        .unwrap();
    ui.deliver(envelope(2, 1, key(PhysicalKey::End))).unwrap();
    let at = "café".len();
    assert_eq!((ui.view().caret, ui.view().anchor), (at, at));
    assert!(!ui.document().is_dirty());

    // The disk has the very same object, revision and content. Back must
    // not record a position from before the storage connection changed.
    let next = replacement(&host);
    ui.replace_volume(volume(&next)).unwrap();
    assert_eq!(ui.view().screen, Screen::Editor);
    ui.request_back().unwrap();
    assert_eq!(ui.view().screen, Screen::Material);
    next.borrow_mut().requests.clear();
    ui.open(0).unwrap();
    let h = next.borrow();
    assert_eq!(h.requests[0].operation, wire::STAT);
    assert!(h
        .requests
        .iter()
        .any(|r| r.operation == wire::READ && r.revision == 1));
    assert_eq!(ui.view().contents, Some(text));
    assert_eq!((ui.view().caret, ui.view().anchor), (0, 0));
    assert!(!ui.document().is_dirty());
}

fn explicit_refresh_reports_only_authorized_personal_space_impl() {
    fn check_status(frame: Frame<'_>, expected: &str) {
        assert_eq!(frame.displayed_status_text(), expected);
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = frame.semantics(&mut nodes).unwrap();
        let status = nodes[..count]
            .iter()
            .find(|node| node.id == SemanticId::Status)
            .unwrap();
        assert_eq!(status.label, expected);
        assert!(!status.actions.activate);
    }

    let host = Host::new();
    let (mut d, mut o, mut s) = ([0; 1024], [0; 1024], [0; 1024]);
    let mut ui = controller(
        &host,
        EditMode::ReadWrite,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    let asked = || {
        host.borrow()
            .requests
            .iter()
            .filter(|header| header.operation == wire::SPACE)
            .count()
    };
    // The first list also asks, once: has this volume a place for unsaved text?
    let requests = || asked().saturating_sub(1);
    ui.deliver(envelope(1, 1, key(PhysicalKey::Tab))).unwrap();
    assert_eq!(ui.view().focus, Focus::Refresh);
    assert_eq!(requests(), 0);
    ui.deliver(envelope(2, 1, key(PhysicalKey::Enter))).unwrap();
    assert_eq!(requests(), 1);
    let ready: &'static str = Frame::new(ui.view()).status_text();
    assert_eq!(ready, UI.ready());
    check_status(
        Frame::new(ui.view()),
        &format!("{} 0 KiB · {} 160 KiB", UI.space_used(), UI.quota_left()),
    );

    for scale in [Scale::Percent100, Scale::Percent200] {
        let mut view = ui.view();
        view.viewport =
            Viewport::new(320 * scale.factor(), 240 * scale.factor(), scale, 2).unwrap();
        check_status(
            Frame::new(view),
            &format!("{} 0 KiB · {} 160 KiB", UI.space_used(), UI.quota_left()),
        );
    }

    // Compare painted glyphs, not just the setting or the semantic label.
    let mut ink = Vec::new();
    for (generation, width, percent) in [(2, 440, 100), (3, 440, 200), (4, 1280, 200)] {
        ui.resize(Viewport::new(width, 720, Scale::Percent100, generation).unwrap())
            .unwrap();
        ui.system_look(false, false, percent).unwrap();
        let frame = Frame::for_files(ui.view());
        let area = frame.status_area();
        let mut rows = 0;
        for y in (area.y..area.y + area.height).step_by(8) {
            let mut painted = [false; 8];
            for x in (area.x.next_multiple_of(32)..area.x + area.width - 31).step_by(32) {
                let mut tile = [0; TILE_PIXELS];
                frame.render_tile(x, y, &mut tile).unwrap();
                for (line, row) in painted.iter_mut().zip(tile.as_chunks::<32>().0) {
                    *line |= row.iter().any(|pixel| *pixel != row[0]);
                }
            }
            rows += painted.into_iter().filter(|line| *line).count();
        }
        ink.push(rows);
    }
    assert!(ink[0] > 0 && ink[1] > ink[0] && ink[2] > ink[1], "{ink:?}");
    ui.system_look(false, false, 100).unwrap();

    // An older volume can still list documents, but its last measurement
    // must not be presented as a fresh one.
    host.borrow_mut()
        .refuse
        .push((wire::SPACE, 0, volume_core::Status::NoSys));
    ui.deliver(envelope(3, 1, key(PhysicalKey::Enter))).unwrap();
    assert_eq!(requests(), 2);
    check_status(
        Frame::new(ui.view()),
        nieuw_os_materiaal::render::status_label(Status::Ready),
    );
    host.borrow_mut().refuse.clear();
    host.borrow_mut()
        .refuse
        .push((wire::SPACE, 0, volume_core::Status::Busy));
    assert_eq!(
        ui.deliver(envelope(4, 1, key(PhysicalKey::Enter))),
        Err(Error::Storage(StorageError::Service(
            volume_core::Status::Busy
        )))
    );
    assert_eq!(requests(), 3);
    host.borrow_mut().refuse.clear();
    ui.deliver(envelope(5, 1, key(PhysicalKey::Enter))).unwrap();
    assert_eq!(requests(), 4);
    check_status(
        Frame::new(ui.view()),
        &format!("{} 0 KiB · {} 160 KiB", UI.space_used(), UI.quota_left()),
    );

    host.borrow_mut()
        .refuse
        .push((wire::SPACE, 0, volume_core::Status::Access));
    let denied = Error::Storage(StorageError::Service(volume_core::Status::Access));
    assert_eq!(ui.view().focus, Focus::Refresh);
    assert_eq!(
        ui.deliver(envelope(6, 1, key(PhysicalKey::Enter))),
        Err(denied)
    );
    assert_eq!(requests(), 5);
    assert_eq!(ui.view().status, Status::Failed(denied));
    assert!(ui.view().objects.is_empty());
    assert!(!ui.view().can_save);
    check_status(
        Frame::new(ui.view()),
        nieuw_os_materiaal::render::status_label(Status::Failed(denied)),
    );
}
scenario!(
    explicit_refresh_reports_only_authorized_personal_space,
    explicit_refresh_reports_only_authorized_personal_space_impl
);

fn plain_f5_refreshes_files_once_and_leaves_the_editor_alone_impl() {
    use PhysicalKey::F5;
    let host = Host::new();
    host.borrow_mut().seed(0, b"Original");
    let (mut d, mut o, mut s) = ([0; 1024], [0; 1024], [0; 1024]);
    let mut ui = controller(
        &host,
        EditMode::ReadWrite,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    let asked = || {
        host.borrow()
            .requests
            .iter()
            .filter(|header| header.operation == wire::SPACE)
            .count()
    };
    // The first list also asks, once: has this volume a place for unsaved text?
    let requests = || asked().saturating_sub(1);
    assert_eq!(requests(), 0);
    ui.deliver(envelope(1, 1, key(F5))).unwrap();
    assert_eq!(requests(), 1);
    let status = Frame::new(ui.view()).displayed_status_text().to_owned();
    for (sequence, action) in [(2, KeyAction::Repeat), (3, KeyAction::Release)] {
        ui.deliver(envelope(
            sequence,
            1,
            Event::Key(KeyboardEvent {
                key: F5,
                action,
                modifiers: KeyboardModifiers::default(),
            }),
        ))
        .unwrap();
    }
    ui.deliver(envelope(4, 1, control(F5))).unwrap();
    ui.deliver(envelope(
        5,
        1,
        Event::Key(KeyboardEvent {
            key: F5,
            action: KeyAction::Release,
            modifiers: KeyboardModifiers::default(),
        }),
    ))
    .unwrap();
    assert_eq!(requests(), 1);
    ui.activate_semantic(SemanticId::Refresh, ui.view().generation)
        .unwrap();
    assert_eq!(requests(), 2);
    assert_eq!(Frame::new(ui.view()).displayed_status_text(), status);

    ui.open(0).unwrap();
    ui.insert("Draft ").unwrap();
    let draft = ui.view().contents.unwrap().to_owned();
    let before = requests();
    ui.deliver(envelope(6, 1, key(F5))).unwrap();
    assert_eq!(requests(), before);
    assert_eq!(ui.view().contents, Some(draft.as_str()));
    assert!(ui.document().is_dirty());
}
scenario!(
    plain_f5_refreshes_files_once_and_leaves_the_editor_alone,
    plain_f5_refreshes_files_once_and_leaves_the_editor_alone_impl
);

fn f5_replaces_the_restore_confirmation_with_current_usage_impl() {
    let host = Host::new();
    host.borrow_mut().seed(0, b"Original");
    host.borrow_mut().seed(0, b"Changed");
    let (mut d, mut o, mut s) = ([0; 1024], [0; 1024], [0; 1024]);
    let mut ui = controller(
        &host,
        EditMode::ReadWrite,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    let asked = || {
        host.borrow()
            .requests
            .iter()
            .filter(|h| h.operation == wire::SPACE)
            .count()
    };
    // The first list also asks, once: has this volume a place for unsaved text?
    let requests = || asked().saturating_sub(1);
    ui.open(0).unwrap();
    let history = Event::Key(KeyboardEvent {
        key: PhysicalKey::H,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers {
            left_alt: true,
            ..Default::default()
        },
    });
    ui.deliver(envelope(1, 1, history)).unwrap();
    assert_eq!(ui.view().screen, Screen::History);
    assert_eq!(ui.view().proposed, Some("Original"));
    ui.restore_selected_history().unwrap();
    assert_eq!(ui.view().contents, Some("Original"));
    assert_eq!(ui.view().status, Status::Restored { revision: 3 });
    ui.deliver(envelope(2, 1, key(PhysicalKey::Escape)))
        .unwrap();
    assert_eq!(ui.view().screen, Screen::Material);
    assert_eq!(ui.view().status, Status::Restored { revision: 3 });
    assert_eq!(
        Frame::new(ui.view()).status_text(),
        UI.fs_restored_revision()
    );
    assert_eq!(requests(), 0);
    ui.deliver(envelope(3, 1, key(PhysicalKey::F5))).unwrap();
    assert_eq!(requests(), 1);
    assert_eq!(ui.view().status, Status::Ready);

    // Check the amounts against a fresh service reading the restored disk.
    let (mut draft, mut original, mut staging) = ([0; 1024], [0; 1024], [0; 1024]);
    let mut session = nieuw_os_document_session::volume::DocumentSession::new(
        volume(&replacement(&host)),
        EditMode::ReadWrite,
        Buffers {
            draft: &mut draft,
            original: &mut original,
            staging: &mut staging,
        },
    )
    .unwrap();
    let space = session.personal_space().unwrap();
    assert_eq!(
        Frame::new(ui.view()).displayed_status_text(),
        format!(
            "{} {} KiB · {} {} KiB",
            UI.space_used(),
            space.used_bytes / 1024,
            UI.quota_left(),
            (space.capacity_bytes - space.used_bytes) / 1024
        )
    );
}
scenario!(
    f5_replaces_the_restore_confirmation_with_current_usage,
    f5_replaces_the_restore_confirmation_with_current_usage_impl
);

fn creation_checks_personal_space_before_opening_a_draft_impl() {
    let host = Host::new();
    for object in 0..5 {
        host.borrow_mut().seed(object, &vec![b'a'; 8 * 4096]);
    }
    let (mut d, mut o, mut s) = ([0; 1024], [0; 1024], [0; 1024]);
    let mut ui = controller(
        &host,
        EditMode::ReadWrite,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    let before = ui.view().screen;
    host.borrow_mut()
        .refuse
        .push((wire::SPACE, 0, volume_core::Status::Busy));
    assert_eq!(
        ui.create(),
        Err(Error::Storage(StorageError::Service(
            volume_core::Status::Busy
        )))
    );
    assert_eq!(ui.view().screen, before);
    host.borrow_mut().refuse.clear();
    assert_eq!(ui.create(), Err(Error::NoFreeObject));
    assert_eq!(ui.view().screen, before);
    assert_eq!(ui.view().status, Status::Failed(Error::NoFreeObject));
    assert!(!ui.view().document_dirty);
    assert!(!host
        .borrow()
        .requests
        .iter()
        .any(|r| r.operation == wire::BEGIN));
}
scenario!(
    creation_checks_personal_space_before_opening_a_draft,
    creation_checks_personal_space_before_opening_a_draft_impl
);
