//! Actual capability/INP1/SUR1 engines in a host process. Recording RAM pixels
//! replace the display counterpart ONLY here, never in calculator-app.
use capability_core::{Engine, Message, RECV, SEND};
use nieuw_os_calculator::{
    app::{App, Error},
    bootstrap::Bootstrap,
    decimal::SCALE,
    model::Notice,
};
use nieuw_os_input_client::{clipboard as clip, Binding, Session as Input, Transport};
use nieuw_os_input_core::{
    self as input,
    wire::{self as iw, Operation, Request},
};
use nieuw_os_sdk_runtime::{
    Error as RuntimeError, Handle, Outgoing, ReceiveEndpoint, Received, SendEndpoint,
};
use nieuw_os_surface_protocol::{self as surface, client::Session as Surface, Geometry, Rectangle};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
const APP: u64 = 11;
const COMP: u64 = 12;
const SOURCE: u64 = 13;
const POLICY: u64 = 14;
const INIT: u64 = 15;
const IE: u64 = 31;
const SE: u64 = 17;
fn handle(raw: u64) -> Handle {
    Handle::from_raw(raw).unwrap()
}
fn send(raw: u64) -> SendEndpoint {
    SendEndpoint::from_handle(handle(raw))
}
fn recv(raw: u64) -> ReceiveEndpoint {
    ReceiveEndpoint::from_handle(handle(raw))
}
fn geometry() -> Geometry {
    Geometry {
        width: 800,
        height: 600,
        assigned: Rectangle {
            x: 16,
            y: 48,
            width: 768,
            height: 536,
        },
        epoch: SE,
    }
}
#[derive(Clone, Copy)]
struct Pair {
    send: u64,
    receive: u64,
    ingress: u64,
    reply: u64,
    server: u64,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ClipboardFault {
    #[default]
    None,
    CopyDenied,
    FocusBeforeAck,
    ReceiveClosed,
    AckSendClosed,
    AckReplyClosed,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClipboardTrace {
    Requested(u64),
    ReplyQueued,
    Received,
    AckAttempted,
    FocusCanceled,
    AckStatus(u64),
}
fn pair(e: &mut Engine, server: u64, ingress: Option<u64>) -> Pair {
    let ingress = ingress.unwrap_or_else(|| e.create_endpoint(server).unwrap());
    let tx = e.bootstrap_delegate(server, ingress, APP, SEND).unwrap();
    let root = e.create_endpoint(APP).unwrap();
    let rx = e.derive(APP, root, RECV).unwrap();
    let reply = e.bootstrap_delegate(APP, root, server, SEND).unwrap();
    e.close(APP, root).unwrap();
    Pair {
        send: tx,
        receive: rx,
        ingress,
        reply,
        server,
    }
}
struct Host {
    engine: Box<Engine>,
    pairs: [Pair; 2],
    input: input::Service,
    surface: surface::Receiver,
    roots: [u64; 4],
    source_send: u64,
    control_send: u64,
    source_id: u64,
    control_id: u64,
    actors: [u64; 3],
    input_epoch: u64,
    surface_epoch: u64,
    now: u64,
    blits: usize,
    geometry: Geometry,
    framebuffer: Vec<u32>,
    closed: Vec<u64>,
    drop_input: bool,
    drop_cursor: bool,
    cancel_on_ack: u8,
    drop_blit: bool,
    cursors: Vec<u32>,
    drop_final_blit: bool,
    fail_blit: bool,
    fail_close: bool,
    clipboard_fault: ClipboardFault,
    clipboard_trace: Vec<ClipboardTrace>,
    clipboard_sequence: Option<u64>,
    clipboard_copies: Vec<String>,
    clipboard_reply_queued: bool,
    clipboard_ack_reply_queued: bool,
}
impl Host {
    fn new() -> Rc<RefCell<Self>> {
        Self::with_geometry(geometry())
    }
    fn with_geometry(g: Geometry) -> Rc<RefCell<Self>> {
        let mut e = Box::new(Engine::new());
        for pid in [APP, COMP, SOURCE, POLICY, INIT] {
            e.register(pid).unwrap();
        }
        let roots = core::array::from_fn(|_| e.create_endpoint(POLICY).unwrap());
        let source_send = e
            .bootstrap_delegate(POLICY, roots[0], SOURCE, SEND)
            .unwrap();
        let control_send = e.bootstrap_delegate(POLICY, roots[1], COMP, SEND).unwrap();
        let pairs = [
            pair(&mut e, POLICY, Some(roots[3])),
            pair(&mut e, COMP, None),
        ];
        let input = input::Service::new(
            input::Configuration {
                epoch: IE,
                source: input::Actor {
                    endpoint: recv(roots[0]),
                    pid: SOURCE,
                },
                compositor: input::Actor {
                    endpoint: recv(roots[1]),
                    pid: COMP,
                },
                supervisor: input::Actor {
                    endpoint: recv(roots[2]),
                    pid: INIT,
                },
                applications: recv(roots[3]),
                width: g.width,
                height: g.height,
            },
            &[input::ClientBinding { id: 101, pid: APP }],
        )
        .unwrap();
        let h = Rc::new(RefCell::new(Self {
            engine: e,
            pairs,
            input,
            surface: surface::Receiver::new(APP, g, 100).unwrap(),
            roots,
            source_send,
            control_send,
            source_id: 0,
            control_id: 0,
            actors: [COMP, SOURCE, POLICY],
            input_epoch: IE,
            surface_epoch: SE,
            now: 0,
            blits: 0,
            geometry: g,
            framebuffer: vec![0; (g.width * g.height) as usize],
            closed: vec![],
            drop_input: false,
            drop_cursor: false,
            cancel_on_ack: 0,
            drop_blit: false,
            cursors: Vec::new(),
            drop_final_blit: false,
            fail_blit: false,
            fail_close: false,
            clipboard_fault: ClipboardFault::None,
            clipboard_trace: vec![],
            clipboard_sequence: None,
            clipboard_copies: vec![],
            clipboard_reply_queued: false,
            clipboard_ack_reply_queued: false,
        }));
        {
            let mut host = h.borrow_mut();
            host.actor(true, Operation::Sync, 1, 0);
            host.actor(false, Operation::Focus, 101, 0);
        }
        h
    }
    fn actor(&mut self, source: bool, op: Operation, a: u64, b: u64) {
        let (index, pid, channel, id) = if source {
            self.source_id += 1;
            (0, self.actors[1], self.source_send, self.source_id)
        } else {
            self.control_id += 1;
            (1, self.actors[0], self.control_send, self.control_id)
        };
        let mut message = Message::new();
        message.tag = iw::TAG;
        message.len = iw::SIZE as u32;
        message.data[..iw::SIZE].copy_from_slice(
            &Request {
                operation: op,
                id,
                epoch: self.input_epoch,
                arg0: a,
                arg1: b,
            }
            .encode(),
        );
        self.engine.send(pid, channel, &message).unwrap();
        let actual = self
            .engine
            .receive(self.actors[2], self.roots[index])
            .unwrap();
        let received = Received::from_bytes(actual.encode(), actual.len as u64).unwrap();
        self.input
            .handle(recv(self.roots[index]), &received)
            .unwrap();
    }
    fn key(&mut self, byte: u8) {
        self.actor(true, Operation::Sample, 1, u64::from(byte));
    }
    fn mouse(&mut self, x: u32, y: u32, buttons: u8) {
        loop {
            let (cx, cy) = self.input.cursor();
            let dx = (x as i64 - cx as i64).clamp(-127, 127) as i16;
            let dy = (cy as i64 - y as i64).clamp(-127, 127) as i16;
            let flags = 8 | buttons | if dx < 0 { 0x10 } else { 0 } | if dy < 0 { 0x20 } else { 0 };
            for byte in [flags, dx as u8, dy as u8] {
                self.actor(true, Operation::Sample, 0x21, u64::from(byte));
            }
            if self.input.cursor() == (x, y) {
                break;
            }
        }
    }
    fn pump(&mut self, index: usize) {
        let p = self.pairs[index];
        let m = match self.engine.receive(p.server, p.ingress) {
            Ok(m) => m,
            Err(capability_core::Error::Again) => return,
            Err(e) => panic!("{e:?}"),
        };
        assert_eq!(m.cap_count, 0);
        let response = if index == 0 && m.tag == clip::TAG {
            // A tiny host-only clipboard counterpart, not the native broker.
            // The actual input Service still supplies/ACKs the real shortcut;
            // CLP shares its exact app pair and Engine-authenticated peer.
            assert_eq!(m.sender_pid, APP);
            let request = clip::Request::decode(&m.data[..m.len as usize]).unwrap();
            assert_eq!(request.header.epoch, self.input_epoch);
            self.clipboard_sequence = Some(request.header.sequence);
            self.clipboard_trace
                .push(ClipboardTrace::Requested(request.header.sequence));
            let (status, text) = match request.header.operation {
                clip::Operation::Paste => (clip::Status::Ok, "6/2"),
                clip::Operation::Copy if request.text.is_empty() => (clip::Status::Empty, ""),
                clip::Operation::Copy if self.clipboard_fault == ClipboardFault::CopyDenied => {
                    (clip::Status::Denied, "")
                }
                clip::Operation::Copy => {
                    self.clipboard_copies.push(request.text.to_owned());
                    (clip::Status::Ok, "")
                }
            };
            let reply = clip::Reply {
                header: request.header,
                status,
                text,
            }
            .outgoing()
            .unwrap();
            let response = Message::decode(reply.as_bytes()).unwrap();
            Some(response.data[..response.len as usize].to_vec())
        } else if index == 0 {
            assert_eq!(m.tag, iw::TAG);
            let request = Request::decode(&m.data[..m.len as usize], self.input_epoch).unwrap();
            let received = Received::from_bytes(m.encode(), m.len as u64).unwrap();
            let reply = match self.input.handle(recv(p.ingress), &received) {
                Ok(reply) => reply,
                Err(error) => self
                    .input
                    .error_reply(recv(p.ingress), &received, error)
                    .unwrap(),
            };
            assert!(self.input.reply_is_current(&reply));
            if request.operation == Operation::Ack && self.clipboard_sequence == Some(request.arg0)
            {
                let status = u64::from_le_bytes(reply.payload()[24..32].try_into().unwrap());
                self.clipboard_trace.push(ClipboardTrace::AckStatus(status));
                self.clipboard_ack_reply_queued = true;
            }
            if self.drop_input {
                return;
            }
            Some(reply.payload().to_vec())
        } else {
            assert_eq!(m.tag, surface::TAG);
            self.now += 1;
            match self
                .surface
                .accept(m.sender_pid, self.now, &m.data[..m.len as usize])
                .unwrap()
            {
                surface::Action::Staged => None,
                surface::Action::Info(reply) => Some(reply.bytes().to_vec()),
                surface::Action::Documents(..) | surface::Action::DocumentOpened(..) => {
                    unreachable!("no receiver here takes document names")
                }
                surface::Action::Cursor(code, reply) => {
                    self.cursors.push(code);
                    if self.drop_cursor {
                        return;
                    }
                    Some(reply.bytes().to_vec())
                }
                surface::Action::Retain(reply) => {
                    if self.drop_blit
                        || self.drop_final_blit && self.surface.completed_frame().is_some()
                    {
                        return;
                    }
                    Some(reply.bytes().to_vec())
                }
                surface::Action::Commit(token) => {
                    let fail = self.fail_blit;
                    let framebuffer = &mut self.framebuffer;
                    let blits = &mut self.blits;
                    let reply = self
                        .surface
                        .commit_with(token, self.now, |rect, bytes| {
                            if fail {
                                return Err(());
                            }
                            *blits += 1;
                            for (i, chunk) in bytes.as_chunks::<4>().0.iter().enumerate() {
                                let x = rect.x + i as u32 % u32::from(rect.width);
                                let y = rect.y + i as u32 / u32::from(rect.width);
                                framebuffer[(y * self.geometry.width + x) as usize] =
                                    u32::from_le_bytes(*chunk);
                            }
                            Ok(())
                        })
                        .unwrap();
                    if self.drop_blit
                        || self.drop_final_blit && self.surface.completed_frame().is_some()
                    {
                        return;
                    }
                    Some(reply.bytes().to_vec())
                }
            }
        };
        if let Some(response) = response {
            let mut reply = Message::new();
            reply.tag = m.tag;
            reply.len = response.len() as u32;
            reply.data[..response.len()].copy_from_slice(&response);
            self.engine.send(p.server, p.reply, &reply).unwrap();
            if m.tag == clip::TAG {
                self.clipboard_reply_queued = true;
                self.clipboard_trace.push(ClipboardTrace::ReplyQueued);
            }
        }
    }
    /// Host lifecycle plumbing only: real Engine exits invalidate every old
    /// service principal before strictly larger PIDs and fresh leaf handles
    /// are installed. This is not the native kernel's 0x53 implementation.
    fn replace_services(&mut self) {
        let [comp, source, policy] = self.actors;
        for pid in [comp, source, policy] {
            self.engine.exit(pid).unwrap();
        }
        self.surface.retire();
        self.actors = [policy + 2, policy + 3, policy + 4];
        let [comp, source, policy] = self.actors;
        assert!(comp > INIT);
        for pid in [comp, source, policy] {
            self.engine.register(pid).unwrap();
        }
        self.input_epoch += 1;
        self.surface_epoch += 1;
        self.roots = core::array::from_fn(|_| self.engine.create_endpoint(policy).unwrap());
        self.source_send = self
            .engine
            .bootstrap_delegate(policy, self.roots[0], source, SEND)
            .unwrap();
        self.control_send = self
            .engine
            .bootstrap_delegate(policy, self.roots[1], comp, SEND)
            .unwrap();
        self.pairs = [
            pair(&mut self.engine, policy, Some(self.roots[3])),
            pair(&mut self.engine, comp, None),
        ];
        self.open_input();
        self.surface = surface::Receiver::new(
            APP,
            Geometry {
                epoch: self.surface_epoch,
                ..geometry()
            },
            100,
        )
        .unwrap();
        self.enter();
        assert!(self.engine.check_invariants());
    }
    fn enter(&mut self) {
        self.source_id = 0;
        self.control_id = 0;
        self.actor(true, Operation::Sync, 1, 0);
        self.actor(false, Operation::Focus, 101, 0);
    }
    fn open_input(&mut self) {
        let [comp, source, _] = self.actors;
        self.input = input::Service::new(
            input::Configuration {
                epoch: self.input_epoch,
                source: input::Actor {
                    endpoint: recv(self.roots[0]),
                    pid: source,
                },
                compositor: input::Actor {
                    endpoint: recv(self.roots[1]),
                    pid: comp,
                },
                supervisor: input::Actor {
                    endpoint: recv(self.roots[2]),
                    pid: INIT,
                },
                applications: recv(self.roots[3]),
                width: 800,
                height: 600,
            },
            &[input::ClientBinding { id: 101, pid: APP }],
        )
        .unwrap();
    }
    /// Another size on the same endpoints, as the compositor does it.
    fn resize(&mut self, width: u16, height: u16) {
        self.input_epoch += surface::RESIZE_EPOCH;
        self.surface_epoch += surface::RESIZE_EPOCH;
        self.open_input();
        self.surface = surface::Receiver::new(
            APP,
            Geometry {
                assigned: Rectangle {
                    width,
                    height,
                    ..geometry().assigned
                },
                epoch: self.surface_epoch,
                ..geometry()
            },
            100,
        )
        .unwrap();
        self.enter();
    }
}
struct Port(Rc<RefCell<Host>>, usize);
impl Transport for Port {
    fn send(&mut self, to: SendEndpoint, message: &Outgoing) -> Result<(), RuntimeError> {
        let mut h = self.0.borrow_mut();
        let message = Message::decode(message.as_bytes()).unwrap();
        if self.1 == 0 && message.tag == iw::TAG {
            let request =
                Request::decode(&message.data[..message.len as usize], h.input_epoch).unwrap();
            if request.operation == Operation::Ack && h.cancel_on_ack > 0 {
                h.cancel_on_ack -= 1;
                if h.cancel_on_ack == 0 {
                    h.actor(false, Operation::Focus, 0, 0);
                }
            }
            if request.operation == Operation::Ack && h.clipboard_sequence == Some(request.arg0) {
                h.clipboard_trace.push(ClipboardTrace::AckAttempted);
                match h.clipboard_fault {
                    ClipboardFault::FocusBeforeAck => {
                        // Runs after the successful clipboard exchange,
                        // before publishing ACK: real compositor-authorized
                        // Service focus cancellation supersedes that offer.
                        h.actor(false, Operation::Focus, 0, 0);
                        h.clipboard_trace.push(ClipboardTrace::FocusCanceled);
                    }
                    ClipboardFault::AckSendClosed => {
                        h.engine.close(APP, to.handle().raw()).unwrap();
                    }
                    _ => {}
                }
            }
        }
        h.engine
            .send(APP, to.handle().raw(), &message)
            .map_err(|e| RuntimeError::Kernel(e.code() as i16))?;
        h.pump(self.1);
        Ok(())
    }
    fn receive(&mut self, from: ReceiveEndpoint) -> Result<Received, RuntimeError> {
        let mut h = self.0.borrow_mut();
        if self.1 == 0
            && ((h.clipboard_fault == ClipboardFault::ReceiveClosed && h.clipboard_reply_queued)
                || (h.clipboard_fault == ClipboardFault::AckReplyClosed
                    && h.clipboard_ack_reply_queued))
        {
            // Actual capability closure supplies BadHandle; no fabricated
            // successful reply or protocol ACK reaches the app.
            h.engine.close(APP, from.handle().raw()).unwrap();
        }
        let m = h
            .engine
            .receive(APP, from.handle().raw())
            .map_err(|e| RuntimeError::Kernel(e.code() as i16))?;
        let received = Received::from_bytes(m.encode(), m.len as u64)?;
        if m.tag == clip::TAG {
            assert_eq!(m.sender_pid, h.actors[2]);
            h.clipboard_reply_queued = false;
            h.clipboard_trace.push(ClipboardTrace::Received);
        }
        Ok(received)
    }
    fn close(&mut self, handle: Handle) -> Result<(), RuntimeError> {
        let mut h = self.0.borrow_mut();
        h.closed.push(handle.raw());
        h.engine
            .close(APP, handle.raw())
            .map_err(|e| RuntimeError::Kernel(e.code() as i16))?;
        if h.fail_close && h.closed.len() == 1 {
            Err(RuntimeError::InvalidReturn)
        } else {
            Ok(())
        }
    }
    fn yield_now(&mut self) -> Result<(), RuntimeError> {
        Ok(())
    }
}
fn app(h: &Rc<RefCell<Host>>, scale: u32) -> App<Port, Port> {
    let p = h.borrow().pairs[0];
    let input = Input::new(
        Port(h.clone(), 0),
        Binding {
            epoch: IE,
            service_pid: POLICY,
            client_id: 101,
            width: h.borrow().geometry.width,
            height: h.borrow().geometry.height,
            send: send(p.send),
            receive: recv(p.receive),
        },
        8,
    )
    .unwrap();
    app_with_input(h, scale, input)
}
fn app_with_input<I: Transport>(
    h: &Rc<RefCell<Host>>,
    scale: u32,
    input: Input<I>,
) -> App<I, Port> {
    let p = h.borrow().pairs[1];
    let mut surface = Surface::new(
        Port(h.clone(), 1),
        COMP,
        SE,
        send(p.send),
        recv(p.receive),
        8,
    )
    .unwrap();
    let geometry = surface.geometry().unwrap();
    App::new(input, surface, geometry, scale).unwrap()
}
fn finish(a: &mut App<impl Transport, Port>) {
    let viewport = a.viewport();
    let frame = Geometry {
        width: viewport.width(),
        height: viewport.height(),
        assigned: Rectangle {
            x: 0,
            y: 0,
            width: viewport.width().try_into().unwrap(),
            height: viewport.height().try_into().unwrap(),
        },
        epoch: SE,
    };
    // A turn paints up to eight tiles. Allow a final turn for input acknowledgement.
    for _ in 0..frame.tiles().div_ceil(8) + 1 {
        a.step().unwrap();
        if a.evidence().ready {
            return;
        }
    }
    panic!("no complete current frame")
}
fn keys(h: &Rc<RefCell<Host>>, a: &mut App<Port, Port>, bytes: &[u8]) {
    for byte in bytes {
        h.borrow_mut().key(*byte);
        a.step().unwrap();
    }
}
#[test]
fn cursor_failure_closes_both_owners_and_a_fresh_binding_can_request_text() {
    let h = Host::new();
    h.borrow_mut().surface.enable_cursor();
    let mut a = app(&h, 1);
    a.enable_cursor().unwrap();
    finish(&mut a);
    let r = nieuw_os_calculator::render::Layout::new(a.viewport()).expression;
    let x = geometry().assigned.x + r.x + 8;
    let y = geometry().assigned.y + r.y + 4;
    h.borrow_mut().drop_cursor = true;
    h.borrow_mut().mouse(x, y, 0);
    assert!(matches!(a.step(), Err(Error::Surface(_))));
    assert!(!a.evidence().ready);
    assert!(!a.can_idle());
    assert_closed_pairs(&h.borrow(), h.borrow().pairs);
    h.borrow_mut().replace_services();
    h.borrow_mut().drop_cursor = false;
    h.borrow_mut().surface.enable_cursor();
    let epoch = h.borrow().input_epoch;
    let (input, surface, g) = replacement_sessions(&h, epoch);
    a.rebind_presentation(input, surface, g).unwrap();
    finish(&mut a);
    // The new input epoch has not supplied a pointer location yet.
    assert_eq!(h.borrow().cursors, [1]);
    h.borrow_mut().mouse(x, y, 0);
    finish(&mut a);
    assert_eq!(h.borrow().cursors, [1, 1]);
    h.borrow_mut().drop_input = true;
    assert!(matches!(a.step(), Err(Error::Input(_))));
    assert_eq!(h.borrow().cursors, [1, 1, 0]);
    assert!(!a.evidence().ready);
    assert!(h.borrow().engine.check_invariants());
}

#[test]
fn cursor_restore_failure_preserves_the_original_input_error_and_closes_both_owners() {
    let h = Host::new();
    h.borrow_mut().surface.enable_cursor();
    let mut a = app(&h, 1);
    a.enable_cursor().unwrap();
    finish(&mut a);
    let r = nieuw_os_calculator::render::Layout::new(a.viewport()).expression;
    h.borrow_mut().mouse(
        geometry().assigned.x + r.x + 8,
        geometry().assigned.y + r.y + 4,
        0,
    );
    finish(&mut a);
    assert_eq!(h.borrow().cursors, [1]);
    let errors = a.evidence().errors;
    h.borrow_mut().drop_input = true;
    h.borrow_mut().drop_cursor = true;
    assert!(matches!(a.step(), Err(Error::Input(_))));
    assert_eq!(a.evidence().errors, errors + 2);
    assert!(!a.evidence().ready);
    assert_closed_pairs(&h.borrow(), h.borrow().pairs);
}

#[test]
fn superseded_hover_cannot_publish_text() {
    let h = Host::new();
    h.borrow_mut().surface.enable_cursor();
    let mut a = app(&h, 1);
    a.enable_cursor().unwrap();
    finish(&mut a);
    let r = nieuw_os_calculator::render::Layout::new(a.viewport()).expression;
    let x = geometry().assigned.x + r.x + 8;
    let y = geometry().assigned.y + r.y + 4;
    h.borrow_mut().mouse(x, y - 5, 0);
    finish(&mut a);
    assert!(h.borrow().cursors.is_empty());
    // Supersede the fourth offer. Its cancellation arrives in the next step.
    for key in [0x2a, 0xaa, 0x2a] {
        h.borrow_mut().key(key);
    }
    h.borrow_mut().mouse(x, y, 0);
    h.borrow_mut().cancel_on_ack = 4;
    a.step().unwrap();
    assert_eq!(a.evidence().superseded, 1);
    assert!(h.borrow().cursors.is_empty());
    assert!(!a.model().active());
}

#[test]
fn the_expression_field_requests_the_text_pointer_only_with_the_cursor_opt_in() {
    use nieuw_os_calculator::render::{Layout, Viewport};
    let g = geometry();
    let layout = Layout::new(
        Viewport::new(u32::from(g.assigned.width), u32::from(g.assigned.height), 1).unwrap(),
    );
    let field = (
        g.assigned.x + layout.expression.x + 8,
        g.assigned.y + layout.expression.y + 4,
    );
    let outside = (
        g.assigned.x + 2,
        g.assigned.y + g.assigned.height as u32 - 2,
    );
    // Without the window-session opt-in nothing is sent.
    let h = Host::new();
    let mut a = app(&h, 1);
    finish(&mut a);
    h.borrow_mut().mouse(field.0, field.1, 0);
    finish(&mut a);
    assert!(h.borrow().cursors.is_empty());
    // With it: text over the field, default elsewhere, each sent once.
    let h = Host::new();
    h.borrow_mut().surface = surface::Receiver::new_retained(APP, geometry(), 100).unwrap();
    h.borrow_mut().surface.enable_cursor();
    let mut a = app(&h, 1);
    a.enable_retained().unwrap();
    a.enable_cursor().unwrap();
    finish(&mut a);
    for (x, y) in [field, (field.0 + 4, field.1), outside, field] {
        h.borrow_mut().mouse(x, y, 0);
        finish(&mut a);
    }
    assert_eq!(h.borrow().cursors, [1, 0, 1]);
    h.borrow_mut().actor(false, Operation::Focus, 0, 0);
    a.step().unwrap();
    h.borrow_mut().actor(false, Operation::Focus, 101, 0);
    keys(&h, &mut a, &[0x2a, 0xaa]);
    assert_eq!(h.borrow().cursors, [1, 0, 1, 0]);
    assert!(h.borrow().engine.check_invariants());
}

#[test]
fn keyboard_panels_cover_and_uncover_the_expression_under_the_pointer() {
    let h = Host::new();
    h.borrow_mut().surface.enable_cursor();
    let mut a = app(&h, 1);
    a.enable_cursor().unwrap();
    finish(&mut a);
    let r = nieuw_os_calculator::render::Layout::new(a.viewport()).expression;
    let x = geometry().assigned.x + r.x + 8;
    let y = geometry().assigned.y + r.y + 4;
    h.borrow_mut().mouse(x, y, 0);
    finish(&mut a);
    keys(&h, &mut a, &[0x23, 0xa3]); // H opens History without a mouse event.
    assert_eq!(h.borrow().cursors, [1, 0]);
    keys(&h, &mut a, &[0x32, 0xb2]); // M switches to Memory.
    h.borrow_mut().mouse(x + 4, y, 0);
    finish(&mut a);
    assert_eq!(h.borrow().cursors, [1, 0]);
    keys(&h, &mut a, &[0x01, 0x81]); // Escape uncovers the field.
    assert_eq!(h.borrow().cursors, [1, 0, 1]);
}

#[test]
fn proportional_expression_click_and_drag_use_actual_input_pipeline() {
    use nieuw_os_calculator::render::{Layout, Viewport};
    use nieuw_os_graphics::{Font, Size, Weight};
    for scale in [1, 2] {
        let h = Host::new();
        let mut a = app(&h, scale);
        finish(&mut a);
        keys(
            &h,
            &mut a,
            &[
                0x02, 0x82, 0x34, 0xb4, 0x02, 0x82, 0x2a, 0x0d, 0x8d, 0x0a, 0x8a, 0xaa, 0x09, 0x89,
                0x35, 0xb5, 0x03, 0x83, 0x2a, 0x0b, 0x8b, 0xaa,
            ],
        );
        assert_eq!(a.model().expression(), "1.1+(8/2)");
        let g = geometry();
        let layout = Layout::new(
            Viewport::new(
                u32::from(g.assigned.width),
                u32::from(g.assigned.height),
                scale,
            )
            .unwrap(),
        );
        let font = Font::new(Size::Body, Weight::Regular, scale == 2);
        let x = g.assigned.x + (layout.expression.x + layout.expression.width - 13) * scale;
        let y = g.assigned.y + (layout.expression.y + 4) * scale;
        for buttons in [0, 1, 0] {
            h.borrow_mut().mouse(x, y, buttons);
            finish(&mut a);
        }
        assert_eq!(a.model().caret(), 9);
        keys(&h, &mut a, &[0x04, 0x84]);
        assert_eq!(a.model().expression(), "1.1+(8/2)3");
        // Right-aligned text moves one glyph left when the 3 is inserted.
        let x = x - font.measure("3");
        h.borrow_mut().mouse(x, y, 1);
        finish(&mut a);
        let start = x - font.measure("1.1+(8/2)");
        h.borrow_mut().mouse(start, y, 1);
        finish(&mut a);
        h.borrow_mut().mouse(start, y, 0);
        finish(&mut a);
        assert_eq!(a.model().selection(), 0..9);
        assert!(h.borrow().engine.check_invariants());
    }
}
fn clipboard_ready(h: &Rc<RefCell<Host>>, enabled: bool) -> App<Port, Port> {
    let mut a = app(h, 1);
    if enabled {
        a.enable_clipboard();
    }
    finish(&mut a);
    keys(h, &mut a, &[0x03, 0x83]); // existing synthetic expression "2"
    keys(h, &mut a, &[0x1d, 0x1e, 0x9e]); // held Ctrl, then Ctrl+A selects it
    finish(&mut a);
    assert_eq!(a.model().expression(), "2");
    assert_eq!(a.model().selection(), 0..1);
    assert_eq!(a.model().evaluations(), 0);
    assert_eq!(a.model().failures(), 0);
    assert!(a.model().answer().is_none());
    assert!(a.evidence().ready);
    a
}

fn assert_retained_calculator_pixels(a: &App<Port, Port>, h: &Host, scale: u32) {
    use nieuw_os_calculator::render::{render_tile, Rect, Viewport};
    let g = geometry();
    let viewport = Viewport::new(
        u32::from(g.assigned.width),
        u32::from(g.assigned.height),
        scale,
    )
    .unwrap();
    let mut pixels = [0; 256];
    for tile in 0..g.tiles() {
        let r = g.rectangle(tile).unwrap();
        render_tile(
            a.model(),
            viewport,
            Rect {
                x: r.x,
                y: r.y,
                width: u32::from(r.width),
                height: u32::from(r.height),
            },
            &mut pixels,
        )
        .unwrap();
        for row in 0..u32::from(r.height) {
            for col in 0..u32::from(r.width) {
                let at = ((g.assigned.y + r.y + row) * 800 + g.assigned.x + r.x + col) as usize;
                assert_eq!(
                    h.framebuffer[at],
                    pixels[(row * u32::from(r.width) + col) as usize],
                    "retained calculator differs at tile {tile}, ({col},{row})"
                );
            }
        }
    }
    for (at, pixel) in h.framebuffer.iter().enumerate() {
        let (x, y) = (at as u32 % 800, at as u32 / 800);
        let r = g.assigned;
        if x < r.x || y < r.y || x >= r.x + u32::from(r.width) || y >= r.y + u32::from(r.height) {
            assert_eq!(*pixel, 0, "calculator paint escaped its assigned surface");
        }
    }
}

#[test]
fn retained_calculator_exact_pixels_work_reduction_and_partial_supersede() {
    for scale in [1, 2] {
        let h = Host::new();
        h.borrow_mut().surface = surface::Receiver::new_retained(APP, geometry(), 100).unwrap();
        let mut a = app(&h, scale);
        a.enable_retained().unwrap();
        finish(&mut a);
        assert!(!a.model().active(), "empty input cannot establish focus");
        assert_retained_calculator_pixels(&a, &h.borrow(), scale);
        assert_eq!(a.surface_counts().committed_tiles, geometry().tiles());
        assert_eq!(a.surface_counts().retained_tiles, 0);
        let before = a.surface_counts();
        keys(&h, &mut a, &[0x03, 0x83]);
        finish(&mut a);
        assert_eq!(a.model().expression(), "2");
        assert_eq!(a.model().evaluations(), 0);
        assert!(a.model().active(), "first key must activate the field");
        let after = a.surface_counts();
        assert!(after.retained_tiles > before.retained_tiles);
        let old_full_sends: u64 = (0..geometry().tiles())
            .map(|tile| {
                geometry()
                    .rectangle(tile)
                    .unwrap()
                    .bytes()
                    .div_ceil(surface::CHUNK) as u64
                    + 2
            })
            .sum();
        assert!(
            (after.sent_messages - before.sent_messages) * 10 < old_full_sends,
            "calculator edit must remove at least 90% of old full-grid SUR sends"
        );
        assert_retained_calculator_pixels(&a, &h.borrow(), scale);

        let frames = a.evidence().frames;
        let committed = a.surface_counts().committed_tiles;
        h.borrow_mut().key(0x04); // Append "3", stop after the first changed tile.
        for _ in 0..geometry().tiles() {
            a.step().unwrap();
            if a.surface_counts().committed_tiles > committed {
                break;
            }
        }
        assert!(a.surface_counts().committed_tiles > committed);
        assert_eq!(a.evidence().frames, frames);
        keys(&h, &mut a, &[0x84, 0x05, 0x85]); // Supersede with "4".
        finish(&mut a);
        assert_eq!(a.model().expression(), "234");
        assert_eq!(
            h.borrow().surface.completed_frame(),
            Some(a.model().generation())
        );
        assert_retained_calculator_pixels(&a, &h.borrow(), scale);
        assert!(h.borrow().engine.check_invariants());
    }
}

#[test]
fn lost_retained_reply_never_presents_or_drops_calculator_work() {
    let h = Host::new();
    h.borrow_mut().surface = surface::Receiver::new_retained(APP, geometry(), 100).unwrap();
    let mut a = app(&h, 1);
    a.enable_retained().unwrap();
    finish(&mut a);
    let frames = a.evidence().frames;
    let blits = h.borrow().blits;
    h.borrow_mut().drop_blit = true;
    h.borrow_mut().key(0x03);
    assert!(matches!(a.step(), Err(Error::Surface(_))));
    assert_eq!(
        h.borrow().blits,
        blits,
        "the lost reply must be Retain, not a blit"
    );
    assert_eq!(a.model().expression(), "2");
    assert_eq!(a.model().evaluations(), 0);
    assert_eq!(a.evidence().frames, frames);
    assert!(!a.evidence().ready);
    assert!(!a.can_idle());
    assert!(h.borrow().engine.check_invariants());
}

#[test]
fn current_result_can_be_selected_by_pointer_or_shortcut_and_copied_over_existing_typed_pair() {
    use nieuw_os_calculator::render::{Layout, Viewport};
    for scale in [1, 2] {
        for pointer in [false, true] {
            let h = Host::new();
            let mut a = app(&h, scale);
            a.enable_clipboard();
            finish(&mut a);
            keys(
                &h,
                &mut a,
                &[0x08, 0x88, 0x35, 0xb5, 0x03, 0x83, 0x1c, 0x9c],
            );
            finish(&mut a);
            assert_eq!(a.model().expression(), "7/2");
            if pointer {
                let g = geometry();
                let view = Viewport::new(
                    u32::from(g.assigned.width),
                    u32::from(g.assigned.height),
                    scale,
                )
                .unwrap();
                let bounds = Layout::new(view).result_bounds(view.scale());
                let (x, y) = (
                    g.assigned.x + (bounds.x + 8) * scale,
                    g.assigned.y + (bounds.y + 8) * scale,
                );
                for buttons in [0, 1, 0] {
                    h.borrow_mut().mouse(x, y, buttons);
                    finish(&mut a);
                }
            } else {
                keys(&h, &mut a, &[0x1d, 0x13, 0x93, 0x9d]);
                finish(&mut a);
            }
            assert!(a.model().result_selected());
            assert_eq!(a.model().clipboard_selection(), "3,5");
            keys(&h, &mut a, &[0x1d, 0x2d, 0xad, 0x9d]); // Ctrl+X cannot cut a result.
            assert!(a.model().result_selected());
            assert_eq!(a.model().expression(), "7/2");
            assert!(h.borrow().clipboard_trace.is_empty());
            keys(&h, &mut a, &[0x1d, 0x2e, 0xae, 0x9d]);
            finish(&mut a);
            assert_eq!(h.borrow().clipboard_copies, ["3,5"]);
            assert_eq!(a.model().expression(), "7/2");
            assert_eq!(a.model().evaluations(), 1);
            assert_eq!(a.evidence().errors, 0);
            assert_retained_calculator_pixels(&a, &h.borrow(), scale);
            // Actual later edit makes the cached answer stale and unselectable.
            keys(
                &h,
                &mut a,
                &[0x05, 0x85, 0x1d, 0x13, 0x93, 0x2e, 0xae, 0x9d],
            );
            finish(&mut a);
            assert!(!a.model().current());
            assert_eq!(h.borrow().clipboard_copies, ["3,5"]);
            assert!(h.borrow().engine.check_invariants());
            a.stop_clean().unwrap();
        }
    }
}
#[test]
fn cut_copies_only_the_selected_expression_range_and_undo_restores_it() {
    let h = Host::new();
    let mut a = app(&h, 1);
    a.enable_clipboard();
    finish(&mut a);
    keys(&h, &mut a, &[0x03, 0x83, 0x04, 0x84, 0x05, 0x85]); // 234
    keys(&h, &mut a, &[0xe0, 0x4b, 0xe0, 0xcb]); // Left
    keys(&h, &mut a, &[0x2a, 0xe0, 0x4b, 0xe0, 0xcb, 0xaa]); // Shift+Left
    assert_eq!(a.model().selection(), 1..2);
    keys(&h, &mut a, &[0x1d, 0x2d, 0xad]); // hold Ctrl and tap X
    assert_eq!(h.borrow().clipboard_copies, ["3"]);
    assert_eq!(a.model().expression(), "24");
    assert_eq!(a.model().selection(), 1..1);
    assert_eq!(a.model().notice(), Notice::ClipboardCopied);
    keys(&h, &mut a, &[0x2d, 0xad]); // empty selection must not delete "4"
    assert_eq!(h.borrow().clipboard_copies, ["3"]);
    assert_eq!(a.model().expression(), "24");
    assert_eq!(a.model().notice(), Notice::ClipboardSelection);
    keys(&h, &mut a, &[0x2c, 0xac, 0x9d]); // Ctrl+Z
    assert_eq!(a.model().expression(), "234");
    assert_eq!(a.model().selection(), 1..2);
    assert_eq!(a.model().caret(), 1);
    a.stop_clean().unwrap();
}

#[test]
fn cut_refuses_oversized_and_unfocused_expression_selections_without_truncating() {
    let h = Host::new();
    let mut a = app(&h, 1);
    a.enable_clipboard();
    finish(&mut a);
    for _ in 0..=clip::MAX_TEXT {
        keys(&h, &mut a, &[0x03, 0x83]); // 2
    }
    keys(&h, &mut a, &[0x1d, 0x1e, 0x9e, 0x2d, 0xad, 0x9d]); // Ctrl+A, Ctrl+X
    assert_eq!(a.model().notice(), Notice::ClipboardTooLong);
    assert_eq!(a.model().expression(), "2".repeat(clip::MAX_TEXT + 1));
    assert_eq!(a.model().selection(), 0..clip::MAX_TEXT + 1);
    keys(&h, &mut a, &[0x04, 0x84, 0x1d, 0x1e, 0x9e, 0x9d]); // replace with 3, Ctrl+A
    keys(&h, &mut a, &[0x0f, 0x8f, 0x1d, 0x2d, 0xad, 0x9d]); // Tab to keypad, Ctrl+X
    assert_ne!(a.model().focus(), 0);
    assert_eq!(a.model().expression(), "3");
    assert_eq!(a.model().selection(), 0..1);
    assert!(h.borrow().clipboard_trace.is_empty());
    a.stop_clean().unwrap();
}

#[test]
fn cut_keeps_selection_if_copy_is_denied_or_original_ack_is_superseded_or_lost() {
    for fault in [
        ClipboardFault::CopyDenied,
        ClipboardFault::FocusBeforeAck,
        ClipboardFault::AckReplyClosed,
    ] {
        let h = Host::new();
        let mut a = clipboard_ready(&h, true);
        h.borrow_mut().clipboard_fault = fault;
        h.borrow_mut().key(0x2d); // Ctrl+X
        let result = a.step();
        if fault == ClipboardFault::AckReplyClosed {
            assert!(matches!(result, Err(Error::Input(_))));
        } else {
            result.unwrap();
        }
        assert_eq!(a.model().expression(), "2");
        assert_eq!(a.model().selection(), 0..1);
        assert!(h
            .borrow()
            .clipboard_trace
            .contains(&ClipboardTrace::AckAttempted));
        if fault == ClipboardFault::CopyDenied {
            assert!(h.borrow().clipboard_copies.is_empty());
            assert_eq!(a.model().notice(), Notice::ClipboardUnavailable);
        } else {
            assert_eq!(h.borrow().clipboard_copies, ["2"]);
            assert!(!a.model().active());
        }
        assert!(h.borrow().engine.check_invariants());
        a.stop_clean().unwrap();
    }
}

#[test]
fn enabled_clipboard_pastes_only_after_real_input_ack_and_never_evaluates_text() {
    for enabled in [false, true] {
        let h = Host::new();
        let mut a = clipboard_ready(&h, enabled);
        let acks = a.evidence().input_acks;
        h.borrow_mut().key(0x2f); // real Ctrl+V Press
        a.step().unwrap();
        assert_eq!(a.evidence().input_acks, acks + 1);
        if enabled {
            assert_eq!(a.model().expression(), "6/2");
            let sequence = h.borrow().clipboard_sequence.unwrap();
            assert_eq!(
                h.borrow().clipboard_trace,
                [
                    ClipboardTrace::Requested(sequence),
                    ClipboardTrace::ReplyQueued,
                    ClipboardTrace::Received,
                    ClipboardTrace::AckAttempted,
                    ClipboardTrace::AckStatus(0),
                ]
            );
            assert!(!a.evidence().ready);
            finish(&mut a);
            assert!(a.evidence().ready);
            assert_eq!(
                h.borrow().surface.completed_frame(),
                Some(a.model().generation())
            );
        } else {
            assert_eq!(a.model().expression(), "2");
            assert!(h.borrow().clipboard_trace.is_empty());
        }
        assert_eq!(a.model().evaluations(), 0);
        assert_eq!(a.model().failures(), 0);
        assert!(a.model().answer().is_none());
        a.stop_clean().unwrap();
        assert!(h.borrow().engine.check_invariants());
    }
}

#[test]
fn received_paste_is_discarded_when_real_focus_cancellation_supersedes_its_ack() {
    let h = Host::new();
    let mut a = clipboard_ready(&h, true);
    let superseded = a.evidence().superseded;
    h.borrow_mut().clipboard_fault = ClipboardFault::FocusBeforeAck;
    h.borrow_mut().key(0x2f);
    a.step().unwrap();
    assert_eq!(a.model().expression(), "2");
    assert_eq!(a.model().selection(), 0..1);
    assert_eq!(a.model().evaluations(), 0);
    assert_eq!(a.model().failures(), 0);
    assert!(a.model().answer().is_none());
    assert!(!a.model().active());
    assert_eq!(a.evidence().superseded, superseded + 1);
    let sequence = h.borrow().clipboard_sequence.unwrap();
    assert_eq!(
        h.borrow().clipboard_trace,
        [
            ClipboardTrace::Requested(sequence),
            ClipboardTrace::ReplyQueued,
            ClipboardTrace::Received,
            ClipboardTrace::AckAttempted,
            ClipboardTrace::FocusCanceled,
            ClipboardTrace::AckStatus(input::Error::StaleAck as u64),
        ]
    );
    assert!(h.borrow().engine.check_invariants());
    a.stop_clean().unwrap();
}

#[test]
fn clipboard_or_later_ack_transport_failure_keeps_selection_and_cannot_fake_ready_or_ack() {
    for fault in [
        ClipboardFault::ReceiveClosed,
        ClipboardFault::AckSendClosed,
        ClipboardFault::AckReplyClosed,
    ] {
        let h = Host::new();
        let mut a = clipboard_ready(&h, true);
        let acks = a.evidence().input_acks;
        let errors = a.evidence().errors;
        h.borrow_mut().clipboard_fault = fault;
        h.borrow_mut().key(0x2f);
        assert!(matches!(a.step(), Err(Error::Input(_))));
        assert_eq!(a.model().expression(), "2");
        assert_eq!(a.model().selection(), 0..1);
        assert_eq!(a.model().evaluations(), 0);
        assert_eq!(a.model().failures(), 0);
        assert!(a.model().answer().is_none());
        assert_eq!(a.evidence().input_acks, acks);
        assert_eq!(a.evidence().errors, errors + 1);
        assert_eq!(
            a.model().notice(),
            nieuw_os_calculator::model::Notice::InputLost
        );
        let trace = h.borrow().clipboard_trace.clone();
        assert!(trace.contains(&ClipboardTrace::ReplyQueued));
        if fault == ClipboardFault::ReceiveClosed {
            assert!(!trace.contains(&ClipboardTrace::Received));
            assert!(!trace.contains(&ClipboardTrace::AckAttempted));
        } else {
            assert!(trace.contains(&ClipboardTrace::Received));
            assert!(trace.contains(&ClipboardTrace::AckAttempted));
        }
        assert_eq!(
            trace.contains(&ClipboardTrace::AckStatus(0)),
            fault == ClipboardFault::AckReplyClosed
        );
        // Even after every tile of the error state has genuinely committed,
        // failed input cannot become Ready or silently retry the old gesture.
        for _ in 0..geometry().tiles().div_ceil(8) + 1 {
            a.step().unwrap();
            assert!(!a.evidence().ready);
            assert!(!a.can_idle());
        }
        assert_eq!(
            h.borrow().surface.completed_frame(),
            Some(a.model().generation())
        );
        assert_eq!(h.borrow().clipboard_trace, trace);
        assert_eq!(a.evidence().input_acks, acks);
        assert_eq!(a.model().expression(), "2");
        assert!(h.borrow().engine.check_invariants());
        a.stop_clean().unwrap();
    }
}
fn replacement_sessions(
    h: &Rc<RefCell<Host>>,
    input_epoch: u64,
) -> (Input<Port>, Surface<Port>, Geometry) {
    let host = h.borrow();
    let p = host.pairs[0];
    let policy = host.actors[2];
    drop(host);
    let input = Input::new(
        Port(h.clone(), 0),
        Binding {
            epoch: input_epoch,
            service_pid: policy,
            client_id: 101,
            width: 800,
            height: 600,
            send: send(p.send),
            receive: recv(p.receive),
        },
        8,
    )
    .unwrap();
    let (surface, geometry) = replacement_surface(h);
    (input, surface, geometry)
}
fn replacement_surface(h: &Rc<RefCell<Host>>) -> (Surface<Port>, Geometry) {
    let host = h.borrow();
    let s = host.pairs[1];
    let comp = host.actors[0];
    let surface_epoch = host.surface_epoch;
    drop(host);
    let mut surface = Surface::new(
        Port(h.clone(), 1),
        comp,
        surface_epoch,
        send(s.send),
        recv(s.receive),
        8,
    )
    .unwrap();
    let geometry = surface.geometry().unwrap();
    (surface, geometry)
}
fn computed_work(h: &Rc<RefCell<Host>>, a: &mut App<Port, Port>) {
    finish(a);
    // A real failed evaluation, reset, successful expression, then move its
    // caret left: preservation is tested with nonzero counters and a caret
    // different from the expression end, using authenticated scan events.
    keys(h, a, &[0x1c, 0x9c, 0x2e, 0xae]);
    keys(
        h,
        a,
        &[
            0x03, 0x83, 0x2a, 0x0d, 0x8d, 0xaa, 0x04, 0x84, 0x1c, 0x9c, 0xe0, 0x4b, 0xe0, 0xcb,
        ],
    );
    finish(a);
    assert_computed_work(a);
}
fn assert_computed_work(a: &App<Port, Port>) {
    assert_eq!(a.model().expression(), "2+3");
    assert_eq!(a.model().caret(), 2);
    assert_eq!(a.model().selection(), 2..2);
    assert_eq!(a.model().answer().unwrap().value.raw(), 5 * SCALE);
    assert!(a.model().current());
    assert_eq!(a.model().evaluations(), 1);
    assert_eq!(a.model().failures(), 1);
}
fn assert_closed_pairs(h: &Host, pairs: [Pair; 2]) {
    for pair in pairs {
        assert_eq!(
            h.engine.check_endpoint(APP, pair.send, SEND),
            Err(capability_core::Error::BadHandle)
        );
        assert_eq!(
            h.engine.check_endpoint(APP, pair.receive, RECV),
            Err(capability_core::Error::BadHandle)
        );
    }
}

#[test]
fn real_service_replacement_preserves_work_and_requires_new_complete_frame_acknowledgements() {
    for drop_ack in [false, true] {
        let h = Host::new();
        let mut a = app(&h, 1);
        computed_work(&h, &mut a);
        let evidence = a.evidence();
        let old_pairs = h.borrow().pairs;
        a.detach_presentation().unwrap();
        assert!(!a.can_idle());
        assert!(!a.evidence().ready);
        assert_computed_work(&a);
        {
            let mut host = h.borrow_mut();
            host.replace_services();
            assert_closed_pairs(&host, old_pairs);
            for pid in [COMP, SOURCE, POLICY] {
                assert_eq!(
                    host.engine.send(pid, old_pairs[0].send, &Message::new()),
                    Err(capability_core::Error::BadHandle)
                );
            }
            for pair in host.pairs {
                assert!(host.engine.check_endpoint(APP, pair.send, SEND).is_ok());
                assert!(host.engine.check_endpoint(APP, pair.receive, RECV).is_ok());
            }
            // Old epochs still fail even when carried over a genuinely fresh
            // kernel-authenticated app channel to the replacement service.
            let p = host.pairs[0];
            let mut stale = Message::new();
            stale.tag = iw::TAG;
            stale.len = iw::SIZE as u32;
            stale.data[..iw::SIZE].copy_from_slice(
                &Request {
                    operation: Operation::Peek,
                    id: 900,
                    epoch: IE,
                    arg0: 0,
                    arg1: 0,
                }
                .encode(),
            );
            host.engine.send(APP, p.send, &stale).unwrap();
            let actual = host.engine.receive(p.server, p.ingress).unwrap();
            let received = Received::from_bytes(actual.encode(), actual.len as u64).unwrap();
            assert_eq!(received.sender(), APP);
            assert!(matches!(
                host.input.handle(recv(p.ingress), &received),
                Err(input::Error::WrongEpoch)
            ));
            let p = host.pairs[1];
            let payload = surface::Header {
                operation: surface::Operation::Info,
                request: 900,
                epoch: SE,
                frame: 0,
                tile: 0,
                arg0: 0,
                arg1: 0,
            }
            .encode();
            stale.tag = surface::TAG;
            stale.len = payload.len() as u32;
            stale.data[..payload.len()].copy_from_slice(&payload);
            host.engine.send(APP, p.send, &stale).unwrap();
            let actual = host.engine.receive(p.server, p.ingress).unwrap();
            let now = host.now;
            assert!(matches!(
                host.surface
                    .accept(actual.sender_pid, now, &actual.data[..actual.len as usize]),
                Err(surface::Error::Epoch)
            ));
            assert_eq!(host.surface.completed_frame(), None);
        }
        let epoch = h.borrow().input_epoch;
        let (input, surface, geometry) = replacement_sessions(&h, epoch);
        a.rebind_presentation(input, surface, geometry).unwrap();
        assert!(!a.can_idle());
        assert_computed_work(&a);
        assert!(!a.evidence().ready);
        assert_eq!(a.evidence().presented_generation, 0);
        assert_eq!(a.evidence().frames, evidence.frames);
        h.borrow_mut().drop_final_blit = drop_ack;
        if drop_ack {
            let blits = h.borrow().blits;
            let mut failed = false;
            for _ in 0..geometry.tiles().div_ceil(8) + 1 {
                match a.step() {
                    Ok(()) => assert!(!a.evidence().ready),
                    Err(Error::Surface(_)) => {
                        failed = true;
                        break;
                    }
                    other => panic!("unexpected recovery result: {other:?}"),
                }
            }
            assert!(failed);
            assert_eq!(h.borrow().blits, blits + geometry.tiles() as usize);
            assert!(h.borrow().surface.completed_frame().is_some());
            assert!(!a.evidence().ready);
            assert_eq!(a.evidence().frames, evidence.frames);
            assert_eq!(a.evidence().tiles, evidence.tiles + geometry.tiles() - 1);
            assert_eq!(a.evidence().presented_generation, 0);
        } else {
            a.step().unwrap();
            assert!(!a.evidence().ready);
            assert_eq!(a.evidence().frames, evidence.frames);
            finish(&mut a);
            assert!(a.evidence().ready);
            assert_eq!(a.evidence().frames, evidence.frames + 1);
            assert_eq!(a.evidence().presented_generation, a.model().generation());
            assert_eq!(
                h.borrow().surface.completed_frame(),
                Some(a.model().generation())
            );
        }
        assert_computed_work(&a);
        a.stop_clean().unwrap();
        assert!(h.borrow().engine.check_invariants());
    }
}

/// Another window size starts a later epoch on the same endpoints. A display that is
/// replaced afterwards has epochs of the kernel again, which are lower.
#[test]
fn another_size_keeps_work_and_endpoints_and_a_later_display_may_count_lower() {
    let h = Host::new();
    let mut a = app(&h, 1);
    computed_work(&h, &mut a);
    let pairs = h.borrow().pairs;
    assert!(a.release_presentation());
    assert!(!a.release_presentation(), "only once");
    for pair in pairs {
        let host = h.borrow();
        assert!(host.engine.check_endpoint(APP, pair.send, SEND).is_ok());
        assert!(host.engine.check_endpoint(APP, pair.receive, RECV).is_ok());
    }
    h.borrow_mut().resize(480, 400);
    let epoch = h.borrow().input_epoch;
    let (input, surface, g) = replacement_sessions(&h, epoch);
    assert_eq!((g.assigned.width, g.assigned.height), (480, 400));
    assert_eq!(g.epoch, SE + surface::RESIZE_EPOCH);
    a.rebind_presentation(input, surface, g).unwrap();
    finish(&mut a);
    assert_computed_work(&a);
    // Input works in the later epoch.
    keys(&h, &mut a, &[0x03, 0x83]);
    assert_ne!(a.model().expression(), "2+3");

    a.detach_presentation().unwrap();
    {
        let mut host = h.borrow_mut();
        (host.input_epoch, host.surface_epoch) = (IE, SE);
        host.replace_services();
    }
    let epoch = h.borrow().input_epoch;
    let (input, surface, g) = replacement_sessions(&h, epoch);
    assert!(g.epoch < SE + surface::RESIZE_EPOCH);
    a.rebind_presentation(input, surface, g).unwrap();
    finish(&mut a);
    assert!(a.release_presentation(), "the next size counts from here");
    assert!(h.borrow().engine.check_invariants());
}

#[test]
fn rejected_rebind_epochs_and_small_scaled_geometry_close_fresh_channels_and_allow_retry() {
    for invalid in 0..3 {
        let h = Host::new();
        let mut a = app(&h, 2);
        computed_work(&h, &mut a);
        a.detach_presentation().unwrap();
        h.borrow_mut().replace_services();
        if invalid == 2 {
            let epoch = h.borrow().surface_epoch;
            h.borrow_mut().surface = surface::Receiver::new(
                APP,
                Geometry {
                    assigned: Rectangle {
                        width: 320,
                        height: 240,
                        ..geometry().assigned
                    },
                    epoch,
                    ..geometry()
                },
                100,
            )
            .unwrap();
        }
        let epoch = if invalid == 0 {
            IE
        } else {
            h.borrow().input_epoch
        };
        let (input, surface, mut geometry) = replacement_sessions(&h, epoch);
        if invalid == 1 {
            geometry.epoch = SE;
        }
        let fresh = h.borrow().pairs;
        assert_eq!(
            a.rebind_presentation(input, surface, geometry),
            Err(Error::Binding)
        );
        assert_closed_pairs(&h.borrow(), fresh);
        assert_computed_work(&a);
        assert!(!a.evidence().ready);
        assert_eq!(h.borrow().surface.completed_frame(), None);

        // Rejected sessions transfer no ownership into App. A later wholly
        // fresh service group can still bind and render the preserved work.
        h.borrow_mut().replace_services();
        let epoch = h.borrow().input_epoch;
        let (input, surface, geometry) = replacement_sessions(&h, epoch);
        a.rebind_presentation(input, surface, geometry).unwrap();
        assert!(!a.evidence().ready);
        finish(&mut a);
        assert!(a.evidence().ready);
        assert_computed_work(&a);
        a.stop_clean().unwrap();
        assert!(h.borrow().engine.check_invariants());
    }
}

#[test]
fn supervisor_retirement_detaches_both_owners_when_one_session_already_failed() {
    for input_already_closed in [false, true] {
        let h = Host::new();
        let mut a = app(&h, 1);
        computed_work(&h, &mut a);
        if input_already_closed {
            h.borrow_mut().drop_input = true;
            assert!(matches!(a.step(), Err(Error::Input(_))));
        }
        let pairs = h.borrow().pairs;
        {
            let mut host = h.borrow_mut();
            for pair in pairs {
                for handle in [pair.send, pair.receive] {
                    match host.engine.close(APP, handle) {
                        Ok(()) | Err(capability_core::Error::BadHandle) => {}
                        other => panic!("unexpected manifest retirement: {other:?}"),
                    }
                }
            }
        }
        a.detach_presentation().unwrap();
        assert!(!a.evidence().ready);
        assert_computed_work(&a);
        assert_closed_pairs(&h.borrow(), pairs);
        assert!(h.borrow().engine.check_invariants());
    }
}
#[test]
fn recent_calculations_and_unfinished_draft_roundtrip_through_real_arrow_scan_events() {
    for scale in [1, 2] {
        let h = Host::new();
        let mut a = app(&h, scale);
        finish(&mut a);
        keys(
            &h,
            &mut a,
            &[
                0x03, 0x83, 0x2a, 0x0d, 0x8d, 0xaa, 0x04, 0x84, 0x1c, 0x9c, 0x01, 0x81, 0x05, 0x85,
                0x2a, 0x09, 0x89, 0xaa, 0x06, 0x86, 0x1c, 0x9c, 0x01, 0x81, 0x0a, 0x8a, 0x35, 0xb5,
                0x03, 0x83,
            ],
        );
        finish(&mut a);
        assert_eq!(a.model().expression(), "9/2");
        assert_eq!(a.model().evaluations(), 2);
        let baseline = a.evidence();
        for (scans, expression) in [
            (&[0xe0, 0x48, 0xe0, 0xc8][..], "4*5"),
            (&[0xe0, 0x48, 0xe0, 0xc8][..], "2+3"),
            (&[0xe0, 0x50, 0xe0, 0xd0][..], "4*5"),
            (&[0xe0, 0x50, 0xe0, 0xd0][..], "9/2"),
        ] {
            keys(&h, &mut a, scans);
            finish(&mut a);
            assert_eq!(a.model().expression(), expression);
            assert_eq!(a.model().evaluations(), 2);
            assert!(!a.model().current());
            assert_eq!(a.evidence().presented_generation, a.model().generation());
            assert_eq!(a.evidence().errors, 0);
            assert!(h.borrow().engine.check_invariants());
        }
        assert_eq!(a.evidence().keys - baseline.keys, 8);
        assert_eq!(a.evidence().input_acks - baseline.input_acks, 8);
        keys(&h, &mut a, &[0x1c, 0x9c]);
        finish(&mut a);
        assert_eq!(a.model().evaluations(), 3);
        assert_eq!(a.model().answer().unwrap().value.raw(), 4_500_000_000);
        a.stop_clean().unwrap();
    }
}
#[test]
fn calculator_undo_redo_uses_authenticated_scan_events_and_commits_restored_frames() {
    for scale in [1, 2] {
        let h = Host::new();
        let mut a = app(&h, scale);
        finish(&mut a);
        keys(
            &h,
            &mut a,
            &[0x03, 0x83, 0x2a, 0x0d, 0x8d, 0xaa, 0x04, 0x84, 0x1c, 0x9c],
        );
        finish(&mut a);
        assert_eq!(a.model().expression(), "2+3");
        assert!(a.model().current());
        let evaluations = a.model().evaluations();
        let baseline = a.evidence();
        // Backspace, undo, redo, undo: all decoded by the real input service.
        for (scans, expression) in [
            (&[0x0e, 0x8e][..], "2+"),
            (&[0x1d, 0x2c, 0xac, 0x9d][..], "2+3"),
            (&[0x1d, 0x15, 0x95, 0x9d][..], "2+"),
            (&[0x1d, 0x2c, 0xac, 0x9d][..], "2+3"),
        ] {
            keys(&h, &mut a, scans);
            assert_eq!(a.model().expression(), expression);
            assert!(!a.model().current());
            assert_eq!(a.model().evaluations(), evaluations);
            finish(&mut a);
            assert_eq!(
                h.borrow().surface.completed_frame(),
                Some(a.model().generation())
            );
            assert_eq!(a.evidence().presented_generation, a.model().generation());
            assert_eq!(a.evidence().errors, 0);
            assert!(h.borrow().engine.check_invariants());
        }
        assert_eq!(a.evidence().keys - baseline.keys, 14);
        assert_eq!(a.evidence().input_acks - baseline.input_acks, 14);
        keys(&h, &mut a, &[0x1c, 0x9c]);
        finish(&mut a);
        assert_eq!(a.model().evaluations(), evaluations + 1);
        assert!(a.model().current());
        assert_eq!(a.model().answer().unwrap().value.raw(), 5 * SCALE);
        a.stop_clean().unwrap();
        assert_eq!(h.borrow().closed.len(), 4);
    }
}
#[test]
fn actual_typed_service_chain_computes_from_real_scan_bytes_and_commits_only_current_frames() {
    for scale in [1, 2] {
        let h = Host::new();
        let mut a = app(&h, scale);
        finish(&mut a);
        assert_eq!(a.evidence().frames, 1);
        assert_eq!(a.evidence().tiles, geometry().tiles());
        assert_eq!(
            h.borrow().surface.completed_frame(),
            Some(a.model().generation())
        );
        keys(
            &h,
            &mut a,
            &[0x03, 0x83, 0x2a, 0x0d, 0x8d, 0xaa, 0x04, 0x84, 0x1c, 0x9c],
        );
        assert_eq!(a.model().expression(), "2+3");
        assert_eq!(a.model().answer().unwrap().value.raw(), 5 * SCALE);
        assert!(!a.evidence().ready);
        finish(&mut a);
        let host = h.borrow();
        assert_eq!(host.framebuffer[0], 0);
        assert_ne!(host.framebuffer[(48 * 800 + 16) as usize], 0);
        assert_eq!(host.engine.stats().block_objects, 0);
        assert_eq!(host.engine.stats().entropy_objects, 0);
        assert_eq!(host.engine.stats().network_objects, 0);
        assert!(host.engine.check_invariants());
        drop(host);
        a.stop_clean().unwrap();
        assert_eq!(h.borrow().closed.len(), 4);
    }
}
#[test]
fn horizon_grid_taps_evaluate_recover_and_clear_through_real_input() {
    for scale in [1, 2] {
        let h = Host::new();
        let mut a = app(&h, scale);
        finish(&mut a);
        let g = geometry().assigned;
        let layout = nieuw_os_calculator::render::Layout::new(a.viewport());
        // Use the physical centres of the four columns, independent of button IDs.
        let tap = |column: u32, row: u32, a: &mut App<Port, Port>| {
            let x = layout.x + (2 * column + 1) * layout.width / 8;
            let y = layout.grid_y
                + row * (layout.button_height + layout.gap)
                + layout.button_height / 2;
            for buttons in [0, 1, 0] {
                h.borrow_mut()
                    .mouse(g.x + x * scale, g.y + y * scale, buttons);
                finish(a);
            }
        };
        for (column, row) in [(0, 1), (3, 1), (0, 4), (2, 4)] {
            // 7 ÷ 0 =
            tap(column, row, &mut a);
        }
        assert_eq!(a.model().expression(), "7/0");
        assert!(matches!(a.model().notice(), Notice::Arithmetic(_)));
        for (column, row) in [(3, 0), (1, 3), (2, 4)] {
            // Del 2 =
            tap(column, row, &mut a);
        }
        assert_eq!(a.model().expression(), "7/2");
        assert_eq!(a.model().answer().unwrap().value.raw(), 3_500_000_000);
        tap(0, 0, &mut a);
        assert_eq!(a.model().expression(), "");
        assert!(a.model().answer().is_none());
        assert!(h.borrow().engine.check_invariants());
    }
}

#[test]
fn actual_outside_mouse_cancel_and_focus_generation_cannot_activate_a_captured_button() {
    let h = Host::new();
    let mut a = app(&h, 1);
    finish(&mut a);
    let layout = nieuw_os_calculator::render::Layout::new(a.viewport());
    let button = layout.button(0);
    let (x, y) = (
        16 + button.x + button.width / 2,
        48 + button.y + button.height / 2,
    );
    h.borrow_mut().mouse(x, y, 0);
    a.step().unwrap();
    h.borrow_mut().mouse(x, y, 1);
    a.step().unwrap();
    h.borrow_mut().mouse(0, 0, 1);
    for _ in 0..10 {
        a.step().unwrap();
    }
    h.borrow_mut().mouse(x, y, 0);
    for _ in 0..10 {
        a.step().unwrap();
    }
    assert_eq!(a.model().expression(), "");
    h.borrow_mut().mouse(x, y, 1);
    for _ in 0..10 {
        a.step().unwrap();
    }
    h.borrow_mut().actor(false, Operation::Focus, 0, 0);
    a.step().unwrap();
    assert!(!a.model().active());
    h.borrow_mut().actor(false, Operation::Focus, 101, 0);
    h.borrow_mut().mouse(x, y, 0);
    for _ in 0..10 {
        a.step().unwrap();
    }
    assert_eq!(a.model().expression(), "");
    // The old button release was correctly suppressed by the input service's
    // focus cancellation. A new genuine modifier offer establishes local
    // focus without editing or activating a calculator control.
    keys(&h, &mut a, &[0x2a, 0xaa]);
    assert!(a.model().active());
    h.borrow_mut().mouse(x, y, 1);
    h.borrow_mut().mouse(x, y, 0);
    for _ in 0..10 {
        a.step().unwrap();
    }
    assert_eq!(a.model().expression(), "7");
}
#[test]
fn lost_or_failed_real_surface_reply_never_certifies_rendered_state() {
    for failed in [false, true] {
        let h = Host::new();
        let mut a = app(&h, 1);
        if failed {
            h.borrow_mut().fail_blit = true;
        } else {
            h.borrow_mut().drop_blit = true;
        }
        assert!(matches!(a.step(), Err(Error::Surface(_))));
        assert!(!a.can_idle());
        assert!(!a.evidence().ready);
        assert_eq!(a.evidence().frames, 0);
        assert_eq!(a.evidence().tiles, 0);
        a.stop_clean().unwrap();
        assert_eq!(h.borrow().closed.len(), 4);
    }
}
#[test]
fn input_failure_is_visible_but_cannot_be_a_fake_ready_and_stop_attempts_every_owner() {
    let h = Host::new();
    let mut a = app(&h, 1);
    h.borrow_mut().drop_input = true;
    assert!(matches!(a.step(), Err(Error::Input(_))));
    assert!(!a.can_idle());
    assert_eq!(
        a.model().notice(),
        nieuw_os_calculator::model::Notice::InputLost
    );
    assert!(!a.evidence().ready);
    h.borrow_mut().fail_close = true;
    a.stop_clean().unwrap();
    assert_eq!(h.borrow().closed.len(), 4);
    let h = Host::new();
    let mut a = app(&h, 1);
    h.borrow_mut().fail_close = true;
    assert!(matches!(a.stop_clean(), Err(Error::Cleanup(_))));
    assert_eq!(h.borrow().closed.len(), 4);
}
#[test]
fn escape_cancel_preserves_input_until_explicit_adapter_stop() {
    let h = Host::new();
    let mut a = app(&h, 1);
    keys(&h, &mut a, &[0x03, 0x83]);
    assert_eq!(a.model().expression(), "2");
    keys(&h, &mut a, &[0x01, 0x81]);
    assert_eq!(a.model().expression(), "");
    assert!(h.borrow().closed.is_empty());
    let accepted = a.evidence().input_acks;
    keys(&h, &mut a, &[0x04, 0x84]);
    assert_eq!(a.model().expression(), "3");
    assert_eq!(a.evidence().input_acks, accepted + 2);
    let pairs = h.borrow().pairs;
    a.stop_clean().unwrap();
    assert_closed_pairs(&h.borrow(), pairs);
    assert_eq!(h.borrow().closed.len(), 4);
    assert!(!a.can_idle());
    assert!(h.borrow().engine.check_invariants());
}
#[test]
fn bootstrap_rejects_aliases_hidden_document_metadata_and_unbound_principals() {
    let mut words = [0u64; 128];
    for (i, at) in [88, 96, 544, 552, 576, 584].into_iter().enumerate() {
        words[at / 8] = (1 << 32) | (i as u64 + 1);
    }
    for (i, at) in [176, 184, 560, 592].into_iter().enumerate() {
        words[at / 8] = 100 + i as u64;
    }
    for at in [568, 600, 608, 616] {
        words[at / 8] = 1;
    }
    assert!(Bootstrap::read(|at| words[at as usize / 8]).is_some());
    for (at, value) in [
        (552, words[544 / 8]),
        (592, words[184 / 8]),
        (568, 0),
        (608, 0),
        (616, 3),
        (80, 99),
        (168, 22),
    ] {
        let mut wrong = words;
        wrong[at / 8] = value;
        assert!(
            Bootstrap::read(|at| wrong[at as usize / 8]).is_none(),
            "{at}"
        );
    }
}

#[test]
fn startup_stop_closes_only_the_four_untransferred_service_leaves_even_on_failure() {
    let host = Host::new();
    let mut h = host.borrow_mut();
    let registry_root = h.engine.create_endpoint(INIT).unwrap();
    let registry = h
        .engine
        .bootstrap_delegate(INIT, registry_root, APP, SEND)
        .unwrap();
    let control_root = h.engine.create_endpoint(APP).unwrap();
    let control = h.engine.derive(APP, control_root, RECV).unwrap();
    h.engine.close(APP, control_root).unwrap();
    let [input, surface] = h.pairs;
    let config = Bootstrap {
        registry: send(registry),
        control: recv(control),
        surface_send: send(surface.send),
        surface_receive: recv(surface.receive),
        input_send: send(input.send),
        input_receive: recv(input.receive),
        self_pid: APP,
        init_pid: INIT,
        compositor_pid: COMP,
        policy_pid: POLICY,
        surface_epoch: SE,
        input_epoch: IE,
        input_client: 101,
        scale: 1,
    };
    let mut attempted = vec![];
    let result = config.close_unstarted(|handle| {
        attempted.push(handle.raw());
        h.engine.close(APP, handle.raw()).unwrap();
        if attempted.len() == 1 {
            Err(RuntimeError::InvalidReturn)
        } else {
            Ok(())
        }
    });
    assert_eq!(result, Err(RuntimeError::InvalidReturn));
    assert_eq!(
        attempted,
        [input.send, input.receive, surface.send, surface.receive]
    );
    assert!(h.engine.check_endpoint(APP, registry, SEND).is_ok());
    assert!(h.engine.check_endpoint(APP, control, RECV).is_ok());
    assert!(h.engine.check_invariants());
}

#[test]
fn idle_requires_current_frame_and_empty_batch_and_rechecks_late_input() {
    let h = Host::new();
    let mut a = app(&h, 1);
    assert!(!a.can_idle());
    a.step().unwrap();
    assert!(!a.evidence().ready);
    assert!(!a.can_idle());
    finish(&mut a);
    assert!(a.can_idle());

    let acks = a.evidence().input_acks;
    for byte in [0x2a, 0xaa, 0x36, 0xb6] {
        h.borrow_mut().key(byte);
    }
    a.step().unwrap();
    assert_eq!(a.evidence().input_acks - acks, 4);
    assert!(!a.can_idle());
    finish(&mut a);
    assert!(a.can_idle());

    let endpoint = {
        let mut host = h.borrow_mut();
        let root = host.engine.create_endpoint(APP).unwrap();
        let control = host.engine.derive(APP, root, RECV).unwrap();
        host.engine.close(APP, root).unwrap();
        recv(control)
    };
    let poll = nieuw_os_calculator::idle::Poll::new(40, endpoint).unwrap();
    let keys = a.evidence().keys;
    h.borrow_mut().key(0x03);
    assert_eq!(poll.deadline(), 41);
    a.step().unwrap();
    assert_eq!(a.evidence().keys, keys + 1);
    assert_eq!(a.model().expression(), "2");
    assert!(!a.can_idle());
    finish(&mut a);
    assert!(a.can_idle());
    a.stop_clean().unwrap();
    assert!(!a.can_idle());
    h.borrow_mut()
        .engine
        .close(APP, endpoint.handle().raw())
        .unwrap();
}

#[test]
fn history_requires_a_complete_click_and_reuses_the_answer_without_recalculating() {
    use nieuw_os_calculator::render::{Layout, Rect};
    for scale in [1, 2] {
        let h = Host::new();
        let mut a = app(&h, scale);
        finish(&mut a);
        // 8 / 2, Enter.
        keys(
            &h,
            &mut a,
            &[0x09, 0x89, 0x35, 0xb5, 0x03, 0x83, 0x1c, 0x9c],
        );
        finish(&mut a);
        let layout = Layout::new(a.viewport());
        let click = |a: &mut App<Port, Port>, r: Rect, buttons: &[u8]| {
            let x = geometry().assigned.x + (r.x + r.width / 2) * scale;
            let y = geometry().assigned.y + (r.y + r.height / 2) * scale;
            for &button in buttons {
                h.borrow_mut().mouse(x, y, button);
                finish(a);
            }
        };
        click(&mut a, layout.history, &[0, 1, 0]);
        assert_eq!(a.model().history_focus(), Some(0));
        let result = layout.history_action(a.model(), 0);
        let clear = layout.history_action(a.model(), 1);
        click(&mut a, result, &[0, 1]);
        click(&mut a, clear, &[1, 0]);
        assert_eq!(a.model().recent_count(), 1);
        assert_eq!(a.model().expression(), "8/2");
        click(&mut a, result, &[0, 1, 0]);
        assert_eq!(a.model().history_focus(), None);
        assert_eq!(a.model().expression(), "4");
        assert_eq!(a.model().evaluations(), 1);
        assert!(h.borrow().engine.check_invariants());
    }
}

#[test]
fn the_stacked_memory_button_accepts_presses_and_repaints() {
    use nieuw_os_calculator::{
        model::Model,
        render::{Layout, Viewport},
    };
    for percent in [100, 125, 150, 200] {
        let view = Viewport::with_text(320 * percent / 100, 184 * percent / 100, 1, percent as u16)
            .unwrap();
        assert_eq!(u32::from(view.text_scale().percent()), percent);
        let layout = Layout::new(view);
        let memory = layout.memory_button();
        let (x, y) = (memory.x + memory.width / 2, memory.y + memory.height / 2);
        let mut model = Model::new();
        model.focus_gained();
        assert!(model.presented(model.generation()));
        let target = layout.bar_hit(x, y);
        model.pointer(target, true, false);
        assert!(model.paint_damage(view).intersects(
            x * view.text_scale(),
            y * view.text_scale(),
            1,
            1
        ));
        assert!(layout.history.contains(x, y));
        model.pointer(target, false, true);
        assert!(model.memory_open());
    }
}

#[test]
fn short_windows_keep_the_result_clear_of_the_keys_and_notice() {
    use nieuw_os_calculator::render::{Layout, Viewport};
    for display in [1, 2] {
        for percent in [100, 125, 150, 200] {
            for height in [183, 184, 239, 240, 268, 360] {
                let pixels = |n: u32| (n * display * percent).div_ceil(100);
                let Some(view) =
                    Viewport::with_text(pixels(320), pixels(height), display, percent as u16)
                else {
                    continue;
                };
                let layout = Layout::new(view);
                let result = layout.result_bounds(view.text_scale());
                let status = layout.status_bounds(view.text_scale());
                assert!(result.y + result.height <= status.y);
                for index in 0..20 {
                    let key = layout.button(index);
                    assert!(result.y + result.height <= key.y);
                    assert!(
                        !status.contains(key.x, key.y),
                        "{display} {percent} {height} {status:?} {key:?}"
                    );
                    assert_eq!(layout.hit(key.x, key.y), Some(index));
                }
            }
        }
    }
}

// The standalone input service has no PeekLook. Supply one window event per
// step while exercising the normal input client, acknowledgement and SUR1.
fn window_input(
    h: &Rc<RefCell<Host>>,
    next: Rc<RefCell<Option<(input::Event, u16)>>>,
    focus: Option<Rc<Cell<bool>>>,
) -> Input<impl Transport> {
    use input::Event;
    struct LookPort {
        next: Rc<RefCell<Option<(Event, u16)>>>,
        request: Option<Request>,
        seq: u64,
        focus: Option<Rc<Cell<bool>>>,
        epoch: u64,
    }
    impl Transport for LookPort {
        fn send(&mut self, _: SendEndpoint, message: &Outgoing) -> Result<(), RuntimeError> {
            let m = Message::decode(message.as_bytes()).unwrap();
            let request = Request::decode_window(&m.data[..m.len as usize], self.epoch).unwrap();
            if request.operation == Operation::Wait {
                let shown = self.focus.as_ref().unwrap().get();
                assert_eq!(request.arg0, u64::from(shown));
                return Ok(());
            }
            self.request = Some(request);
            Ok(())
        }
        fn receive(&mut self, _: ReceiveEndpoint) -> Result<Received, RuntimeError> {
            let request = self.request.take().unwrap();
            let offer = self.next.borrow();
            let peek = if self.focus.is_some() {
                Operation::PeekLookFocus
            } else {
                Operation::PeekLook
            };
            let mut payload = match (request.operation, *offer) {
                (op, Some((event, _))) if op == peek => {
                    iw::response(request, 101, Some((self.seq, 1, event)))
                }
                (op, None) if op == peek => {
                    let mut empty = iw::response(request, 101, None);
                    if let Some(focus) = &self.focus {
                        empty[40] = u8::from(focus.get());
                    }
                    empty
                }
                (Operation::Ack, Some(_)) => {
                    assert_eq!(request.arg0, self.seq);
                    drop(offer);
                    self.next.take();
                    self.seq += 1;
                    iw::response(request, 101, None)
                }
                _ => panic!(),
            };
            if let Some((Event::Appearance { .. }, percent)) = *self.next.borrow() {
                payload[iw::Look::AT].copy_from_slice(
                    &iw::Look {
                        text_percent: percent,
                        ..Default::default()
                    }
                    .encode(),
                );
            }
            let mut m = Message::new();
            m.sender_pid = POLICY;
            m.tag = iw::TAG;
            m.len = iw::SIZE as u32;
            m.data[..iw::SIZE].copy_from_slice(&payload);
            Received::from_bytes(m.encode(), m.len as u64)
        }
        fn close(&mut self, _: Handle) -> Result<(), RuntimeError> {
            Ok(())
        }
        fn yield_now(&mut self) -> Result<(), RuntimeError> {
            Ok(())
        }
    }
    let epoch = h.borrow().input_epoch;
    let reports_focus = focus.is_some();
    let p = h.borrow().pairs[0];
    let input = Input::new(
        LookPort {
            next,
            focus,
            epoch,
            request: None,
            seq: 1,
        },
        Binding {
            epoch,
            service_pid: POLICY,
            client_id: 101,
            width: 800,
            height: 600,
            send: send(p.send),
            receive: recv(p.receive),
        },
        8,
    )
    .unwrap();
    if reports_focus {
        input.with_window_look_focus()
    } else {
        input.with_window_look()
    }
}

#[test]
fn only_a_window_compositor_is_asked_to_wake_the_calculator() {
    let h = Host::new();
    assert_eq!(app(&h, 1).wake_me(), None);

    let h = Host::new();
    let focus = Rc::new(Cell::new(true));
    let input = window_input(&h, Rc::new(RefCell::new(None)), Some(focus.clone()));
    let receive = input.binding().receive;
    let mut a = app_with_input(&h, 1, input);
    finish(&mut a);
    assert!(a.can_idle());
    assert_eq!(a.wake_me(), Some(receive));
    // It asks for input as before, and names the focus that it shows now.
    focus.set(false);
    finish(&mut a);
    assert!(a.can_idle());
    assert_eq!(a.wake_me(), Some(receive));
}

#[test]
fn stationary_pointer_tracks_the_scaled_field_only_while_owned() {
    use input::Event;
    let h = Host::new();
    h.borrow_mut().surface.enable_cursor();
    let next = Rc::new(RefCell::new(None));
    let input = window_input(&h, next.clone(), None);
    let mut a = app_with_input(&h, 1, input);
    a.enable_cursor().unwrap();
    let mut step = |event, percent| {
        next.replace(Some((event, percent)));
        a.step().unwrap();
        assert!(next.borrow().is_none());
    };
    let mouse = |x| Event::Mouse {
        input: ui_core::MouseEvent {
            dx: 0,
            dy: 0,
            buttons: ui_core::MouseButtons::checked(0).unwrap(),
            changed: ui_core::MouseButtons::checked(0).unwrap(),
            x_overflow: false,
            y_overflow: false,
        },
        x: geometry().assigned.x + x,
        y: geometry().assigned.y + 30,
    };
    let scale = Event::Appearance {
        high_contrast: false,
    };
    step(mouse(380), 100);
    step(scale, 200);
    assert_eq!(h.borrow().cursors, [1]);
    step(mouse(100), 200);
    step(scale, 100);
    assert_eq!(h.borrow().cursors, [1, 0]);
    step(scale, 200);
    assert_eq!(h.borrow().cursors, [1, 0, 1]);
    step(Event::PointerLeave, 200);
    step(scale, 100);
    step(scale, 200);
    assert_eq!(h.borrow().cursors, [1, 0, 1, 0]);
}

#[test]
fn finish_presents_a_frame_larger_than_the_default_window() {
    let mut g = geometry();
    g.width = 960;
    g.assigned.width = 928;
    let h = Host::with_geometry(g);
    let mut a = app(&h, 1);
    finish(&mut a);
    assert_eq!(a.surface_counts().committed_tiles, g.tiles());
}

fn wide_calculator() -> (Rc<RefCell<Host>>, App<Port, Port>) {
    let mut g = geometry();
    g.width = 960;
    g.assigned.width = 928;
    g.assigned.height = 384;
    let h = Host::with_geometry(g);
    let a = app(&h, 1);
    (h, a)
}

fn wide_click(
    h: &Rc<RefCell<Host>>,
    a: &mut App<Port, Port>,
    r: nieuw_os_calculator::render::Rect,
) {
    let g = h.borrow().geometry;
    for buttons in [0, 1, 0] {
        h.borrow_mut().mouse(
            g.assigned.x + r.x + r.width / 2,
            g.assigned.y + r.y + r.height / 2,
            buttons,
        );
        finish(a);
    }
}

#[test]
fn wide_panel_only_the_digit_transferring_focus_can_repeat() {
    for opener in [0x23, 0x32] {
        let (h, mut a) = wide_calculator();
        keys(&h, &mut a, &[0x02, opener, opener | 0x80]); // Hold 1, then H or M.
        assert_eq!(a.model().history_focus(), Some(0));
        keys(&h, &mut a, &[0x03, 0x03, 0x02, 0x83, 0x82]);
        assert_eq!(a.model().history_focus(), None);
        assert_eq!(a.model().expression(), "122");
    }
}

#[test]
fn wide_panel_clicking_the_focused_opener_hides_its_actions() {
    use nieuw_os_calculator::render::Layout;
    for opener in [0x23, 0x32] {
        let (h, mut a) = wide_calculator();
        keys(&h, &mut a, &[0x02, 0x82, 0x0d, 0x8d, opener, opener | 0x80]);
        finish(&mut a);
        assert_eq!(a.model().history_focus(), Some(0));
        let layout = Layout::new(a.viewport());
        let memory = opener == 0x32;
        let button = if memory {
            layout.memory_button()
        } else {
            layout.history_button()
        };
        let action = layout.history_action(a.model(), usize::from(!memory));
        wide_click(&h, &mut a, button);
        assert_eq!(a.model().history_focus(), None);
        // A visible but unfocused panel still handles Clear or Store here.
        wide_click(&h, &mut a, action);
        assert!(!a.model().clearing_history());
        assert_eq!(a.model().memory_count(), 0);
    }
}

#[test]
fn wide_panel_shares_input_with_the_keypad_but_confirmation_is_modal() {
    use nieuw_os_calculator::render::{Layout, Rect};
    let (h, mut a) = wide_calculator();
    let layout = Layout::new(a.viewport());
    let click = |a: &mut App<Port, Port>, r: Rect| wide_click(&h, a, r);
    keys(&h, &mut a, &[0x02, 0x82, 0x0d, 0x8d, 0x23, 0xa3]); // 1 = H
    finish(&mut a);
    assert_eq!(a.model().history_focus(), Some(0));
    let margins = [0, layout.expression.x + layout.expression.width + 1, 927];
    let blank = |x| Rect {
        x,
        y: 120,
        width: 1,
        height: 1,
    };
    for x in margins {
        click(&mut a, blank(x));
        assert_eq!(a.model().history_focus(), Some(0), "margin {x}");
    }
    let clear = layout.history_action(a.model(), 1);
    click(&mut a, layout.expression);
    assert_eq!(a.model().history_focus(), None);
    for x in margins {
        click(&mut a, blank(x));
        assert_eq!(a.model().history_focus(), None, "margin {x}");
    }
    click(&mut a, clear);
    assert!(a.model().clearing_history());
    keys(&h, &mut a, &[0x03, 0x83]);
    click(&mut a, layout.button(17));
    assert_eq!(a.model().recent_count(), 1);
    assert_eq!(a.model().expression(), "1");
    assert!(a.model().clearing_history());
    keys(&h, &mut a, &[0x01, 0x81, 0x32, 0xb2]); // Esc M
    let store = layout.history_action(a.model(), 0);
    click(&mut a, store);
    assert_eq!(a.model().memory_count(), 1);
    keys(&h, &mut a, &[0x03, 0x83]);
    assert_eq!(a.model().expression(), "21");
    click(&mut a, layout.button(17));
    assert_eq!(a.model().recent_count(), 2);
    let value = layout.history_action(a.model(), 0);
    click(&mut a, value);
    assert_eq!(a.model().expression(), "211");
}

#[test]
fn settings_returns_visual_focus_without_a_key_or_repeated_frame() {
    use input::{CancelReason, Event};
    use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};
    let h = Host::new();
    let next = Rc::new(RefCell::new(None));
    let focus = Rc::new(Cell::new(true));
    let bind = || window_input(&h, next.clone(), Some(focus.clone()));
    let mut a = app_with_input(&h, 1, bind());
    let press = |key, left_shift| {
        Event::Key(KeyboardEvent {
            key,
            action: KeyAction::Press,
            modifiers: KeyboardModifiers {
                left_shift,
                ..Default::default()
            },
        })
    };
    for event in [
        press(PhysicalKey::Digit1, false),
        press(PhysicalKey::Digit2, false),
        press(PhysicalKey::Left, true),
    ] {
        next.replace(Some((event, 100)));
        finish(&mut a);
    }
    assert_eq!(a.model().clipboard_selection(), "2");
    focus.set(false);
    finish(&mut a);
    assert!(!a.model().active());
    focus.set(true);
    finish(&mut a);
    assert!(a.model().active());
    assert_eq!(a.model().selection(), 1..2);
    assert_eq!(
        a.model().clipboard_selection(),
        "",
        "visual focus alone cannot authorize a copy"
    );
    for _ in 0..2 {
        next.replace(Some((press(PhysicalKey::Tab, true), 100)));
        finish(&mut a);
    }
    assert_eq!(a.model().focus(), 21); // History
    assert_eq!(a.model().selection(), 1..2);
    let highlighted = h.borrow().framebuffer.clone();
    focus.set(false);
    next.replace(Some((Event::Cancel(CancelReason::FocusLost), 100)));
    finish(&mut a);
    assert!(!a.model().active());
    assert!(h.borrow().framebuffer != highlighted);
    let hidden = a.evidence();
    finish(&mut a);
    assert_eq!(a.evidence(), hidden);
    focus.set(true);
    finish(&mut a);
    assert!(a.model().active());
    assert_eq!(a.model().focus(), 21);
    assert_eq!(a.model().selection(), 1..2);
    assert_eq!(a.model().expression(), "12");
    assert_eq!(a.evidence().input_acks, hidden.input_acks);
    assert_eq!(a.evidence().keys, hidden.keys);
    assert!(h.borrow().framebuffer == highlighted);
    let restored = a.evidence();
    finish(&mut a);
    assert_eq!(a.evidence(), restored);

    assert!(a.release_presentation());
    h.borrow_mut().resize(480, 400);
    let (surface, geometry) = replacement_surface(&h);
    a.rebind_presentation(bind(), surface, geometry).unwrap();
    focus.set(false);
    finish(&mut a);
    assert!(!a.model().active());
    focus.set(true);
    finish(&mut a);
    assert!(a.model().active());
    assert_eq!(a.model().focus(), 21);
    assert_eq!(a.model().selection(), 1..2);
    assert_eq!(a.evidence().input_acks, hidden.input_acks);
}

#[test]
fn cancel_dismisses_pending_clear_before_tab_with_or_without_a_focus_poll() {
    use input::{CancelReason, Event};
    use ui_core::{KeyAction, KeyboardEvent, PhysicalKey::*};
    for poll_first in [false, true] {
        let h = Host::new();
        let next = Rc::new(RefCell::new(None));
        let focus = Rc::new(Cell::new(true));
        let input = window_input(&h, next.clone(), Some(focus.clone()));
        let mut a = app_with_input(&h, 1, input);
        let press = |key| {
            Event::Key(KeyboardEvent {
                key,
                action: KeyAction::Press,
                modifiers: Default::default(),
            })
        };
        // Open History, choose Clear, then move from Close to the destructive row.
        for key in [Digit1, Equal, H, Tab, Enter, Tab] {
            next.replace(Some((press(key), 100)));
            finish(&mut a);
        }
        assert!(a.model().clearing_history());
        assert_eq!(a.model().history_focus(), Some(0));
        focus.set(false);
        next.replace(Some((Event::Cancel(CancelReason::FocusLost), 100)));
        finish(&mut a);
        assert!(!a.model().clearing_history());
        assert_eq!(a.model().history_focus(), None);
        assert!(!a.model().active());
        let lost = a.evidence();
        focus.set(true);
        if poll_first {
            finish(&mut a);
            assert!(a.model().active());
            assert_eq!(a.evidence().input_acks, lost.input_acks);
        }
        next.replace(Some((press(Tab), 100)));
        finish(&mut a);
        assert!(a.model().active());
        assert_eq!(a.model().focus(), 5);
        assert_eq!(a.model().history_focus(), None);
        assert_eq!(a.model().recent_count(), 1);
        assert_eq!(a.model().expression(), "1");
        assert_eq!(a.evidence().input_acks, lost.input_acks + 1);
    }
}
