#![cfg(feature = "client")]
//! Real capability-engine envelopes and SUR1 receiver; the blit callback is a
//! host recorder/fault, never native display evidence.
use capability_core::{Cap, Engine, Message, SEND};
use nieuw_os_catalog_client::{Delivery, Transport};
use nieuw_os_sdk_runtime::{
    Error as RuntimeError, Handle, Outgoing, ReceiveEndpoint, Received, SendEndpoint,
};
use nieuw_os_surface_protocol::{
    client::{Error as ClientError, Session},
    *,
};
use std::{cell::RefCell, rc::Rc};

#[derive(Clone, Copy, Default)]
enum Fault {
    #[default]
    None,
    Drop,
    WrongPeer,
    WrongTag,
    Caps,
    WrongRequest,
    WrongPixels,
    Blit,
    AgainOnce,
    AgainAlways,
    UnknownSend,
    WrongEpoch,
    WrongFrame,
    WrongTile,
    WrongOperation,
    GridAsAck,
    OtherService,
    ServiceGrid,
    DropGrid,
    ExitPeer,
}
struct Host {
    engine: Box<Engine>,
    receiver: Receiver,
    send: u64,
    receive: u64,
    ingress: u64,
    reply: u64,
    wrong_reply: u64,
    fault: Fault,
    now: u64,
    published: Vec<Operation>,
    payloads: Vec<Vec<u8>>,
    closed: Vec<u64>,
    blits: usize,
    bytes: Vec<u8>,
    yields: usize,
    retire_on_yield: bool,
    retired: bool,
    empty_after_peer_exit: usize,
    close_failure: Option<u64>,
    send_calls: u64,
    receive_calls: u64,
}
impl Host {
    fn new() -> Rc<RefCell<Self>> {
        Self::configured(false)
    }
    fn new_retained() -> Rc<RefCell<Self>> {
        Self::configured(true)
    }
    fn configured(retained: bool) -> Rc<RefCell<Self>> {
        let mut engine = Box::new(Engine::new());
        for pid in 1..=3 {
            engine.register(pid).unwrap();
        }
        let ingress_root = engine.create_endpoint(2).unwrap();
        let ingress = engine
            .derive(2, ingress_root, capability_core::RECV)
            .unwrap();
        let send = engine.bootstrap_delegate(2, ingress_root, 1, SEND).unwrap();
        let receive = engine.create_endpoint(1).unwrap();
        let reply = engine.bootstrap_delegate(1, receive, 2, SEND).unwrap();
        let wrong_reply = engine.bootstrap_delegate(1, receive, 3, SEND).unwrap();
        let geometry = Geometry {
            width: 800,
            height: 600,
            assigned: Rectangle {
                x: 8,
                y: 24,
                width: if retained { 48 } else { 784 },
                height: if retained { 16 } else { 568 },
            },
            epoch: 11,
        };
        Rc::new(RefCell::new(Self {
            engine,
            receiver: if retained {
                Receiver::new_retained(1, geometry, 100).unwrap()
            } else {
                Receiver::new(1, geometry, 100).unwrap()
            },
            send,
            receive,
            ingress,
            reply,
            wrong_reply,
            fault: Fault::None,
            now: 0,
            published: Vec::new(),
            payloads: Vec::new(),
            closed: Vec::new(),
            blits: 0,
            bytes: Vec::new(),
            yields: 0,
            retire_on_yield: false,
            retired: false,
            empty_after_peer_exit: 0,
            close_failure: None,
            send_calls: 0,
            receive_calls: 0,
        }))
    }
    fn pump(&mut self) {
        while let Ok(message) = self.engine.receive(2, self.ingress) {
            assert_eq!(message.tag, TAG);
            assert_eq!(message.cap_count, 0);
            self.now += 1;
            let payload = &message.data[..message.len as usize];
            let reply = match self.receiver.accept(message.sender_pid, self.now, payload) {
                Ok(Action::Staged) => None,
                Ok(Action::Info(reply)) => Some(reply),
                Ok(
                    Action::Cursor(_, reply)
                    | Action::Documents(_, _, reply)
                    | Action::DocumentOpened(_, _, _, reply),
                ) => Some(reply),
                Ok(Action::Retain(reply)) => {
                    if matches!(self.fault, Fault::Drop) {
                        None
                    } else {
                        Some(reply)
                    }
                }
                Ok(Action::Commit(token)) => {
                    let fail = matches!(self.fault, Fault::Blit);
                    let blits = &mut self.blits;
                    let bytes = &mut self.bytes;
                    let reply = self
                        .receiver
                        .commit_with(token, self.now, |rectangle, pixels| {
                            *blits += 1;
                            assert!(rectangle.x >= 8 && rectangle.y >= 24);
                            *bytes = pixels.to_vec();
                            if fail {
                                Err(())
                            } else {
                                Ok(())
                            }
                        })
                        .unwrap();
                    if matches!(self.fault, Fault::ExitPeer) {
                        self.engine.exit(2).unwrap();
                        None
                    } else if matches!(self.fault, Fault::Drop) {
                        None
                    } else {
                        Some(reply)
                    }
                }
                Err(error) => self.receiver.reject(message.sender_pid, payload, error),
            };
            if let Some(reply) = reply {
                if matches!(self.fault, Fault::DropGrid) && reply.status() == Err(Error::Grid) {
                    continue;
                }
                let mut response = Message::new();
                response.tag = if matches!(self.fault, Fault::WrongTag) {
                    TAG + 1
                } else {
                    TAG
                };
                response.len = reply.bytes().len() as u32;
                response.data[..reply.bytes().len()].copy_from_slice(reply.bytes());
                if matches!(self.fault, Fault::WrongRequest) {
                    response.data[8] ^= 1;
                }
                if matches!(self.fault, Fault::WrongPixels) {
                    response.data[44] ^= 1;
                }
                for (fault, at) in [
                    (matches!(self.fault, Fault::WrongEpoch), 16),
                    (matches!(self.fault, Fault::WrongFrame), 24),
                    (matches!(self.fault, Fault::WrongTile), 32),
                ] {
                    if fault {
                        response.data[at] ^= 1;
                    }
                }
                if matches!(self.fault, Fault::WrongOperation) {
                    response.data[6..8]
                        .copy_from_slice(&(Operation::Begin as u16 | REPLY).to_le_bytes());
                }
                if matches!(self.fault, Fault::GridAsAck) {
                    response.data[40..44].fill(0);
                }
                if matches!(self.fault, Fault::OtherService | Fault::ServiceGrid) {
                    let status = if matches!(self.fault, Fault::OtherService) {
                        Error::Busy
                    } else {
                        Error::Grid
                    };
                    response.data[40..44].copy_from_slice(&(status as u32).to_le_bytes());
                    response.data[44..48].fill(0);
                }
                if matches!(self.fault, Fault::Caps) {
                    let handle = self.engine.create_endpoint(2).unwrap();
                    response.caps[0] = Cap {
                        handle,
                        rights: SEND,
                    };
                    response.cap_count = 1;
                }
                let (sender, send) = if matches!(self.fault, Fault::WrongPeer) {
                    (3, self.wrong_reply)
                } else {
                    (2, self.reply)
                };
                self.engine.send(sender, send, &response).unwrap();
            }
        }
    }
}
struct Port(Rc<RefCell<Host>>);
impl Transport for Port {
    fn send(&mut self, endpoint: SendEndpoint, message: &Outgoing) -> Result<(), RuntimeError> {
        let mut h = self.0.borrow_mut();
        h.send_calls += 1;
        if matches!(h.fault, Fault::AgainAlways) {
            return Err(RuntimeError::Kernel(-8));
        }
        if matches!(h.fault, Fault::AgainOnce) {
            h.fault = Fault::None;
            return Err(RuntimeError::Kernel(-8));
        }
        let decoded = Message::decode(message.as_bytes()).unwrap();
        let operation = Header::decode(&decoded.data[..decoded.len as usize])
            .unwrap()
            .operation;
        h.engine
            .send(1, endpoint.handle().raw(), &decoded)
            .map_err(|e| RuntimeError::Kernel(e.code() as i16))?;
        h.published.push(operation);
        h.payloads
            .push(decoded.data[..decoded.len as usize].to_vec());
        if matches!(h.fault, Fault::UnknownSend) {
            Err(RuntimeError::InvalidReturn)
        } else {
            Ok(())
        }
    }
    fn receive(&mut self, endpoint: ReceiveEndpoint) -> Result<Received, RuntimeError> {
        let mut h = self.0.borrow_mut();
        h.receive_calls += 1;
        h.pump();
        let message = match h.engine.receive(1, endpoint.handle().raw()) {
            Err(capability_core::Error::Again) if matches!(h.fault, Fault::ExitPeer) => {
                h.empty_after_peer_exit += 1;
                return Err(RuntimeError::Kernel(
                    capability_core::Error::Again.code() as i16
                ));
            }
            result => result.map_err(|e| RuntimeError::Kernel(e.code() as i16))?,
        };
        Received::from_bytes(message.encode(), message.len as u64)
    }
    fn yield_now(&mut self) -> Result<(), RuntimeError> {
        let mut h = self.0.borrow_mut();
        h.yields += 1;
        if h.retire_on_yield && !h.retired {
            assert_eq!(h.empty_after_peer_exit, 1);
            let handles = [h.send, h.receive];
            for handle in handles {
                h.engine.close(1, handle).unwrap();
            }
            h.retired = true;
        }
        Ok(())
    }
    fn close(&mut self, handle: Handle) -> Result<(), RuntimeError> {
        let mut h = self.0.borrow_mut();
        h.closed.push(handle.raw());
        h.engine
            .close(1, handle.raw())
            .map_err(|e| RuntimeError::Kernel(e.code() as i16))?;
        if h.close_failure == Some(handle.raw()) {
            Err(RuntimeError::InvalidReturn)
        } else {
            Ok(())
        }
    }
}
fn session(host: &Rc<RefCell<Host>>) -> Session<Port> {
    let h = host.borrow();
    Session::new(
        Port(Rc::clone(host)),
        2,
        11,
        SendEndpoint::from_handle(Handle::from_raw(h.send).unwrap()),
        ReceiveEndpoint::from_handle(Handle::from_raw(h.receive).unwrap()),
        4,
    )
    .unwrap()
}

