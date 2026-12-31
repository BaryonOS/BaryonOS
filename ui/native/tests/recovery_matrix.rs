//! U05-R1: Materiaal save-recovery matrix (UX-SR06/07/08/11), host level only.
//!
//! Drives the real controller and the v7 volume service through the shared
//! `common` harness, without editing it. It covers only the failure classes that
//! `interaction.rs` does not already assert:
//!
//! - `Service(Quota)`: domain 0 is pre-filled to its 40-chunk quota, so BEGIN of
//!   the next revision is refused.
//! - `Service(Full)`: domain 1 (through a local domain-1 transport over the
//!   public `Host::service`/`Host::disk`) and domain 0 together leave 7 of 64
//!   chunks free while the draft needs 8.
//! - `Protocol` at BEGIN: `Host::wrong_reply` spoils the tag of the reply.
//! - `Protocol` at COMMIT: the same fault in the COMMIT reply; the session
//!   must report `Uncertain`, never Saved, and offer no retry.
//! - `Interrupted`: the request endpoint is revoked, so the BEGIN send fails in
//!   the transport (not a service deny).
//! - `Denied` (U03-T3 part 2, host level): the service is recovered read-only
//!   from the same disk, so BEGIN is refused with `Service(Access)`; the status
//!   shows the deny copy and every disk sector is byte-identical afterwards.
//!   Native refusal on the read-only window-session profile is a separate gate.
//!
//! Per row, at 100 % and 200 %: draft bytes, caret and selection anchor are
//! unchanged; exactly one semantic node is focused and it is enabled; the Status
//! node text equals `status_label(view.status)` (the painted string is not
//! compared; the painter calls `status_label` separately) and its word-wrapped
//! lines fit the status rectangle; nothing shows Saved without a COMMIT ACK; no request is
//! replayed. Focus is checked through semantic nodes, never by control index.
//!
//! Dropped: none of the requested rows. The status line is word-wrapped
//! (`Painter::wrapped`), not elided, so "fits its elision width" is checked as
//! "all wrapped lines fit inside `Layout::status`" with the renderer's font.
//! The matrix uses 800x600 @ 100 % and 1600x900 @ 200 % (both 800-wide logical
//! layouts with two status lines). Deny has its own copy (UX-SR07, U03-T3
//! part 2). The compact 640x480 @
//! 200 % status uses one-line compact copy (ADR-U-OWNER-20261127, SR11).
mod common;
use common::*;
use nieuw_os_document_session::{
    volume::{Buffers, Error as StorageError},
    EditMode,
};
use nieuw_os_graphics::text::labels::UI;
use nieuw_os_graphics::{Font, Size, Weight};
use nieuw_os_input_core::Event;
use nieuw_os_materiaal::{
    controller::{Controller, Error, Focus, InputEnvelope, Screen, Status},
    design,
    render::{
        compact_status_label, status_label, Frame, Layout, Role, SemanticId, SemanticNode,
        MAX_SEMANTIC_NODES,
    },
    Scale, Viewport,
};
use std::{cell::RefCell, rc::Rc};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};
use volume_core::{
    client::{Client, Transport as CoreTransport},
    service::Service,
    table::Table,
    wire, Disk, Status as VolumeStatus, CHUNK, MAX_LENGTH, SECTOR, VOLUME_SECTORS,
};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Fault {
    Quota,
    Full,
    ProtocolAtBegin,
    ProtocolAtCommit,
    Interrupted,
    Denied,
}

/// Domain-1 writer over the shared service, mirroring the private domain-0
/// `Direct` in `common` so another app can consume volume capacity.
struct OtherDomain<'a, D>(&'a mut Service, &'a mut D);
impl<D: volume_core::Disk> CoreTransport for OtherDomain<'_, D> {
    fn call(&mut self, request: &[u8; wire::SIZE]) -> Result<[u8; wire::SIZE], VolumeStatus> {
        Ok(self.0.handle(1, request, self.1))
    }
}

fn shift_left() -> Event {
    Event::Key(KeyboardEvent {
        key: PhysicalKey::Left,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers {
            left_shift: true,
            ..KeyboardModifiers::default()
        },
    })
}

fn commits(host: &std::rc::Rc<std::cell::RefCell<Host>>) -> usize {
    host.borrow()
        .requests
        .iter()
        .filter(|request| request.operation == wire::COMMIT)
        .count()
}

