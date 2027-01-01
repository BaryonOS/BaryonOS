//! Host integration of the real capability engine and volume Service. The
//! in-memory disk below models ordered I/O; these are not native disk proofs.
use capability_core::{Cap, Engine, Message, SEND};
use nieuw_os_catalog_client::{Delivery, Transport};
use nieuw_os_document_session::{
    volume::{
        Buffers, Deleted, DocumentSession, Error, HistoryPrefix, ListEntry, ListFilter,
        SaveProgress, Slot, VolumeSession,
    },
    EditMode, SaveOutcome,
};
use nieuw_os_sdk_runtime::{
    Error as RuntimeError, Handle, Outgoing, ReceiveEndpoint, Received, SendEndpoint,
};
use std::{cell::RefCell, rc::Rc};
use volume_core::{
    client::{Client, Transport as CoreTransport},
    service::{Binding, Service},
    table::{self, Table},
    upload, wire, Disk, Status, NAME, PER_DOMAIN, SECTOR, VOLUME_SECTORS,
};

const EPOCH: u64 = 17;

struct MemoryDisk {
    sectors: Vec<[u8; SECTOR]>,
    writes: usize,
    fail: bool,
    fail_write_at: Option<usize>,
}
impl MemoryDisk {
    fn new() -> Self {
        let sectors = vec![[0; SECTOR]; VOLUME_SECTORS as usize];
        let mut disk = Self {
            sectors,
            writes: 0,
            fail: false,
            fail_write_at: None,
        };
        table::write_format_marker(&mut disk).unwrap();
        disk
    }
}
impl Disk for MemoryDisk {
    fn read(&mut self, sector: u64, out: &mut [u8; SECTOR]) -> Result<(), Status> {
        *out = self.sectors[sector as usize];
        Ok(())
    }
    fn write(&mut self, sector: u64, data: &[u8; SECTOR]) -> Result<(), Status> {
        if self.fail || self.fail_write_at == Some(self.writes) {
            return Err(Status::Io);
        }
        self.writes += 1;
        self.sectors[sector as usize] = *data;
        Ok(())
    }
    fn flush(&mut self) -> Result<(), Status> {
        if self.fail {
            Err(Status::Io)
        } else {
            Ok(())
        }
    }
}

#[derive(Clone, Copy, Default)]
enum Fault {
    #[default]
    None,
    DropCommit,
    /// Only another process answers; the service's own answer never comes.
    WrongPeer,
    /// Another process on the same endpoint answers first, with a capability.
    LatePeer,
    WrongTag,
    CapReply,
    BadReply,
    ShortRead,
    StaleRead,
    DropMutation,
    /// The right to open a document in an app exists, but no answer comes.
    DropGrant,
    LegacyNames,
    WrongObject,
    RefreshRead,
    StatIo,
    BeforeEnqueue,
    CrashOnReceive,
    ChangedListClock,
    ChangedSearchOnce,
    ChangedSearchTwice,
    SearchError(Status),
    BadSearchReply,
    ConcurrentDelete,
    CorruptLateRead,
    DropRead,
    RemountRefused,
    LongName,
}

struct Host {
    engine: Engine,
    service: Service,
    disk: MemoryDisk,
    request_root: u64,
    request_receive: u64,
    reply_send: u64,
    app_send: u64,
    app_receive: u64,
    fault: Fault,
    requests: Vec<wire::Header>,
    closed: Vec<u64>,
    traffic: [usize; 3],
}

impl Host {
    fn new() -> Rc<RefCell<Self>> {
        let mut engine = Engine::new();
        for pid in 1..=3 {
            engine.register(pid).unwrap();
        }
        let request_root = engine.create_endpoint(2).unwrap();
        let request_receive = engine
            .derive(2, request_root, capability_core::RECV)
            .unwrap();
        let service_to_app = engine.bootstrap_delegate(2, request_root, 1, SEND).unwrap();
        let app_receive = engine.create_endpoint(1).unwrap();
        let reply_send = engine.bootstrap_delegate(1, app_receive, 2, SEND).unwrap();
        Rc::new(RefCell::new(Self {
            engine,
            service: Service::new(EPOCH, Table::EMPTY, false),
            disk: MemoryDisk::new(),
            request_root,
            request_receive,
            reply_send,
            app_send: service_to_app,
            app_receive,
            fault: Fault::None,
            requests: Vec::new(),
            closed: Vec::new(),
            traffic: [0; 3],
        }))
    }

    fn pump(&mut self) {
        let request = match self.engine.receive(2, self.request_receive) {
            Ok(message) => message,
            Err(capability_core::Error::Again) => return,
            Err(e) => panic!("receive: {e:?}"),
        };
        let body: [u8; wire::SIZE] = request.data[..wire::SIZE].try_into().unwrap();
        let header = wire::header(&body);
        self.requests.push(header);
        if header.operation == wire::SEARCH
            && header.aux != 0
            && matches!(
                self.fault,
                Fault::ChangedSearchOnce | Fault::ChangedSearchTwice
            )
        {
            // A second writer commits between real SEARCH pages. Object 1
            // was a first-page hit; restarting must no longer return it.
            self.seed(1, b"changed by another writer");
            self.fault = match self.fault {
                Fault::ChangedSearchTwice => Fault::ChangedSearchOnce,
                _ => Fault::None,
            };
        }
        let mut response = if matches!(self.fault, Fault::RemountRefused) {
            upload::wrap(
                wire::error_reply(&header, EPOCH, Status::RemountRefused, 0),
                0,
            )
        } else {
            self.service
                .handle_for(0, request.sender_pid, &body, &mut self.disk)
        };
        if header.operation == wire::SEARCH && header.aux != 0 {
            match self.fault {
                Fault::SearchError(status) => {
                    response = upload::wrap(wire::error_reply(&header, EPOCH, status, 0), 0);
                }
                Fault::BadSearchReply => response[8] ^= 1,
                _ => {}
            }
        }
        if matches!(self.fault, Fault::ConcurrentDelete)
            && header.operation == wire::STAT
            && header.object == 1
        {
            self.fault = Fault::None;
            let mut delete = wire::Header::new(wire::DELETE, 200_000, EPOCH, 0);
            delete.revision = 1;
            let reply = self
                .service
                .handle(0, &wire::encode(&delete, &[]), &mut self.disk);
            assert_eq!(wire::header(&reply).status, 0);
            assert_eq!(wire::header(&reply).revision, 2);
        }
        if matches!(self.fault, Fault::DropCommit) && header.operation == wire::COMMIT {
            return;
        }
        if matches!(self.fault, Fault::DropGrant)
            && matches!(header.operation, wire::GRANT | wire::END_GRANT)
        {
            return;
        }
        // Drop a late tail read only, so the first staged read succeeds.
        if matches!(self.fault, Fault::DropRead)
            && header.operation == wire::READ
            && header.aux != 0
        {
            return;
        }
        if matches!(self.fault, Fault::LegacyNames)
            && header.operation == wire::VERSION_STAT
            && header.name_length == 1
        {
            response = upload::wrap(
                wire::error_reply(&header, EPOCH, Status::NotFound, header.revision),
                0,
            );
        }
        if matches!(self.fault, Fault::DropMutation)
            && matches!(
                header.operation,
                wire::META | wire::COLLECTION | wire::RESTORE | wire::DELETE | wire::PURGE
            )
        {
            return;
        }
        if matches!(self.fault, Fault::WrongObject) {
            // A valid envelope for the other domain is still not our reply.
            response[24..32].copy_from_slice(&(PER_DOMAIN as u64).to_le_bytes());
        }
        if matches!(self.fault, Fault::ChangedListClock)
            && header.operation == wire::LIST
            && header.aux != 0
        {
            let revision = volume_core::get64(&response, 32);
            response[32..40].copy_from_slice(&(revision + 1).to_le_bytes());
        }
        if matches!(self.fault, Fault::StatIo) && header.operation == wire::STAT {
            response = upload::wrap(wire::error_reply(&header, EPOCH + 1, Status::Io, 0), 0);
        }
        if matches!(self.fault, Fault::RefreshRead)
            && matches!(header.operation, wire::STAT | wire::READ)
            && self.requests.iter().any(|h| h.operation == wire::RESTORE)
        {
            response = upload::wrap(wire::error_reply(&header, EPOCH, Status::Access, 0), 0);
        }
        if matches!(self.fault, Fault::BadReply) {
            response[8] ^= 1;
        }
        if matches!(self.fault, Fault::LongName)
            && header.operation == wire::VERSION_STAT
            && header.name_length == 1
        {
            // Keep both lengths consistent and the content valid to exercise
            // the actual name bound, after the timestamp reply succeeded.
            let over = (NAME as u32 + 1).to_le_bytes();
            response[40..44].copy_from_slice(&over);
            response[48..52].copy_from_slice(&over);
            response[64..=64 + NAME].fill(b'a');
        }
        if matches!(self.fault, Fault::StaleRead)
            && header.operation == wire::READ
            && header.aux != 0
        {
            response = upload::wrap(wire::error_reply(&header, EPOCH, Status::Stale, 0), 0);
        }
        if matches!(self.fault, Fault::ShortRead)
            && header.operation == wire::READ
            && header.aux != 0
        {
            response = upload::wrap(wire::error_reply(&header, EPOCH, Status::Access, 0), 0);
        }
        if matches!(self.fault, Fault::CorruptLateRead)
            && header.operation == wire::READ
            && header.aux != 0
        {
            response[64] ^= 1;
        }
        let mut message = Message::new();
        message.tag = if matches!(self.fault, Fault::WrongTag) {
            upload::TAG + 1
        } else {
            upload::TAG
        };
        message.len = wire::SIZE as u32;
        message.data[..wire::SIZE].copy_from_slice(&response);
        if matches!(self.fault, Fault::CapReply) {
            let extra = self.engine.create_endpoint(2).unwrap();
            message.caps[0] = Cap {
                handle: extra,
                rights: SEND,
            };
            message.cap_count = 1;
        }
        if matches!(self.fault, Fault::LatePeer) {
            let send = self
                .engine
                .bootstrap_delegate(1, self.app_receive, 3, SEND)
                .unwrap();
            let mut late = Message::new();
            late.tag = upload::TAG;
            late.len = wire::SIZE as u32;
            late.data = message.data;
            late.caps[0] = Cap {
                handle: self.engine.create_endpoint(3).unwrap(),
                rights: SEND,
            };
            late.cap_count = 1;
            self.engine.send(3, send, &late).unwrap();
        }
        self.engine.send(2, self.reply_send, &message).unwrap();
    }

    fn direct(&mut self) -> Client<impl CoreTransport + '_> {
        struct Direct<'a>(&'a mut Service, &'a mut MemoryDisk);
        impl CoreTransport for Direct<'_> {
            fn call(&mut self, request: &[u8; wire::SIZE]) -> Result<[u8; wire::SIZE], Status> {
                Ok(self.0.handle(0, request, self.1))
            }
        }
        Client::new(Direct(&mut self.service, &mut self.disk), EPOCH, 100_000)
    }

    fn seed(&mut self, object: u64, content: &[u8]) {
        let mut client = self.direct();
        let revision = client.stat(object).map_or(0, |s| s.revision);
        client
            .write(
                object,
                revision,
                b"Document",
                content.len(),
                |offset, out| {
                    out.copy_from_slice(&content[offset..offset + out.len()]);
                },
            )
            .unwrap();
    }
}

struct Port(Rc<RefCell<Host>>);
impl Transport for Port {
    fn send(&mut self, endpoint: SendEndpoint, message: &Outgoing) -> Result<(), RuntimeError> {
        self.0.borrow_mut().traffic[0] += 1;
        if matches!(self.0.borrow().fault, Fault::BeforeEnqueue) {
            return Err(RuntimeError::Kernel(
                capability_core::Error::Again.code() as i16
            ));
        }
        self.0
            .borrow_mut()
            .engine
            .send(
                1,
                endpoint.handle().raw(),
                &Message::decode(message.as_bytes()).unwrap(),
            )
            .map_err(|e| RuntimeError::Kernel(e.code() as i16))
    }
    fn receive(&mut self, endpoint: ReceiveEndpoint) -> Result<Received, RuntimeError> {
        let mut host = self.0.borrow_mut();
        host.traffic[1] += 1;
        if matches!(host.fault, Fault::CrashOnReceive) {
            return Err(RuntimeError::Kernel(
                capability_core::Error::Closed.code() as i16
            ));
        }
        host.pump();
        let message = host
            .engine
            .receive(1, endpoint.handle().raw())
            .map_err(|e| RuntimeError::Kernel(e.code() as i16))?;
        let mut bytes = message.encode();
        if matches!(host.fault, Fault::WrongPeer) {
            bytes[..8].copy_from_slice(&3u64.to_le_bytes());
        }
        Received::from_bytes(bytes, message.len as u64)
    }
    fn yield_now(&mut self) -> Result<(), RuntimeError> {
        self.0.borrow_mut().traffic[2] += 1;
        Ok(())
    }
    fn close(&mut self, handle: Handle) -> Result<(), RuntimeError> {
        let mut host = self.0.borrow_mut();
        host.closed.push(handle.raw());
        host.engine
            .close(1, handle.raw())
            .map_err(|e| RuntimeError::Kernel(e.code() as i16))
    }
}

fn editor<'a>(
    host: &Rc<RefCell<Host>>,
    mode: EditMode,
    buffers: Buffers<'a>,
) -> DocumentSession<'a, Port> {
    DocumentSession::new(connection(host, EPOCH), mode, buffers).unwrap()
}

fn connection(host: &Rc<RefCell<Host>>, epoch: u64) -> VolumeSession<Port> {
    let h = host.borrow();
    VolumeSession::new(
        Port(Rc::clone(host)),
        epoch,
        2,
        0,
        SendEndpoint::from_handle(Handle::from_raw(h.app_send).unwrap()),
        ReceiveEndpoint::from_handle(Handle::from_raw(h.app_receive).unwrap()),
        4,
    )
    .unwrap()
}

/// A new service with a new epoch that knows only what is on the disk.
fn replacement(sectors: Vec<[u8; SECTOR]>) -> Rc<RefCell<Host>> {
    let host = Host::new();
    {
        let mut h = host.borrow_mut();
        h.disk.sectors = sectors;
        let mut table = Table::EMPTY;
        table::recover(&mut h.disk, &mut table).unwrap();
        h.service = Service::new(EPOCH + 1, table, false);
    }
    host
}

