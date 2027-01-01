//! Host contract chain over real capability/input/volume engines. RAM sectors
//! and the recording display counterpart are explicitly NOT native evidence.
use capability_core::{Engine, Message, RECV, SEND};
use nieuw_os_catalog_client::Transport;
use nieuw_os_document_session::{
    volume::{Buffers, VolumeSession},
    EditMode,
};
use nieuw_os_input_client::{clipboard as clip, Binding, Session as Input};
use nieuw_os_input_core::{
    self as input,
    wire::{self as iw, Operation, Request},
};
use nieuw_os_materiaal::{
    controller::{Controller, Screen, Status},
    render::{Frame, Role, SemanticId, SemanticNode, MAX_SEMANTIC_NODES},
    Scale, Viewport,
};
use nieuw_os_materiaal_app::{bootstrap::Bootstrap, App, Error};
use nieuw_os_sdk_runtime::{
    Error as RuntimeError, Handle, Outgoing, ReceiveEndpoint, Received, SendEndpoint,
};
use nieuw_os_surface_protocol::{self as surface, client::Session as Surface, Geometry, Rectangle};
use nieuw_os_window_session::{clipboard::Broker, input::Queue};
use std::{cell::RefCell, rc::Rc};
use volume_core::{
    self as volume,
    client::{Client, Transport as CoreTransport},
    service::Service,
    table::Table,
    Disk, Status as VolumeStatus, SECTOR,
};

const APP: u64 = 1;
const VOL: u64 = 2;
const COMP: u64 = 3;
const SOURCE: u64 = 4;
const POLICY: u64 = 5;
const INIT: u64 = 6;
const DOC_EPOCH: u64 = 17;
const INPUT_EPOCH: u64 = 31;
const SURFACE_EPOCH: u64 = 11;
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
        epoch: SURFACE_EPOCH,
    }
}
#[derive(Clone, Copy)]
struct Pair {
    app_send: u64,
    app_receive: u64,
    ingress: u64,
    reply: u64,
    server: u64,
}
fn pair(e: &mut Engine, server: u64, ingress: Option<u64>) -> Pair {
    let ingress = ingress.unwrap_or_else(|| e.create_endpoint(server).unwrap());
    let app_send = e.bootstrap_delegate(server, ingress, APP, SEND).unwrap();
    let app_receive = e.create_endpoint(APP).unwrap();
    let reply = e
        .bootstrap_delegate(APP, app_receive, server, SEND)
        .unwrap();
    Pair {
        app_send,
        app_receive,
        ingress,
        reply,
        server,
    }
}
struct Ram {
    sectors: Vec<[u8; SECTOR]>,
    fail: bool,
}
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum ClipboardFault {
    #[default]
    None,
    CancelAfterReceive,
    CloseClipboardReceive,
    CloseAckSend,
    CloseAckReplyReceive,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClipboardTrace {
    Request,
    Received,
    FocusCancelled,
    AckAccepted,
    AckSuperseded,
    AckSendClosed,
    ReceiveClosed,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum InputFault {
    #[default]
    None,
    FocusAfterOffer,
    PeerExitAfterOffer,
    LoseAcceptedAckReply,
}
struct WindowInput {
    queue: Queue,
    clipboard: Broker,
}
impl Disk for Ram {
    fn read(&mut self, n: u64, out: &mut [u8; SECTOR]) -> Result<(), VolumeStatus> {
        *out = *self.sectors.get(n as usize).ok_or(VolumeStatus::Invalid)?;
        Ok(())
    }
    fn write(&mut self, n: u64, b: &[u8; SECTOR]) -> Result<(), VolumeStatus> {
        if self.fail {
            return Err(VolumeStatus::Io);
        }
        *self
            .sectors
            .get_mut(n as usize)
            .ok_or(VolumeStatus::Invalid)? = *b;
        Ok(())
    }
    fn flush(&mut self) -> Result<(), VolumeStatus> {
        if self.fail {
            Err(VolumeStatus::Io)
        } else {
            Ok(())
        }
    }
}
#[derive(Debug, PartialEq)]
enum Answer {
    Names(u64, Vec<String>),
    Line(u64, usize, surface::Opened),
}
struct Host {
    engine: Box<Engine>,
    pairs: [Pair; 3],
    input: input::Service,
    surface: surface::Receiver,
    volume: Service,
    disk: Ram,
    roots: [u64; 4],
    source_send: u64,
    control_send: u64,
    source_id: u64,
    control_id: u64,
    requests: Vec<volume::wire::Header>,
    input_requests: usize,
    blits: usize,
    framebuffer: Vec<u32>,
    now: u64,
    drop_blit: bool,
    drop_commit: bool,
    drop_input: bool,
    fail_blit: bool,
    /// The blit of this one tile fails (a per-tile rejection).
    fail_tile: Option<u64>,
    /// Tick clock of a surface transport that blocks on replies (the native
    /// `ipc_wait` path); `None` keeps nonblocking yield polling.
    reply_wait: Option<u64>,
    surface_waits: u64,
    /// Batched tiles the receiver blitted without a reply.
    deferred: u64,
    closed: Vec<u64>,
    clipboard_fault: ClipboardFault,
    clipboard_request: Option<clip::Header>,
    clipboard_trace: Vec<ClipboardTrace>,
    input_acknowledged: u64,
    input_fault: InputFault,
    input_fault_triggered: bool,
    input_fault_sequence: u64,
    input_ack_statuses: Vec<(u64, u64)>,
    window_input: Option<WindowInput>,
    /// What the desktop got.
    answers: Vec<Answer>,
}
impl Host {
    fn new() -> Rc<RefCell<Self>> {
        let mut e = Box::new(Engine::new());
        for pid in 1..=6 {
            e.register(pid).unwrap();
        }
        let roots = core::array::from_fn(|_| e.create_endpoint(POLICY).unwrap());
        let source_send = e
            .bootstrap_delegate(POLICY, roots[0], SOURCE, SEND)
            .unwrap();
        let control_send = e.bootstrap_delegate(POLICY, roots[1], COMP, SEND).unwrap();
        let pairs = [
            pair(&mut e, VOL, None),
            pair(&mut e, POLICY, Some(roots[3])),
            pair(&mut e, COMP, None),
        ];
        let input = input::Service::new(
            input::Configuration {
                epoch: INPUT_EPOCH,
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
                width: 800,
                height: 600,
            },
            &[input::ClientBinding { id: 101, pid: APP }],
        )
        .unwrap();
        let volume_sectors = vec![[0; SECTOR]; volume::VOLUME_SECTORS as usize];
        let mut volume_disk = Ram {
            sectors: volume_sectors,
            fail: false,
        };
        volume::table::write_format_marker(&mut volume_disk).unwrap();
        let host = Rc::new(RefCell::new(Self {
            engine: e,
            pairs,
            input,
            surface: surface::Receiver::new(APP, geometry(), 100).unwrap(),
            volume: Service::new(DOC_EPOCH, Table::EMPTY, false),
            disk: volume_disk,
            roots,
            source_send,
            control_send,
            source_id: 0,
            control_id: 0,
            requests: vec![],
            input_requests: 0,
            blits: 0,
            framebuffer: vec![0; 800 * 600],
            now: 0,
            drop_blit: false,
            drop_commit: false,
            drop_input: false,
            fail_blit: false,
            fail_tile: None,
            reply_wait: None,
            surface_waits: 0,
            deferred: 0,
            closed: vec![],
            clipboard_fault: ClipboardFault::None,
            clipboard_request: None,
            clipboard_trace: vec![],
            input_acknowledged: 0,
            input_fault: InputFault::None,
            input_fault_triggered: false,
            input_fault_sequence: 0,
            input_ack_statuses: vec![],
            window_input: None,
            answers: vec![],
        }));
        {
            let mut h = host.borrow_mut();
            h.actor(true, Operation::Sync, 1, 0);
            h.actor(false, Operation::Focus, 101, 0);
        }
        host
    }
    fn new_window() -> Rc<RefCell<Self>> {
        let host = Self::new();
        let mut queue = Queue::new(APP, 101, INPUT_EPOCH).unwrap();
        queue.cancel(input::CancelReason::Resync).unwrap();
        host.borrow_mut().window_input = Some(WindowInput {
            queue,
            clipboard: Broker::new(),
        });
        host
    }
    fn window_key(&mut self, key: ui_core::KeyboardEvent) {
        let window = self.window_input.as_mut().unwrap();
        // The real compositor clears the old item before forwarding Copy.
        if nieuw_os_window_session::clipboard::copy_gesture(key) {
            window
                .clipboard
                .clear(core::slice::from_ref(&window.queue))
                .unwrap();
        }
        window.queue.push(input::Event::Key(key)).unwrap();
    }
    fn cancel_input(&mut self) {
        if let Some(window) = self.window_input.as_mut() {
            window.queue.cancel(input::CancelReason::FocusLost).unwrap();
            window
                .clipboard
                .revoke(core::slice::from_ref(&window.queue))
                .unwrap();
        } else {
            self.actor(false, Operation::Focus, 0, 0);
        }
    }
    fn actor(&mut self, source: bool, operation: Operation, arg0: u64, arg1: u64) {
        let (index, pid, channel, id) = if source {
            self.source_id += 1;
            (0, SOURCE, self.source_send, self.source_id)
        } else {
            self.control_id += 1;
            (1, COMP, self.control_send, self.control_id)
        };
        let mut m = Message::new();
        m.tag = iw::TAG;
        m.len = iw::SIZE as u32;
        m.data[..iw::SIZE].copy_from_slice(
            &Request {
                operation,
                id,
                epoch: INPUT_EPOCH,
                arg0,
                arg1,
            }
            .encode(),
        );
        self.engine.send(pid, channel, &m).unwrap();
        let actual = self.engine.receive(POLICY, self.roots[index]).unwrap();
        let received = Received::from_bytes(actual.encode(), actual.len as u64).unwrap();
        self.input
            .handle(recv(self.roots[index]), &received)
            .unwrap();
    }
    fn key(&mut self, byte: u8) {
        self.actor(true, Operation::Sample, 1, u64::from(byte));
    }
    fn packet(&mut self, buttons: u8, dx: i16, dy: i16) {
        assert!((-127..=127).contains(&dx) && (-127..=127).contains(&dy));
        let flags = 8 | buttons | if dx < 0 { 0x10 } else { 0 } | if dy < 0 { 0x20 } else { 0 };
        for byte in [flags, dx as u8, dy as u8] {
            self.actor(true, Operation::Sample, 0x21, u64::from(byte));
        }
    }
    fn mouse(&mut self, x: u32, y: u32, buttons: u8) {
        loop {
            let (cx, cy) = self.input.cursor();
            let dx = (x as i64 - cx as i64).clamp(-127, 127) as i16;
            let dy = (cy as i64 - y as i64).clamp(-127, 127) as i16;
            self.packet(buttons, dx, dy);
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
        let payload = &m.data[..m.len as usize];
        let response = match index {
            0 => {
                assert_eq!(m.tag, volume::upload::TAG);
                let body = payload.try_into().unwrap();
                let h = volume::wire::header(body);
                self.requests.push(h);
                let reply = self
                    .volume
                    .handle_for(0, m.sender_pid, body, &mut self.disk);
                if self.drop_commit && h.operation == volume::wire::COMMIT {
                    return;
                }
                Some(reply.to_vec())
            }
            1 => {
                if m.tag == clip::TAG {
                    if let Some(window) = self.window_input.as_mut() {
                        // Production Queue/Broker over the actual capability
                        // engine; no invented CLP success or action grant.
                        let request = clip::Request::decode(payload).unwrap();
                        let operation = request.header.operation;
                        self.clipboard_request = Some(request.header);
                        self.clipboard_trace.push(ClipboardTrace::Request);
                        let pending =
                            window
                                .clipboard
                                .accept(0, 0, m.sender_pid, &window.queue, request);
                        let reply = window.clipboard.reply(&pending, 0, &window.queue);
                        let status = reply.status;
                        let outgoing = reply.outgoing().unwrap();
                        self.engine
                            .send(
                                p.server,
                                p.reply,
                                &Message::decode(outgoing.as_bytes()).unwrap(),
                            )
                            .unwrap();
                        window.clipboard.delivered(operation, status);
                        return;
                    }
                    // A minimal test-only CLP peer on the SAME owned input
                    // pair. This is not the native compositor/broker proof.
                    let request = clip::Request::decode(payload).unwrap();
                    assert_eq!(m.sender_pid, APP);
                    assert_eq!(request.header.operation, clip::Operation::Paste);
                    self.clipboard_request = Some(request.header);
                    self.clipboard_trace.push(ClipboardTrace::Request);
                    let reply = clip::Reply {
                        header: request.header,
                        status: clip::Status::Ok,
                        text: "2+3",
                    }
                    .outgoing()
                    .unwrap();
                    self.engine
                        .send(
                            p.server,
                            p.reply,
                            &Message::decode(reply.as_bytes()).unwrap(),
                        )
                        .unwrap();
                    if self.clipboard_fault == ClipboardFault::CloseClipboardReceive {
                        self.engine.close(APP, p.app_receive).unwrap();
                        self.clipboard_trace.push(ClipboardTrace::ReceiveClosed);
                    }
                    return;
                }
                assert_eq!(m.tag, iw::TAG);
                self.input_requests += 1;
                let prepared = if let Some(window) = self.window_input.as_mut() {
                    window.queue.handle(m.sender_pid, payload).unwrap()
                } else {
                    let received = Received::from_bytes(m.encode(), m.len as u64).unwrap();
                    let reply = match self.input.handle(recv(p.ingress), &received) {
                        Ok(r) => r,
                        Err(e) => self
                            .input
                            .error_reply(recv(p.ingress), &received, e)
                            .unwrap(),
                    };
                    assert!(self.input.reply_is_current(&reply));
                    *reply.payload()
                };
                if u16::from_le_bytes(payload[6..8].try_into().unwrap()) == Operation::Ack as u16 {
                    let status = u64::from_le_bytes(prepared[24..32].try_into().unwrap());
                    let sequence = u64::from_le_bytes(payload[24..32].try_into().unwrap());
                    self.input_ack_statuses.push((sequence, status));
                    if status == 0 {
                        self.input_acknowledged += 1;
                    }
                    if self.clipboard_request.is_some_and(|request| {
                        u64::from_le_bytes(payload[24..32].try_into().unwrap()) == request.sequence
                    }) {
                        self.clipboard_trace.push(if status == 0 {
                            ClipboardTrace::AckAccepted
                        } else {
                            assert_eq!(status, input::Error::StaleAck as u64);
                            ClipboardTrace::AckSuperseded
                        });
                    }
                    if self.input_fault == InputFault::LoseAcceptedAckReply {
                        assert_eq!(status, 0, "the service really handled this ACK");
                        self.input_fault = InputFault::None;
                        self.input_fault_triggered = true;
                        return; // Real ACK consumed; no reply reaches the app.
                    }
                }
                if self.drop_input {
                    return;
                }
                Some(prepared.to_vec())
            }
            2 => 'surface: {
                assert_eq!(m.tag, surface::TAG);
                self.now += 1;
                let action = match self.surface.accept(m.sender_pid, self.now, payload) {
                    Ok(action) => action,
                    // Only an injected tile failure may retire the receiver
                    // while the rest of a batch is still on its way.
                    Err(error) if self.fail_tile.is_some() => {
                        break 'surface self
                            .surface
                            .reject(m.sender_pid, payload, error)
                            .map(|reply| reply.bytes().to_vec());
                    }
                    Err(error) => panic!("surface refused a message: {error:?}"),
                };
                match action {
                    surface::Action::Staged => None,
                    surface::Action::Documents(list, names, reply) => {
                        let names = names.names().map(String::from).collect();
                        self.answers.push(Answer::Names(list, names));
                        Some(reply.bytes().to_vec())
                    }
                    surface::Action::DocumentOpened(list, line, opened, reply) => {
                        self.answers.push(Answer::Line(list, line, opened));
                        Some(reply.bytes().to_vec())
                    }
                    surface::Action::Info(reply) | surface::Action::Cursor(_, reply) => {
                        Some(reply.bytes().to_vec())
                    }
                    surface::Action::Retain(reply) => {
                        if self.drop_blit {
                            return;
                        }
                        Some(reply.bytes().to_vec())
                    }
                    surface::Action::Commit(token) => {
                        let tile = surface::Header::decode_versioned(payload).unwrap().0.tile;
                        let fail = self.fail_blit || self.fail_tile == Some(tile);
                        let framebuffer = &mut self.framebuffer;
                        let blits = &mut self.blits;
                        // Identical to `commit_with` for version 1; `None` is a
                        // deferred tile of a batch, which gets no reply.
                        let reply = self
                            .surface
                            .commit_batched(token, self.now, |r, b| {
                                if fail {
                                    return Err(());
                                }
                                *blits += 1;
                                for (i, chunk) in b.as_chunks::<4>().0.iter().enumerate() {
                                    let x = r.x + i as u32 % u32::from(r.width);
                                    let y = r.y + i as u32 / u32::from(r.width);
                                    framebuffer[(y * 800 + x) as usize] =
                                        u32::from_le_bytes(*chunk);
                                }
                                Ok(())
                            })
                            .unwrap();
                        let Some(reply) = reply else {
                            self.deferred += 1;
                            return;
                        };
                        if self.drop_blit {
                            return;
                        }
                        Some(reply.bytes().to_vec())
                    }
                }
            }
            _ => unreachable!(),
        };
        if let Some(response) = response {
            let mut reply = Message::new();
            reply.tag = m.tag;
            reply.len = response.len() as u32;
            reply.data[..response.len()].copy_from_slice(&response);
            self.engine.send(p.server, p.reply, &reply).unwrap();
            if index == 1
                && self.clipboard_fault == ClipboardFault::CloseAckReplyReceive
                && self.clipboard_trace.last() == Some(&ClipboardTrace::AckAccepted)
            {
                self.engine.close(APP, p.app_receive).unwrap();
                self.clipboard_trace.push(ClipboardTrace::ReceiveClosed);
            }
        }
    }
    fn contents(&mut self) -> Vec<u8> {
        struct Direct<'a>(&'a mut Service, &'a mut Ram);
        impl CoreTransport for Direct<'_> {
            fn call(
                &mut self,
                b: &[u8; volume::wire::SIZE],
            ) -> Result<[u8; volume::wire::SIZE], VolumeStatus> {
                Ok(self.0.handle(0, b, self.1))
            }
        }
        let mut c = Client::new(Direct(&mut self.volume, &mut self.disk), DOC_EPOCH, 900_000);
        let stat = c.stat(0).unwrap();
        let mut bytes = vec![0; stat.length];
        c.read(0, stat.revision, stat.length, |offset, chunk| {
            bytes[offset..offset + chunk.len()].copy_from_slice(chunk)
        })
        .unwrap();
        bytes
    }
}
struct Port(Rc<RefCell<Host>>, usize);
impl Transport for Port {
    fn send(&mut self, to: SendEndpoint, m: &Outgoing) -> Result<(), RuntimeError> {
        let mut h = self.0.borrow_mut();
        if self.1 == 1 && h.clipboard_fault == ClipboardFault::CloseAckSend {
            let bytes = m.as_bytes();
            if u64::from_le_bytes(bytes[8..16].try_into().unwrap()) == iw::TAG
                && u16::from_le_bytes(bytes[70..72].try_into().unwrap()) == Operation::Ack as u16
                && h.clipboard_request.is_some_and(|request| {
                    u64::from_le_bytes(bytes[88..96].try_into().unwrap()) == request.sequence
                })
            {
                h.engine.close(APP, to.handle().raw()).unwrap();
                h.clipboard_trace.push(ClipboardTrace::AckSendClosed);
            }
        }
        h.engine
            .send(
                APP,
                to.handle().raw(),
                &Message::decode(m.as_bytes()).unwrap(),
            )
            .map_err(|e| RuntimeError::Kernel(e.code() as i16))?;
        h.pump(self.1);
        Ok(())
    }
    fn receive(&mut self, from: ReceiveEndpoint) -> Result<Received, RuntimeError> {
        let mut h = self.0.borrow_mut();
        let m = h
            .engine
            .receive(APP, from.handle().raw())
            .map_err(|e| RuntimeError::Kernel(e.code() as i16))?;
        if self.1 == 1
            && m.tag == iw::TAG
            && u16::from_le_bytes(m.data[6..8].try_into().unwrap())
                == (Operation::Peek as u16 | iw::REPLY)
            && matches!(m.data[40], 1 | 2)
            && h.input_fault != InputFault::None
        {
            h.input_fault_sequence = u64::from_le_bytes(m.data[48..56].try_into().unwrap());
            match h.input_fault {
                InputFault::FocusAfterOffer => {
                    h.input_fault = InputFault::None;
                    h.input_fault_triggered = true;
                    h.cancel_input();
                }
                InputFault::PeerExitAfterOffer => {
                    h.input_fault = InputFault::None;
                    h.input_fault_triggered = true;
                    h.engine.exit(POLICY).unwrap();
                }
                _ => {}
            }
        }
        if self.1 == 1 && m.tag == clip::TAG {
            h.clipboard_trace.push(ClipboardTrace::Received);
            if h.clipboard_fault == ClipboardFault::CancelAfterReceive {
                // Real compositor-authorized Focus(0) clears the input
                // service's outstanding offer before the app publishes ACK.
                h.cancel_input();
                h.clipboard_trace.push(ClipboardTrace::FocusCancelled);
            }
        }
        Received::from_bytes(m.encode(), m.len as u64)
    }
    fn close(&mut self, handle: Handle) -> Result<(), RuntimeError> {
        let mut h = self.0.borrow_mut();
        h.closed.push(handle.raw());
        h.engine
            .close(APP, handle.raw())
            .map_err(|e| RuntimeError::Kernel(e.code() as i16))
    }
    fn yield_now(&mut self) -> Result<(), RuntimeError> {
        Ok(())
    }
    fn reply_deadline(&mut self, ticks: u64) -> Result<Option<u64>, RuntimeError> {
        let h = self.0.borrow();
        Ok(h.reply_wait.filter(|_| self.1 == 2).map(|now| now + ticks))
    }
    fn wait_receive(&mut self, _: ReceiveEndpoint, at: u64) -> Result<bool, RuntimeError> {
        // Only a reply arrival could wake the waiter early; none is pending.
        let mut h = self.0.borrow_mut();
        h.surface_waits += 1;
        h.reply_wait = h.reply_wait.map(|now| now.max(at));
        Ok(false)
    }
}
fn configured_app<'a>(
    h: &Rc<RefCell<Host>>,
    buffers: Buffers<'a>,
    scale: Scale,
    mode: EditMode,
) -> App<'a, Port, Port, Port> {
    configured_app_with(h, buffers, scale, mode, None)
}
fn configured_app_with<'a>(
    h: &Rc<RefCell<Host>>,
    buffers: Buffers<'a>,
    scale: Scale,
    mode: EditMode,
    cache: Option<&'a mut [u64]>,
) -> App<'a, Port, Port, Port> {
    let pairs = h.borrow().pairs;
    let p = pairs[0];
    let volume = VolumeSession::new(
        Port(h.clone(), 0),
        DOC_EPOCH,
        VOL,
        0,
        send(p.app_send),
        recv(p.app_receive),
        4,
    )
    .unwrap();
    let mut controller = Controller::new(
        volume,
        mode,
        buffers,
        Viewport::new(768, 536, scale, SURFACE_EPOCH).unwrap(),
        INPUT_EPOCH,
    )
    .unwrap();
    controller.refresh().unwrap();
    let p = pairs[1];
    let input = Input::new(
        Port(h.clone(), 1),
        Binding {
            epoch: INPUT_EPOCH,
            service_pid: POLICY,
            client_id: 101,
            width: 800,
            height: 600,
            send: send(p.app_send),
            receive: recv(p.app_receive),
        },
        4,
    )
    .unwrap();
    let p = pairs[2];
    let mut surface = Surface::new(
        Port(h.clone(), 2),
        COMP,
        SURFACE_EPOCH,
        send(p.app_send),
        recv(p.app_receive),
        4,
    )
    .unwrap();
    let g = surface.geometry().unwrap();
    match cache {
        Some(cache) => App::with_damage_cache(controller, input, surface, g, cache).unwrap(),
        None => App::new(controller, input, surface, g).unwrap(),
    }
}
fn app<'a>(h: &Rc<RefCell<Host>>, buffers: Buffers<'a>) -> App<'a, Port, Port, Port> {
    configured_app(h, buffers, Scale::Percent100, EditMode::ReadWrite)
}
fn keys(h: &Rc<RefCell<Host>>, a: &mut App<'_, Port, Port, Port>, bytes: &[u8]) {
    for &b in bytes {
        h.borrow_mut().key(b);
        a.step().unwrap();
    }
}
fn new_text(h: &Rc<RefCell<Host>>, a: &mut App<'_, Port, Port, Port>) {
    keys(h, a, &[0x1c, 0x9c, 0x23, 0xa3, 0x17, 0x97]);
    assert_eq!(a.controller().view().contents, Some("hi"));
}
fn finish_paint(a: &mut App<'_, Port, Port, Port>) {
    for _ in 0..geometry().tiles() + 1 {
        if !a.controller().view().dirty {
            return;
        }
        a.step().unwrap();
    }
    panic!("never completed current frame")
}

