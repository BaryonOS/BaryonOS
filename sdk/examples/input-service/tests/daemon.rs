//! Host adapter tests over the real capability engine. Raw fixtures below test
//! only source sequencing; they never count as native PS/2/driver evidence.
use capability_core::{Engine, Message, SEND};
use nieuw_os_display_client::{
    wire::{Reset, Sample},
    Error as RawError, ResetProgress,
};
use nieuw_os_input_core::{
    wire::{self, Operation, Request},
    Actor, ClientBinding, Configuration,
};
use nieuw_os_native_input_service::{
    policy::{Client, Policy, Replies},
    source::{self, Progress, RawInput, Source},
    Ipc,
};
use nieuw_os_sdk_runtime::{
    Capability, Error, Handle, Outgoing, ReceiveEndpoint, Received, Rights, SendEndpoint,
};
use std::{cell::RefCell, collections::VecDeque, rc::Rc};

const POLICY: u64 = 10;
const EPOCH: u64 = 70;
fn recv(raw: u64) -> ReceiveEndpoint {
    ReceiveEndpoint::from_handle(Handle::from_raw(raw).unwrap())
}
fn send(raw: u64) -> SendEndpoint {
    SendEndpoint::from_handle(Handle::from_raw(raw).unwrap())
}
fn number(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}
fn request(op: Operation, id: u64, arg0: u64) -> Outgoing {
    Outgoing::new(
        wire::TAG,
        &Request {
            operation: op,
            id,
            epoch: EPOCH,
            arg0,
            arg1: 0,
        }
        .encode(),
    )
    .unwrap()
}
struct Port {
    pid: u64,
    engine: Rc<RefCell<Box<Engine>>>,
    sends: usize,
    closed: Vec<u64>,
}
impl Ipc for Port {
    fn send(&mut self, endpoint: SendEndpoint, message: &Outgoing) -> Result<(), Error> {
        self.sends += 1;
        self.engine
            .borrow_mut()
            .send(
                self.pid,
                endpoint.handle().raw(),
                &Message::decode(message.as_bytes()).unwrap(),
            )
            .map_err(|e| Error::Kernel(e.code() as i16))
    }
    fn receive(&mut self, endpoint: ReceiveEndpoint) -> Result<Received, Error> {
        let message = self
            .engine
            .borrow_mut()
            .receive(self.pid, endpoint.handle().raw())
            .map_err(|e| Error::Kernel(e.code() as i16))?;
        Received::from_bytes(message.encode(), u64::from(message.len))
    }
    fn close(&mut self, handle: Handle) -> Result<(), Error> {
        self.closed.push(handle.raw());
        self.engine
            .borrow_mut()
            .close(self.pid, handle.raw())
            .map_err(|e| Error::Kernel(e.code() as i16))
    }
}
struct Model {
    engine: Rc<RefCell<Box<Engine>>>,
    policy: Policy,
    ingress: [u64; 4],
    requests: [u64; 5],
    responses: [u64; 5],
    reply_send: [u64; 5],
    ports: Vec<Port>,
    policy_io: Port,
}
impl Model {
    fn new() -> Self {
        let mut engine = Box::new(Engine::new());
        for pid in [1, 2, 3, 4, 5, 6, POLICY] {
            engine.register(pid).unwrap();
        }
        let ingress = core::array::from_fn(|_| engine.create_endpoint(POLICY).unwrap());
        let requests = core::array::from_fn(|i| {
            engine
                .bootstrap_delegate(POLICY, ingress[i.min(3)], i as u64 + 1, SEND)
                .unwrap()
        });
        let responses = core::array::from_fn(|i| engine.create_endpoint(i as u64 + 1).unwrap());
        let reply_send = core::array::from_fn(|i| {
            engine
                .bootstrap_delegate(i as u64 + 1, responses[i], POLICY, SEND)
                .unwrap()
        });
        let config = Configuration {
            epoch: EPOCH,
            source: Actor {
                endpoint: recv(ingress[0]),
                pid: 1,
            },
            compositor: Actor {
                endpoint: recv(ingress[1]),
                pid: 2,
            },
            supervisor: Actor {
                endpoint: recv(ingress[2]),
                pid: 3,
            },
            applications: recv(ingress[3]),
            width: 800,
            height: 600,
        };
        let policy = Policy::new(
            config,
            Replies {
                source: send(reply_send[0]),
                compositor: send(reply_send[1]),
                supervisor: send(reply_send[2]),
            },
            &[
                Client {
                    binding: ClientBinding { id: 101, pid: 4 },
                    reply: send(reply_send[3]),
                },
                Client {
                    binding: ClientBinding { id: 202, pid: 5 },
                    reply: send(reply_send[4]),
                },
            ],
        )
        .unwrap();
        let engine = Rc::new(RefCell::new(engine));
        let ports = (1..=5)
            .map(|pid| Port {
                pid,
                engine: Rc::clone(&engine),
                sends: 0,
                closed: Vec::new(),
            })
            .collect();
        let policy_io = Port {
            pid: POLICY,
            engine: Rc::clone(&engine),
            sends: 0,
            closed: Vec::new(),
        };
        Self {
            engine,
            policy,
            ingress,
            requests,
            responses,
            reply_send,
            ports,
            policy_io,
        }
    }
    fn step(&mut self) {
        self.policy.step(&mut self.policy_io).unwrap();
    }
    fn call(&mut self, index: usize, message: Outgoing) -> Received {
        self.ports[index]
            .send(send(self.requests[index]), &message)
            .unwrap();
        self.step();
        self.ports[index]
            .receive(recv(self.responses[index]))
            .unwrap()
    }
    fn start(&mut self) {
        assert_eq!(
            number(self.call(0, request(Operation::Sync, 1, 1)).payload(), 24),
            0
        );
        assert_eq!(
            number(
                self.call(1, request(Operation::Focus, 1, 101)).payload(),
                24
            ),
            0
        );
    }
    fn sample(&mut self, id: u64, status: u8, byte: u8) -> Received {
        let message = Outgoing::new(
            wire::TAG,
            &Request {
                operation: Operation::Sample,
                id,
                epoch: EPOCH,
                arg0: status.into(),
                arg1: byte.into(),
            }
            .encode(),
        )
        .unwrap();
        self.call(0, message)
    }
}
#[derive(Default)]
struct Raw {
    resets: u64,
    reads: u64,
    samples: VecDeque<Result<Option<Sample>, RawError>>,
    changes: VecDeque<[u8; 4]>,
    waiting: bool,
    absent: bool,
    old_ticket: bool,
    old_epoch: bool,
    without_usb: bool,
    polls: u64,
    turns: u64,
}
impl RawInput for Raw {
    fn begin_reset(&mut self) -> Result<u64, RawError> {
        self.resets += 1;
        Ok(self.resets)
    }
    fn poll_reset(&mut self) -> Result<ResetProgress, RawError> {
        self.polls += 1;
        if self.waiting {
            return Ok(ResetProgress::Pending);
        }
        Ok(ResetProgress::Ready(Reset {
            ticket: self.resets - u64::from(self.old_ticket),
            epoch: self.resets - u64::from(self.old_epoch),
            discarded: 0,
            operations: 30,
            absent: self.absent,
        }))
    }
    fn read(&mut self) -> Result<Option<Sample>, RawError> {
        self.reads += 1;
        self.samples.pop_front().unwrap_or(Ok(None))
    }
    fn read_change(&mut self) -> Result<Option<[u8; 4]>, RawError> {
        if self.without_usb && (self.waiting || self.absent) {
            return Err(RawError::Runtime(Error::Kernel(-14)));
        }
        Ok(self.changes.pop_front())
    }
}
fn source(model: &Model) -> Source {
    Source::new(source::Configuration {
        epoch: EPOCH,
        policy_pid: POLICY,
        request: send(model.requests[0]),
        response: recv(model.responses[0]),
    })
    .unwrap()
}
/// A whole start or recovery, with one answer of the policy for each SYNC.
fn synced(model: &mut Model, source: &mut Source, raw: &mut Raw, now: u64, epoch: u64) {
    for wanted in [
        // The reset ended at once, so there was no time in which only USB worked.
        Progress::Pending,
        Progress::Ready { raw_epoch: epoch },
    ] {
        for _ in 0..2 {
            assert_eq!(
                source.step(now, raw, &mut model.ports[0]),
                Ok(Progress::Pending)
            );
        }
        model.step();
        assert_eq!(source.step(now, raw, &mut model.ports[0]), Ok(wanted));
    }
}
fn ready(model: &mut Model, source: &mut Source, raw: &mut Raw) {
    synced(model, source, raw, 3, 1);
}
/// One exchange with a policy that answers late.
fn late(
    m: &mut Model,
    s: &mut Source,
    raw: &mut Raw,
    now: &mut u64,
) -> Result<Progress, source::Fatal> {
    *now += 1;
    assert_eq!(s.step(*now, raw, &mut m.ports[0]), Ok(Progress::Pending));
    for _ in 0..150 {
        *now += 1;
        let polls = raw.polls;
        assert_eq!(s.step(*now, raw, &mut m.ports[0]), Ok(Progress::Pending));
        if raw.waiting {
            // The driver gives a device 64 ticks for a step, so this goes on.
            assert_eq!(raw.polls, polls + 1);
            assert_eq!(s.wait_plan(*now + 1).unwrap(), source::wait::Action::Run);
        }
    }
    m.step();
    s.step(*now, raw, &mut m.ports[0])
}
fn usb_works_during_a_ps2_reset_impl() {
    let mut m = Model::new();
    let mut s = source(&m);
    let mut raw = Raw {
        waiting: true,
        without_usb: true,
        ..Raw::default()
    };
    let mut now = 0;
    let pending = Ok(Progress::Pending);
    assert_eq!(late(&mut m, &mut s, &mut raw, &mut now), pending);
    // Nothing gives input yet, and the service does not say that something does.
    assert_eq!(s.step(now, &mut raw, &mut m.ports[0]), pending);
    assert_eq!(
        s.wait_plan(now).unwrap(),
        source::wait::Action::Park(source::wait::Plan::until(now + 1).unwrap())
    );
    assert_eq!(s.wait_plan(now + 1).unwrap(), source::wait::Action::Run);
    raw.without_usb = false;
    let open = |ticket| Ok(Progress::Open { ticket });
    assert_eq!(s.step(now, &mut raw, &mut m.ports[0]), open(1));
    assert_eq!(s.step(now, &mut raw, &mut m.ports[0]), pending);
    assert_eq!(
        s.wait_plan(now).unwrap(),
        source::wait::Action::Park(source::wait::Plan::until(now + 1).unwrap())
    );
    assert_eq!(s.wait_plan(now + 1).unwrap(), source::wait::Action::Run);
    let accepted = Ok(Progress::SampleAccepted);
    raw.changes.push_back([1, 4, 1, 0]);
    assert_eq!(late(&mut m, &mut s, &mut raw, &mut now), accepted);
    // No sample of PS/2 is read or accepted before its own reset is done.
    assert_eq!(raw.reads, 0);
    assert!(!m.policy.core().is_online());
    // The reset can end during an exchange, and is asked for no more after that.
    raw.changes.push_back([1, 4, 0, 0]);
    s.step(now, &mut raw, &mut m.ports[0]).unwrap();
    raw.waiting = false;
    s.step(now, &mut raw, &mut m.ports[0]).unwrap();
    let polls = raw.polls;
    m.step();
    assert_eq!(s.step(now, &mut raw, &mut m.ports[0]), accepted);
    let ready = Ok(Progress::Ready { raw_epoch: 1 });
    assert_eq!(late(&mut m, &mut s, &mut raw, &mut now), ready);
    assert_eq!(raw.polls, polls);
    assert!(m.policy.core().is_online());
    // The controller fails later: USB goes on while it is reset again.
    raw.samples.push_back(Ok(Some(Sample {
        epoch: 1,
        sequence: 1,
        status: 0x81,
        byte: 0x1e,
    })));
    let failed = Ok(Progress::Recovering { reason: 13 });
    assert_eq!(late(&mut m, &mut s, &mut raw, &mut now), failed);
    raw.waiting = true;
    assert_eq!(late(&mut m, &mut s, &mut raw, &mut now), pending);
    let second = now;
    // Loss is not a working device. A movement counts even if the queue never empties.
    for release in [[1, 4, 0, 0], [2, 0, 0, 0], [4, 0, 0, 0]] {
        raw.changes.push_back(release);
        assert_eq!(late(&mut m, &mut s, &mut raw, &mut now), accepted);
    }
    raw.changes.push_back([3, 1, 0, 0]);
    assert_eq!(s.step(now, &mut raw, &mut m.ports[0]), open(2));
    // USB input without end does not take the end of the reset away.
    let mut accepted = 0;
    let end = loop {
        raw.changes.push_back([3, 1, 0, 0]);
        now += 1;
        match s.step(now, &mut raw, &mut m.ports[0]) {
            Ok(Progress::SampleAccepted) => accepted += 1,
            Ok(_) => m.step(),
            Err(error) => break error,
        }
    };
    assert_eq!(end, source::Fatal::Deadline);
    assert!(accepted > 100 && now - second <= source::RESET_TICKS);
}
fn usb_changes_go_through_after_waiting_samples_impl() {
    let mut m = Model::new();
    let mut s = source(&m);
    let mut raw = Raw::default();
    ready(&mut m, &mut s, &mut raw);
    let mut now = 3;
    let mut send = |m: &mut Model, raw: &mut Raw| {
        for _ in 0..2 {
            now += 1;
            assert_eq!(s.step(now, raw, &mut m.ports[0]), Ok(Progress::Pending));
        }
        m.step();
        now += 1;
        s.step(now, raw, &mut m.ports[0])
    };
    raw.changes.extend([[1, 4, 1, 0], [9, 9, 9, 9]]);
    raw.samples.push_back(Ok(Some(Sample {
        epoch: 1,
        sequence: 1,
        status: 1,
        byte: 0x1e,
    })));
    assert_eq!(send(&mut m, &mut raw), Ok(Progress::SampleAccepted));
    assert_eq!(raw.changes.len(), 2);
    assert_eq!(send(&mut m, &mut raw), Ok(Progress::SampleAccepted));
    assert_eq!(raw.changes.len(), 1);
    // The kernel never gives this one, and the service does not accept it.
    assert_eq!(send(&mut m, &mut raw), Ok(Progress::Pending));
}
fn no_request_replay_while_real_reply_waits_impl() {
    let mut m = Model::new();
    let mut s = source(&m);
    let mut raw = Raw::default();
    ready(&mut m, &mut s, &mut raw);
    raw.samples.push_back(Ok(Some(Sample {
        epoch: 1,
        sequence: 1,
        status: 1,
        byte: 0x1e,
    })));
    assert_eq!(s.step(4, &mut raw, &mut m.ports[0]), Ok(Progress::Pending));
    assert_eq!(s.step(5, &mut raw, &mut m.ports[0]), Ok(Progress::Pending));
    let sends = m.ports[0].sends;
    for now in 6..40 {
        assert_eq!(
            s.step(now, &mut raw, &mut m.ports[0]),
            Ok(Progress::Pending)
        );
    }
    assert_eq!(m.ports[0].sends, sends);
    assert_eq!(raw.reads, 1);
    m.step();
    assert_eq!(
        s.step(40, &mut raw, &mut m.ports[0]),
        Ok(Progress::SampleAccepted)
    );
    assert_eq!(m.policy.counts().handled, 3);
    assert_eq!(s.counts().samples_acked, 1);
}
fn real_send_again_retains_same_source_request_without_reading_samples_impl() {
    let mut m = Model::new();
    let mut s = source(&m);
    let mut raw = Raw::default();
    let filler = Outgoing::new(1, &[]).unwrap();
    for _ in 0..capability_core::QUEUE_CAPACITY {
        m.ports[0].send(send(m.requests[0]), &filler).unwrap();
    }
    assert!(m.ports[0]
        .send(send(m.requests[0]), &filler)
        .unwrap_err()
        .is_again());
    s.step(0, &mut raw, &mut m.ports[0]).unwrap();
    assert_eq!(s.step(2, &mut raw, &mut m.ports[0]), Ok(Progress::Pending));
    assert_eq!(s.counts().send_again, 1);
    assert_eq!(raw.reads, 0);
    for _ in 0..capability_core::QUEUE_CAPACITY {
        m.step();
    }
    s.step(3, &mut raw, &mut m.ports[0]).unwrap();
    m.step();
    assert_eq!(s.step(4, &mut raw, &mut m.ports[0]), Ok(Progress::Pending));
    assert_eq!(m.policy.counts().handled, 1);
    assert_eq!(s.counts().sync_acked, 0);
}
fn physical_error_ack_requires_real_reset_and_monotone_inp1_ids_impl() {
    let mut m = Model::new();
    let mut s = source(&m);
    let mut raw = Raw::default();
    ready(&mut m, &mut s, &mut raw);
    raw.samples.push_back(Ok(Some(Sample {
        epoch: 1,
        sequence: 1,
        status: 0x81,
        byte: 0x1e,
    })));
    s.step(4, &mut raw, &mut m.ports[0]).unwrap();
    s.step(5, &mut raw, &mut m.ports[0]).unwrap();
    m.step();
    assert_eq!(
        s.step(6, &mut raw, &mut m.ports[0]),
        Ok(Progress::Recovering { reason: 13 })
    );
    assert!(!m.policy.core().is_online());
    synced(&mut m, &mut s, &mut raw, 10, 2);
    assert_eq!(s.counts().sync_acked, 2);
    assert_eq!(m.policy.counts().handled, 4); // Error sample was not a successful handle.
    assert_eq!(m.policy.counts().rejected, 1);
}
fn raw_loss_and_native_clock_deadline_are_terminal_without_fake_sync_impl() {
    let mut m = Model::new();
    let mut s = source(&m);
    let mut raw = Raw::default();
    ready(&mut m, &mut s, &mut raw);
    raw.samples.push_back(Err(RawError::SequenceLost));
    let sends = m.ports[0].sends;
    assert_eq!(
        s.step(4, &mut raw, &mut m.ports[0]),
        Err(source::Fatal::Raw(RawError::SequenceLost))
    );
    assert!(s.step(5, &mut raw, &mut m.ports[0]).is_err());
    assert_eq!(m.ports[0].sends, sends);
    assert_eq!(raw.resets, 1);
    let mut s = source(&m);
    let mut raw = Raw::default();
    s.step(0, &mut raw, &mut m.ports[0]).unwrap();
    assert_eq!(
        s.step(202, &mut raw, &mut m.ports[0]),
        Err(source::Fatal::Deadline)
    );
}
fn pending_peek_survives_backpressure_and_focus_replaces_stale_reply_impl() {
    let mut m = Model::new();
    m.start();
    m.sample(2, 1, 0x1e);
    assert_eq!(m.policy.core().queued(), 1);
    let filler = Outgoing::new(1, &[]).unwrap();
    for _ in 0..capability_core::QUEUE_CAPACITY {
        m.policy_io.send(send(m.reply_send[3]), &filler).unwrap();
    }
    m.ports[3]
        .send(send(m.requests[3]), &request(Operation::Peek, 1, 0))
        .unwrap();
    m.step();
    assert_eq!(m.policy.core().queued(), 1);
    assert_eq!(m.policy.counts().reply_again, 1);
    let response = m.call(1, request(Operation::Focus, 2, 202));
    assert_eq!(number(response.payload(), 24), 0);
    assert_eq!(m.policy.core().focus().unwrap().owner().identity(), 202);
    assert_eq!(m.policy.counts().stale, 1);
    for _ in 0..capability_core::QUEUE_CAPACITY {
        m.ports[3].receive(recv(m.responses[3])).unwrap();
    }
    m.step();
    let negative = m.ports[3].receive(recv(m.responses[3])).unwrap();
    assert_eq!(negative.sender(), POLICY);
    assert_eq!(number(negative.payload(), 24), 8);
    assert_eq!(number(negative.payload(), 8), 1);
    let cancel = m.call(3, request(Operation::Peek, 2, 0));
    assert_eq!(cancel.payload()[40], 3);
}
fn pipelined_app_cannot_overwrite_pending_or_mutate_protected_routes_impl() {
    let mut m = Model::new();
    m.start();
    let filler = Outgoing::new(1, &[]).unwrap();
    for _ in 0..capability_core::QUEUE_CAPACITY {
        m.policy_io.send(send(m.reply_send[3]), &filler).unwrap();
    }
    m.ports[3]
        .send(send(m.requests[3]), &request(Operation::Peek, 1, 0))
        .unwrap();
    m.step();
    let handled = m.policy.counts().handled;
    m.ports[3]
        .send(send(m.requests[3]), &request(Operation::Focus, 2, 202))
        .unwrap();
    m.call(2, request(Operation::SourceDead, 1, 0));
    assert_eq!(m.policy.counts().pipelined, 1);
    assert_eq!(m.policy.counts().handled, handled + 1);
    assert!(!m.policy.core().is_online());
    for _ in 0..capability_core::QUEUE_CAPACITY {
        m.ports[3].receive(recv(m.responses[3])).unwrap();
    }
    m.step();
    let original = m.ports[3].receive(recv(m.responses[3])).unwrap();
    assert_eq!(number(original.payload(), 8), 1);
}
fn policy_state_is_bounded_and_checks_all_four_actual_recv_rights_impl() {
    let mut m = Model::new();
    m.step();
    assert!(m.policy.receive_rights_checked());
    assert!(std::mem::size_of::<Policy>() < 16384);
    assert!(std::mem::size_of::<Source>() < 1024);
}
fn actual_wrong_sender_on_source_ingress_cannot_initialize_input_impl() {
    let mut m = Model::new();
    let grant = m
        .engine
        .borrow_mut()
        .bootstrap_delegate(POLICY, m.ingress[0], 4, SEND)
        .unwrap();
    m.ports[3]
        .send(send(grant), &request(Operation::Sync, 1, 1))
        .unwrap();
    m.step();
    assert!(!m.policy.core().is_online());
    assert_eq!(m.policy.counts().handled, 0);
    assert_eq!(m.policy.counts().rejected, 1);
}
fn unexpected_actual_delegated_caps_are_closed_once_without_core_mutation_impl() {
    let mut m = Model::new();
    let mut outgoing = request(Operation::Peek, 1, 0);
    for _ in 0..2 {
        let raw = m.engine.borrow_mut().create_endpoint(4).unwrap();
        outgoing
            .push_cap(Capability {
                handle: Handle::from_raw(raw).unwrap(),
                rights: Rights::SEND,
            })
            .unwrap();
    }
    m.ports[3].send(send(m.requests[3]), &outgoing).unwrap();
    m.step();
    assert_eq!(m.policy_io.closed.len(), 2);
    assert_ne!(m.policy_io.closed[0], m.policy_io.closed[1]);
    assert_eq!(m.policy.counts().handled, 0);
    assert_eq!(m.policy.counts().rejected, 1);
    for &raw in &m.policy_io.closed {
        assert_eq!(
            m.engine.borrow_mut().close(POLICY, raw),
            Err(capability_core::Error::BadHandle)
        );
    }
    // Reusing ID1 is valid: rejected delegated caps never reached core.handle.
    let reply = m.call(3, request(Operation::Peek, 1, 0));
    assert_eq!(number(reply.payload(), 24), 1);
}
fn canonical_ack_from_wrong_kernel_sender_cannot_report_source_ready_impl() {
    let mut m = Model::new();
    let mut s = source(&m);
    let mut raw = Raw::default();
    s.step(0, &mut raw, &mut m.ports[0]).unwrap();
    s.step(1, &mut raw, &mut m.ports[0]).unwrap();
    s.step(2, &mut raw, &mut m.ports[0]).unwrap();
    let grant = m
        .engine
        .borrow_mut()
        .bootstrap_delegate(1, m.responses[0], 6, SEND)
        .unwrap();
    let mut body = Request {
        operation: Operation::Sync,
        id: 1,
        epoch: EPOCH,
        arg0: 0,
        arg1: 0,
    }
    .encode();
    body[6..8].copy_from_slice(&(wire::REPLY | Operation::Sync as u16).to_le_bytes());
    let outgoing = Outgoing::new(wire::TAG, &body).unwrap();
    m.engine
        .borrow_mut()
        .send(6, grant, &Message::decode(outgoing.as_bytes()).unwrap())
        .unwrap();
    assert_eq!(
        s.step(3, &mut raw, &mut m.ports[0]),
        Err(source::Fatal::Protocol)
    );
    assert_eq!(s.counts().sync_acked, 0);
    assert_eq!(raw.reads, 0);
}
macro_rules! scenario {
    ($name:ident,$body:ident) => {
        #[test]
        fn $name() {
            std::thread::Builder::new()
                .stack_size(16 * 1024 * 1024)
                .spawn($body)
                .unwrap()
                .join()
                .unwrap();
        }
    };
}
scenario!(
    no_request_replay_while_real_reply_waits,
    no_request_replay_while_real_reply_waits_impl
);
scenario!(
    real_send_again_retains_same_source_request_without_reading_samples,
    real_send_again_retains_same_source_request_without_reading_samples_impl
);
scenario!(
    physical_error_ack_requires_real_reset_and_monotone_inp1_ids,
    physical_error_ack_requires_real_reset_and_monotone_inp1_ids_impl
);
scenario!(
    raw_loss_and_native_clock_deadline_are_terminal_without_fake_sync,
    raw_loss_and_native_clock_deadline_are_terminal_without_fake_sync_impl
);
scenario!(
    pending_peek_survives_backpressure_and_focus_replaces_stale_reply,
    pending_peek_survives_backpressure_and_focus_replaces_stale_reply_impl
);
scenario!(
    pipelined_app_cannot_overwrite_pending_or_mutate_protected_routes,
    pipelined_app_cannot_overwrite_pending_or_mutate_protected_routes_impl
);
scenario!(
    policy_state_is_bounded_and_checks_all_four_actual_recv_rights,
    policy_state_is_bounded_and_checks_all_four_actual_recv_rights_impl
);
scenario!(
    actual_wrong_sender_on_source_ingress_cannot_initialize_input,
    actual_wrong_sender_on_source_ingress_cannot_initialize_input_impl
);
scenario!(
    unexpected_actual_delegated_caps_are_closed_once_without_core_mutation,
    unexpected_actual_delegated_caps_are_closed_once_without_core_mutation_impl
);
scenario!(
    canonical_ack_from_wrong_kernel_sender_cannot_report_source_ready,
    canonical_ack_from_wrong_kernel_sender_cannot_report_source_ready_impl
);
scenario!(
    usb_changes_go_through_after_waiting_samples,
    usb_changes_go_through_after_waiting_samples_impl
);
scenario!(
    usb_works_during_a_ps2_reset,
    usb_works_during_a_ps2_reset_impl
);

