//! Host integration of the native adapter with the real capability and INP1
//! engines. This is not guest execution or hardware keyboard evidence.
#[path = "../src/input.rs"]
mod adapter;

use capability_core::{Engine, Message, SEND};
use nieuw_os_image_codec::{Cancellation, Limits};
use nieuw_os_image_viewer::{Selection, State, Viewer, Zoom};
use nieuw_os_input_client::{AckOutcome, Binding, CancelReason, Event, Peek, Session, Transport};
use nieuw_os_input_core::{
    wire::{self, Operation, Request},
    Actor, ClientBinding, Configuration, Service,
};
use nieuw_os_sdk_runtime::{
    Error as RuntimeError, Handle, Outgoing, ReceiveEndpoint, Received, SendEndpoint,
};
use nieuw_os_surface_protocol::{Geometry, Rectangle};
use std::{cell::RefCell, rc::Rc};

const SERVER: u64 = 10;
const CLIENT: u64 = 4;
const EPOCH: u64 = 7;
const ID: u64 = 101;

fn receive(raw: u64) -> ReceiveEndpoint {
    ReceiveEndpoint::from_handle(Handle::from_raw(raw).unwrap())
}

struct Model {
    engine: Box<Engine>,
    service: Service,
    roots: [u64; 4],
    source_send: u64,
    control_send: u64,
    app_send: u64,
    reply_root: u64,
    reply_send: u64,
    source_id: u64,
    control_id: u64,
    drop_reply: bool,
    processed_ack: bool,
}

impl Model {
    fn new() -> Rc<RefCell<Self>> {
        let mut engine = Box::new(Engine::new());
        for pid in [1, 2, 3, CLIENT, SERVER] {
            engine.register(pid).unwrap();
        }
        let roots = core::array::from_fn(|_| engine.create_endpoint(SERVER).unwrap());
        let source_send = engine
            .bootstrap_delegate(SERVER, roots[0], 1, SEND)
            .unwrap();
        let control_send = engine
            .bootstrap_delegate(SERVER, roots[1], 2, SEND)
            .unwrap();
        let app_send = engine
            .bootstrap_delegate(SERVER, roots[3], CLIENT, SEND)
            .unwrap();
        let reply_root = engine.create_endpoint(CLIENT).unwrap();
        let reply_send = engine
            .bootstrap_delegate(CLIENT, reply_root, SERVER, SEND)
            .unwrap();
        let service = Service::new(
            Configuration {
                epoch: EPOCH,
                source: Actor {
                    endpoint: receive(roots[0]),
                    pid: 1,
                },
                compositor: Actor {
                    endpoint: receive(roots[1]),
                    pid: 2,
                },
                supervisor: Actor {
                    endpoint: receive(roots[2]),
                    pid: 3,
                },
                applications: receive(roots[3]),
                width: 640,
                height: 400,
            },
            &[ClientBinding {
                id: ID,
                pid: CLIENT,
            }],
        )
        .unwrap();
        let mut model = Self {
            engine,
            service,
            roots,
            source_send,
            control_send,
            app_send,
            reply_root,
            reply_send,
            source_id: 0,
            control_id: 0,
            drop_reply: false,
            processed_ack: false,
        };
        model.source(Operation::Sync, 1, 0);
        model.focus(ID);
        Rc::new(RefCell::new(model))
    }

    fn actor(&mut self, role: usize, pid: u64, send: u64, request: Request) {
        let mut message = Message::new();
        message.tag = wire::TAG;
        message.len = wire::SIZE as u32;
        message.data[..wire::SIZE].copy_from_slice(&request.encode());
        self.engine.send(pid, send, &message).unwrap();
        let actual = self.engine.receive(SERVER, self.roots[role]).unwrap();
        let incoming = Received::from_bytes(actual.encode(), actual.len as u64).unwrap();
        let reply = self
            .service
            .handle(receive(self.roots[role]), &incoming)
            .unwrap();
        assert!(self.service.reply_is_current(&reply));
    }

    fn source(&mut self, operation: Operation, arg0: u64, arg1: u64) {
        self.source_id += 1;
        self.actor(
            0,
            1,
            self.source_send,
            Request {
                operation,
                id: self.source_id,
                epoch: EPOCH,
                arg0,
                arg1,
            },
        );
    }

