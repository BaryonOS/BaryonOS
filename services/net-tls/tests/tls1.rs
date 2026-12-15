//! TLS1 service rows of docs/implementation/N03-NATIVE-TRANSPORT.md, with a
//! scripted link in place of Rustls over NET1 (host evidence only).
#![cfg(feature = "p3-test")]

use nieuw_os_net_tls::profile::{p3::PeerPin, Refusal};
use nieuw_os_net_tls::tls1::{
    Authorised, ConnState, Connector, Link, LinkEnd, Policy, Received, Request, Service, Status,
    Token, HEADER, MAX_PLAINTEXT, SIZE,
};
use std::{cell::RefCell, collections::BTreeMap, num::NonZeroU64, rc::Rc};

const A: u64 = 11;
const B: u64 = 12;

fn nz(value: u64) -> NonZeroU64 {
    NonZeroU64::new(value).unwrap()
}

fn pin(generation: u64) -> PeerPin {
    PeerPin::new(nz(generation), [7; 32])
}

#[derive(Default)]
struct World {
    peers: BTreeMap<u64, Authorised>,
    handshake_ok: bool,
    gate_ok: bool,
    connects: usize,
    sends: Vec<Vec<u8>>,
    next_send: Option<LinkEnd>,
    send_report: Option<usize>,
    next_receive: Option<Result<Received, LinkEnd>>,
    close_notify: usize,
    during_connect: Option<fn(&mut World)>,
}

type Shared = Rc<RefCell<World>>;

struct FakeLink(Shared);

impl Link for FakeLink {
    fn gate(&self, _: PeerPin) -> Result<(), Refusal> {
        self.0.borrow().gate_ok.then_some(()).ok_or(Refusal::Peer)
    }
    fn send(&mut self, plaintext: &[u8]) -> Result<usize, LinkEnd> {
        let mut world = self.0.borrow_mut();
        world.sends.push(plaintext.to_vec());
        if let Some(reported) = world.send_report.take() {
            return Ok(reported);
        }
        world.next_send.take().map_or(Ok(plaintext.len()), Err)
    }
    fn receive(&mut self, out: &mut [u8]) -> Result<Received, LinkEnd> {
        out[0] = 0x5a;
        self.0
            .borrow_mut()
            .next_receive
            .take()
            .unwrap_or(Ok(Received::Data(1)))
    }
    fn close_notify(&mut self) {
        self.0.borrow_mut().close_notify += 1;
    }
}

struct FakeConnector(Shared);

impl Connector for FakeConnector {
    type Link = FakeLink;
    fn connect(&mut self, _: NonZeroU64, _: &Authorised) -> Option<FakeLink> {
        let mut world = self.0.borrow_mut();
        world.connects += 1;
        if let Some(change) = world.during_connect.take() {
            change(&mut world);
        }
        world.handshake_ok.then(|| FakeLink(self.0.clone()))
    }
}

struct FakePolicy(Shared);

impl Policy for FakePolicy {
    fn current(&self, record: NonZeroU64) -> Option<Authorised> {
        self.0.borrow().peers.get(&record.get()).copied()
    }
}

fn world() -> Shared {
    let mut world = World {
        handshake_ok: true,
        gate_ok: true,
        ..World::default()
    };
    world.peers.insert(
        1,
        Authorised {
            role: 2,
            pin: pin(1),
        },
    );
    world.peers.insert(
        2,
        Authorised {
            role: 2,
            pin: pin(1),
        },
    );
    Rc::new(RefCell::new(world))
}

fn service(world: &Shared, epoch: u64, capacity: usize) -> Service<FakeConnector, FakePolicy> {
    Service::new(
        nz(epoch),
        &[A, B],
        capacity,
        FakeConnector(world.clone()),
        FakePolicy(world.clone()),
    )
}

#[test]
fn open_returns_the_remote_principal_and_carries_data() {
    let w = world();
    let mut s = service(&w, 1, 2);
    let (token, principal) = s.open(A, nz(1)).unwrap();
    assert_eq!(principal.peer_record, nz(1));
    assert_eq!((principal.role, principal.generation), (2, nz(1)));
    assert_eq!(principal.leaf_spki_sha256, [7; 32]);
    assert_eq!(s.send(A, token, b"hi"), Ok(2));
    let mut out = [0; 4];
    assert_eq!(s.receive(A, token, &mut out), Ok(Received::Data(1)));
    assert_eq!(s.state(A, token), Ok(ConnState::Open));
}

#[test]
fn handshake_random_time_or_resolver_refusal_refuses_open_without_a_slot() {
    let w = world();
    let mut s = service(&w, 1, 1);
    w.borrow_mut().handshake_ok = false;
    assert_eq!(s.open(A, nz(1)), Err(Status::Refused));
    w.borrow_mut().handshake_ok = true;
    assert!(s.open(A, nz(1)).is_ok(), "the refused open used no slot");
}