/// Saves `text` over "old" and loses the reply. Then `later` happens, and a new
/// service starts from the disk as it was before the commit or after it.
fn after_lost_reply(
    committed: bool,
    later: impl FnOnce(&mut DocumentSession<Port>, &mut Host),
    check: impl FnOnce(&mut DocumentSession<Port>, &Rc<RefCell<Host>>),
) {
    let host = Host::new();
    host.borrow_mut().seed(0, b"old");
    let (mut d, mut o, mut s) = ([0; 512], [0; 512], [0; 512]);
    let mut e = editor(
        &host,
        EditMode::ReadWrite,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    e.open(0).unwrap();
    e.replace_contents(b"text").unwrap();
    let before = host.borrow().disk.sectors.clone();
    host.borrow_mut().fault = Fault::DropCommit;
    assert!(e.save().is_err() && e.is_uncertain());
    host.borrow_mut().fault = Fault::None;
    later(&mut e, &mut host.borrow_mut());
    let sectors = if committed {
        host.borrow().disk.sectors.clone()
    } else {
        before
    };
    let next = replacement(sectors);
    assert_eq!(e.replace_volume(connection(&next, EPOCH + 1)), Ok(()));
    assert!(!e.is_uncertain() && !e.is_closed());
    assert!(next
        .borrow()
        .requests
        .iter()
        .all(|h| matches!(h.operation, wire::STAT | wire::READ)));
    check(&mut e, &next);
}

#[test]
fn a_new_service_shows_that_a_save_without_reply_was_stored() {
    run(|| {
        after_lost_reply(
            true,
            |_, _| {},
            |e, _| {
                assert!(!e.is_dirty() && !e.is_conflicted());
                assert_eq!(e.draft().unwrap().contents, b"text");
                assert_eq!(e.save(), Ok(SaveOutcome::Unchanged { revision: 2 }));
            },
        )
    });
}

#[test]
fn work_after_a_save_without_reply_becomes_a_change_of_the_stored_version() {
    run(|| {
        after_lost_reply(
            true,
            |e, _| e.replace_contents(b"text and more").unwrap(),
            |e, _| {
                assert!(e.is_dirty() && !e.is_conflicted());
                assert_eq!(e.draft().unwrap().contents, b"text and more");
                assert_eq!(e.save(), Ok(SaveOutcome::Saved { revision: 3 }));
            },
        )
    });
}

#[test]
fn a_save_that_never_arrived_stays_a_draft_and_can_be_saved_again() {
    run(|| {
        after_lost_reply(
            false,
            |_, _| {},
            |e, _| {
                assert!(e.is_dirty() && !e.is_conflicted());
                assert_eq!(e.draft().unwrap().contents, b"text");
                assert_eq!(e.save(), Ok(SaveOutcome::Saved { revision: 2 }));
            },
        )
    });
}

#[test]
fn a_version_of_another_writer_after_the_lost_reply_is_a_conflict() {
    run(|| {
        after_lost_reply(
            true,
            |_, host| host.seed(0, b"theirs"),
            |e, _| {
                assert!(e.is_dirty() && e.is_conflicted());
                assert_eq!(e.draft().unwrap().contents, b"text");
                assert_eq!(e.save(), Err(Error::Conflict));
                assert_eq!(e.view_stored(), Ok(3));
            },
        )
    });
}

#[test]
fn undo_before_reconciliation_keeps_the_restored_contents() {
    run(|| {
        after_lost_reply(
            true,
            |e, host| {
                let next = replacement(host.disk.sectors.clone());
                next.borrow_mut().fault = Fault::StatIo;
                assert_eq!(
                    e.replace_volume(connection(&next, EPOCH + 1)),
                    Err(Error::Service(Status::Io))
                );
                e.replace_contents(b"old").unwrap();
            },
            |e, _| {
                assert_eq!(e.draft().unwrap().contents, b"old");
                assert!(e.is_dirty() && !e.is_conflicted());
                assert_eq!(e.save(), Ok(SaveOutcome::Saved { revision: 3 }));
            },
        )
    });
}

#[test]
fn undo_before_reconciliation_conflicts_with_a_later_write_or_deletion() {
    run(|| {
        for deleted in [false, true] {
            after_lost_reply(
                true,
                |e, host| {
                    e.replace_contents(b"old").unwrap();
                    if deleted {
                        assert_eq!(host.direct().delete(0, 2), Ok(3));
                    } else {
                        host.seed(0, b"theirs");
                    }
                },
                |e, _| {
                    assert_eq!(e.draft().unwrap().contents, b"old");
                    assert!(e.is_conflicted());
                    assert_eq!(e.save(), Err(Error::Conflict));
                },
            );
        }
    });
}

#[test]
fn a_draft_given_up_after_the_lost_reply_shows_what_was_stored() {
    run(|| {
        after_lost_reply(
            true,
            |e, _| e.discard_changes().unwrap(),
            |e, _| {
                assert!(!e.is_dirty() && !e.is_conflicted());
                assert_eq!(e.draft().unwrap().contents, b"text");
            },
        )
    });
}

#[test]
fn a_result_stays_unknown_until_the_disk_could_be_read() {
    run(|| {
        after_lost_reply(
            true,
            |e, host| {
                let next = replacement(host.disk.sectors.clone());
                next.borrow_mut().fault = Fault::BeforeEnqueue;
                assert!(e.replace_volume(connection(&next, EPOCH + 1)).is_err());
                assert!(e.is_uncertain() && e.is_dirty());
                assert_eq!(e.save(), Err(Error::Uncertain));
                assert_eq!(e.settle_volume(), Err(Error::Closed));
                assert!(e.is_uncertain());
                let next = replacement(host.disk.sectors.clone());
                next.borrow_mut().fault = Fault::StatIo;
                assert_eq!(
                    e.replace_volume(connection(&next, EPOCH + 1)),
                    Err(Error::Service(Status::Io))
                );
                assert!(e.is_uncertain() && e.is_dirty());
                next.borrow_mut().fault = Fault::None;
                e.settle_volume().unwrap();
                assert!(!e.is_uncertain() && !e.is_dirty());
                assert_eq!(e.draft().unwrap().contents, b"text");
                assert!(next
                    .borrow()
                    .requests
                    .iter()
                    .all(|h| h.operation != wire::COMMIT));
            },
            |e, _| assert!(!e.is_dirty()),
        )
    });
}

#[test]
fn a_new_document_and_an_unfinished_upload_go_on_with_a_new_service() {
    run(|| {
        for committed in [false, true] {
            let host = Host::new();
            let (mut d, mut o, mut s) = ([0; 512], [0; 512], [0; 512]);
            let mut e = editor(
                &host,
                EditMode::ReadWrite,
                Buffers {
                    draft: &mut d,
                    original: &mut o,
                    staging: &mut s,
                },
            );
            e.create(0, b"New").unwrap();
            e.replace_contents(b"text").unwrap();
            e.begin_save().unwrap();
            if committed {
                host.borrow_mut().fault = Fault::DropCommit;
                e.save_next().unwrap();
                assert!(e.save_next().is_err() && e.is_uncertain());
            }
            let next = replacement(host.borrow().disk.sectors.clone());
            assert_eq!(e.replace_volume(connection(&next, EPOCH + 1)), Ok(()));
            assert!(!e.is_saving() && !e.is_conflicted());
            assert_eq!(e.is_dirty(), !committed);
            assert_eq!(e.draft().unwrap().contents, b"text");
            if !committed {
                assert_eq!(e.save(), Ok(SaveOutcome::Saved { revision: 1 }));
            }
        }
    });
}

fn large_stream_roundtrip_and_actual_volume_recovery_impl() {
    let host = Host::new();
    let mut draft = vec![0; volume_core::MAX_LENGTH];
    let mut original = draft.clone();
    let mut staging = draft.clone();
    let mut editor = editor(
        &host,
        EditMode::ReadWrite,
        Buffers {
            draft: &mut draft,
            original: &mut original,
            staging: &mut staging,
        },
    );
    editor.create(0, b"Large").unwrap();
    let content: Vec<_> = (0..volume_core::MAX_LENGTH)
        .map(|i| (i * 13) as u8)
        .collect();
    editor.replace_contents(&content).unwrap();
    assert_eq!(editor.save(), Ok(SaveOutcome::Saved { revision: 1 }));
    assert!(!editor.is_dirty());
    editor.open(0).unwrap();
    assert_eq!(editor.draft().unwrap().contents, content);
    assert_eq!(editor.metadata().unwrap().length, content.len());
    let mut list = [ListEntry::EMPTY; PER_DOMAIN];
    assert_eq!(editor.list(&mut list), Ok(1));
    assert_eq!(list[0].name_length, 5);
    let mut host = host.borrow_mut();
    let mut recovered = Table::EMPTY;
    table::recover(&mut host.disk, &mut recovered).unwrap();
    assert_eq!(&recovered, host.service.table());
    assert!(
        host.requests
            .iter()
            .filter(|h| h.operation == wire::APPEND)
            .count()
            > 400
    );
}

fn cancellation_retains_draft_and_never_publishes_commit_impl() {
    let host = Host::new();
    host.borrow_mut().seed(0, b"Before");
    let (mut d, mut o, mut s) = ([0; 1024], [0; 1024], [0; 1024]);
    let mut e = editor(
        &host,
        EditMode::ReadWrite,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    e.open(0).unwrap();
    e.replace_contents(&[4; 700]).unwrap();
    e.begin_save().unwrap();
    assert_eq!(
        e.save_next(),
        Ok(SaveProgress::Writing {
            completed: 160,
            total: 700
        })
    );
    assert_eq!(e.replace_contents(b"mutate"), Err(Error::Busy));
    e.cancel_save().unwrap();
    assert!(e.is_dirty());
    assert!(!e.is_saving());
    assert_eq!(host.borrow().service.table().entries[0].revision, 1);
    assert!(!host
        .borrow()
        .requests
        .iter()
        .any(|h| h.operation == wire::COMMIT));
    assert_eq!(e.save(), Ok(SaveOutcome::Saved { revision: 2 }));
}

fn stale_draft_has_no_automatic_retry_impl() {
    let host = Host::new();
    host.borrow_mut().seed(0, b"old");
    let (mut d, mut o, mut s) = ([0; 1024], [0; 1024], [0; 1024]);
    let mut e = editor(
        &host,
        EditMode::ReadWrite,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    e.open(0).unwrap();
    e.replace_contents(b"mine").unwrap();
    host.borrow_mut().seed(0, b"theirs");
    assert_eq!(e.save(), Err(Error::Conflict));
    let requests = host.borrow().requests.len();
    assert_eq!(e.save(), Err(Error::Conflict));
    assert_eq!(host.borrow().requests.len(), requests);
    assert_eq!(e.draft().unwrap().contents, b"mine");
    assert_eq!(e.draft().unwrap().loaded_revision, 1);
    e.discard_changes().unwrap();
    e.open(0).unwrap();
    assert_eq!(e.draft().unwrap().contents, b"theirs");
}

fn lost_commit_reply_is_uncertain_and_recovery_sees_actual_saved_bytes_impl() {
    let host = Host::new();
    host.borrow_mut().seed(0, b"old");
    let (mut d, mut o, mut s) = ([0; 512], [0; 512], [0; 512]);
    let mut e = editor(
        &host,
        EditMode::ReadWrite,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    e.open(0).unwrap();
    e.replace_contents(b"saved once").unwrap();
    host.borrow_mut().fault = Fault::DropCommit;
    assert!(matches!(
        e.save(),
        Err(Error::Interrupted {
            delivery: Delivery::Enqueued,
            ..
        })
    ));
    assert!(e.is_uncertain());
    assert!(e.is_closed());
    assert!(e.is_dirty());
    let requests = host.borrow().requests.len();
    assert_eq!(e.save(), Err(Error::Uncertain));
    assert_eq!(host.borrow().requests.len(), requests);
    assert_eq!(e.draft().unwrap().contents, b"saved once");
    let mut h = host.borrow_mut();
    let mut table = Table::EMPTY;
    table::recover(&mut h.disk, &mut table).unwrap();
    assert_eq!(table.entries[0].revision, 2);
    assert_eq!(table.entries[0].current.length, 10);
    assert_eq!(
        h.requests
            .iter()
            .filter(|r| r.operation == wire::COMMIT)
            .count(),
        1
    );
    assert_eq!(h.closed.len(), 2);
}

fn kernel_revocation_denies_next_save_and_preserves_draft_impl() {
    let host = Host::new();
    host.borrow_mut().seed(0, b"old");
    let (mut d, mut o, mut s) = ([0; 512], [0; 512], [0; 512]);
    let mut e = editor(
        &host,
        EditMode::ReadWrite,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    e.open(0).unwrap();
    e.replace_contents(b"keep").unwrap();
    let root = host.borrow().request_root;
    host.borrow_mut().engine.revoke(2, root).unwrap();
    assert!(matches!(
        e.save(),
        Err(Error::Interrupted {
            delivery: Delivery::NotEnqueued,
            ..
        })
    ));
    assert!(!e.is_uncertain());
    assert!(e.is_closed());
    assert_eq!(e.draft().unwrap().contents, b"keep");
    assert_eq!(host.borrow().service.table().entries[0].revision, 1);
}

fn malformed_envelopes_close_both_endpoints_and_keep_prior_document_impl() {
    for fault in [Fault::WrongTag, Fault::BadReply, Fault::CapReply] {
        let host = Host::new();
        host.borrow_mut().seed(0, b"prior");
        let (mut d, mut o, mut s) = ([0; 512], [0; 512], [0; 512]);
        let mut e = editor(
            &host,
            EditMode::ReadWrite,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        e.open(0).unwrap();
        host.borrow_mut().fault = fault;
        assert!(matches!(e.open(0), Err(Error::Protocol { .. })));
        assert_eq!(e.draft().unwrap().contents, b"prior");
        assert!(e.is_closed());
        assert_eq!(
            host.borrow().closed.len(),
            if matches!(fault, Fault::CapReply) {
                3
            } else {
                2
            }
        );
    }
}

fn partial_read_failure_preserves_previous_complete_document_impl() {
    let host = Host::new();
    host.borrow_mut().seed(0, b"prior");
    host.borrow_mut().seed(1, &[8; 600]);
    let (mut d, mut o, mut s) = ([0; 1024], [0; 1024], [0; 1024]);
    let mut e = editor(
        &host,
        EditMode::ReadWrite,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    e.open(0).unwrap();
    host.borrow_mut().fault = Fault::ShortRead;
    assert_eq!(e.open(1), Err(Error::Service(Status::Access)));
    assert_eq!(e.draft().unwrap().object, 0);
    assert_eq!(e.draft().unwrap().contents, b"prior");
}

fn bounds_and_readonly_checks_do_not_send_or_change_draft_impl() {
    let host = Host::new();
    host.borrow_mut().seed(0, b"prior");
    let (mut d, mut o, mut s) = ([0; 512], [0; 512], [0; 512]);
    let mut e = editor(
        &host,
        EditMode::ReadWrite,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    e.open(0).unwrap();
    let requests = host.borrow().requests.len();
    assert_eq!(e.replace_contents(&[0; 513]), Err(Error::ContentTooLarge));
    assert_eq!(e.replace_range(8..9, b"x"), Err(Error::InvalidRange));
    assert_eq!(e.rename_draft(b"a/b"), Err(Error::InvalidRequest));
    assert_eq!(e.save(), Ok(SaveOutcome::Unchanged { revision: 1 }));
    assert_eq!(host.borrow().requests.len(), requests);
    assert_eq!(e.draft().unwrap().contents, b"prior");
    drop(e);
    let mut e = editor(
        &host,
        EditMode::ReadOnly,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    e.open(0).unwrap();
    let requests = host.borrow().requests.len();
    assert_eq!(e.replace_contents(b"x"), Err(Error::ReadOnly));
    assert_eq!(e.save(), Err(Error::ReadOnly));
    assert_eq!(host.borrow().requests.len(), requests);
}

fn certain_data_io_failure_keeps_old_revision_and_local_edits_impl() {
    let host = Host::new();
    host.borrow_mut().seed(0, b"prior");
    let (mut d, mut o, mut s) = ([0; 1024], [0; 1024], [0; 1024]);
    let mut e = editor(
        &host,
        EditMode::ReadWrite,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    e.open(0).unwrap();
    e.replace_contents(&[9; 700]).unwrap();
    host.borrow_mut().disk.fail = true;
    assert_eq!(e.save(), Err(Error::Service(Status::Io)));
    assert!(e.is_dirty());
    assert!(!e.is_uncertain());
    assert_eq!(host.borrow().service.table().entries[0].revision, 1);
    host.borrow_mut().disk.fail = false;
    assert_eq!(e.save(), Ok(SaveOutcome::Saved { revision: 2 }));
}

fn run(test: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(test)
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn large_stream_roundtrip_and_actual_volume_recovery() {
    run(large_stream_roundtrip_and_actual_volume_recovery_impl);
}

#[test]
fn cancellation_retains_draft_and_never_publishes_commit() {
    run(cancellation_retains_draft_and_never_publishes_commit_impl);
}

#[test]
fn stale_draft_has_no_automatic_retry() {
    run(stale_draft_has_no_automatic_retry_impl);
}

#[test]
fn lost_commit_reply_is_uncertain_and_recovery_sees_actual_saved_bytes() {
    run(lost_commit_reply_is_uncertain_and_recovery_sees_actual_saved_bytes_impl);
}

#[test]
fn kernel_revocation_denies_next_save_and_preserves_draft() {
    run(kernel_revocation_denies_next_save_and_preserves_draft_impl);
}

#[test]
fn malformed_envelopes_close_both_endpoints_and_keep_prior_document() {
    run(malformed_envelopes_close_both_endpoints_and_keep_prior_document_impl);
}

#[test]
fn remount_refused_closes_endpoints_and_preserves_draft() {
    run(|| {
        let host = Host::new();
        host.borrow_mut().seed(0, b"prior");
        let (mut d, mut o, mut s) = ([0; 512], [0; 512], [0; 512]);
        let mut e = editor(
            &host,
            EditMode::ReadWrite,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        e.open(0).unwrap();
        e.replace_contents(b"keep").unwrap();
        host.borrow_mut().fault = Fault::RemountRefused;
        assert_eq!(e.save(), Err(Error::Service(Status::RemountRefused)));
        assert_eq!(e.draft().unwrap().contents, b"keep");
        assert!(e.is_closed());
        assert_eq!(host.borrow().closed.len(), 2);
        let requests = host.borrow().requests.len();
        assert_eq!(e.save(), Err(Error::Closed));
        assert_eq!(host.borrow().requests.len(), requests);
    });
}

#[test]
fn partial_read_failure_preserves_previous_complete_document() {
    run(partial_read_failure_preserves_previous_complete_document_impl);
}

#[test]
fn bounds_and_readonly_checks_do_not_send_or_change_draft() {
    run(bounds_and_readonly_checks_do_not_send_or_change_draft_impl);
}

#[test]
fn certain_data_io_failure_keeps_old_revision_and_local_edits() {
    run(certain_data_io_failure_keeps_old_revision_and_local_edits_impl);
}

#[test]
fn table_io_unknown_is_sticky_and_does_not_retry_after_discard() {
    run(|| {
        let host = Host::new();
        host.borrow_mut().seed(0, b"prior");
        let (mut d, mut o, mut s) = ([0; 512], [0; 512], [0; 512]);
        let mut e = editor(
            &host,
            EditMode::ReadWrite,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        e.open(0).unwrap();
        e.replace_contents(b"keep after error").unwrap();
        let writes = host.borrow().disk.writes;
        // Existing Service first writes the partial content sector, then the
        // table. Fail its first table write to exercise its real Unknown path.
        host.borrow_mut().disk.fail_write_at = Some(writes + 1);
        assert_eq!(e.save(), Err(Error::Service(Status::Unknown)));
        assert!(e.is_uncertain());
        assert!(e.is_closed());
        assert_eq!(e.draft().unwrap().contents, b"keep after error");
        e.discard_changes().unwrap();
        let requests = host.borrow().requests.len();
        assert_eq!(e.save(), Err(Error::Uncertain));
        assert_eq!(e.open(0), Err(Error::Uncertain));
        assert_eq!(e.metadata(), Err(Error::Uncertain));
        assert_eq!(host.borrow().requests.len(), requests);
        assert_eq!(host.borrow().service.table().entries[0].revision, 1);
    });
}

#[test]
fn malformed_commit_ack_never_marks_the_draft_saved() {
    run(|| {
        let host = Host::new();
        host.borrow_mut().seed(0, b"prior");
        let (mut d, mut o, mut s) = ([0; 512], [0; 512], [0; 512]);
        let mut e = editor(
            &host,
            EditMode::ReadWrite,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        e.open(0).unwrap();
        e.replace_contents(b"actual new").unwrap();
        e.begin_save().unwrap();
        assert_eq!(
            e.save_next(),
            Ok(SaveProgress::Writing {
                completed: 10,
                total: 10
            })
        );
        host.borrow_mut().fault = Fault::BadReply;
        assert!(matches!(e.save_next(), Err(Error::Protocol { .. })));
        assert!(e.is_uncertain());
        assert!(e.is_dirty());
        assert_eq!(e.draft().unwrap().loaded_revision, 1);
        assert_eq!(host.borrow().service.table().entries[0].revision, 2);
    });
}

#[test]
fn empty_document_rename_editing_and_foreign_selector() {
    run(|| {
        let host = Host::new();
        let (mut d, mut o, mut s) = ([0; 512], [0; 512], [0; 512]);
        let mut e = editor(
            &host,
            EditMode::ReadWrite,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        e.create(0, b"Empty").unwrap();
        assert!(e.is_dirty());
        assert_eq!(e.save(), Ok(SaveOutcome::Saved { revision: 1 }));
        assert!(!host
            .borrow()
            .requests
            .iter()
            .any(|h| h.operation == wire::APPEND));
        e.open(0).unwrap();
        assert!(e.draft().unwrap().contents.is_empty());
        e.rename_draft(b"Renamed").unwrap();
        e.replace_range(0..0, b"abc").unwrap();
        e.replace_range(1..2, b"XYZ").unwrap();
        assert_eq!(e.draft().unwrap().contents, b"aXYZc");
        e.discard_changes().unwrap();
        assert_eq!(e.draft().unwrap().name, b"Empty");
        e.rename_draft(b"Renamed").unwrap();
        assert_eq!(e.save(), Ok(SaveOutcome::Saved { revision: 2 }));
        e.open(0).unwrap();
        assert_eq!(e.draft().unwrap().name, b"Renamed");
        let requests = host.borrow().requests.len();
        assert_eq!(
            e.open(PER_DOMAIN as u64),
            Err(Error::Service(Status::Access))
        );
        assert_eq!(host.borrow().requests.len(), requests);
        assert_eq!(e.draft().unwrap().object, 0);
        e.replace_contents(b"retained").unwrap();
        e.begin_save().unwrap();
        e.close().unwrap();
        e.replace_contents(b"editable offline").unwrap();
        assert_eq!(e.draft().unwrap().contents, b"editable offline");
    });
}

struct IndependentPort {
    host: Rc<RefCell<Host>>,
    request_receive: u64,
    reply_send: u64,
}
impl Transport for IndependentPort {
    fn send(&mut self, endpoint: SendEndpoint, message: &Outgoing) -> Result<(), RuntimeError> {
        self.host
            .borrow_mut()
            .engine
            .send(
                1,
                endpoint.handle().raw(),
                &Message::decode(message.as_bytes()).unwrap(),
            )
            .map_err(|e| RuntimeError::Kernel(e.code() as i16))
    }
    fn receive(&mut self, endpoint: ReceiveEndpoint) -> Result<Received, RuntimeError> {
        let mut host = self.host.borrow_mut();
        let request = host
            .engine
            .receive(2, self.request_receive)
            .map_err(|e| RuntimeError::Kernel(e.code() as i16))?;
        let body: [u8; wire::SIZE] = request.data[..wire::SIZE].try_into().unwrap();
        host.requests.push(wire::header(&body));
        let h = &mut *host;
        let response = h
            .service
            .handle_for(0, request.sender_pid, &body, &mut h.disk);
        let mut message = Message::new();
        message.tag = upload::TAG;
        message.len = wire::SIZE as u32;
        message.data[..wire::SIZE].copy_from_slice(&response);
        host.engine.send(2, self.reply_send, &message).unwrap();
        let message = host
            .engine
            .receive(1, endpoint.handle().raw())
            .map_err(|e| RuntimeError::Kernel(e.code() as i16))?;
        Received::from_bytes(message.encode(), message.len as u64)
    }
    fn yield_now(&mut self) -> Result<(), RuntimeError> {
        Ok(())
    }
    fn close(&mut self, handle: Handle) -> Result<(), RuntimeError> {
        self.host
            .borrow_mut()
            .engine
            .close(1, handle.raw())
            .map_err(|e| RuntimeError::Kernel(e.code() as i16))
    }
}
fn independent_editor<'a>(
    host: &Rc<RefCell<Host>>,
    buffers: Buffers<'a>,
) -> DocumentSession<'a, IndependentPort> {
    let mut h = host.borrow_mut();
    let root = h.engine.create_endpoint(2).unwrap();
    let request_receive = h.engine.derive(2, root, capability_core::RECV).unwrap();
    let app_send = h.engine.bootstrap_delegate(2, root, 1, SEND).unwrap();
    let app_receive = h.engine.create_endpoint(1).unwrap();
    let reply_send = h
        .engine
        .bootstrap_delegate(1, app_receive, 2, SEND)
        .unwrap();
    let session = VolumeSession::new(
        IndependentPort {
            host: Rc::clone(host),
            request_receive,
            reply_send,
        },
        EPOCH,
        2,
        0,
        SendEndpoint::from_handle(Handle::from_raw(app_send).unwrap()),
        ReceiveEndpoint::from_handle(Handle::from_raw(app_receive).unwrap()),
        4,
    )
    .unwrap();
    DocumentSession::new(session, EditMode::ReadWrite, buffers).unwrap()
}

#[test]
fn independent_sessions_cannot_mix_upload_name_and_contents() {
    run(|| {
        let host = Host::new();
        host.borrow_mut().seed(0, b"old");
        let (mut ad, mut ao, mut ast) = ([0; 512], [0; 512], [0; 512]);
        let (mut bd, mut bo, mut bst) = ([0; 512], [0; 512], [0; 512]);
        let mut a = independent_editor(
            &host,
            Buffers {
                draft: &mut ad,
                original: &mut ao,
                staging: &mut ast,
            },
        );
        let mut b = independent_editor(
            &host,
            Buffers {
                draft: &mut bd,
                original: &mut bo,
                staging: &mut bst,
            },
        );
        a.open(0).unwrap();
        b.open(0).unwrap();
        a.rename_draft(b"NameA").unwrap();
        b.rename_draft(b"NameB").unwrap();
        a.replace_contents(b"AAAA").unwrap();
        b.replace_contents(b"BBBB").unwrap();
        a.begin_save().unwrap();
        assert_eq!(b.begin_save(), Err(Error::Service(Status::Busy)));
        assert!(b.is_dirty());
        assert_eq!(
            a.save_next(),
            Ok(SaveProgress::Writing {
                completed: 4,
                total: 4
            })
        );
        assert_eq!(a.save_next(), Ok(SaveProgress::Saved { revision: 2 }));
        let actual = host.borrow().service.table().entries[0].current;
        assert_eq!(&actual.name[..actual.name_length], b"NameA");
        assert!(!a.is_dirty());
        assert_eq!(b.save(), Err(Error::Conflict));
        assert_eq!(b.draft().unwrap().contents, b"BBBB");
    });
}

fn library_case(
    mode: EditMode,
    test: impl FnOnce(&Rc<RefCell<Host>>, &mut DocumentSession<'_, Port>),
) {
    let host = Host::new();
    host.borrow_mut().seed(0, b"first");
    let (mut d, mut o, mut s) = ([0; 1024], [0; 1024], [0; 1024]);
    let mut editor = editor(
        &host,
        mode,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    editor.open(0).unwrap();
    test(&host, &mut editor);
}

#[test]
fn library_collections_metadata_filters_and_empty_only_delete() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            assert_eq!(e.collection_stat(1).unwrap().revision, 0);
            assert_eq!(e.update_collection(1, 0, b"Home"), Ok(1));
            let c = e.collection_stat(1).unwrap();
            assert!(c.present);
            assert_eq!(c.name(), b"Home");
            assert_ne!(c.request_id, 0);
            assert_eq!(e.update_collection(1, 1, b"Projects"), Ok(2));
            assert_eq!(e.set_metadata(1, 0x12, 7, 1), Ok(2));
            assert_eq!(e.draft().unwrap().loaded_revision, 2);
            assert!(!e.is_dirty());
            assert_eq!(e.draft().unwrap().contents, b"first");
            let stat = e.metadata().unwrap();
            assert_eq!((stat.tags, stat.kind, stat.collection), (0x12, 7, 1));
            let mut entries = [ListEntry::EMPTY; PER_DOMAIN];
            assert_eq!(
                e.list_filtered(ListFilter::Uncollected, &mut entries),
                Ok(0)
            );
            assert_eq!(
                e.list_filtered(ListFilter::Collection(1), &mut entries),
                Ok(1)
            );
            assert_eq!((entries[0].object, entries[0].revision), (0, 2));
            assert_eq!(
                e.list_filtered(ListFilter::Collection(2), &mut entries),
                Ok(0)
            );
            assert_eq!(
                e.update_collection(1, 2, b""),
                Err(Error::Service(Status::Busy))
            );
            assert_eq!(e.set_metadata(2, 0x12, 7, 0), Ok(3));
            assert_eq!(e.update_collection(1, 2, b""), Ok(3));
            assert!(!e.collection_stat(1).unwrap().present);
            assert_eq!(
                host.borrow().service.table().entries[0].current.name_length,
                8
            );
        })
    });
}

#[test]
fn history_preview_is_read_only_and_restore_is_a_new_revision() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            e.rename_draft(b"Current name").unwrap();
            e.replace_contents(b"second").unwrap();
            assert_eq!(e.save(), Ok(SaveOutcome::Saved { revision: 2 }));
            let stat = e.metadata().unwrap();
            assert_eq!(stat.history[0].revision, 1);
            let writes = host.borrow().disk.writes;
            let mut preview = [0x55; 16];
            assert_eq!(e.read_history(2, 1, &mut preview), Ok(5));
            assert_eq!(&preview[..5], b"first");
            assert_eq!(&preview[5..], &[0x55; 11]);
            assert_eq!(host.borrow().disk.writes, writes);
            assert_eq!(e.draft().unwrap().contents, b"second");
            assert_eq!(e.draft().unwrap().name, b"Current name");
            assert_eq!(e.restore_history(2, 1), Ok(3));
            assert_eq!(e.draft().unwrap().loaded_revision, 3);
            assert_eq!(e.draft().unwrap().contents, b"first");
            assert_eq!(e.draft().unwrap().name, b"Document");
            assert!(!e.is_dirty());
            let stat = e.metadata().unwrap();
            assert_eq!(stat.history_count, 1);
            assert_eq!(stat.history[0].revision, 2);
            assert_eq!(e.read_history(3, 1, &mut preview), Ok(6));
            assert_eq!(&preview[..6], b"second");
            assert_eq!(e.save(), Ok(SaveOutcome::Unchanged { revision: 3 }));
        })
    });
}

#[test]
fn an_over_long_deleted_name_is_a_protocol_fault_not_a_panic() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            assert_eq!(e.delete(1), Ok(2));
            host.borrow_mut().fault = Fault::LongName;
            let mut deleted = [Deleted::EMPTY; PER_DOMAIN];
            assert!(matches!(
                e.deleted(&mut deleted),
                Err(Error::Protocol { .. })
            ));
            assert_eq!(deleted, [Deleted::EMPTY; PER_DOMAIN]);
            assert!(host
                .borrow()
                .requests
                .iter()
                .any(|h| { h.operation == wire::VERSION_STAT && h.name_length == 1 }));
        });
    });
}