/// Lines `Painter::wrapped` draws for `label` within `width` logical pixels.
fn wrapped_lines(label: &str, width: u32, scale: Scale) -> u32 {
    let font = Font::new(Size::Body, Weight::Regular, scale == Scale::Percent200);
    let measure = |s: &str| font.measure(s).div_ceil(scale.factor());
    let (mut rest, mut lines) = (label, 0);
    while !rest.is_empty() {
        let mut take = rest.len();
        let mut space = None;
        for (index, ch) in rest.char_indices() {
            if ch.is_whitespace() {
                space = Some(index);
            }
            if measure(&rest[..index + ch.len_utf8()]) > width {
                take = space.filter(|i| *i > 0).unwrap_or(index.max(ch.len_utf8()));
                break;
            }
        }
        assert!(
            measure(rest[..take].trim_end()) <= width,
            "unbreakable status word overflows: {label:?}"
        );
        rest = rest[take..].trim_start_matches(char::is_whitespace);
        lines += 1;
    }
    lines
}

fn expected_status(fault: Fault, status: Status) -> bool {
    match fault {
        Fault::Quota => {
            status == Status::Failed(Error::Storage(StorageError::Service(VolumeStatus::Quota)))
        }
        Fault::Full => {
            status == Status::Failed(Error::Storage(StorageError::Service(VolumeStatus::Full)))
        }
        Fault::ProtocolAtBegin => matches!(
            status,
            Status::Failed(Error::Storage(StorageError::Protocol { .. }))
        ),
        Fault::ProtocolAtCommit => {
            status == Status::Failed(Error::Storage(StorageError::Uncertain))
        }
        Fault::Denied => {
            status == Status::Failed(Error::Storage(StorageError::Service(VolumeStatus::Access)))
        }
        Fault::Interrupted => matches!(
            status,
            Status::Failed(Error::Storage(StorageError::Interrupted { .. }))
        ),
    }
}