fn roundtrip_impl() {
    let host = Host::new();
    let mut client = session(&host);
    let g = client.geometry().unwrap();
    host.borrow_mut().fault = Fault::AgainOnce;
    let pixels = [12, 34, 56, 0].repeat(256);
    client.blit(5, 0, g.rectangle(0).unwrap(), &pixels).unwrap();
    let h = host.borrow();
    assert_eq!(h.blits, 1);
    assert_eq!(h.bytes, pixels);
    assert_eq!(client.counts().send_calls, h.send_calls);
    assert_eq!(client.counts().receive_calls, h.receive_calls);
    assert_eq!(client.counts().sent_messages, h.published.len() as u64);
    assert_eq!(
        client.counts().sent_bytes,
        h.payloads.iter().map(|p| p.len() as u64).sum::<u64>()
    );
    assert_eq!(
        client.counts().send_calls,
        client.counts().sent_messages + 1
    );
    assert_eq!(client.counts().committed_tiles, 1);
    assert_eq!(client.counts().solid_tiles, 0);
    assert_eq!(
        h.published
            .iter()
            .filter(|op| **op == Operation::Begin)
            .count(),
        1
    );
    assert_eq!(
        h.published
            .iter()
            .filter(|op| **op == Operation::Chunk)
            .count(),
        5
    );
    assert_eq!(
        h.published
            .iter()
            .filter(|op| **op == Operation::Commit)
            .count(),
        1
    );
    drop(h);
    client.close().unwrap();
    client.close().unwrap();
    assert_eq!(host.borrow().closed.len(), 2);
}
fn cursor_impl() {
    // ADR-CURSOR-APP-ROLE-20261217 items 5 and 6: opt-in, change-only sending.
    let host = Host::new();
    host.borrow_mut().receiver.enable_cursor();
    let mut client = session(&host);
    assert_eq!(client.enable_cursor(), Err(ClientError::NotReady));
    let g = client.geometry().unwrap();
    assert_eq!(client.set_cursor(1), Err(ClientError::Configuration));
    client.enable_cursor().unwrap();
    client.set_cursor(0).unwrap();
    client.set_cursor(1).unwrap();
    client.set_cursor(1).unwrap();
    for code in CURSOR_COMPOSITOR_OWNED {
        assert_eq!(client.set_cursor(code), Err(ClientError::Configuration));
    }
    client.set_cursor(18).unwrap();
    let sent: Vec<u32> = host
        .borrow()
        .payloads
        .iter()
        .filter(|p| u16::from_le_bytes([p[6], p[7]]) == Operation::Cursor as u16)
        .map(|p| u32::from_le_bytes(p[40..44].try_into().unwrap()))
        .collect();
    assert_eq!(sent, [1, 18]);
    let pixels = [12, 34, 56, 0].repeat(256);
    client.blit(1, 0, g.rectangle(0).unwrap(), &pixels).unwrap();
    assert!(!client.is_closed());
    host.borrow_mut().fault = Fault::WrongPixels;
    assert!(matches!(
        client.set_cursor(1),
        Err(ClientError::Protocol { .. })
    ));
    assert!(client.is_closed());
}
fn documents_impl() {
    let host = Host::new();
    host.borrow_mut().receiver.enable_documents();
    let mut client = session(&host);
    let mut names = Documents::EMPTY;
    assert_eq!(client.send_documents(1, &names), Err(ClientError::NotReady));
    client.geometry().unwrap();
    client.send_documents(1, &names).unwrap();
    while names.push(&"n".repeat(MAX_DOCUMENT_NAME)) {}
    client.send_documents(2, &names).unwrap();
    client.document_opened(2, 6, Opened::Refused).unwrap();
    assert!(!client.is_closed());
    // Without the receiver's consent there is no answer.
    let host = Host::new();
    let mut client = session(&host);
    client.geometry().unwrap();
    assert!(client.send_documents(1, &names).is_err());
}
fn wrong_binding_impl() {
    for fault in [
        Fault::WrongPeer,
        Fault::WrongTag,
        Fault::Caps,
        Fault::WrongRequest,
        Fault::WrongPixels,
    ] {
        let host = Host::new();
        let mut client = session(&host);
        let g = client.geometry().unwrap();
        host.borrow_mut().fault = fault;
        assert!(matches!(
            client.blit(1, 0, g.rectangle(0).unwrap(), &[0; 1024]),
            Err(ClientError::Protocol { .. })
        ));
        assert!(client.is_closed());
        assert_eq!(
            host.borrow().closed.len(),
            if matches!(fault, Fault::Caps) { 3 } else { 2 }
        );
        assert!(host.borrow().engine.check_invariants());
    }
}
fn lost_reply_impl() {
    let host = Host::new();
    let mut client = session(&host);
    let g = client.geometry().unwrap();
    host.borrow_mut().fault = Fault::Drop;
    assert!(matches!(
        client.blit(1, 0, g.rectangle(0).unwrap(), &[0; 1024]),
        Err(ClientError::Interrupted {
            delivery: Delivery::Enqueued,
            ..
        })
    ));
    assert_eq!(host.borrow().blits, 1);
    let published = host.borrow().published.len();
    assert_eq!(
        client.blit(1, 0, g.rectangle(0).unwrap(), &[0; 1024]),
        Err(ClientError::Closed)
    );
    assert_eq!(host.borrow().published.len(), published);
}
fn peer_exit_retirement_impl() {
    let host = Host::new();
    {
        let mut h = host.borrow_mut();
        // Match the native reply graph without an app SEND root or an extra
        // live sender keeping the reply object referenced.
        let root = h.receive;
        let receiver = h.engine.derive(1, root, capability_core::RECV).unwrap();
        h.engine.close(1, root).unwrap();
        let wrong_reply = h.wrong_reply;
        h.engine.close(3, wrong_reply).unwrap();
        h.receive = receiver;
    }
    let h = host.borrow();
    let mut client = Session::new(
        Port(host.clone()),
        2,
        11,
        SendEndpoint::from_handle(Handle::from_raw(h.send).unwrap()),
        ReceiveEndpoint::from_handle(Handle::from_raw(h.receive).unwrap()),
        100_000,
    )
    .unwrap();
    drop(h);
    let geometry = client.geometry().unwrap();
    {
        let mut h = host.borrow_mut();
        h.fault = Fault::ExitPeer;
        h.retire_on_yield = true;
    }
    assert!(matches!(
        client.blit(1, 0, geometry.rectangle(0).unwrap(), &[0; 1024]),
        Err(ClientError::Interrupted {
            delivery: Delivery::Enqueued,
            runtime: Some(RuntimeError::Kernel(-4)),
            ..
        })
    ));
    assert!(client.is_closed());
    let h = host.borrow();
    assert!(h.retired);
    assert_eq!(h.empty_after_peer_exit, 1);
    assert_eq!(h.yields, 1, "must not exhaust the 100,000-poll budget");
    assert_eq!(h.blits, 1, "the actual tile copy preceded the lost reply");
    assert_eq!(h.receiver.completed_frame(), None);
    assert_eq!(
        h.published
            .iter()
            .filter(|op| **op == Operation::Commit)
            .count(),
        1
    );
    let publications = h.published.len();
    assert_eq!(h.closed, [h.send, h.receive]);
    assert!(h.engine.check_invariants());
    drop(h);
    assert_eq!(
        client.blit(1, 0, geometry.rectangle(0).unwrap(), &[0; 1024]),
        Err(ClientError::Closed)
    );
    assert_eq!(host.borrow().published.len(), publications);
}
fn retirement_cleanup_impl() {
    for explicit in [false, true] {
        let host = Host::new();
        let mut client = session(&host);
        let send = host.borrow().send;
        host.borrow_mut().engine.close(1, send).unwrap();
        let result = if explicit {
            client.retire()
        } else {
            client.close()
        };
        assert_eq!(
            result,
            if explicit {
                Ok(())
            } else {
                Err(RuntimeError::Kernel(-4))
            }
        );
        assert_eq!(host.borrow().closed.len(), 2);
        assert!(client.is_closed());
    }
    let host = Host::new();
    let mut client = session(&host);
    {
        let mut h = host.borrow_mut();
        let send = h.send;
        h.engine.close(1, send).unwrap();
        h.close_failure = Some(h.receive);
    }
    assert_eq!(client.retire(), Err(RuntimeError::InvalidReturn));
    assert_eq!(host.borrow().closed.len(), 2);
    assert!(client.is_closed());
    assert!(host.borrow().engine.check_invariants());
}
fn failures_impl() {
    for fault in [Fault::AgainAlways, Fault::UnknownSend, Fault::Blit] {
        let host = Host::new();
        let mut client = session(&host);
        let g = client.geometry().unwrap();
        host.borrow_mut().fault = fault;
        let error = client
            .blit(1, 0, g.rectangle(0).unwrap(), &[0; 1024])
            .unwrap_err();
        match fault {
            Fault::AgainAlways => assert!(matches!(
                error,
                ClientError::Interrupted {
                    delivery: Delivery::NotEnqueued,
                    ..
                }
            )),
            Fault::UnknownSend => assert!(matches!(
                error,
                ClientError::Interrupted {
                    delivery: Delivery::Unknown,
                    ..
                }
            )),
            Fault::Blit => assert!(matches!(
                error,
                ClientError::Service {
                    error: Error::Blit,
                    ..
                }
            )),
            _ => unreachable!(),
        }
        assert!(client.is_closed());
        assert_eq!(host.borrow().closed.len(), 2);
    }
}
fn preflight_impl() {
    let host = Host::new();
    let mut client = session(&host);
    assert_eq!(
        client.blit(
            1,
            0,
            Rectangle {
                x: 0,
                y: 0,
                width: 32,
                height: 8
            },
            &[0; 1024]
        ),
        Err(ClientError::NotReady)
    );
    let g = client.geometry().unwrap();
    let before = host.borrow().published.len();
    assert_eq!(
        client.blit(1, 1, g.rectangle(1).unwrap(), &[0; 1024]),
        Err(ClientError::InvalidTile)
    );
    let mut pixels = [0; 1024];
    pixels[3] = 1;
    assert_eq!(
        client.blit(1, 0, g.rectangle(0).unwrap(), &pixels),
        Err(ClientError::InvalidTile)
    );
    assert_eq!(host.borrow().published.len(), before);
    assert!(!client.is_closed());
}
fn isolation_probe_impl() {
    let host = Host::new();
    let mut client = session(&host);
    assert_eq!(client.verify_isolation_probe(), Err(ClientError::NotReady));
    assert!(host.borrow().published.is_empty());
    let geometry = client.geometry().unwrap();
    host.borrow_mut().fault = Fault::AgainOnce;
    client.verify_isolation_probe().unwrap();
    assert!(!client.is_closed());
    {
        let h = host.borrow();
        assert!(h.closed.is_empty());
        assert_eq!(h.blits, 0);
        assert_eq!(h.payloads.len(), 2);
        let begin = &h.payloads[1];
        let header = Header::decode(begin).unwrap();
        let tile = geometry.rectangle(0).unwrap();
        assert_eq!(header.operation, Operation::Begin);
        assert_eq!((header.request, header.frame, header.tile), (2, 1, 0));
        assert_eq!(header.arg0, u32::from(geometry.assigned.width));
        assert_eq!(header.arg1, tile.y);
        assert_eq!(begin.len(), 56);
        assert_eq!(
            u16::from_le_bytes(begin[48..50].try_into().unwrap()),
            tile.width
        );
        assert_eq!(
            u16::from_le_bytes(begin[50..52].try_into().unwrap()),
            tile.height
        );
        assert_eq!(
            u32::from_le_bytes(begin[52..56].try_into().unwrap()) as usize,
            tile.bytes()
        );
        assert_eq!(h.receiver.completed_frame(), None);
    }
    client
        .blit(1, 0, geometry.rectangle(0).unwrap(), &[0; 1024])
        .unwrap();
    assert_eq!(host.borrow().blits, 1);
    assert_eq!(
        Header::decode(&host.borrow().payloads[2]).unwrap().request,
        3
    );
    let before = host.borrow().published.len();
    assert_eq!(
        client.verify_isolation_probe(),
        Err(ClientError::InvalidTile)
    );
    assert_eq!(host.borrow().published.len(), before);
}
fn isolation_binding_impl() {
    for fault in [
        Fault::WrongPeer,
        Fault::WrongTag,
        Fault::WrongRequest,
        Fault::WrongEpoch,
        Fault::WrongFrame,
        Fault::WrongTile,
        Fault::WrongOperation,
        Fault::WrongPixels,
        Fault::Caps,
        Fault::GridAsAck,
    ] {
        let host = Host::new();
        let mut client = session(&host);
        client.geometry().unwrap();
        host.borrow_mut().fault = fault;
        assert!(matches!(
            client.verify_isolation_probe(),
            Err(ClientError::Protocol { .. })
        ));
        assert!(client.is_closed());
        assert_eq!(host.borrow().blits, 0);
        assert_eq!(
            host.borrow().closed.len(),
            if matches!(fault, Fault::Caps) { 3 } else { 2 }
        );
        assert!(host.borrow().engine.check_invariants());
    }
}
fn isolation_failures_impl() {
    let host = Host::new();
    let mut client = session(&host);
    client.geometry().unwrap();
    host.borrow_mut().fault = Fault::OtherService;
    assert!(matches!(
        client.verify_isolation_probe(),
        Err(ClientError::Service {
            error: Error::Busy,
            ..
        })
    ));
    assert!(client.is_closed());
    let host = Host::new();
    let mut client = session(&host);
    client.geometry().unwrap();
    host.borrow_mut().fault = Fault::DropGrid;
    assert!(matches!(
        client.verify_isolation_probe(),
        Err(ClientError::Interrupted {
            delivery: Delivery::Enqueued,
            ..
        })
    ));
    assert!(client.is_closed());
    assert_eq!(host.borrow().published, [Operation::Info, Operation::Begin]);

    // Grid is tolerated only by the explicit diagnostic. Ordinary blit keeps
    // its existing fail-closed behavior even for that same service status.
    let host = Host::new();
    let mut client = session(&host);
    let geometry = client.geometry().unwrap();
    host.borrow_mut().fault = Fault::ServiceGrid;
    assert!(matches!(
        client.blit(1, 0, geometry.rectangle(0).unwrap(), &[0; 1024]),
        Err(ClientError::Service {
            error: Error::Grid,
            ..
        })
    ));
    assert!(client.is_closed());
    assert_eq!(host.borrow().closed.len(), 2);
}