fn assert_semantic_node(
    app: &App<'_, Port, Port, Port>,
    role: Role,
    label: &str,
    value: Option<&str>,
    focused: bool,
    enabled: bool,
    read_only: bool,
) {
    let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
    let count = app.semantics(&mut nodes).unwrap();
    let node = nodes[..count]
        .iter()
        .find(|node| node.role == role && node.label == label)
        .unwrap();
    assert_eq!(node.value, value);
    assert_eq!(node.focused, focused);
    assert_eq!(node.enabled, enabled);
    assert_eq!(node.read_only, read_only);
}

fn undersized_semantics_buffer_is_atomic(app: &App<'_, Port, Port, Port>) {
    // The renderer needs exactly the visited node count, not the maximum.
    let mut full = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
    let count = app.semantics(&mut full).unwrap();
    let mut storage = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
    let nodes = &mut storage[..count - 1];
    assert_eq!(
        app.semantics(nodes),
        Err(Error::Accessibility(
            nieuw_os_materiaal::render::Error::Buffer
        ))
    );
    assert!(nodes.iter().all(|node| node.label.is_empty()));
}

fn complete_chain() {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 65536], [0; 65536], [0; 65536]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    assert_semantic_node(&a, Role::Heading, "Files", None, false, true, false);
    assert_semantic_node(&a, Role::Button, "New document", None, true, true, false);
    undersized_semantics_buffer_is_atomic(&a);
    finish_paint(&mut a);
    assert!(a.evidence().ready);
    assert_eq!(a.evidence().frames, 1);
    assert_eq!(a.evidence().tiles, geometry().tiles());
    assert_eq!(
        h.borrow().surface.completed_frame(),
        Some(a.controller().view().generation)
    );
    {
        let r = geometry().assigned;
        let host = h.borrow();
        let fb = &host.framebuffer;
        assert!(fb[(r.y * 800 + r.x) as usize] != 0);
        assert_eq!(fb[0], 0);
    }
    new_text(&h, &mut a);
    assert_semantic_node(
        &a,
        Role::TextEditor,
        "Document",
        Some("hi"),
        true,
        true,
        false,
    );
    assert_eq!(a.evidence().save_acks, 0);
    assert_eq!(a.stop_clean(), Err(Error::Unsaved));
    keys(&h, &mut a, &[0x1d, 0x1f, 0x9f, 0x9d]);
    for _ in 0..3 {
        a.step().unwrap();
    }
    assert_eq!(a.evidence().save_acks, 1);
    assert_eq!(a.evidence().saved_revision, 1);
    assert_eq!(a.evidence().saved_bytes, 2);
    assert_eq!(
        a.evidence().saved_checksum,
        volume::checksum_update(volume::FNV_OFFSET, b"hi")
    );
    assert_semantic_node(
        &a,
        Role::Status,
        "Saved to this device.",
        None,
        false,
        true,
        false,
    );
    assert_eq!(h.borrow_mut().contents(), b"hi");
    let mut table = Table::EMPTY;
    volume::table::recover(&mut h.borrow_mut().disk, &mut table).unwrap();
    assert_eq!(table.entries[0].revision, 1);
    keys(
        &h,
        &mut a,
        &[0x01, 0x81, 0x0f, 0x8f, 0x0f, 0x8f, 0x1c, 0x9c],
    );
    assert_eq!(a.controller().view().screen, Screen::Editor);
    assert_eq!(a.controller().view().contents, Some("hi"));
    assert_semantic_node(
        &a,
        Role::TextEditor,
        "Document",
        Some("hi"),
        true,
        true,
        false,
    );
    finish_paint(&mut a);
    a.stop_clean().unwrap();
    assert_eq!(h.borrow().closed.len(), 6);
}
fn lost_surface_reply() {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    new_text(&h, &mut a);
    let before = a.evidence();
    h.borrow_mut().drop_blit = true;
    assert!(matches!(a.step(), Err(Error::Surface(_))));
    assert!(a.controller().view().dirty);
    assert_eq!(a.controller().view().contents, Some("hi"));
    assert!(!a.is_visible());
    assert_eq!(a.evidence().tiles, before.tiles);
    assert_eq!(a.evidence().frames, 0);
    assert_eq!(a.evidence().save_acks, 0);
    let blits = h.borrow().blits;
    for _ in 0..5 {
        a.step().unwrap();
    }
    assert_eq!(h.borrow().blits, blits);
}
/// A blocking surface transport whose replies never arrive fails the surface
/// once at the client reply deadline; input closes and the document is kept.
fn silent_surface_reply_deadline() {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    new_text(&h, &mut a);
    let before = a.evidence();
    let pairs = h.borrow().pairs;
    {
        let mut h = h.borrow_mut();
        h.drop_blit = true;
        h.reply_wait = Some(1000);
    }
    assert!(matches!(
        a.step(),
        Err(Error::Surface(surface::client::Error::Interrupted {
            delivery: nieuw_os_catalog_client::Delivery::Enqueued,
            runtime: None,
            ..
        }))
    ));
    {
        let h = h.borrow();
        assert_eq!(h.surface_waits, 1);
        assert_eq!(
            h.reply_wait,
            Some(1000 + surface::client::REPLY_DEADLINE_TICKS)
        );
        assert_graphics_closed(&h, pairs);
    }
    assert!(!a.is_visible());
    assert!(!a.can_idle());
    assert_eq!(a.evidence().errors, before.errors + 1);
    assert_eq!(a.evidence().frames, 0);
    assert_eq!(a.evidence().save_acks, 0);
    assert!(a.controller().view().dirty);
    assert_eq!(a.controller().view().contents, Some("hi"));
    assert!(!a.controller().document().is_closed());
    // The failed surface is not retried: no further waits or blits.
    let blits = h.borrow().blits;
    for _ in 0..5 {
        a.step().unwrap();
    }
    assert_eq!(h.borrow().surface_waits, 1);
    assert_eq!(h.borrow().blits, blits);
    assert_eq!(a.evidence().errors, before.errors + 1);
}
/// B5: a batched session whose surface never answers fails once at the batch
/// deadline, read before the first Begin, with the version-1 outcome above.
fn batched_silent_surface_reply_deadline() {
    let h = Host::new();
    {
        let mut h = h.borrow_mut();
        h.surface = surface::Receiver::new_retained_batched(APP, geometry(), 100).unwrap();
        h.reply_wait = Some(1000);
    }
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    a.enable_batched().unwrap();
    new_text(&h, &mut a);
    let before = a.evidence();
    let pairs = h.borrow().pairs;
    let deferred = h.borrow().deferred;
    h.borrow_mut().drop_blit = true;
    assert!(matches!(
        a.step_interactive(),
        Err(Error::Surface(surface::client::Error::Interrupted {
            delivery: nieuw_os_catalog_client::Delivery::Enqueued,
            runtime: None,
            ..
        }))
    ));
    {
        let h = h.borrow();
        assert!(h.deferred > deferred, "a multi-tile batch was sent");
        assert_eq!(h.surface_waits, 1);
        assert_eq!(
            h.reply_wait,
            Some(1000 + surface::client::REPLY_DEADLINE_TICKS)
        );
        assert_graphics_closed(&h, pairs);
    }
    assert!(!a.is_visible());
    assert!(!a.can_idle());
    assert_eq!(a.evidence().errors, before.errors + 1);
    assert_eq!(a.evidence().frames, 0);
    assert_eq!(a.evidence().save_acks, 0);
    assert!(a.controller().view().dirty);
    assert_eq!(a.controller().view().contents, Some("hi"));
    assert!(!a.controller().document().is_closed());
    let blits = h.borrow().blits;
    for _ in 0..5 {
        a.step_interactive().unwrap();
    }
    assert_eq!(h.borrow().surface_waits, 1);
    assert_eq!(h.borrow().blits, blits);
    assert_eq!(a.evidence().errors, before.errors + 1);
}
/// Types "hia" with `step_interactive` in a retained session and returns the
/// framebuffer, the surface counts and the deferred tiles.
fn interactive_typing(batched: bool, cached: bool) -> (Vec<u32>, [u64; 5], u64) {
    let h = Host::new();
    {
        let mut h = h.borrow_mut();
        h.surface = retained_receiver(batched, geometry());
        h.reply_wait = Some(1000);
    }
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut cache = [0; nieuw_os_materiaal_app::DAMAGE_TILES];
    let mut a = configured_app_with(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
        Scale::Percent100,
        EditMode::ReadWrite,
        cached.then_some(&mut cache[..]),
    );
    a.enable_retained().unwrap();
    if batched {
        a.enable_batched().unwrap();
    }
    finish_interactive_paint(&mut a);
    // New text "hi", painted completely; then "a" has narrow controller damage.
    for keys in [&[0x1c, 0x9c, 0x23, 0xa3, 0x17, 0x97][..], &[0x1e, 0x9e]] {
        for &b in keys {
            h.borrow_mut().key(b);
            a.step_interactive().unwrap();
        }
        finish_interactive_paint(&mut a);
    }
    assert_eq!(a.controller().view().contents, Some("hia"));
    assert_retained_material_pixels(&a, &h.borrow());
    let c = a.surface_counts();
    let h = h.borrow();
    (
        h.framebuffer.clone(),
        [
            c.committed_tiles,
            c.solid_tiles,
            c.retained_runs,
            c.retained_tiles,
            c.completed_frames,
        ],
        h.deferred,
    )
}
/// I2: a batch stops wherever version 1 sends RETAIN, for controller damage
/// (no digest cache) and for digest-proven runs, so both versions paint the
/// same pixels with the same tile work; only the replies are fewer.
fn batched_paint_matches_version_1() {
    for cached in [false, true] {
        let (pixels, counts, deferred) = interactive_typing(false, cached);
        let (batched_pixels, batched_counts, batched_deferred) = interactive_typing(true, cached);
        assert_eq!(deferred, 0);
        assert!(batched_deferred > 0, "multi-tile batches were sent");
        assert!(
            counts[3] > 0,
            "the edit exercised RETAIN (cached: {cached})"
        );
        assert_eq!(batched_counts, counts, "cached: {cached}");
        assert!(
            batched_pixels == pixels,
            "framebuffers differ (cached: {cached})"
        );
    }
}
fn retained_receiver(batched: bool, g: Geometry) -> surface::Receiver {
    if batched {
        surface::Receiver::new_retained_batched(APP, g, 100)
    } else {
        surface::Receiver::new_retained(APP, g, 100)
    }
    .unwrap()
}
/// A first frame whose tile 2 is rejected. Returns the framebuffer after the
/// failure, the confirmed and the deferred tiles, the first four digest-cache
/// entries and, with `rebind`, the framebuffer after rebind and repaint.
fn rejected_middle_tile(batched: bool, rebind: bool) -> (Vec<u32>, u64, u64, Vec<u64>, Vec<u32>) {
    let h = Host::new();
    {
        let mut h = h.borrow_mut();
        h.surface = retained_receiver(batched, geometry());
        h.reply_wait = Some(1000);
        h.fail_tile = Some(2);
    }
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut cache = [u64::MAX; nieuw_os_materiaal_app::DAMAGE_TILES];
    let mut a = configured_app_with(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
        Scale::Percent100,
        EditMode::ReadWrite,
        Some(&mut cache[..]),
    );
    a.enable_retained().unwrap();
    if batched {
        a.enable_batched().unwrap();
    }
    assert!(matches!(
        a.step_interactive(),
        Err(Error::Surface(surface::client::Error::Service { .. }))
    ));
    let failed = h.borrow().framebuffer.clone();
    let (tiles, deferred) = (a.evidence().tiles, h.borrow().deferred);
    let mut repainted = vec![];
    if rebind {
        h.borrow_mut().fail_tile = None;
        // The failed surface session is already closed; only the state matters.
        let _ = a.detach_presentation();
        let r = replace_services(&h, [COMP, SOURCE, POLICY], 7, INPUT_EPOCH + 1, geometry());
        h.borrow_mut().surface = retained_receiver(batched, r.geometry);
        let (input, surface, g) = replacement_channels(&h, r, r.input_epoch);
        a.rebind_presentation(input, surface, g).unwrap();
        finish_interactive_paint(&mut a);
        assert_eq!(
            h.borrow().surface.completed_frame(),
            Some(a.controller().view().generation)
        );
        assert_retained_material_pixels(&a, &h.borrow());
        repainted = h.borrow().framebuffer.clone();
    }
    drop(a);
    (failed, tiles, deferred, cache[..4].to_vec(), repainted)
}
/// A3: the rejected middle tile of a batch confirms no tile of that batch and
/// records none in the digest cache (I4), no later tile is blitted (I3), and
/// after the rebind the frame equals that of a version-1 run.
fn rejected_middle_tile_confirms_none_of_its_batch() {
    let (failed, tiles, deferred, cache, _) = rejected_middle_tile(false, false);
    let (batched_failed, batched_tiles, batched_deferred, batched_cache, _) =
        rejected_middle_tile(true, false);
    // Version 1 confirmed and recorded tiles 0 and 1 one by one: the probe
    // sees cache writes. The batch [0, 1, 2, 3] confirmed none.
    assert_eq!((tiles, deferred), (2, 0));
    assert!(cache[..2].iter().all(|&digest| digest != u64::MAX));
    assert_eq!(cache[2..], [u64::MAX; 2]);
    assert_eq!((batched_tiles, batched_deferred), (0, 2));
    assert_eq!(batched_cache, [u64::MAX; 4]);
    // Tiles 0 and 1 were blitted in both runs, tile 2 failed, tile 3 never ran.
    assert!(
        batched_failed == failed,
        "visible result differs from version 1"
    );
    let g = geometry();
    for tile in [2, 3] {
        let r = g.rectangle(tile).unwrap();
        for row in 0..u32::from(r.height) {
            for col in 0..u32::from(r.width) {
                let x = g.assigned.x + r.x + col;
                let y = g.assigned.y + r.y + row;
                assert_eq!(batched_failed[(y * 800 + x) as usize], 0, "tile {tile}");
            }
        }
    }
    let repainted = rejected_middle_tile(false, true).4;
    let batched_repainted = rejected_middle_tile(true, true).4;
    assert!(
        batched_repainted == repainted,
        "repainted frame differs from version 1"
    );
}
fn lost_commit_reply() {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    new_text(&h, &mut a);
    h.borrow_mut().drop_commit = true;
    keys(&h, &mut a, &[0x1d, 0x1f, 0x9f, 0x9d]);
    assert_eq!(a.evidence().save_acks, 0);
    assert!(a.controller().document().is_uncertain());
    assert!(!a.can_idle());
    assert_eq!(a.controller().view().contents, Some("hi"));
    assert_eq!(a.evidence().saved_revision, 0);
    assert_eq!(h.borrow_mut().contents(), b"hi");
    assert!(matches!(a.controller().view().status, Status::Failed(_)));
}
fn input_loss_preserves_draft() {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    new_text(&h, &mut a);
    h.borrow_mut().drop_input = true;
    assert!(matches!(a.step(), Err(Error::Input(_))));
    assert!(a.input_failed());
    assert_eq!(a.controller().view().contents, Some("hi"));
    assert!(a.controller().document().is_dirty());
    finish_paint(&mut a);
    assert!(!a.evidence().ready);
    assert_eq!(a.evidence().save_acks, 0);
}
fn outside_release_no_click() {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    new_text(&h, &mut a);
    let r = Frame::new(a.controller().view()).layout().save;
    let (x, y) = (r.x + 26, r.y + 58);
    h.borrow_mut().mouse(x, y, 1);
    a.step().unwrap();
    h.borrow_mut().mouse(2, 2, 1);
    a.step().unwrap();
    h.borrow_mut().mouse(x, y, 1);
    a.step().unwrap();
    h.borrow_mut().mouse(x, y, 0);
    a.step().unwrap();
    assert!(!h
        .borrow()
        .requests
        .iter()
        .any(|r| r.operation == volume::wire::BEGIN));
    h.borrow_mut().mouse(x, y, 1);
    a.step().unwrap();
    h.borrow_mut().mouse(x, y, 0);
    a.step().unwrap();
    assert_eq!(
        h.borrow()
            .requests
            .iter()
            .filter(|r| r.operation == volume::wire::BEGIN)
            .count(),
        1
    );
}
fn cancelled_save_no_commit() {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    new_text(&h, &mut a);
    // Both S and Enter (focused Cancel) are queued in one bounded batch: BEGIN is
    // followed by the real ABORT before save_step can send its first chunk.
    for b in [0x1d, 0x1f, 0x9d, 0x1c] {
        h.borrow_mut().key(b);
    }
    a.step().unwrap();
    keys(&h, &mut a, &[0x9f, 0x9c]);
    assert_eq!(a.evidence().save_acks, 0);
    assert!(a.controller().document().is_dirty());
    assert!(!a.controller().document().is_saving());
    assert!(h
        .borrow()
        .requests
        .iter()
        .any(|r| r.operation == volume::wire::ABORT));
    assert!(!h
        .borrow()
        .requests
        .iter()
        .any(|r| r.operation == volume::wire::COMMIT));
}
macro_rules! scenario {
    ($name:ident,$f:ident) => {
        #[test]
        fn $name() {
            std::thread::Builder::new()
                .stack_size(16 * 1024 * 1024)
                .spawn($f)
                .unwrap()
                .join()
                .unwrap();
        }
    };
}

