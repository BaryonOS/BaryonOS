//! Unsaved text on a volume of format 7, with the real service and a disk that loses
//! power at every write and flush. Host evidence only.
use nieuw_os_catalog_client::Transport;
use nieuw_os_document_session::{
    volume::{Buffers, DocumentSession, Error, ListFilter, SaveProgress, VolumeSession},
    EditMode,
};
use nieuw_os_sdk_runtime::{
    Error as RuntimeError, Handle, Outgoing, ReceiveEndpoint, Received, SendEndpoint,
};
use std::{cell::RefCell, rc::Rc};
use volume_core::{
    service::{Binding, Service},
    table::Table,
    upload, wire, Disk, Status, KEPT, PER_DOMAIN,
};
#[path = "../../../services/volume/tests/common/sparse.rs"]
mod sparse;
use sparse::{Image, Sparse};

const SECTORS: u64 = 16 * 2048 - 4;
const EPOCH: u64 = 5;
const SERVICE: u64 = 2;
const SIZE: usize = 8192;

struct Host {
    service: Box<Service>,
    disk: Sparse,
    reply: Option<Vec<u8>>,
    operations: Vec<(u16, u64)>,
    lose: Option<u16>,
    /// The drive cannot read this record.
    unread: Option<u64>,
    /// This operation on this record fails.
    fail: Option<(u16, u64)>,
}

impl Host {
    fn on(image: Image) -> Rc<RefCell<Self>> {
        Self::sized(image, SECTORS)
    }
    fn sized(image: Image, sectors: u64) -> Rc<RefCell<Self>> {
        let mut disk = Sparse::of(image);
        let mut service = Box::new(Service::new(EPOCH, Table::EMPTY, false));
        assert_eq!(service.mount_large(&mut disk, sectors, [7; 16]), Ok(false));
        Rc::new(RefCell::new(Self {
            service,
            disk,
            reply: None,
            operations: Vec::new(),
            lose: None,
            unread: None,
            fail: None,
        }))
    }
    fn ask(&mut self, binding: Binding, header: &wire::Header, data: &[u8]) -> wire::Header {
        let body = wire::encode(header, data);
        let reply = self.service.handle_bound(0, binding, &body, &mut self.disk);
        wire::header(&reply)
    }
}

/// The client of `Binding`: Files, or an app that Files opened a document in.
struct Port(Rc<RefCell<Host>>, Binding);
impl Transport for Port {
    fn send(&mut self, _: SendEndpoint, message: &Outgoing) -> Result<(), RuntimeError> {
        let mut host = self.0.borrow_mut();
        let host = &mut *host;
        let message = capability_core::Message::decode(message.as_bytes()).unwrap();
        let body: [u8; wire::SIZE] = message.data[..wire::SIZE].try_into().unwrap();
        let header = wire::header(&body);
        host.operations.push((header.operation, header.object));
        let reply = if host.unread == Some(header.object)
            || host.fail == Some((header.operation, header.object))
        {
            upload::wrap(
                wire::error_reply(&header, EPOCH, Status::Io, 0),
                upload::token(&body),
            )
        } else {
            (host.service).handle_for_bound(0, 1, self.1, &body, &mut host.disk)
        };
        let mut answer = capability_core::Message::new();
        answer.sender_pid = SERVICE;
        answer.tag = upload::TAG;
        answer.len = wire::SIZE as u32;
        answer.data[..wire::SIZE].copy_from_slice(&reply);
        host.reply = (host.lose != Some(header.operation)).then(|| answer.encode().to_vec());
        Ok(())
    }
    fn receive(&mut self, _: ReceiveEndpoint) -> Result<Received, RuntimeError> {
        match self.0.borrow_mut().reply.take() {
            Some(bytes) => Received::from_bytes(bytes.try_into().unwrap(), wire::SIZE as u64),
            None => Err(RuntimeError::Kernel(
                capability_core::Error::Closed.code() as i16
            )),
        }
    }
    fn yield_now(&mut self) -> Result<(), RuntimeError> {
        Ok(())
    }
    fn close(&mut self, _: Handle) -> Result<(), RuntimeError> {
        Ok(())
    }
}

fn older_format() -> Rc<RefCell<Host>> {
    let mut disk = Sparse::default();
    volume_core::table::write_format_marker(&mut disk).unwrap();
    disk.flush().unwrap();
    Rc::new(RefCell::new(Host {
        service: Box::new(Service::new(EPOCH, Table::EMPTY, false)),
        disk,
        reply: None,
        operations: Vec::new(),
        lose: None,
        unread: None,
        fail: None,
    }))
}

type Files = DocumentSession<'static, Port>;

