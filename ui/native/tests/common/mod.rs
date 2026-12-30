//! Real capability-engine + v7 volume-service host harness. Ordered RAM sectors
//! are a test backend, not native durable disk or authenticated storage proof.
use capability_core::{Engine, Message, SEND};
use nieuw_os_catalog_client::Transport;
use nieuw_os_document_session::{
    volume::{Buffers, VolumeSession},
    EditMode,
};
use nieuw_os_materiaal::{controller::Controller, Scale, Viewport};
use nieuw_os_sdk_runtime::{
    Error as RuntimeError, Handle, Outgoing, ReceiveEndpoint, Received, SendEndpoint,
};
use std::{cell::RefCell, rc::Rc};
use volume_core::{
    client::{Client, Transport as CoreTransport},
    service::{Binding, Service},
    table::{self, Table},
    upload, wire, Disk, Status, SECTOR, VOLUME_SECTORS,
};

pub mod projects;

pub const EPOCH: u64 = 17;
pub const INPUT_EPOCH: u64 = 31;
const LARGE_SECTORS: u64 = 16 * 2048 - 4;
pub struct MemoryDisk {
    sectors: Vec<[u8; SECTOR]>,
    pub fail: bool,
    /// Fail every read with Io (content search and reads fail closed).
    pub fail_reads: bool,
}
impl Disk for MemoryDisk {
    fn read(&mut self, sector: u64, out: &mut [u8; SECTOR]) -> Result<(), Status> {
        if self.fail_reads {
            return Err(Status::Io);
        }
        *out = *self.sectors.get(sector as usize).ok_or(Status::Invalid)?;
        Ok(())
    }
    fn write(&mut self, sector: u64, bytes: &[u8; SECTOR]) -> Result<(), Status> {
        if self.fail {
            return Err(Status::Io);
        }
        *self
            .sectors
            .get_mut(sector as usize)
            .ok_or(Status::Invalid)? = *bytes;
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
pub struct Host {
    pub engine: Engine,
    pub service: Service,
    /// Authority selected by the trusted test adapter, never by request data.
    pub binding: Binding,
    pub disk: MemoryDisk,
    pub request_root: u64,
    request_receive: u64,
    reply_send: u64,
    app_send: u64,
    app_receive: u64,
    pub drop_commit: bool,
    /// The answer to META is lost.
    pub drop_meta: bool,
    pub deny_domain_stat: bool,
    pub deny_list: bool,
    /// There is no usable volume: every request gets this answer.
    pub refuse_all: Option<Status>,
    /// These operations get this answer, after so many that are carried out.
    pub refuse: Vec<(u16, usize, Status)>,
    pub write_between_list_pages: Option<u64>,
    pub wrong_reply: bool,
    /// A stand-in for the project service, on its own two handles.
    pub projects: projects::Fake,
    pub requests: Vec<wire::Header>,
    pub sends: usize,
    pub closed: Vec<u64>,
}
impl Host {
    pub fn new() -> Rc<RefCell<Self>> {
        let mut engine = Engine::new();
        for pid in 1..=3 {
            engine.register(pid).unwrap();
        }
        let request_root = engine.create_endpoint(2).unwrap();
        let request_receive = engine
            .derive(2, request_root, capability_core::RECV)
            .unwrap();
        let app_send = engine.bootstrap_delegate(2, request_root, 1, SEND).unwrap();
        let app_receive = engine.create_endpoint(1).unwrap();
        let reply_send = engine.bootstrap_delegate(1, app_receive, 2, SEND).unwrap();
        let sectors = vec![[0; SECTOR]; VOLUME_SECTORS as usize];
        let mut disk = MemoryDisk {
            sectors,
            fail: false,
            fail_reads: false,
        };
        table::write_format_marker(&mut disk).unwrap();
        Rc::new(RefCell::new(Self {
            engine,
            service: Service::new(EPOCH, Table::EMPTY, false),
            binding: Binding::Full,
            disk,
            request_root,
            request_receive,
            reply_send,
            app_send,
            app_receive,
            drop_commit: false,
            drop_meta: false,
            deny_domain_stat: false,
            deny_list: false,
            refuse_all: None,
            refuse: Vec::new(),
            write_between_list_pages: None,
            wrong_reply: false,
            projects: Default::default(),
            requests: Vec::new(),
            sends: 0,
            closed: Vec::new(),
        }))
    }
    /// The volume of an installed computer: it also has places for unsaved text.
    #[allow(dead_code)]
    pub fn large() -> Rc<RefCell<Self>> {
        let host = Self::new();
        host.borrow_mut().disk.sectors = vec![[0; SECTOR]; LARGE_SECTORS as usize];
        assert!(host.borrow_mut().start_large());
        host
    }
    /// Everything but the disk starts again, as after a power cut. `false`: the
    /// volume could not be used.
    #[allow(dead_code)]
    pub fn start_large(&mut self) -> bool {
        let next = Rc::try_unwrap(Self::new()).ok().unwrap().into_inner();
        let disk = std::mem::replace(self, next).disk;
        self.disk = disk;
        self.service
            .mount_large(&mut self.disk, LARGE_SECTORS, [7; 16])
            .is_ok()
    }
    fn pump(&mut self) {
        let request = match self.engine.receive(2, self.request_receive) {
            Ok(m) => m,
            Err(capability_core::Error::Again) => return,
            Err(e) => panic!("receive {e:?}"),
        };
        assert_eq!(request.tag, upload::TAG);
        assert_eq!(request.cap_count, 0);
        assert_eq!(request.len, wire::SIZE as u32);
        let body: [u8; wire::SIZE] = request.data[..wire::SIZE].try_into().unwrap();
        assert_eq!(u16::from_le_bytes([body[0], body[1]]), upload::VERSION);
        let header = wire::header(&body);
        self.requests.push(header);
        if header.operation == wire::LIST && header.aux != 0 {
            if let Some(object) = self.write_between_list_pages.take() {
                self.seed(object, b"Another writer");
            }
        }
        let refused = self
            .refuse
            .iter_mut()
            .find_map(|(operation, left, status)| {
                if *operation != header.operation {
                    return None;
                }
                let now = *left == 0;
                *left = left.saturating_sub(1);
                now.then_some(*status)
            });
        let reply = if let Some(status) = self.refuse_all {
            upload::wrap(wire::error_reply(&header, EPOCH, status, 0), 0)
        } else if let Some(status) = refused {
            upload::wrap(
                wire::error_reply(&header, EPOCH, status, 0),
                upload::token(&body),
            )
        } else if (self.deny_domain_stat && header.operation == wire::DOMAIN_STAT)
            || (self.deny_list && header.operation == wire::LIST)
        {
            upload::wrap(wire::error_reply(&header, EPOCH, Status::Access, 0), 0)
        } else {
            self.service.handle_for_bound(
                0,
                request.sender_pid,
                self.binding,
                &body,
                &mut self.disk,
            )
        };
        if self.drop_commit && header.operation == wire::COMMIT
            || self.drop_meta && header.operation == wire::META
        {
            return;
        }
        let mut message = Message::new();
        message.tag = upload::TAG;
        message.len = wire::SIZE as u32;
        message.data[..wire::SIZE].copy_from_slice(&reply);
        self.engine.send(2, self.reply_send, &message).unwrap();
    }
    pub fn seed(&mut self, object: u64, bytes: &[u8]) {
        self.seed_named(object, b"Document", bytes);
    }
    pub fn seed_named(&mut self, object: u64, name: &[u8], bytes: &[u8]) {
        let mut client = Client::new(Direct(&mut self.service, &mut self.disk), EPOCH, 100_000);
        let revision = client
            .stat(object)
            .map_or_else(|(_, revision)| revision, |s| s.revision);
        client
            .write(object, revision, name, bytes.len(), |offset, out| {
                out.copy_from_slice(&bytes[offset..offset + out.len()])
            })
            .unwrap();
    }
    #[allow(dead_code)] // not every test file deletes
    pub fn delete(&mut self, object: u64) {
        let mut client = Client::new(Direct(&mut self.service, &mut self.disk), EPOCH, 200_000);
        let revision = client.stat(object).unwrap().revision;
        client.delete(object, revision).unwrap();
    }
    /// Another document takes the place of a deleted one.
    #[allow(dead_code)]
    pub fn reuse(&mut self, object: u64, name: &[u8], bytes: &[u8]) {
        let mut client = Client::new(Direct(&mut self.service, &mut self.disk), EPOCH, 300_000);
        let gone = client.stat(object).unwrap_err().1;
        client.purge(object, gone).unwrap();
        let free = client.stat(object).unwrap_err().1;
        client
            .write(object, free, name, bytes.len(), |offset, out| {
                out.copy_from_slice(&bytes[offset..offset + out.len()])
            })
            .unwrap();
    }
    pub fn recover(&mut self) -> Table {
        let mut table = Table::EMPTY;
        table::recover(&mut self.disk, &mut table).unwrap();
        table
    }
    pub fn bytes(&mut self, object: u64) -> Vec<u8> {
        let mut client = Client::new(Direct(&mut self.service, &mut self.disk), EPOCH, 900_000);
        let stat = client.stat(object).unwrap();
        let mut bytes = vec![0; stat.length];
        client
            .read(object, stat.revision, stat.length, |offset, chunk| {
                bytes[offset..offset + chunk.len()].copy_from_slice(chunk)
            })
            .unwrap();
        bytes
    }
}
struct Direct<'a>(&'a mut Service, &'a mut MemoryDisk);
impl CoreTransport for Direct<'_> {
    fn call(&mut self, request: &[u8; wire::SIZE]) -> Result<[u8; wire::SIZE], Status> {
        Ok(self.0.handle(0, request, self.1))
    }
}
pub struct Port(pub Rc<RefCell<Host>>);
impl Transport for Port {
    fn send(&mut self, endpoint: SendEndpoint, message: &Outgoing) -> Result<(), RuntimeError> {
        if endpoint.handle().raw() == projects::SEND_HANDLE {
            return self.0.borrow_mut().projects.send(message);
        }
        let mut host = self.0.borrow_mut();
        host.sends += 1;
        host.engine
            .send(
                1,
                endpoint.handle().raw(),
                &Message::decode(message.as_bytes()).unwrap(),
            )
            .map_err(|e| RuntimeError::Kernel(e.code() as i16))
    }
    fn receive(&mut self, endpoint: ReceiveEndpoint) -> Result<Received, RuntimeError> {
        if endpoint.handle().raw() == projects::RECEIVE_HANDLE {
            return self.0.borrow_mut().projects.receive();
        }
        let mut h = self.0.borrow_mut();
        h.pump();
        let message = h
            .engine
            .receive(1, endpoint.handle().raw())
            .map_err(|e| RuntimeError::Kernel(e.code() as i16))?;
        let mut bytes = message.encode();
        if h.wrong_reply {
            // From the service itself, with a tag that it never sends. The
            // session drops a message of any other process.
            bytes[8] ^= 1;
        }
        Received::from_bytes(bytes, message.len as u64)
    }
    fn yield_now(&mut self) -> Result<(), RuntimeError> {
        Ok(())
    }
    fn close(&mut self, handle: Handle) -> Result<(), RuntimeError> {
        let mut h = self.0.borrow_mut();
        h.closed.push(handle.raw());
        h.engine
            .close(1, handle.raw())
            .map_err(|e| RuntimeError::Kernel(e.code() as i16))
    }
}
pub fn volume_endpoints(host: &Rc<RefCell<Host>>) -> (SendEndpoint, ReceiveEndpoint) {
    let h = host.borrow();
    (
        SendEndpoint::from_handle(Handle::from_raw(h.app_send).unwrap()),
        ReceiveEndpoint::from_handle(Handle::from_raw(h.app_receive).unwrap()),
    )
}
pub fn volume(host: &Rc<RefCell<Host>>) -> VolumeSession<Port> {
    let (send, receive) = volume_endpoints(host);
    VolumeSession::new(Port(Rc::clone(host)), EPOCH, 2, 0, send, receive, 4).unwrap()
}
/// A new service that knows only what is on the disk of the old one.
#[allow(dead_code)]
pub fn replacement(old: &Rc<RefCell<Host>>) -> Rc<RefCell<Host>> {
    let next = Host::new();
    {
        let mut next = next.borrow_mut();
        next.disk.sectors = old.borrow().disk.sectors.clone();
        let table = next.recover();
        next.service = Service::new(EPOCH, table, false);
    }
    next
}
pub fn controller<'a>(
    host: &Rc<RefCell<Host>>,
    mode: EditMode,
    buffers: Buffers<'a>,
) -> Controller<'a, Port> {
    Controller::new(
        volume(host),
        mode,
        buffers,
        Viewport::new(800, 600, Scale::Percent100, 1).unwrap(),
        INPUT_EPOCH,
    )
    .unwrap()
}