#[test]
fn discovery_does_not_reserve_a_slot_against_another_writer() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            let slot = e.first_free_object().unwrap().unwrap();
            host.borrow_mut().seed(slot, b"other writer");
            assert_eq!(e.create_available(slot, b"New"), Err(Error::Conflict));
            assert_eq!(e.draft().unwrap().contents, b"first");
            e.open(slot).unwrap();
            assert_eq!(e.draft().unwrap().contents, b"other writer");
        });
    });
}

#[test]
fn free_slot_stops_at_the_first_gap_and_checks_the_domain_clock() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            host.borrow_mut().requests.clear();
            assert_eq!(e.first_free_object(), Ok(Some(1)));
            let requests: Vec<_> = host
                .borrow()
                .requests
                .iter()
                .map(|h| (h.operation, h.object))
                .collect();
            assert_eq!(
                requests,
                [
                    (wire::DOMAIN_STAT, 0),
                    (wire::STAT, 0),
                    (wire::STAT, 1),
                    (wire::DOMAIN_STAT, 0),
                ]
            );
            host.borrow_mut().fault = Fault::ConcurrentDelete;
            assert_eq!(e.first_free_object(), Err(Error::Conflict));
            assert_eq!(e.first_free_object(), Ok(Some(1)));
            for object in 1..PER_DOMAIN as u64 {
                host.borrow_mut().seed(object, b"taken");
            }
            // The deleted first slot is still recoverable.
            assert_eq!(e.first_free_object(), Ok(None));
            assert_eq!(e.draft().unwrap().contents, b"first");
        });
    });
}

#[test]
fn recovery_list_rejects_concurrent_delete_of_an_already_read_slot() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            host.borrow_mut().fault = Fault::ConcurrentDelete;
            let sentinel = Deleted {
                object: 9,
                revision: 1,
                deleted_at: 7,
                ..Deleted::EMPTY
            };
            let mut deleted = [sentinel; PER_DOMAIN];
            assert_eq!(e.deleted(&mut deleted), Err(Error::Conflict));
            assert_eq!(deleted, [sentinel; PER_DOMAIN]);
            assert_eq!(e.deleted(&mut deleted), Ok(1));
            assert_eq!((deleted[0].object, deleted[0].revision), (0, 2));
            assert!(!e.is_conflicted());
        });
    });
}

#[test]
fn recovery_rejects_live_revision_without_restore() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            host.borrow_mut().seed(0, b"second");
            let entry = Deleted {
                object: 0,
                revision: 2,
                deleted_at: 1,
                ..Deleted::EMPTY
            };
            assert_eq!(e.undelete(&entry), Err(Error::Conflict));
            assert!(!host
                .borrow()
                .requests
                .iter()
                .any(|r| r.operation == wire::RESTORE));
            assert_eq!(host.borrow().service.table().entries[0].revision, 2);
            assert!(!e.is_conflicted());
            assert_eq!(e.draft().unwrap().contents, b"first");
        });
    });
}