fn link(host: &Rc<RefCell<Host>>, binding: Binding) -> VolumeSession<Port> {
    let handle = |n: u64| Handle::from_raw((1 << 32) | n).unwrap();
    VolumeSession::new(
        Port(Rc::clone(host), binding),
        EPOCH,
        SERVICE,
        0,
        SendEndpoint::from_handle(handle(1)),
        ReceiveEndpoint::from_handle(handle(2)),
        4,
    )
    .unwrap()
}

fn files(host: &Rc<RefCell<Host>>) -> Files {
    session(host, EditMode::ReadWrite, Binding::Full)
}

fn session(host: &Rc<RefCell<Host>>, mode: EditMode, binding: Binding) -> Files {
    with_size(host, mode, binding, SIZE)
}

fn with_size(host: &Rc<RefCell<Host>>, mode: EditMode, binding: Binding, size: usize) -> Files {
    let buffer = || Vec::leak(vec![0; size]);
    let buffers = Buffers {
        draft: buffer(),
        original: buffer(),
        staging: buffer(),
    };
    DocumentSession::new(link(host, binding), mode, buffers).unwrap()
}

fn keep(files: &mut Files) -> Result<(), Error> {
    files.keep().map(|_| ())
}

fn type_over(files: &mut Files, text: &[u8]) {
    files.replace_contents(text).unwrap();
}

/// Document 0 with two earlier versions, stored.
fn three_versions() -> Image {
    let host = Host::on(Image::new());
    let mut files = files(&host);
    files.create(0, b"Letter").unwrap();
    for text in [&b"first"[..], b"second", b"third"] {
        type_over(&mut files, text);
        files.save().unwrap();
    }
    let image = host.borrow().disk.durable.clone();
    image
}

type Versions = Vec<(u64, Vec<u8>)>;

/// The document with its earlier versions, as a new start reads them.
fn versions(image: &Image) -> Versions {
    read_versions(&mut files(&Host::on(image.clone())))
}

fn read_versions(files: &mut Files) -> Versions {
    files.open(0).unwrap();
    let stat = files.metadata().unwrap();
    let mut all = vec![(stat.revision, files.draft().unwrap().contents.to_vec())];
    for (index, old) in stat.history[..stat.history_count].iter().enumerate() {
        let mut out = vec![0; old.length];
        files
            .read_history(stat.revision, index + 1, &mut out)
            .unwrap();
        all.push((old.revision, out));
    }
    all
}

/// The text that a new start offers; `missing` and `changed` say what became of its file.
#[derive(Debug, PartialEq)]
struct Found {
    missing: bool,
    changed: bool,
    text: Vec<u8>,
}

fn found(image: &Image) -> Option<Found> {
    find(&mut files(&Host::on(image.clone())))
}

fn find(files: &mut Files) -> Option<Found> {
    assert_eq!(files.find_kept().unwrap().is_some(), files.kept().is_some());
    let kept = files.kept()?;
    let (missing, changed) = (kept.missing, kept.changed);
    files.restore_kept().unwrap();
    assert!(files.kept().is_none());
    Some(Found {
        missing,
        changed,
        text: files.draft().unwrap().contents.to_vec(),
    })
}

#[test]
fn text_survives_the_end_of_the_app_and_is_restored_or_discarded() {
    let host = Host::on(three_versions());
    let before = versions(&host.borrow().disk.durable);
    {
        let mut files = files(&host);
        files.open(0).unwrap();
        assert_eq!(files.keep(), Ok(false));
        type_over(&mut files, b"fourth, not saved");
        files.rename_draft(b"Longer letter").unwrap();
        keep(&mut files).unwrap();
        // Nothing changed, so nothing is written again.
        let changes = host.borrow().disk.changes;
        keep(&mut files).unwrap();
        assert_eq!(host.borrow().disk.changes, changes);
    }
    let image = host.borrow().disk.durable.clone();
    assert_eq!(versions(&image), before);

    let mut again = files(&Host::on(image.clone()));
    let text = again.find_kept().unwrap().unwrap();
    assert_eq!(&text.name[..text.name_length], b"Longer letter");
    let kept = again.kept().unwrap();
    assert!(!kept.missing && !kept.changed);
    again.restore_kept().unwrap();
    assert!(again.is_dirty());
    assert_eq!(again.draft().unwrap().contents, b"fourth, not saved");
    assert_eq!(again.draft().unwrap().name, b"Longer letter");
    // The restored text stays kept until it is saved.
    assert_eq!(again.find_kept(), Ok(None));
    again.save().unwrap();
    keep(&mut again).unwrap();
    assert_eq!(again.open(0), Ok(()));
    assert_eq!(again.draft().unwrap().contents, b"fourth, not saved");

    let host = Host::on(image);
    let mut again = files(&host);
    assert!(again.find_kept().unwrap().is_some());
    again.discard_kept().unwrap();
    assert_eq!(again.find_kept(), Ok(None));
    let after = host.borrow().disk.durable.clone();
    assert_eq!(versions(&after), before);
    assert_eq!(found(&after), None);
}