#[test]
fn a_failed_peer_gate_refuses_open() {
    let w = world();
    let mut s = service(&w, 1, 1);
    w.borrow_mut().gate_ok = false;
    assert_eq!(s.open(A, nz(1)), Err(Status::Refused));
    assert!(w.borrow().sends.is_empty());
}

#[test]
fn a_revoked_peer_record_is_refused_before_any_handshake() {
    let w = world();
    let mut s = service(&w, 1, 1);
    w.borrow_mut().peers.remove(&1);
    assert_eq!(s.open(A, nz(1)), Err(Status::Revoked));
    assert_eq!(w.borrow().connects, 0);
}

#[test]
fn a_policy_change_during_the_handshake_refuses_open_without_a_slot() {
    let w = world();
    let mut s = service(&w, 1, 1);
    w.borrow_mut().during_connect = Some(|world| {
        world.peers.remove(&1);
    });
    assert_eq!(s.open(A, nz(1)), Err(Status::Revoked));
    w.borrow_mut().during_connect = Some(|world| {
        world.peers.get_mut(&2).unwrap().pin = pin(2);
    });
    assert_eq!(s.open(A, nz(2)), Err(Status::Reauthenticate));
    assert!(w.borrow().sends.is_empty());
    assert!(s.open(A, nz(2)).is_ok(), "the refused opens used no slot");
}

#[test]
fn an_advanced_generation_requires_reauthentication_before_any_plaintext() {
    let w = world();
    let mut s = service(&w, 1, 2);
    let (send_token, _) = s.open(A, nz(1)).unwrap();
    let (receive_token, _) = s.open(A, nz(2)).unwrap();
    // Rotation advances the generation only; the leaf key is unchanged.
    w.borrow_mut().peers.get_mut(&1).unwrap().pin = pin(2);
    w.borrow_mut().peers.get_mut(&2).unwrap().pin = pin(2);
    assert_eq!(s.send(A, send_token, b"x"), Err(Status::Reauthenticate));
    let mut out = [0; 4];
    assert_eq!(
        s.receive(A, receive_token, &mut out),
        Err(Status::Reauthenticate)
    );
    assert_eq!(out, [0; 4], "nothing was delivered");
    assert!(w.borrow().sends.is_empty());
    assert_eq!(s.state(A, send_token), Ok(ConnState::Reauthenticate));
    assert_eq!(s.send(A, send_token, b"x"), Err(Status::Reauthenticate));
}

#[test]
fn revocation_or_a_gate_refusal_during_a_connection_ends_it() {
    let w = world();
    let mut s = service(&w, 1, 2);
    let (revoked, _) = s.open(A, nz(1)).unwrap();
    let (gated, _) = s.open(A, nz(2)).unwrap();
    w.borrow_mut().peers.remove(&1);
    assert_eq!(s.send(A, revoked, b"x"), Err(Status::Revoked));
    w.borrow_mut().gate_ok = false;
    assert_eq!(s.send(A, gated, b"x"), Err(Status::Refused));
    assert!(w.borrow().sends.is_empty());
    assert_eq!(s.state(A, revoked), Ok(ConnState::Closed));
    assert_eq!(s.state(A, gated), Ok(ConnState::Closed));
}

#[test]
fn a_revoked_net1_grant_ends_the_connection_and_later_opens_are_refused() {
    let w = world();
    let mut s = service(&w, 1, 2);
    let (token, _) = s.open(A, nz(1)).unwrap();
    w.borrow_mut().next_send = Some(LinkEnd::Revoked);
    assert_eq!(s.send(A, token, b"x"), Err(Status::Revoked));
    assert_eq!(s.state(A, token), Ok(ConnState::Closed));
    // Without the NET1 grant the native connector cannot complete a handshake.
    w.borrow_mut().handshake_ok = false;
    assert_eq!(s.open(A, nz(1)), Err(Status::Refused));
}

#[test]
fn an_uncertain_send_is_terminal_and_never_retransmitted() {
    let w = world();
    let mut s = service(&w, 1, 1);
    let (token, _) = s.open(A, nz(1)).unwrap();
    w.borrow_mut().next_send = Some(LinkEnd::Uncertain);
    assert_eq!(s.send(A, token, b"x"), Err(Status::Uncertain));
    assert_eq!(s.send(A, token, b"x"), Err(Status::Closed));
    assert_eq!(w.borrow().sends.len(), 1);
}