fn contrast_shortcut_chain() {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 65536], [0; 65536], [0; 65536]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    new_text(&h, &mut a);
    finish_paint(&mut a);
    let default = h.borrow().framebuffer.clone();
    let requests = h.borrow().requests.len();
    let caret = a.controller().view().caret;
    let status = a.controller().view().status;
    keys(&h, &mut a, &[0x1d, 0x38, 0x23]);
    assert!(a.controller().view().high_contrast);
    keys(&h, &mut a, &[0x23, 0xa3, 0xb8, 0x9d]);
    assert!(
        a.controller().view().high_contrast,
        "Repeat/release must not toggle"
    );
    finish_paint(&mut a);
    assert_retained_material_pixels(&a, &h.borrow());
    assert_ne!(h.borrow().framebuffer, default);
    assert_eq!(a.controller().view().contents, Some("hi"));
    assert_eq!(a.controller().view().caret, caret);
    assert_eq!(a.controller().view().status, status);
    assert_eq!(
        h.borrow().requests.len(),
        requests,
        "No storage RPC on contrast toggle"
    );
    keys(&h, &mut a, &[0x1d, 0x38, 0x23, 0xa3, 0xb8, 0x9d]);
    assert!(!a.controller().view().high_contrast);
    finish_paint(&mut a);
    assert_eq!(h.borrow().framebuffer, default);
}
scenario!(
    real_input_contrast_shortcut_preserves_work_and_default_pixels,
    contrast_shortcut_chain
);

fn assert_retained_material_pixels(a: &App<'_, Port, Port, Port>, h: &Host) {
    let frame = Frame::for_files(a.controller().view());
    let geometry = geometry();
    let mut pixels = [0; 256];
    for tile in 0..geometry.tiles() {
        let r = geometry.rectangle(tile).unwrap();
        let drawn = frame.render_tile(r.x, r.y, &mut pixels).unwrap();
        for row in 0..drawn.height {
            for col in 0..drawn.width {
                let actual =
                    ((geometry.assigned.y + r.y + row) * 800 + geometry.assigned.x + r.x + col)
                        as usize;
                assert_eq!(
                    h.framebuffer[actual],
                    pixels[(row * drawn.width + col) as usize],
                    "retained Material differs at tile {tile}, ({col},{row})"
                );
            }
        }
    }
    for (at, pixel) in h.framebuffer.iter().enumerate() {
        let (x, y) = (at as u32 % 800, at as u32 / 800);
        let r = geometry.assigned;
        if x < r.x || y < r.y || x >= r.x + u32::from(r.width) || y >= r.y + u32::from(r.height) {
            assert_eq!(
                *pixel, 0,
                "Material changed a pixel outside its assigned surface"
            );
        }
    }
}

fn retained_material_edit_and_superseded_partial_are_exact() {
    for scale in [Scale::Percent100, Scale::Percent200] {
        let h = Host::new();
        h.borrow_mut().surface = surface::Receiver::new_retained(APP, geometry(), 100).unwrap();
        let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
        let mut a = configured_app(
            &h,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
            scale,
            EditMode::ReadWrite,
        );
        a.enable_retained().unwrap();
        finish_paint(&mut a);
        assert_eq!(a.surface_counts().committed_tiles, geometry().tiles());
        assert_eq!(a.surface_counts().retained_tiles, 0);
        new_text(&h, &mut a);
        finish_paint(&mut a);
        assert_retained_material_pixels(&a, &h.borrow());

        let before = a.surface_counts();
        keys(&h, &mut a, &[0x1e, 0x9e]); // Append "a" to already-dirty text.
        finish_paint(&mut a);
        assert_eq!(a.controller().view().contents, Some("hia"));
        let after = a.surface_counts();
        assert!(after.retained_tiles > before.retained_tiles);
        // Count actual successful sends. The reference is the old mandatory
        // full-grid Begin/Chunk/Commit workload, not a VM speed measurement.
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
            "typing must remove at least 90% of the old full-frame SUR sends"
        );
        assert_retained_material_pixels(&a, &h.borrow());

        let frames = a.evidence().frames;
        let committed = a.surface_counts().committed_tiles;
        h.borrow_mut().key(0x30); // "b", then paint only until its first real tile.
        for _ in 0..geometry().tiles() {
            a.step().unwrap();
            if a.surface_counts().committed_tiles > committed {
                break;
            }
        }
        assert!(a.surface_counts().committed_tiles > committed);
        assert_eq!(
            a.evidence().frames,
            frames,
            "test must interrupt a partial frame"
        );
        keys(&h, &mut a, &[0xb0, 0x2e, 0xae]); // Supersede with "c".
        finish_paint(&mut a);
        assert_eq!(a.controller().view().contents, Some("hiabc"));
        assert_eq!(
            h.borrow().surface.completed_frame(),
            Some(a.controller().view().generation)
        );
        assert_retained_material_pixels(&a, &h.borrow());
        assert!(h.borrow().engine.check_invariants());
    }
}

fn lost_retained_reply_never_presents_or_drops_material_draft() {
    let h = Host::new();
    h.borrow_mut().surface = surface::Receiver::new_retained(APP, geometry(), 100).unwrap();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    a.enable_retained().unwrap();
    finish_paint(&mut a);
    new_text(&h, &mut a);
    finish_paint(&mut a);
    let frames = a.evidence().frames;
    let blits = h.borrow().blits;
    h.borrow_mut().drop_blit = true;
    h.borrow_mut().key(0x1e);
    assert!(matches!(a.step(), Err(Error::Surface(_))));
    assert_eq!(
        h.borrow().blits,
        blits,
        "the lost reply must be Retain, not a blit"
    );
    assert_eq!(a.controller().view().contents, Some("hia"));
    assert_eq!(a.evidence().frames, frames);
    assert!(!a.evidence().ready);
    assert!(!a.can_idle());
    assert!(h.borrow().engine.check_invariants());
}

fn clean_focus_loss_retains_presented_pixels() {
    let h = Host::new_window();
    h.borrow_mut().surface = surface::Receiver::new_retained(APP, geometry(), 100).unwrap();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut cache = [0; nieuw_os_materiaal_app::DAMAGE_TILES];
    let mut a = configured_app_with(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
        Scale::Percent100,
        EditMode::ReadWrite,
        Some(&mut cache),
    );
    a.enable_retained().unwrap();
    finish_paint(&mut a);
    assert_eq!(a.surface_counts().committed_tiles, geometry().tiles());
    let before = a.surface_counts();
    let generation = a.controller().view().generation;
    h.borrow_mut().cancel_input();
    a.step().unwrap();
    finish_paint(&mut a);
    let after = a.surface_counts();
    assert_eq!(after.committed_tiles, before.committed_tiles);
    assert_eq!(
        after.retained_tiles - before.retained_tiles,
        geometry().tiles()
    );
    assert_eq!(a.controller().presented_generation(), Some(generation + 1));
    assert_eq!(h.borrow().surface.completed_frame(), Some(generation + 1));
    assert_retained_material_pixels(&a, &h.borrow());
    assert!(h.borrow().engine.check_invariants());
}
scenario!(
    clean_focus_loss_keeps_complete_retained_coverage,
    clean_focus_loss_retains_presented_pixels
);

fn retained_with_digest_cache_accounts_for_every_tile() {
    let h = Host::new();
    h.borrow_mut().surface = surface::Receiver::new_retained(APP, geometry(), 100).unwrap();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut cache = [0; nieuw_os_materiaal_app::DAMAGE_TILES];
    let mut a = configured_app_with(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
        Scale::Percent100,
        EditMode::ReadWrite,
        Some(&mut cache),
    );
    a.enable_retained().unwrap();
    finish_paint(&mut a);
    assert_eq!(a.surface_counts().committed_tiles, geometry().tiles());
    new_text(&h, &mut a);
    finish_paint(&mut a);
    let before = a.surface_counts();
    keys(&h, &mut a, &[0x1e, 0x9e]);
    finish_paint(&mut a);
    let after = a.surface_counts();
    assert!(after.retained_tiles > before.retained_tiles);
    assert_eq!(
        after.committed_tiles - before.committed_tiles + after.retained_tiles
            - before.retained_tiles,
        geometry().tiles(),
        "explicit retained frames must not also omit tiles via sparse digests"
    );
    assert_eq!(
        h.borrow().surface.completed_frame(),
        Some(a.controller().view().generation)
    );
    assert_retained_material_pixels(&a, &h.borrow());
    assert!(h.borrow().engine.check_invariants());
}

scenario!(
    retained_material_exact_pixels_work_reduction_and_partial_supersede,
    retained_material_edit_and_superseded_partial_are_exact
);
scenario!(
    retained_material_lost_reply_preserves_draft_and_blocks_ready,
    lost_retained_reply_never_presents_or_drops_material_draft
);
scenario!(
    retained_material_with_digest_cache_has_complete_coverage,
    retained_with_digest_cache_accounts_for_every_tile
);