#[test]
fn a_new_document_that_was_never_saved_comes_back() {
    let host = Host::on(three_versions());
    let mut first = files(&host);
    first.create(1, b"New").unwrap();
    type_over(&mut first, b"only here");
    keep(&mut first).unwrap();
    let image = host.borrow().disk.durable.clone();
    let host = Host::on(image);
    let mut next = files(&host);
    assert!(next.find_kept().unwrap().is_some());
    assert!(next.kept().unwrap().missing);
    next.restore_kept().unwrap();
    assert!(next.is_dirty() && !next.has_saved_document());
    assert_eq!(next.draft().unwrap().object, 1);
    next.save().unwrap();
    keep(&mut next).unwrap();
    assert_eq!(found(&host.borrow().disk.durable), None);
}

#[test]
fn text_of_a_deleted_document_moves_to_a_free_place_without_a_gap() {
    let host = Host::on(three_versions());
    let mut first = files(&host);
    first.open(0).unwrap();
    type_over(&mut first, b"after all");
    keep(&mut first).unwrap();
    let mut other = files(&host);
    let revision = other.volume_stat(0);
    other.delete_closed(0, revision).unwrap();

    let image = host.borrow().disk.durable.clone();
    let host = Host::on(image);
    let mut next = files(&host);
    assert!(next.find_kept().unwrap().is_some());
    assert!(next.kept().unwrap().missing);
    next.restore_kept().unwrap();
    assert_eq!(next.draft().unwrap().object, 1);
    // Every state on the way still has the text.
    let start = host.borrow().disk.clone();
    let mut cut = 0;
    loop {
        let host = Host::on(start.durable.clone());
        let mut next = files(&host);
        assert!(next.find_kept().unwrap().is_some());
        next.restore_kept().unwrap();
        let base = host.borrow().disk.changes;
        host.borrow_mut().disk.cut = Some(base + cut);
        let done = keep(&mut next).is_ok();
        let image = host.borrow().disk.after(|_| true, None);
        assert_eq!(found(&image).unwrap().text, b"after all");
        if done {
            break;
        }
        cut += 1;
    }
    assert!(cut > 5);
}

/// Power goes at every write and flush of keeping, saving and removing. The document and
/// its earlier versions stay, and the text is the last or the one before it, whole.
#[test]
fn a_power_cut_at_any_moment_leaves_the_document_and_whole_text() {
    let start = three_versions();
    let saved = versions(&start);
    let long: Vec<u8> = (0..6000).map(|n| b'a' + (n % 23) as u8).collect();
    let mut cut = 0;
    let mut seen = [0; 4];
    loop {
        let host = Host::on(start.clone());
        let mut files = files(&host);
        files.open(0).unwrap();
        let base = host.borrow().disk.changes;
        host.borrow_mut().disk.cut = Some(base + cut);
        // 1: first text kept. 2: longer text kept. 3: saved. 4: kept text removed.
        let mut step = 0;
        type_over(&mut files, b"one");
        let mut done = || -> Result<(), Error> {
            keep(&mut files)?;
            step = 1;
            type_over(&mut files, &long);
            keep(&mut files)?;
            step = 2;
            files.save()?;
            step = 3;
            keep(&mut files)?;
            step = 4;
            Ok(())
        };
        let finished = done().is_ok();
        // Every order in which the disk may have kept the last writes.
        let host = host.borrow();
        let pending = host.disk.pending.len();
        let images = [
            host.disk.durable.clone(),
            host.disk.after(|_| true, None),
            host.disk.after(|index| index % 2 == 0, None),
            host.disk.after(|index| index % 2 == 1, None),
            host.disk
                .after(|index| index + 1 < pending, Some((pending.max(1) - 1, 100))),
        ];
        for image in &images {
            let mut start = session(&Host::on(image.clone()), EditMode::ReadWrite, Binding::Full);
            let now = read_versions(&mut start);
            let is_saved = now[0].1 == long;
            if is_saved {
                assert!(step >= 2);
                assert_eq!(now[1..], saved[..2]);
            } else {
                assert!(step < 3);
                assert_eq!(now, saved);
            }
            match find(&mut start) {
                None => assert!(step == 0 || is_saved, "cut {cut} step {step}"),
                Some(kept) if kept.text == b"one" => assert!(step <= 1),
                Some(kept) => assert!(kept.text == long && (1..=2).contains(&step)),
            }
        }
        if finished {
            break;
        }
        seen[step] += 1;
        cut += 1;
    }
    assert!(seen.iter().all(|count| *count > 3), "{seen:?}");
}

