//! The client of Files against the real service.
#[path = "../../byuf-project/tests/common/mod.rs"]
mod common;

use byuf_client::{
    wire,
    wire::{ask, outcome, Status},
    Client, Error,
};
use byuf_service::Service;
use common::{broker, document_in, random, Host, Memory, Noise, Port, Shared};
use keyring_core::Service as Keys;
use nieuw_os_document_session::{
    volume::{
        Buffers, Deleted, DocumentSession, Error as Storage, ListEntry, ListFilter, SaveProgress,
        VolumeSession,
    },
    EditMode,
};
use nieuw_os_sdk_runtime::{
    Error as RuntimeError, Handle, Outgoing, ReceiveEndpoint, Received, SendEndpoint, Transport,
};
use std::{cell::RefCell, collections::VecDeque, rc::Rc};
use volume_core::{
    service::Service as VolumeService,
    table::{self, Table},
    wire as volume, MAX_LENGTH, PER_DOMAIN, PROJECT_DOMAIN, SECTOR, VOLUME_SECTORS_V5,
};

const FILES: u64 = 7;
const SHELL: u64 = 8;
const SERVICE: u64 = 9;
const PNG: &[u8] = include_bytes!("../../byuf-project/tests/pixel.png");

/// How the service misbehaves after it handled a request.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fault {
    Healthy,
    /// It never answers.
    Silent,
    /// The kernel reports an ended process, on sending or on receiving.
    EndedOnSend,
    EndedOnReceive,
    /// Its queue stays full.
    Full,
    Sender,
    Tag,
    Request,
    Operation,
    Status,
    Short,
    /// READ announces less than it sends, or sends nothing.
    Total,
    /// READ announces less in a later frame than it already sent.
    Shrinks,
    /// Only the reply to the last request of a change is lost.
    LosesChange,
    Empty,
}
type Rng = Box<dyn FnMut(&mut [u8]) -> Result<(), baryon_format::Error>>;
struct Link<'a> {
    service: Service<'a, Port, Port>,
    rng: Rng,
    replies: VecDeque<Received>,
    fault: Fault,
    /// Replies of another process that arrive before the next reply.
    foreign: usize,
    /// Requests that reached the service.
    handled: usize,
    /// Ticks; every yield takes one. `None`: this process has no clock.
    clock: Option<u64>,
}
#[derive(Clone)]
struct Wire<'a>(Rc<RefCell<Link<'a>>>);

fn frame(sender: u64, tag: u64, payload: &[u8]) -> Received {
    let mut m = capability_core::Message::new();
    m.sender_pid = sender;
    m.tag = tag;
    m.len = payload.len() as u32;
    m.data[..payload.len()].copy_from_slice(payload);
    Received::from_bytes(m.encode(), payload.len() as u64).unwrap()
}
fn payload(out: &Outgoing) -> Vec<u8> {
    let m = capability_core::Message::decode(out.as_bytes()).unwrap();
    m.data[..m.len as usize].to_vec()
}
impl Transport for Wire<'_> {
    fn send(&mut self, _: SendEndpoint, out: &Outgoing) -> Result<(), RuntimeError> {
        let l = &mut *self.0.borrow_mut();
        match l.fault {
            Fault::Full => return Err(RuntimeError::Kernel(-8)),
            Fault::EndedOnSend => return Err(RuntimeError::Kernel(-10)),
            _ => {}
        }
        l.handled += 1;
        let reply = l
            .service
            .handle(&frame(FILES, wire::TAG, &payload(out)), &mut l.rng)
            .unwrap();
        let mut b = payload(&reply);
        let (mut sender, mut tag) = (SERVICE, wire::TAG);
        match l.fault {
            Fault::Sender => sender = SHELL,
            Fault::Tag => tag ^= 1,
            Fault::Operation => b[0] ^= 1,
            Fault::Status => b[2] = 200,
            Fault::Request => b[4] ^= 1,
            Fault::Short => b.truncate(wire::HEADER - 1),
            Fault::Total => b[32..36].copy_from_slice(&1u32.to_le_bytes()),
            Fault::Empty => b.truncate(wire::HEADER),
            Fault::Shrinks if l.handled > 1 => b[32..36].copy_from_slice(&1u32.to_le_bytes()),
            _ => {}
        }
        for _ in 0..std::mem::take(&mut l.foreign) {
            l.replies.push_back(frame(SHELL, 1, b"late"));
        }
        let change = !matches!(b[0], wire::op::PUT | wire::op::LIST);
        if l.fault != Fault::Silent && !(l.fault == Fault::LosesChange && change) {
            l.replies.push_back(frame(sender, tag, &b));
        }
        Ok(())
    }
    fn receive(&mut self, _: ReceiveEndpoint) -> Result<Received, RuntimeError> {
        let l = &mut *self.0.borrow_mut();
        if l.fault == Fault::EndedOnReceive {
            return Err(RuntimeError::Kernel(-9));
        }
        l.replies.pop_front().ok_or(RuntimeError::Kernel(-8))
    }
    fn yield_now(&mut self) -> Result<(), RuntimeError> {
        if let Some(now) = &mut self.0.borrow_mut().clock {
            *now += 1;
        }
        Ok(())
    }
    fn reply_deadline(&mut self, ticks: u64) -> Result<Option<u64>, RuntimeError> {
        Ok(self.0.borrow().clock.map(|now| now + ticks))
    }
    fn close(&mut self, _: Handle) -> Result<(), RuntimeError> {
        Ok(())
    }
}