fn complete_retained_baseline(client: &mut Session<Port>, geometry: Geometry, frame: u64) {
    for tile in 0..geometry.tiles() {
        let rect = geometry.rectangle(tile).unwrap();
        let pixels = [17, 29, 43, 0].repeat(rect.bytes() / 4);
        client.blit(frame, tile, rect, &pixels).unwrap();
        assert_eq!(
            client.retained_base(),
            (tile + 1 == geometry.tiles()).then_some(frame)
        );
    }
}

fn retained_coverage_and_counts_impl() {
    let host = Host::new_retained();
    let mut client = session(&host);
    assert_eq!(client.enable_retained(), Err(ClientError::NotReady));
    let geometry = client.geometry().unwrap();
    assert_eq!(client.retain(1, 0, 1), Err(ClientError::Configuration));
    client.enable_retained().unwrap();
    client.enable_retained().unwrap();
    assert_eq!(client.retain(1, 0, 1), Err(ClientError::NotReady));
    assert_eq!(host.borrow().published, [Operation::Info]);
    complete_retained_baseline(&mut client, geometry, 7);
    assert_eq!(client.enable_retained(), Err(ClientError::Configuration));
    let before = host.borrow().published.len();
    for (frame, tile, count) in [(8, 1, 1), (8, 0, 0), (8, 0, 257), (8, 0, 5), (6, 0, 1)] {
        assert_eq!(
            client.retain(frame, tile, count),
            Err(ClientError::InvalidTile)
        );
    }
    assert_eq!(host.borrow().published.len(), before);
    assert!(!client.is_closed());
    client.retain(8, 0, geometry.tiles() as u32).unwrap();
    assert_eq!(client.retained_base(), Some(8));
    let counts = client.counts();
    assert_eq!(counts.committed_tiles, 4);
    assert_eq!(counts.solid_tiles, 4);
    assert_eq!(counts.retained_runs, 1);
    assert_eq!(counts.retained_tiles, 4);
    assert_eq!(counts.completed_frames, 2);
    let h = host.borrow();
    assert_eq!(h.blits, 4, "retained coverage is not a fabricated blit");
    assert_eq!(h.receiver.completed_frame(), Some(8));
    assert_eq!(h.receiver.retained_base(), Some(8));
    assert_eq!(counts.send_calls, h.send_calls);
    assert_eq!(counts.receive_calls, h.receive_calls);
    assert_eq!(counts.sent_messages, h.published.len() as u64);
    assert_eq!(
        counts.sent_bytes,
        h.payloads.iter().map(|p| p.len() as u64).sum::<u64>()
    );
    assert_eq!(counts.sent_messages, 10); // INFO + four SOLID/COMMIT pairs + RETAIN.
    assert_eq!(counts.sent_bytes, 48 + 4 * (60 + 48) + 56);
    let bytes = h.payloads.last().unwrap();
    let header = Header::decode(bytes).unwrap();
    assert_eq!(header.operation, Operation::Retain);
    assert_eq!(
        (header.frame, header.tile, header.arg0, header.arg1),
        (8, 0, 4, 0)
    );
    assert_eq!(u64::from_le_bytes(bytes[48..56].try_into().unwrap()), 7);
    drop(h);
    client.close().unwrap();
    assert_eq!(client.retained_base(), None);
}