fn recovery_row(fault: Fault) {
    let host = Host::new();
    host.borrow_mut().seed(0, b"Original");
    match fault {
        // 16 + 16 + 7 + 1 (object 0) = 40 chunks: the quota is exactly used.
        Fault::Quota => {
            let mut h = host.borrow_mut();
            h.seed(1, &vec![b'q'; MAX_LENGTH]);
            h.seed(2, &vec![b'q'; MAX_LENGTH]);
            h.seed(3, &vec![b'q'; 7 * CHUNK]);
        }
        // Domain 1 uses 40, domain 0 uses 17: 7 chunks free, 8 needed below.
        Fault::Full => {
            let mut h = host.borrow_mut();
            h.seed(1, &vec![b'f'; MAX_LENGTH]);
            let h = &mut *h;
            let mut other = Client::new(OtherDomain(&mut h.service, &mut h.disk), EPOCH, 500_000);
            for (object, length) in [(8, MAX_LENGTH), (9, MAX_LENGTH), (10, 8 * CHUNK)] {
                let bytes = vec![b'o'; length];
                other
                    .write(object, 0, b"Other", length, |offset, out| {
                        out.copy_from_slice(&bytes[offset..offset + out.len()])
                    })
                    .unwrap();
            }
        }
        // Same disk, read-only service: reads still work, mutations get Access.
        Fault::Denied => {
            let h = &mut *host.borrow_mut();
            h.service = Service::recover(EPOCH, true, &mut h.disk).unwrap();
        }
        _ => {}
    }
    // Only the Denied row compares the disk, so only it pays for the snapshot.
    let before = (fault == Fault::Denied).then(|| sectors(&mut host.borrow_mut().disk));
    let (mut d, mut o, mut s) = (
        vec![0; MAX_LENGTH],
        vec![0; MAX_LENGTH],
        vec![0; MAX_LENGTH],
    );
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
    let prefix = if fault == Fault::Full {
        "a".repeat(7 * CHUNK + 100)
    } else {
        "Mine ".to_owned()
    };
    ui.insert(&prefix).unwrap();
    for sequence in 1..=2 {
        ui.deliver(InputEnvelope {
            epoch: INPUT_EPOCH,
            sequence,
            generation: 1,
            event: shift_left(),
        })
        .unwrap();
    }
    let draft = ui.view().contents.unwrap().to_owned();
    let (caret, anchor) = (ui.view().caret, ui.view().anchor);
    assert_eq!(draft, format!("{prefix}Original"));
    assert_eq!((caret + 2, anchor), (prefix.len(), prefix.len()));

    match fault {
        Fault::ProtocolAtBegin => host.borrow_mut().wrong_reply = true,
        Fault::Interrupted => {
            let root = host.borrow().request_root;
            host.borrow_mut().engine.revoke(2, root).unwrap();
        }
        _ => {}
    }
    let result = ui.save().and_then(|()| {
        loop {
            if fault == Fault::ProtocolAtCommit && commits(&host) == 0 {
                // The next exchange after the last APPEND is COMMIT.
                let appended = host
                    .borrow()
                    .requests
                    .iter()
                    .filter(|r| r.operation == wire::APPEND)
                    .count();
                if appended > 0 {
                    host.borrow_mut().wrong_reply = true;
                }
            }
            if ui.advance_save()? {
                return Ok(());
            }
        }
    });
    assert!(result.is_err(), "{fault:?} must not complete a save");
    let status = ui.view().status;
    assert!(expected_status(fault, status), "{fault:?} -> {status:?}");
    let requests = host.borrow().requests.len();
    let saved = status_label(Status::Saved { revision: 2 });

    for (width, height, scale) in [
        (800, 600, Scale::Percent100),
        (1600, 900, Scale::Percent200),
    ] {
        ui.resize(Viewport::new(width, height, scale, 1).unwrap())
            .unwrap();
        let view = ui.view();
        assert_eq!(view.contents, Some(draft.as_str()), "{fault:?} {scale:?}");
        assert_eq!(
            (view.caret, view.anchor),
            (caret, anchor),
            "{fault:?} {scale:?}"
        );
        assert!(ui.document().is_dirty() && !ui.document().is_saving());
        assert_eq!(view.status, status, "{fault:?} {scale:?}: status changed");

        let frame = Frame::new(ui.view());
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = frame.semantics(&mut nodes).unwrap();
        let nodes = &nodes[..count];
        let focused: Vec<_> = nodes.iter().filter(|node| node.focused).collect();
        assert_eq!(focused.len(), 1, "{fault:?} {scale:?}: {focused:?}");
        assert!(
            focused[0].enabled,
            "{fault:?} {scale:?}: focus on disabled {focused:?}"
        );
        let save = nodes.iter().find(|n| n.id == SemanticId::Save).unwrap();
        assert_eq!(save.enabled, ui.view().can_save);
        assert_eq!(save.actions.activate, ui.view().can_save);

        let status_node = nodes.iter().find(|n| n.id == SemanticId::Status).unwrap();
        assert_eq!(status_node.role, Role::Status);
        assert!(!status_node.label.is_empty());
        assert_eq!(status_node.label, status_label(ui.view().status));
        assert_ne!(status_node.label, saved);
        assert!(nodes
            .iter()
            .all(|n| n.label != saved && n.value != Some(saved)));

        let layout = frame.layout();
        let status_width = ui.view().viewport.logical_width() - 2 * design::PAD;
        let lines = wrapped_lines(status_node.label, status_width, scale);
        assert!(
            lines * design::LINE_HEIGHT <= layout.status.height,
            "{fault:?} {scale:?}: {lines} status lines exceed {}",
            layout.status.height
        );
        assert_eq!(status_node.bounds, layout.status.physical(scale));

        if fault == Fault::ProtocolAtCommit {
            assert!(ui.document().is_uncertain() && !ui.view().can_save);
            assert!(nodes
                .iter()
                .all(|n| !n.label.contains("Opnieuw") && !n.label.contains("Retry")));
            assert!(!save.enabled && !save.focused);
        }
        if matches!(fault, Fault::ProtocolAtBegin | Fault::Interrupted) {
            assert!(ui.document().is_closed() && !ui.view().can_save);
        }
        assert_eq!(host.borrow().requests.len(), requests, "no replay");
    }
    if fault == Fault::ProtocolAtCommit {
        assert_eq!(ui.save(), Err(Error::Storage(StorageError::Uncertain)));
        assert_eq!(host.borrow().requests.len(), requests);
    }

    let mut h = host.borrow_mut();
    h.wrong_reply = false;
    if fault == Fault::ProtocolAtCommit {
        // The service applied COMMIT, but its reply was not authenticated:
        // the UI correctly reports Uncertain rather than Saved.
        assert_eq!(h.recover().entries[0].revision, 2);
    } else {
        assert_eq!(h.recover().entries[0].revision, 1);
        assert_eq!(h.bytes(0), b"Original");
        assert!(!h.requests.iter().any(|r| r.operation == wire::COMMIT));
    }
    if fault == Fault::Denied {
        // The refusal happens at the service: BEGIN was sent and answered.
        assert!(h.requests.iter().any(|r| r.operation == wire::BEGIN));
        assert!(
            Some(sectors(&mut h.disk)) == before,
            "a denied save changed the disk"
        );
    }
}