#[test]
fn a_fatal_alert_or_net1_close_ends_the_connection() {
    let w = world();
    let mut s = service(&w, 1, 2);
    let (alerted, _) = s.open(A, nz(1)).unwrap();
    let (closed, _) = s.open(A, nz(2)).unwrap();
    let mut out = [0; 4];
    w.borrow_mut().next_receive = Some(Err(LinkEnd::Alert));
    assert_eq!(s.receive(A, alerted, &mut out), Err(Status::Refused));
    w.borrow_mut().next_receive = Some(Err(LinkEnd::Closed));
    assert_eq!(s.receive(A, closed, &mut out), Err(Status::Closed));
    assert_eq!(s.state(A, alerted), Ok(ConnState::Closed));
    assert_eq!(s.state(A, closed), Ok(ConnState::Closed));
}

#[test]
fn end_of_stream_is_reported_once_then_closed() {
    let w = world();
    let mut s = service(&w, 1, 1);
    let (token, _) = s.open(A, nz(1)).unwrap();
    let mut out = [0; 4];
    w.borrow_mut().next_receive = Some(Ok(Received::End));
    assert_eq!(s.receive(A, token, &mut out), Ok(Received::End));
    assert_eq!(s.receive(A, token, &mut out), Err(Status::Closed));
}

#[test]
fn tokens_from_an_earlier_epoch_are_refused_and_open_repeats_the_handshake() {
    let w = world();
    let mut before = service(&w, 1, 1);
    let (token, _) = before.open(A, nz(1)).unwrap();
    drop(before);
    let mut after = service(&w, 2, 1);
    assert_eq!(after.send(A, token, b"x"), Err(Status::InvalidToken));
    assert_eq!(after.state(A, token), Err(Status::InvalidToken));
    assert!(after.open(A, nz(1)).is_ok());
    assert_eq!(w.borrow().connects, 2);
}

#[test]
fn unregistered_senders_and_foreign_tokens_have_no_effect() {
    let w = world();
    let mut s = service(&w, 1, 2);
    let (token, _) = s.open(A, nz(1)).unwrap();
    assert_eq!(s.open(99, nz(1)), Err(Status::Unregistered));
    assert_eq!(s.open(0, nz(1)), Err(Status::Unregistered));
    assert_eq!(s.send(99, token, b"x"), Err(Status::Unregistered));
    assert_eq!(s.close(99, token), Err(Status::Unregistered));
    assert_eq!(s.send(B, token, b"x"), Err(Status::InvalidToken));
    assert_eq!(s.close(B, token), Err(Status::InvalidToken));
    assert_eq!(w.borrow().connects, 1);
    assert!(w.borrow().sends.is_empty());
    assert_eq!(s.send(A, token, b"x"), Ok(1));
}

#[test]
fn a_restarted_consumer_is_a_new_owner_and_its_predecessor_tokens_are_retired() {
    const A2: u64 = 0xa2;
    let w = world();
    let mut s = service(&w, 1, 2);
    let (old, _) = s.open(A, nz(1)).unwrap();
    let (other, _) = s.open(B, nz(1)).unwrap();
    // Before the supervisor registers the successor it has no effect.
    assert_eq!(s.open(A2, nz(1)), Err(Status::Unregistered));
    s.unregister(A);
    assert_eq!(w.borrow().close_notify, 1);
    assert_eq!(s.send(A, old, b"x"), Err(Status::Unregistered));
    assert_eq!(s.register(0), Err(Status::Unregistered));
    assert_eq!(
        s.register(B),
        Err(Status::Refused),
        "a live identity is never re-admitted"
    );
    assert_eq!(s.register(A2), Ok(()));
    assert_eq!(s.register(A2), Err(Status::Refused));
    assert_eq!(s.send(A2, old, b"x"), Err(Status::InvalidToken));
    let (new, _) = s.open(A2, nz(1)).unwrap();
    assert_eq!(new.id() >> 32, old.id() >> 32, "the retired slot is reused");
    assert_eq!(s.send(A2, new, b"x"), Ok(1));
    assert_eq!(s.send(B, other, b"x"), Ok(1), "other owners are unaffected");
}

#[test]
fn a_link_reporting_more_than_its_bound_is_ended() {
    let w = world();
    let mut s = service(&w, 1, 1);
    let (token, _) = s.open(A, nz(1)).unwrap();
    w.borrow_mut().next_receive = Some(Ok(Received::Data(5)));
    let mut out = [0; 4];
    assert_eq!(s.receive(A, token, &mut out), Err(Status::Refused));
    assert_eq!(s.state(A, token), Ok(ConnState::Closed));
    assert_eq!(s.send(A, token, b"x"), Err(Status::Closed));
}

#[test]
fn a_link_reporting_no_or_excess_send_progress_is_ended() {
    for reported in [0, 3] {
        let w = world();
        let mut s = service(&w, 1, 1);
        let (token, _) = s.open(A, nz(1)).unwrap();
        w.borrow_mut().send_report = Some(reported);
        assert_eq!(s.send(A, token, b"xy"), Err(Status::Refused));
        assert_eq!(s.state(A, token), Ok(ConnState::Closed));
        assert_eq!(s.send(A, token, b"x"), Err(Status::Closed));
    }
}