// One fixed-time pump includes real capability IPC and never advances the clock for us.
fn pump(m: &mut Model, s: &mut Source, raw: &mut Raw, now: u64) {
    for _ in 0..8 {
        s.step(now, raw, &mut m.ports[0]).unwrap();
        m.step();
    }
}
fn absent_ps2_retries_in_the_same_session_without_cancelling_usb_impl() {
    for without_usb in [true, false] {
        let mut m = Model::new();
        let mut s = source(&m);
        let mut raw = Raw {
            absent: true,
            without_usb,
            ..Raw::default()
        };
        pump(&mut m, &mut s, &mut raw, 0);
        assert_eq!(raw.resets, 1);
        assert_eq!(s.counts().sync_acked, 0);
        assert!(!m.policy.core().is_online());
        // Focus exists throughout the same source session, including no-keyboard intervals.
        assert_eq!(
            number(m.call(1, request(Operation::Focus, 1, 101)).payload(), 24),
            0
        );
        if !without_usb {
            raw.changes.push_back([1, 4, 1, 0]); // Hold USB A across all attempts.
            pump(&mut m, &mut s, &mut raw, 0);
        }
        for attempt in 1..=3 {
            let due = attempt * source::RESET_TICKS;
            let polls = raw.polls;
            for tick in [due - 1, due - 1, due - 1] {
                pump(&mut m, &mut s, &mut raw, tick);
                assert_eq!(raw.resets, attempt);
                assert_eq!(raw.polls, polls, "quiet interval does not poll ports");
                assert_eq!(
                    s.wait_plan(tick).unwrap(),
                    source::wait::Action::Park(source::wait::Plan::until(tick + 1).unwrap())
                );
                assert_eq!(raw.reads, 0, "absent PS/2 has no sample stream");
            }
            // Every absent attempt has a full quiet interval; it is not just one third try.
            raw.waiting = true;
            pump(&mut m, &mut s, &mut raw, due);
            assert_eq!(raw.resets, attempt + 1);
            if !without_usb {
                let accepted = s.counts().samples_acked;
                raw.changes.push_back([1, 4, 1, 0]); // Real USB IPC continues during reset.
                pump(&mut m, &mut s, &mut raw, due);
                assert_eq!(s.counts().samples_acked, accepted + 1);
            }
            raw.waiting = false;
            pump(&mut m, &mut s, &mut raw, due);
            assert_eq!(s.counts().sync_acked, 0);
            assert!(!m.policy.core().is_online());
            assert_eq!(m.policy.core().focus().unwrap().owner().identity(), 101);
        }
        // A later actual reset succeeds, with a new ticket/epoch, without a new service.
        raw.absent = false;
        let now = 4 * source::RESET_TICKS;
        pump(&mut m, &mut s, &mut raw, now);
        assert_eq!(raw.resets, 5);
        assert_eq!((s.counts().reset_ready, s.counts().sync_acked), (1, 1));
        assert!(m.policy.core().is_online());
        if !without_usb {
            // First USB press must still be held: recovery must not inject a Cancel or
            // turn this second make into a fresh press.
            raw.changes.push_back([1, 4, 1, 0]);
            pump(&mut m, &mut s, &mut raw, now);
            let first = m.call(3, request(Operation::Peek, 1, 0));
            assert_eq!((first.payload()[40], first.payload()[41]), (1, 1));
            m.call(3, request(Operation::Ack, 2, number(first.payload(), 48)));
            let next = m.call(3, request(Operation::Peek, 3, 0));
            assert_eq!(number(next.payload(), 24), 1); // Duplicate USB make is suppressed.
            assert_eq!(next.payload()[40], 0);
            raw.changes.push_back([1, 4, 0, 0]);
            pump(&mut m, &mut s, &mut raw, now);
            let release = m.call(3, request(Operation::Peek, 5, 0));
            assert_eq!((release.payload()[40], release.payload()[41]), (1, 3));
            m.call(3, request(Operation::Ack, 6, number(release.payload(), 48)));
        }
        raw.samples.push_back(Ok(Some(Sample {
            epoch: 5,
            sequence: 1,
            status: 1,
            byte: 0x30,
        })));
        pump(&mut m, &mut s, &mut raw, now);
        let key = m.call(
            3,
            request(Operation::Peek, if without_usb { 1 } else { 7 }, 0),
        );
        assert_eq!((key.payload()[40], key.payload()[41]), (1, 1));
        assert_eq!(s.counts().samples_read, 1);
        // Clock rollback is terminal and cannot start another hardware attempt.
        assert_eq!(
            s.step(now - 1, &mut raw, &mut m.ports[0]),
            Err(source::Fatal::Clock)
        );
        assert_eq!(raw.resets, 5);
    }
}
fn absent_ps2_refuses_old_ticket_or_epoch_impl() {
    for old_ticket in [true, false] {
        let mut m = Model::new();
        let mut s = source(&m);
        let mut raw = Raw {
            absent: true,
            ..Raw::default()
        };
        pump(&mut m, &mut s, &mut raw, 0);
        raw.old_ticket = old_ticket;
        raw.old_epoch = !old_ticket;
        assert_eq!(
            s.step(source::RESET_TICKS, &mut raw, &mut m.ports[0]),
            Err(source::Fatal::Protocol)
        );
        assert_eq!(s.counts().reset_ready, 0);
        assert!(!m.policy.core().is_online());
        assert_eq!(raw.reads, 0);
    }
    for (status, byte) in [(1, 0xfa), (1, 0xaa), (0x21, 0x09), (1, 0x1e)] {
        let mut m = Model::new();
        let mut s = source(&m);
        let mut raw = Raw {
            absent: true,
            ..Raw::default()
        };
        pump(&mut m, &mut s, &mut raw, 0);
        raw.samples.push_back(Ok(Some(Sample {
            epoch: 1,
            sequence: 1,
            status,
            byte,
        })));
        pump(&mut m, &mut s, &mut raw, source::RESET_TICKS - 1);
        assert_eq!(raw.reads, 0);
        assert_eq!(raw.samples.len(), 1);
        raw.absent = false;
        // Even a faulty adapter returning an old sample cannot inject it into the new stream.
        let mut failed = false;
        for _ in 0..8 {
            match s.step(source::RESET_TICKS, &mut raw, &mut m.ports[0]) {
                Err(source::Fatal::Protocol) => {
                    failed = true;
                    break;
                }
                Ok(_) => m.step(),
                other => panic!("unexpected result: {other:?}"),
            }
        }
        assert!(failed);
        assert_eq!(s.counts().samples_read, 0);
    }
}
scenario!(
    absent_ps2_retries_in_the_same_session_without_cancelling_usb,
    absent_ps2_retries_in_the_same_session_without_cancelling_usb_impl
);
scenario!(
    absent_ps2_refuses_old_ticket_or_epoch,
    absent_ps2_refuses_old_ticket_or_epoch_impl
);