#[test]
fn a_document_opens_in_an_app_only_as_it_is_stored() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            host.borrow_mut().seed(1, b"other");
            let app = |object| {
                let h = &mut *host.borrow_mut();
                let stat = wire::encode(&wire::Header::new(wire::STAT, 1, EPOCH, object), &[]);
                let reply = h
                    .service
                    .handle_bound(0, Binding::Object(0), &stat, &mut h.disk);
                wire::header(&reply).status
            };
            assert_eq!(e.open_in_app(0, 1, 2, true), Err(Error::Conflict));
            assert!(!e.is_conflicted());
            assert_ne!(app(1), 0);
            assert_eq!(e.open_in_app(0, 1, 1, true), Ok(()));
            assert_eq!(app(1), 0);
            // Unsaved changes would not be in the document that the app reads.
            e.replace_contents(b"changed").unwrap();
            assert_eq!(e.open_in_app(0, 0, 1, true), Err(Error::UnsavedChanges));
            assert_eq!(app(1), 0);
            assert_eq!(e.save(), Ok(SaveOutcome::Saved { revision: 2 }));
            assert_eq!(e.open_in_app(0, 0, 2, false), Ok(()));
            // The app keeps the first one until it has saved it.
            assert_eq!((app(0), app(1)), (0, 0));
        });
    });
}

/// New endpoints after the old pair closed, as init hands them out.
fn renewed(host: &Rc<RefCell<Host>>) -> VolumeSession<Port> {
    let h = &mut *host.borrow_mut();
    h.fault = Fault::None;
    let send = h
        .engine
        .bootstrap_delegate(2, h.request_root, 1, SEND)
        .unwrap();
    let receive = h.engine.create_endpoint(1).unwrap();
    h.reply_send = h.engine.bootstrap_delegate(1, receive, 2, SEND).unwrap();
    VolumeSession::new(
        Port(Rc::clone(host)),
        EPOCH,
        2,
        0,
        SendEndpoint::from_handle(Handle::from_raw(send).unwrap()),
        ReceiveEndpoint::from_handle(Handle::from_raw(receive).unwrap()),
        4,
    )
    .unwrap()
}

#[test]
fn a_lost_save_result_is_settled_only_by_the_stored_bytes() {
    run(|| {
        // `first` again is a newer version with the loaded bytes.
        for other in [
            None,
            Some(b"from Files".as_slice()),
            Some(b"first"),
            Some(&[b'x'; 1025]),
        ] {
            library_case(EditMode::ReadWrite, |host, e| {
                e.replace_contents(b"mine").unwrap();
                host.borrow_mut().fault = Fault::DropCommit;
                assert!(e.save().is_err());
                assert_eq!(e.settle(), Err(Error::Closed));
                assert!(e.is_uncertain());
                if let Some(content) = other {
                    host.borrow_mut().seed(0, content);
                }
                e.reconnect(renewed(host));
                assert!(e.is_uncertain() && e.is_dirty());
                assert_eq!(e.save(), Err(Error::Uncertain));
                let result = e.settle();
                assert!(!e.is_uncertain());
                assert_eq!(e.draft().unwrap().contents, b"mine");
                if other.is_some() {
                    assert_eq!(result, Err(Error::Conflict));
                    assert!(e.is_dirty() && e.is_conflicted());
                    assert_eq!(e.save(), Err(Error::Conflict));
                } else {
                    assert_eq!(result, Ok(()));
                    assert!(!e.is_dirty());
                    assert_eq!(e.draft().unwrap().loaded_revision, 2);
                }
                let h = host.borrow();
                let commits = h.requests.iter().filter(|r| r.operation == wire::COMMIT);
                assert_eq!(commits.count(), 1);
            });
        }
    });
}

#[test]
fn settling_keeps_a_new_name_that_was_not_stored() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            e.rename_draft(b"new.txt").unwrap();
            assert_eq!(e.settle(), Ok(()));
            assert!(e.is_dirty());
            assert_eq!(e.draft().unwrap().name, b"new.txt");
            host.borrow_mut().fault = Fault::DropCommit;
            assert!(e.save().is_err());
            e.reconnect(renewed(host));
            assert_eq!(e.settle(), Ok(()));
            assert!(!e.is_dirty());
            assert_eq!(e.draft().unwrap().name, b"new.txt");
        });
    });
}

#[test]
fn new_endpoints_forget_the_version_read_over_the_old_ones() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            e.replace_contents(b"mine").unwrap();
            host.borrow_mut().seed(0, b"other");
            assert_eq!(e.save(), Err(Error::Conflict));
            e.view_stored().unwrap();
            e.reconnect(renewed(host));
            assert_eq!(e.keep_draft(), Err(Error::InvalidRequest));
            assert_eq!(e.draft().unwrap().contents, b"mine");
        });
    });
}

#[test]
fn an_equal_revision_with_other_bytes_is_a_conflict() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            let stamps = |e: &mut DocumentSession<'_, Port>| {
                let stat = e.metadata().unwrap();
                (stat.revision, stat.created)
            };
            let first = stamps(e);
            e.replace_contents(b"mine").unwrap();
            host.borrow_mut().service = Service::new(EPOCH, Table::EMPTY, false);
            host.borrow_mut().disk = MemoryDisk::new();
            host.borrow_mut().seed(0, b"other");
            // `created` counts commits, so it is equal here too.
            assert_eq!(stamps(e), first);
            assert_eq!(e.settle(), Err(Error::Conflict));
            assert_eq!(e.save(), Err(Error::Conflict));
            assert_eq!(e.draft().unwrap().contents, b"mine");
            // The loaded version is back, so nothing is in the way of a save.
            host.borrow_mut().service = Service::new(EPOCH, Table::EMPTY, false);
            host.borrow_mut().disk = MemoryDisk::new();
            host.borrow_mut().seed(0, b"first");
            assert_eq!(e.settle(), Ok(()));
            assert!(e.is_dirty() && !e.is_conflicted());
            assert_eq!(e.save(), Ok(SaveOutcome::Saved { revision: 2 }));
        });
    });
}

#[test]
fn settling_an_unsaved_draft_does_not_call_it_saved() {
    run(|| {
        library_case(EditMode::ReadWrite, |_, e| {
            e.replace_contents(b"mine").unwrap();
            assert_eq!(e.settle(), Ok(()));
            assert!(e.is_dirty());
            assert_eq!(e.draft().unwrap().contents, b"mine");
            e.begin_save().unwrap();
            assert_eq!(e.settle(), Err(Error::Busy));
            e.cancel_save().unwrap();
            assert_eq!(e.save(), Ok(SaveOutcome::Saved { revision: 2 }));
        });
    });
}

#[test]
fn a_refused_new_version_leaves_the_draft_and_its_conflict() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            e.replace_contents(b"mine").unwrap();
            host.borrow_mut().seed(0, b"from Files");
            assert_eq!(e.save(), Err(Error::Conflict));
            let refused = e.read_new(|bytes| Err::<(), _>(bytes.to_vec()));
            assert_eq!(refused, Ok(Err(b"from Files".to_vec())));
            assert_eq!(e.draft().unwrap().contents, b"mine");
            assert_eq!(e.draft().unwrap().loaded_revision, 1);
            assert_eq!(e.save(), Err(Error::Conflict));
            assert_eq!(e.read_new(|_| Ok::<_, ()>(7)), Ok(Ok(7)));
            assert_eq!(e.draft().unwrap().contents, b"from Files");
            assert!(!e.is_dirty() && !e.is_conflicted());
        });
    });
}

/// The conflict belongs to the draft. Without it, the other documents can be changed again.
#[test]
fn a_new_draft_given_up_after_a_conflict_blocks_no_other_document() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            e.create_available(1, b"Mine").unwrap();
            e.replace_contents(b"mine").unwrap();
            host.borrow_mut().seed(1, b"from another writer");
            assert_eq!(e.save(), Err(Error::Conflict));
            assert_eq!(e.delete_closed(0, 1), Err(Error::Conflict));
            e.discard_changes().unwrap();
            assert!(e.draft().is_none() && !e.is_conflicted());
            assert_eq!(e.delete_closed(0, 1), Ok(2));
        });
    });
}

/// The same when the document itself is closed instead of opened again.
#[test]
fn a_document_closed_after_a_conflict_blocks_no_other_document() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            e.replace_contents(b"mine").unwrap();
            host.borrow_mut().seed(0, b"from another writer");
            assert_eq!(e.save(), Err(Error::Conflict));
            e.discard_changes().unwrap();
            assert!(e.is_conflicted());
            e.release().unwrap();
            assert_eq!(e.delete_closed(0, 2), Ok(3));
        });
    });
}

#[test]
fn an_ended_right_reads_nothing_more() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            assert_eq!(e.open_in_app(0, 0, 1, true), Ok(()));
            let app = || {
                let h = &mut *host.borrow_mut();
                let stat = wire::encode(&wire::Header::new(wire::STAT, 1, EPOCH, 0), &[]);
                let binding = Binding::Object(0);
                let reply = h.service.handle_bound(0, binding, &stat, &mut h.disk);
                wire::header(&reply).status
            };
            assert_eq!(app(), 0);
            assert_eq!(e.end_in_app(0, 0, 1), Ok(()));
            assert_ne!(app(), 0);
        });
    });
}

#[test]
fn closed_documents_change_without_touching_the_open_one() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            host.borrow_mut().seed(0, b"open");
            host.borrow_mut().seed(1, b"closed");
            e.open(0).unwrap();
            let Ok(Slot::Stored(stat)) = e.slot(1) else {
                panic!()
            };
            let (r, content) = (stat.revision, stat.version_revision);
            // The open document and a stale revision are refused.
            let own = e.draft().unwrap().loaded_revision;
            assert_eq!(e.delete_closed(0, own), Err(Error::InvalidRequest));
            assert_eq!(e.rename_closed(1, r + 1, b"b"), Err(Error::Conflict));
            let beyond = e.read_piece(1, r, usize::MAX, &mut [0]);
            assert_eq!(beyond, Err(Error::InvalidRequest));
            assert_eq!(e.rename_closed(1, r, b""), Err(Error::InvalidRequest));
            assert_eq!(e.rename_closed(1, r, b"b"), Ok(r + 1));
            assert_eq!(e.delete_closed(1, r + 1), Ok(r + 2));
            let Ok(Slot::Deleted(d)) = e.slot(1) else {
                panic!()
            };
            // A new name does not change which revision wrote the content.
            assert_eq!(
                (d.name(), d.revision, d.content_revision),
                (&b"b"[..], r + 2, content)
            );
            let mut out = [0; 32];
            assert_eq!(
                e.read_deleted(&d, &mut out[..3]),
                Err(Error::ContentTooLarge)
            );
            assert_eq!(e.read_deleted(&d, &mut out), Ok(6));
            assert_eq!(&out[..6], b"closed");
            assert_eq!(e.draft().unwrap().contents, b"open");
            assert!(!e.is_conflicted() && !e.is_uncertain());
            e.create_over(&d).unwrap();
            e.replace_contents(b"again").unwrap();
            assert_eq!(e.save(), Ok(SaveOutcome::Saved { revision: r + 3 }));
            assert_eq!(e.create_over(&d), Err(Error::Conflict));
            assert_eq!(e.slot(2), Ok(Slot::Free));
        })
    });
}

#[test]
fn an_unread_document_can_only_be_replaced_at_its_exact_revision() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            host.borrow_mut().seed(0, b"unreadable");
            e.open(0).unwrap();
            let revision = e.draft().unwrap().loaded_revision;
            e.replace_contents(b"unsaved").unwrap();
            assert_eq!(e.open_unread(0, revision), Err(Error::UnsavedChanges));
            e.discard_changes().unwrap();
            assert_eq!(e.open_unread(0, revision - 1), Err(Error::Conflict));
            assert_eq!(e.draft().unwrap().contents, b"unreadable");
            let before = host.borrow().requests.len();
            e.open_unread(0, revision).unwrap();
            assert!(host.borrow().requests[before..]
                .iter()
                .all(|r| r.operation == wire::STAT));
            assert_eq!(e.draft().unwrap().contents, b"");
            // Nothing was replaced yet, so there is nothing to save.
            assert_eq!(e.save(), Ok(SaveOutcome::Unchanged { revision }));
            e.replace_contents(b"new").unwrap();
            let next = revision + 1;
            assert_eq!(e.save(), Ok(SaveOutcome::Saved { revision: next }));
            let mut old = [0; 32];
            let n = e.read_history(next, 1, &mut old).unwrap();
            assert_eq!(&old[..n], b"unreadable");
        })
    });
}

#[test]
fn restore_refuses_project_bytes_from_history_and_trash_without_writing() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            let project = b"BYUF\r\n\x1a\nPRV1\xff\xfe";
            host.borrow_mut().seed(0, project);
            host.borrow_mut().seed(0, b"BYUF notes");
            e.open(0).unwrap();
            let writes = host.borrow().disk.writes;
            assert_eq!(e.restore_history(3, 1), Err(Error::ProtectedProject));
            assert_eq!(host.borrow().disk.writes, writes);
            assert!(!e.is_uncertain() && !e.is_conflicted());
            assert_eq!(e.draft().unwrap().contents, b"BYUF notes");
            // Text that merely starts with the word stays restorable.
            assert_eq!(e.restore_history(3, 2), Ok(4));
            assert_eq!(e.restore_history(4, 1), Ok(5));
            assert_eq!(e.draft().unwrap().contents, b"BYUF notes");

            host.borrow_mut().seed(0, project);
            e.open(0).unwrap();
            assert_eq!(e.delete(6), Ok(7));
            let mut deleted = [Deleted::EMPTY; PER_DOMAIN];
            assert_eq!(e.deleted(&mut deleted), Ok(1));
            let writes = host.borrow().disk.writes;
            assert_eq!(e.undelete(&deleted[0]), Err(Error::ProtectedProject));
            assert_eq!(host.borrow().disk.writes, writes);
            assert!(!e.is_uncertain() && !e.is_conflicted());
            assert_eq!(e.deleted(&mut deleted), Ok(1));
            assert_eq!(deleted[0].revision, 7);
        })
    });
}

#[test]
fn delete_lists_undeletes_and_purges_recently_deleted() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            let mut deleted = [Deleted::EMPTY; PER_DOMAIN];
            assert_eq!(e.deleted(&mut deleted), Ok(0));
            assert_eq!(e.delete(1), Ok(2));
            assert!(e.draft().is_none());
            let mut list = [ListEntry::EMPTY; PER_DOMAIN];
            assert_eq!(e.list(&mut list), Ok(0));
            assert_eq!(e.deleted(&mut deleted), Ok(1));
            let first = deleted[0];
            assert_eq!(
                (first.object, first.revision, first.name()),
                (0, 2, &b"Document"[..])
            );
            assert_ne!(first.deleted_at, 0);
            assert_eq!(e.create_available(0, b"Replacement"), Err(Error::Conflict));
            assert!(e.draft().is_none());
            assert_eq!(e.undelete(&first), Ok(3));
            assert_eq!(e.draft().unwrap().contents, b"first");
            assert_eq!(e.draft().unwrap().name, b"Document");
            // A stale entry is a Conflict that leaves the loaded draft usable.
            assert_eq!(e.undelete(&first), Err(Error::Conflict));
            assert!(!e.is_conflicted());
            assert_eq!(e.delete(3), Ok(4));
            assert_eq!(e.purge(&first), Err(Error::Conflict));
            assert_eq!(e.deleted(&mut deleted), Ok(1));
            let second = deleted[0];
            assert_eq!(e.first_free_object(), Ok(Some(1)));
            assert_eq!(e.purge(&second), Ok(5));
            assert_eq!(e.first_free_object(), Ok(Some(0)));
            assert_eq!(e.create_available(0, b"Replacement"), Ok(()));
            assert_eq!(e.draft().unwrap().loaded_revision, 5);
            e.discard_changes().unwrap();
            assert!(matches!(
                e.purge(&Deleted {
                    revision: 5,
                    ..second
                }),
                Err(Error::NotFound { revision: 5, .. })
            ));
            assert_eq!(e.deleted(&mut deleted), Ok(0));
            assert!(matches!(
                e.undelete(&Deleted {
                    revision: 5,
                    ..second
                }),
                Err(Error::NotFound { .. })
            ));
            let host = host.borrow();
            let entry = &host.service.table().entries[0];
            assert!(!entry.present && entry.history_count == 0);
        })
    });
}