scenario!(
    real_protocol_chain_edit_save_reopen_and_separate_surface,
    complete_chain
);
scenario!(
    lost_surface_ack_does_not_present_or_drop_draft,
    lost_surface_reply
);
scenario!(
    silent_blocking_surface_fails_at_the_reply_deadline_and_keeps_the_draft,
    silent_surface_reply_deadline
);
scenario!(
    batched_silent_surface_fails_at_the_batch_deadline_and_keeps_the_draft,
    batched_silent_surface_reply_deadline
);
scenario!(
    batched_paint_equals_version_1_pixels_and_tile_work,
    batched_paint_matches_version_1
);
scenario!(
    batched_rejected_middle_tile_confirms_none_and_repaints_after_rebind,
    rejected_middle_tile_confirms_none_of_its_batch
);
scenario!(lost_document_commit_never_claims_saved, lost_commit_reply);
scenario!(
    input_channel_failure_retains_unsaved_draft,
    input_loss_preserves_draft
);
scenario!(
    global_outside_release_and_held_reentry_never_click,
    outside_release_no_click
);
scenario!(
    cancel_uses_real_abort_and_never_commits,
    cancelled_save_no_commit
);

fn negative_blit() {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    h.borrow_mut().fail_blit = true;
    assert!(matches!(a.step(), Err(Error::Surface(_))));
    assert_eq!(h.borrow().blits, 0);
    assert_eq!(a.evidence().tiles, 0);
    assert!(!a.evidence().ready);
    assert!(a.controller().view().dirty);
}
/// The commit can wait a minute for a slow disk, and nothing is drawn meanwhile.
fn commit_waits_for_the_picture() {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    new_text(&h, &mut a);
    a.controller_mut().save().unwrap();
    let mut shown = None;
    for _ in 0..geometry().tiles() {
        a.step_interactive().unwrap();
        if a.evidence().save_acks != 0 {
            break;
        }
        assert!(matches!(
            a.controller().view().status,
            nieuw_os_materiaal::controller::Status::Saving { .. }
        ));
        shown = (!a.controller().view().dirty).then(|| h.borrow().surface.completed_frame());
    }
    assert_eq!(a.evidence().save_acks, 1);
    assert!(
        shown.flatten().is_some(),
        "a whole picture before the commit"
    );

    // A picture that changes all the time does not hold the save up.
    a.controller_mut().insert("a").unwrap();
    a.controller_mut().save().unwrap();
    for turn in 0..2 * geometry().tiles() + 4 {
        if a.evidence().save_acks == 2 {
            break;
        }
        a.controller_mut()
            .system_theme(turn % 2 == 0, false)
            .unwrap();
        a.step_interactive().unwrap();
    }
    assert_eq!(a.evidence().save_acks, 2);
}
fn change_midframe() {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    for _ in 0..13 {
        a.step().unwrap();
    }
    let old = a.controller().view().generation;
    new_text(&h, &mut a);
    assert!(a.controller().view().generation > old);
    assert_eq!(a.evidence().frames, 0);
    assert!(a.controller().view().dirty);
    finish_paint(&mut a);
    assert_eq!(a.evidence().frames, 1);
    assert_eq!(
        h.borrow().surface.completed_frame(),
        Some(a.controller().view().generation)
    );
    assert!(a.evidence().tiles > geometry().tiles());
}
fn damage_cache_sends_only_changed_tiles() {
    // Same input on a full-repaint app and a damage-cache app: the shown
    // framebuffers must be identical while the cache sends far fewer tiles.
    let mut screens = Vec::new();
    let mut later_tiles = Vec::new();
    for cached in [false, true] {
        let h = Host::new();
        let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
        let mut cache = [0; nieuw_os_materiaal_app::DAMAGE_TILES];
        let buffers = Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        };
        let mut a = configured_app_with(
            &h,
            buffers,
            Scale::Percent100,
            EditMode::ReadWrite,
            cached.then_some(&mut cache[..]),
        );
        let paint = |a: &mut App<'_, Port, Port, Port>| {
            // The cache may need several bounded scan steps per sent tile.
            for _ in 0..geometry().tiles() * 2 {
                if !a.controller().view().dirty {
                    return;
                }
                a.step().unwrap();
            }
            panic!("never completed current frame")
        };
        let initial = std::time::Instant::now();
        paint(&mut a);
        let initial_micros = initial.elapsed().as_micros();
        assert_eq!(a.evidence().tiles, geometry().tiles());
        new_text(&h, &mut a);
        paint(&mut a);
        let editor = a.evidence().tiles;
        // One more typed character on the painted editor screen.
        let update = std::time::Instant::now();
        keys(&h, &mut a, &[0x17, 0x97]);
        assert_eq!(a.controller().view().contents, Some("hii"));
        paint(&mut a);
        assert!(a.evidence().ready);
        assert_eq!(
            h.borrow().surface.completed_frame(),
            Some(a.controller().view().generation)
        );
        let update_micros = update.elapsed().as_micros();
        let sent = a.evidence().tiles - editor;
        eprintln!("HOST_TILE_SAMPLE cached={cached} assigned=768x536 scale=100 initial_us={initial_micros} update_us={update_micros} update_tiles={sent}");
        later_tiles.push(sent);
        screens.push(h.borrow().framebuffer.clone());
    }
    assert_eq!(screens[0], screens[1]);
    assert!(later_tiles[1] > 0);
    assert!(later_tiles[1] * 10 < later_tiles[0], "{later_tiles:?}");
}
fn undersized_damage_cache_keeps_full_repaints() {
    // The same input sequence with no cache at all is the dense reference: an
    // undersized cache must send exactly the same tiles and pixels, so no
    // extra tile from an abandoned partial frame can mask a skipped tile.
    let mut runs = Vec::new();
    for undersized in [false, true] {
        let h = Host::new();
        let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
        let mut cache = [0; 3];
        let mut a = configured_app_with(
            &h,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
            Scale::Percent100,
            EditMode::ReadWrite,
            undersized.then_some(&mut cache[..]),
        );
        finish_paint(&mut a);
        let first = a.evidence().tiles;
        assert_eq!(first, geometry().tiles());
        new_text(&h, &mut a);
        finish_paint(&mut a);
        assert_eq!(a.evidence().frames, 2);
        assert!(a.evidence().tiles - first >= geometry().tiles());
        let tiles = a.evidence().tiles;
        drop(a);
        assert_eq!(cache, [0; 3]);
        runs.push((tiles, h.borrow().framebuffer.clone()));
    }
    assert_eq!(runs[0], runs[1]);
}
fn input_loss_after_ready() {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    finish_paint(&mut a);
    assert!(a.evidence().ready);
    h.borrow_mut().drop_input = true;
    assert!(a.step().is_err());
    assert!(!a.evidence().ready);
    assert_eq!(a.evidence().frames, 1);
}
fn surface_loss_after_ready() {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    finish_paint(&mut a);
    new_text(&h, &mut a);
    h.borrow_mut().fail_blit = true;
    assert!(a.step().is_err());
    assert!(!a.evidence().ready);
    assert!(!a.is_visible());
    assert_eq!(a.evidence().frames, 1);
}
fn scale200() {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = configured_app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
        Scale::Percent200,
        EditMode::ReadWrite,
    );
    let new = Frame::new(a.controller().view())
        .layout()
        .new
        .physical(Scale::Percent200);
    let (x, y) = (16 + new.x + 8, 48 + new.y + 8);
    h.borrow_mut().mouse(x, y, 0);
    a.step().unwrap();
    h.borrow_mut().mouse(x, y, 1);
    a.step().unwrap();
    h.borrow_mut().mouse(x, y, 0);
    a.step().unwrap();
    assert_eq!(a.controller().view().screen, Screen::Editor);
    keys(&h, &mut a, &[0x23, 0xa3]);
    assert_eq!(a.controller().view().contents, Some("h"));
    finish_paint(&mut a);
    assert!(a.evidence().ready);
}
fn readonly_cannot_create() {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = configured_app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
        Scale::Percent100,
        EditMode::ReadOnly,
    );
    keys(
        &h,
        &mut a,
        &[0x1c, 0x9c, 0x23, 0xa3, 0x1d, 0x1f, 0x9f, 0x9d],
    );
    assert_eq!(a.controller().view().screen, Screen::Material);
    assert!(!h
        .borrow()
        .requests
        .iter()
        .any(|r| r.operation == volume::wire::BEGIN));
    assert_eq!(a.evidence().save_acks, 0);
    a.stop_clean().unwrap();
}
/// NATIVE-MATERIAAL-PROBE recover: Ctrl+S on a read-only reopened document is
/// refused visibly (one error, a new frame, no BEGIN, no COMMIT ACK).
fn readonly_ctrl_s_is_refused_visibly() {
    let w = Host::new();
    {
        let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
        let mut a = app(
            &w,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        new_text(&w, &mut a);
        keys(&w, &mut a, &[0x1d, 0x1f, 0x9f, 0x9d]);
        for _ in 0..3 {
            a.step().unwrap();
        }
        assert_eq!(a.evidence().save_acks, 1);
    }
    let h = Host::new();
    {
        let mut host = h.borrow_mut();
        host.disk.sectors = w.borrow().disk.sectors.clone();
        let mut table = Table::EMPTY;
        volume::table::recover(&mut host.disk, &mut table).unwrap();
        // Writable service on purpose: this pins the client-side ReadOnly
        // refusal (no BEGIN sent); the service-level deny is U03-T3 part 2.
        host.volume = Service::new(DOC_EPOCH, table, false);
    }
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = configured_app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
        Scale::Percent100,
        EditMode::ReadOnly,
    );
    // Read-only Tab order of the probe (tools/run_materiaal_probe.py): three
    // Tabs reach Object(0), Enter opens. Update both if that order changes;
    // the Editor/contents asserts below fail if the route lands elsewhere.
    keys(
        &h,
        &mut a,
        &[0x0f, 0x8f, 0x0f, 0x8f, 0x0f, 0x8f, 0x1c, 0x9c],
    );
    finish_paint(&mut a);
    assert_eq!(a.controller().view().screen, Screen::Editor);
    assert_eq!(a.controller().view().contents, Some("hi"));
    let (frames, requests) = (a.evidence().frames, h.borrow().requests.len());
    assert_eq!(a.evidence().errors, 0);
    keys(&h, &mut a, &[0x1d, 0x1f, 0x9f, 0x9d]);
    finish_paint(&mut a);
    assert_eq!(a.evidence().errors, 1);
    assert!(a.evidence().frames > frames);
    assert_eq!(a.evidence().save_acks, 0);
    assert!(!h.borrow().requests[requests..]
        .iter()
        .any(|r| r.operation == volume::wire::BEGIN));
    assert_semantic_node(
        &a,
        Role::Status,
        "Read-only. Changes are not allowed.",
        None,
        false,
        true,
        false,
    );
    a.stop_clean().unwrap();
}
fn small_buffer_limit() {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 1], [0; 1], [0; 1]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    keys(&h, &mut a, &[0x1c, 0x9c, 0x23, 0xa3, 0x17, 0x97]);
    assert_eq!(a.controller().view().contents, Some("h"));
    assert!(a.evidence().errors > 0);
    assert_eq!(a.evidence().save_acks, 0);
    assert!(a.controller().document().is_dirty());
}
fn focus_loss_suppresses_held_shortcut() {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    new_text(&h, &mut a);
    keys(&h, &mut a, &[0x1d]);
    {
        let mut host = h.borrow_mut();
        host.actor(false, Operation::Focus, 0, 0);
        host.actor(false, Operation::Focus, 101, 0);
        host.key(0x1d);
        host.key(0x1f);
    }
    a.step().unwrap();
    assert!(!h
        .borrow()
        .requests
        .iter()
        .any(|r| r.operation == volume::wire::BEGIN));
    assert_eq!(a.controller().view().contents, Some("his"));
    assert_eq!(a.evidence().save_acks, 0);
    keys(&h, &mut a, &[0x9d, 0x9f]);
}
fn cancel_after_append() {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    new_text(&h, &mut a);
    {
        let mut host = h.borrow_mut();
        for b in [0x1d, 0x1f, 0x9f, 0x9d] {
            host.key(b);
        }
    }
    a.step().unwrap();
    assert!(a.controller().document().is_saving());
    assert!(!a.can_idle());
    h.borrow_mut().key(0x1c);
    a.step().unwrap();
    assert!(!a.controller().document().is_saving());
    assert_eq!(a.evidence().save_acks, 0);
    assert!(h
        .borrow()
        .requests
        .iter()
        .any(|r| r.operation == volume::wire::APPEND));
    assert!(h
        .borrow()
        .requests
        .iter()
        .any(|r| r.operation == volume::wire::ABORT));
    assert!(!h
        .borrow()
        .requests
        .iter()
        .any(|r| r.operation == volume::wire::COMMIT));
}
fn disk_failure_retains_draft() {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    new_text(&h, &mut a);
    h.borrow_mut().disk.fail = true;
    keys(&h, &mut a, &[0x1d, 0x1f, 0x9f, 0x9d]);
    assert_eq!(a.evidence().save_acks, 0);
    assert_eq!(a.controller().view().contents, Some("hi"));
    assert!(a.controller().document().is_dirty());
    assert!(a.evidence().errors > 0);
}
fn stop_after_no_work() {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    a.stop_clean().unwrap();
    a.stop_clean().unwrap();
    let host = h.borrow();
    assert_eq!(host.closed.len(), 6);
    assert!(host
        .requests
        .iter()
        .all(|r| r.operation != volume::wire::COMMIT));
    assert_eq!(a.evidence().save_acks, 0);
}
scenario!(negative_display_completion_never_presents, negative_blit);
scenario!(
    a_save_is_on_the_screen_before_it_waits_for_the_disk,
    commit_waits_for_the_picture
);
scenario!(generation_change_abandons_partial_frame, change_midframe);
scenario!(
    damage_cache_repaints_identical_pixels_with_fewer_tiles,
    damage_cache_sends_only_changed_tiles
);
scenario!(
    undersized_damage_cache_falls_back_to_full_repaints,
    undersized_damage_cache_keeps_full_repaints
);
scenario!(
    input_failure_revokes_current_ready_flag,
    input_loss_after_ready
);
scenario!(
    surface_failure_revokes_current_ready_flag,
    surface_loss_after_ready
);
scenario!(
    scale200_uses_actual_assigned_global_pointer_coordinates,
    scale200
);
scenario!(
    readonly_ui_never_publishes_create_or_save,
    readonly_cannot_create
);
scenario!(
    readonly_reopened_ctrl_s_refuses_visibly,
    readonly_ctrl_s_is_refused_visibly
);
scenario!(
    bounded_draft_rejects_large_edit_without_destroying_old_bytes,
    small_buffer_limit
);
scenario!(
    focus_regrant_does_not_reuse_held_control,
    focus_loss_suppresses_held_shortcut
);
scenario!(
    cancel_between_real_append_and_commit_preserves_draft,
    cancel_after_append
);
scenario!(
    storage_io_failure_never_claims_saved,
    disk_failure_retains_draft
);
scenario!(
    clean_stop_closes_each_owner_once_without_commit,
    stop_after_no_work
);

fn startup() -> [u64; 128] {
    let mut w = [0; 128];
    for (at, v) in [
        (32, 17),
        (72, 2),
        (80, 3),
        (88, 4),
        (96, 5),
        (168, 2),
        (176, 1),
        (184, 6),
        (544, 7),
        (552, 8),
        (560, 3),
        (568, 11),
        (576, 9),
        (584, 10),
        (592, 5),
        (600, 31),
        (608, 101),
        (616, 1),
    ] {
        w[at / 8] = if matches!(at, 72 | 80 | 88 | 96 | 544 | 552 | 576 | 584) {
            v | (1 << 32)
        } else {
            v
        };
    }
    w
}
#[test]
fn bootstrap_rejects_aliases_invalid_handles_actors_epochs_and_scale() {
    let base = startup();
    assert!(Bootstrap::read(|at| base[at as usize / 8]).is_some());
    for (at, v) in [
        (72, 3),
        (80, 0),
        (552, 7),
        (584, 8),
        (168, 0),
        (176, 2),
        (560, 6),
        (592, 3),
        (32, 0),
        (568, 0),
        (600, 0),
        (608, 0),
        (616, 0),
        (616, 3),
        (112, 2),
    ] {
        let mut w = base;
        w[at / 8] = if matches!(at, 72 | 552 | 584) {
            v | (1 << 32)
        } else {
            v
        };
        assert!(
            Bootstrap::read(|at| w[at as usize / 8]).is_none(),
            "offset{at} value{v}"
        );
    }
    let mut w = base;
    w[616 / 8] = 2;
    w[112 / 8] = 1;
    let b = Bootstrap::read(|at| w[at as usize / 8]).unwrap();
    assert_eq!(b.scale, Scale::Percent200);
    assert!(b.read_only && b.projects.is_none());
}