/// Every sector of the test disk, read through the `Disk` trait.
fn sectors(disk: &mut impl Disk) -> Vec<[u8; SECTOR]> {
    (0..VOLUME_SECTORS)
        .map(|sector| {
            let mut out = [0; SECTOR];
            disk.read(sector, &mut out).unwrap();
            out
        })
        .collect()
}

fn run_scenario(test: fn()) {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(test)
        .unwrap()
        .join()
        .unwrap();
}

macro_rules! scenario {
    ($name:ident, $fault:expr) => {
        #[test]
        fn $name() {
            run_scenario(|| recovery_row($fault));
        }
    };
}
scenario!(quota_keeps_draft_focus_and_truthful_status, Fault::Quota);
scenario!(full_keeps_draft_focus_and_truthful_status, Fault::Full);
scenario!(
    protocol_at_begin_closes_without_saved,
    Fault::ProtocolAtBegin
);
scenario!(
    protocol_at_commit_is_uncertain_without_retry,
    Fault::ProtocolAtCommit
);
scenario!(interrupted_send_closes_without_saved, Fault::Interrupted);
scenario!(denied_save_keeps_draft_disk_and_shows_deny, Fault::Denied);

#[test]
fn editing_after_foreign_disk_refusal_keeps_the_reason_and_draft() {
    run_scenario(edit_after_refusal);
}

fn edit_after_refusal() {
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
    ui.create().unwrap();
    ui.insert("a").unwrap();
    assert_eq!(ui.view().status, Status::Dirty);
    let before = {
        let mut h = host.borrow_mut();
        h.service.refuse(VolumeStatus::Foreign);
        sectors(&mut h.disk)
    };
    let refused = Error::Storage(StorageError::Service(VolumeStatus::Foreign));
    assert_eq!(ui.save(), Err(refused));
    ui.insert("b").unwrap();
    assert_eq!(ui.view().contents, Some("ab"));
    assert_eq!(ui.view().status, Status::Failed(refused));
    // Contiguous typing is one undo run. The new document is still unsaved.
    ui.undo().unwrap();
    assert_eq!(ui.view().contents, Some(""));
    assert_eq!(ui.view().status, Status::Failed(refused));
    // The list says so too: it is never an empty one.
    assert_eq!(ui.refresh(), Err(refused));
    assert!(!ui.view().list_loaded);
    assert_eq!(sectors(&mut host.borrow_mut().disk), before);
}

#[test]
fn an_unusable_disk_is_named_and_offers_nothing_that_writes() {
    run_scenario(|| {
        for reason in [
            VolumeStatus::Foreign,
            VolumeStatus::Newer,
            VolumeStatus::NoDevice,
            VolumeStatus::Io,
            VolumeStatus::Corrupt,
            VolumeStatus::RemountRefused,
            VolumeStatus::Quarantined,
        ] {
            unusable_disk(reason);
        }
    });
}