fn solid_is_exact_and_legacy_stays_unchanged_impl() {
    let host = Host::new_retained();
    let mut client = session(&host);
    let geometry = client.geometry().unwrap();
    client.enable_retained().unwrap();
    let first = geometry.rectangle(0).unwrap();
    let pixels = [3, 4, 5, 0].repeat(first.bytes() / 4);
    client.blit(1, 0, first, &pixels).unwrap();
    assert_eq!(host.borrow().bytes, pixels);
    let second = geometry.rectangle(1).unwrap();
    let mut pixels = [3, 4, 5, 0].repeat(second.bytes() / 4);
    *pixels.last_mut().unwrap() = 0;
    let last_pixel = pixels.len() - 4;
    pixels[last_pixel] ^= 1; // One distinct pixel must use the regular chunk path.
    client.blit(1, 1, second, &pixels).unwrap();
    let h = host.borrow();
    assert_eq!(h.bytes, pixels);
    assert_eq!(
        h.published,
        [
            Operation::Info,
            Operation::SolidBegin,
            Operation::Commit,
            Operation::Begin,
            Operation::Chunk,
            Operation::Chunk,
            Operation::Chunk,
            Operation::Commit
        ]
    );
    assert_eq!(client.counts().committed_tiles, 2);
    assert_eq!(client.counts().solid_tiles, 1);
    assert_eq!(client.retained_base(), None);
    drop(h);

    let legacy = Host::new();
    let mut client = session(&legacy);
    let geometry = client.geometry().unwrap();
    client
        .blit(1, 0, geometry.rectangle(0).unwrap(), &[0; 1024])
        .unwrap();
    assert!(!legacy.borrow().published.contains(&Operation::SolidBegin));
    assert_eq!(client.counts().solid_tiles, 0);
}