#[test]
fn text_is_kept_soon_and_then_at_most_once_in_ten_seconds() {
    let host = Host::on(three_versions());
    let mut first = files(&host);
    first.open(0).unwrap();
    let commits = |host: &Rc<RefCell<Host>>| {
        let all = &host.borrow().operations;
        all.iter()
            .filter(|(operation, object)| *operation == wire::COMMIT && KEPT.contains(object))
            .count()
    };
    let asked = |host: &Rc<RefCell<Host>>| host.borrow().operations.len();
    // Without unsaved text a look asks the volume nothing.
    let before = asked(&host);
    for now in 0..500 {
        first.keep_unsaved(now);
    }
    assert_eq!(asked(&host), before);
    // Someone who types all the time.
    for now in 500..4500 {
        let text = format!("text at {now}");
        type_over(&mut first, text.as_bytes());
        first.keep_unsaved(now);
    }
    assert_eq!(commits(&host), 4);
    // Then the text stays as it is: one write more, and no other request.
    for now in 4500..6000 {
        first.keep_unsaved(now);
    }
    assert_eq!(commits(&host), 5);
    let before = asked(&host);
    for now in 6000..20_000 {
        first.keep_unsaved(now);
    }
    assert_eq!(asked(&host), before);
    assert_eq!(
        found(&host.borrow().disk.durable.clone()).unwrap().text,
        b"text at 4499"
    );
    // Saved: what was kept goes with the next look, although the write waits longer.
    first.save().unwrap();
    first.keep_unsaved(21_000);
    assert_eq!(found(&host.borrow().disk.durable.clone()), None);
    // A disk that refuses is asked as seldom.
    host.borrow_mut().disk.refuse_writes = true;
    type_over(&mut first, b"more");
    let before = asked(&host);
    for now in 21_000..22_050 {
        first.keep_unsaved(now);
    }
    assert!(asked(&host) - before < 10);
}

/// The service counts what it refuses, so Files does not keep asking a read-only volume.
#[test]
fn a_volume_that_refuses_changes_is_asked_once_a_minute() {
    let host = Host::on(three_versions());
    host.borrow_mut().service.start(EPOCH, true);
    let mut first = files(&host);
    first.open(0).unwrap();
    type_over(&mut first, b"text");
    let begun = |host: &Rc<RefCell<Host>>| {
        let all = &host.borrow().operations;
        all.iter()
            .filter(|(operation, _)| *operation == wire::BEGIN)
            .count()
    };
    // The person already saw one refusal.
    assert_eq!(first.save(), Err(Error::Service(Status::Access)));
    for now in 0..6000 {
        first.keep_unsaved(now);
    }
    assert_eq!(begun(&host), 1);
    for now in 6000..13_000 {
        first.keep_unsaved(now);
    }
    assert_eq!(begun(&host), 2);
}

#[test]
fn every_save_goes_before_kept_text() {
    let host = Host::on(three_versions());
    let mut other = files(&host);
    other.create(2, b"Table").unwrap();
    type_over(&mut other, b"cells");
    other.save().unwrap();
    let revision = other.volume_stat(2);
    host.borrow_mut()
        .service
        .grant(0, 2, revision, true)
        .unwrap();

    // An upload of kept text that stopped half way does not hold the save of an app.
    let mut first = files(&host);
    first.open(0).unwrap();
    type_over(&mut first, &[b'z'; 6000]);
    host.borrow_mut().lose = Some(wire::APPEND);
    assert!(first.keep().is_err());
    host.borrow_mut().lose = None;
    assert!(host.borrow().service.session(0).is_some());
    let mut app = session(&host, EditMode::ReadWrite, Binding::Object(0));
    app.open(2).unwrap();
    type_over(&mut app, b"new cells");
    app.begin_save().unwrap();
    // That save goes on, and keeping text neither ends it nor reports success.
    first.replace_volume(link(&host, Binding::Full)).unwrap();
    assert_eq!(first.keep(), Err(Error::Service(Status::Busy)));
    while !matches!(app.save_next().unwrap(), SaveProgress::Saved { .. }) {}
    assert!(!first.is_uncertain() && !first.is_closed());
    assert_eq!(first.keep(), Ok(true));
    assert!(found(&host.borrow().disk.durable.clone()).is_some());
    // The save of the same person, after which nothing is left.
    first.save().unwrap();
    assert_eq!(first.keep(), Ok(false));
    assert_eq!(found(&host.borrow().disk.durable.clone()), None);
}