fn run(test: impl FnOnce(&mut Client<Wire>, &Wire)) {
    run_on(|link, _| {
        let mut client = Client::new(link.clone(), SERVICE, common::send(), common::receive(), 10);
        test(&mut client, link);
    });
}
fn run_on(test: impl FnOnce(&Wire, &Shared)) {
    let mut disk = Memory(vec![[0; SECTOR]; VOLUME_SECTORS_V5 as usize], None);
    table::write_format_marker(&mut disk).unwrap();
    let mut keys = Keys::new();
    keys.start(&mut Noise).unwrap();
    for i in 0..3 {
        assert_eq!(keys.generate(0, &mut Noise), Ok(i));
    }
    let host: Shared = Rc::new(RefCell::new(Host {
        keys,
        volume: VolumeService::new(17, Table::EMPTY, false),
        disk,
        unsealed: Vec::new(),
        unseal_limit: usize::MAX,
        break_token: false,
        lose_commit_reply: false,
        stop: None,
        ticks: 0,
        tick: 2,
    }));
    let mut mem: [Vec<u8>; 3] = std::array::from_fn(|_| vec![0; MAX_LENGTH]);
    let doc = document_in(&host, &mut mem, PROJECT_DOMAIN);
    let link = Wire(Rc::new(RefCell::new(Link {
        service: Service::new(FILES, SHELL, 1, true, broker(&host, Some(0), Some(2)), doc),
        rng: Box::new(random(&host, 1)),
        replies: VecDeque::new(),
        fault: Fault::Healthy,
        foreign: 0,
        handled: 0,
        clock: None,
    })));
    test(&link, &host);
}
/// The user answers in the trusted shell.
fn answer(link: &Wire, number: u32, part: u8) {
    let h = wire::Header {
        op: wire::op::ANSWER,
        part,
        total: number,
        ..Default::default()
    };
    let l = &mut *link.0.borrow_mut();
    let out = l
        .service
        .handle(&frame(SHELL, wire::TAG, &h.encode()), &mut l.rng);
    assert!(out.is_none());
}
fn refused<T>(s: Status) -> Result<T, Error> {
    Err(Error::Refused(s))
}