#[test]
fn the_channel_to_the_project_service_is_complete_or_absent() {
    const RECEIVE: u64 = 21 | (1 << 32);
    const SEND: u64 = 22 | (1 << 32);
    let read = |pid, receive, send| {
        let mut w = startup();
        w[56 / 8] = receive;
        Bootstrap::read(|at| match at {
            1000 => 2,
            1008 => pid,
            1016 => send,
            _ => w[at as usize / 8],
        })
    };
    let p = read(77, RECEIVE, SEND).unwrap().projects.unwrap();
    assert_eq!((p.service.pid(), p.receive.handle().raw()), (77, RECEIVE));
    assert_eq!(p.service.send().unwrap().handle().raw(), SEND);
    // The place without a service: before the first unlock, or during a lock.
    for (pid, send) in [(0, 0), (0, SEND), (77, 0)] {
        let p = read(pid, RECEIVE, send).unwrap().projects.unwrap();
        assert_eq!((p.service.pid(), p.service.send()), (0, None));
    }
    assert!(read(77, 0, SEND).unwrap().projects.is_none(), "no place");
    let w = startup();
    for (pid, receive, send) in [
        (77, 21, SEND),
        (77, SEND, SEND),
        // The volume service, or a handle of another channel.
        (w[168 / 8], RECEIVE, SEND),
        (77, w[72 / 8], SEND),
        (77, RECEIVE, w[80 / 8]),
    ] {
        assert!(read(pid, receive, send).is_none(), "{pid} {receive} {send}");
    }
}

fn independent_ready_requires_current_complete_frame() {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    assert!(a.controller().view().list_loaded);
    assert!(!a.ready_with_list());
    finish_paint(&mut a);
    assert!(a.ready_with_list());
    assert!(a.evidence().ready);
    let old = a.controller().view().generation;
    assert_eq!(a.evidence().presented_generation, old);
    h.borrow_mut().key(0x1c);
    a.step().unwrap();
    assert!(a.controller().view().dirty);
    assert!(a.controller().view().generation > old);
    assert_eq!(a.evidence().frames, 1);
    assert!(!a.ready_with_list());
    assert!(
        !a.evidence().ready,
        "Ready remained true while current generation has only its first tile ACK"
    );
    assert_eq!(a.evidence().presented_generation, old);
    finish_paint(&mut a);
    assert!(a.evidence().ready);
    assert_eq!(a.observation().screen, 2);
    assert!(a.ready_with_list());
    assert_eq!(
        a.evidence().presented_generation,
        a.controller().view().generation
    );
}
scenario!(
    independent_current_ready_is_not_stale_after_edit,
    independent_ready_requires_current_complete_frame
);

fn diagnostic_f12_only_actual_press() {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    assert_eq!(a.evidence().f12_presses, 0);
    keys(&h, &mut a, &[0x57, 0xd7, 0x58, 0x58, 0xd8]);
    assert_eq!(a.evidence().f12_presses, 1);
    keys(&h, &mut a, &[0x58, 0xd8]);
    assert_eq!(a.evidence().f12_presses, 2);
    assert_eq!(a.evidence().save_acks, 0);
    assert_eq!(a.controller().view().screen, Screen::Material);
}
scenario!(
    diagnostic_f12_counts_press_without_repeat_release_or_action,
    diagnostic_f12_only_actual_press
);

fn interactive_batch_reduces_idle_input_requests() {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    a.step().unwrap(); // Acknowledge the real initial focus/cancel offer.
    let requests = h.borrow().input_requests;
    let tiles = a.evidence().tiles;
    a.step().unwrap();
    assert_eq!(h.borrow().input_requests - requests, 1);
    assert_eq!(a.evidence().tiles - tiles, 1, "old step contract changed");

    let requests = h.borrow().input_requests;
    let tiles = a.evidence().tiles;
    a.step_interactive().unwrap();
    assert_eq!(h.borrow().input_requests - requests, 1);
    assert_eq!(a.evidence().tiles - tiles, 4);
    assert_eq!(a.evidence().frames, 0);
    assert!(!a.evidence().ready);
}

fn finish_interactive_paint(a: &mut App<'_, Port, Port, Port>) {
    for _ in 0..geometry().tiles() {
        if !a.controller().view().dirty {
            return;
        }
        a.step_interactive().unwrap();
    }
    panic!("interactive frame never completed");
}

fn interactive_ready_requires_complete_current_generation() {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    finish_interactive_paint(&mut a);
    assert!(a.evidence().ready);
    assert_eq!(a.evidence().frames, 1);
    assert_eq!(a.evidence().tiles, geometry().tiles());
    assert_eq!(h.borrow().blits as u64, geometry().tiles());
    let old = a.evidence().presented_generation;
    let blits = h.borrow().blits;
    a.step_interactive().unwrap();
    assert_eq!(h.borrow().blits, blits, "clean frames must not repaint");

    h.borrow_mut().key(0x1c);
    let tiles = a.evidence().tiles;
    a.step_interactive().unwrap();
    assert!(a.controller().view().generation > old);
    assert_eq!(a.evidence().tiles - tiles, 4);
    assert!(!a.evidence().ready);
    assert_eq!(a.evidence().frames, 1);
    assert_eq!(a.evidence().presented_generation, old);
    finish_interactive_paint(&mut a);
    assert!(a.evidence().ready);
    assert_eq!(a.evidence().frames, 2);
    assert_eq!(
        a.evidence().presented_generation,
        a.controller().view().generation
    );
    assert_eq!(
        h.borrow().surface.completed_frame(),
        Some(a.evidence().presented_generation)
    );
}

fn interactive_missing_ack_stops_the_batch() {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    new_text(&h, &mut a);
    let tiles = a.evidence().tiles;
    let blits = h.borrow().blits;
    h.borrow_mut().drop_blit = true;
    assert!(matches!(a.step_interactive(), Err(Error::Surface(_))));
    assert_eq!(
        h.borrow().blits - blits,
        1,
        "batch continued after lost ACK"
    );
    assert_eq!(a.evidence().tiles, tiles);
    assert_eq!(a.evidence().frames, 0);
    assert!(!a.evidence().ready);
    assert!(a.controller().view().dirty);
    assert_eq!(a.controller().view().contents, Some("hi"));
    let blits = h.borrow().blits;
    a.step_interactive().unwrap();
    assert_eq!(h.borrow().blits, blits);
}

fn interactive_input_batch_remains_four_offers() {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    a.step().unwrap();
    for scan in [0x1e, 0x9e, 0x30, 0xb0, 0x2e, 0xae] {
        h.borrow_mut().key(scan);
    }
    let before = a.evidence();
    let requests = h.borrow().input_requests;
    a.step_interactive().unwrap();
    assert_eq!(a.evidence().keys - before.keys, 4);
    assert_eq!(a.evidence().input_acks - before.input_acks, 4);
    assert_eq!(h.borrow().input_requests - requests, 8);
    assert_eq!(a.evidence().tiles - before.tiles, 4);
    let before = a.evidence();
    a.step_interactive().unwrap();
    assert_eq!(a.evidence().keys - before.keys, 2);
    assert_eq!(a.evidence().input_acks - before.input_acks, 2);
}

fn interactive_input_failure_preserves_draft_and_renders_bounded_feedback() {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    new_text(&h, &mut a);
    h.borrow_mut().drop_input = true;
    let before = a.evidence();
    assert!(matches!(a.step_interactive(), Err(Error::Input(_))));
    assert!(a.input_failed());
    assert!(!a.evidence().ready);
    assert_eq!(a.evidence().tiles - before.tiles, 4);
    assert_eq!(a.evidence().save_acks, before.save_acks);
    assert_eq!(a.controller().view().contents, Some("hi"));
    assert!(a.controller().document().is_dirty());
}

scenario!(
    interactive_four_tiles_use_one_idle_peek,
    interactive_batch_reduces_idle_input_requests
);
scenario!(
    interactive_batch_never_certifies_partial_generation,
    interactive_ready_requires_complete_current_generation
);
scenario!(
    interactive_lost_tile_ack_ends_batch_and_preserves_draft,
    interactive_missing_ack_stops_the_batch
);
scenario!(
    interactive_input_still_processes_at_most_four_offers,
    interactive_input_batch_remains_four_offers
);
scenario!(
    interactive_input_failure_keeps_draft_and_bounded_paint,
    interactive_input_failure_preserves_draft_and_renders_bounded_feedback
);