#[test]
fn delete_undelete_and_purge_refuse_before_any_request() {
    run(|| {
        library_case(EditMode::ReadOnly, |host, e| {
            let mut deleted = [Deleted::EMPTY; PER_DOMAIN];
            assert_eq!(e.deleted(&mut deleted), Ok(0));
            let sent = host.borrow().requests.len();
            let entry = Deleted {
                revision: 2,
                ..Deleted::EMPTY
            };
            assert_eq!(e.delete(1), Err(Error::ReadOnly));
            assert_eq!(e.delete_listed(&ListEntry::EMPTY), Err(Error::ReadOnly));
            assert_eq!(e.undelete(&entry), Err(Error::ReadOnly));
            assert_eq!(e.purge(&entry), Err(Error::ReadOnly));
            assert_eq!(host.borrow().requests.len(), sent);
        });
        library_case(EditMode::ReadWrite, |host, e| {
            e.replace_contents(b"unsaved").unwrap();
            let sent = host.borrow().requests.len();
            assert_eq!(e.delete(1), Err(Error::UnsavedChanges));
            assert_eq!(
                e.delete_listed(&ListEntry::EMPTY),
                Err(Error::UnsavedChanges)
            );
            assert_eq!(e.draft().unwrap().contents, b"unsaved");
            assert_eq!(host.borrow().requests.len(), sent);
            e.discard_changes().unwrap();
            // Another domain's slot never leaves the app.
            let foreign = Deleted {
                object: PER_DOMAIN as u64,
                revision: 2,
                ..Deleted::EMPTY
            };
            assert_eq!(e.undelete(&foreign), Err(Error::Service(Status::Access)));
            assert_eq!(e.purge(&foreign), Err(Error::Service(Status::Access)));
            assert_eq!(e.delete(0), Err(Error::Conflict));
            assert_eq!(host.borrow().requests.len(), sent);
            assert!(host.borrow().service.table().entries[0].present);
        })
    });
}

#[test]
fn listed_delete_checks_large_content_without_loading_it_into_the_editor() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            host.borrow_mut().seed(1, &[8; 1025]);
            let mut list = [ListEntry::EMPTY; PER_DOMAIN];
            assert_eq!(e.list(&mut list), Ok(2));
            assert_eq!(e.open(1), Err(Error::ContentTooLarge));
            host.borrow_mut().fault = Fault::StaleRead;
            assert_eq!(e.delete_listed(&list[1]), Err(Error::Conflict));
            assert_eq!(e.draft().unwrap().contents, b"first");
            assert!(!host
                .borrow()
                .requests
                .iter()
                .any(|h| h.operation == wire::DELETE));
            host.borrow_mut().fault = Fault::ShortRead;
            assert_eq!(
                e.delete_listed(&list[1]),
                Err(Error::Service(Status::Access))
            );
            assert_eq!(e.draft().unwrap().contents, b"first");
            assert!(host.borrow().service.table().entries[1].present);
            host.borrow_mut().fault = Fault::None;
            assert_eq!(e.delete_listed(&list[1]), Ok(2));
            assert!(e.draft().is_none());
            assert!(!host.borrow().service.table().entries[1].present);
        })
    });
}

#[test]
fn listed_delete_requires_the_exact_revision_and_never_opens_a_refused_row() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            let mut list = [ListEntry::EMPTY; PER_DOMAIN];
            assert_eq!(e.list(&mut list), Ok(1));
            let stale = ListEntry {
                revision: 0,
                ..list[0]
            };
            assert_eq!(e.delete_listed(&stale), Err(Error::Conflict));
            assert_eq!(e.draft().unwrap().loaded_revision, 1);
            e.release().unwrap();
            assert_eq!(e.delete_listed(&stale), Err(Error::Conflict));
            assert!(e.draft().is_none());
            assert!(host.borrow().service.table().entries[0].present);
            assert_eq!(e.delete_listed(&list[0]), Ok(2));
            assert!(e.draft().is_none());
        })
    });
}

#[test]
fn release_unloads_only_a_clean_idle_document_without_requests() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            let sent = host.borrow().requests.len();
            e.replace_contents(b"unsaved").unwrap();
            assert_eq!(e.release(), Err(Error::UnsavedChanges));
            assert_eq!(e.draft().unwrap().contents, b"unsaved");
            e.discard_changes().unwrap();
            assert_eq!(e.release(), Ok(()));
            assert!(e.draft().is_none() && !e.is_dirty());
            assert_eq!(e.release(), Ok(()));
            assert_eq!(host.borrow().requests.len(), sent);
            // Nothing loaded: a mutation needs a fresh open.
            assert_eq!(e.delete(1), Err(Error::NotLoaded));
        })
    });
}

#[test]
fn readonly_library_reads_but_never_mutates() {
    run(|| {
        library_case(EditMode::ReadOnly, |host, e| {
            let mut entries = [ListEntry::EMPTY; PER_DOMAIN];
            assert_eq!(e.list_filtered(ListFilter::All, &mut entries), Ok(1));
            assert!(!e.collection_stat(1).unwrap().present);
            let sent = host.borrow().requests.len();
            assert_eq!(e.update_collection(1, 0, b"Home"), Err(Error::ReadOnly));
            assert_eq!(e.set_metadata(1, 0, 0, 0), Err(Error::ReadOnly));
            assert_eq!(e.restore_history(1, 1), Err(Error::ReadOnly));
            assert_eq!(host.borrow().requests.len(), sent);
            assert_eq!(e.draft().unwrap().loaded_revision, 1);
            assert!(!e.is_dirty());
            host.borrow_mut().seed(0, b"second");
            e.open(0).unwrap();
            let mut preview = [0; 16];
            assert_eq!(e.read_history(2, 1, &mut preview), Ok(5));
            assert_eq!(&preview[..5], b"first");
        })
    });
}

#[test]
fn library_mutations_preserve_dirty_draft_and_async_upload() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            e.replace_contents(b"draft retained").unwrap();
            let sent = host.borrow().requests.len();
            assert_eq!(
                e.update_collection(1, 0, b"Home"),
                Err(Error::UnsavedChanges)
            );
            assert_eq!(e.set_metadata(1, 0, 0, 0), Err(Error::UnsavedChanges));
            assert_eq!(e.restore_history(1, 1), Err(Error::UnsavedChanges));
            assert_eq!(host.borrow().requests.len(), sent);
            e.begin_save().unwrap();
            let sent = host.borrow().requests.len();
            let mut preview = [0; 16];
            assert_eq!(e.update_collection(1, 0, b"Home"), Err(Error::Busy));
            assert_eq!(e.set_metadata(1, 0, 0, 0), Err(Error::Busy));
            assert_eq!(e.restore_history(1, 1), Err(Error::Busy));
            assert_eq!(e.read_history(1, 1, &mut preview), Err(Error::Busy));
            assert_eq!(e.collection_stat(1), Err(Error::Busy));
            assert_eq!(host.borrow().requests.len(), sent);
            assert!(e.is_saving());
            assert_eq!(e.draft().unwrap().contents, b"draft retained");
            e.cancel_save().unwrap();
            assert_eq!(e.draft().unwrap().contents, b"draft retained");
            assert!(e.is_dirty());
        })
    });
}

#[test]
fn stale_metadata_cas_is_sticky_without_automatic_retry() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            host.borrow_mut().seed(0, b"other editor");
            assert_eq!(e.set_metadata(1, 42, 0, 0), Err(Error::Conflict));
            assert!(e.is_conflicted());
            assert_eq!(e.draft().unwrap().contents, b"first");
            assert_eq!(e.draft().unwrap().loaded_revision, 1);
            let sent = host.borrow().requests.len();
            assert_eq!(e.set_metadata(1, 42, 0, 0), Err(Error::Conflict));
            assert_eq!(e.update_collection(1, 0, b"Home"), Err(Error::Conflict));
            assert_eq!(host.borrow().requests.len(), sent);
            e.open(0).unwrap();
            assert_eq!(e.draft().unwrap().contents, b"other editor");
            assert_eq!(e.set_metadata(2, 42, 0, 0), Ok(3));
        })
    });
}

/// Apps and the project service have a domain; the settings domain and
/// numbers past the last one are not for this client.
#[test]
fn session_domains_exclude_settings() {
    run(|| {
        let host = Host::new();
        let (send, receive) = (host.borrow().app_send, host.borrow().app_receive);
        let open = |domain| {
            VolumeSession::new(
                Port(Rc::clone(&host)),
                EPOCH,
                2,
                domain,
                SendEndpoint::from_handle(Handle::from_raw(send).unwrap()),
                ReceiveEndpoint::from_handle(Handle::from_raw(receive).unwrap()),
                4,
            )
            .map(|_| ())
        };
        assert_eq!([0, 1, 3].map(open), [Ok(()); 3]);
        assert_eq!([2, 4].map(open), [Err(Error::InvalidConfiguration); 2]);
    });
}

#[test]
fn library_invalid_indices_revisions_and_domain_do_not_publish() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            let sent = host.borrow().requests.len();
            let mut entries = [ListEntry::EMPTY; PER_DOMAIN];
            let mut preview = [0x55; 16];
            assert_eq!(
                e.list_filtered(ListFilter::Collection(0), &mut entries),
                Err(Error::InvalidRequest)
            );
            assert_eq!(e.collection_stat(0), Err(Error::InvalidRequest));
            assert_eq!(
                e.collection_stat(volume_core::COLLECTIONS + 1),
                Err(Error::InvalidRequest)
            );
            assert_eq!(
                e.update_collection(1, u64::MAX, b"Home"),
                Err(Error::InvalidRequest)
            );
            assert_eq!(
                e.update_collection(1, 0, b"bad/name"),
                Err(Error::InvalidRequest)
            );
            assert_eq!(e.set_metadata(2, 0, 0, 0), Err(Error::Conflict));
            assert_eq!(
                e.set_metadata(u64::MAX, 0, 0, 0),
                Err(Error::InvalidRequest)
            );
            assert_eq!(e.set_metadata(1, 0, 0, 255), Err(Error::InvalidRequest));
            assert_eq!(
                e.read_history(1, 0, &mut preview),
                Err(Error::InvalidRequest)
            );
            assert_eq!(
                e.restore_history(1, volume_core::HISTORY + 1),
                Err(Error::InvalidRequest)
            );
            assert_eq!(
                e.open(PER_DOMAIN as u64),
                Err(Error::Service(Status::Access))
            );
            assert_eq!(host.borrow().requests.len(), sent);
            assert_eq!(preview, [0x55; 16]);
            assert_eq!(e.draft().unwrap().contents, b"first");
        })
    });
}

#[test]
fn legacy_hidden_history_is_not_a_free_slot() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            e.delete(1).unwrap();
            host.borrow_mut().fault = Fault::LegacyNames;
            assert_eq!(e.create_available(0, b"Replacement"), Err(Error::Conflict));
            assert!(e.draft().is_none());
            let host = host.borrow();
            let probe = host.requests.last().unwrap();
            assert_eq!(
                (probe.operation, probe.name_length, probe.aux),
                (wire::READ, 1, volume_core::MAX_LENGTH as u64)
            );
            assert_eq!(host.service.table().entries[0].history_count, 1);
        });
    });
}

#[test]
fn a_lost_acknowledgement_never_repeats_a_delete_restore_or_purge() {
    run(|| {
        for operation in [wire::DELETE, wire::RESTORE, wire::PURGE] {
            library_case(EditMode::ReadWrite, |host, e| {
                let mut rows = [Deleted::EMPTY; PER_DOMAIN];
                if operation != wire::DELETE {
                    e.delete(1).unwrap();
                    assert_eq!(e.deleted(&mut rows), Ok(1));
                }
                host.borrow_mut().fault = Fault::DropMutation;
                let apply = |session: &mut DocumentSession<'_, _>| match operation {
                    wire::DELETE => session.delete(1),
                    wire::RESTORE => session.undelete(&rows[0]),
                    _ => session.purge(&rows[0]),
                };
                assert!(matches!(
                    apply(e),
                    Err(Error::Interrupted {
                        delivery: Delivery::Enqueued,
                        ..
                    })
                ));
                assert!(e.is_uncertain() && e.is_closed());
                let sent = host.borrow().requests.len();
                assert_eq!(apply(e), Err(Error::Uncertain));
                let host = host.borrow();
                assert_eq!(host.requests.len(), sent);
                assert_eq!(
                    host.service.table().entries[0].revision,
                    if operation == wire::DELETE { 2 } else { 3 }
                );
            });
        }
    });
}

#[test]
fn dropped_library_mutation_replies_are_uncertain_and_never_retried() {
    run(|| {
        for operation in [wire::META, wire::COLLECTION, wire::RESTORE] {
            library_case(EditMode::ReadWrite, |host, e| {
                let expected = if operation == wire::RESTORE {
                    e.replace_contents(b"second").unwrap();
                    e.save().unwrap();
                    2
                } else {
                    1
                };
                let prior = e.draft().unwrap().contents.to_vec();
                host.borrow_mut().fault = Fault::DropMutation;
                let error = match operation {
                    wire::META => e.set_metadata(expected, 42, 0, 0),
                    wire::COLLECTION => e.update_collection(1, 0, b"Home"),
                    _ => e.restore_history(expected, 1),
                }
                .unwrap_err();
                assert!(matches!(
                    error,
                    Error::Interrupted {
                        delivery: Delivery::Enqueued,
                        ..
                    }
                ));
                assert!(e.is_uncertain());
                assert!(e.is_closed());
                assert_eq!(e.draft().unwrap().contents, prior);
                assert_eq!(e.draft().unwrap().loaded_revision, expected);
                let sent = host.borrow().requests.len();
                e.discard_changes().unwrap();
                assert_eq!(e.set_metadata(expected, 42, 0, 0), Err(Error::Uncertain));
                assert_eq!(e.update_collection(1, 0, b"Home"), Err(Error::Uncertain));
                assert_eq!(e.restore_history(expected, 1), Err(Error::Uncertain));
                assert_eq!(host.borrow().requests.len(), sent);
                let host = host.borrow();
                if operation == wire::COLLECTION {
                    assert!(host.service.table().collection(0, 1).present);
                } else {
                    assert_eq!(host.service.table().entries[0].revision, expected + 1);
                }
                assert_eq!(host.closed.len(), 2);
            });
        }
    });
}

#[test]
fn library_wrong_domain_or_malformed_mutation_reply_is_not_success() {
    run(|| {
        for fault in [Fault::WrongObject, Fault::BadReply, Fault::CapReply] {
            library_case(EditMode::ReadWrite, |host, e| {
                host.borrow_mut().fault = fault;
                assert!(matches!(
                    e.set_metadata(1, 42, 0, 0),
                    Err(Error::Protocol { .. })
                ));
                assert!(e.is_uncertain());
                assert!(e.is_closed());
                assert_eq!(e.draft().unwrap().loaded_revision, 1);
                assert_eq!(e.draft().unwrap().contents, b"first");
                assert_eq!(host.borrow().service.table().entries[0].revision, 2);
            });
        }
    });
}

/// Two services may answer on one endpoint. A late answer of the other one is
/// dropped with its capability and never ends the session; when only the
/// other one answers, the outcome stays unknown.
#[test]
fn answers_of_another_process_are_dropped() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            host.borrow_mut().fault = Fault::LatePeer;
            let closed = host.borrow().closed.len();
            e.set_metadata(1, 42, 0, 0).unwrap();
            assert!(!e.is_closed() && !e.is_uncertain());
            let host = host.borrow();
            assert_eq!(host.service.table().entries[0].revision, 2);
            assert!(host.closed.len() > closed);
        });
        library_case(EditMode::ReadWrite, |host, e| {
            host.borrow_mut().fault = Fault::WrongPeer;
            assert!(matches!(
                e.set_metadata(1, 42, 0, 0),
                Err(Error::Interrupted {
                    delivery: Delivery::Enqueued,
                    ..
                })
            ));
            assert!(e.is_uncertain() && e.is_closed());
        });
    });
}

#[test]
fn library_pre_enqueue_timeout_does_not_claim_publication_or_retry() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            host.borrow_mut().fault = Fault::BeforeEnqueue;
            let sent = host.borrow().requests.len();
            assert!(matches!(
                e.set_metadata(1, 0, 0, 0),
                Err(Error::Interrupted {
                    delivery: Delivery::NotEnqueued,
                    ..
                })
            ));
            assert!(!e.is_uncertain());
            assert!(e.is_closed());
            assert_eq!(e.set_metadata(1, 0, 0, 0), Err(Error::Closed));
            assert_eq!(host.borrow().requests.len(), sent);
            assert_eq!(host.borrow().service.table().entries[0].revision, 1);
        })
    });
}

#[test]
fn library_service_crash_after_enqueue_blocks_all_mutations() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            host.borrow_mut().fault = Fault::CrashOnReceive;
            assert!(matches!(
                e.set_metadata(1, 0, 0, 0),
                Err(Error::Interrupted {
                    delivery: Delivery::Enqueued,
                    ..
                })
            ));
            assert!(e.is_uncertain());
            assert!(e.is_closed());
            assert_eq!(e.draft().unwrap().contents, b"first");
            assert_eq!(e.set_metadata(1, 0, 0, 0), Err(Error::Uncertain));
        })
    });
}