#[test]
fn files_can_do_everything_with_a_project() {
    run(|c, link| {
        let mut out = vec![0; 70_000];
        assert_eq!(c.list(24), Ok(None));
        assert_eq!(c.open(24), refused(Status::Missing));
        assert_eq!(c.save("x", None), refused(Status::Stale));
        assert_eq!(c.create(24, "Orchard"), Ok(0));
        assert_eq!(c.open_project(), Some((24, 0)));
        // More than one frame, exactly one frame, one more, and nothing.
        let long = "Größe ".repeat(5000);
        assert_eq!(c.save(&long, Some(PNG)), Ok(1));
        for (i, n) in [wire::DATA, wire::DATA + 1, 0].into_iter().enumerate() {
            let text = "a".repeat(n);
            assert_eq!(c.save(&text, None), Ok(i as u64 + 2));
            assert_eq!(c.read(wire::part::MARKDOWN, &mut out), Ok(n));
            assert_eq!(&out[..n], text.as_bytes());
        }
        let n = c.read(wire::part::PNG, &mut out).unwrap();
        assert_eq!(&out[..n], PNG);
        assert_eq!(
            c.read(wire::part::PNG, &mut out[..n - 1]),
            Err(Error::TooLarge)
        );
        let far = c.put(wire::part::MARKDOWN, b"a", usize::MAX);
        assert_eq!(far, Err(Error::TooLarge));
        assert_eq!(c.search(24, b"a"), Ok(false));
        let e = c.list(24).unwrap().unwrap();
        assert_eq!((e.object, e.revision, e.version), (24, 4, 4));
        assert_eq!(
            (e.name(), e.state),
            (&b"Orchard.byuf"[..], wire::state::OPEN)
        );
        assert_eq!(e.listed.retained, [3, 2]);
        assert!(e.stored > 2048);

        // An older version, after the user allowed it.
        assert_eq!(c.restore(2), refused(Status::NotApproved));
        assert_eq!(c.ask(ask::RESTORE, 9), refused(Status::Missing));
        let n = c.ask(ask::RESTORE, 2).unwrap();
        assert_eq!(c.asked(n), Ok(outcome::WAITING));
        assert_eq!(c.ask(ask::EXPORT, 0), refused(Status::Busy));
        answer(link, n, outcome::ALLOWED);
        assert_eq!(c.asked(n), Ok(outcome::ALLOWED));
        assert_eq!(c.restore(2), Ok(5));
        assert_eq!(c.read(wire::part::MARKDOWN, &mut out), Ok(wire::DATA));
        assert_eq!(c.search(24, "A".repeat(wire::DATA).as_bytes()), Ok(true));
        assert_eq!(c.rename("Pears"), Ok(6));
        assert_eq!(c.list(24).unwrap().unwrap().listed.retained, [4, 3]);
        c.close();
        assert_eq!(c.open_project(), None);
        let n = c.ask_recover(24, 6, 4).unwrap();
        answer(link, n, outcome::REFUSED);
        assert_eq!(c.asked(n), Ok(outcome::REFUSED));
        assert_eq!(c.recover(24, 6, 4), refused(Status::NotApproved));

        assert_eq!(c.trash(24, 5), refused(Status::Stale));
        assert_eq!(c.trash(24, 6), Ok(7));
        assert_eq!(c.untrash(24, 7), Ok(8));
        assert_eq!(c.read(wire::part::MARKDOWN, &mut out), Ok(wire::DATA));
        c.close();
        assert_eq!(c.trash(24, 8), Ok(9));
        assert_eq!(c.purge(24, 9), Ok(10));
        assert_eq!(c.list(24), Ok(None));
        // Closing twice, or without a project, asks the service nothing.
        let before = link.0.borrow().handled;
        c.close();
        assert_eq!(link.0.borrow().handled, before);
    });
}

#[test]
fn a_service_that_fails_is_reported_once_and_never_asked_again() {
    use Fault::*;
    for fault in [
        Silent,
        EndedOnSend,
        EndedOnReceive,
        Sender,
        Tag,
        Request,
        Operation,
        Status,
        Short,
    ] {
        run(|c, link| {
            c.create(24, "Orchard").unwrap();
            c.save("one", None).unwrap();
            link.0.borrow_mut().fault = fault;
            assert_eq!(c.list(25), Err(Error::Gone));
            assert_eq!(c.open_project(), None);
            // Also when it seems to work again: its state is unknown.
            link.0.borrow_mut().fault = Healthy;
            let handled = link.0.borrow().handled;
            assert_eq!(c.list(24), Err(Error::Gone));
            assert_eq!(c.open(24), Err(Error::Gone));
            c.close();
            assert_eq!(link.0.borrow().handled, handled);
        });
    }
    // Nothing was sent, so the project stays open and a retry is safe.
    run(|c, link| {
        c.create(24, "Orchard").unwrap();
        c.save("one", None).unwrap();
        link.0.borrow_mut().fault = Full;
        assert_eq!(c.list(24), refused(wire::Status::Busy));
        link.0.borrow_mut().fault = Healthy;
        assert_eq!(c.save("two", None), Ok(2));
    });
    // A read never writes past what was announced, and never loops.
    for fault in [Total, Empty] {
        run(|c, link| {
            c.create(24, "Orchard").unwrap();
            c.save("three", None).unwrap();
            link.0.borrow_mut().fault = fault;
            let mut out = [0; 64];
            assert_eq!(c.read(wire::part::MARKDOWN, &mut out), Err(Error::Gone));
            assert_eq!(out, [0; 64]);
        });
    }
    run(|c, link| {
        c.create(24, "Orchard").unwrap();
        c.save(&"a".repeat(3 * wire::DATA), None).unwrap();
        let mut l = link.0.borrow_mut();
        (l.fault, l.handled) = (Shrinks, 0);
        drop(l);
        let mut out = vec![0; 3 * wire::DATA];
        assert_eq!(c.read(wire::part::MARKDOWN, &mut out), Err(Error::Gone));
    });
}