fn retained_failures_never_ack_or_fallback_impl() {
    for fault in [
        Fault::Drop,
        Fault::WrongPeer,
        Fault::WrongTag,
        Fault::Caps,
        Fault::WrongRequest,
        Fault::WrongEpoch,
        Fault::WrongFrame,
        Fault::WrongTile,
        Fault::WrongOperation,
        Fault::WrongPixels,
        Fault::OtherService,
        Fault::UnknownSend,
    ] {
        let host = Host::new_retained();
        let mut client = session(&host);
        let geometry = client.geometry().unwrap();
        client.enable_retained().unwrap();
        complete_retained_baseline(&mut client, geometry, 1);
        host.borrow_mut().fault = fault;
        let before = host.borrow().published.len();
        assert!(client.retain(2, 0, geometry.tiles() as u32).is_err());
        assert!(client.is_closed());
        assert_eq!(client.retained_base(), None);
        assert_eq!(client.counts().retained_runs, 0);
        assert_eq!(client.counts().retained_tiles, 0);
        assert_eq!(client.counts().completed_frames, 1);
        let h = host.borrow();
        assert_eq!(&h.published[before..], &[Operation::Retain]);
        let after = h.published.len();
        drop(h);
        assert_eq!(client.retain(2, 0, 1), Err(ClientError::Closed));
        assert_eq!(host.borrow().published.len(), after);
    }
}

fn partial_supersede_preserves_confirmed_base_and_requires_changed_tile_blit_impl() {
    let host = Host::new_retained();
    let mut client = session(&host);
    let geometry = client.geometry().unwrap();
    client.enable_retained().unwrap();
    complete_retained_baseline(&mut client, geometry, 1);
    let first = geometry.rectangle(0).unwrap();
    let pixels = [61, 62, 63, 0].repeat(first.bytes() / 4);
    client.blit(2, 0, first, &pixels).unwrap();
    assert_eq!(client.retained_base(), Some(1));
    assert_eq!(host.borrow().receiver.retained_base(), Some(1));
    // Frame 2 was superseded. Replay the changed tile, then retain only tiles
    // which have not changed since the complete confirmed frame-1 baseline.
    client.blit(3, 0, first, &pixels).unwrap();
    client.retain(3, 1, 3).unwrap();
    assert_eq!(client.retained_base(), Some(3));
    assert_eq!(host.borrow().receiver.completed_frame(), Some(3));
    assert_eq!(client.counts().completed_frames, 2);
    assert_eq!(client.counts().committed_tiles, 6);
    assert_eq!(client.counts().retained_tiles, 3);
}
fn retained_sparse_blit_then_sequential_retain_impl() {
    let host = Host::new_retained();
    let mut client = session(&host);
    let geometry = client.geometry().unwrap();
    client.enable_retained().unwrap();
    complete_retained_baseline(&mut client, geometry, 1);
    let rect = geometry.rectangle(2).unwrap();
    let pixels = [9, 8, 7, 0].repeat(rect.bytes() / 4);
    client.blit(2, 2, rect, &pixels).unwrap();
    assert_eq!(client.retained_base(), Some(1));
    client.retain(2, 3, 1).unwrap();
    assert_eq!(client.retained_base(), Some(2));
    assert_eq!(host.borrow().receiver.retained_base(), Some(2));
    assert_eq!(host.borrow().receiver.completed_frame(), Some(2));
    // Sparse skipping applies to tile writes only; RETAIN stays sequential.
    let before = host.borrow().published.len();
    assert_eq!(client.retain(3, 1, 1), Err(ClientError::InvalidTile));
    assert_eq!(host.borrow().published.len(), before);
    assert!(!client.is_closed());
    assert_eq!(client.counts().completed_frames, 2);
}
fn sparse_impl() {
    let host = Host::new();
    let mut client = session(&host);
    let g = client.geometry().unwrap();
    let tile = |index: u64| {
        let r = g.rectangle(index).unwrap();
        (r, vec![0; r.bytes()])
    };
    for index in 0..g.tiles() {
        let (r, pixels) = tile(index);
        client.blit(1, index, r, &pixels).unwrap();
    }
    let last = g.tiles() - 1;
    let (r, pixels) = tile(5);
    client.blit(2, 5, r, &pixels).unwrap();
    let before = host.borrow().published.len();
    let (r, pixels) = tile(3);
    assert_eq!(client.blit(2, 3, r, &pixels), Err(ClientError::InvalidTile));
    assert_eq!(host.borrow().published.len(), before);
    let (r, pixels) = tile(last);
    client.blit(2, last, r, &pixels).unwrap();
    assert_eq!(host.borrow().blits as u64, g.tiles() + 2);
    assert_eq!(host.borrow().receiver.completed_frame(), Some(2));
}
macro_rules! scenario {
    ($name:ident,$body:ident) => {
        #[test]
        fn $name() {
            std::thread::Builder::new()
                .stack_size(8 * 1024 * 1024)
                .spawn($body)
                .unwrap()
                .join()
                .unwrap();
        }
    };
}
scenario!(
    actual_capability_envelopes_roundtrip_without_republishing_after_eagain,
    roundtrip_impl
);
scenario!(
    wrong_peer_tag_caps_request_and_pixel_count_fail_closed,
    wrong_binding_impl
);
scenario!(
    lost_reply_is_not_ack_and_never_replays_a_published_tile,
    lost_reply_impl
);
scenario!(
    explicit_retirement_unblocks_lost_reply_after_real_peer_exit_without_replaying_tile,
    peer_exit_retirement_impl
);
scenario!(
    only_explicit_retirement_tolerates_bad_handle_and_preserves_other_cleanup_errors,
    retirement_cleanup_impl
);
scenario!(
    bounded_unsent_unknown_send_and_backend_failure_are_distinct,
    failures_impl
);
scenario!(
    invalid_grid_and_noncanonical_pixels_fail_before_any_send,
    preflight_impl
);
scenario!(
    real_grid_probe_consumes_only_request_and_next_real_blit_works,
    isolation_probe_impl
);
scenario!(
    probe_requires_exact_grid_peer_tag_correlation_and_no_caps,
    isolation_binding_impl
);
scenario!(
    only_explicit_probe_tolerates_grid_and_lost_reply_is_not_success,
    isolation_failures_impl
);
scenario!(
    retained_ack_requires_full_baseline_and_exact_sequential_coverage,
    retained_coverage_and_counts_impl
);
scenario!(
    solid_begin_requires_every_exact_pixel_and_legacy_keeps_chunks,
    solid_is_exact_and_legacy_stays_unchanged_impl
);
scenario!(
    retained_loss_wrong_binding_count_and_unknown_send_close_without_fallback,
    retained_failures_never_ack_or_fallback_impl
);
scenario!(
    partial_supersede_keeps_base_without_certifying_abandoned_frame,
    partial_supersede_preserves_confirmed_base_and_requires_changed_tile_blit_impl
);
scenario!(
    sparse_frames_follow_one_complete_frame_and_never_go_back,
    sparse_impl
);
scenario!(
    retained_sparse_tile_writes_keep_sequential_retain_coverage,
    retained_sparse_blit_then_sequential_retain_impl
);