#[test]
fn nobody_else_finds_kept_text() {
    let host = Host::on(three_versions());
    let mut first = files(&host);
    first.open(0).unwrap();
    type_over(&mut first, b"secret words");
    keep(&mut first).unwrap();
    let mut rows = [volume_core::wire::ListEntry::EMPTY; PER_DOMAIN];
    assert_eq!(first.list(&mut rows), Ok(1));
    let place = KEPT.start;
    let revision = {
        let mut stat = wire::Header::new(wire::STAT, 800, EPOCH, place);
        stat.aux = 0;
        let reply = host.borrow_mut().ask(Binding::Full, &stat, &[]);
        assert_eq!(reply.status, 0);
        reply.revision
    };
    host.borrow_mut()
        .service
        .grant(0, place as usize, revision, false)
        .unwrap_err();
    host.borrow_mut()
        .service
        .grant(0, 0, first.draft().unwrap().loaded_revision, true)
        .unwrap();
    for binding in [Binding::ReadOnly, Binding::Object(0)] {
        for operation in [wire::STAT, wire::READ] {
            let mut ask = wire::Header::new(operation, 801, EPOCH, place);
            if operation == wire::READ {
                (ask.revision, ask.count) = (revision, 5);
            }
            assert_ne!(host.borrow_mut().ask(binding, &ask, &[]).status, 0);
        }
    }
}

/// ADR-VOLUME-PARTITION-20261227, amendments of 30 and 31 December 2026: these numbers are on
/// disks, so they never move, and no document, list or other client may take one.
#[test]
fn numbers_32_to_47_belong_to_kept_text_alone() {
    assert_eq!(KEPT, 32..48);
    let host = Host::on(Image::new());
    let mut run = files(&host);
    // Every document that Files can add. A longer list must pass these numbers over.
    let mut documents = 0;
    while let Some(object) = run.first_free_object().unwrap() {
        assert!(!KEPT.contains(&object), "{object} is for kept text");
        run.create_available(object, b"Letter").unwrap();
        type_over(&mut run, b"stored");
        run.save().unwrap();
        documents += 1;
    }
    assert!(documents >= PER_DOMAIN);
    type_over(&mut run, b"kept");
    keep(&mut run).unwrap();
    let mut rows = [volume_core::wire::ListEntry::EMPTY; PER_DOMAIN];
    for count in [
        run.list(&mut rows).unwrap(),
        run.search_filtered(ListFilter::All, b"Letter", &mut rows)
            .unwrap(),
    ] {
        assert_eq!(count, documents);
        assert!(rows[..count].iter().all(|row| !KEPT.contains(&row.object)));
    }

    // Nobody but Files gets a place, whether it is in use or free.
    let begin = |object| {
        let mut begin = wire::Header::new(wire::BEGIN, 900, EPOCH, object);
        (begin.aux, begin.name_length, begin.length) = (6, 5, 5);
        wire::encode(&begin, b"Other")
    };
    let portal = host.borrow_mut().service.open_create_only(0).unwrap();
    for object in KEPT {
        for (domain, binding) in [
            (0, Binding::ReadOnly),
            (0, Binding::CreateOnly(portal)),
            (0, Binding::Object(0)),
            (0, Binding::Object(1)),
            (1, Binding::Full),
            (2, Binding::Full),
            (3, Binding::Full),
        ] {
            let host = &mut *host.borrow_mut();
            let reply = host
                .service
                .handle_bound(domain, binding, &begin(object), &mut host.disk);
            let status = wire::header(&reply).status;
            assert!(
                status == Status::Access as i32 || status == Status::Range as i32,
                "{object} {domain} {binding:?}: {status}"
            );
        }
    }
    // The same request is a good one from Files.
    let host = &mut *host.borrow_mut();
    let good = begin(KEPT.start);
    let reply = host
        .service
        .handle_bound(0, Binding::Full, &good, &mut host.disk);
    assert_eq!(wire::header(&reply).status, 0);
}

#[test]
fn an_answer_that_never_came_is_no_loss_and_no_wrong_owner() {
    let host = Host::on(three_versions());
    let mut first = files(&host);
    first.open(0).unwrap();
    type_over(&mut first, b"text");
    host.borrow_mut().lose = Some(wire::COMMIT);
    assert!(keep(&mut first).is_err());
    host.borrow_mut().lose = None;
    assert!(first.is_closed() && first.is_dirty());
    assert!(first.keep().is_err());
    first.replace_volume(link(&host, Binding::Full)).unwrap();
    type_over(&mut first, b"text and more");
    keep(&mut first).unwrap();
    assert_eq!(
        found(&host.borrow().disk.durable.clone()).unwrap().text,
        b"text and more"
    );
}

