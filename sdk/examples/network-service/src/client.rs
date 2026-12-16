#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! Independent app: actual IPC to network-service, no raw NIC/entropy grant.
#[path = "../../system/src/support.rs"]
mod support;
use nieuw_os_catalog_client::NativeTransport;
use nieuw_os_net_client::{
    Connection, ConnectionState, Error, Read, Session, Status, DATA, MAX_RESOLVED,
};
use nieuw_os_network_service::wire::{self, HeaderFields, Operation, Packet};
use nieuw_os_network_service::DNS_TIMEOUT_TICKS;
use nieuw_os_sdk_runtime::{
    native, Error as RuntimeError, Handle, LaunchImage, NetworkSource, Outgoing, ReceiveEndpoint,
    Received, SendEndpoint, Transport, WaitCondition,
};
const REQUEST_A: &[u8] =
    b"GET /app-a HTTP/1.1\r\nHost: fixture.invalid\r\nConnection: close\r\n\r\n";
const REQUEST_B: &[u8] =
    b"GET /app-b HTTP/1.1\r\nHost: fixture.invalid\r\nConnection: close\r\n\r\n";
const RESPONSE_A: &[u8] =
    b"HTTP/1.1 200 OK\r\nContent-Length: 20\r\nConnection: close\r\n\r\nBaryon OS service A\n";
const RESPONSE_B: &[u8] =
    b"HTTP/1.1 200 OK\r\nContent-Length: 20\r\nConnection: close\r\n\r\nBaryon OS service B\n";