#[test]
fn a_change_without_a_reply_is_uncertain() {
    type Change = fn(&mut Client<Wire>) -> Result<u64, Error>;
    let changes: [Change; 7] = [
        |c| c.rename("Pears"),
        |c| c.trash(25, 1),
        |c| c.purge(26, 2),
        |c| c.restore(1),
        |c| c.save("two", None),
        |c| c.untrash(26, 2),
        |c| c.recover(25, 1, 1),
    ];
    for change in changes {
        run(|c, link| {
            for object in [25, 26, 24] {
                c.create(object, "Orchard").unwrap();
                c.save("one", None).unwrap();
                if object != 24 {
                    c.close();
                }
            }
            c.trash(26, 1).unwrap();
            link.0.borrow_mut().fault = Fault::LosesChange;
            assert_eq!(change(c), refused(Status::Uncertain));
            assert_eq!(c.list(24), Err(Error::Gone));
        });
    }
    // A save fails before its last request when the service ends earlier.
    run(|c, link| {
        c.create(24, "Orchard").unwrap();
        link.0.borrow_mut().fault = Fault::Silent;
        assert_eq!(c.save("one", None), Err(Error::Gone));
    });
}

/// Files owns one endpoint for the replies of two services.
#[test]
fn a_save_waits_two_storage_intervals_and_not_a_number_of_looks() {
    let ticks = 2 * nieuw_os_sdk_runtime::STORAGE_REPLY_TICKS;
    run(|c, link| {
        c.create(24, "t").unwrap();
        let save = |c: &mut Client<Wire>, fault| {
            c.put(wire::part::MARKDOWN, b"text", 0).unwrap();
            link.0.borrow_mut().fault = fault;
            c.commit("").unwrap();
        };
        link.0.borrow_mut().clock = Some(500);
        save(c, Fault::Healthy);
        // The budget of this client is ten looks. The answer comes much later.
        let reply = link.0.borrow_mut().replies.pop_front().unwrap();
        for _ in 0..ticks - 1 {
            assert_eq!(c.committed(), Ok(None));
        }
        link.0.borrow_mut().replies.push_back(reply);
        assert_eq!(c.committed(), Ok(Some(1)));

        save(c, Fault::Silent);
        for _ in 0..ticks {
            assert_eq!(c.committed(), Ok(None));
        }
        assert_eq!(c.committed(), refused(Status::Uncertain));
        assert!(c.is_gone());
    });
}

#[test]
fn a_late_reply_of_another_process_is_dropped() {
    run(|c, link| {
        for foreign in [1, 3] {
            link.0.borrow_mut().foreign = foreign;
            assert_eq!(c.list(24), Ok(None));
        }
        // Not without end: the budget of this client is ten polls.
        link.0.borrow_mut().foreign = 10;
        assert_eq!(c.list(24), Err(Error::Gone));
    });
}

#[test]
fn every_status_has_its_own_code() {
    let known = (0..=u8::MAX).filter_map(|code| Some((code, Status::from_code(code)?)));
    let mut count = 0;
    for (code, status) in known {
        assert_eq!(status as u8, code);
        count += 1;
    }
    assert_eq!(count, Status::Occupied as usize + 1);
}

#[test]
fn without_a_service_nothing_is_sent() {
    run(|_, link| {
        let mut c = Client::new(link.clone(), 0, common::send(), common::receive(), 10);
        assert_eq!(c.list(24), Err(Error::Gone));
        assert_eq!(link.0.borrow().handled, 0);
    });
}