#[test]
fn undecided_text_of_an_earlier_run_is_not_replaced() {
    let host = Host::on(three_versions());
    let mut first = files(&host);
    first.open(0).unwrap();
    type_over(&mut first, b"earlier run");
    keep(&mut first).unwrap();
    let mut next = files(&host);
    next.open(0).unwrap();
    type_over(&mut next, b"later run");
    assert_eq!(keep(&mut next), Err(Error::Conflict));
    assert_eq!(
        found(&host.borrow().disk.durable.clone()).unwrap().text,
        b"earlier run"
    );
}

#[test]
fn a_change_after_the_text_was_kept_is_reported() {
    let host = Host::on(three_versions());
    let mut first = files(&host);
    first.open(0).unwrap();
    type_over(&mut first, b"mine");
    keep(&mut first).unwrap();
    let mut other = files(&host);
    other.open(0).unwrap();
    type_over(&mut other, b"theirs");
    other.save().unwrap();
    let kept = found(&host.borrow().disk.durable.clone()).unwrap();
    assert!(kept.changed && !kept.missing);
    assert_eq!(kept.text, b"mine");
}

#[test]
fn a_volume_without_these_places_or_without_room_only_keeps_nothing() {
    // An older format answers Range.
    let host = older_format();
    let mut first = files(&host);
    assert_eq!(first.find_kept(), Ok(None));
    // The question itself is not one of the refusals that the service counts.
    assert_eq!(host.borrow().service.counters.rejected, 0);
    first.create(0, b"Old").unwrap();
    type_over(&mut first, b"text");
    assert_eq!(first.keep(), Err(Error::Service(Status::Range)));
    first.save().unwrap();

    // A disk that refuses writes leaves the open text and the document alone.
    let host = Host::on(three_versions());
    let mut first = files(&host);
    first.open(0).unwrap();
    type_over(&mut first, b"text");
    host.borrow_mut().disk.refuse_writes = true;
    assert!(keep(&mut first).is_err());
    assert_eq!(first.draft().unwrap().contents, b"text");
    host.borrow_mut().disk.refuse_writes = false;
    if first.is_uncertain() || first.is_closed() {
        panic!("a certain failure must not stop the person from saving");
    }
    first.save().unwrap();
}

#[test]
fn reading_only_keeps_nothing() {
    let host = Host::on(three_versions());
    let mut reader = session(&host, EditMode::ReadOnly, Binding::Full);
    reader.open(0).unwrap();
    assert_eq!(reader.keep(), Err(Error::ReadOnly));
    assert!(host
        .borrow()
        .operations
        .iter()
        .all(|(_, object)| !KEPT.contains(object)));
}

/// A record that cannot be read hides neither its own text nor that of the others.
#[test]
fn an_unreadable_record_hides_no_other_text() {
    let host = Host::on(three_versions());
    let mut first = files(&host);
    first.open(0).unwrap();
    type_over(&mut first, b"for the first");
    keep(&mut first).unwrap();
    let mut second = files(&host);
    second.create(1, b"New").unwrap();
    type_over(&mut second, b"for the second");
    keep(&mut second).unwrap();
    let image = host.borrow().disk.durable.clone();

    // The document: its text is all that is left, and goes to a free place.
    let host = Host::on(image.clone());
    host.borrow_mut().unread = Some(0);
    let mut next = files(&host);
    assert!(next.find_kept().unwrap().is_some());
    assert!(next.kept().unwrap().missing);
    // The kept text: the next one is asked about first, then the error is told.
    host.borrow_mut().unread = Some(KEPT.start);
    assert!(next.find_kept().unwrap().is_some());
    next.discard_kept().unwrap();
    assert_eq!(next.find_kept(), Err(Error::Service(Status::Io)));
    host.borrow_mut().unread = None;
    assert_eq!(find(&mut next).unwrap().text, b"for the first");
}

/// The record is there, but not its text: the question about the other text still comes.
#[test]
fn a_text_that_cannot_be_restored_hides_no_other_text() {
    let host = Host::on(three_versions());
    let mut first = files(&host);
    first.open(0).unwrap();
    type_over(&mut first, b"for the first");
    keep(&mut first).unwrap();
    let mut second = files(&host);
    second.create(1, b"New").unwrap();
    type_over(&mut second, b"for the second");
    keep(&mut second).unwrap();

    host.borrow_mut().fail = Some((wire::READ, KEPT.start));
    let mut next = files(&host);
    assert_eq!(next.find_kept().unwrap().unwrap().length, 13);
    assert_eq!(next.restore_kept(), Err(Error::Service(Status::Io)));
    assert_eq!(next.find_kept().unwrap().unwrap().length, 14);
    next.restore_kept().unwrap();
    assert_eq!(next.draft().unwrap().contents, b"for the second");
    // The first is still there, and is asked about again.
    host.borrow_mut().fail = None;
    let mut last = files(&host);
    assert_eq!(find(&mut last).unwrap().text, b"for the first");
}

