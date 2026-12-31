//! Real KEY1 and v7 handlers on a memory disk. Shared with byuf-service.
#![allow(dead_code)]
use baryon_format::Error as Format;
use byuf_project::Broker;
use capability_core::Message;
use keyring_core::{wire as key, EntropySource, Service as Keys};
use nieuw_os_document_session::{
    volume::{Buffers, DocumentSession, VolumeSession},
    EditMode,
};
use nieuw_os_keyring_client::{KeyIndex, Session};
use nieuw_os_sdk_runtime::{
    Error as RuntimeError, Handle, Outgoing, ReceiveEndpoint, Received, SendEndpoint, Transport,
};
use std::{
    cell::{Cell, RefCell},
    io::Read,
    rc::Rc,
};
use volume_core::{service::Service, upload, wire, Disk, Status, SECTOR};

/// The sectors, and every write in order when a test asks for it.
pub struct Memory(
    pub Vec<[u8; SECTOR]>,
    pub Option<Vec<(usize, [u8; SECTOR])>>,
);
impl Disk for Memory {
    fn read(&mut self, sector: u64, out: &mut [u8; SECTOR]) -> Result<(), Status> {
        if fault(Fault::Disk) {
            return Err(Status::Io);
        }
        *out = self.0[sector as usize];
        Ok(())
    }
    fn write(&mut self, sector: u64, data: &[u8; SECTOR]) -> Result<(), Status> {
        self.0[sector as usize] = *data;
        if let Some(log) = &mut self.1 {
            log.push((sector as usize, *data));
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<(), Status> {
        Ok(())
    }
}

/// What goes wrong once, in `FAULT`.
#[derive(Clone, Copy, PartialEq)]
pub enum Fault {
    /// A request does not arrive.
    Lost,
    /// A request is handled and its reply does not arrive.
    Unanswered,
    /// The key service refuses.
    Key(keyring_core::Status),
    /// The disk reports a read error.
    Disk,
}
thread_local! {
    /// Requested v7 byte ranges, when a test records them.
    pub static READS: RefCell<Option<Vec<(u64, u32)>>> = const { RefCell::new(None) };
    /// The fault, and how many places of its kind pass before it.
    pub static FAULT: Cell<Option<(Fault, usize)>> = const { Cell::new(None) };
}
fn fault(kind: Fault) -> bool {
    FAULT.with(|f| match f.get() {
        Some((k, n)) if k == kind => {
            f.set(n.checked_sub(1).map(|n| (k, n)));
            n == 0
        }
        _ => false,
    })
}

pub struct Noise;
impl EntropySource for Noise {
    fn read(&mut self, out: &mut [u8]) -> Result<(), keyring_core::Status> {
        std::fs::File::open("/dev/urandom")
            .unwrap()
            .read_exact(out)
            .unwrap();
        Ok(())
    }
}
pub struct Host {
    pub keys: Keys,
    pub volume: Service,
    pub disk: Memory,
    pub unsealed: Vec<u8>,
    /// Later unseal requests fail.
    pub unseal_limit: usize,
    pub break_token: bool,
    pub lose_commit_reply: bool,
    /// The process ends at this request: an even number is before the other
    /// service handles it, an odd one after.
    pub stop: Option<usize>,
    /// Clock of the random service, and its advance per call.
    pub ticks: u64,
    pub tick: u64,
}
impl Host {
    fn may_stop(&mut self) {
        match &mut self.stop {
            Some(0) => {
                self.stop = None;
                std::panic::resume_unwind(Box::new("stopped"));
            }
            Some(n) => *n -= 1,
            None => {}
        }
    }
}
pub type Shared = Rc<RefCell<Host>>;
pub struct Port(pub Shared, pub Option<Received>);
impl Transport for Port {
    fn send(&mut self, endpoint: SendEndpoint, out: &Outgoing) -> Result<(), RuntimeError> {
        if fault(Fault::Lost) {
            return Err(RuntimeError::InvalidMessage);
        }
        let req = Message::decode(out.as_bytes()).unwrap();
        let mut reply = Message::new();
        reply.sender_pid = 2;
        reply.tag = req.tag;
        reply.len = req.len;
        let host = &mut *self.0.borrow_mut();
        host.may_stop();
        match req.tag {
            key::TAG => {
                let header = key::Header::decode(&req.data[..key::SIZE]).unwrap();
                let mut body = req.data[key::HEADER..key::HEADER + header.length as usize].to_vec();
                if header.op == key::UNSEAL_RECORD {
                    assert_eq!(body.len() - key::RECORD_CONTEXT, 72);
                    host.unsealed.push(header.index);
                    if host.unsealed.len() > host.unseal_limit {
                        *body.last_mut().unwrap() ^= 1;
                    }
                }
                host.ticks += host.tick;
                let refused = FAULT.with(Cell::get).and_then(|(f, _)| match f {
                    Fault::Key(status) => fault(f).then_some(status),
                    _ => None,
                });
                let data = if let Some(status) = refused {
                    key::reply(&header, status, &[])
                } else if endpoint.handle().raw() == ((1u64 << 32) | 3) {
                    key::dispatch_random(&mut host.keys, &mut Noise, 0, host.ticks, &header, &body)
                } else {
                    key::dispatch_domain(&mut host.keys, &mut Noise, 0, &header, &body)
                };
                reply.data[..key::SIZE].copy_from_slice(&data);
            }
            upload::TAG => {
                let mut body: [u8; wire::SIZE] = req.data[..wire::SIZE].try_into().unwrap();
                if host.break_token && upload::token(&body) != 0 {
                    let token = upload::token(&body);
                    body = upload::wrap(body, token ^ 1);
                }
                // The endpoint fixes the domain; here the object tells which.
                let h = wire::header(&body);
                let domain = volume_core::domain_of(h.object as usize);
                if h.operation == wire::READ {
                    READS.with_borrow_mut(|reads| {
                        if let Some(reads) = reads {
                            reads.push((h.aux, h.count));
                        }
                    });
                }
                let data = host.volume.handle_for(domain, 1, &body, &mut host.disk);
                reply.data[..wire::SIZE].copy_from_slice(&data);
                if host.lose_commit_reply && wire::header(&body).operation == wire::COMMIT {
                    // Simulate a damaged acknowledgement after the service committed.
                    reply.data[..wire::SIZE].fill(0);
                }
            }
            _ => panic!("unexpected protocol"),
        }
        if fault(Fault::Unanswered) {
            return Err(RuntimeError::InvalidMessage);
        }
        self.1 = Some(Received::from_bytes(reply.encode(), reply.len as u64)?);
        host.may_stop();
        Ok(())
    }
    fn receive(&mut self, _: ReceiveEndpoint) -> Result<Received, RuntimeError> {
        Ok(self.1.take().unwrap())
    }
    fn yield_now(&mut self) -> Result<(), RuntimeError> {
        Ok(())
    }
    fn close(&mut self, _: Handle) -> Result<(), RuntimeError> {
        Ok(())
    }
}
pub fn send() -> SendEndpoint {
    SendEndpoint::from_handle(Handle::from_raw((1u64 << 32) | 1).unwrap())
}
pub fn receive() -> ReceiveEndpoint {
    ReceiveEndpoint::from_handle(Handle::from_raw((1u64 << 32) | 2).unwrap())
}
pub fn broker(host: &Shared, content: Option<u8>, search: Option<u8>) -> Broker<Port> {
    let session = Session::new(Port(host.clone(), None), 2, 0, send(), receive(), 4).unwrap();
    let key = |i| KeyIndex::new(i).unwrap();
    Broker::new(session, 0, 0, key(1), content.map(key), search.map(key)).unwrap()
}
pub fn document<'a>(host: &Shared, buffers: &'a mut [Vec<u8>; 3]) -> DocumentSession<'a, Port> {
    document_in(host, buffers, 0)
}
pub fn document_in<'a>(
    host: &Shared,
    buffers: &'a mut [Vec<u8>; 3],
    domain: usize,
) -> DocumentSession<'a, Port> {
    let port = Port(host.clone(), None);
    let v = VolumeSession::new(port, 17, 2, domain, send(), receive(), 4).unwrap();
    let [draft, original, staging] = buffers;
    DocumentSession::new(
        v,
        EditMode::ReadWrite,
        Buffers {
            draft,
            original,
            staging,
        },
    )
    .unwrap()
}
pub fn random(host: &Shared, epoch: u32) -> impl FnMut(&mut [u8]) -> Result<(), Format> {
    let tx = SendEndpoint::from_handle(Handle::from_raw((1u64 << 32) | 3).unwrap());
    let rx = ReceiveEndpoint::from_handle(Handle::from_raw((1u64 << 32) | 4).unwrap());
    let mut session =
        nieuw_os_keyring_random_client::Session::new(Port(host.clone(), None), tx, rx, 2, 4)
            .unwrap()
            .in_epoch(epoch);
    move |out| byuf_project::fill(&mut session, out)
}
