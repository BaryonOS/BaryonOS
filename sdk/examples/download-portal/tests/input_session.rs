//! Host integration of the native adapter with the real capability and INP1
//! engines. This is not guest execution or hardware keyboard evidence.
#[path = "../src/input.rs"]
mod adapter;

use capability_core::{Engine, Message, SEND};
use nieuw_os_download_portal::{Action, App, Phase};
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
    drop_ack_reply: bool,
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
            drop_ack_reply: false,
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
            .map_err(|error| RuntimeError::Kernel(error.code()))?;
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
        // Actual service ACK is processed, but its transport response is lost.
        if m.drop_ack_reply
            && Request::decode(incoming.payload(), EPOCH)
                .unwrap()
                .operation
                == Operation::Ack
        {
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
            .map_err(|error| RuntimeError::Kernel(error.code()))?;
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
            .map_err(|error| RuntimeError::Kernel(error.code()))
    }
}

fn setup() -> (Rc<RefCell<Model>>, Session<Port>, App) {
    let model = Model::new();
    let input = Session::new(Port(model.clone()), model.borrow().binding(), 4).unwrap();
    let app = App::new(
        Geometry {
            width: 640,
            height: 400,
            epoch: 1,
            assigned: Rectangle {
                x: 0,
                y: 0,
                width: 640,
                height: 400,
            },
        },
        1,
    )
    .unwrap();
    (model, input, app)
}

fn offer(input: &mut Session<Port>) -> nieuw_os_input_client::Offer {
    let Peek::Offer(offer) = input.peek().unwrap() else {
        panic!("expected a real service offer")
    };
    offer
}

fn snapshot(app: &App) -> (String, Phase, u64, bool) {
    (
        app.url().to_owned(),
        app.phase(),
        app.generation(),
        app.semantics().focused,
    )
}

fn accepted_key(
    model: &Rc<RefCell<Model>>,
    input: &mut Session<Port>,
    app: &mut App,
    scan: u8,
) -> Action {
    model.borrow_mut().key(scan);
    let offer = offer(input);
    let (outcome, action) = adapter::apply(app, input, &offer).unwrap();
    assert_eq!(outcome, AckOutcome::Acknowledged);
    assert_eq!(input.peek(), Ok(Peek::Empty));
    action
}

// State setup uses genuine key offers and acknowledgements. Only the local
// successful-fetch outcome is supplied for Save tests: no network or disk is
// exercised, and no fetched bytes are rendered by this app.
fn prepare(
    model: &Rc<RefCell<Model>>,
    input: &mut Session<Port>,
    app: &mut App,
    action: Action,
) -> u8 {
    if action == Action::None {
        return 0x1e; // 'a' changes the URL.
    }
    for scan in [0x1e, 0x34, 0x30] {
        // a.b
        assert_eq!(accepted_key(model, input, app, scan), Action::None);
    }
    assert_eq!(app.url(), "http://a.b");
    if action == Action::Save {
        assert_eq!(accepted_key(model, input, app, 0x1c), Action::Fetch);
        app.fetched(3).unwrap();
        assert_eq!(accepted_key(model, input, app, 0x9c), Action::None); // Enter release
    }
    0x1c // Enter requests Fetch or Save, depending on phase.
}

#[test]
fn accepted_keys_can_type_fetch_and_request_an_explicit_save() {
    let (model, mut input, mut app) = setup();
    let scan = prepare(&model, &mut input, &mut app, Action::Save);
    assert_eq!(
        accepted_key(&model, &mut input, &mut app, scan),
        Action::Save
    );
    assert_eq!(app.phase(), Phase::Saving { bytes: 3 });
    // Merely requesting a save never acknowledges successful storage.
    assert_eq!(
        app.semantics().status,
        if cfg!(feature = "locale-nl") {
            "Bezig met opslaan..."
        } else {
            "Saving..."
        }
    );
}

#[test]
fn focus_loss_never_commits_a_superseded_edit_fetch_or_save() {
    for action in [Action::None, Action::Fetch, Action::Save] {
        let (model, mut input, mut app) = setup();
        let scan = prepare(&model, &mut input, &mut app, action);
        model.borrow_mut().key(scan);
        let offered = offer(&mut input);
        let (url, phase, generation, _) = snapshot(&app);
        model.borrow_mut().focus(0);
        assert_eq!(
            adapter::apply(&mut app, &mut input, &offered),
            Ok((AckOutcome::Superseded, Action::None))
        );
        assert_eq!(app.url(), url);
        assert_eq!(app.phase(), phase);
        assert_eq!(app.generation(), generation);
        assert!(!app.semantics().focused);
        assert!(!input.is_closed());
        // The newer cancellation has its own sequence and must still be read.
        let cancellation = offer(&mut input);
        assert_eq!(cancellation.event(), Event::Cancel(CancelReason::FocusLost));
        assert_eq!(
            adapter::apply(&mut app, &mut input, &cancellation),
            Ok((AckOutcome::Acknowledged, Action::None))
        );
        assert_eq!(input.peek(), Ok(Peek::Empty));
    }
}

#[test]
fn an_already_consumed_offer_never_repeats_an_edit_or_action() {
    for action in [Action::None, Action::Fetch, Action::Save] {
        let (model, mut input, mut app) = setup();
        let scan = prepare(&model, &mut input, &mut app, action);
        model.borrow_mut().key(scan);
        let offered = offer(&mut input);
        assert_eq!(
            adapter::apply(&mut app, &mut input, &offered),
            Ok((AckOutcome::Acknowledged, action))
        );
        let before = snapshot(&app);
        assert_eq!(
            adapter::apply(&mut app, &mut input, &offered),
            Err(adapter::Error::Session(
                nieuw_os_input_client::Error::WrongOffer
            ))
        );
        assert_eq!(snapshot(&app), before);
        assert_eq!(input.peek(), Ok(Peek::Empty));
    }
}

#[test]
fn actual_peer_exit_before_ack_keeps_edits_fetch_and_save_inert() {
    for action in [Action::None, Action::Fetch, Action::Save] {
        let (model, mut input, mut app) = setup();
        let scan = prepare(&model, &mut input, &mut app, action);
        model.borrow_mut().key(scan);
        let offered = offer(&mut input);
        let before = snapshot(&app);
        model.borrow_mut().engine.exit(SERVER).unwrap();
        assert!(matches!(
            adapter::apply(&mut app, &mut input, &offered),
            Err(adapter::Error::Session(_))
        ));
        assert_eq!(snapshot(&app), before);
        assert!(input.is_closed());
    }
}

#[test]
fn lost_ack_response_never_commits_an_uncertain_edit_fetch_or_save() {
    for action in [Action::None, Action::Fetch, Action::Save] {
        let (model, mut input, mut app) = setup();
        let scan = prepare(&model, &mut input, &mut app, action);
        model.borrow_mut().key(scan);
        let offered = offer(&mut input);
        let before = snapshot(&app);
        model.borrow_mut().drop_ack_reply = true;
        assert!(matches!(
            adapter::apply(&mut app, &mut input, &offered),
            Err(adapter::Error::Session(_))
        ));
        assert_eq!(snapshot(&app), before);
        assert!(input.is_closed());
    }
}