/// The text of a document that the person left stays only until its removal succeeds.
#[test]
fn a_removal_that_fails_is_tried_again() {
    for failing in [wire::DELETE, wire::PURGE] {
        let host = Host::on(three_versions());
        let mut run = files(&host);
        run.open(0).unwrap();
        type_over(&mut run, b"given up");
        keep(&mut run).unwrap();
        run.discard_changes().unwrap();
        run.create(1, b"Other").unwrap();
        type_over(&mut run, b"other");
        host.borrow_mut().fail = Some((failing, KEPT.start));
        assert_eq!(run.keep(), Err(Error::Service(Status::Io)));
        host.borrow_mut().fail = None;
        // Nothing changed since, and still the old text goes.
        keep(&mut run).unwrap();
        let mut next = files(&host);
        assert_eq!(find(&mut next).unwrap().text, b"other");
        next.discard_changes().unwrap();
        next.forget_kept().unwrap();
        assert_eq!(next.find_kept(), Ok(None));
    }
}

/// Power goes at every write of the removal of discarded text: from the moment that the
/// volume marked it as deleted, no start offers it, and the next look finishes the rest.
#[test]
fn discarded_text_never_comes_back_after_its_mark() {
    let (mut cut, mut offered, mut unfinished) = (0, 0, 0);
    loop {
        let host = Host::on(three_versions());
        let mut run = files(&host);
        run.open(0).unwrap();
        type_over(&mut run, b"given up");
        keep(&mut run).unwrap();
        run.discard_changes().unwrap();
        let base = host.borrow().disk.changes;
        host.borrow_mut().disk.cut = Some(base + cut);
        let done = run.forget_kept().is_ok();
        let host = Host::on(host.borrow().disk.after(|_| true, None));
        let mut next = files(&host);
        if next.find_kept().unwrap().is_some() {
            assert_eq!(unfinished, 0, "cut {cut}: it came back");
            offered += 1;
        } else {
            unfinished += usize::from(!done);
            assert!(matches!(
                link(&host, Binding::Full).stat(KEPT.start),
                Err(Error::NotFound { .. })
            ));
        }
        if done {
            break;
        }
        cut += 1;
    }
    assert!(offered > 0 && unfinished > 3, "{offered} {unfinished}");
}

/// Files looks again before `KEEP` ends once the text was saved or discarded.
#[test]
fn text_that_is_no_longer_needed_goes_at_once() {
    for save in [true, false] {
        let host = Host::on(three_versions());
        let mut run = files(&host);
        run.open(0).unwrap();
        type_over(&mut run, b"text");
        run.keep_unsaved(500);
        if save {
            run.save().unwrap();
        } else {
            run.discard_changes().unwrap();
        }
        // A disk that refuses is not asked at every turn.
        host.borrow_mut().fail = Some((wire::DELETE, KEPT.start));
        let before = host.borrow().operations.len();
        run.keep_unsaved(501);
        let asked = host.borrow().operations.len();
        assert!(asked > before);
        for now in 502..1501 {
            run.keep_unsaved(now);
        }
        assert_eq!(host.borrow().operations.len(), asked);
        host.borrow_mut().fail = None;
        run.keep_unsaved(1501);
        assert_eq!(found(&host.borrow().disk.durable.clone()), None);
    }
}

/// The draft goes to another document. Its text is on the disk at every moment.
#[test]
fn text_that_moves_to_a_copy_is_never_gone() {
    let moved = |host: &Rc<RefCell<Host>>| {
        let mut files = self::files(host);
        files.open(0).unwrap();
        type_over(&mut files, b"mine");
        keep(&mut files).unwrap();
        files.keep_both(1, b"Copy").unwrap();
        files
    };
    let mut cut = 0;
    loop {
        let host = Host::on(three_versions());
        let mut files = moved(&host);
        let base = host.borrow().disk.changes;
        host.borrow_mut().disk.cut = Some(base + cut);
        let done = keep(&mut files).is_ok();
        let image = host.borrow().disk.after(|_| true, None);
        assert_eq!(found(&image).unwrap().text, b"mine");
        if done {
            // Only at its new place.
            let host = Host::on(image);
            let mut next = self::files(&host);
            assert!(next.find_kept().unwrap().is_some());
            next.discard_kept().unwrap();
            assert_eq!(next.find_kept(), Ok(None));
            break;
        }
        cut += 1;
    }
    assert!(cut > 5);
}