fn unusable_disk(reason: VolumeStatus) {
    let host = Host::new();
    host.borrow_mut().refuse_all = Some(reason);
    let before = sectors(&mut host.borrow_mut().disk);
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
    let refused = Error::Storage(StorageError::Service(reason));
    assert_eq!(ui.refresh(), Err(refused));
    assert_eq!(ui.view().focus, Focus::Refresh);
    let check = |ui: &Controller<'_, Port>, step: &str| {
        let view = ui.view();
        assert_eq!(view.status, Status::Failed(refused), "{step}");
        assert_eq!(view.screen, Screen::Material, "{step}");
        // Never "No documents yet" or New.
        assert!(!view.list_loaded && !view.editable, "{step}");
    };
    check(&ui, "start");
    let mut sequence = 0;
    let mut press = |ui: &mut Controller<'_, Port>, key| {
        sequence += 1;
        let _ = ui.deliver(InputEnvelope {
            epoch: INPUT_EPOCH,
            sequence,
            generation: 1,
            event: Event::Key(KeyboardEvent {
                key,
                action: KeyAction::Press,
                modifiers: KeyboardModifiers::default(),
            }),
        });
    };
    // Every control in turn, by keyboard, more than once round.
    for step in 0..16 {
        press(&mut ui, PhysicalKey::Tab);
        let focus = ui.view().focus;
        assert_ne!(focus, Focus::New);
        press(&mut ui, PhysicalKey::Enter);
        check(&ui, &format!("{step} {focus:?}"));
    }
    let _ = ui.set_search_query("a");
    check(&ui, "search");
    assert!(ui.create().is_err());
    check(&ui, "create");
    host.borrow_mut().refuse_all = None;
    if matches!(
        reason,
        VolumeStatus::Foreign | VolumeStatus::Newer | VolumeStatus::Io
    ) {
        assert_eq!(ui.refresh(), Ok(()), "{reason:?}");
        assert!(ui.view().list_loaded && ui.view().editable);
        assert_eq!(ui.view().status, Status::Ready);
    } else {
        // The session ended with that answer.
        assert!(ui.refresh().is_err());
        check(&ui, "refresh");
    }
    let mut h = host.borrow_mut();
    assert!(h.requests.iter().all(|r| matches!(
        r.operation,
        wire::LIST
            | wire::SEARCH
            | wire::COLLECTION_STAT
            | wire::STAT
            | wire::DOMAIN_STAT
            | wire::SPACE
    )));
    assert_eq!(sectors(&mut h.disk), before);
}