/// The two channels of Files, and what it sent to the volume service.
#[allow(clippy::large_enum_variant)]
enum Both<'a> {
    Volume(Port, Rc<RefCell<Vec<Vec<u8>>>>),
    Projects(Wire<'a>),
}
impl Transport for Both<'_> {
    fn send(&mut self, to: SendEndpoint, out: &Outgoing) -> Result<(), RuntimeError> {
        match self {
            Self::Volume(port, sent) => {
                sent.borrow_mut().push(payload(out));
                port.send(to, out)
            }
            Self::Projects(wire) => wire.send(to, out),
        }
    }
    fn receive(&mut self, from: ReceiveEndpoint) -> Result<Received, RuntimeError> {
        match self {
            Self::Volume(port, _) => port.receive(from),
            Self::Projects(wire) => wire.receive(from),
        }
    }
    fn yield_now(&mut self) -> Result<(), RuntimeError> {
        Ok(())
    }
    fn close(&mut self, _: Handle) -> Result<(), RuntimeError> {
        Ok(())
    }
}
type Files<'a, 'b> = DocumentSession<'a, Both<'b>>;
type Sent = Rc<RefCell<Vec<Vec<u8>>>>;
fn files(test: impl FnOnce(&mut Files, &Wire, &Sent)) {
    files_on(|doc, link, sent, _| test(doc, link, sent));
}
fn files_on(test: impl for<'b> FnOnce(&mut Files<'_, 'b>, &Wire<'b>, &Sent, &Shared)) {
    run_on(|link, host| {
        let sent = Sent::default();
        let mut mem: [Vec<u8>; 3] = std::array::from_fn(|_| vec![0; MAX_LENGTH]);
        let [draft, original, staging] = &mut mem;
        let port = Both::Volume(Port(host.clone(), None), sent.clone());
        let v = VolumeSession::new(port, 17, 2, 0, common::send(), common::receive(), 4).unwrap();
        let buffers = Buffers {
            draft,
            original,
            staging,
        };
        let mut doc = DocumentSession::new(v, EditMode::ReadWrite, buffers).unwrap();
        doc.attach_projects(Client::new(
            Both::Projects(link.clone()),
            SERVICE,
            common::send(),
            common::receive(),
            10,
        ));
        test(&mut doc, link, &sent, host);
    });
}
fn projects(doc: &mut Files) -> Result<Vec<ListEntry>, Storage> {
    let mut out = [ListEntry::EMPTY; PER_DOMAIN];
    let n = doc.list_filtered(ListFilter::Projects, &mut out)?;
    Ok(out[..n].to_vec())
}
fn trash(doc: &mut Files) -> Vec<Deleted> {
    let mut out = [Deleted::EMPTY; PER_DOMAIN];
    let n = doc.deleted_projects(&mut out).unwrap();
    out[..n].to_vec()
}
const SECRET: &str = "Orchard secret ";
/// Nothing of a project went to the volume service: no text, and no request
/// that names one of its objects.
fn only_documents(sent: &Sent) {
    for m in sent.borrow().iter() {
        let text = SECRET.as_bytes();
        assert!(!m.windows(text.len()).any(|w| w == text));
        let h = volume::header(&m[..volume::SIZE].try_into().unwrap());
        assert!(h.object < 24, "{h:?}");
    }
}

#[test]
fn a_project_is_edited_like_a_document_and_never_reaches_its_volume() {
    files(|doc, _, sent| {
        assert_eq!(projects(doc), Ok(vec![]));
        doc.create_project(b"Orchard").unwrap();
        assert!(doc.is_project() && doc.is_dirty() && !doc.has_saved_document());
        let text = SECRET.repeat(500);
        doc.replace_contents(text.as_bytes()).unwrap();
        // One request for each step, so that the window stays responsive.
        doc.begin_save().unwrap();
        let mut steps = 0;
        let revision = loop {
            steps += 1;
            match doc.save_next().unwrap() {
                SaveProgress::Saved { revision } => break revision,
                SaveProgress::Writing { completed, total } => {
                    assert!(completed <= total && total == text.len());
                }
            }
        };
        assert_eq!((revision, steps), (1, text.len().div_ceil(wire::DATA) + 1));
        assert!(!doc.is_dirty() && doc.has_saved_document());
        assert_eq!(doc.metadata().unwrap().revision, 1);

        // A document replaces it in the editor, and it comes back unchanged.
        doc.create_available(3, b"note").unwrap();
        assert!(!doc.is_project());
        doc.replace_contents(b"plain").unwrap();
        doc.save().unwrap();
        let listed = projects(doc).unwrap();
        assert_eq!((listed.len(), listed[0].object), (1, 24));
        assert_eq!(&listed[0].name[..listed[0].name_length], b"Orchard.byuf");
        doc.open_listed(&listed[0]).unwrap();
        assert_eq!(doc.draft().unwrap().contents, text.as_bytes());

        // Text and name in one save, then only a name, then text again.
        doc.replace_range(0..0, b"New ").unwrap();
        doc.rename_draft(b"Pears").unwrap();
        assert_eq!(doc.draft().unwrap().name, b"Pears.byuf");
        doc.save().unwrap();
        doc.rename_draft(b"Plums.byuf").unwrap();
        doc.save().unwrap();
        doc.replace_range(0..4, b"").unwrap();
        doc.save().unwrap();
        assert!(!doc.is_dirty());
        assert_eq!(doc.rename_draft(&[b'x'; 28]), Err(Storage::NameTooLong));
        let listed = projects(doc).unwrap();
        assert_eq!(&listed[0].name[..listed[0].name_length], b"Plums.byuf");
        assert_eq!(doc.draft().unwrap().loaded_revision, listed[0].revision);

        // The trash, and back.
        doc.delete(listed[0].revision).unwrap();
        assert!(doc.draft().is_none());
        assert_eq!(projects(doc), Ok(vec![]));
        let gone = trash(doc);
        assert_eq!((gone.len(), gone[0].name()), (1, &b"Plums.byuf"[..]));
        doc.undelete(&gone[0]).unwrap();
        doc.open(24).unwrap();
        assert_eq!(doc.draft().unwrap().contents, text.as_bytes());
        doc.release().unwrap();
        let listed = projects(doc).unwrap();
        doc.delete_listed(&listed[0]).unwrap();
        let gone = trash(doc);
        doc.purge(&gone[0]).unwrap();
        assert!(trash(doc).is_empty());
        assert!(!sent.borrow().is_empty());
        only_documents(sent);
    });
}