#[test]
fn a_restored_text_that_is_given_up_is_not_asked_about_again() {
    let host = Host::on(three_versions());
    for object in [0, 1] {
        let mut run = files(&host);
        if object == 0 {
            run.open(0).unwrap();
        } else {
            run.create(1, b"New").unwrap();
        }
        type_over(&mut run, b"text");
        keep(&mut run).unwrap();
    }
    let mut next = files(&host);
    assert!(next.find_kept().unwrap().is_some());
    next.restore_kept().unwrap();
    next.discard_changes().unwrap();
    // The second one follows before the next look.
    assert!(next.find_kept().unwrap().is_some());
    next.restore_kept().unwrap();
    assert_eq!(next.draft().unwrap().object, 1);
    next.discard_changes().unwrap();
    assert_eq!(next.keep(), Ok(false));
    assert_eq!(files(&host).find_kept(), Ok(None));
}

/// A small volume, full of the longest documents: a save still finds its room.
#[test]
fn kept_text_leaves_room_for_a_save() {
    const LONGEST: usize = 65_536;
    let host = Host::sized(Image::new(), 15_200);
    let mut writer = with_size(&host, EditMode::ReadWrite, Binding::Full, LONGEST);
    for object in 0..PER_DOMAIN as u64 {
        writer.create(object, b"Long").unwrap();
        for version in 0..3 {
            type_over(&mut writer, &vec![b'a' + version; LONGEST]);
            writer.save().unwrap();
        }
    }
    let mut refused = 0;
    for object in 0..PER_DOMAIN as u64 {
        let mut run = with_size(&host, EditMode::ReadWrite, Binding::Full, LONGEST);
        run.open(object).unwrap();
        type_over(&mut run, &vec![b'x'; LONGEST]);
        match run.keep() {
            Ok(true) => {}
            Err(Error::Service(Status::Quota | Status::Full)) => {
                refused += 1;
                run.save().unwrap();
            }
            other => panic!("{other:?}"),
        }
    }
    assert!(refused > 0 && refused < PER_DOMAIN);
}

trait Revision {
    fn volume_stat(&mut self, object: u64) -> u64;
}
impl Revision for Files {
    fn volume_stat(&mut self, object: u64) -> u64 {
        match self.slot(object).unwrap() {
            nieuw_os_document_session::volume::Slot::Stored(stat) => stat.revision,
            other => panic!("{other:?}"),
        }
    }
}

/// Save this as the record `place`, as another release of Files could.
fn put(host: &Rc<RefCell<Host>>, place: u64, text: &[u8]) {
    let mut h = wire::Header::new(wire::BEGIN, 7000 + place, EPOCH, place);
    (h.aux, h.length, h.name_length) = (text.len() as u64, 4, 4);
    let mut host = host.borrow_mut();
    assert_eq!(host.ask(Binding::Full, &h, b"Text").status, 0);
    (h.operation, h.aux, h.length, h.name_length) = (wire::APPEND, 0, text.len() as u32, 0);
    assert_eq!(host.ask(Binding::Full, &h, text).status, 0);
    (h.operation, h.aux, h.length) = (wire::COMMIT, text.len() as u64, 0);
    assert_eq!(host.ask(Binding::Full, &h, &[]).status, 0);
}

/// Files before it knows more than eight documents: it neither shows nor touches the rest.
#[cfg(not(feature = "many-documents"))]
#[test]
fn an_app_without_the_feature_leaves_the_new_numbers_alone() {
    let host = Host::on(three_versions());
    for object in [40, 47, 48, 50] {
        put(&host, object, b"of a newer release");
    }
    host.borrow_mut().operations.clear();
    let mut run = files(&host);
    assert_eq!(run.find_kept(), Ok(None));
    let mut rows = [wire::ListEntry::EMPTY; PER_DOMAIN];
    assert_eq!(run.list(&mut rows), Ok(1));
    assert_eq!(run.first_free_object(), Ok(Some(1)));
    run.open(0).unwrap();
    type_over(&mut run, b"changed");
    keep(&mut run).unwrap();
    run.save().unwrap();
    keep(&mut run).unwrap();
    assert!(host.borrow().operations.iter().all(|(_, n)| *n < 40));
    for object in [40, 47, 48, 50] {
        let ask = wire::Header::new(wire::STAT, 801, EPOCH, object);
        assert_eq!(host.borrow_mut().ask(Binding::Full, &ask, &[]).revision, 1);
    }
}

#[cfg(feature = "many-documents")]
#[path = "kept/many.rs"]
mod many;