/// Runs `check` in a window with one stored document.
fn with_window(mode: EditMode, check: fn(&Rc<RefCell<Host>>, &mut Controller<'_, Port>)) {
    let host = Host::new();
    host.borrow_mut().seed(0, b"Original");
    let (mut d, mut o, mut s) = ([0; 1024], [0; 1024], [0; 1024]);
    let buffers = Buffers {
        draft: &mut d,
        original: &mut o,
        staging: &mut s,
    };
    check(&host, &mut controller(&host, mode, buffers));
}
fn activate(ui: &mut Controller<'_, Port>, id: SemanticId) -> Result<(), Error> {
    ui.activate_semantic(id, ui.view().generation)
}
fn refuse(host: &Rc<RefCell<Host>>, reason: VolumeStatus) -> Status {
    host.borrow_mut().refuse_all = Some(reason);
    Status::Failed(Error::Storage(StorageError::Service(reason)))
}
fn tab(ui: &mut Controller<'_, Port>, epoch: u64, sequence: u64) -> Focus {
    key(ui, epoch, sequence, PhysicalKey::Tab)
}
fn key(ui: &mut Controller<'_, Port>, epoch: u64, sequence: u64, key: PhysicalKey) -> Focus {
    ui.deliver(InputEnvelope {
        epoch,
        sequence,
        generation: 1,
        event: Event::Key(KeyboardEvent {
            key,
            action: KeyAction::Press,
            modifiers: KeyboardModifiers::default(),
        }),
    })
    .unwrap();
    ui.view().focus
}

#[test]
fn the_reason_of_an_unusable_disk_is_always_the_last_one() {
    run_scenario(|| {
        with_window(EditMode::ReadWrite, |host, ui| {
            // A document that was open does not come back over the reason.
            ui.open(0).unwrap();
            ui.request_back().unwrap();
            let read = refuse(host, VolumeStatus::Io);
            assert!(ui.refresh().is_err());
            // A new connection of the input keeps it.
            ui.rebind_input(99).unwrap();
            tab(ui, 99, 1);
            assert_eq!(ui.view().status, read);
            let gone = refuse(host, VolumeStatus::NoDevice);
            assert!(ui.refresh().is_err());
            let _ = ui.set_search_query("a");
            assert_eq!(ui.view().status, gone);
        })
    });
}

#[test]
fn rows_of_a_refused_list_cannot_be_reached() {
    run_scenario(|| {
        with_window(EditMode::ReadWrite, |host, ui| {
            ui.refresh().unwrap();
            assert!((1..12).any(|n| matches!(tab(ui, INPUT_EPOCH, n), Focus::Object(_))));
            refuse(host, VolumeStatus::Io);
            assert!(ui.refresh().is_err());
            assert!((12..30).all(|n| !matches!(tab(ui, INPUT_EPOCH, n), Focus::Object(_))));
            // Also when the disk answers again: nobody saw which row this is.
            host.borrow_mut().refuse_all = None;
            assert!(ui.view().objects.is_empty());
            assert!(activate(ui, SemanticId::Object(0)).is_err());
            assert!((30..40).any(|n| tab(ui, INPUT_EPOCH, n) == Focus::Search));
            key(ui, INPUT_EPOCH, 40, PhysicalKey::Enter);
            assert_eq!(ui.view().screen, Screen::Material);
            assert!(ui.document().draft().is_none());
        })
    });
}

#[test]
fn a_window_that_may_only_read_also_forgets_the_reason() {
    run_scenario(|| {
        with_window(EditMode::ReadOnly, |host, ui| {
            let foreign = refuse(host, VolumeStatus::Foreign);
            assert!(ui.refresh().is_err());
            assert_eq!(ui.view().status, foreign);
            host.borrow_mut().refuse_all = None;
            ui.refresh().unwrap();
            assert_eq!(ui.view().status, Status::ReadOnly);
            assert!(!ui.view().editable);
            // As long as it holds, it is not forgotten.
            let foreign = refuse(host, VolumeStatus::Foreign);
            assert!(ui.refresh().is_err());
            ui.rebind_input(99).unwrap();
            tab(ui, 99, 1);
            assert_eq!(ui.view().status, foreign);
            let gone = refuse(host, VolumeStatus::NoDevice);
            for _ in 0..2 {
                assert!(ui.refresh().is_err());
                assert_eq!(ui.view().status, gone);
            }
        })
    });
}

#[test]
fn an_error_of_one_file_ends_with_a_good_list() {
    run_scenario(|| {
        with_window(EditMode::ReadWrite, |host, ui| {
            ui.refresh().unwrap();
            let read = refuse(host, VolumeStatus::Io);
            assert!(ui.open(0).is_err());
            assert_eq!(ui.view().status, read);
            host.borrow_mut().refuse_all = None;
            ui.refresh().unwrap();
            assert_eq!(ui.view().status, Status::Ready);
        })
    });
}

#[test]
fn a_service_that_never_answers_offers_nothing_that_writes() {
    run_scenario(|| {
        with_window(EditMode::ReadWrite, |host, ui| {
            let root = host.borrow().request_root;
            host.borrow_mut().engine.revoke(2, root).unwrap();
            for _ in 0..2 {
                assert!(ui.refresh().is_err());
                let view = ui.view();
                assert!(!view.editable && !view.list_loaded);
                assert_ne!(view.focus, Focus::New);
                assert_eq!(
                    view.status,
                    Status::Failed(Error::Storage(StorageError::Closed))
                );
            }
        })
    });
}

#[test]
fn nobody_is_told_to_restart_while_text_is_not_saved() {
    run_scenario(|| {
        with_window(EditMode::ReadWrite, |host, ui| {
            ui.open(0).unwrap();
            ui.insert("New ").unwrap();
            refuse(host, VolumeStatus::Quarantined);
            assert!(ui.save().and_then(|()| ui.advance_save()).is_err());
            assert_eq!(ui.view().contents, Some("New Original"));
            let told = status_label(ui.view().status);
            assert_ne!(
                told,
                failed(StorageError::Service(VolumeStatus::Quarantined))
            );
            assert_eq!(told, failed(StorageError::Closed));
            // Once the text is given up, a restart is the way on.
            assert!(ui.save().is_err());
            assert_eq!(status_label(ui.view().status), told);
            ui.request_back().unwrap();
            let _ = activate(ui, SemanticId::Discard);
            for _ in 0..2 {
                let _ = ui.refresh();
                assert_eq!(ui.view().screen, Screen::Material);
                assert!(!ui.view().editable && ui.view().focus != Focus::New);
                assert_eq!(
                    status_label(ui.view().status),
                    failed(StorageError::Service(VolumeStatus::Quarantined))
                );
            }
        })
    });
}

#[test]
fn a_service_that_stops_later_offers_nothing_that_writes() {
    run_scenario(|| with_window(EditMode::ReadWrite, stops));
    run_scenario(|| with_window(EditMode::ReadWrite, stops_after_open));
}
fn stops_after_open(host: &Rc<RefCell<Host>>, ui: &mut Controller<'_, Port>) {
    ui.open(0).unwrap();
    ui.request_back().unwrap();
    stops(host, ui);
}
fn stops(host: &Rc<RefCell<Host>>, ui: &mut Controller<'_, Port>) {
    ui.refresh().unwrap();
    let root = host.borrow().request_root;
    host.borrow_mut().engine.revoke(2, root).unwrap();
    for _ in 0..2 {
        assert!(ui.refresh().is_err());
        assert!(!ui.view().editable && ui.view().focus != Focus::New);
        assert_eq!(
            ui.view().status,
            Status::Failed(Error::Storage(StorageError::Closed))
        );
    }
}

fn failed(error: StorageError) -> &'static str {
    status_label(Status::Failed(Error::Storage(error)))
}