#[test]
fn a_cancelled_or_refused_project_save_keeps_the_text() {
    files(|doc, link, sent| {
        doc.create_project(b"Orchard").unwrap();
        doc.replace_contents(SECRET.repeat(500).as_bytes()).unwrap();
        doc.begin_save().unwrap();
        doc.save_next().unwrap();
        doc.cancel_save().unwrap();
        assert!(doc.is_dirty() && !doc.is_saving());
        assert_eq!(projects(doc), Ok(vec![]));
        // The service was asked to store it, so cancelling is too late.
        doc.replace_contents(SECRET.as_bytes()).unwrap();
        doc.begin_save().unwrap();
        doc.save_next().unwrap();
        assert_eq!(doc.cancel_save(), Err(Storage::Busy));
        assert_eq!(doc.save_next(), Ok(SaveProgress::Saved { revision: 1 }));

        // Another program stored a version. The text is not lost or stored.
        let old = projects(doc).unwrap()[0];
        doc.release().unwrap();
        doc.open(24).unwrap();
        doc.replace_contents(b"mine").unwrap();
        doc.begin_save().unwrap();
        doc.cancel_save().unwrap();
        let mut other = Client::new(link.clone(), SERVICE, common::send(), common::receive(), 10);
        other.open(24).unwrap();
        other.save("theirs", None).unwrap();
        other.close();
        assert_eq!(doc.save(), Err(Storage::Conflict));
        assert!(doc.is_conflicted() && doc.is_dirty());
        assert_eq!(doc.draft().unwrap().contents, b"mine");
        doc.discard_changes().unwrap();
        assert_eq!(doc.open_listed(&old), Err(Storage::Conflict));
        doc.open(24).unwrap();
        assert_eq!(doc.draft().unwrap().contents, b"theirs");
        only_documents(sent);
    });
}

#[test]
fn documents_keep_working_when_the_project_service_ends() {
    for fault in [Fault::EndedOnSend, Fault::EndedOnReceive, Fault::Silent] {
        files(|doc, link, sent| {
            doc.create_project(b"Orchard").unwrap();
            doc.replace_contents(SECRET.as_bytes()).unwrap();
            doc.save().unwrap();
            doc.replace_contents(b"changed").unwrap();
            link.0.borrow_mut().fault = fault;
            assert_eq!(doc.save(), Err(Storage::ProjectsUnavailable));
            assert_eq!(doc.draft().unwrap().contents, b"changed");
            assert!(doc.is_dirty() && !doc.is_uncertain());
            assert_eq!(doc.open(3), Err(Storage::UnsavedChanges));
            doc.discard_changes().unwrap();

            assert_eq!(projects(doc), Err(Storage::ProjectsUnavailable));
            doc.create_available(3, b"note").unwrap();
            doc.replace_contents(b"plain").unwrap();
            doc.save().unwrap();
            doc.open(3).unwrap();
            assert_eq!(doc.draft().unwrap().contents, b"plain");
            only_documents(sent);
        });
    }
}

/// The service process ends and a new one starts on the same volume and keys.
fn restart<'b>(doc: &mut Files<'_, 'b>, link: &Wire<'b>, host: &Shared) {
    let mem: &'static mut [Vec<u8>; 3] =
        Box::leak(Box::new(std::array::from_fn(|_| vec![0; MAX_LENGTH])));
    let volume = document_in(host, mem, PROJECT_DOMAIN);
    {
        let l = &mut *link.0.borrow_mut();
        l.service = Service::new(
            FILES,
            SHELL,
            2,
            true,
            broker(host, Some(0), Some(2)),
            volume,
        );
        l.replies.clear();
        l.fault = Fault::Healthy;
    }
    let port = Both::Projects(link.clone());
    let client = Client::new(port, SERVICE, common::send(), common::receive(), 10);
    doc.replace_projects(client).unwrap();
}