fn absent_broker_registers_once_without_claiming_keyboard_impl() {
    for late_usb in [false, true] {
        let mut m = Model::new();
        let mut s = source(&m);
        let mut raw = Raw {
            waiting: true,
            absent: true,
            without_usb: true,
            ..Raw::default()
        };
        let mut degraded = 0;
        let mut open = 0;
        let mut registered_at = None;
        for _ in 0..8 {
            let progress = s.step(0, &mut raw, &mut m.ports[0]).unwrap();
            assert!(!matches!(
                progress,
                Progress::Degraded { .. } | Progress::Ready { .. } | Progress::Open { .. }
            ));
            m.step();
        }
        raw.waiting = false;
        for cycle in 0..=16 {
            let now = 1 + cycle * source::RESET_TICKS;
            if cycle == 1 && late_usb {
                raw.without_usb = false;
            }
            for _ in 0..8 {
                let progress = s.step(now, &mut raw, &mut m.ports[0]).unwrap();
                match progress {
                    Progress::Degraded { ticket } => {
                        assert_eq!(ticket, 1);
                        degraded += 1;
                        registered_at.get_or_insert(now);
                    }
                    Progress::Open { .. } => {
                        assert!(late_usb && cycle >= 1);
                        open += 1;
                        registered_at.get_or_insert(now);
                    }
                    Progress::Ready { .. } => panic!("absent keyboard was reported ready"),
                    _ => {}
                }
                m.step();
            }
            if cycle == 0 {
                assert_eq!(
                    degraded, 1,
                    "completed absence must end initial registry waiting"
                );
                assert_eq!(registered_at, Some(1));
                assert!(registered_at.unwrap() <= source::EXCHANGE_TICKS);
                assert_eq!(
                    number(m.call(1, request(Operation::Focus, 1, 101)).payload(), 24),
                    0
                );
            }
            if late_usb && cycle >= 1 {
                raw.changes.push_back([1, 4, 1, 0]); // held USB A, duplicates stay suppressed
                pump(&mut m, &mut s, &mut raw, now);
            }
            assert_eq!(degraded, 1);
            assert_eq!(raw.resets, cycle + 1);
            assert_eq!(
                (
                    s.counts().reset_ready,
                    s.counts().sync_acked,
                    s.counts().samples_read
                ),
                (0, 0, 0)
            );
            assert!(!m.policy.core().is_online());
            assert_eq!(m.policy.core().focus().unwrap().owner().identity(), 101);
        }
        assert_eq!(open, u64::from(late_usb));
        if late_usb {
            let event = m.call(3, request(Operation::Peek, 1, 0));
            assert_eq!((event.payload()[40], event.payload()[41]), (1, 1));
            m.call(3, request(Operation::Ack, 2, number(event.payload(), 48)));
            raw.changes.push_back([1, 4, 0, 0]);
            pump(&mut m, &mut s, &mut raw, 1 + 16 * source::RESET_TICKS);
            let release = m.call(3, request(Operation::Peek, 3, 0));
            assert_eq!((release.payload()[40], release.payload()[41]), (1, 3));
        }
    }
}
scenario!(
    absent_broker_registers_once_without_claiming_keyboard,
    absent_broker_registers_once_without_claiming_keyboard_impl
);