#[test]
fn sr07_full_and_quota_have_distinct_copy() {
    let full = failed(StorageError::Service(VolumeStatus::Full));
    let quota = failed(StorageError::Service(VolumeStatus::Quota));
    assert_ne!(full, UI.fs_failed(), "Full shows generic copy");
    assert_ne!(quota, UI.fs_failed(), "Quota shows generic copy");
    assert_ne!(full, quota, "Full and Quota are indistinguishable");
}

#[test]
fn sr07_known_io_error_has_specific_copy() {
    let io = failed(StorageError::Service(VolumeStatus::Io));
    assert_ne!(io, UI.fs_failed(), "known I/O shows generic copy");
    assert_ne!(io, failed(StorageError::Service(VolumeStatus::Full)));
}

#[test]
fn sr07_deny_has_specific_copy() {
    let deny = failed(StorageError::Service(VolumeStatus::Access));
    assert_ne!(deny, UI.fs_failed(), "deny shows generic copy");
    assert_ne!(deny, failed(StorageError::Service(VolumeStatus::Io)));
    assert_ne!(
        deny,
        failed(StorageError::ReadOnly),
        "deny is not the read-only mode"
    );
    // Access also answers READ, so the copy must not claim a save was attempted.
    assert!(
        !deny.contains("opslaan")
            && !deny.contains("opgeslagen")
            && !deny.to_ascii_lowercase().contains("save"),
        "{deny:?}"
    );
}

/// ADR-U-OWNER-20261127: where the one-line compact status rect cannot grow
/// (logical height 240), the matrix failures use compact copy that fits it.
/// The frame-level sweep over every status and screen is
/// `render_regressions::sr11_every_status_fits_on_every_compact_screen`.
#[test]
fn sr11_compact_200_percent_failure_status_is_not_clipped() {
    let viewport = Viewport::new(640, 480, Scale::Percent200, 1).unwrap();
    let status = Layout::new(viewport).status;
    let width = viewport.logical_width() - 2 * design::PAD;
    for error in [
        StorageError::Service(VolumeStatus::Access),
        StorageError::Service(VolumeStatus::Foreign),
        StorageError::Uncertain,
        StorageError::Conflict,
        StorageError::Service(VolumeStatus::Full),
        StorageError::Service(VolumeStatus::Quota),
        StorageError::Closed,
    ] {
        let label = compact_status_label(Status::Failed(Error::Storage(error)));
        let lines = wrapped_lines(label, width, Scale::Percent200);
        assert!(
            lines * design::LINE_HEIGHT <= status.height,
            "{label:?}: {lines} lines in a {} px status rect",
            status.height
        );
    }
}