#[test]
fn an_open_project_continues_on_a_new_service() {
    for (fault, stored) in [(Fault::EndedOnSend, false), (Fault::LosesChange, true)] {
        files_on(|doc, link, sent, host| {
            doc.create_project(b"Orchard").unwrap();
            doc.replace_contents(SECRET.as_bytes()).unwrap();
            doc.save().unwrap();
            let before = projects(doc).unwrap()[0].revision;
            doc.replace_contents(b"changed").unwrap();
            link.0.borrow_mut().fault = fault;
            doc.save().unwrap_err();
            assert_eq!(doc.is_uncertain(), stored);

            restart(doc, link, host);
            assert!(!doc.is_uncertain() && !doc.is_conflicted());
            assert_eq!(doc.is_dirty(), !stored);
            assert_eq!(doc.draft().unwrap().contents, b"changed");
            doc.replace_contents(b"changed again").unwrap();
            doc.save().unwrap();
            let after = projects(doc).unwrap()[0].revision;
            assert_eq!(after, before + 1 + u64::from(stored));
            doc.open(24).unwrap();
            assert_eq!(doc.draft().unwrap().contents, b"changed again");
            only_documents(sent);
        });
    }
}

#[test]
fn a_document_does_not_notice_a_new_project_service() {
    files_on(|doc, link, _, host| {
        doc.create_available(3, b"note").unwrap();
        doc.replace_contents(b"plain").unwrap();
        doc.begin_save().unwrap();
        restart(doc, link, host);
        assert!(doc.is_saving());
        while !matches!(doc.save_next().unwrap(), SaveProgress::Saved { .. }) {}
        assert!(!doc.is_dirty() && projects(doc).unwrap().is_empty());
    });
}

#[test]
fn an_uncertain_project_save_does_not_block_the_documents() {
    files(|doc, link, _| {
        doc.create_project(b"Orchard").unwrap();
        doc.replace_contents(SECRET.as_bytes()).unwrap();
        doc.save().unwrap();
        doc.replace_contents(b"changed").unwrap();
        link.0.borrow_mut().fault = Fault::LosesChange;
        assert_eq!(doc.save(), Err(Storage::Uncertain));
        assert!(doc.is_uncertain() && doc.is_dirty());
        assert_eq!(doc.save(), Err(Storage::Uncertain));
        doc.discard_changes().unwrap();
        assert!(doc.is_uncertain());
        doc.create_available(3, b"note").unwrap();
        assert!(!doc.is_uncertain());
        doc.replace_contents(b"plain").unwrap();
        doc.save().unwrap();
    });
}

#[test]
fn eight_projects_fill_the_space_and_the_trash_counts() {
    files(|doc, _, _| {
        for i in 0..PER_DOMAIN {
            doc.create_project(format!("p{i}").as_bytes()).unwrap();
            doc.save().unwrap();
        }
        assert_eq!(projects(doc).unwrap().len(), PER_DOMAIN);
        assert_eq!(doc.create_project(b"more"), Err(Storage::ProjectsFull));
        let first = projects(doc).unwrap()[0];
        doc.delete_listed(&first).unwrap();
        assert_eq!(doc.create_project(b"more"), Err(Storage::ProjectsFull));
        let gone = trash(doc);
        doc.purge(&gone[0]).unwrap();
        doc.create_project(b"more").unwrap();
        doc.save().unwrap();
        assert_eq!(projects(doc).unwrap()[0].name[..9], *b"more.byuf");
    });
}