#[test]
fn acknowledged_restore_with_failed_refresh_retains_old_draft_and_blocks_save() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            e.replace_contents(b"second").unwrap();
            e.save().unwrap();
            host.borrow_mut().fault = Fault::RefreshRead;
            assert_eq!(
                e.restore_history(2, 1),
                Err(Error::CommittedRefreshFailed { revision: 3 })
            );
            assert!(!e.is_uncertain());
            assert!(e.is_conflicted());
            assert_eq!(e.draft().unwrap().contents, b"second");
            assert_eq!(e.draft().unwrap().loaded_revision, 2);
            assert_eq!(host.borrow().service.table().entries[0].revision, 3);
            let sent = host.borrow().requests.len();
            assert_eq!(e.save(), Err(Error::Conflict));
            assert_eq!(e.restore_history(2, 1), Err(Error::Conflict));
            assert_eq!(host.borrow().requests.len(), sent);
            host.borrow_mut().fault = Fault::None;
            e.open(0).unwrap();
            assert_eq!(e.draft().unwrap().contents, b"first");
            assert_eq!(e.draft().unwrap().loaded_revision, 3);
        })
    });
}

#[test]
fn history_preview_keeps_dirty_draft_and_failed_read_keeps_output() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            e.replace_contents(b"second").unwrap();
            e.save().unwrap();
            e.rename_draft(b"Unsaved title").unwrap();
            e.replace_contents(b"unsaved work").unwrap();
            let writes = host.borrow().disk.writes;
            let mut preview = [0x55; 16];
            assert_eq!(e.read_history(2, 1, &mut preview), Ok(5));
            assert_eq!(e.draft().unwrap().name, b"Unsaved title");
            assert_eq!(e.draft().unwrap().contents, b"unsaved work");
            assert!(e.is_dirty());
            assert_eq!(host.borrow().disk.writes, writes);
        });
        library_case(EditMode::ReadWrite, |host, e| {
            host.borrow_mut().seed(0, &[4; 500]);
            e.open(0).unwrap();
            e.replace_contents(&[7; 500]).unwrap();
            e.save().unwrap();
            let expected = e.draft().unwrap().loaded_revision;
            let mut preview = [0x55; 600];
            assert_eq!(
                e.read_history(expected, 1, &mut preview[..20]),
                Err(Error::ContentTooLarge)
            );
            assert_eq!(preview, [0x55; 600]);
            host.borrow_mut().fault = Fault::ShortRead;
            assert_eq!(
                e.read_history(expected, 1, &mut preview),
                Err(Error::Service(Status::Access))
            );
            assert_eq!(preview, [0x55; 600]);
            assert_eq!(e.draft().unwrap().contents, &[7; 500]);
            assert_eq!(e.draft().unwrap().loaded_revision, expected);
        });
    });
}

#[test]
fn stale_history_selection_cannot_restore_a_different_current_revision() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            e.replace_contents(b"second").unwrap();
            e.save().unwrap();
            host.borrow_mut().seed(0, b"third");
            let sent = host.borrow().requests.len();
            assert_eq!(e.restore_history(2, 1), Err(Error::Conflict));
            assert!(e.is_conflicted());
            assert_eq!(host.borrow().requests.len(), sent + 1); // STAT only
            assert!(!host.borrow().requests[sent..]
                .iter()
                .any(|h| h.operation == wire::RESTORE));
            assert_eq!(e.draft().unwrap().contents, b"second");
            assert_eq!(host.borrow().service.table().entries[0].revision, 3);
        })
    });
}

#[test]
fn filtered_list_never_publishes_a_partial_or_cross_generation_result() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            for object in 1..PER_DOMAIN as u64 {
                host.borrow_mut().seed(object, b"other");
            }
            let mut entries = [ListEntry::EMPTY; PER_DOMAIN];
            entries[0].revision = 99;
            let before = entries;
            host.borrow_mut().fault = Fault::ChangedListClock;
            assert_eq!(
                e.list_filtered(ListFilter::Uncollected, &mut entries),
                Err(Error::Conflict)
            );
            assert_eq!(entries, before);
            assert!(!e.is_closed());
            host.borrow_mut().fault = Fault::WrongObject;
            assert!(matches!(
                e.list_filtered(ListFilter::All, &mut entries),
                Err(Error::Protocol { .. })
            ));
            assert_eq!(entries, before);
            assert!(e.is_closed());
            assert_eq!(e.draft().unwrap().contents, b"first");
        })
    });
}

#[test]
fn missing_collection_and_stale_collection_cas_preserve_the_document() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            assert_eq!(
                e.set_metadata(1, 42, 0, 1),
                Err(Error::Service(Status::Range))
            );
            assert_eq!(e.draft().unwrap().loaded_revision, 1);
            assert_eq!(e.update_collection(1, 0, b"Home"), Ok(1));
            assert_eq!(e.update_collection(1, 0, b"Replaced"), Err(Error::Conflict));
            let sent = host.borrow().requests.len();
            assert_eq!(e.update_collection(1, 0, b"Replaced"), Err(Error::Conflict));
            assert_eq!(host.borrow().requests.len(), sent);
            assert_eq!(e.collection_stat(1).unwrap().name(), b"Home");
            assert_eq!(e.draft().unwrap().contents, b"first");
            assert_eq!(e.draft().unwrap().loaded_revision, 1);
            assert_eq!(host.borrow().service.table().entries[0].collection, 0);
        })
    });
}

#[test]
fn writable_app_cannot_bypass_readonly_volume_service() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            e.replace_contents(b"second").unwrap();
            e.save().unwrap();
            let table = *host.borrow().service.table();
            host.borrow_mut().service = Service::new(EPOCH, table, true);
            let writes = host.borrow().disk.writes;
            assert_eq!(
                e.set_metadata(2, 42, 0, 0),
                Err(Error::Service(Status::Access))
            );
            assert_eq!(
                e.update_collection(1, 0, b"Home"),
                Err(Error::Service(Status::Access))
            );
            assert_eq!(e.restore_history(2, 1), Err(Error::Service(Status::Access)));
            assert_eq!(host.borrow().disk.writes, writes);
            assert_eq!(e.draft().unwrap().contents, b"second");
            assert_eq!(e.draft().unwrap().loaded_revision, 2);
            assert!(!e.is_dirty());
            assert!(!e.is_uncertain());
        })
    });
}

#[test]
fn collection_table_io_failure_is_unknown_without_retry() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            let writes = host.borrow().disk.writes;
            host.borrow_mut().disk.fail_write_at = Some(writes);
            assert_eq!(
                e.update_collection(1, 0, b"Home"),
                Err(Error::Service(Status::Unknown))
            );
            assert!(e.is_uncertain());
            assert!(e.is_closed());
            assert_eq!(e.draft().unwrap().contents, b"first");
            assert_eq!(e.draft().unwrap().loaded_revision, 1);
            let sent = host.borrow().requests.len();
            assert_eq!(e.update_collection(1, 0, b"Home"), Err(Error::Uncertain));
            assert_eq!(host.borrow().requests.len(), sent);
        })
    });
}

/// The text of an object as a fresh session reads it from the volume.
fn stored(host: &Rc<RefCell<Host>>, object: u64) -> Vec<u8> {
    let (mut d, mut o, mut s) = ([0; 64], [0; 64], [0; 64]);
    let mut e = editor(
        host,
        EditMode::ReadOnly,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    e.open(object).unwrap();
    e.draft().unwrap().contents.to_vec()
}

/// The draft "mine" of revision 1 meets revision 2 "theirs", named "Reis".
fn conflicted(check: fn(&Rc<RefCell<Host>>, &mut DocumentSession<'_, Port>)) {
    run(move || {
        let host = Host::new();
        host.borrow_mut().seed(0, b"base");
        let (mut d, mut o, mut s) = ([0; 64], [0; 64], [0; 64]);
        let (mut d2, mut o2, mut s2) = ([0; 64], [0; 64], [0; 64]);
        let mut e = editor(
            &host,
            EditMode::ReadWrite,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        e.open(0).unwrap();
        e.replace_contents(b"mine").unwrap();
        // Nothing to decide before the stored version was read.
        assert_eq!(e.keep_draft(), Err(Error::InvalidRequest));
        assert_eq!(e.use_stored(), Err(Error::InvalidRequest));
        let mut other = editor(
            &host,
            EditMode::ReadWrite,
            Buffers {
                draft: &mut d2,
                original: &mut o2,
                staging: &mut s2,
            },
        );
        other.open(0).unwrap();
        other.replace_contents(b"theirs").unwrap();
        other.rename_draft(b"Reis").unwrap();
        other.save().unwrap();
        assert_eq!(e.save(), Err(Error::Conflict));
        let writes = host.borrow().disk.writes;
        assert_eq!(e.view_stored(), Ok(2));
        assert_eq!(e.viewed_history(), Some("theirs"));
        assert_eq!(e.stored_name(), Some(&b"Reis"[..]));
        assert_eq!(e.draft().unwrap().contents, b"mine");
        // Looking decides nothing: the save stays refused.
        assert_eq!(e.save(), Err(Error::Conflict));
        assert_eq!(host.borrow().disk.writes, writes);
        check(&host, &mut e);
        drop(e);
        assert_eq!(s, [0; 64]);
    });
}

#[test]
fn keeping_the_draft_puts_it_on_top_of_the_version_that_was_read() {
    conflicted(|host, e| {
        e.keep_draft().unwrap();
        assert!(e.is_dirty() && !e.is_conflicted());
        assert_eq!(e.viewed_history(), None);
        // The name was not changed here, so the other rename stays.
        assert_eq!(e.draft().unwrap().name, b"Reis");
        assert_eq!(e.keep_draft(), Err(Error::InvalidRequest));
        e.save().unwrap();
        assert_eq!(stored(host, 0), b"mine");
        let mut text = [0; 64];
        let version = e.read_history_prefix(3, 1, &mut text).unwrap();
        assert_eq!(&text[..version.copied], b"theirs");
        e.forget_history();
    });
}

#[test]
fn a_still_newer_version_refuses_the_kept_draft() {
    conflicted(|host, e| {
        let (mut d, mut o, mut s) = ([0; 64], [0; 64], [0; 64]);
        let mut other = editor(
            host,
            EditMode::ReadWrite,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        other.open(0).unwrap();
        other.replace_contents(b"newest").unwrap();
        other.save().unwrap();
        e.keep_draft().unwrap();
        assert_eq!(e.save(), Err(Error::Conflict));
        assert_eq!(stored(host, 0), b"newest");
        assert_eq!(e.draft().unwrap().contents, b"mine");
        assert_eq!(e.view_stored(), Ok(3));
        assert_eq!(e.viewed_history(), Some("newest"));
        e.forget_history();
    });
}

#[test]
fn using_the_stored_version_replaces_the_draft_without_a_write() {
    conflicted(|host, e| {
        let writes = host.borrow().disk.writes;
        e.use_stored().unwrap();
        assert!(!e.is_dirty() && !e.is_conflicted());
        let draft = e.draft().unwrap();
        assert_eq!(
            (draft.contents, draft.name, draft.loaded_revision),
            (&b"theirs"[..], &b"Reis"[..], 2)
        );
        assert_eq!(host.borrow().disk.writes, writes);
    });
}

#[test]
fn keeping_both_makes_a_new_document_and_leaves_the_stored_one_alone() {
    conflicted(|host, e| {
        // An occupied slot is refused and the draft stays with its document.
        assert_eq!(e.keep_both(0, b"Mine"), Err(Error::Conflict));
        assert_eq!(e.draft().unwrap().contents, b"mine");
        assert_eq!(e.viewed_history(), Some("theirs"));
        e.keep_both(1, b"Mine").unwrap();
        assert!(e.is_dirty() && !e.is_conflicted());
        assert_eq!(e.draft().unwrap().contents, b"mine");
        e.save().unwrap();
        assert_eq!(stored(host, 1), b"mine");
        assert_eq!(stored(host, 0), b"theirs");
        assert_eq!(host.borrow().service.table().entries[0].revision, 2);
    });
}

#[test]
fn a_copy_that_is_given_up_puts_its_document_back_without_a_request() {
    run(|| {
        let host = Host::new();
        host.borrow_mut().seed(0, b"first");
        let (mut d, mut o, mut s) = ([0; 64], [0; 64], [0; 64]);
        let mut e = editor(
            &host,
            EditMode::ReadWrite,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        e.open(0).unwrap();
        assert!(!e.is_copy() && !e.discard_copy());
        e.keep_both(1, b"Copy").unwrap();
        e.begin_save().unwrap();
        assert!(!e.discard_copy(), "not under a running save");
        e.cancel_save().unwrap();
        let requests = host.borrow().requests.len();
        assert!(e.discard_copy() && !e.is_copy() && !e.is_dirty());
        assert_eq!(e.draft().unwrap().contents, b"first");
        assert_eq!(e.draft().unwrap().loaded_revision, 1);
        assert_eq!(host.borrow().requests.len(), requests);

        // A copy that is thrown away can not be given up later.
        e.keep_both(1, b"Copy").unwrap();
        e.discard_changes().unwrap();
        assert!(!e.is_copy() && !e.discard_copy() && e.draft().is_none());
        e.open(0).unwrap();

        // A saved copy is a document of its own, and changed text is no copy.
        e.keep_both(1, b"Copy").unwrap();
        e.save().unwrap();
        assert!(!e.is_copy() && !e.discard_copy());
        assert_eq!(stored(&host, 1), b"first");
        e.replace_range(0..5, b"other").unwrap();
        e.keep_both(2, b"Third").unwrap();
        assert!(!e.is_copy());
    });
}

#[test]
fn a_restorable_version_tells_its_name_and_leaves_no_text_behind() {
    run(|| {
        let host = Host::new();
        host.borrow_mut().seed(0, b"earlier");
        let (mut d, mut o, mut s) = ([0; 64], [0; 64], [0; 64]);
        let mut e = editor(
            &host,
            EditMode::ReadWrite,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        e.open(0).unwrap();
        e.rename_draft(b"Reis").unwrap();
        e.save().unwrap();
        let writes = host.borrow().disk.writes;
        let mut name = [0; NAME];
        assert_eq!(e.history_name(2, 1, &mut name), Some(8));
        assert_eq!(&name[..8], b"Document");
        assert_eq!(e.history_name(2, 0, &mut name), None);
        assert_eq!(e.history_name(2, (1 << 32) + 1, &mut name), None);
        // No such version, and a file that changed: not known, nothing broken.
        assert_eq!(e.history_name(2, 2, &mut name), None);
        assert_eq!(e.history_name(1, 1, &mut name), None);
        e.read_history_prefix(2, 1, &mut []).unwrap();
        assert_eq!(e.viewed_history(), Some("earlier"));
        // A failed read of another version drops the one that was shown.
        assert!(e.read_history_prefix(2, 2, &mut []).is_err());
        assert_eq!(e.viewed_history(), None);
        assert_eq!(host.borrow().disk.writes, writes);
        // Opening the same revision again ends the view as well.
        e.read_history_prefix(2, 1, &mut []).unwrap();
        e.open(0).unwrap();
        assert_eq!(e.viewed_history(), None);
        e.read_history_prefix(2, 1, &mut []).unwrap();
        e.forget_history();
        drop(e);
        assert_eq!(s, [0; 64]);
    });
}

#[test]
fn verified_history_prefix_uses_existing_staging_and_labels_truncation() {
    run(|| {
        let host = Host::new();
        let historic = "een rustige reis langs de kust. ".repeat(100) + "één";
        host.borrow_mut().seed(0, historic.as_bytes());
        host.borrow_mut().seed(0, b"current");
        let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
        let mut e = editor(
            &host,
            EditMode::ReadWrite,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        e.open(0).unwrap();
        e.replace_contents(b"keep this draft").unwrap();
        let writes = host.borrow().disk.writes;
        let sent = host.borrow().requests.len();
        let mut preview = [0x55; 2048];
        assert_eq!(
            e.read_history_prefix(2, 1, &mut preview),
            Ok(HistoryPrefix {
                copied: 2048,
                total: historic.len(),
                truncated: true
            })
        );
        assert_eq!(&preview, &historic.as_bytes()[..2048]);
        let h = host.borrow();
        assert_eq!(h.disk.writes, writes);
        let reads: Vec<_> = h.requests[sent..]
            .iter()
            .filter(|h| h.operation == wire::READ)
            .collect();
        assert_eq!(reads.len(), historic.len().div_ceil(wire::DATA));
        assert!(reads.iter().all(|h| h.revision == 2 && h.name_length == 1));
        assert!(reads.last().unwrap().aux >= 2048); // Tail verified beyond visible prefix.
        drop(h);
        assert_eq!(e.draft().unwrap().contents, b"keep this draft");
        assert!(e.is_dirty());
    });
}

#[test]
fn history_prefix_never_cuts_a_utf8_character_and_readonly_can_preview() {
    run(|| {
        library_case(EditMode::ReadOnly, |host, e| {
            host.borrow_mut().seed(0, "abc€".as_bytes());
            host.borrow_mut().seed(0, b"current");
            e.open(0).unwrap();
            let mut out = [0x55; 8];
            assert_eq!(
                e.read_history_prefix(3, 1, &mut out[..5]),
                Ok(HistoryPrefix {
                    copied: 3,
                    total: 6,
                    truncated: true
                })
            );
            assert_eq!(&out[..3], b"abc");
            assert_eq!(&out[3..], &[0x55; 5]);
            assert_eq!(
                e.read_history_prefix(3, 1, &mut out),
                Ok(HistoryPrefix {
                    copied: 6,
                    total: 6,
                    truncated: false
                })
            );
            assert_eq!(&out[..6], "abc€".as_bytes());
            assert_eq!(
                e.read_history_prefix(3, 1, &mut []),
                Ok(HistoryPrefix {
                    copied: 0,
                    total: 6,
                    truncated: true
                })
            );
            // The whole text stays available to compare, until it is forgotten,
            // a next read fails or another revision is loaded.
            assert_eq!(e.viewed_history(), Some("abc€"));
            assert!(e.read_history_prefix(3, 9, &mut []).is_err());
            assert_eq!(e.viewed_history(), None);
            e.read_history_prefix(3, 1, &mut []).unwrap();
            e.forget_history();
            assert_eq!(e.viewed_history(), None);
            e.read_history_prefix(3, 1, &mut []).unwrap();
            host.borrow_mut().seed(0, b"newer");
            e.open(0).unwrap();
            assert_eq!(e.viewed_history(), None);
            assert_eq!(e.restore_history(4, 1), Err(Error::ReadOnly));
        })
    });
}

#[test]
fn history_prefix_rejects_invalid_utf8_even_after_the_visible_prefix() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            let mut binary = [b'a'; 500];
            binary[499] = 0xff;
            host.borrow_mut().seed(0, &binary);
            e.open(0).unwrap();
            e.replace_contents(b"current").unwrap();
            e.save().unwrap();
            let mut out = [0x55; 8];
            assert_eq!(
                e.read_history_prefix(3, 1, &mut out),
                Err(Error::InvalidUtf8)
            );
            assert_eq!(out, [0x55; 8]);
            assert!(!e.is_closed()); // Binary content is not a protocol violation.
            let mut raw = [0; 500];
            assert_eq!(e.read_history(3, 1, &mut raw), Ok(500));
            assert_eq!(raw, binary); // Existing opaque-byte API is unchanged.
            assert_eq!(e.draft().unwrap().contents, b"current");
        })
    });
}

#[test]
fn history_prefix_tail_errors_and_timeouts_never_publish_partial_output() {
    run(|| {
        for fault in [Fault::ShortRead, Fault::CorruptLateRead, Fault::DropRead] {
            library_case(EditMode::ReadWrite, |host, e| {
                host.borrow_mut().seed(0, &[b'a'; 500]);
                e.open(0).unwrap();
                e.replace_contents(b"current").unwrap();
                e.save().unwrap();
                host.borrow_mut().fault = fault;
                let mut out = [0x55; 8];
                let error = e.read_history_prefix(3, 1, &mut out).unwrap_err();
                match fault {
                    Fault::ShortRead => assert_eq!(error, Error::Service(Status::Access)),
                    Fault::CorruptLateRead => assert!(matches!(error, Error::Protocol { .. })),
                    Fault::DropRead => assert!(matches!(
                        error,
                        Error::Interrupted {
                            delivery: Delivery::Enqueued,
                            ..
                        }
                    )),
                    _ => unreachable!(),
                }
                assert_eq!(out, [0x55; 8]);
                assert_eq!(e.draft().unwrap().contents, b"current");
                assert_eq!(e.draft().unwrap().loaded_revision, 3);
                assert!(!e.is_uncertain());
                assert_eq!(host.borrow().service.table().entries[0].revision, 3);
            });
        }
    });
}

#[test]
fn history_prefix_stale_revision_or_busy_upload_preserves_output() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            e.replace_contents(b"second").unwrap();
            e.save().unwrap();
            let mut out = [0x55; 8];
            e.replace_contents(b"draft").unwrap();
            e.begin_save().unwrap();
            assert_eq!(e.read_history_prefix(2, 1, &mut out), Err(Error::Busy));
            e.cancel_save().unwrap();
            host.borrow_mut().seed(0, b"third");
            assert_eq!(e.read_history_prefix(2, 1, &mut out), Err(Error::Conflict));
            assert_eq!(out, [0x55; 8]);
            assert_eq!(e.draft().unwrap().contents, b"draft");
            assert!(e.is_conflicted());
        })
    });
}