// SUR1 version 2, batched commit replies (R02 L1 design, section 8). A separate
// harness drives a batch-capable receiver, so the scenarios above stay as is.
use nieuw_os_surface_protocol::client::BatchTile;
type Edit = Option<fn(&mut [u8])>;
struct Batch {
    host: Host,
    /// Rewrites published payloads after the client's preflight.
    send_edit: Edit,
    /// Rewrites every reply payload.
    reply_edit: Edit,
    /// The transport clock, advanced by `tick` on every send call.
    clock: u64,
    tick: u64,
}
impl Batch {
    /// Four tiles (32+16 by 8+8 pixels) behind `Receiver::new_retained_batched`.
    fn new() -> Rc<RefCell<Self>> {
        Self::sized(48, 16)
    }
    /// The same receiver with a `width` by `height` assigned rectangle.
    fn sized(width: u16, height: u16) -> Rc<RefCell<Self>> {
        let Ok(host) = Rc::try_unwrap(Host::new_retained()) else {
            unreachable!()
        };
        let mut host = host.into_inner();
        let geometry = Geometry {
            width: 800,
            height: 600,
            assigned: Rectangle {
                x: 8,
                y: 24,
                width,
                height,
            },
            epoch: 11,
        };
        host.receiver = Receiver::new_retained_batched(1, geometry, 100).unwrap();
        Rc::new(RefCell::new(Self {
            host,
            send_edit: None,
            reply_edit: None,
            clock: 0,
            tick: 0,
        }))
    }
    /// The compositor pass: a deferred commit is blitted and sends nothing.
    fn pump(&mut self) {
        let h = &mut self.host;
        while let Ok(message) = h.engine.receive(2, h.ingress) {
            h.now += 1;
            let payload = &message.data[..message.len as usize];
            let reply = match h.receiver.accept(message.sender_pid, h.now, payload) {
                Ok(Action::Staged) => None,
                Ok(Action::Info(reply) | Action::Retain(reply) | Action::Cursor(_, reply)) => {
                    Some(reply)
                }
                Ok(Action::Documents(..) | Action::DocumentOpened(..)) => unreachable!(),
                Ok(Action::Commit(token)) => {
                    let blits = &mut h.blits;
                    h.receiver
                        .commit_batched(token, h.now, |_, _| {
                            *blits += 1;
                            Ok::<(), ()>(())
                        })
                        .unwrap()
                }
                Err(error) => h.receiver.reject(message.sender_pid, payload, error),
            };
            if let Some(reply) = reply {
                let mut response = Message::new();
                response.tag = TAG;
                response.len = reply.bytes().len() as u32;
                let bytes = &mut response.data[..reply.bytes().len()];
                bytes.copy_from_slice(reply.bytes());
                if let Some(edit) = self.reply_edit {
                    edit(bytes);
                }
                h.engine.send(2, h.reply, &response).unwrap();
            }
        }
    }
}
/// A clock that stays at 0, so the batch deadline never passes.
struct BatchPort(Rc<RefCell<Batch>>);
impl Transport for BatchPort {
    fn send(&mut self, endpoint: SendEndpoint, message: &Outgoing) -> Result<(), RuntimeError> {
        let mut b = self.0.borrow_mut();
        b.clock += b.tick;
        let mut decoded = Message::decode(message.as_bytes()).unwrap();
        let payload = &mut decoded.data[..decoded.len as usize];
        if let Some(edit) = b.send_edit {
            edit(payload);
        }
        let operation = Header::decode_versioned(payload).unwrap().0.operation;
        let payload = payload.to_vec();
        let h = &mut b.host;
        h.engine
            .send(1, endpoint.handle().raw(), &decoded)
            .map_err(|e| RuntimeError::Kernel(e.code() as i16))?;
        h.published.push(operation);
        h.payloads.push(payload);
        Ok(())
    }
    fn receive(&mut self, endpoint: ReceiveEndpoint) -> Result<Received, RuntimeError> {
        let mut b = self.0.borrow_mut();
        b.pump();
        let message = b
            .host
            .engine
            .receive(1, endpoint.handle().raw())
            .map_err(|e| RuntimeError::Kernel(e.code() as i16))?;
        Received::from_bytes(message.encode(), message.len as u64)
    }
    /// The compositor drains its full ingress queue while the client yields.
    fn yield_now(&mut self) -> Result<(), RuntimeError> {
        self.0.borrow_mut().pump();
        Ok(())
    }
    fn close(&mut self, handle: Handle) -> Result<(), RuntimeError> {
        let mut b = self.0.borrow_mut();
        b.host.closed.push(handle.raw());
        b.host
            .engine
            .close(1, handle.raw())
            .map_err(|e| RuntimeError::Kernel(e.code() as i16))
    }
    fn reply_deadline(&mut self, ticks: u64) -> Result<Option<u64>, RuntimeError> {
        Ok(Some(self.0.borrow().clock + ticks))
    }
}
fn batch_client(batch: &Rc<RefCell<Batch>>) -> Session<BatchPort> {
    let (send, receive) = (batch.borrow().host.send, batch.borrow().host.receive);
    Session::new(
        BatchPort(Rc::clone(batch)),
        2,
        11,
        SendEndpoint::from_handle(Handle::from_raw(send).unwrap()),
        ReceiveEndpoint::from_handle(Handle::from_raw(receive).unwrap()),
        4,
    )
    .unwrap()
}
/// A version-1 session past authenticated INFO.
fn batch_session(batch: &Rc<RefCell<Batch>>) -> (Session<BatchPort>, Geometry) {
    let mut client = batch_client(batch);
    let g = client.geometry().unwrap();
    assert_eq!(g.tiles(), 4);
    (client, g)
}
fn batched(batch: &Rc<RefCell<Batch>>) -> (Session<BatchPort>, Geometry) {
    let (mut client, g) = batch_session(batch);
    client.enable_batched().unwrap();
    (client, g)
}
static PIXELS: [u8; 1024] = [0; 1024];
fn tiles(g: Geometry, range: std::ops::Range<u64>) -> Vec<BatchTile<'static>> {
    range
        .map(|tile| {
            let rectangle = g.rectangle(tile).unwrap();
            BatchTile {
                tile,
                rectangle,
                pixels: &PIXELS[..rectangle.bytes()],
            }
        })
        .collect()
}
/// Versions of every published payload after INFO.
fn versions(batch: &Rc<RefCell<Batch>>) -> Vec<u16> {
    batch.borrow().host.payloads[1..]
        .iter()
        .map(|p| u16::from_le_bytes([p[4], p[5]]))
        .collect()
}
/// The session is closed and confirms nothing beyond `committed`/`cursor`.
fn unconfirmed(client: &Session<BatchPort>, committed: u64, cursor: (u64, u64)) {
    assert!(client.is_closed());
    assert_eq!(client.counts().committed_tiles, committed);
    assert_eq!(client.cursor(), cursor);
}