    fn focus(&mut self, owner: u64) {
        self.control_id += 1;
        self.actor(
            1,
            2,
            self.control_send,
            Request {
                operation: Operation::Focus,
                id: self.control_id,
                epoch: EPOCH,
                arg0: owner,
                arg1: 0,
            },
        );
    }

    fn key(&mut self, scan: u8) {
        self.source(Operation::Sample, 1, u64::from(scan));
    }

    fn binding(&self) -> Binding {
        Binding {
            epoch: EPOCH,
            service_pid: SERVER,
            client_id: ID,
            width: 640,
            height: 400,
            send: SendEndpoint::from_handle(Handle::from_raw(self.app_send).unwrap()),
            receive: receive(self.reply_root),
        }
    }
}

struct Port(Rc<RefCell<Model>>);
impl Transport for Port {
    fn send(&mut self, endpoint: SendEndpoint, message: &Outgoing) -> Result<(), RuntimeError> {
        let mut m = self.0.borrow_mut();
        let request = Message::decode(message.as_bytes()).unwrap();
        m.engine
            .send(CLIENT, endpoint.handle().raw(), &request)
            .map_err(|error| RuntimeError::Kernel(error.code() as i16))?;
        let root = m.roots[3];
        let actual = m.engine.receive(SERVER, root).unwrap();
        let incoming = Received::from_bytes(actual.encode(), actual.len as u64).unwrap();
        let reply = match m.service.handle(receive(root), &incoming) {
            Ok(reply) => reply,
            Err(error) => m
                .service
                .error_reply(receive(root), &incoming, error)
                .unwrap(),
        };
        assert!(m.service.reply_is_current(&reply));
        if Request::decode(incoming.payload(), EPOCH)
            .unwrap()
            .operation
            == Operation::Ack
        {
            m.processed_ack = true;
        }
        // Host fault: the real service handled the request, but transport lost
        // its response. No success bytes are invented for the client.
        if m.drop_reply {
            return Ok(());
        }
        let mut response = Message::new();
        response.tag = wire::TAG;
        response.len = wire::SIZE as u32;
        response.data[..wire::SIZE].copy_from_slice(reply.payload());
        let send = m.reply_send;
        m.engine.send(SERVER, send, &response).unwrap();
        Ok(())
    }

    fn receive(&mut self, endpoint: ReceiveEndpoint) -> Result<Received, RuntimeError> {
        let actual = self
            .0
            .borrow_mut()
            .engine
            .receive(CLIENT, endpoint.handle().raw())
            .map_err(|error| RuntimeError::Kernel(error.code() as i16))?;
        Received::from_bytes(actual.encode(), actual.len as u64)
    }

    fn yield_now(&mut self) -> Result<(), RuntimeError> {
        Ok(())
    }

    fn close(&mut self, handle: Handle) -> Result<(), RuntimeError> {
        self.0
            .borrow_mut()
            .engine
            .close(CLIENT, handle.raw())
            .map_err(|error| RuntimeError::Kernel(error.code() as i16))
    }
}

fn setup(scan: u8) -> (Rc<RefCell<Model>>, Session<Port>, Viewer<'static>) {
    let model = Model::new();
    model.borrow_mut().key(scan);
    let input = Session::new(Port(model.clone()), model.borrow().binding(), 4).unwrap();
    let mut viewer = Viewer::new(
        Geometry {
            width: 640,
            height: 400,
            epoch: 1,
            assigned: Rectangle {
                x: 8,
                y: 24,
                width: 64,
                height: 48,
            },
        },
        1,
    )
    .unwrap();
    let selection = Selection {
        object: 43,
        revision: 2,
        byte_budget: 65536,
        pixel_budget: 65536,
    };
    let load = viewer.begin(selection).unwrap();
    viewer
        .decode(
            load,
            selection,
            include_bytes!("../../../../services/image-codec/fixtures/alpha.png"),
            Limits {
                input_bytes: 65536,
                width: 256,
                height: 256,
                pixels: 65536,
                work_bytes: 1 << 20,
                metadata_bytes: 4096,
                png_chunks: 1024,
                jpeg_scans: 100,
            },
            &Cancellation::default(),
        )
        .unwrap();
    (model, input, viewer)
}