#[test]
fn forged_tokens_grant_nothing() {
    let w = world();
    let mut s = service(&w, 1, 2);
    let (token, _) = s.open(A, nz(1)).unwrap();
    for forged in [
        Token::from_parts(token.epoch(), token.id() + 1),
        Token::from_parts(token.epoch(), token.id() | 1 << 32),
        Token::from_parts(token.epoch(), u64::MAX),
        Token::from_parts(token.epoch() + 1, token.id()),
    ] {
        assert_eq!(s.send(A, forged, b"x"), Err(Status::InvalidToken));
    }
}

#[test]
fn close_sends_close_notify_and_retires_the_token() {
    let w = world();
    let mut s = service(&w, 1, 1);
    let (old, _) = s.open(A, nz(1)).unwrap();
    assert_eq!(s.close(A, old), Ok(()));
    assert_eq!(w.borrow().close_notify, 1);
    assert_eq!(s.state(A, old), Err(Status::InvalidToken));
    let (new, _) = s.open(A, nz(1)).unwrap();
    assert_eq!(new.id() >> 32, old.id() >> 32, "the slot is reused");
    assert_eq!(s.send(A, old, b"x"), Err(Status::InvalidToken));
    assert_eq!(s.send(A, new, b"x"), Ok(1));
}

#[test]
fn capacity_and_payload_bounds_are_enforced() {
    let w = world();
    let mut s = service(&w, 1, 1);
    let (token, _) = s.open(A, nz(1)).unwrap();
    assert_eq!(s.open(B, nz(2)), Err(Status::Busy));
    assert_eq!(s.send(A, token, b""), Err(Status::Malformed));
    assert_eq!(
        s.send(A, token, &[0; MAX_PLAINTEXT + 1]),
        Err(Status::Malformed)
    );
    assert_eq!(s.receive(A, token, &mut []), Err(Status::Malformed));
    assert_eq!(s.send(A, token, &[0; MAX_PLAINTEXT]), Ok(MAX_PLAINTEXT));
}

fn request(op: u8, first: u64, id: u64, len: u16, body: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0; HEADER];
    bytes[0] = op;
    bytes[8..16].copy_from_slice(&first.to_le_bytes());
    bytes[16..24].copy_from_slice(&id.to_le_bytes());
    bytes[24..26].copy_from_slice(&len.to_le_bytes());
    bytes.extend_from_slice(body);
    bytes
}

#[test]
fn requests_decode_within_their_bounds() {
    let token = Token::from_parts(3, 4);
    assert_eq!(
        Request::decode(&request(1, 9, 0, 0, &[])),
        Ok(Request::Open { record: nz(9) })
    );
    assert_eq!(
        Request::decode(&request(2, 3, 4, 2, b"hi")),
        Ok(Request::Send { token, data: b"hi" })
    );
    assert_eq!(
        Request::decode(&request(3, 3, 4, MAX_PLAINTEXT as u16, &[])),
        Ok(Request::Receive {
            token,
            max: MAX_PLAINTEXT
        })
    );
    assert_eq!(
        Request::decode(&request(4, 3, 4, 0, &[])),
        Ok(Request::State { token })
    );
    assert_eq!(
        Request::decode(&request(5, 3, 4, 0, &[])),
        Ok(Request::Close { token })
    );
    let full = request(2, 3, 4, MAX_PLAINTEXT as u16, &[1; MAX_PLAINTEXT]);
    assert_eq!(full.len(), SIZE);
    assert!(Request::decode(&full).is_ok());
}

#[test]
fn malformed_requests_are_refused() {
    let mut reserved = request(4, 3, 4, 0, &[]);
    reserved[3] = 1;
    let mut tail = request(4, 3, 4, 0, &[]);
    tail[30] = 1;
    let cases = [
        request(0, 3, 4, 0, &[]),
        request(6, 3, 4, 0, &[]),
        request(1, 0, 0, 0, &[]),
        request(1, 9, 1, 0, &[]),
        request(1, 9, 0, 1, &[]),
        request(2, 3, 4, 0, &[]),
        request(2, 3, 4, 3, b"hi"),
        request(3, 3, 4, 0, &[]),
        request(3, 3, 4, MAX_PLAINTEXT as u16 + 1, &[]),
        request(3, 3, 4, 1, b"x"),
        request(4, 3, 4, 0, b"x"),
        request(5, 3, 4, 1, &[]),
        request(2, 3, 4, (MAX_PLAINTEXT + 1) as u16, &[1; MAX_PLAINTEXT + 1]),
        reserved,
        tail,
        vec![4; HEADER - 1],
    ];
    for case in cases {
        assert_eq!(Request::decode(&case), Err(Status::Malformed), "{case:?}");
    }
}