#[test]
fn a_new_storage_service_ends_the_failure_and_keeps_the_text() {
    fn saved(host: &Rc<RefCell<Host>>, ui: &mut Controller<'_, Port>, commit: bool) {
        ui.refresh().unwrap();
        ui.open(0).unwrap();
        ui.insert("New ").unwrap();
        // The service ends before the save, or with the answer to it.
        host.borrow_mut().drop_commit = commit;
        host.borrow_mut().refuse_all = (!commit).then_some(VolumeStatus::NoDevice);
        assert!(ui.save().is_err() || (0..100).any(|_| ui.advance_save().is_err()));
        assert!(ui.document().is_closed() && matches!(ui.view().status, Status::Failed(_)));
        assert_eq!(ui.document().is_uncertain(), commit);

        let next = common::replacement(host);
        ui.replace_volume(common::volume(&next)).unwrap();
        assert_eq!(ui.view().contents, Some("New Original"));
        assert_eq!(ui.document().is_dirty(), !commit);
        assert_eq!(
            ui.view().status,
            if commit {
                Status::Opened
            } else {
                Status::Dirty
            }
        );
        if !commit {
            ui.save().unwrap();
            while ui.document().is_saving() {
                ui.advance_save().unwrap();
            }
        }
        assert_eq!(next.borrow_mut().bytes(0), b"New Original");
        assert_eq!(next.borrow_mut().recover().entries[0].revision, 2);
    }
    run_scenario(|| with_window(EditMode::ReadWrite, |host, ui| saved(host, ui, false)));
    run_scenario(|| with_window(EditMode::ReadWrite, |host, ui| saved(host, ui, true)));
}

#[test]
fn a_new_storage_service_brings_the_list_back() {
    run_scenario(|| {
        with_window(EditMode::ReadWrite, |host, ui| {
            host.borrow_mut().refuse_all = Some(VolumeStatus::NoDevice);
            assert!(ui.refresh().is_err() && !ui.view().list_loaded);
            let next = common::replacement(host);
            ui.replace_volume(common::volume(&next)).unwrap();
            assert!(ui.view().list_loaded);
            assert_eq!(ui.view().status, Status::Ready);
        })
    });
}

/// #1862: the files stay usable, and the status line says what may be missing.
#[test]
fn a_change_lost_to_disk_damage_is_named_and_the_files_stay_usable() {
    run_scenario(|| {
        for (damaged, denied, mode) in [
            (true, false, EditMode::ReadWrite),
            (false, false, EditMode::ReadWrite),
            (true, true, EditMode::ReadWrite),
            (true, false, EditMode::ReadOnly),
        ] {
            let host = Host::new();
            {
                let mut host = host.borrow_mut();
                let host = &mut *host;
                host.seed(0, b"first");
                host.seed(0, b"second");
                if damaged {
                    // Generation 2 lies in the first copy.
                    host.disk.write(1, &[7; SECTOR]).unwrap();
                }
                host.service = Service::new(EPOCH, Table::EMPTY, false);
                host.service.mount(&mut host.disk).unwrap();
                host.deny_domain_stat = denied;
            }
            let (mut d, mut o, mut s) = ([0; 1024], [0; 1024], [0; 1024]);
            let mut ui = controller(
                &host,
                mode,
                Buffers {
                    draft: &mut d,
                    original: &mut o,
                    staging: &mut s,
                },
            );
            ui.refresh().unwrap();
            let idle = if damaged && !denied {
                Status::ChangeLost
            } else {
                Status::Ready
            };
            let view = ui.view();
            assert_eq!(view.status, idle);
            assert!(view.list_loaded);
            assert_eq!(view.editable, mode == EditMode::ReadWrite);
            // A second look does not ask again and keeps the answer.
            let asked = |host: &Rc<RefCell<Host>>| {
                let host = host.borrow();
                let stats = host.requests.iter();
                stats.filter(|h| h.operation == wire::DOMAIN_STAT).count()
            };
            let before = asked(&host);
            assert_eq!(before, 1);
            ui.refresh().unwrap();
            assert_eq!((ui.view().status, asked(&host)), (idle, before));
            host.borrow_mut().deny_domain_stat = false;
            if mode != EditMode::ReadWrite {
                // After another message the line explains again why nothing can change.
                host.borrow_mut().disk.fail_reads = true;
                let _ = ui.set_search_query("zebra");
                assert_eq!(ui.view().status, Status::SearchNamesOnly);
                host.borrow_mut().disk.fail_reads = false;
                ui.set_search_query("").unwrap();
                assert_eq!(ui.view().status, Status::ReadOnly);
                continue;
            }
            ui.create().unwrap();
            ui.insert("new").unwrap();
            ui.save().unwrap();
            while !ui.advance_save().unwrap() {}
            assert!(matches!(ui.view().status, Status::Saved { .. }));
        }
    });
}