fn offer(input: &mut Session<Port>) -> nieuw_os_input_client::Offer {
    let Peek::Offer(offer) = input.peek().unwrap() else {
        panic!("expected a real service offer")
    };
    offer
}

#[test]
fn accepted_zoom_is_applied_once_after_the_real_service_ack() {
    let (_, mut input, mut viewer) = setup(0x0d); // Equal: zoom in.
    let offer = offer(&mut input);
    assert_eq!(viewer.semantics().zoom, Zoom::Fit);
    assert_eq!(
        adapter::apply(&mut viewer, &mut input, &offer),
        Ok(AckOutcome::Acknowledged)
    );
    assert_eq!(viewer.semantics().zoom, Zoom::Percent(100));
    assert_eq!(input.peek(), Ok(Peek::Empty));
    let before = viewer.semantics();
    let generation = viewer.generation();
    assert!(matches!(
        adapter::apply(&mut viewer, &mut input, &offer),
        Err(adapter::Error::Session(
            nieuw_os_input_client::Error::WrongOffer
        ))
    ));
    assert_eq!(viewer.semantics(), before);
    assert_eq!(
        viewer.generation(),
        generation,
        "an already consumed offer is inert"
    );
}

#[test]
fn accepted_escape_really_closes_and_drops_the_selection() {
    let (model, mut input, mut viewer) = setup(0x01);
    let offered = offer(&mut input);
    assert_eq!(
        adapter::apply(&mut viewer, &mut input, &offered),
        Ok(AckOutcome::Acknowledged)
    );
    assert!(model.borrow().processed_ack);
    assert_eq!(viewer.state(), State::Closed);
    assert!(viewer.image().is_none());
    assert_eq!(viewer.selection(), None);
}

#[test]
fn focus_loss_never_commits_the_superseded_zoom_or_close() {
    for scan in [0x0d, 0x01] {
        let (model, mut input, mut viewer) = setup(scan);
        let offered = offer(&mut input);
        let before = viewer.semantics();
        let generation = viewer.generation();
        model.borrow_mut().focus(0);
        assert_eq!(
            adapter::apply(&mut viewer, &mut input, &offered),
            Ok(AckOutcome::Superseded)
        );
        assert_eq!(viewer.semantics(), before);
        assert_eq!(viewer.generation(), generation);
        assert!(!input.is_closed());
        let cancellation = offer(&mut input);
        assert_eq!(cancellation.event(), Event::Cancel(CancelReason::FocusLost));
        assert_eq!(
            adapter::apply(&mut viewer, &mut input, &cancellation),
            Ok(AckOutcome::Acknowledged)
        );
        assert_eq!(input.peek(), Ok(Peek::Empty));
    }
}

#[test]
fn actual_peer_exit_before_ack_keeps_the_image_and_view_unchanged() {
    for scan in [0x0d, 0x01] {
        let (model, mut input, mut viewer) = setup(scan);
        let offered = offer(&mut input);
        let before = viewer.semantics();
        let generation = viewer.generation();
        model.borrow_mut().engine.exit(SERVER).unwrap();
        assert!(matches!(
            adapter::apply(&mut viewer, &mut input, &offered),
            Err(adapter::Error::Session(_))
        ));
        assert_eq!(viewer.semantics(), before);
        assert_eq!(viewer.generation(), generation);
        assert!(input.is_closed());
    }
}

#[test]
fn lost_response_after_real_ack_does_not_commit_an_uncertain_zoom_or_close() {
    for scan in [0x0d, 0x01] {
        let (model, mut input, mut viewer) = setup(scan);
        let offered = offer(&mut input);
        let before = viewer.semantics();
        let generation = viewer.generation();
        model.borrow_mut().drop_reply = true;
        assert!(matches!(
            adapter::apply(&mut viewer, &mut input, &offered),
            Err(adapter::Error::Session(
                nieuw_os_input_client::Error::Interrupted { .. }
            ))
        ));
        assert!(model.borrow().processed_ack, "the service ACK actually ran");
        assert_eq!(viewer.semantics(), before);
        assert_eq!(viewer.generation(), generation);
        assert!(input.is_closed());
    }
}