// Replacement services use genuinely fresh registered principals and endpoint
// objects. No old session is cloned or granted aliases to its active channels.
#[derive(Clone, Copy)]
struct Replacement {
    pids: [u64; 3], // compositor, source, policy
    input_epoch: u64,
    geometry: Geometry,
}
fn replacement_actor(h: &mut Host, r: Replacement, source: bool, op: Operation, a: u64) {
    let (index, pid, channel, id) = if source {
        h.source_id += 1;
        (0, r.pids[1], h.source_send, h.source_id)
    } else {
        h.control_id += 1;
        (1, r.pids[0], h.control_send, h.control_id)
    };
    let mut m = Message::new();
    m.tag = iw::TAG;
    m.len = iw::SIZE as u32;
    m.data[..iw::SIZE].copy_from_slice(
        &Request {
            operation: op,
            id,
            epoch: r.input_epoch,
            arg0: a,
            arg1: 0,
        }
        .encode(),
    );
    h.engine.send(pid, channel, &m).unwrap();
    let actual = h.engine.receive(r.pids[2], h.roots[index]).unwrap();
    let actual = Received::from_bytes(actual.encode(), actual.len as u64).unwrap();
    h.input.handle(recv(h.roots[index]), &actual).unwrap();
}
fn replace_services(
    h: &Rc<RefCell<Host>>,
    old: [u64; 3],
    next: u64,
    input_epoch: u64,
    mut g: Geometry,
) -> Replacement {
    let mut h = h.borrow_mut();
    for pid in old {
        h.engine.exit(pid).unwrap();
    }
    let pids = [next, next + 1, next + 2];
    for pid in pids {
        h.engine.register(pid).unwrap();
    }
    let roots = core::array::from_fn(|_| h.engine.create_endpoint(pids[2]).unwrap());
    h.source_send = h
        .engine
        .bootstrap_delegate(pids[2], roots[0], pids[1], SEND)
        .unwrap();
    h.control_send = h
        .engine
        .bootstrap_delegate(pids[2], roots[1], pids[0], SEND)
        .unwrap();
    let input_pair = pair(&mut h.engine, pids[2], Some(roots[3]));
    let surface_pair = pair(&mut h.engine, pids[0], None);
    h.pairs[1] = input_pair;
    h.pairs[2] = surface_pair;
    h.roots = roots;
    h.source_id = 0;
    h.control_id = 0;
    h.input = input::Service::new(
        input::Configuration {
            epoch: input_epoch,
            source: input::Actor {
                endpoint: recv(roots[0]),
                pid: pids[1],
            },
            compositor: input::Actor {
                endpoint: recv(roots[1]),
                pid: pids[0],
            },
            supervisor: input::Actor {
                endpoint: recv(roots[2]),
                pid: INIT,
            },
            applications: recv(roots[3]),
            width: 800,
            height: 600,
        },
        &[input::ClientBinding { id: 101, pid: APP }],
    )
    .unwrap();
    g.epoch = SURFACE_EPOCH + next;
    h.surface = surface::Receiver::new(APP, g, 100).unwrap();
    let r = Replacement {
        pids,
        input_epoch,
        geometry: g,
    };
    replacement_actor(&mut h, r, true, Operation::Sync, 1);
    replacement_actor(&mut h, r, false, Operation::Focus, 101);
    assert!(h.engine.check_invariants());
    r
}
fn replacement_channels(
    h: &Rc<RefCell<Host>>,
    r: Replacement,
    epoch: u64,
) -> (Input<Port>, Surface<Port>, Geometry) {
    let pairs = h.borrow().pairs;
    let input = Input::new(
        Port(h.clone(), 1),
        Binding {
            epoch,
            service_pid: r.pids[2],
            client_id: 101,
            width: 800,
            height: 600,
            send: send(pairs[1].app_send),
            receive: recv(pairs[1].app_receive),
        },
        4,
    )
    .unwrap();
    let mut surface = Surface::new(
        Port(h.clone(), 2),
        r.pids[0],
        r.geometry.epoch,
        send(pairs[2].app_send),
        recv(pairs[2].app_receive),
        4,
    )
    .unwrap();
    let geometry = surface.geometry().unwrap();
    (input, surface, geometry)
}
fn assert_graphics_closed(h: &Host, pairs: [Pair; 3]) {
    for p in &pairs[1..] {
        assert!(h.engine.check_endpoint(APP, p.app_send, SEND).is_err());
        assert!(h
            .engine
            .check_endpoint(APP, p.app_receive, capability_core::RECV)
            .is_err());
    }
}
fn stale_wire_epochs_fail_on_new_channels(h: &Rc<RefCell<Host>>, r: Replacement) {
    let mut h = h.borrow_mut();
    let mut m = Message::new();
    m.tag = iw::TAG;
    m.len = iw::SIZE as u32;
    m.data[..iw::SIZE].copy_from_slice(
        &Request {
            operation: Operation::Peek,
            id: 1,
            epoch: INPUT_EPOCH,
            arg0: 0,
            arg1: 0,
        }
        .encode(),
    );
    let p = h.pairs[1];
    h.engine.send(APP, p.app_send, &m).unwrap();
    let actual = h.engine.receive(r.pids[2], p.ingress).unwrap();
    let actual = Received::from_bytes(actual.encode(), actual.len as u64).unwrap();
    assert!(matches!(
        h.input.handle(recv(p.ingress), &actual),
        Err(input::Error::WrongEpoch)
    ));
    let mut m = Message::new();
    m.tag = surface::TAG;
    m.len = surface::HEADER as u32;
    m.data[..surface::HEADER].copy_from_slice(
        &surface::Header {
            operation: surface::Operation::Info,
            request: 1,
            epoch: SURFACE_EPOCH,
            frame: 0,
            tile: 0,
            arg0: 0,
            arg1: 0,
        }
        .encode(),
    );
    let p = h.pairs[2];
    h.engine.send(APP, p.app_send, &m).unwrap();
    let actual = h.engine.receive(r.pids[0], p.ingress).unwrap();
    let now = h.now;
    assert!(matches!(
        h.surface
            .accept(actual.sender_pid, now, &actual.data[..actual.len as usize]),
        Err(surface::Error::Epoch)
    ));
}
fn finish_rebound(a: &mut App<'_, Port, Port, Port>) {
    // A live upload can produce APPEND and COMMIT UI invalidations in the first
    // two steps. Budget those transitions in addition to one entire new frame.
    for _ in 0..geometry().tiles() + 16 {
        a.step().unwrap();
        if a.evidence().ready {
            return;
        }
    }
    panic!("replacement never acknowledged the complete current frame");
}
fn rebind_preserves_document_and_pending_upload() {
    for saving in [false, true] {
        let h = Host::new();
        let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
        let mut a = app(
            &h,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        new_text(&h, &mut a);
        keys(&h, &mut a, &[0x4b, 0xcb]); // nontrivial caret retained across replacement
        finish_rebound(&mut a);
        assert!(a.evidence().ready);
        if saving {
            let generation = a.controller().view().generation;
            a.activate_semantic(nieuw_os_materiaal::render::SemanticId::Save, generation)
                .unwrap();
        }
        assert_eq!(a.controller().document().is_saving(), saving);
        if saving {
            assert!(!a.can_idle());
        }
        let before = a.controller().view();
        let caret = before.caret;
        let anchor = before.anchor;
        let draft = a.controller().document().draft().unwrap();
        let object = draft.object;
        let revision = draft.loaded_revision;
        let name = draft.name.to_vec();
        let old = h.borrow().pairs;
        let requests = h.borrow().requests.len();
        a.detach_presentation().unwrap();
        assert!(!a.can_idle());
        assert!(!a.evidence().ready);
        assert_graphics_closed(&h.borrow(), old);
        let r = replace_services(&h, [COMP, SOURCE, POLICY], 7, INPUT_EPOCH + 1, geometry());
        stale_wire_epochs_fail_on_new_channels(&h, r);
        let (input, surface, g) = replacement_channels(&h, r, r.input_epoch);
        a.rebind_presentation(input, surface, g).unwrap();
        assert!(!a.can_idle());
        let view = a.controller().view();
        let draft = a.controller().document().draft().unwrap();
        assert_eq!(view.contents, Some("hi"));
        assert_eq!((view.caret, view.anchor), (caret, anchor));
        assert_eq!(
            (draft.object, draft.loaded_revision, draft.name),
            (object, revision, name.as_slice())
        );
        assert!(a.controller().document().is_dirty());
        assert_eq!(a.controller().document().is_saving(), saving);
        assert!(!a.controller().document().is_closed());
        assert!(!a.evidence().ready);
        assert_eq!(a.evidence().presented_generation, 0);
        assert_eq!(h.borrow().requests.len(), requests);
        assert_eq!(h.borrow().pairs[0].app_send, old[0].app_send);
        assert_eq!(h.borrow().pairs[0].app_receive, old[0].app_receive);
        a.step().unwrap();
        assert!(!a.evidence().ready);
        if !saving {
            let generation = a.controller().view().generation;
            a.activate_semantic(nieuw_os_materiaal::render::SemanticId::Save, generation)
                .unwrap();
        }
        finish_rebound(&mut a);
        assert!(a.evidence().ready);
        assert_eq!(
            h.borrow().surface.completed_frame(),
            Some(a.controller().view().generation)
        );
        assert_eq!(a.evidence().save_acks, 1);
        assert_eq!(h.borrow_mut().contents(), b"hi");
        let h = h.borrow();
        assert_eq!(
            h.requests
                .iter()
                .filter(|r| r.operation == volume::wire::BEGIN)
                .count(),
            1
        );
        assert_eq!(
            h.requests
                .iter()
                .filter(|r| r.operation == volume::wire::COMMIT)
                .count(),
            1
        );
        assert!(h.engine.check_invariants());
    }
}
scenario!(
    fresh_presentation_preserves_draft_caret_and_active_document_upload,
    rebind_preserves_document_and_pending_upload
);

fn rejected_rebind_closes_only_new_channels_and_preserves_draft() {
    for failure in 0..3 {
        let h = Host::new();
        let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
        let mut a = configured_app(
            &h,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
            Scale::Percent200,
            EditMode::ReadWrite,
        );
        new_text(&h, &mut a);
        let caret = a.controller().view().caret;
        a.detach_presentation().unwrap();
        let mut g = geometry();
        if failure == 2 {
            g.assigned.width = 320;
            g.assigned.height = 240;
        }
        let r = replace_services(&h, [COMP, SOURCE, POLICY], 7, INPUT_EPOCH + 1, g);
        let new = h.borrow().pairs;
        let (input, surface, mut actual) = replacement_channels(
            &h,
            r,
            if failure == 0 {
                INPUT_EPOCH
            } else {
                r.input_epoch
            },
        );
        if failure == 1 {
            actual.epoch = SURFACE_EPOCH;
        }
        assert!(matches!(
            a.rebind_presentation(input, surface, actual),
            Err(Error::Binding)
        ));
        assert_graphics_closed(&h.borrow(), new);
        assert_eq!(a.controller().view().contents, Some("hi"));
        assert_eq!(a.controller().view().caret, caret);
        assert!(a.controller().document().is_dirty());
        assert!(!a.evidence().ready);
        assert!(!a.controller().document().is_closed());
        let r = replace_services(&h, r.pids, 10, INPUT_EPOCH + 2, geometry());
        let (input, surface, g) = replacement_channels(&h, r, r.input_epoch);
        a.rebind_presentation(input, surface, g).unwrap();
        finish_rebound(&mut a);
        assert!(a.evidence().ready);
        assert_eq!(a.controller().view().contents, Some("hi"));
    }
}
scenario!(
    stale_or_small_rebind_closes_new_grants_without_losing_document,
    rejected_rebind_closes_only_new_channels_and_preserves_draft
);

fn lost_final_replacement_ack_never_certifies_preserved_document_impl(cached: bool) {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut cache = [0; nieuw_os_materiaal_app::DAMAGE_TILES];
    let mut a = configured_app_with(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
        Scale::Percent100,
        EditMode::ReadWrite,
        cached.then_some(&mut cache),
    );
    new_text(&h, &mut a);
    finish_paint(&mut a);
    let frames = a.evidence().frames;
    let tiles = a.evidence().tiles;
    a.detach_presentation().unwrap();
    let r = replace_services(&h, [COMP, SOURCE, POLICY], 7, INPUT_EPOCH + 1, geometry());
    let (input, surface, g) = replacement_channels(&h, r, r.input_epoch);
    a.rebind_presentation(input, surface, g).unwrap();
    for _ in 0..geometry().tiles() - 1 {
        a.step().unwrap();
        assert!(!a.evidence().ready);
        assert!(!a.can_idle());
    }
    assert_eq!(a.evidence().tiles - tiles, geometry().tiles() - 1);
    assert_eq!(h.borrow().surface.completed_frame(), None);
    h.borrow_mut().drop_blit = true;
    assert!(matches!(a.step(), Err(Error::Surface(_))));
    // The new Receiver committed every pixel, but the app did not receive the
    // last acknowledgement. A complete framebuffer is not a confirmed frame.
    assert_eq!(
        h.borrow().surface.completed_frame(),
        Some(a.controller().view().generation)
    );
    assert!(!a.evidence().ready);
    assert!(!a.can_idle());
    assert_eq!(a.evidence().presented_generation, 0);
    assert_eq!(a.evidence().frames, frames);
    assert_eq!(a.evidence().tiles - tiles, geometry().tiles() - 1);
    assert_eq!(a.controller().view().contents, Some("hi"));
    assert!(a.controller().document().is_dirty());
    assert_eq!(a.evidence().save_acks, 0);
}
fn lost_final_replacement_ack_never_certifies_preserved_document() {
    for cached in [false, true] {
        lost_final_replacement_ack_never_certifies_preserved_document_impl(cached);
    }
}
scenario!(
    lost_final_replacement_frame_ack_preserves_draft_without_ready,
    lost_final_replacement_ack_never_certifies_preserved_document
);

fn externally_retired_presentation_detaches_without_changing_document_ownership() {
    for input_already_closed in [false, true] {
        let h = Host::new();
        let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
        let mut a = app(
            &h,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        new_text(&h, &mut a);
        finish_paint(&mut a);
        if input_already_closed {
            h.borrow_mut().drop_input = true;
            assert!(matches!(a.step(), Err(Error::Input(_))));
        }
        let old = h.borrow().pairs;
        let requests = h.borrow().requests.len();
        let caret = a.controller().view().caret;
        {
            let mut host = h.borrow_mut();
            for pair in &old[1..] {
                for handle in [pair.app_send, pair.app_receive] {
                    match host.engine.close(APP, handle) {
                        Ok(()) | Err(capability_core::Error::BadHandle) => {}
                        other => panic!("unexpected manifest retirement: {other:?}"),
                    }
                }
            }
        }
        a.detach_presentation().unwrap();
        assert!(!a.evidence().ready);
        assert_eq!(a.controller().view().contents, Some("hi"));
        assert_eq!(a.controller().view().caret, caret);
        assert!(a.controller().document().is_dirty());
        assert!(!a.controller().document().is_closed());
        assert_eq!(a.evidence().save_acks, 0);
        let host = h.borrow();
        assert_eq!(host.requests.len(), requests);
        assert!(host
            .engine
            .check_endpoint(APP, old[0].app_send, SEND)
            .is_ok());
        assert!(host
            .engine
            .check_endpoint(APP, old[0].app_receive, capability_core::RECV)
            .is_ok());
        assert_graphics_closed(&host, old);
        assert!(host.engine.check_invariants());
    }
}
scenario!(
    retired_reply_leaves_preserve_document_and_allow_both_owner_pause,
    externally_retired_presentation_detaches_without_changing_document_ownership
);

fn idle_requires_current_frame_and_empty_input_without_saving_the_draft() {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    assert!(!a.can_idle());
    a.step().unwrap();
    assert!(a.controller().view().dirty);
    assert!(!a.can_idle());
    finish_paint(&mut a);
    assert!(a.can_idle());
    // Only a window compositor can wake the app.
    assert_eq!(a.wake_me(), None);

    // A bounded batch does not prove Empty, even if every offered event was
    // acknowledged. The next regular step must inspect input again.
    let before = a.evidence().input_acks;
    for byte in [0x2a, 0xaa, 0x36, 0xb6] {
        h.borrow_mut().key(byte);
    }
    a.step().unwrap();
    assert_eq!(a.evidence().input_acks - before, 4);
    assert!(!a.can_idle());
    a.step().unwrap();
    finish_paint(&mut a);
    assert!(a.can_idle());

    // Editing changes the view. Once fully presented, unsaved work remains
    // owned and unchanged during an idle turn; no hidden SAVE is introduced.
    new_text(&h, &mut a);
    assert!(!a.can_idle());
    finish_paint(&mut a);
    assert!(a.controller().document().is_dirty());
    assert!(a.can_idle());
    let saves = a.evidence().save_acks;
    let keys = a.evidence().keys;
    let requests = h.borrow().requests.len();
    let (endpoint, control_send) = {
        let mut host = h.borrow_mut();
        let root = host.engine.create_endpoint(APP).unwrap();
        let endpoint = host.engine.derive(APP, root, RECV).unwrap();
        let sender = host
            .engine
            .bootstrap_delegate(APP, root, INIT, SEND)
            .unwrap();
        host.engine.close(APP, root).unwrap();
        (recv(endpoint), sender)
    };
    let poll = nieuw_os_materiaal_app::idle::Poll::new(40, endpoint, None).unwrap();
    // Control arriving after the adapter's empty receive is level-ready on
    // the same authorized grant. Planning/parking must not consume it.
    {
        let mut host = h.borrow_mut();
        assert!(!host
            .engine
            .endpoint_queue_ready(APP, endpoint.handle().raw(), RECV)
            .unwrap());
        host.engine
            .send(INIT, control_send, &Message::new())
            .unwrap();
        let before = host.engine.stats();
        poll.park(|conditions, deadline| {
            assert_eq!(
                conditions,
                &[nieuw_os_sdk_runtime::WaitCondition::receive(endpoint)]
            );
            assert_eq!(deadline, 41);
            assert!(host
                .engine
                .endpoint_queue_ready(APP, endpoint.handle().raw(), RECV)
                .unwrap());
            Ok(1)
        })
        .unwrap();
        assert_eq!(host.engine.stats(), before);
        assert_eq!(
            host.engine
                .receive(APP, endpoint.handle().raw())
                .unwrap()
                .sender_pid,
            INIT
        );
        host.engine.close(APP, endpoint.handle().raw()).unwrap();
        host.engine.close(INIT, control_send).unwrap();
    }
    // Input arrives after the last successful Empty. PEEK is not a push
    // channel: the fixed next-tick deadline still schedules another step.
    h.borrow_mut().key(0x12);
    assert_eq!(poll.deadline(), 41);
    a.step().unwrap();
    assert_eq!(a.evidence().keys, keys + 1);
    assert_eq!(a.controller().view().contents, Some("hie"));
    assert_eq!(a.evidence().save_acks, saves);
    assert_eq!(h.borrow().requests.len(), requests);
    assert!(!a.can_idle());
    finish_paint(&mut a);
    assert!(a.can_idle());
    assert_eq!(a.stop_clean(), Err(Error::Unsaved));
    assert!(!a.can_idle());
}
scenario!(
    idle_only_after_complete_ack_and_empty_input_preserves_new_input_and_unsaved_work,
    idle_requires_current_frame_and_empty_input_without_saving_the_draft
);

fn prepare_clipboard_selection(h: &Rc<RefCell<Host>>, app: &mut App<'_, Port, Port, Port>) {
    new_text(h, app);
    keys(h, app, &[0x1d, 0x1e, 0x9e, 0x9d]); // select the explicit "hi" draft
    finish_paint(app);
    keys(h, app, &[0x1d]); // Control is genuinely down before the tested V Press.
    assert_eq!(app.controller().clipboard_selection(), Some("hi"));
    assert!(app.evidence().ready);
}

fn opted_in_clipboard_paste_requires_actual_reply_and_original_ack_impl() {
    for enabled in [false, true] {
        let h = Host::new();
        let (mut draft, mut original, mut staging) = ([0; 4096], [0; 4096], [0; 4096]);
        let mut app = app(
            &h,
            Buffers {
                draft: &mut draft,
                original: &mut original,
                staging: &mut staging,
            },
        );
        if enabled {
            app.enable_clipboard();
        }
        prepare_clipboard_selection(&h, &mut app);
        let evidence = app.evidence();
        let requests = h.borrow().requests.len();
        h.borrow_mut().key(0x2f);
        app.step().unwrap();
        assert_eq!(
            app.controller().view().contents,
            Some(if enabled { "2+3" } else { "hi" })
        );
        assert_eq!(app.evidence().input_acks, evidence.input_acks + 1);
        assert_eq!(app.evidence().save_acks, evidence.save_acks);
        assert_eq!(
            h.borrow().requests.len(),
            requests,
            "paste cannot implicitly save"
        );
        assert_eq!(
            h.borrow().clipboard_trace,
            if enabled {
                vec![
                    ClipboardTrace::Request,
                    ClipboardTrace::Received,
                    ClipboardTrace::AckAccepted,
                ]
            } else {
                vec![]
            }
        );
        assert!(!app.input_failed());
        assert!(app.controller().document().is_dirty());
        finish_paint(&mut app);
        assert!(app.evidence().ready);
        assert!(h.borrow().engine.check_invariants());
    }
}
scenario!(
    opted_in_clipboard_paste_requires_actual_reply_and_original_ack,
    opted_in_clipboard_paste_requires_actual_reply_and_original_ack_impl
);

fn received_clipboard_text_is_dropped_after_real_input_focus_cancellation_impl() {
    let h = Host::new();
    let (mut draft, mut original, mut staging) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut app = app(
        &h,
        Buffers {
            draft: &mut draft,
            original: &mut original,
            staging: &mut staging,
        },
    );
    app.enable_clipboard();
    prepare_clipboard_selection(&h, &mut app);
    let before = app.evidence();
    let caret = (
        app.controller().view().caret,
        app.controller().view().anchor,
    );
    let requests = h.borrow().requests.len();
    let actual_acks = h.borrow().input_acknowledged;
    h.borrow_mut().clipboard_fault = ClipboardFault::CancelAfterReceive;
    h.borrow_mut().key(0x2f);
    app.step().unwrap();
    assert_eq!(
        h.borrow().clipboard_trace,
        vec![
            ClipboardTrace::Request,
            ClipboardTrace::Received,
            ClipboardTrace::FocusCancelled,
            ClipboardTrace::AckSuperseded,
        ]
    );
    assert_eq!(app.controller().view().contents, Some("hi"));
    assert_eq!(
        (
            app.controller().view().caret,
            app.controller().view().anchor
        ),
        caret
    );
    assert_eq!(app.evidence().superseded, before.superseded + 1);
    // The subsequent genuine Cancel offer can be ACKed in the same turn, but
    // the superseded paste offer must not add a fictional successful ACK.
    assert_eq!(
        app.evidence().input_acks - before.input_acks,
        h.borrow().input_acknowledged - actual_acks
    );
    assert_eq!(app.evidence().save_acks, before.save_acks);
    assert_eq!(h.borrow().requests.len(), requests);
    assert!(!app.input_failed());
    assert!(app.controller().document().is_dirty());
    assert!(!app.controller().document().is_closed());
    assert!(h.borrow().engine.check_invariants());
}
scenario!(
    received_clipboard_text_is_dropped_after_real_input_focus_cancellation,
    received_clipboard_text_is_dropped_after_real_input_focus_cancellation_impl
);

fn clipboard_or_ack_transport_failure_never_applies_text_or_claims_ack_impl() {
    for fault in [
        ClipboardFault::CloseClipboardReceive,
        ClipboardFault::CloseAckSend,
        ClipboardFault::CloseAckReplyReceive,
    ] {
        let h = Host::new();
        let (mut draft, mut original, mut staging) = ([0; 4096], [0; 4096], [0; 4096]);
        let mut app = app(
            &h,
            Buffers {
                draft: &mut draft,
                original: &mut original,
                staging: &mut staging,
            },
        );
        app.enable_clipboard();
        prepare_clipboard_selection(&h, &mut app);
        let before = app.evidence();
        let caret = (
            app.controller().view().caret,
            app.controller().view().anchor,
        );
        let requests = h.borrow().requests.len();
        h.borrow_mut().clipboard_fault = fault;
        h.borrow_mut().key(0x2f);
        assert!(matches!(app.step(), Err(Error::Input(_))));
        let expected = match fault {
            ClipboardFault::CloseClipboardReceive => {
                vec![ClipboardTrace::Request, ClipboardTrace::ReceiveClosed]
            }
            ClipboardFault::CloseAckSend => vec![
                ClipboardTrace::Request,
                ClipboardTrace::Received,
                ClipboardTrace::AckSendClosed,
            ],
            ClipboardFault::CloseAckReplyReceive => vec![
                ClipboardTrace::Request,
                ClipboardTrace::Received,
                ClipboardTrace::AckAccepted,
                ClipboardTrace::ReceiveClosed,
            ],
            _ => unreachable!(),
        };
        assert_eq!(h.borrow().clipboard_trace, expected);
        assert_eq!(app.controller().view().contents, Some("hi"));
        assert_eq!(
            (
                app.controller().view().caret,
                app.controller().view().anchor
            ),
            caret
        );
        assert_eq!(app.evidence().input_acks, before.input_acks);
        assert_eq!(app.evidence().save_acks, before.save_acks);
        assert_eq!(h.borrow().requests.len(), requests);
        assert!(app.input_failed());
        assert!(app.evidence().errors > before.errors);
        assert!(!app.evidence().ready);
        assert!(!app.can_idle());
        assert!(app.controller().document().is_dirty());
        assert!(!app.controller().document().is_closed());
        finish_paint(&mut app);
        app.step().unwrap();
        assert!(!app.evidence().ready);
        assert!(!app.can_idle());
        assert_eq!(app.evidence().input_acks, before.input_acks);
        assert_eq!(app.controller().view().contents, Some("hi"));
        assert_eq!(
            h.borrow().clipboard_trace,
            expected,
            "failed input cannot replay a paste"
        );
        assert_eq!(h.borrow().requests.len(), requests);
        assert!(h.borrow().engine.check_invariants());
    }
}
scenario!(
    clipboard_or_ack_transport_failure_never_applies_text_or_claims_ack,
    clipboard_or_ack_transport_failure_never_applies_text_or_claims_ack_impl
);

fn damage_cache_rebind_requires_dense_frame() {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut cache = [0; nieuw_os_materiaal_app::DAMAGE_TILES];
    let mut a = configured_app_with(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
        Scale::Percent100,
        EditMode::ReadWrite,
        Some(&mut cache),
    );
    finish_paint(&mut a);
    new_text(&h, &mut a);
    finish_paint(&mut a);
    a.detach_presentation().unwrap();
    let r = replace_services(&h, [COMP, SOURCE, POLICY], 7, INPUT_EPOCH + 1, geometry());
    h.borrow_mut().framebuffer.fill(0);
    let (input, surface, g) = replacement_channels(&h, r, r.input_epoch);
    a.rebind_presentation(input, surface, g).unwrap();
    let tiles = a.evidence().tiles;
    finish_paint(&mut a);
    assert_eq!(a.evidence().tiles - tiles, geometry().tiles());
    assert_eq!(a.controller().view().contents, Some("hi"));
    // Recovery can change status text; compare every pixel to the complete
    // renderer of the current model, not a stale screenshot from before fault.
    let frame = Frame::for_files(a.controller().view());
    let after = &h.borrow().framebuffer;
    for tile in 0..g.tiles() {
        let r = g.rectangle(tile).unwrap();
        let mut pixels = [0; 256];
        frame.render_tile(r.x, r.y, &mut pixels).unwrap();
        for row in 0..u32::from(r.height) {
            let start = ((r.y + row + g.assigned.y) * g.width + r.x + g.assigned.x) as usize;
            let local = row as usize * usize::from(r.width);
            assert_eq!(
                &pixels[local..local + usize::from(r.width)],
                &after[start..start + usize::from(r.width)],
                "rebound tile={tile} row={row}"
            );
        }
    }
    assert_eq!(
        h.borrow().surface.completed_frame(),
        Some(a.controller().view().generation)
    );
}
scenario!(
    damage_cache_is_invalidated_by_compositor_replacement,
    damage_cache_rebind_requires_dense_frame
);

/// Another window size loses no input: the queue keeps it, and nobody has to press a key
/// before the old status is back. A replaced display did lose its input.
fn only_a_replaced_display_reports_lost_input() {
    for (epoch, lost) in [
        (INPUT_EPOCH + 1, true),
        (INPUT_EPOCH + nieuw_os_surface_protocol::RESIZE_EPOCH, false),
    ] {
        let h = Host::new();
        let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
        let mut a = app(
            &h,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        finish_paint(&mut a);
        new_text(&h, &mut a);
        let before = a.controller().view().status;
        a.detach_presentation().unwrap();
        let r = replace_services(&h, [COMP, SOURCE, POLICY], 7, epoch, geometry());
        let (input, surface, g) = replacement_channels(&h, r, r.input_epoch);
        a.rebind_presentation(input, surface, g).unwrap();
        finish_paint(&mut a);
        let status = a.controller().view().status;
        assert_eq!(status == Status::InputLost, lost);
        assert_eq!(status == before, !lost);
        assert_eq!(a.controller().view().contents, Some("hi"));
    }
}
scenario!(
    another_window_size_keeps_the_status,
    only_a_replaced_display_reports_lost_input
);

#[derive(Clone, Copy, Debug)]
enum UnacknowledgedAction {
    Edit,
    Save,
    Discard,
    MouseSave,
}
fn rejected_input_cannot_change_document(fault: InputFault, action: UnacknowledgedAction) {
    let h = Host::new();
    let (mut draft, mut original, mut staging) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut draft,
            original: &mut original,
            staging: &mut staging,
        },
    );
    new_text(&h, &mut a);
    match action {
        UnacknowledgedAction::Save => keys(&h, &mut a, &[0x1d]),
        UnacknowledgedAction::Discard => {
            keys(&h, &mut a, &[0x01, 0x81, 0x0f, 0x8f]);
            assert_eq!(a.controller().view().screen, Screen::ConfirmClose);
            assert_eq!(
                a.controller().view().focus,
                nieuw_os_materiaal::controller::Focus::Discard
            );
        }
        UnacknowledgedAction::MouseSave => {
            let r = nieuw_os_materiaal::render::Layout::new(a.controller().view().viewport).save;
            let g = geometry().assigned;
            h.borrow_mut().mouse(g.x + r.x + 8, g.y + r.y + 8, 0);
            a.step().unwrap();
            h.borrow_mut().packet(1, 0, 0);
            a.step().unwrap(); // Real accepted press before the tested release.
        }
        UnacknowledgedAction::Edit => {}
    }
    let before = a.observation();
    let evidence = a.evidence();
    let caret = (a.controller().view().caret, a.controller().view().anchor);
    let requests = h.borrow().requests.len();
    let acknowledged = h.borrow().input_acknowledged;
    h.borrow_mut().input_fault = fault;
    match action {
        UnacknowledgedAction::Edit => h.borrow_mut().key(0x12),
        UnacknowledgedAction::Save => h.borrow_mut().key(0x1f),
        UnacknowledgedAction::Discard => h.borrow_mut().key(0x1c),
        UnacknowledgedAction::MouseSave => h.borrow_mut().packet(0, 0, 0),
    }
    let result = a.step();
    let host = h.borrow();
    assert!(
        host.input_fault_triggered,
        "fault must reach the real IPC boundary"
    );
    let sequence = host.input_fault_sequence;
    assert_ne!(sequence, 0);
    match fault {
        InputFault::FocusAfterOffer => {
            result.unwrap();
            assert!(host
                .input_ack_statuses
                .contains(&(sequence, input::Error::StaleAck as u64)));
            // The independently offered FocusLost cancellation is ACKed, not
            // synthesized from the stale key/mouse envelope by the caller.
            assert!(host
                .input_ack_statuses
                .iter()
                .any(|&(later, status)| later > sequence && status == 0));
            assert_eq!(a.evidence().superseded, evidence.superseded + 1);
            assert_eq!(
                a.evidence().input_acks - evidence.input_acks,
                host.input_acknowledged - acknowledged
            );
            assert!(!a.input_failed());
        }
        InputFault::PeerExitAfterOffer | InputFault::LoseAcceptedAckReply => {
            assert!(matches!(result, Err(Error::Input(_))));
            assert!(a.input_failed());
            assert_eq!(a.evidence().input_acks, evidence.input_acks);
            assert_eq!(
                host.input_acknowledged - acknowledged,
                u64::from(fault == InputFault::LoseAcceptedAckReply)
            );
            if fault == InputFault::LoseAcceptedAckReply {
                assert!(host.input_ack_statuses.contains(&(sequence, 0)));
            }
        }
        InputFault::None => unreachable!(),
    }
    drop(host);
    assert_eq!(
        a.observation(),
        before,
        "unacknowledged {action:?} changed the document"
    );
    assert_eq!(
        (a.controller().view().caret, a.controller().view().anchor),
        caret
    );
    assert!(!a.controller().document().is_saving());
    assert_eq!(a.evidence().keys, evidence.keys);
    assert_eq!(a.evidence().mice, evidence.mice);
    assert_eq!(a.evidence().save_acks, evidence.save_acks);
    assert_eq!(h.borrow().requests.len(), requests);
    a.step().unwrap();
    assert_eq!(a.observation(), before, "a later step replayed old input");
    assert_eq!(h.borrow().requests.len(), requests);
    assert!(h.borrow().engine.check_invariants());
}
macro_rules! rejected_input_scenario {
    ($name:ident, $fault:ident, $action:ident) => {
        #[test]
        fn $name() {
            std::thread::Builder::new()
                .stack_size(16 * 1024 * 1024)
                .spawn(|| {
                    rejected_input_cannot_change_document(
                        InputFault::$fault,
                        UnacknowledgedAction::$action,
                    )
                })
                .unwrap()
                .join()
                .unwrap();
        }
    };
}
rejected_input_scenario!(ack_focus_loss_cannot_edit, FocusAfterOffer, Edit);
rejected_input_scenario!(ack_focus_loss_cannot_save, FocusAfterOffer, Save);
rejected_input_scenario!(ack_focus_loss_cannot_discard, FocusAfterOffer, Discard);
rejected_input_scenario!(ack_focus_loss_cannot_click_save, FocusAfterOffer, MouseSave);
rejected_input_scenario!(ack_peer_exit_cannot_edit, PeerExitAfterOffer, Edit);
rejected_input_scenario!(ack_peer_exit_cannot_save, PeerExitAfterOffer, Save);
rejected_input_scenario!(ack_peer_exit_cannot_discard, PeerExitAfterOffer, Discard);
rejected_input_scenario!(
    ack_peer_exit_cannot_click_save,
    PeerExitAfterOffer,
    MouseSave
);
rejected_input_scenario!(ack_lost_reply_cannot_edit, LoseAcceptedAckReply, Edit);
rejected_input_scenario!(ack_lost_reply_cannot_save, LoseAcceptedAckReply, Save);
rejected_input_scenario!(ack_lost_reply_cannot_discard, LoseAcceptedAckReply, Discard);
rejected_input_scenario!(
    ack_lost_reply_cannot_click_save,
    LoseAcceptedAckReply,
    MouseSave
);

fn window_key(
    h: &Rc<RefCell<Host>>,
    a: &mut App<'_, Port, Port, Port>,
    key: ui_core::PhysicalKey,
    control: bool,
) {
    for action in [ui_core::KeyAction::Press, ui_core::KeyAction::Release] {
        h.borrow_mut().window_key(ui_core::KeyboardEvent {
            key,
            action,
            modifiers: ui_core::KeyboardModifiers {
                left_control: control,
                ..ui_core::KeyboardModifiers::default()
            },
        });
        a.step().unwrap();
    }
}
fn actual_clipboard_ack_contract(fault: InputFault, cancel: bool, action: ui_core::PhysicalKey) {
    use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};
    let h = Host::new_window();
    let (mut draft, mut original, mut staging) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut draft,
            original: &mut original,
            staging: &mut staging,
        },
    );
    a.enable_clipboard();
    for key in [PhysicalKey::Enter, PhysicalKey::H, PhysicalKey::I] {
        window_key(&h, &mut a, key, false);
    }
    window_key(&h, &mut a, PhysicalKey::A, true);
    assert_eq!(a.controller().clipboard_selection(), Some("hi"));
    if action == PhysicalKey::V {
        window_key(&h, &mut a, PhysicalKey::C, true);
        assert_eq!(a.controller().view().status, Status::ClipboardCopied);
        assert_eq!(
            h.borrow().clipboard_trace,
            vec![
                ClipboardTrace::Request,
                ClipboardTrace::Received,
                ClipboardTrace::AckAccepted
            ]
        );
        window_key(&h, &mut a, PhysicalKey::End, false);
    }
    let before = a.observation();
    let evidence = a.evidence();
    let requests = h.borrow().requests.len();
    h.borrow_mut().input_fault = fault;
    if cancel {
        h.borrow_mut().clipboard_fault = ClipboardFault::CancelAfterReceive;
    }
    h.borrow_mut().window_key(KeyboardEvent {
        key: action,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers {
            left_control: true,
            ..KeyboardModifiers::default()
        },
    });
    let result = a.step();
    if fault == InputFault::LoseAcceptedAckReply {
        assert!(matches!(result, Err(Error::Input(_))));
        assert!(a.input_failed());
        assert!(h.borrow().input_fault_triggered);
        assert_eq!(a.evidence().input_acks, evidence.input_acks);
        assert_eq!(a.observation(), before);
    } else if cancel {
        result.unwrap();
        assert_eq!(a.observation(), before);
        assert_eq!(a.evidence().superseded, evidence.superseded + 1);
        assert_eq!(
            h.borrow().clipboard_trace.last(),
            Some(&ClipboardTrace::AckSuperseded)
        );
    } else if action == PhysicalKey::X {
        result.unwrap();
        assert_eq!(a.controller().view().contents, Some(""));
        assert_eq!(a.controller().view().status, Status::ClipboardCopied);
        assert_eq!(a.evidence().input_acks, evidence.input_acks + 1);
        assert_eq!(
            h.borrow().clipboard_trace.last(),
            Some(&ClipboardTrace::AckAccepted)
        );
        window_key(&h, &mut a, PhysicalKey::Z, true);
        assert_eq!(a.controller().view().contents, Some("hi"));
        window_key(&h, &mut a, PhysicalKey::End, false);
        window_key(&h, &mut a, PhysicalKey::V, true);
        assert_eq!(a.controller().view().contents, Some("hihi"));
    } else {
        result.unwrap();
        assert_eq!(a.controller().view().contents, Some("hihi"));
        assert_eq!(a.evidence().input_acks, evidence.input_acks + 1);
        assert_eq!(
            h.borrow().clipboard_trace.last(),
            Some(&ClipboardTrace::AckAccepted)
        );
        assert_eq!(
            h.borrow().window_input.as_ref().unwrap().clipboard.notice(),
            nieuw_os_window_session::clipboard::Notice::Offered
        );
    }
    assert_eq!(a.evidence().save_acks, evidence.save_acks);
    assert_eq!(h.borrow().requests.len(), requests);
    assert!(h.borrow().engine.check_invariants());
}
fn actual_copy_paste() {
    actual_clipboard_ack_contract(InputFault::None, false, ui_core::PhysicalKey::V);
}
fn actual_paste_focus_loss() {
    actual_clipboard_ack_contract(InputFault::None, true, ui_core::PhysicalKey::V);
}
fn actual_paste_lost_ack() {
    actual_clipboard_ack_contract(
        InputFault::LoseAcceptedAckReply,
        false,
        ui_core::PhysicalKey::V,
    );
}
fn refused_cut() {
    use ui_core::PhysicalKey::*;
    let h = Host::new_window();
    let (mut draft, mut original, mut staging) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut draft,
            original: &mut original,
            staging: &mut staging,
        },
    );
    a.enable_clipboard();
    window_key(&h, &mut a, Enter, false);
    window_key(&h, &mut a, H, false);
    window_key(&h, &mut a, X, true);
    assert_eq!(a.controller().view().contents, Some("h"));
    assert_eq!(a.controller().view().status, Status::ClipboardSelection);
    window_key(&h, &mut a, F4, false);
    window_key(&h, &mut a, A, true);
    assert!(!a.controller().view().editable);
    assert_eq!(a.controller().clipboard_selection(), Some("h"));
    window_key(&h, &mut a, X, true);
    assert_eq!(a.controller().clipboard_selection(), Some("h"));
    assert_eq!(a.controller().view().status, Status::ClipboardUnavailable);
    window_key(&h, &mut a, F4, false);
    window_key(&h, &mut a, End, false);
    for _ in 0..clip::MAX_TEXT {
        window_key(&h, &mut a, H, false);
    }
    window_key(&h, &mut a, A, true);
    window_key(&h, &mut a, X, true);
    assert_eq!(a.controller().view().status, Status::ClipboardTooLong);
    assert_eq!(
        a.controller().clipboard_selection().unwrap(),
        "h".repeat(clip::MAX_TEXT + 1)
    );
    assert!(h.borrow().clipboard_trace.is_empty());
    assert_eq!(a.evidence().save_acks, 0);
}
scenario!(
    cut_refuses_empty_read_tool_and_oversize_selections,
    refused_cut
);