/// SEARCH through the session: a word only in the content finds its document
/// (the candidate-2 gap), the name still matches, no match is an empty list,
/// and an invalid query is refused before anything is sent. Read-only
/// bindings may search. Kills: a name-only matcher; a query sent on the wrong
/// header field; a search refused for viewers.
#[test]
fn search_finds_content_words_and_refuses_invalid_queries() {
    run(|| {
        library_case(EditMode::ReadOnly, |host, e| {
            host.borrow_mut().seed(1, b"een twee drie");
            let mut entries = [ListEntry::EMPTY; PER_DOMAIN];
            assert_eq!(
                e.search_filtered(ListFilter::All, b"TWEE", &mut entries),
                Ok(1)
            );
            assert_eq!(entries[0].object, 1);
            assert_eq!(
                e.search_filtered(ListFilter::All, b"document", &mut entries),
                Ok(2)
            );
            assert_eq!(
                e.search_filtered(ListFilter::All, b"vier", &mut entries),
                Ok(0)
            );
            let sent = host.borrow().requests.len();
            assert_eq!(
                e.search_filtered(ListFilter::All, b"", &mut entries),
                Err(Error::InvalidRequest)
            );
            assert_eq!(
                e.search_filtered(
                    ListFilter::All,
                    &[b'a'; volume_core::NAME + 1],
                    &mut entries
                ),
                Err(Error::InvalidRequest)
            );
            assert_eq!(host.borrow().requests.len(), sent);
        })
    });
}

fn search_pages_with_dirty_draft(
    host: &Rc<RefCell<Host>>,
    editor: &mut DocumentSession<'_, Port>,
) -> usize {
    for object in 1..=5 {
        host.borrow_mut().seed(object, b"needle in current content");
    }
    editor.replace_contents(b"unsaved draft").unwrap();
    host.borrow().requests.len()
}

fn search_cursors(host: &Host, start: usize) -> Vec<u64> {
    let requests = &host.requests[start..];
    assert!(requests.iter().all(|h| h.operation == wire::SEARCH));
    assert!(requests
        .windows(2)
        .all(|p| p[0].request_id < p[1].request_id));
    requests.iter().map(|h| h.aux).collect()
}

#[test]
fn search_retry_restarts_from_zero_after_one_real_domain_change() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            let start = search_pages_with_dirty_draft(host, e);
            host.borrow_mut().fault = Fault::ChangedSearchOnce;
            let mut entries = [ListEntry::EMPTY; PER_DOMAIN];
            assert_eq!(
                e.search_filtered(ListFilter::All, b"needle", &mut entries),
                Ok(4)
            );
            assert_eq!(
                entries[..4]
                    .iter()
                    .map(|entry| entry.object)
                    .collect::<Vec<_>>(),
                [2, 3, 4, 5],
                "the removed first-page hit must not survive the restart"
            );
            assert_eq!(&entries[4..], &[ListEntry::EMPTY; PER_DOMAIN - 4]);
            assert_eq!(search_cursors(&host.borrow(), start), [0, 4, 0, 5]);
            assert!(!e.is_closed() && !e.is_conflicted() && !e.is_uncertain());
            assert!(e.is_dirty());
            assert_eq!(e.draft().unwrap().contents, b"unsaved draft");
        });
    });
}

#[test]
fn search_retry_stops_after_a_second_domain_change_without_publishing_partial_hits() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            let start = search_pages_with_dirty_draft(host, e);
            host.borrow_mut().fault = Fault::ChangedSearchTwice;
            let mut entries = [ListEntry::EMPTY; PER_DOMAIN];
            entries[0].revision = 99;
            let before = entries;
            assert_eq!(
                e.search_filtered(ListFilter::All, b"needle", &mut entries),
                Err(Error::Conflict)
            );
            assert_eq!(entries, before);
            assert_eq!(search_cursors(&host.borrow(), start), [0, 4, 0, 5]);
            assert!(!e.is_closed() && !e.is_conflicted() && !e.is_uncertain());
            assert!(e.is_dirty());
            assert_eq!(e.draft().unwrap().contents, b"unsaved draft");
        });
    });
}

#[test]
fn search_retry_does_not_repeat_service_or_protocol_errors_after_a_partial_page() {
    run(|| {
        for fault in [
            Fault::SearchError(Status::Access),
            Fault::SearchError(Status::Io),
            Fault::SearchError(Status::NoSys),
            Fault::BadSearchReply,
        ] {
            library_case(EditMode::ReadWrite, |host, e| {
                let start = search_pages_with_dirty_draft(host, e);
                host.borrow_mut().fault = fault;
                let mut entries = [ListEntry::EMPTY; PER_DOMAIN];
                entries[0].revision = 99;
                let before = entries;
                let error = e
                    .search_filtered(ListFilter::All, b"needle", &mut entries)
                    .unwrap_err();
                match fault {
                    Fault::SearchError(status) => {
                        assert_eq!(error, Error::Service(status));
                        assert!(!e.is_closed());
                    }
                    Fault::BadSearchReply => {
                        assert!(matches!(error, Error::Protocol { .. }));
                        assert!(e.is_closed());
                        assert_eq!(host.borrow().closed.len(), 2);
                    }
                    _ => unreachable!(),
                }
                assert_eq!(entries, before);
                assert_eq!(search_cursors(&host.borrow(), start), [0, 4]);
                assert!(!e.is_conflicted() && !e.is_uncertain());
                assert!(e.is_dirty());
                assert_eq!(e.draft().unwrap().contents, b"unsaved draft");
            });
        }
    });
}

mod save_portal {
    use super::*;
    use nieuw_os_document_session::save_portal::{store, Body, CollectError, Outcome};

    fn portal_editor<'a>(
        host: &Rc<RefCell<Host>>,
        mode: EditMode,
        d: &'a mut [u8],
        o: &'a mut [u8],
        s: &'a mut [u8],
    ) -> DocumentSession<'a, Port> {
        editor(
            host,
            mode,
            Buffers {
                draft: d,
                original: o,
                staging: s,
            },
        )
    }

    #[test]
    fn body_refuses_oversize_and_wipes_on_abort() {
        let mut storage = [0xaa; 4];
        let mut body = Body::new(&mut storage);
        assert_eq!(body.write(b"x"), Err(CollectError::NotStarted));
        assert_eq!(body.begin(Some(5)), Err(CollectError::TooLarge));
        body.begin(None).unwrap();
        body.write(b"abc").unwrap();
        assert_eq!(body.contents(), b"abc");
        assert_eq!(body.write(b"de"), Err(CollectError::TooLarge));
        assert_eq!(body.contents(), b"");
        assert_eq!(body.write(b"d"), Err(CollectError::NotStarted));
        assert_eq!(storage, [0, 0, 0, 0xaa]);
    }

    #[test]
    fn creates_once_and_never_overwrites_an_occupied_slot() {
        run(|| {
            let host = Host::new();
            let (mut d, mut o, mut s) = ([0; 512], [0; 512], [0; 512]);
            let mut e = portal_editor(&host, EditMode::ReadWrite, &mut d, &mut o, &mut s);
            assert_eq!(
                store(&mut e, 0, b"page.html", b"<p>hi</p>"),
                Outcome::Saved { revision: 1 }
            );
            assert_eq!(store(&mut e, 0, b"page.html", b"other"), Outcome::Failed);
            e.discard_changes().ok();
            e.open(0).unwrap();
            assert_eq!(e.draft().unwrap().contents, b"<p>hi</p>");
            assert_eq!(host.borrow().service.table().entries[0].revision, 1);
        });
    }

    #[test]
    fn quota_exhaustion_is_no_space_and_stores_nothing() {
        run(|| {
            let host = Host::new();
            let full = vec![7u8; volume_core::MAX_LENGTH];
            let (mut d, mut o, mut s) = (full.clone(), full.clone(), full.clone());
            let mut e = portal_editor(&host, EditMode::ReadWrite, &mut d, &mut o, &mut s);
            let mut outcomes = Vec::new();
            for object in 0..PER_DOMAIN as u64 {
                let outcome = store(&mut e, object, b"big", &full);
                outcomes.push(outcome);
                if outcome == Outcome::NoSpace {
                    break;
                }
                e.discard_changes().ok();
            }
            // The failed draft is gone: the same session takes a small save.
            let next = outcomes.len() as u64;
            assert_eq!(
                store(&mut e, next, b"small", b"x"),
                Outcome::Saved { revision: 1 }
            );
            let failed = outcomes.len() - 1;
            // QUOTA = 40 chunks holds two 16-chunk objects per domain.
            assert_eq!(failed, 2);
            assert_eq!(outcomes.last(), Some(&Outcome::NoSpace));
            assert!(outcomes[..failed]
                .iter()
                .all(|o| matches!(o, Outcome::Saved { .. })));
            assert!(!host.borrow().service.table().entries[failed].present);
            assert!(host.borrow().service.table().entries[failed + 1].present);
        });
    }

    #[test]
    fn read_only_or_revoked_endpoint_is_unavailable() {
        run(|| {
            let host = Host::new();
            let (mut d, mut o, mut s) = ([0; 64], [0; 64], [0; 64]);
            let mut e = portal_editor(&host, EditMode::ReadOnly, &mut d, &mut o, &mut s);
            assert_eq!(store(&mut e, 0, b"f", b"body"), Outcome::Unavailable);
            drop(e);
            let (mut d, mut o, mut s) = ([0; 64], [0; 64], [0; 64]);
            let mut e = portal_editor(&host, EditMode::ReadWrite, &mut d, &mut o, &mut s);
            let root = host.borrow().request_root;
            host.borrow_mut().engine.revoke(2, root).unwrap();
            assert_eq!(store(&mut e, 0, b"f", b"body"), Outcome::Unavailable);
            assert!(!host.borrow().service.table().entries[0].present);
        });
    }

    #[test]
    fn lost_commit_reply_is_unconfirmed_never_reported_saved() {
        run(|| {
            let host = Host::new();
            let (mut d, mut o, mut s) = ([0; 64], [0; 64], [0; 64]);
            let mut e = portal_editor(&host, EditMode::ReadWrite, &mut d, &mut o, &mut s);
            host.borrow_mut().fault = Fault::DropCommit;
            assert_eq!(store(&mut e, 0, b"f", b"body"), Outcome::Unconfirmed);
            assert!(e.is_uncertain());
            // The COMMIT landed; only its reply was lost, so `Saved` would be
            // right by luck and `Failed` would be wrong.
            assert!(host.borrow().service.table().entries[0].present);
            // A later save on the uncertain session never claims failure.
            assert_eq!(store(&mut e, 1, b"g", b"body"), Outcome::Unconfirmed);
        });
    }
}

#[test]
fn public_deleted_name_never_exposes_a_truncated_or_oversized_value() {
    let mut entry = Deleted {
        name: [b'x'; NAME],
        name_length: NAME,
        ..Deleted::EMPTY
    };
    assert_eq!(entry.name(), &[b'x'; NAME]);
    for length in [NAME + 1, usize::MAX] {
        entry.name_length = length;
        assert!(entry.name().is_empty());
    }
}