/// Both input processes with the rules of the kernel, one turn each.
fn turn(m: &mut Model, s: &mut Source, raw: &mut Raw, k: &mut kernel_core::console::Console) {
    use kernel_core::console::Input;
    use nieuw_os_sdk_runtime::console::Console;
    // The screen is blank at once here.
    k.blanked(k.number());
    if let Some(number) = s.console(Console::from_word(k.word())) {
        k.cleaned(Input::Source, number);
    }
    // Three turns in a tick.
    raw.turns += 1;
    s.step(3 + raw.turns / 3, raw, &mut m.ports[0]).unwrap();
    if let Some(number) = m.policy.console(Console::from_word(k.word())).unwrap() {
        k.cleaned(Input::Policy, number);
    }
    m.step();
    if m.policy.take_attention() {
        k.ask_attention();
    }
}
fn a_change_of_the_console_loses_no_held_key_and_brings_none_to_the_other_side_impl() {
    use kernel_core::console::{Console, Side};
    const DOWN: [u8; 4] = [1, 4, 1, 0];
    const UP: [u8; 4] = [1, 4, 0, 0];
    // The change comes after every number of turns, so at every step of an exchange.
    for before in 0..40 {
        let mut m = Model::new();
        m.policy = core::mem::replace(&mut m.policy, Model::new().policy)
            .with_entry(202)
            .unwrap();
        let mut s = source(&m);
        let mut raw = Raw::default();
        let mut k = Console::new();
        k.entry_runs(true, 0).unwrap();
        let mut changes = VecDeque::from([DOWN]);
        for _ in 0..before {
            turn(&mut m, &mut s, &mut raw, &mut k);
            raw.changes
                .extend(changes.pop_front().filter(|_| k.may_talk(Side::Entry)));
        }
        k.session_opened(0).unwrap();
        let answered = (0..40)
            .position(|_| {
                turn(&mut m, &mut s, &mut raw, &mut k);
                k.may_talk(Side::Desktop)
            })
            .expect("both processes answer");
        assert!(answered < 20, "{before}: {answered}");
        assert_eq!(m.policy.core().queued(), 0);
        // The desktop chooses itself; what is still held stays silent.
        let focus = number(m.policy_focus().payload(), 24);
        assert_eq!(focus, 0, "{before}");
        raw.changes.push_back(UP);
        for _ in 0..10 {
            turn(&mut m, &mut s, &mut raw, &mut k);
        }
        assert_eq!(m.policy.core().queued(), 0, "{before}");
        raw.changes.push_back(DOWN);
        for _ in 0..10 {
            turn(&mut m, &mut s, &mut raw, &mut k);
        }
        assert_eq!(m.policy.core().queued(), 1, "{before}");
    }
}
impl Model {
    /// The compositor chooses the first client. Turns of the source come in between.
    fn policy_focus(&mut self) -> Received {
        self.call(1, request(Operation::Focus, 1, 101))
    }
}
scenario!(
    a_change_of_the_console_loses_no_held_key_and_brings_none_to_the_other_side,
    a_change_of_the_console_loses_no_held_key_and_brings_none_to_the_other_side_impl
);