fn actual_cut() {
    use ui_core::PhysicalKey::X;
    actual_clipboard_ack_contract(InputFault::None, false, X);
    actual_clipboard_ack_contract(InputFault::None, true, X);
    actual_clipboard_ack_contract(InputFault::LoseAcceptedAckReply, false, X);
}
scenario!(
    cut_requires_copy_and_original_ack_and_supports_undo,
    actual_cut
);
scenario!(
    ack_preserves_real_compositor_copy_and_paste,
    actual_copy_paste
);
scenario!(
    ack_drops_real_compositor_paste_after_focus_loss,
    actual_paste_focus_loss
);
scenario!(
    ack_drops_real_compositor_paste_after_lost_reply,
    actual_paste_lost_ack
);

fn window_stop_refusal() {
    use nieuw_os_materiaal::controller::Focus;

    let h = Host::new();
    let (mut draft, mut original, mut staging) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut draft,
            original: &mut original,
            staging: &mut staging,
        },
    );
    new_text(&h, &mut a);
    let requests = h.borrow().requests.len();
    let refuse = |a: &mut App<'_, Port, Port, Port>| {
        assert_eq!(a.stop_clean(), Err(Error::Unsaved));
        a.show_stop_refusal().unwrap();
        assert!(h.borrow().closed.is_empty());
        assert!(!a.controller().view().app_close_requested);
    };
    let menu = [0x2a, 0x44, 0xc4, 0xaa]; // Shift+F10
    let switch_tool = [0x0f, 0x8f, 0x1c, 0x9c];
    keys(&h, &mut a, &menu);
    refuse(&mut a);
    assert!(a.controller().view().document_menu.is_some());
    keys(&h, &mut a, &switch_tool);
    assert!(!a.controller().view().editable);
    refuse(&mut a);
    assert_eq!(a.controller().view().screen, Screen::Editor);
    keys(&h, &mut a, &menu);
    keys(&h, &mut a, &switch_tool);

    refuse(&mut a);
    assert_eq!(a.controller().view().screen, Screen::ConfirmClose);
    assert_eq!(a.controller().view().focus, Focus::KeepEditing);
    keys(&h, &mut a, &[0x1c, 0x9c]); // Enter keeps editing.
    assert_eq!(a.controller().view().screen, Screen::Editor);
    assert_eq!(a.controller().view().contents, Some("hi"));
    assert_eq!(h.borrow().requests.len(), requests);

    refuse(&mut a);
    keys(&h, &mut a, &[0x0f, 0x8f, 0x0f, 0x8f]);
    refuse(&mut a);
    assert_eq!(a.controller().view().focus, Focus::SaveAndBack);
    keys(&h, &mut a, &[0x1c]);
    assert!(a.controller().document().is_saving());
    let status = a.controller().view().status;
    refuse(&mut a);
    assert_eq!(a.controller().view().status, status);
    assert_eq!(a.controller().view().focus, Focus::CancelSave);
    for _ in 0..8 {
        a.step().unwrap();
    }
    assert_eq!(a.evidence().save_acks, 1);
    assert_eq!(h.borrow_mut().contents(), b"hi");
    assert_eq!(a.controller().view().screen, Screen::Material);
    assert!(!a.app_close_ready());
    assert!(h.borrow().closed.is_empty());
    a.stop_clean().unwrap(); // Only a new explicit STOP may clean up.
    assert!(a.controller().document().is_closed());
}
scenario!(
    stop_refusal_keeps_editing_then_saves_without_exiting,
    window_stop_refusal
);