#[test]
fn an_older_version_is_shown_and_restored_through_the_service() {
    files(|doc, link, sent| {
        doc.create_project(b"Orchard").unwrap();
        let first = SECRET.repeat(40);
        for text in [&first[..], "two", "three"] {
            doc.replace_contents(text.as_bytes()).unwrap();
            doc.save().unwrap();
        }
        doc.rename_draft(b"Pears").unwrap();
        doc.save().unwrap();
        let stat = doc.metadata().unwrap();
        assert_eq!((stat.revision, stat.history_count), (4, 2));
        let mut out = [0; 100];
        let old = doc.read_history_prefix(4, 2, &mut out).unwrap();
        assert_eq!((old.copied, old.total), (100, first.len()));
        assert_eq!(out, first.as_bytes()[..100]);
        assert_eq!(doc.read_history_prefix(4, 1, &mut out).unwrap().total, 3);
        for (revision, selector) in [(4, 0), (4, 3), (3, 1)] {
            assert!(doc
                .read_history_prefix(revision, selector, &mut out)
                .is_err());
            assert!(doc.ask_restore(revision, selector).is_err());
        }
        // Reading asked nobody. Restoring without the user is refused, and the
        // project can still be edited.
        assert_eq!(doc.restore_history(4, 2), Err(Storage::NotAllowed));
        let n = doc.ask_restore(4, 2).unwrap();
        assert_eq!(doc.allowed(n), Ok(false));
        answer(link, n, outcome::REFUSED);
        assert_eq!(doc.allowed(n), Err(Storage::NotAllowed));
        assert_eq!(doc.draft().unwrap().contents, b"three");
        // Unsaved text is never replaced.
        doc.replace_range(0..0, b"x").unwrap();
        assert_eq!(doc.ask_restore(4, 2), Err(Storage::UnsavedChanges));
        doc.discard_changes().unwrap();

        let n = doc.ask_restore(4, 2).unwrap();
        answer(link, n, outcome::ALLOWED);
        assert_eq!(doc.allowed(n), Ok(true));
        assert_eq!(doc.restore_history(4, 2), Ok(5));
        let draft = doc.draft().unwrap();
        assert_eq!(
            (draft.contents, draft.name),
            (first.as_bytes(), &b"Pears.byuf"[..])
        );
        doc.replace_range(0..0, b"more ").unwrap();
        doc.save().unwrap();
        only_documents(sent);
    });
}

#[test]
fn a_damaged_project_comes_back_from_an_older_version_after_a_yes() {
    files_on(|doc, link, sent, host| {
        doc.create_project(b"Orchard").unwrap();
        for text in ["one", "two"] {
            doc.replace_contents(text.as_bytes()).unwrap();
            doc.save().unwrap();
        }
        let before = host.borrow().disk.0.clone();
        doc.replace_contents(b"three").unwrap();
        doc.save().unwrap();
        doc.release().unwrap();
        let start = volume_core::DATA_START as usize;
        for (old, new) in before.iter().zip(&mut host.borrow_mut().disk.0).skip(start) {
            if old != new {
                new[0] ^= 1;
            }
        }
        // Another object takes the place in the volume cache first.
        doc.create_available(3, b"note").unwrap();
        doc.replace_contents(&[b'x'; 5000]).unwrap();
        doc.save().unwrap();
        assert_eq!(doc.open(24), Err(Storage::ProjectDamaged));
        assert!(doc.ask_recover(24, 3).is_err());
        assert_eq!(doc.recover(24, 1), Err(Storage::NotAllowed));
        let n = doc.ask_recover(24, 1).unwrap();
        answer(link, n, outcome::ALLOWED);
        assert_eq!(doc.allowed(n), Ok(true));
        // Only the version that the user saw.
        assert_eq!(doc.recover(24, 2), Err(Storage::NotAllowed));
        let n = doc.ask_recover(24, 1).unwrap();
        answer(link, n, outcome::ALLOWED);
        assert_eq!(doc.recover(24, 1), Ok(4));
        let draft = doc.draft().unwrap();
        assert_eq!(
            (draft.contents, draft.name),
            (&b"two"[..], &b"Orchard.byuf"[..])
        );
        doc.replace_range(0..0, b"more ").unwrap();
        doc.save().unwrap();
        only_documents(sent);
    });
}

#[test]
fn an_export_is_a_new_document_and_leaves_the_project() {
    files(|doc, link, _| {
        assert!(doc.ask_export().is_err());
        assert_eq!(doc.export_project(5), Err(Storage::NotLoaded));
        doc.create_project(b"Orchard").unwrap();
        let text = SECRET.repeat(500);
        doc.replace_contents(text.as_bytes()).unwrap();
        assert_eq!(doc.ask_export(), Err(Storage::UnsavedChanges));
        doc.save().unwrap();
        let n = doc.ask_export().unwrap();
        answer(link, n, outcome::ALLOWED);
        assert_eq!(doc.allowed(n), Ok(true));
        doc.create_available(5, b"note").unwrap();
        doc.save().unwrap();
        doc.open(24).unwrap();
        // A place that is taken changes nothing.
        assert_eq!(doc.export_project(5), Err(Storage::Conflict));
        assert!(doc.is_project() && !doc.is_dirty());
        doc.export_project(6).unwrap();
        let draft = doc.draft().unwrap();
        assert_eq!((draft.object, draft.name), (6, &b"Orchard"[..]));
        assert_eq!(draft.contents, text.as_bytes());
        assert!(doc.is_dirty() && !doc.is_project());
        doc.save().unwrap();
        doc.open(24).unwrap();
        assert_eq!(doc.draft().unwrap().contents, text.as_bytes());
        assert_eq!(doc.draft().unwrap().loaded_revision, 1);
    });
}