fn nothing_is_read_before_both_processes_are_clean_impl() {
    use nieuw_os_sdk_runtime::console::Console;
    let mut m = Model::new();
    let mut s = source(&m);
    let mut raw = Raw::default();
    let state = |number, source_clean, clean| Console {
        number,
        entry: true,
        source_clean,
        clean,
    };
    assert_eq!(s.console(state(1, true, true)), None);
    // A key that is still in the controller comes with one of the next ticks.
    for now in [3, 4] {
        pump(&mut m, &mut s, &mut raw, now);
        assert_eq!(s.console(state(1, true, true)), None);
    }
    pump(&mut m, &mut s, &mut raw, 5);
    assert_eq!(s.console(state(1, true, true)), Some(1));
    raw.changes.push_back([1, 4, 1, 0]);
    for clean in [false, true] {
        assert_eq!(s.console(state(1, true, clean)), None);
        pump(&mut m, &mut s, &mut raw, 5);
        assert_eq!(raw.changes.is_empty(), clean);
    }
    // A hand that never stops moving the mouse does not hold a change up for ever.
    assert_eq!(s.console(state(2, false, false)), None);
    raw.changes
        .extend((0..=source::DRAIN).map(|_| [3, 1, 1, 0]));
    for _ in 0..source::DRAIN {
        pump(&mut m, &mut s, &mut raw, 5);
    }
    assert_eq!(s.console(state(2, false, false)), Some(2));
    assert_eq!(raw.changes.len(), 1);
    // Neither does a pad on the other port, and it cannot hide a key that USB still has.
    raw.changes.clear();
    assert_eq!(s.console(state(3, false, false)), None);
    raw.changes.push_back([1, 4, 1, 0]);
    raw.samples
        .extend((1..=u64::from(source::DRAIN) + 1).map(|sequence| {
            Ok(Some(Sample {
                epoch: 1,
                sequence,
                status: 0x21,
                byte: 0x08,
            }))
        }));
    for _ in 0..source::DRAIN {
        pump(&mut m, &mut s, &mut raw, 5);
        if s.console(state(3, false, false)).is_some() {
            break;
        }
    }
    assert!(raw.changes.is_empty() && !raw.samples.is_empty());
}
scenario!(
    nothing_is_read_before_both_processes_are_clean,
    nothing_is_read_before_both_processes_are_clean_impl
);