#[test]
fn a_right_with_an_unknown_result_is_ended() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            host.borrow_mut().seed(1, b"other");
            let app = |object| {
                let h = &mut *host.borrow_mut();
                let stat = wire::encode(&wire::Header::new(wire::STAT, 1, EPOCH, object), &[]);
                let binding = Binding::Object(0);
                let reply = h.service.handle_bound(0, binding, &stat, &mut h.disk);
                wire::header(&reply).status == 0
            };
            assert_eq!(e.open_in_app(0, 1, 1, true), Ok(()));
            // This names another document than the app has.
            assert_eq!(e.end_in_app(0, 0, 1), Ok(()));
            assert!(app(1));
            assert_eq!(e.end_in_app(0, 1, 1), Ok(()));
            assert!(!app(1));
            // A refusal gives no right, so the earlier one stays.
            assert_eq!(e.open_in_app(0, 1, 1, true), Ok(()));
            assert_eq!(e.open_in_app(0, 0, 9, true), Err(Error::Conflict));
            assert!(app(1));
            // A request that is never sent changes nothing.
            for (app, revision) in [(0, 0), (volume_core::DOCUMENT_APPS, 1)] {
                let refused = Err(Error::Service(Status::Invalid));
                assert_eq!(e.open_in_app(app, 0, revision, true), refused);
            }
            assert!(app(1));
            // A third right waits for the app; this session goes on.
            for object in [2, 3] {
                host.borrow_mut().seed(object, b"other");
            }
            assert_eq!(e.open_in_app(0, 2, 1, true), Ok(()));
            let busy = Err(Error::Service(Status::Busy));
            assert_eq!(e.open_in_app(0, 3, 1, true), busy);
            assert_eq!(e.end_in_app(0, 2, 1), Ok(()));
            assert!(app(1) && !app(2) && !app(3));
            host.borrow_mut().fault = Fault::DropGrant;
            assert!(matches!(
                e.open_in_app(0, 0, 1, true),
                Err(Error::Interrupted {
                    delivery: Delivery::Enqueued,
                    ..
                })
            ));
            assert_eq!(e.end_in_app(0, 0, 1), Err(Error::Closed));
            // The service has given the right; the end is in its queue.
            assert!(app(0));
            host.borrow_mut().pump();
            // The right on the other document stays.
            assert!(!app(0) && app(1));
        });
    });
}

/// A service that never answers, and a clock. Each wait ends after `turns` turns.
struct Silent {
    turns: usize,
    waits: Rc<RefCell<Vec<&'static str>>>,
}
impl Silent {
    fn turn(&mut self, wait: &'static str, deadline: u64) -> Result<bool, RuntimeError> {
        assert_eq!(deadline, 7 + nieuw_os_sdk_runtime::STORAGE_REPLY_TICKS);
        self.waits.borrow_mut().push(wait);
        self.turns -= 1;
        Ok(self.turns > 0)
    }
}
impl Transport for Silent {
    fn send(&mut self, _: SendEndpoint, _: &Outgoing) -> Result<(), RuntimeError> {
        Ok(())
    }
    fn receive(&mut self, _: ReceiveEndpoint) -> Result<Received, RuntimeError> {
        Err(RuntimeError::Kernel(
            capability_core::Error::Again.code() as i16
        ))
    }
    fn yield_now(&mut self) -> Result<(), RuntimeError> {
        panic!("a transport with a clock never counts turns")
    }
    fn close(&mut self, _: Handle) -> Result<(), RuntimeError> {
        Ok(())
    }
    fn reply_deadline(&mut self, ticks: u64) -> Result<Option<u64>, RuntimeError> {
        Ok(Some(7 + ticks))
    }
    fn wait_receive(&mut self, _: ReceiveEndpoint, at: u64) -> Result<bool, RuntimeError> {
        self.turn("change", at)
    }
    fn wait_read(&mut self, _: ReceiveEndpoint, at: u64) -> Result<bool, RuntimeError> {
        self.turn("read", at)
    }
}

/// The wait for a silent service ends with its time, not with the number of turns. Only a
/// request that changes nothing uses the wait that the transport may shorten.
#[test]
fn a_silent_service_holds_the_app_for_a_time_and_only_a_read_may_end_early() {
    let lost = Err(Error::Interrupted {
        delivery: Delivery::Enqueued,
        transport: None,
        cleanup: None,
    });
    for (change, name) in [(false, "read"), (true, "change")] {
        let waits = Rc::new(RefCell::new(Vec::new()));
        let transport = Silent {
            turns: 3,
            waits: Rc::clone(&waits),
        };
        let endpoint = |slot: u64| Handle::from_raw(1 << 32 | slot).unwrap();
        let session = VolumeSession::new(
            transport,
            EPOCH,
            2,
            0,
            SendEndpoint::from_handle(endpoint(1)),
            ReceiveEndpoint::from_handle(endpoint(2)),
            1000,
        )
        .unwrap();
        let (mut d, mut o, mut s) = ([0; 64], [0; 64], [0; 64]);
        let buffers = Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        };
        let mut e = DocumentSession::new(session, EditMode::ReadWrite, buffers).unwrap();
        let result = if change {
            e.update_collection(1, 0, b"Work").map(|_| ())
        } else {
            e.open(0)
        };
        assert_eq!(result, lost);
        assert_eq!(*waits.borrow(), [name; 3]);
        assert!(e.is_closed());
    }
}

#[test]
fn deferred_volume_has_no_effect_until_exact_document_activation() {
    run(|| {
        let host = Host::new();
        host.borrow_mut().seed(0, b"stored");
        let writes = host.borrow().disk.writes;
        let sectors = host.borrow().disk.sectors.clone();
        let (send, receive) = {
            let h = host.borrow();
            (
                SendEndpoint::from_handle(Handle::from_raw(h.app_send).unwrap()),
                ReceiveEndpoint::from_handle(Handle::from_raw(h.app_receive).unwrap()),
            )
        };
        let mut session = connection(&host, EPOCH);
        assert_eq!(session.defer_initial(), Ok(()));
        assert_eq!(session.stat(0), Err(Error::Busy));
        assert_eq!(
            session.list(&mut [ListEntry::EMPTY; PER_DOMAIN]),
            Err(Error::Busy)
        );
        let (mut draft, mut original, mut staging) = ([0; 64], [0; 64], [0; 64]);
        let mut editor = DocumentSession::new(
            session,
            EditMode::ReadWrite,
            Buffers {
                draft: &mut draft,
                original: &mut original,
                staging: &mut staging,
            },
        )
        .unwrap();
        assert_eq!(editor.first_free_object(), Err(Error::Busy));
        assert_eq!(editor.open(0), Err(Error::Busy));
        assert_eq!(editor.rename_closed(0, 1, b"Renamed"), Err(Error::Busy));
        assert_eq!(editor.delete_closed(0, 1), Err(Error::Busy));
        assert_eq!(editor.open_in_app(0, 0, 1, true), Err(Error::Busy));
        {
            let h = host.borrow();
            assert_eq!(h.traffic, [0; 3]);
            assert!(h.requests.is_empty() && h.closed.is_empty());
            assert_eq!(h.disk.writes, writes);
            assert_eq!(h.disk.sectors, sectors);
        }
        assert_eq!(editor.activate_volume(EPOCH, 2, send, receive), Ok(()));
        editor.open(0).unwrap();
        assert_eq!(editor.draft().unwrap().contents, b"stored");
        assert_eq!(host.borrow().requests[0].request_id, 1);
        assert!(host.borrow().closed.is_empty());
        editor.replace_contents(b"edited").unwrap();
        assert_eq!(editor.save(), Ok(SaveOutcome::Saved { revision: 2 }));
        assert!(host.borrow().disk.writes > writes);
    });
}

#[test]
fn initial_activation_refuses_every_changed_identity_without_closing() {
    run(|| {
        let host = Host::new();
        let (send, receive) = {
            let h = host.borrow();
            (
                SendEndpoint::from_handle(Handle::from_raw(h.app_send).unwrap()),
                ReceiveEndpoint::from_handle(Handle::from_raw(h.app_receive).unwrap()),
            )
        };
        let mut session = connection(&host, EPOCH);
        assert_eq!(
            session.activate_initial(EPOCH, 2, send, receive),
            Err(Error::InvalidConfiguration)
        );
        session.defer_initial().unwrap();
        assert_eq!(session.defer_initial(), Err(Error::InvalidRequest));
        let other = Handle::from_raw(send.handle().raw() + (1 << 32)).unwrap();
        for (epoch, service, sending, receiving) in [
            (EPOCH + 1, 2, send, receive),
            (EPOCH, 3, send, receive),
            (EPOCH, 2, SendEndpoint::from_handle(other), receive),
            (EPOCH, 2, send, ReceiveEndpoint::from_handle(other)),
        ] {
            assert_eq!(
                session.activate_initial(epoch, service, sending, receiving),
                Err(Error::InvalidConfiguration)
            );
            assert_eq!(session.stat(0), Err(Error::Busy));
        }
        assert_eq!(host.borrow().traffic, [0; 3]);
        assert!(host.borrow().closed.is_empty());
        session.activate_initial(EPOCH, 2, send, receive).unwrap();
        assert!(matches!(session.stat(0), Err(Error::NotFound { .. })));
        assert_eq!(host.borrow().requests[0].request_id, 1);
        assert_eq!(session.defer_initial(), Err(Error::InvalidRequest));
        assert_eq!(
            session.activate_initial(EPOCH, 2, send, receive),
            Err(Error::InvalidConfiguration)
        );
        assert!(!session.is_closed());
    });
}

#[test]
fn explicitly_closed_initial_volume_cannot_be_activated() {
    run(|| {
        let host = Host::new();
        let (send, receive) = {
            let h = host.borrow();
            (
                SendEndpoint::from_handle(Handle::from_raw(h.app_send).unwrap()),
                ReceiveEndpoint::from_handle(Handle::from_raw(h.app_receive).unwrap()),
            )
        };
        let mut session = connection(&host, EPOCH);
        session.defer_initial().unwrap();
        session.close().unwrap();
        assert_eq!(
            host.borrow().closed,
            [send.handle().raw(), receive.handle().raw()]
        );
        assert_eq!(
            session.activate_initial(EPOCH, 2, send, receive),
            Err(Error::Closed)
        );
        assert_eq!(session.defer_initial(), Err(Error::Closed));
        assert_eq!(session.stat(0), Err(Error::Closed));
        session.close().unwrap();
        assert_eq!(host.borrow().closed.len(), 2);
        assert_eq!(host.borrow().traffic, [0; 3]);
    });
}

#[test]
fn copy_viewed_retains_the_original_until_the_copy_is_saved() {
    run(|| {
        let host = Host::new();
        host.borrow_mut().seed(0, b"earlier text");
        host.borrow_mut().seed(0, b"now");
        host.borrow_mut().seed(2, b"busy");
        let (mut d, mut o, mut s) = ([0; 64], [0; 64], [0; 64]);
        let mut e = editor(
            &host,
            EditMode::ReadWrite,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        e.open(0).unwrap();
        let writes = host.borrow().disk.writes;
        e.read_history_prefix(2, 1, &mut [0; 2]).unwrap();
        assert_eq!(e.copy_viewed_history(2, b"Copy"), Err(Error::Conflict));
        assert_eq!(e.viewed_history(), Some("earlier text"));
        e.copy_viewed_history(1, b"Copy").unwrap();
        assert_eq!(e.draft().unwrap().contents, b"earlier text");
        assert_eq!(e.viewed_history(), None);
        assert!(e.is_copy() && e.discard_copy());
        assert_eq!(e.draft().unwrap().contents, b"now");
        assert_eq!(e.draft().unwrap().object, 0);
        assert!(!e.is_dirty());
        assert_eq!(host.borrow().disk.writes, writes);
        e.read_history_prefix(2, 1, &mut []).unwrap();
        e.copy_viewed_history(1, b"Copy").unwrap();
        e.save().unwrap();
        assert_eq!(stored(&host, 1), b"earlier text");
        assert_eq!(stored(&host, 0), b"now");
        assert_eq!(host.borrow().service.table().entries[0].revision, 2);
    });
}

#[test]
fn copy_viewed_requires_a_clean_live_writable_source() {
    run(|| {
        for mode in [EditMode::ReadOnly, EditMode::ReadWrite] {
            let host = Host::new();
            host.borrow_mut().seed(0, b"earlier");
            host.borrow_mut().seed(0, b"now");
            let (mut d, mut o, mut s) = ([0; 64], [0; 64], [0; 64]);
            let mut e = editor(
                &host,
                mode,
                Buffers {
                    draft: &mut d,
                    original: &mut o,
                    staging: &mut s,
                },
            );
            e.open(0).unwrap();
            e.read_history_prefix(2, 1, &mut []).unwrap();
            if mode == EditMode::ReadOnly {
                assert_eq!(e.copy_viewed_history(1, b"Copy"), Err(Error::ReadOnly));
                continue;
            }
            assert_eq!(
                e.copy_viewed_history(0, b"Copy"),
                Err(Error::InvalidRequest)
            );
            assert_eq!(
                e.copy_viewed_history(PER_DOMAIN as u64, b"Copy"),
                Err(Error::InvalidRequest)
            );
            e.replace_contents(b"mine").unwrap();
            assert_eq!(
                e.copy_viewed_history(1, b"Copy"),
                Err(Error::UnsavedChanges)
            );
            assert_eq!(e.draft().unwrap().contents, b"mine");
            e.begin_save().unwrap();
            assert_eq!(e.copy_viewed_history(1, b"Copy"), Err(Error::Busy));
            e.cancel_save().unwrap();
            e.discard_changes().unwrap();
            e.open(0).unwrap();
            e.read_history_prefix(2, 1, &mut []).unwrap();
            let next = replacement(host.borrow().disk.sectors.clone());
            host.borrow_mut().seed(0, b"newer");
            let writes = host.borrow().disk.writes;
            assert_eq!(e.copy_viewed_history(1, b"Copy"), Err(Error::Conflict));
            assert_eq!(e.draft().unwrap().contents, b"now");
            assert_eq!(host.borrow().disk.writes, writes);
            e.replace_volume(connection(&next, EPOCH + 1)).unwrap();
            assert_eq!(
                e.copy_viewed_history(1, b"Copy"),
                Err(Error::InvalidRequest)
            );
        }
    });
}

#[test]
fn copying_a_text_shaped_project_signature_is_refused() {
    run(|| {
        library_case(EditMode::ReadWrite, |host, e| {
            host.borrow_mut().seed(0, b"BYUF\r\n\x1a\nPRV1");
            host.borrow_mut().seed(0, b"Notes");
            e.open(0).unwrap();
            e.read_history_prefix(3, 1, &mut []).unwrap();
            let writes = host.borrow().disk.writes;
            assert_eq!(
                e.copy_viewed_history(1, b"Copy"),
                Err(Error::ProtectedProject)
            );
            assert_eq!(e.draft().unwrap().contents, b"Notes");
            assert_eq!(host.borrow().disk.writes, writes);
        })
    });
}

#[test]
fn local_grant_preflight_matches_upload_and_refusal_order() {
    use wire::Header;
    let grant = Header {
        revision: 1,
        ..Header::new(wire::GRANT, 1, EPOCH, 0)
    };
    let other = Header {
        object: PER_DOMAIN as u64,
        ..grant
    };
    for (h, expected) in [
        (grant, Ok(())),
        (
            Header {
                count: 1,
                aux: wire::FILES as u64 - 1,
                revision: u64::MAX,
                ..grant
            },
            Ok(()),
        ),
        (
            Header {
                epoch: EPOCH + 1,
                ..other
            },
            Err(Status::Invalid),
        ),
        (
            Header {
                request_id: 0,
                ..grant
            },
            Err(Status::Invalid),
        ),
        (Header { status: 1, ..grant }, Err(Status::Invalid)),
        (
            Header {
                revision: 0,
                ..other
            },
            Err(Status::Access),
        ),
        (
            Header {
                object: volume_core::OBJECTS as u64,
                ..grant
            },
            Err(Status::Range),
        ),
        (
            Header {
                revision: 0,
                ..grant
            },
            Err(Status::Invalid),
        ),
        (Header { length: 1, ..grant }, Err(Status::Invalid)),
        (
            Header {
                name_length: 1,
                ..grant
            },
            Err(Status::Invalid),
        ),
        (Header { count: 2, ..grant }, Err(Status::Invalid)),
        (
            Header {
                aux: wire::FILES as u64,
                ..grant
            },
            Err(Status::Invalid),
        ),
    ] {
        let request = upload::encode(&h, &[0; 1][..h.length as usize], 0);
        assert_eq!(
            upload::validate_request(&request, EPOCH, 0).map(|_| ()),
            expected
        );
        assert_eq!(wire::validate_grant_header(&h, EPOCH, 0), expected);
    }
    assert_eq!(
        wire::validate_grant_header(
            &Header {
                operation: wire::STAT,
                ..grant
            },
            EPOCH,
            0
        ),
        Err(Status::Invalid)
    );
}