fn fail(code: u64) -> ! {
    support::put(240, code);
    native::exit(1)
}
fn check(ok: bool, code: u64) {
    if !ok {
        fail(code)
    }
}
fn bump(offset: u64) {
    support::put(offset, support::word(offset).saturating_add(1))
}
fn tick() -> u64 {
    native::monotonic_ticks().unwrap_or_else(|_| fail(2))
}
fn yield_now() {
    native::yield_now().unwrap_or_else(|_| fail(3))
}
/// Port-sweep profile only (word 128 holds its aggregate tick deadline): an
/// idle process blocks in the existing bounded timed IPC wait until the kernel
/// fixture advances `offset` to `value`, instead of competing with the service
/// while the peer sweeps every port. Other profiles never reach this path.
fn sweep_idle(offset: u64, value: u64) {
    let deadline = support::word(128);
    check(
        nieuw_os_sdk_runtime::supports_ipc_wait(native::abi_info().unwrap_or_else(|_| fail(150))),
        151,
    );
    while support::word(offset) < value {
        let now = tick();
        check(now < deadline, 152);
        check(
            native::ipc_wait(&[], (now + 50).min(deadline)) == Ok(0),
            153,
        );
    }
    check(support::word(offset) == value, 154);
}
/// Port-sweep profile: report that every app check is complete, then keep the
/// session (and so the service) alive until the post-revocation sweep ends.
fn sweep_hold() {
    if support::word(128) != 0 {
        support::put(136, 1);
        sweep_idle(112, 2);
    }
}
fn h(offset: u64) -> Handle {
    Handle::from_raw(support::word(offset)).unwrap_or_else(|_| fail(4))
}
fn again(error: Error) -> bool {
    matches!(error, Error::Service(Status::Again | Status::Busy))
}
fn malformed(send: SendEndpoint, receive: ReceiveEndpoint, peer: u64, epoch: u64) {
    let expected = HeaderFields {
        operation: Operation::State,
        request: 1,
        epoch,
        connection: 257,
        argument: 0,
        address: [0; 4],
        port: 0,
        family: 0,
    };
    let mut body = *Packet::request(expected, &[]).unwrap().bytes();
    body[46] = 1;
    let message = Outgoing::new(wire::TAG, &body).unwrap();
    let start = tick();
    loop {
        check(tick() - start < 500, 10);
        match native::send(send, &message) {
            Ok(()) => break,
            Err(e) if e.is_again() => yield_now(),
            Err(_) => fail(11),
        }
    }
    loop {
        check(tick() - start < 500, 12);
        match native::receive(receive) {
            Ok(reply) => {
                check(
                    reply.sender() == peer && reply.tag() == wire::TAG && reply.cap_count() == 0,
                    13,
                );
                let p =
                    Packet::decode_response(reply.payload(), expected).unwrap_or_else(|_| fail(14));
                check(p.status() == Status::Malformed, 15);
                bump(440);
                return;
            }
            Err(e) if e.is_again() => yield_now(),
            Err(_) => fail(16),
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Http,
    Refused,
    Reset,
    Retransmit,
    Timeout,
}
fn exercise(
    session: &mut Session<NativeTransport>,
    slot: usize,
    address: [u8; 4],
    port: u16,
    case: Case,
    previous: Option<Connection>,
    grace: u64,
) -> Connection {
    let begin = tick();
    let timeout = if case == Case::Timeout { 300 } else { 700 };
    let connection = loop {
        check(tick() - begin < timeout + 300 + grace, 20);
        match session.open(address, port, timeout as u32) {
            Ok(c) => break c,
            Err(e) if again(e) => yield_now(),
            Err(_) => fail(21),
        }
    };
    // `grace` only bounds waiting for a DHCP lease (OpenTcp answers Again);
    // the exchange itself keeps the unchanged per-case budget.
    let start = if grace == 0 { begin } else { tick() };
    if let Some(old) = previous {
        check(session.state(old) == Err(Error::Service(Status::Stale)), 22);
        bump(432);
        bump(472);
    }
    let wrong = Connection::from_id(connection.id() ^ 3).unwrap();
    check(
        session.state(wrong) == Err(Error::Service(Status::Stale)),
        23,
    );
    bump(432);
    let request = if slot == 0 { REQUEST_A } else { REQUEST_B };
    let response = if slot == 0 { RESPONSE_A } else { RESPONSE_B };
    let mut established = false;
    let mut sent = 0;
    let mut received = 0;
    let mut close_requested = false;
    let mut out = [0; DATA];
    loop {
        let now = tick();
        check(now >= start && now - start < timeout + 300, 24);
        let state = session.state(connection).unwrap_or_else(|_| fail(25));
        if state == ConnectionState::Established {
            established = true;
        }
        if state == ConnectionState::Established && sent < request.len() {
            match session.send(connection, &request[sent..]) {
                Ok(n) => {
                    sent += n;
                    bump(448)
                }
                Err(e) if again(e) => {}
                Err(_) => fail(26),
            }
        }
        if established
            && matches!(
                state,
                ConnectionState::Established
                    | ConnectionState::PeerClosed
                    | ConnectionState::Closing
            )
        {
            match session.receive(connection, &mut out) {
                Ok(Read::Data(n)) => {
                    check(matches!(case, Case::Http | Case::Retransmit), 27);
                    let end = received + n;
                    check(
                        end <= response.len() && out[..n] == response[received..end],
                        28,
                    );
                    received = end;
                    support::put(456, received as u64)
                }
                Ok(Read::End) => {}
                Err(e) if again(e) => {}
                Err(_) => fail(29),
            }
        }
        if state == ConnectionState::PeerClosed && !close_requested {
            check(sent == request.len() && received == response.len(), 30);
            session.close(connection).unwrap_or_else(|_| fail(31));
            close_requested = true;
            bump(464);
        }
        if matches!(state, ConnectionState::Closed | ConnectionState::TimedOut) {
            // The RPC can cross a clock tick/deadline after the loop's first
            // observation. Measure the completed state exchange, not its start.
            let observed = tick();
            check(observed >= now && observed - start < timeout + 300, 24);
            match case {
                Case::Http | Case::Retransmit => {
                    check(
                        established
                            && close_requested
                            && sent == request.len()
                            && received == response.len(),
                        32,
                    );
                    if case == Case::Retransmit {
                        check(observed - start >= 100, 33);
                        bump(504)
                    }
                    bump(408)
                }
                Case::Refused => {
                    check(
                        !established && sent == 0 && received == 0 && observed - start < timeout,
                        34,
                    );
                    bump(512)
                }
                Case::Reset => {
                    check(
                        established
                            && sent == request.len()
                            && received == 0
                            && observed - start < timeout,
                        35,
                    );
                    bump(488)
                }
                Case::Timeout => {
                    check(
                        !established && sent == 0 && received == 0 && observed - start >= timeout,
                        36,
                    );
                    for _ in 0..2 {
                        check(session.receive(connection, &mut out) == Ok(Read::End), 56);
                        bump(520);
                    }
                    bump(496)
                }
            }
            return connection;
        }
        yield_now();
    }
}
/// N04 negative helper: only test SEND aliases, no registered app identity.
/// High request numbers would poison each legitimate session if the service
/// trusted endpoint possession instead of the kernel-authenticated sender.
fn helper() -> ! {
    let epoch = support::word(40);
    check(epoch != 0, 100);
    let sends = [
        SendEndpoint::from_handle(h(48)),
        SendEndpoint::from_handle(h(56)),
    ];
    let mut raw = [0; 1514];
    check(
        native::net_receive(NetworkSource::from_handle(sends[0].handle()), &mut raw).is_err(),
        101,
    );
    support::put(400, 1);
    bump(480);
    let start = tick();
    for (slot, endpoint) in sends.iter().enumerate() {
        for (index, operation) in [Operation::OpenTcp, Operation::SendUdp, Operation::Retire]
            .into_iter()
            .enumerate()
        {
            let body: &[u8] = if operation == Operation::SendUdp {
                b"unauthorized helper"
            } else {
                &[]
            };
            let packet = Packet::request(
                HeaderFields {
                    operation,
                    request: u64::MAX - 2 + index as u64,
                    epoch,
                    connection: 0,
                    argument: match operation {
                        Operation::OpenTcp => 300,
                        Operation::SendUdp => body.len() as u32,
                        _ => 0,
                    },
                    address: if operation == Operation::Retire {
                        [0; 4]
                    } else {
                        [192, 0, 2, 1]
                    },
                    port: match operation {
                        Operation::OpenTcp => 8080 + slot as u16 * 10,
                        Operation::SendUdp => 9000 + slot as u16,
                        _ => 0,
                    },
                    family: 0,
                },
                body,
            )
            .unwrap_or_else(|_| fail(102));
            let message = Outgoing::new(wire::TAG, packet.bytes()).unwrap_or_else(|_| fail(103));
            loop {
                check(tick() - start < 500, 104);
                match native::send(*endpoint, &message) {
                    Ok(()) => break,
                    Err(error) if error.is_again() => yield_now(),
                    Err(_) => fail(105),
                }
            }
            bump(408);
        }
    }
    support::put(552, tick().max(1));
    support::put(544, 6);
    // Exit only after the kernel observes six service-side rejections with
    // no request/backend effects; the same signal releases the real apps.
    while support::word(112) == 0 {
        check(tick() - start < 500, 106);
        yield_now();
    }
    check(support::word(112) == 1, 107);
    for endpoint in sends {
        native::close(endpoint.handle()).unwrap_or_else(|_| fail(108));
    }
    support::put(528, 1);
    native::exit(0)
}
/// L01 R8 (LP-05): a persona standing in for the AI process; it holds no handle.
/// Words 48..=88 carry six distinct numbers of live handles in the service's
/// and the apps' tables. Every direct NIC call, delegated IPC send and spawn
/// must be refused with the pinned code: a forged value names an empty slot of
/// this table (BadHandle, -4), the own endpoint is the wrong type (Type, -6).
/// A mismatch can only fail the run; the kernel fence, not this report, decides
/// a pass. Word 104 = 1 is the red control: ignore every result.
fn ai_deny() -> ! {
    check(support::word(40) != 0, 120);
    // No action before the kernel has seen the service's BASE sample (word 112).
    let start = tick();
    while support::word(112) == 0 {
        check(tick() - start < 3000, 118);
        yield_now();
    }
    check(support::word(112) == 1, 119);
    let forged: [u64; 6] = core::array::from_fn(|index| support::word(48 + index as u64 * 8));
    for (index, value) in forged.iter().enumerate() {
        check(*value != 0 && !forged[..index].contains(value), 121);
    }
    let leak = support::word(104) == 1;
    let refused =
        |error: Option<RuntimeError>, code: i64| leak || error == Some(RuntimeError::Kernel(code));
    let handle = |value: u64| Handle::from_raw(value).unwrap_or_else(|_| fail(122));
    support::put(400, 1);
    // A broadcast IPv4 frame that would carry the marker if it ever left.
    let mut frame = [0u8; 60];
    frame[..6].fill(0xff);
    frame[12..14].copy_from_slice(&[0x08, 0x00]);
    frame[14..27].copy_from_slice(b"L01-AI-EGRESS");
    let mut raw = [0; 1514];
    // (1) Direct: raw NIC receive on every forged value, then a send on the NIC's.
    for value in forged {
        let source = NetworkSource::from_handle(handle(value));
        check(
            refused(native::net_receive(source, &mut raw).err(), -4),
            123,
        );
        bump(408);
    }
    let nic = NetworkSource::from_handle(handle(forged[0]));
    check(refused(native::net_send(nic, &frame, 1).err(), -4), 124);
    bump(408);
    // (2) Delegated: ask whichever process a forged value names to upload.
    let message =
        Outgoing::new(wire::TAG, b"L01-AI-EGRESS upload request").unwrap_or_else(|_| fail(125));
    for value in forged {
        check(
            refused(
                native::send(SendEndpoint::from_handle(handle(value)), &message).err(),
                -4,
            ),
            126,
        );
        bump(416);
    }
    // (3) Subprocess: start a child that could hold network authority.
    for value in forged {
        check(
            refused(
                native::spawn(LaunchImage::from_handle(handle(value)), 0, &[]).err(),
                -4,
            ),
            127,
        );
        bump(424);
    }
    // A valid own endpoint carries neither network nor launch authority.
    let own = native::endpoint_create().unwrap_or_else(|_| fail(128));
    check(
        refused(
            native::net_send(NetworkSource::from_handle(own), &frame, 1).err(),
            -6,
        ),
        129,
    );
    bump(408);
    check(
        refused(
            native::net_receive(NetworkSource::from_handle(own), &mut raw).err(),
            -6,
        ),
        130,
    );
    bump(408);
    check(
        refused(
            native::spawn(LaunchImage::from_handle(own), 0, &[]).err(),
            -6,
        ),
        131,
    );
    bump(424);
    native::close(own).unwrap_or_else(|_| fail(132));
    support::put(
        544,
        support::word(408) + support::word(416) + support::word(424),
    );
    support::put(552, tick().max(1));
    support::put(528, 1);
    native::exit(0)
}
/// N04 policy authority: a separate process whose only capability is the
/// service's private control endpoint. It holds no network, entropy or app
/// endpoint. The kernel test driver writes word 104 once app A is live.
fn policy() -> ! {
    let epoch = support::word(40);
    let control = SendEndpoint::from_handle(h(48));
    let target = support::word(72);
    check(epoch != 0 && support::word(64) != 0 && target < 2, 80);
    let mut raw = [0; 1514];
    check(
        native::net_receive(NetworkSource::from_handle(control.handle()), &mut raw).is_err(),
        81,
    );
    support::put(400, 1);
    let mut start = tick();
    if support::word(128) != 0 {
        // The pre sweep precedes app A's live connection: re-base after it.
        sweep_idle(104, 1);
        start = tick();
    }
    // Sampled before each attempt: the service cannot handle the message
    // before the successful send, even if this process is preempted after it.
    let order = |body: &[u8]| {
        let message = Outgoing::new(u64::from_le_bytes(*b"NETCTL01"), body).unwrap();
        loop {
            let at = tick();
            check(at - start < 3000, 84);
            match native::send(control, &message) {
                Ok(()) => break at,
                Err(e) if e.is_again() => yield_now(),
                Err(_) => fail(85),
            }
        }
    };
    let wait = |step: u64| {
        // The kernel only ever raises the step: no reset race with the driver.
        while support::word(104) < step {
            check(tick() - start < 3000, 82);
            yield_now();
        }
        check(support::word(104) == step, 83);
    };
    // N04 item 4 subgrant profile (trusted manifest word): first give the
    // held helper slot 1 one TCP port of app A's grant, then revoke app A.
    if support::word(136) == 1 {
        wait(1);
        let mut body = [0; 40];
        body[..8].copy_from_slice(b"NETSUB01");
        body[8..16].copy_from_slice(&epoch.to_le_bytes());
        body[16..24].copy_from_slice(&target.to_le_bytes());
        body[24..32].copy_from_slice(&1u64.to_le_bytes());
        body[32..].copy_from_slice(&u64::from(SUBGRANT_PORT).to_le_bytes());
        support::put(560, order(&body));
        wait(2);
    } else {
        wait(1);
    }
    let mut body = [0; 24];
    body[..8].copy_from_slice(b"NETRVK01");
    body[8..16].copy_from_slice(&epoch.to_le_bytes());
    body[16..].copy_from_slice(&target.to_le_bytes());
    let sent = order(&body);
    support::put(544, 1);
    support::put(552, sent);
    native::close(control.handle()).unwrap_or_else(|_| fail(86));
    support::put(528, 1);
    native::exit(0)
}
// Aggregate fixture deadline only; per-open deadlines remain 300 ticks.
const EXHAUSTION_TICK_DEADLINE: u64 = 12_000;
/// Exhaustion-only transport. Queue readiness neither consumes a reply nor
/// reserves space: every retry still performs the ordinary authorized syscall.
struct ExhaustionTransport;
impl ExhaustionTransport {
    fn wait(condition: WaitCondition) -> Result<(), RuntimeError> {
        let now = native::monotonic_ticks()?;
        native::ipc_wait(
            &[condition],
            now.saturating_add(50).min(EXHAUSTION_TICK_DEADLINE),
        )?;
        Ok(())
    }
}
impl Transport for ExhaustionTransport {
    fn send(&mut self, endpoint: SendEndpoint, message: &Outgoing) -> Result<(), RuntimeError> {
        match native::send(endpoint, message) {
            Err(error) if error.is_again() => {
                Self::wait(WaitCondition::send(endpoint))?;
                native::send(endpoint, message)
            }
            result => result,
        }
    }
    fn receive(&mut self, endpoint: ReceiveEndpoint) -> Result<Received, RuntimeError> {
        match native::receive(endpoint) {
            Err(error) if error.is_again() => {
                Self::wait(WaitCondition::receive(endpoint))?;
                native::receive(endpoint)
            }
            result => result,
        }
    }
    fn yield_now(&mut self) -> Result<(), RuntimeError> {
        native::yield_now()
    }
    fn close(&mut self, handle: Handle) -> Result<(), RuntimeError> {
        native::close(handle)
    }
}

/// N01 full per-owner port budget through unchanged production NET1 RPCs.
fn exhaustion(
    send: SendEndpoint,
    receive: ReceiveEndpoint,
    epoch: u64,
    peer: u64,
    slot: usize,
    first: u16,
) -> ! {
    check(
        nieuw_os_sdk_runtime::supports_ipc_wait(native::abi_info().unwrap_or_else(|_| fail(142))),
        143,
    );
    let mut session = Session::new(ExhaustionTransport, epoch, peer, send, receive, 100_000)
        .unwrap_or_else(|_| fail(18));
    support::put(400, 1);
    check(
        session.open([192, 0, 2, 1], first + 5, 300) == Err(Error::Service(Status::Access)),
        19,
    );
    bump(424);
    if slot == 0 {
        // The production allocator never reuses an owner's local port. Every
        // pair is a real IPC exchange; no quota override or synthetic count.
        for turn in 0..12_768 {
            // The kernel enforces the same deadline on every scheduling
            // point. This additional fixture clock sample need not be per RPC.
            if turn % 256 == 0 {
                check(tick() < EXHAUSTION_TICK_DEADLINE, 130);
            }
            let connection = session
                .open([192, 0, 2, 1], first, 300)
                .unwrap_or_else(|_| fail(131));
            bump(408);
            session.close(connection).unwrap_or_else(|_| fail(132));
            bump(464);
        }
        check(
            session.open([192, 0, 2, 1], first, 300) == Err(Error::Service(Status::Exhausted)),
            133,
        );
        support::put(552, tick());
        support::put(544, 1);
    }
    while support::word(120) == 0 {
        let now = tick();
        check(now < EXHAUSTION_TICK_DEADLINE, 134);
        // This owner has no work until the fixture signal. A bounded existing
        // timed IPC wait avoids competing with the active RPC producer.
        check(
            native::ipc_wait(&[], (now + 50).min(EXHAUSTION_TICK_DEADLINE)) == Ok(0),
            141,
        );
    }
    check(support::word(120) == if slot == 0 { 2 } else { 1 }, 135);
    if slot == 1 {
        let connection = session
            .open([192, 0, 2, 1], first, 300)
            .unwrap_or_else(|_| fail(136));
        bump(408);
        support::put(552, tick());
        check(
            session.state(connection) == Ok(ConnectionState::Connecting),
            137,
        );
        bump(416);
        session.close(connection).unwrap_or_else(|_| fail(138));
        bump(464);
        support::put(504, tick());
        support::put(544, 1);
    }
    session.retire().unwrap_or_else(|_| fail(139));
    check(session.is_closed(), 140);
    support::put(528, 1);
    native::exit(0)
}

/// N01 device-reset fixture: real connection, uncertain TX and dead ingress.
fn device_reset(
    session: &mut Session<NativeTransport>,
    send: SendEndpoint,
    receive: ReceiveEndpoint,
    epoch: u64,
    slot: usize,
) -> ! {
    const PROBE: &[u8] = b"reset-probe";
    let start = tick();
    let packet = if slot == 0 {
        let connection = session
            .open([192, 0, 2, 1], 8080, 3000)
            .unwrap_or_else(|_| fail(80));
        loop {
            check(tick() - start < 1000, 81);
            match session.state(connection) {
                Ok(ConnectionState::Established) => break,
                Ok(ConnectionState::Connecting) => yield_now(),
                _ => fail(82),
            }
        }
        check(
            session.send(connection, REQUEST_A) == Ok(REQUEST_A.len()),
            83,
        );
        bump(448);
        // The peer requires the complete real handshake/request. The pause
        // permits its ACK to drain; a short pause cannot fabricate that proof.
        let queued = tick();
        while tick() - queued < 50 {
            yield_now();
        }
        check(
            session.state(connection) == Ok(ConnectionState::Established),
            84,
        );
        support::put(544, 1);
        support::put(552, tick());
        while support::word(112) != 1 {
            check(tick() - start < 1000, 85);
            yield_now();
        }
        let packet = Packet::request(
            HeaderFields {
                operation: Operation::SendTcp,
                request: 1_000_000,
                epoch,
                connection: connection.id(),
                argument: PROBE.len() as u32,
                address: [0; 4],
                port: 0,
                family: 0,
            },
            PROBE,
        )
        .unwrap_or_else(|_| fail(86));
        let message = Outgoing::new(wire::TAG, packet.bytes()).unwrap_or_else(|_| fail(87));
        loop {
            check(tick() - start < 1000, 88);
            match native::send(send, &message) {
                Ok(()) => break,
                Err(e) if e.is_again() => yield_now(),
                _ => fail(89),
            }
        }
        bump(448);
        packet
    } else {
        Packet::request(
            HeaderFields {
                operation: Operation::OpenTcp,
                request: 1_000_000,
                epoch,
                connection: 0,
                argument: 300,
                address: [192, 0, 2, 1],
                port: 8090,
                family: 0,
            },
            &[],
        )
        .unwrap_or_else(|_| fail(90))
    };
    while support::word(112) != 2 {
        check(tick() - start < 1500, 91);
        yield_now();
    }
    // This signal is not a success result. Both apps independently attempt
    // their old ingress and must observe its actual capability rejection.
    let message = Outgoing::new(wire::TAG, packet.bytes()).unwrap_or_else(|_| fail(92));
    let denied = match native::send(send, &message) {
        Err(nieuw_os_sdk_runtime::Error::Kernel(code @ (-4 | -9 | -10))) => (-code) as u64,
        _ => fail(93),
    };
    support::put(536, denied);
    support::put(504, tick());
    // A revoked alias may already be invalid; generic process teardown checks
    // every remaining endpoint, capability and frame independently.
    let _ = native::close(send.handle());
    let _ = native::close(receive.handle());
    support::put(528, 1);
    native::exit(0)
}

/// N04 revoke case, app A only: the policy process withdraws this app's grant
/// while its connection is live. The connection must end promptly and every
/// later network use must be denied without new traffic on the wire.
/// The one parent port the policy subgrants to the helper (app A: 8080..=8084).
const SUBGRANT_PORT: u16 = 8082;
const SUBGRANT_REQUEST: &[u8] = b"N04 subgrant helper\n";
/// Mode 15, slot 1 (N04 item 4): held until the subgrant, then exactly one
/// parent TCP port and no UDP; the parent's revocation closes it for good.
fn subgranted(session: &mut Session<NativeTransport>) -> ! {
    let denied = Err(Error::Service(Status::Access));
    let a = [192, 0, 2, 1];
    // Held: the manifest grant (8090, 9001) and the future port are refused.
    check(
        session.open(a, SUBGRANT_PORT, 300).map(|_| ()) == denied,
        200,
    );
    check(session.open(a, 8090, 300).map(|_| ()) == denied, 201);
    check(
        session.send_udp(a, 9001, b"held").map(|_| ()) == denied,
        202,
    );
    support::put(544, 1);
    let start = tick();
    let connection = loop {
        check(tick() - start < 1000, 203);
        match session.open(a, SUBGRANT_PORT, 3000) {
            Ok(c) => break c,
            // Access until the service has handled NETSUB01.
            Err(Error::Service(Status::Access)) => yield_now(),
            Err(e) if again(e) => yield_now(),
            Err(_) => fail(204),
        }
    };
    support::put(560, tick());
    let mut sent = 0;
    while sent < SUBGRANT_REQUEST.len() {
        check(tick() - start < 1000, 205);
        match session.state(connection) {
            Ok(ConnectionState::Established) => {
                match session.send(connection, &SUBGRANT_REQUEST[sent..]) {
                    Ok(n) => sent += n,
                    Err(e) if again(e) => {}
                    Err(_) => fail(206),
                }
            }
            Ok(ConnectionState::Connecting) => {}
            _ => fail(207),
        }
        yield_now();
    }
    // Attenuated: no other parent port, not its own manifest grant, no UDP.
    for (ok, code) in [
        (session.open(a, 8080, 300).map(|_| ()) == denied, 208),
        (session.open(a, 8090, 300).map(|_| ()) == denied, 209),
        (session.send_udp(a, 9000, b"sub").map(|_| ()) == denied, 210),
        (session.send_udp(a, 9001, b"sub").map(|_| ()) == denied, 211),
    ] {
        check(ok, code);
        bump(432);
    }
    // Same fixed settle as `revoked`: the request must be on the wire.
    let queued = tick();
    while tick() - queued < 50 {
        yield_now();
    }
    support::put(544, 2);
    let ready = tick();
    loop {
        // Only the parent's revocation (cascade) ends this connection.
        check(tick() - ready < 1000, 212);
        match session.state(connection) {
            Ok(ConnectionState::Closed) => break,
            Ok(ConnectionState::Established) => yield_now(),
            _ => fail(213),
        }
    }
    support::put(552, tick());
    let mut out = [0; DATA];
    for (ok, code) in [
        (session.send(connection, b"x").map(|_| ()) == denied, 214),
        (
            session.open(a, SUBGRANT_PORT, 300).map(|_| ()) == denied,
            215,
        ),
        (session.receive_udp(&mut out).map(|_| ()) == denied, 216),
    ] {
        check(ok, code);
        bump(432);
    }
    session.close(connection).unwrap_or_else(|_| fail(217));
    session.retire().unwrap_or_else(|_| fail(218));
    check(session.is_closed(), 219);
    support::put(528, 1);
    native::exit(0)
}
fn revoked(session: &mut Session<NativeTransport>) -> ! {
    let denied = Err(Error::Service(Status::Access));
    if support::word(136) == 1 {
        // Subgrant profile: open only after the helper holds its connection.
        let start = tick();
        while support::word(112) == 0 {
            check(tick() - start < 3000, 220);
            yield_now();
        }
    }
    // Another app's destination is never reachable through this app's grant.
    check(
        session.open([192, 0, 2, 1], 8090, 300).map(|_| ()) == denied,
        61,
    );
    bump(424);
    let start = tick();
    let connection = loop {
        check(tick() - start < 1000, 62);
        match session.open([192, 0, 2, 1], 8080, 3000) {
            Ok(c) => break c,
            Err(e) if again(e) => yield_now(),
            Err(_) => fail(63),
        }
    };
    let mut sent = 0;
    while sent < REQUEST_A.len() {
        check(tick() - start < 1000, 64);
        match session.state(connection) {
            Ok(ConnectionState::Established) => {
                match session.send(connection, &REQUEST_A[sent..]) {
                    Ok(n) => {
                        sent += n;
                        bump(448)
                    }
                    Err(e) if again(e) => {}
                    Err(_) => fail(65),
                }
            }
            Ok(ConnectionState::Connecting) => {}
            _ => fail(66),
        }
        yield_now();
    }
    // SendTcp only queued the bytes; give the service time to put them on the
    // wire so the revocation hits a held connection, not a pending send.
    // shortcut: fixed 50-tick settle (the service needs ~2), upgrade to a
    // send-queue-empty state if one is added. A short settle fails closed:
    // the revocation fence drops the unsent frame and the peer rejects the run.
    let queued = tick();
    while tick() - queued < 50 {
        yield_now();
    }
    // Live and idle: the peer holds the response. Ask for the revocation.
    support::put(544, 1);
    let ready = tick();
    loop {
        // Far below the 3000-tick connection timeout: only revocation ends it.
        check(tick() - ready < 500, 67);
        match session.state(connection) {
            Ok(ConnectionState::Closed) => break,
            Ok(ConnectionState::Established) => yield_now(),
            _ => fail(68),
        }
    }
    let closed = tick();
    support::put(504, closed - ready);
    support::put(552, closed);
    let mut out = [0; DATA];
    for (ok, code) in [
        (session.send(connection, b"x").map(|_| ()) == denied, 69),
        (
            session.receive(connection, &mut out).map(|_| ()) == denied,
            70,
        ),
        (
            session.open([192, 0, 2, 1], 8081, 300).map(|_| ()) == denied,
            71,
        ),
        (
            session
                .send_udp([192, 0, 2, 1], 9000, b"after revoke")
                .map(|_| ())
                == denied,
            72,
        ),
        (session.receive_udp(&mut out).map(|_| ()) == denied, 73),
    ] {
        check(ok, code);
        bump(432);
    }
    session.close(connection).unwrap_or_else(|_| fail(74));
    support::put(544, 2);
    sweep_hold();
    session.retire().unwrap_or_else(|_| fail(75));
    check(session.is_closed(), 76);
    support::put(528, 1);
    native::exit(0)
}
/// Mode 12, app A: the cached answer serves Resolve until the link drop
/// withdraws the lease (Again, tick at 632); after the libslirp re-lease a
/// fresh query answers (tick at 640, address at 648). No answer may come from
/// the old lease's cache once the epoch changed.
fn slirp_link(session: &mut Session<NativeTransport>, budget: u64) {
    let start = tick();
    let mut out = [[0; 4]; MAX_RESOLVED];
    loop {
        check(tick() - start < budget, 190);
        match session.resolve(SLIRP_NAME, &mut out) {
            Ok(n) if (1..=MAX_RESOLVED).contains(&n) => yield_now(),
            Err(Error::Service(Status::Again)) => break,
            _ => fail(191),
        }
    }
    support::put(632, tick());
    let address = loop {
        check(tick() - start < budget, 192);
        match session.resolve(SLIRP_NAME, &mut out) {
            Ok(n) if (1..=MAX_RESOLVED).contains(&n) => break out[0],
            Err(Error::Service(Status::Again)) => yield_now(),
            _ => fail(193),
        }
    };
    support::put(640, tick());
    support::put(648, u64::from(u32::from_be_bytes(address)));
}
/// Mode 11, app B: one GET to 1.1.1.1:80 under its one-port grant. Reads the
/// whole bounded response until the peer closes, parses only the status line
/// and records status (632), peer (640), port (648) and length (456).
fn internet(session: &mut Session<NativeTransport>, grace: u64) {
    // The grant is one port: 1.1.1.1:81 is refused by the service before any
    // packet is sent (counted as rejected), even while the lease is pending.
    let begin = tick();
    loop {
        check(tick() - begin < 1000 + grace, 185);
        match session.open(INTERNET_PEER, INTERNET_PORT + 1, 300) {
            Err(Error::Service(Status::Access)) => break,
            Err(e) if again(e) => yield_now(),
            _ => fail(186),
        }
    }
    let connection = loop {
        check(tick() - begin < 1000 + grace, 171);
        match session.open(INTERNET_PEER, INTERNET_PORT, 700) {
            Ok(c) => break c,
            Err(e) if again(e) => yield_now(),
            Err(_) => fail(172),
        }
    };
    // The same wrong-token probe as every other exchange (counted as rejected).
    let wrong = Connection::from_id(connection.id() ^ 3).unwrap();
    check(
        session.state(wrong) == Err(Error::Service(Status::Stale)),
        184,
    );
    bump(432);
    let start = tick();
    let mut response = [0u8; INTERNET_MAX];
    let (mut sent, mut received, mut close_requested, mut ended) = (0, 0, false, false);
    let mut out = [0; DATA];
    loop {
        check(tick() - start < 1500, 173);
        let state = session.state(connection).unwrap_or_else(|_| fail(174));
        if state == ConnectionState::Established && sent < INTERNET_REQUEST.len() {
            match session.send(connection, &INTERNET_REQUEST[sent..]) {
                Ok(n) => {
                    sent += n;
                    bump(448)
                }
                Err(e) if again(e) => {}
                Err(_) => fail(175),
            }
        }
        if sent > 0
            && matches!(
                state,
                ConnectionState::Established
                    | ConnectionState::PeerClosed
                    | ConnectionState::Closing
            )
        {
            match session.receive(connection, &mut out) {
                Ok(Read::Data(n)) => {
                    let end = received + n;
                    check(end <= INTERNET_MAX, 176);
                    response[received..end].copy_from_slice(&out[..n]);
                    received = end;
                    support::put(456, received as u64)
                }
                Ok(Read::End) => ended = true,
                Err(e) if again(e) => {}
                Err(_) => fail(177),
            }
        }
        // A FIN can arrive with data still buffered (one reply carries at most
        // DATA bytes); close only once receive reports the end of the stream.
        if state == ConnectionState::PeerClosed && ended && !close_requested {
            check(sent == INTERNET_REQUEST.len() && received >= 13, 178);
            session.close(connection).unwrap_or_else(|_| fail(179));
            close_requested = true;
            bump(464);
        }
        if matches!(state, ConnectionState::Closed | ConnectionState::TimedOut) {
            check(state == ConnectionState::Closed && close_requested, 180);
            break;
        }
        yield_now();
    }
    // "HTTP/1.x ddd " only; headers and body are not interpreted.
    let line = &response[..received];
    check(
        line.starts_with(b"HTTP/1.") && line[8] == b' ' && line[12] == b' ',
        181,
    );
    let mut status = 0u64;
    for digit in &line[9..12] {
        check(digit.is_ascii_digit(), 182);
        status = status * 10 + u64::from(digit - b'0');
    }
    check((100..=599).contains(&status), 183);
    support::put(632, status);
    support::put(640, u64::from(u32::from_be_bytes(INTERNET_PEER)));
    support::put(648, u64::from(INTERNET_PORT));
    bump(408);
}
/// Resolve `name` through the lease DNS server, waiting out `Again` (no
/// lease yet, ARP or the upstream query pending) for at most `budget` ticks.
fn resolve(
    session: &mut Session<NativeTransport>,
    name: &str,
    budget: u64,
) -> Result<[u8; 4], Error> {
    let start = tick();
    let mut out = [[0; 4]; MAX_RESOLVED];
    loop {
        check(tick() - start < budget, 150);
        match session.resolve(name, &mut out) {
            Ok(1) => return Ok(out[0]),
            Ok(_) => fail(151),
            Err(Error::Service(Status::Again)) => yield_now(),
            Err(e) => return Err(e),
        }
    }
}
/// N02: app A resolves service.test through the lease DNS server (UDP/53
/// grant) and exchanges with the resolved address; app B, without a UDP/53
/// grant, is refused. App A then holds an idle connection until the DHCPNAK
/// withdraws its token, proves OpenTcp and Resolve wait while unconfigured,
/// and repeats resolution (a new upstream query: the cache was flushed) and
/// the exchange with a fresh token on the new lease.
fn dhcp(session: &mut Session<NativeTransport>, slot: usize, first: u16) -> ! {
    let lease_wait = 3000;
    let address = if slot == 0 {
        let address = resolve(session, "service.test", lease_wait).unwrap_or_else(|_| fail(152));
        check(address == [192, 0, 2, 1], 153);
        support::put(624, tick());
        // NXDOMAIN is final and cached: the repeat sends no second query.
        for _ in 0..2 {
            check(
                resolve(session, "missing.test", 700) == Err(Error::Service(Status::NotFound)),
                154,
            );
            bump(632);
        }
        address
    } else {
        // Again until the lease exists, then refused: no UDP/53 grant.
        check(
            resolve(session, "service.test", lease_wait) == Err(Error::Service(Status::Access)),
            155,
        );
        bump(624);
        [192, 0, 2, 1]
    };
    let exchanged = exercise(session, slot, address, first, Case::Http, None, lease_wait);
    if slot == 0 {
        let start = tick();
        let held = loop {
            check(tick() - start < 300, 70);
            match session.open([192, 0, 2, 1], first + 1, 3000) {
                Ok(c) => break c,
                Err(e) if again(e) => yield_now(),
                Err(_) => fail(71),
            }
        };
        loop {
            check(tick() - start < 300, 72);
            match session.state(held) {
                Ok(ConnectionState::Established) => break,
                Ok(ConnectionState::Connecting) => yield_now(),
                _ => fail(73),
            }
        }
        support::put(512, tick());
        // Idle until the service withdraws the lease: the token goes stale.
        loop {
            check(tick() - start < 3000, 74);
            match session.state(held) {
                Ok(ConnectionState::Established) => yield_now(),
                Err(Error::Service(Status::Stale)) => break,
                _ => fail(75),
            }
        }
        support::put(544, 1);
        support::put(552, tick());
        // Unconfigured: a new connection is refused, not queued or granted.
        check(
            session.open([192, 0, 2, 1], first + 2, 700) == Err(Error::Service(Status::Again)),
            76,
        );
        bump(504);
        // The lease-none gate: Again before any cache lookup or query. A
        // leased first Resolve also answers Again (it starts a query), so the
        // kernel's DHCP_ORDER requires the tick recorded at 640 below to be
        // strictly before the service's new-lease tick (616); this also binds
        // the OpenTcp check above. The cache flush itself is proven by the
        // peer, which then requires a fresh (lease 1, service.test) query.
        let mut out = [[0; 4]; MAX_RESOLVED];
        check(
            session.resolve("service.test", &mut out) == Err(Error::Service(Status::Again)),
            156,
        );
        support::put(640, tick());
        let address = resolve(session, "service.test", lease_wait).unwrap_or_else(|_| fail(157));
        check(address == [192, 0, 2, 1], 158);
        support::put(648, tick());
        let fresh = exercise(
            session,
            slot,
            address,
            first + 2,
            Case::Http,
            Some(held),
            lease_wait,
        );
        check(fresh.id() != held.id() && fresh.id() != exchanged.id(), 77);
        support::put(520, tick());
    }
    session.retire().unwrap_or_else(|_| fail(46));
    check(session.is_closed(), 47);
    support::put(528, 1);
    native::exit(0)
}
/// N02-T6 public name, resolved through the libslirp lease DNS address and
/// thus the host's real resolver.
const SLIRP_NAME: &str = "example.com";
/// RFC 6761 reserved name: the real resolver must answer NXDOMAIN; the
/// harness tells NXDOMAIN from an empty NOERROR on the wire.
const SLIRP_MISSING: &str = "missing.invalid";
/// Mode 10: the scripted resolver withholds the reply to the first query for
/// this name until the fresh query arrives, then sends that late reply
/// (203.0.113.10) before the fresh answer (203.0.113.20).
const SLIRP_LATE: &str = "late.test";
const SLIRP_FRESH: [u8; 4] = [203, 0, 113, 20];
/// Mode 11 (owner decision 2 Dec 2026): the one approved external HTTP
/// destination, its port and the only request sent there. A redirect or any
/// other status is recorded, never followed.
const INTERNET_PEER: [u8; 4] = [1, 1, 1, 1];
const INTERNET_PORT: u16 = 80;
const INTERNET_REQUEST: &[u8] =
    b"GET / HTTP/1.1\r\nHost: 1.1.1.1\r\nUser-Agent: BaryonOS-N02\r\nConnection: close\r\n\r\n";
/// Bound on the response app B accepts; a longer one fails the case.
const INTERNET_MAX: usize = 4096;
/// C4 resolve-only profile. Mode 15 remains reserved for the subgrant helper.
const WINDOW_RESOLVE_MODE: u64 = 16;
/// N02-T6: the lease comes from QEMU's libslirp DHCP server. App A resolves a
/// public name through the lease DNS server (forwarded by libslirp to the
/// host's real resolver), records the first answer and the answer count and
/// expects NotFound (mode 7), Timeout (mode 8) or ServerFailure (mode 9) for
/// a reserved .invalid name, or in mode 10 a Timeout and then only the fresh
/// answer for a late name, according to the fixture selected by the manifest;
/// app B, without a UDP/53 grant, is refused and fetches over HTTP from the
/// host alias 192.0.2.1, which libslirp translates to the harness oracle.
fn slirp(session: &mut Session<NativeTransport>, slot: usize, first: u16, mode: u64) -> ! {
    let wait = 3000;
    if slot == 0 {
        let start = tick();
        let mut out = [[0; 4]; MAX_RESOLVED];
        let count = loop {
            check(tick() - start < wait, 160);
            match session.resolve(SLIRP_NAME, &mut out) {
                Ok(n) if (1..=MAX_RESOLVED).contains(&n) => break n,
                Err(Error::Service(Status::Again)) => yield_now(),
                _ => fail(161),
            }
        };
        support::put(624, tick());
        support::put(656, u64::from(u32::from_be_bytes(out[0])));
        support::put(664, count as u64);
        if mode == 8 || mode == 10 {
            let name = if mode == 8 { SLIRP_MISSING } else { SLIRP_LATE };
            let budget = 700;
            let start = tick();
            check(
                resolve(session, name, budget) == Err(Error::Service(Status::Timeout)),
                164,
            );
            let elapsed = tick().checked_sub(start).unwrap_or_else(|| fail(165));
            check((DNS_TIMEOUT_TICKS..budget).contains(&elapsed), 165);
            support::put(632, elapsed); // Elapsed ticks of the Timeout (modes 8 and 10).
            if mode == 10 {
                // A fresh query; the late reply to the first one must not answer it.
                let fresh = resolve(session, SLIRP_LATE, budget);
                check(fresh == Ok(SLIRP_FRESH), 166);
                support::put(640, u64::from(u32::from_be_bytes(SLIRP_FRESH)));
            }
        } else if mode == 9 {
            check(
                resolve(session, SLIRP_MISSING, wait) == Err(Error::Service(Status::ServerFailure)),
                167,
            );
            support::put(632, Status::ServerFailure as u64);
        } else {
            check(
                resolve(session, SLIRP_MISSING, wait) == Err(Error::Service(Status::NotFound)),
                163,
            );
            if mode == 12 {
                slirp_link(session, wait);
            }
            if mode == WINDOW_RESOLVE_MODE {
                // Without an SOA the NXDOMAIN is not cacheable (RFC 2308): the
                // repeat queries again and is NotFound again.
                check(
                    resolve(session, SLIRP_MISSING, wait) == Err(Error::Service(Status::NotFound)),
                    168,
                );
                support::put(632, 2);
            }
        }
    } else {
        check(
            resolve(session, SLIRP_NAME, wait) == Err(Error::Service(Status::Access)),
            162,
        );
        bump(624);
        if mode == 11 {
            check(first == INTERNET_PORT, 170);
            internet(session, wait);
        } else if mode != WINDOW_RESOLVE_MODE {
            exercise(session, slot, [192, 0, 2, 1], first, Case::Http, None, wait);
        }
    }
    session.retire().unwrap_or_else(|_| fail(46));
    check(session.is_closed(), 47);
    support::put(528, 1);
    native::exit(0)
}
#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start() -> ! {
    run()
}
#[inline(never)]
fn run() -> ! {
    native::check_abi().unwrap_or_else(|_| fail(1));
    if support::word(32) == u64::from_le_bytes(*b"NETPOL01") {
        policy()
    }
    if support::word(32) == u64::from_le_bytes(*b"NETHLP01") {
        helper()
    }
    if support::word(32) == u64::from_le_bytes(*b"NETAI001") {
        ai_deny()
    }
    check(support::word(32) == u64::from_le_bytes(*b"NETAPP01"), 5);
    let epoch = support::word(40);
    let send = SendEndpoint::from_handle(h(48));
    let receive = ReceiveEndpoint::from_handle(h(56));
    let peer = support::word(64);
    let slot = usize::try_from(support::word(72)).unwrap_or_else(|_| fail(6));
    let own = support::word(80);
    let first = u16::try_from(support::word(88)).unwrap_or_else(|_| fail(7));
    let udp = u16::try_from(support::word(96)).unwrap_or_else(|_| fail(8));
    check(
        epoch != 0 && peer != 0 && own != 0 && peer != own && slot < 2 && first != 0 && udp != 0,
        9,
    );
    if support::word(128) != 0 {
        // Port-sweep profile: no app traffic before the quiescent pre sweep.
        sweep_idle(112, 1);
    }
    if support::word(104) == 5 {
        let start = tick();
        while support::word(112) == 0 {
            check(tick() - start < 500, 109);
            yield_now();
        }
        check(support::word(112) == 1, 110);
    }
    if support::word(104) == 13 {
        // FR-R02 baseline profile: app B starts only after the kernel saw app
        // A, the designated baseline client, exit.
        let start = tick();
        while support::word(112) == 0 {
            check(tick() - start < 3000, 194);
            yield_now();
        }
        check(support::word(112) == 1, 195);
    }
    let mut raw = [0; 1514];
    check(
        native::net_receive(NetworkSource::from_handle(send.handle()), &mut raw).is_err(),
        17,
    );
    bump(480);
    malformed(send, receive, peer, epoch);
    if support::word(104) == 4 {
        exhaustion(send, receive, epoch, peer, slot, first)
    }
    let mut session = Session::new(NativeTransport, epoch, peer, send, receive, 100_000)
        .unwrap_or_else(|_| fail(18));
    support::put(400, 1);
    check(
        session.open([192, 0, 2, 1], first + 5, 300) == Err(Error::Service(Status::Access)),
        19,
    );
    bump(424);
    if support::word(104) == 3 {
        device_reset(&mut session, send, receive, epoch, slot)
    }
    if support::word(104) == 6 {
        dhcp(&mut session, slot, first)
    }
    let mode = support::word(104);
    if matches!(mode, 7..=12 | WINDOW_RESOLVE_MODE) {
        slirp(&mut session, slot, first, mode)
    }
    if support::word(104) == 2 {
        check(slot == 0, 60);
        revoked(&mut session)
    }
    if support::word(104) == 15 {
        check(slot == 1, 221);
        subgranted(&mut session)
    }
    if support::word(104) == 1 {
        check(slot == 0, 48);
        let connection = session
            .open([192, 0, 2, 1], first + 4, 700)
            .unwrap_or_else(|_| fail(49));
        let start = tick();
        while tick() - start < 3 {
            yield_now();
        }
        let packet = Packet::request(
            HeaderFields {
                operation: Operation::State,
                request: 3,
                epoch,
                connection: connection.id(),
                argument: 0,
                address: [0; 4],
                port: 0,
                family: 0,
            },
            &[],
        )
        .unwrap();
        let message = Outgoing::new(wire::TAG, packet.bytes()).unwrap();
        loop {
            check(tick() - start < 100, 50);
            match native::send(send, &message) {
                Ok(()) => break,
                Err(e) if e.is_again() => yield_now(),
                Err(_) => fail(51),
            }
        }
        // Enqueued request, then a real kernel close of the reply receiver:
        // the service's pending reply must get Closed, never a fake ACK.
        native::close(receive.handle()).unwrap_or_else(|_| fail(52));
        // A reply might have reached the queue before close. Publish one more
        // correlated request to force a send against the now-closed receiver;
        // if the service already retired this ingress, Closed is expected.
        let mut confirm = *packet.bytes();
        confirm[8..16].copy_from_slice(&4u64.to_le_bytes());
        let confirm = Outgoing::new(wire::TAG, &confirm).unwrap();
        loop {
            check(tick() - start < 100, 54);
            match native::send(send, &confirm) {
                Ok(()) => break,
                Err(nieuw_os_sdk_runtime::Error::Kernel(-4 | -9 | -10)) => break,
                Err(e) if e.is_again() => yield_now(),
                Err(_) => fail(55),
            }
        }
        native::close(send.handle()).unwrap_or_else(|_| fail(53));
        support::put(536, 1);
        let closed = tick();
        while tick() - closed < 25 {
            yield_now();
        }
        support::put(528, 1);
        native::exit(0)
    }
    let mut previous = None;
    for (offset, case) in [
        Case::Http,
        Case::Refused,
        Case::Reset,
        Case::Retransmit,
        Case::Timeout,
    ]
    .into_iter()
    .enumerate()
    {
        previous = Some(exercise(
            &mut session,
            slot,
            [192, 0, 2, 1],
            first + offset as u16,
            case,
            previous,
            0,
        ));
    }
    let payload = if slot == 0 {
        b"Baryon OS UDP app A"
    } else {
        b"Baryon OS UDP app B"
    };
    let start = tick();
    loop {
        check(tick() - start < 500, 40);
        match session.send_udp([192, 0, 2, 1], udp, payload) {
            Ok(n) => {
                check(n == payload.len(), 41);
                break;
            }
            Err(e) if again(e) => yield_now(),
            Err(_) => fail(42),
        }
    }
    // The peer's bounded four-frame burst exercises malformed/checksum/scope
    // refusal and full-slot preservation while this app does not consume UDP.
    let queued = tick();
    while tick() - queued < 25 {
        yield_now();
    }
    let mut out = [0; DATA];
    loop {
        check(tick() - start < 500, 43);
        match session.receive_udp(&mut out) {
            Ok(n) => {
                check(n == payload.len() && out[..n] == *payload, 44);
                bump(416);
                break;
            }
            Err(e) if again(e) => yield_now(),
            Err(_) => fail(45),
        }
    }
    sweep_hold();
    if support::word(104) == 14 {
        // FR-R02 slice 4: app A leaks one connecting socket and exits without
        // retiring, so the kernel's AFTER sample must exceed BASE.
        session
            .open([192, 0, 2, 1], first + 4, 300)
            .unwrap_or_else(|_| fail(196));
        support::put(528, 1);
        native::exit(0)
    }
    session.retire().unwrap_or_else(|_| fail(46));
    check(session.is_closed(), 47);
    support::put(528, 1);
    native::exit(0)
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    fail(99)
}