#[derive(Clone, Copy)]
enum CloseCase {
    Clean,
    CancelThenDiscard,
    Save,
    Busy,
    SaveIoFailure,
    LostCommitReply,
}
fn app_close_contract(case: CloseCase) {
    let h = Host::new();
    let (mut draft, mut original, mut staging) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut draft,
            original: &mut original,
            staging: &mut staging,
        },
    );
    assert!(!a.app_close_ready());
    if matches!(case, CloseCase::Clean) {
        let requests = h.borrow().requests.len();
        a.request_app_close().unwrap();
        assert!(a.app_close_ready());
        assert_eq!(h.borrow().requests.len(), requests);
    } else {
        // These edits have real accepted INP1 ACKs before the init close
        // request is delivered, matching the native step-before-control order.
        new_text(&h, &mut a);
        assert!(a.evidence().input_acks > 0);
        let saved = a.evidence().save_acks;
        if matches!(case, CloseCase::Busy) {
            keys(&h, &mut a, &[0x1d, 0x1f]);
            assert!(a.controller().document().is_saving());
            let requests = h.borrow().requests.len();
            assert_eq!(
                a.request_app_close(),
                Err(nieuw_os_materiaal::controller::Error::Storage(
                    nieuw_os_document_session::volume::Error::Busy
                ))
            );
            assert!(!a.app_close_ready());
            assert_eq!(h.borrow().requests.len(), requests);
        } else {
            a.request_app_close().unwrap();
            assert_eq!(a.controller().view().screen, Screen::ConfirmClose);
            assert_eq!(a.controller().view().contents, Some("hi"));
            assert!(!a.app_close_ready());
            assert_eq!(a.stop_clean(), Err(Error::Unsaved));
            a.show_stop_refusal().unwrap();
            assert!(a.controller().view().app_close_requested);
            assert!(h.borrow().closed.is_empty());
            if matches!(case, CloseCase::CancelThenDiscard) {
                let requests = h.borrow().requests.len();
                keys(&h, &mut a, &[0x01, 0x81]);
                assert_eq!(a.controller().view().screen, Screen::Editor);
                assert_eq!(a.controller().view().contents, Some("hi"));
                assert!(!a.app_close_ready());
                assert_eq!(h.borrow().requests.len(), requests);
                a.request_app_close().unwrap();
                keys(&h, &mut a, &[0x0f, 0x8f, 0x1c]);
                assert!(a.app_close_ready());
                assert!(!a.controller().document().is_dirty());
                assert_eq!(a.evidence().save_acks, saved);
                assert_eq!(h.borrow().requests.len(), requests);
            } else {
                // KeepEditing -> Discard -> SaveAndBack, using actual input.
                keys(&h, &mut a, &[0x0f, 0x8f, 0x0f, 0x8f]);
                assert_eq!(
                    a.controller().view().focus,
                    nieuw_os_materiaal::controller::Focus::SaveAndBack
                );
                h.borrow_mut().disk.fail = matches!(case, CloseCase::SaveIoFailure);
                h.borrow_mut().drop_commit = matches!(case, CloseCase::LostCommitReply);
                keys(&h, &mut a, &[0x1c]);
            }
        }
        if !matches!(case, CloseCase::CancelThenDiscard) {
            for _ in 0..32 {
                if !a.controller().document().is_saving() {
                    break;
                }
                assert!(!a.app_close_ready());
                a.step().unwrap();
            }
            assert!(!a.controller().document().is_saving());
            if matches!(case, CloseCase::SaveIoFailure | CloseCase::LostCommitReply) {
                assert!(!a.app_close_ready());
                assert_eq!(a.controller().view().contents, Some("hi"));
                assert!(a.controller().document().is_dirty());
                assert_eq!(a.evidence().save_acks, saved);
                assert!(a.evidence().errors > 0);
                assert_eq!(a.stop_clean(), Err(Error::Unsaved));
                if matches!(case, CloseCase::LostCommitReply) {
                    // Persistence alone is not a validated save response or
                    // permission for the adapter to exit and drop the draft.
                    assert!(a.controller().document().is_uncertain());
                    assert_eq!(h.borrow_mut().contents(), b"hi");
                }
                assert!(h.borrow().engine.check_invariants());
                return;
            }
            assert_eq!(a.evidence().save_acks, saved + 1);
            assert_eq!(h.borrow_mut().contents(), b"hi");
            if matches!(case, CloseCase::Busy) {
                assert!(
                    !a.app_close_ready(),
                    "a refused request cannot become ready later"
                );
                a.request_app_close().unwrap();
            }
            assert!(a.app_close_ready());
        }
    }
    let requests = h.borrow().requests.len();
    a.stop_clean().unwrap();
    assert_eq!(
        h.borrow().requests.len(),
        requests,
        "cleanup must not save or abort"
    );
    let expected: Vec<_> = h
        .borrow()
        .pairs
        .iter()
        .flat_map(|p| [p.app_send, p.app_receive])
        .collect();
    let mut closed = h.borrow().closed.clone();
    closed.sort_unstable();
    let mut expected = expected;
    expected.sort_unstable();
    assert_eq!(closed, expected);
    assert!(a.controller().document().is_closed());
    assert!(!a.can_idle());
    assert!(h.borrow().engine.check_invariants());
}
macro_rules! app_close_scenario {
    ($name:ident, $case:ident) => {
        #[test]
        fn $name() {
            std::thread::Builder::new()
                .stack_size(16 * 1024 * 1024)
                .spawn(|| app_close_contract(CloseCase::$case))
                .unwrap()
                .join()
                .unwrap();
        }
    };
}
app_close_scenario!(app_close_clean_stops_all_owned_app_channels, Clean);
app_close_scenario!(
    app_close_preserves_acked_edits_until_cancel_or_discard,
    CancelThenDiscard
);
app_close_scenario!(app_close_waits_for_actual_validated_save, Save);
app_close_scenario!(app_close_busy_refusal_cannot_become_a_later_exit, Busy);
app_close_scenario!(
    app_close_io_failure_preserves_work_and_refuses_exit,
    SaveIoFailure
);
app_close_scenario!(
    app_close_lost_commit_reply_never_authorizes_exit,
    LostCommitReply
);

fn a_step_ends_at_the_first_unsaved_work_impl() {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let buffers = Buffers {
        draft: &mut d,
        original: &mut o,
        staging: &mut s,
    };
    let mut a = app(&h, buffers);
    finish_paint(&mut a);
    for b in [0x1c, 0x9c, 0x23, 0xa3] {
        h.borrow_mut().key(b);
    }
    a.step().unwrap();
    assert!(a.observation().dirty);
    assert_eq!(a.evidence().input_acks, 1);
    a.step().unwrap();
    assert_eq!(a.evidence().input_acks, 4);
}

#[test]
fn only_a_stop_without_unsaved_work_shortens_a_read() {
    use nieuw_os_materiaal_app::read_wait_end;
    assert_eq!(read_wait_end(3000, true, 500, false), 600);
    assert_eq!(read_wait_end(550, true, 500, false), 550);
    assert_eq!(read_wait_end(3000, true, 500, true), 3000);
    assert_eq!(read_wait_end(3000, false, 500, false), 3000);
}

fn text_typed_after_the_handover_waits_until_the_notice_went_out_impl() {
    let h = Host::new();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let buffers = Buffers {
        draft: &mut d,
        original: &mut o,
        staging: &mut s,
    };
    let mut a = app(&h, buffers);
    {
        let host = &mut *h.borrow_mut();
        struct Direct<'a>(&'a mut Service, &'a mut Ram);
        impl CoreTransport for Direct<'_> {
            fn call(
                &mut self,
                b: &[u8; volume::wire::SIZE],
            ) -> Result<[u8; volume::wire::SIZE], VolumeStatus> {
                Ok(self.0.handle(0, b, self.1))
            }
        }
        let table = b"a,b";
        let direct = Direct(&mut host.volume, &mut host.disk);
        Client::new(direct, DOC_EPOCH, 800_000)
            .write(1, 0, b"t.csv", table.len(), |offset, out| {
                out.copy_from_slice(&table[offset..offset + out.len()])
            })
            .unwrap();
    }
    finish_paint(&mut a);
    let ui = a.controller_mut();
    ui.offer_sheets();
    ui.refresh().unwrap();
    ui.open(1).unwrap();
    // The first key brings the focus, which would close the menu.
    keys(&h, &mut a, &[0x2a, 0xaa]);
    let ui = a.controller_mut();
    let generation = ui.view().generation;
    ui.activate_semantic(SemanticId::DocumentMenu, generation)
        .unwrap();
    finish_paint(&mut a);
    // The second entry, and then Enter and a letter in one batch.
    keys(&h, &mut a, &[0xe0, 0x50, 0xe0, 0xd0]);
    for b in [0x1c, 0x23] {
        h.borrow_mut().key(b);
    }
    let before = a.evidence().input_acks;
    a.step().unwrap();
    assert_eq!(a.evidence().input_acks - before, 1);
    let ui = a.controller_mut();
    let notice = ui.take_handover().unwrap();
    assert!(!ui.document().is_dirty());
    ui.handed_over(notice, true).unwrap();
    a.step().unwrap();
    assert_eq!(a.evidence().input_acks - before, 2);
    assert_eq!(a.controller().view().status, Status::OpenedInSheets);
}

fn document_menu_keeps_paste_out_of_the_clipboard_impl() {
    use ui_core::PhysicalKey::*;
    let h = Host::new_window();
    let (mut draft, mut original, mut staging) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut draft,
            original: &mut original,
            staging: &mut staging,
        },
    );
    a.enable_clipboard();
    for key in [Enter, H, I] {
        window_key(&h, &mut a, key, false);
    }
    window_key(&h, &mut a, A, true);
    window_key(&h, &mut a, C, true);
    window_key(&h, &mut a, End, false);
    window_key(&h, &mut a, Menu, false);
    assert!(a.controller().view().document_menu.is_some());
    let before = h.borrow().clipboard_trace.len();
    window_key(&h, &mut a, V, true);
    assert_eq!(h.borrow().clipboard_trace.len(), before);
    assert!(a.controller().view().document_menu.is_some());
    assert_eq!(a.controller().view().contents, Some("hi"));
    window_key(&h, &mut a, Escape, false);
    window_key(&h, &mut a, V, true);
    assert_eq!(a.controller().view().contents, Some("hihi"));

    // Read mode keeps copy available but never requests paste contents.
    for key in [Menu, Tab, Enter] {
        window_key(&h, &mut a, key, false);
    }
    assert!(!a.controller().view().editable);
    window_key(&h, &mut a, A, true);
    window_key(&h, &mut a, C, true);
    assert_eq!(a.controller().view().status, Status::ClipboardCopied);
    let copied = h.borrow().clipboard_trace.len();
    window_key(&h, &mut a, V, true);
    assert_eq!(h.borrow().clipboard_trace.len(), copied);
    assert_eq!(a.controller().view().contents, Some("hihi"));
    assert!(h.borrow().engine.check_invariants());
}
scenario!(
    document_menu_keeps_paste_out_of_the_clipboard,
    document_menu_keeps_paste_out_of_the_clipboard_impl
);

#[test]
fn observation_keeps_the_original_six_field_literal() {
    // External consumers need not supply an internal readiness diagnostic.
    let _observation = nieuw_os_materiaal_app::Observation {
        screen: 1,
        dirty: false,
        draft_length: 0,
        draft_checksum: 0,
        object: u64::MAX,
        scale: 1,
    };
}

fn the_desktop_gets_names_and_opens_one_also_during_a_paint_but_not_during_a_save_impl() {
    let h = Host::new_window();
    h.borrow_mut().surface.enable_documents();
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut a = app(
        &h,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    let ask = |list, line| {
        let mut host = h.borrow_mut();
        let queue = &mut host.window_input.as_mut().unwrap().queue;
        queue.push(input::Event::Documents { list, line }).unwrap();
    };
    a.controller_mut().create().unwrap();
    a.controller_mut().insert("tekst").unwrap();
    a.controller_mut().save().unwrap();
    // In the middle of a picture and of a save: the names wait for the save alone.
    ask(7, 0);
    a.step().unwrap();
    assert!(a.controller().document().is_saving() && !a.can_idle());
    assert!(h.borrow().answers.is_empty());
    while a.controller().document().is_saving() {
        a.step().unwrap();
    }
    a.step().unwrap();
    let name = String::from_utf8(a.controller().view().title.to_vec()).unwrap();
    assert_eq!(h.borrow().answers, [Answer::Names(7, vec![name])]);
    ask(7, 1);
    ask(7, 2);
    a.step().unwrap();
    a.step().unwrap();
    // The last question counts.
    assert_eq!(
        h.borrow().answers[1..],
        [Answer::Line(7, 2, surface::Opened::Gone)]
    );
    ask(7, 1);
    a.step().unwrap();
    assert_eq!(
        h.borrow().answers[2..],
        [Answer::Line(7, 1, surface::Opened::Opened)]
    );
    a.controller_mut().insert("meer").unwrap();
    ask(7, 1);
    a.step().unwrap();
    assert_eq!(
        h.borrow().answers[3..],
        [Answer::Line(7, 1, surface::Opened::Refused)]
    );
    finish_paint(&mut a);
}

fn a_press_before_a_new_display_opens_nothing_after_it_and_a_resize_keeps_it_impl() {
    for (step, answers) in [(1, 0), (surface::RESIZE_EPOCH, 1)] {
        let h = Host::new_window();
        h.borrow_mut().surface.enable_documents();
        let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
        let mut a = app(
            &h,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        a.controller_mut().create().unwrap();
        a.controller_mut().insert("tekst").unwrap();
        a.controller_mut().save().unwrap();
        let press = input::Event::Documents { list: 7, line: 1 };
        let ask = h
            .borrow_mut()
            .window_input
            .as_mut()
            .unwrap()
            .queue
            .push(press);
        ask.unwrap();
        a.step().unwrap();
        assert!(a.controller().document().is_saving());
        a.detach_presentation().unwrap();
        h.borrow_mut().window_input = None;
        let r = replace_services(
            &h,
            [COMP, SOURCE, POLICY],
            7,
            INPUT_EPOCH + step,
            geometry(),
        );
        h.borrow_mut().surface.enable_documents();
        let (input, surface, g) = replacement_channels(&h, r, r.input_epoch);
        a.rebind_presentation(input, surface, g).unwrap();
        finish_rebound(&mut a);
        assert!(!a.controller().document().is_saving());
        assert_eq!(h.borrow().answers.len(), answers);
    }
}

scenario!(
    a_step_ends_at_the_first_unsaved_work,
    a_step_ends_at_the_first_unsaved_work_impl
);

scenario!(
    text_typed_after_the_handover_waits_until_the_notice_went_out,
    text_typed_after_the_handover_waits_until_the_notice_went_out_impl
);

scenario!(
    the_desktop_gets_names_and_opens_one_also_during_a_paint_but_not_during_a_save,
    the_desktop_gets_names_and_opens_one_also_during_a_paint_but_not_during_a_save_impl
);

scenario!(
    a_press_before_a_new_display_opens_nothing_after_it_and_a_resize_keeps_it,
    a_press_before_a_new_display_opens_nothing_after_it_and_a_resize_keeps_it_impl
);