fn batched_roundtrip_impl() {
    let batch = Batch::new();
    let (mut client, g) = batched(&batch);
    assert_eq!(client.counts().max_batch_ticks, 0);
    // One tick per send call: the batch duration is the batch's send calls.
    batch.borrow_mut().tick = 1;
    let before = client.counts().send_calls;
    // Four tiles, 24 messages: more than the 16-slot ingress queue holds.
    client.blit_batch(1, &tiles(g, 0..4)).unwrap();
    let first = client.counts().send_calls - before;
    assert!(first >= 24);
    assert_eq!(client.counts().max_batch_ticks, first);
    batch.borrow_mut().tick = 0;
    {
        let b = batch.borrow();
        assert_eq!(b.host.blits, 4);
        assert_eq!(b.host.receiver.completed_frame(), Some(1));
        let commits: Vec<u32> = b
            .host
            .payloads
            .iter()
            .filter(|p| p[6..8] == (Operation::Commit as u16).to_le_bytes())
            .map(|p| u32::from_le_bytes(p[40..44].try_into().unwrap()))
            .collect();
        assert_eq!(commits, [1, 1, 1, 0]);
    }
    assert!(client.counts().send_calls > client.counts().sent_messages);
    let counts = client.counts();
    assert_eq!((counts.committed_tiles, counts.completed_frames), (4, 1));
    assert_eq!(client.cursor(), (1, 4));
    // A sparse batch after the complete frame, then `blit` as a batch of one.
    let all = tiles(g, 0..4);
    client.blit_batch(2, &[all[1], all[3]]).unwrap();
    assert_eq!(client.cursor(), (2, 4));
    client.blit(3, 0, all[0].rectangle, all[0].pixels).unwrap();
    assert_eq!(client.cursor(), (3, 1));
    assert_eq!(client.counts().committed_tiles, 7);
    assert_eq!(batch.borrow().host.blits, 7);
    // Shorter batches never lower the recorded maximum.
    assert_eq!(client.counts().max_batch_ticks, first);
    assert!(versions(&batch).iter().all(|v| *v == BATCH_VERSION));
    // Preflight refuses every invalid batch before any send.
    let sent = batch.borrow().host.payloads.len();
    let shifted = BatchTile {
        rectangle: all[0].rectangle,
        ..all[2]
    };
    let five: Vec<_> = all.iter().chain(&all[..1]).copied().collect();
    for (frame, bad) in [
        (4, &[][..]),
        (4, &five[..]),
        (4, &[all[3], all[0]][..]),
        (4, &[all[1], all[1]][..]),
        (3, &[all[0]][..]),
        (4, &[shifted][..]),
        (0, &[all[0]][..]),
    ] {
        assert_eq!(client.blit_batch(frame, bad), Err(ClientError::InvalidTile));
    }
    assert_eq!(batch.borrow().host.payloads.len(), sent);
    assert!(!client.is_closed());
    // Retained: uniform tiles go out as SolidBegin in the batch, and Retain
    // runs in version 2 after the batch reply.
    let batch = Batch::new();
    let (mut client, g) = batched(&batch);
    client.enable_retained().unwrap();
    client.blit_batch(1, &tiles(g, 0..4)).unwrap();
    assert_eq!(client.counts().solid_tiles, 4);
    assert_eq!(client.retained_base(), Some(1));
    client.retain(2, 0, 4).unwrap();
    assert_eq!(client.retained_base(), Some(2));
    let b = batch.borrow();
    let solid = b
        .host
        .published
        .iter()
        .filter(|op| **op == Operation::SolidBegin);
    assert_eq!(solid.count(), 4);
    assert_eq!(b.host.published.last(), Some(&Operation::Retain));
    assert_eq!(b.host.blits, 4);
    drop(b);
    assert!(versions(&batch).iter().all(|v| *v == BATCH_VERSION));
}
fn a1_rejected_tile_impl() {
    let batch = Batch::new();
    let (mut client, g) = batched(&batch);
    // A non-zero alpha byte in tile 1's first chunk, after the client's preflight.
    batch.borrow_mut().send_edit = Some(|payload| {
        if payload[6..8] == (Operation::Chunk as u16).to_le_bytes()
            && payload[32..40] == 1u64.to_le_bytes()
            && payload[40..44] == [0; 4]
        {
            payload[HEADER + 3] = 1;
        }
    });
    assert_eq!(
        client.blit_batch(1, &tiles(g, 0..3)),
        Err(ClientError::Service {
            error: Error::Pixels,
            cleanup: None,
        })
    );
    unconfirmed(&client, 0, (0, 0));
    assert_eq!(client.counts().completed_frames, 0);
    let b = batch.borrow();
    // Tile 0 was blitted before the failure; tile 2 never was.
    assert_eq!(b.host.blits, 1);
    assert!(b.host.receiver.is_closed());
}
fn d3_client_enable_batched_order_impl() {
    // Control: before the first paint, after INFO, batching is enabled.
    let batch = Batch::new();
    let (mut client, _) = batch_session(&batch);
    assert_eq!(client.enable_batched(), Ok(()));
    let batch = Batch::new();
    let mut client = batch_client(&batch);
    assert_eq!(client.enable_batched(), Err(ClientError::NotReady));
    let g = client.geometry().unwrap();
    let all = tiles(g, 0..4);
    client.blit(1, 0, all[0].rectangle, all[0].pixels).unwrap();
    assert_eq!(client.enable_batched(), Err(ClientError::Configuration));
    assert!(!client.is_closed());
    assert_eq!(
        client.blit_batch(1, &all[1..2]),
        Err(ClientError::Configuration)
    );
    client.blit(1, 1, all[1].rectangle, all[1].pixels).unwrap();
    assert!(versions(&batch).iter().all(|v| *v == VERSION));
    assert_eq!(client.cursor(), (1, 2));
}
fn e2_reply_binding_impl() {
    fn set(reply: &mut [u8], request: u64, tile: u64) {
        reply[8..16].copy_from_slice(&request.to_le_bytes());
        reply[32..40].copy_from_slice(&tile.to_le_bytes());
    }
    fn grid(reply: &mut [u8]) {
        reply[40..44].copy_from_slice(&(Error::Grid as u32).to_le_bytes());
        reply[44..48].fill(0);
    }
    // Requests: INFO is 1; tiles 0 and 1 of the batch are 2 and 3. The total
    // is 256 + 128 pixels.
    let cases: [Edit; 9] = [
        // (a) a positive reply that names a tile which does not close the batch
        Some(|r| set(r, 2, 0)),
        // (b) an error reply for a request beyond the last one sent
        Some(|r| {
            set(r, 4, 1);
            grid(r);
        }),
        // (c) a positive closing reply with a pixel total off by one
        Some(|r| r[44..48].copy_from_slice(&385u32.to_le_bytes())),
        Some(|r| r[44..48].copy_from_slice(&383u32.to_le_bytes())),
        // (d) a version-1 reply in a version-2 session
        Some(|r| r[4..6].copy_from_slice(&VERSION.to_le_bytes())),
        // (e) the right request and tile, but the wrong frame or epoch
        Some(|r| r[24] ^= 1),
        Some(|r| r[16] ^= 1),
        // Control: an error reply naming a sent tile is a Service error.
        Some(|r| {
            set(r, 2, 0);
            grid(r);
        }),
        // Control: the unmodified reply confirms the batch.
        None,
    ];
    for (index, edit) in cases.into_iter().enumerate() {
        let batch = Batch::new();
        let (mut client, g) = batched(&batch);
        batch.borrow_mut().reply_edit = edit;
        let result = client.blit_batch(1, &tiles(g, 0..2));
        match index {
            8 => {
                assert_eq!(result, Ok(()));
                assert_eq!(client.cursor(), (1, 2));
                continue;
            }
            7 => assert!(
                matches!(
                    result,
                    Err(ClientError::Service {
                        error: Error::Grid,
                        ..
                    })
                ),
                "case {index}"
            ),
            _ => assert!(
                matches!(result, Err(ClientError::Protocol { .. })),
                "case {index}"
            ),
        }
        unconfirmed(&client, 0, (0, 0));
    }
    // (b) an error reply that names the previous batch's closing request
    let batch = Batch::new();
    let (mut client, g) = batched(&batch);
    client.blit_batch(1, &tiles(g, 0..2)).unwrap();
    batch.borrow_mut().reply_edit = Some(|r| {
        set(r, 3, 1);
        grid(r);
    });
    assert!(matches!(
        client.blit_batch(1, &tiles(g, 2..4)),
        Err(ClientError::Protocol { .. })
    ));
    unconfirmed(&client, 2, (1, 2));
    // (d, reverse) a version-2 reply in a version-1 session
    let batch = Batch::new();
    let (mut client, g) = batch_session(&batch);
    batch.borrow_mut().reply_edit = Some(|r| r[4..6].copy_from_slice(&BATCH_VERSION.to_le_bytes()));
    let all = tiles(g, 0..1);
    assert!(matches!(
        client.blit(1, 0, all[0].rectangle, all[0].pixels),
        Err(ClientError::Protocol { .. })
    ));
    unconfirmed(&client, 0, (0, 0));
}
fn batch_cap_impl() {
    // Six tiles (32+32+16 by 8+8), so five consecutive tiles of one frame are
    // otherwise valid and only the length check refuses them.
    let batch = Batch::sized(80, 16);
    let mut client = batch_client(&batch);
    let g = client.geometry().unwrap();
    assert_eq!(g.tiles(), 6);
    client.enable_batched().unwrap();
    let sent = batch.borrow().host.payloads.len();
    let over = tiles(g, 0..BATCH_MAX_TILES as u64 + 1);
    assert_eq!(client.blit_batch(1, &over), Err(ClientError::InvalidTile));
    assert_eq!(batch.borrow().host.payloads.len(), sent);
    assert!(!client.is_closed());
    assert_eq!(client.counts().committed_tiles, 0);
    // The same tiles at the cap are accepted.
    client.blit_batch(1, &over[..BATCH_MAX_TILES]).unwrap();
    assert_eq!(client.counts().committed_tiles, BATCH_MAX_TILES as u64);
}
scenario!(
    names_and_what_became_of_one_reach_the_compositor,
    documents_impl
);
scenario!(
    cursor_is_opt_in_change_only_and_never_sends_compositor_owned_roles,
    cursor_impl
);
scenario!(
    blit_batch_refuses_more_than_batch_max_tiles_before_any_send,
    batch_cap_impl
);
scenario!(
    batched_tiles_need_one_reply_naming_the_closing_tile_with_the_batch_total,
    batched_roundtrip_impl
);
scenario!(
    a1_rejected_batch_tile_confirms_no_tile_and_later_tiles_are_never_blitted,
    a1_rejected_tile_impl
);
scenario!(
    d3_client_enable_batched_only_after_info_and_before_the_first_paint,
    d3_client_enable_batched_order_impl
);
scenario!(
    e2_batch_reply_binds_to_the_closing_tile_version_frame_epoch_and_total,
    e2_reply_binding_impl
);
