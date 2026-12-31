//! Controlled userspace algorithm tests, without a native kernel or NIC.
use nieuw_os_net_protocol::{build_udp_ipv4, UdpIpv4Tx};
use nieuw_os_net_stack::{Config, PacketDevice, SocketStorage};
use nieuw_os_network_service::{
    wire::{ConnectionState, HeaderFields, Operation, Packet, Status, DATA, FAMILY_IPV6},
    Buffers, Configuration, Destination, Fault, Service,
};
use smoltcp::{
    iface::{Config as IfaceConfig, Interface, SocketSet},
    socket::tcp::{Socket, SocketBuffer},
    time::Instant,
    wire::{EthernetAddress, HardwareAddress, IpCidr, Ipv4Address},
};
const LOCAL: [u8; 4] = [192, 0, 2, 2];
const PEER: [u8; 4] = [192, 0, 2, 1];
fn configuration() -> Configuration {
    Configuration {
        epoch: 19,
        pids: [11, 12],
        link: Config {
            mac: [2, 0, 0, 0, 0, 7],
            ipv4: LOCAL,
            prefix_len: 24,
            random_seed: [7; 32],
        },
        destinations: [
            Destination {
                ipv4: PEER,
                tcp_first: 8080,
                tcp_count: 5,
                udp_port: 9000,
            },
            Destination {
                ipv4: PEER,
                tcp_first: 8090,
                tcp_count: 5,
                udp_port: 9001,
            },
        ],
    }
}
macro_rules! service {
    ($s:ident, $config:expr, $body:block) => {{
        let (mut rx, mut tx) = ([0; 1514], [0; 1514]);
        let mut storage = [SocketStorage::EMPTY, SocketStorage::EMPTY];
        let (mut ra, mut rb, mut ta, mut tb) = ([0; 4096], [0; 4096], [0; 4096], [0; 4096]);
        let mut $s = Service::new(
            $config,
            Buffers {
                storage: &mut storage,
                rx_frame: &mut rx,
                tx_frame: &mut tx,
                rx_sockets: [&mut ra, &mut rb],
                tx_sockets: [&mut ta, &mut tb],
            },
            0,
        )
        .unwrap();
        $body
    }};
}
fn request(
    op: Operation,
    id: u64,
    token: u64,
    arg: u32,
    address: [u8; 4],
    port: u16,
    data: &[u8],
) -> Packet {
    Packet::request(
        HeaderFields {
            operation: op,
            request: id,
            epoch: 19,
            connection: token,
            argument: arg,
            address,
            port,
            family: 0,
        },
        data,
    )
    .unwrap()
}
fn rpc(s: &mut Service<'_>, slot: usize, p: &Packet, tick: u64) -> Packet {
    s.handle(slot, 11 + slot as u64, 0, p.bytes(), tick)
        .unwrap()
        .unwrap()
}
#[test]
fn real_sender_epoch_request_and_connection_owner_are_separate_fences() {
    service!(s, configuration(), {
        let a = request(Operation::OpenTcp, 1, 0, 300, PEER, 8080, &[]);
        assert!(s.handle(0, 12, 0, a.bytes(), 0).unwrap().is_none());
        assert!(s.handle(0, 11, 1, a.bytes(), 0).unwrap().is_none());
        assert_eq!(s.counters().opened, 0);
        let mut malformed = *a.bytes();
        malformed[46] = 1;
        assert_eq!(
            s.handle(0, 11, 0, &malformed, 0).unwrap().unwrap().status(),
            Status::Malformed
        );
        assert_eq!(s.counters().opened, 0);
        let granted = rpc(&mut s, 0, &a, 0);
        assert_eq!(granted.status(), Status::Ok);
        let token = granted.header().connection;
        assert_eq!(rpc(&mut s, 0, &a, 0).status(), Status::Replay);
        let p = request(Operation::State, 2, token, 0, [0; 4], 0, &[]);
        assert_eq!(rpc(&mut s, 1, &p, 0).status(), Status::Stale);
        let mut stale = *p.bytes();
        stale[16..24].copy_from_slice(&18u64.to_le_bytes());
        assert_eq!(
            s.handle(0, 11, 0, &stale, 0).unwrap().unwrap().status(),
            Status::Stale
        );
        assert_eq!(rpc(&mut s, 0, &p, 0).status(), Status::Ok);
        assert_eq!(s.counters().opened, 1);
    });
}
#[test]
fn whitelist_close_timeout_and_retire_do_not_grant_authority() {
    service!(s, configuration(), {
        for (id, ip, port) in [(1, PEER, 8090), (2, [192, 0, 2, 3], 8080)] {
            assert_eq!(
                rpc(
                    &mut s,
                    0,
                    &request(Operation::OpenTcp, id, 0, 300, ip, port, &[]),
                    0
                )
                .status(),
                Status::Access
            );
        }
        let a = rpc(
            &mut s,
            0,
            &request(Operation::OpenTcp, 3, 0, 3, PEER, 8080, &[]),
            0,
        );
        let token = a.header().connection;
        assert_eq!(
            rpc(
                &mut s,
                0,
                &request(Operation::OpenTcp, 4, 0, 300, PEER, 8081, &[]),
                0
            )
            .status(),
            Status::Busy
        );
        s.poll(3).unwrap();
        let state = rpc(
            &mut s,
            0,
            &request(Operation::State, 5, token, 0, [0; 4], 0, &[]),
            3,
        );
        assert_eq!(state.header().argument, ConnectionState::TimedOut as u32);
        assert_eq!(
            rpc(
                &mut s,
                0,
                &request(Operation::SendTcp, 6, token, 1, [0; 4], 0, b"x"),
                3
            )
            .status(),
            Status::Closed
        );
        assert_eq!(
            rpc(
                &mut s,
                0,
                &request(Operation::Retire, 7, 0, 0, [0; 4], 0, &[]),
                3
            )
            .status(),
            Status::Ok
        );
        assert_eq!(s.retired_mask(), 1);
        assert_eq!(
            rpc(
                &mut s,
                0,
                &request(Operation::OpenTcp, 8, 0, 300, PEER, 8080, &[]),
                3
            )
            .status(),
            Status::Closed
        );
        assert_eq!(s.poll(2), Err(Fault::Clock));
        assert_eq!(s.ingress(&[0; 14], 2), Err(Fault::Clock));
    });
}
fn datagram(slot: usize, source_port: u16, data: &[u8]) -> Vec<u8> {
    let mut frame = [0; 1514];
    let n = build_udp_ipv4(
        UdpIpv4Tx {
            destination_mac: [2, 0, 0, 0, 0, 7],
            source_mac: [2, 0, 0, 0, 0, 1],
            source_ipv4: PEER,
            destination_ipv4: LOCAL,
            source_port,
            destination_port: 45000 + slot as u16,
            identification: 1,
            ttl: 64,
            mtu: 1500,
        },
        data,
        &mut frame,
    )
    .unwrap();
    frame[..n].to_vec()
}
#[test]
fn udp_corruption_scope_and_full_slot_preserve_first_datagram() {
    service!(s, configuration(), {
        let mut broken = datagram(0, 9000, b"first");
        broken[40] ^= 1;
        s.ingress(&broken, 0).unwrap();
        s.ingress(&datagram(0, 9001, b"wrong-owner"), 0).unwrap();
        s.ingress(&datagram(0, 9000, &[1; DATA + 1]), 0).unwrap();
        s.ingress(&datagram(0, 9000, b"first"), 0).unwrap();
        s.ingress(&datagram(0, 9000, b"overwrite"), 0).unwrap();
        s.ingress(&datagram(1, 9001, b"second-app"), 0).unwrap();
        let p = request(Operation::ReceiveUdp, 1, 0, 0, [0; 4], 0, &[]);
        assert_eq!(rpc(&mut s, 0, &p, 0).data(), b"first");
        assert_eq!(rpc(&mut s, 1, &p, 0).data(), b"second-app");
        assert_eq!(
            rpc(
                &mut s,
                0,
                &request(Operation::ReceiveUdp, 2, 0, 0, [0; 4], 0, &[]),
                0
            )
            .status(),
            Status::Again
        );
        let c = s.counters();
        assert_eq!(c.malformed_frames, 3);
        assert_eq!(c.dropped_datagrams, 1);
        assert_eq!(c.udp_received, 2);
    });
}
/// N04: every UDP destination port, from each owner's granted source port and
/// from an ungranted one. Only each owner's own (source, 45000 + slot) pair is
/// delivered; nothing else is queued and no probe produces any frame.
#[test]
fn every_udp_destination_port_is_closed_except_each_owners_grant() {
    service!(s, configuration(), {
        s.poll(0).unwrap();
        assert!(s.transmission_at(0).unwrap().is_none());
        let mut frame = [0; 1514];
        for source_port in [9000, 9001, 9002] {
            for destination_port in 0..=u16::MAX {
                let n = build_udp_ipv4(
                    UdpIpv4Tx {
                        destination_mac: [2, 0, 0, 0, 0, 7],
                        source_mac: [2, 0, 0, 0, 0, 1],
                        source_ipv4: PEER,
                        destination_ipv4: LOCAL,
                        source_port,
                        destination_port,
                        identification: 1,
                        ttl: 64,
                        mtu: 1500,
                    },
                    b"sweep",
                    &mut frame,
                )
                .unwrap();
                s.ingress(&frame[..n], 0).unwrap();
            }
        }
        s.poll(0).unwrap();
        assert!(
            s.transmission_at(0).unwrap().is_none(),
            "no reply to any probe"
        );
        let c = s.counters();
        assert_eq!((c.udp_received, c.dropped_datagrams), (2, 0));
        assert_eq!(c.malformed_frames, 3 * 65_536 - 2);
        let p = request(Operation::ReceiveUdp, 1, 0, 0, [0; 4], 0, &[]);
        assert_eq!(rpc(&mut s, 0, &p, 0).data(), b"sweep");
        assert_eq!(rpc(&mut s, 1, &p, 0).data(), b"sweep");
    });
}
#[test]
fn subnet_broadcast_and_network_destination_are_rejected() {
    for last in [0, 255] {
        let mut c = configuration();
        c.destinations[0].ipv4[3] = last;
        let (mut rx, mut tx) = ([0; 1514], [0; 1514]);
        let mut storage = [SocketStorage::EMPTY, SocketStorage::EMPTY];
        let (mut ra, mut rb, mut ta, mut tb) = ([0; 4096], [0; 4096], [0; 4096], [0; 4096]);
        assert!(matches!(
            Service::new(
                c,
                Buffers {
                    storage: &mut storage,
                    rx_frame: &mut rx,
                    tx_frame: &mut tx,
                    rx_sockets: [&mut ra, &mut rb],
                    tx_sockets: [&mut ta, &mut tb]
                },
                0
            ),
            Err(Fault::Configuration)
        ));
    }
}
#[test]
fn two_ipc_owners_fill_real_tcp_buffers_recover_backpressure_and_close() {
    service!(service, configuration(), {
        let (mut rx, mut tx) = ([0; 1514], [0; 1514]);
        let mut dev = PacketDevice::new(&mut rx, &mut tx);
        let mut config = IfaceConfig::new(HardwareAddress::Ethernet(EthernetAddress([
            2, 0, 0, 0, 0, 1,
        ])));
        config.random_seed = [3; 32];
        let mut peer = Interface::new(config, &mut dev, Instant::ZERO);
        peer.update_ip_addrs(|ips| {
            ips.push(IpCidr::new(Ipv4Address::new(192, 0, 2, 1).into(), 24))
                .unwrap()
        });
        let mut storage = [SocketStorage::EMPTY, SocketStorage::EMPTY];
        let mut sockets = SocketSet::new(&mut storage[..]);
        let (mut ra, mut rb, mut ta, mut tb) = ([0; 4096], [0; 4096], [0; 4096], [0; 4096]);
        let mut sa = Socket::new(
            SocketBuffer::new(&mut ra[..]),
            SocketBuffer::new(&mut ta[..]),
        );
        sa.set_ack_delay(None);
        sa.listen(8080).unwrap();
        let mut sb = Socket::new(
            SocketBuffer::new(&mut rb[..]),
            SocketBuffer::new(&mut tb[..]),
        );
        sb.set_ack_delay(None);
        sb.listen(8090).unwrap();
        let handles = [sockets.add(sa), sockets.add(sb)];
        let mut ids = [1u64; 2];
        let mut tokens = [0; 2];
        for slot in 0..2 {
            tokens[slot] = rpc(
                &mut service,
                slot,
                &request(
                    Operation::OpenTcp,
                    ids[slot],
                    0,
                    2000,
                    PEER,
                    8080 + slot as u16 * 10,
                    &[],
                ),
                0,
            )
            .header()
            .connection;
            ids[slot] += 1;
        }
        let mut filled = [false; 2];
        let mut backpressure = [false; 2];
        let mut client_read = [Vec::new(), Vec::new()];
        let mut server_read = [Vec::new(), Vec::new()];
        let mut peer_closed = [false; 2];
        let mut closed = [false; 2];
        for tick in 0..2200 {
            service.poll(tick).unwrap();
            if let Some(frame) = service.transmission() {
                let id = frame.id;
                dev.push(frame.bytes).unwrap();
                service.complete_transmission(id).unwrap();
            }
            let now = Instant::from_micros(tick as i64 * 10_000);
            peer.poll_maintenance(now);
            peer.poll_ingress_single(now, &mut dev, &mut sockets);
            for slot in 0..2 {
                let state = rpc(
                    &mut service,
                    slot,
                    &request(Operation::State, ids[slot], tokens[slot], 0, [0; 4], 0, &[]),
                    tick,
                )
                .header()
                .argument;
                ids[slot] += 1;
                if state == ConnectionState::Established as u32 && !filled[slot] {
                    let body = [b'a' + slot as u8; DATA];
                    let mut sent = 0;
                    for _ in 0..24 {
                        let reply = rpc(
                            &mut service,
                            slot,
                            &request(
                                Operation::SendTcp,
                                ids[slot],
                                tokens[slot],
                                DATA as u32,
                                [0; 4],
                                0,
                                &body,
                            ),
                            tick,
                        );
                        ids[slot] += 1;
                        if reply.status() == Status::Again {
                            backpressure[slot] = true;
                            break;
                        }
                        assert_eq!(reply.status(), Status::Ok);
                        sent += reply.header().argument as usize;
                    }
                    assert_eq!(sent, 4096);
                    filled[slot] = true;
                }
                let socket = sockets.get_mut::<Socket>(handles[slot]);
                if socket.can_recv() {
                    let mut buf = [0; 4096];
                    let n = socket.recv_slice(&mut buf).unwrap();
                    server_read[slot].extend_from_slice(&buf[..n]);
                }
                if server_read[slot].len() == 4096 && !peer_closed[slot] {
                    assert!(server_read[slot].iter().all(|b| *b == b'a' + slot as u8));
                    assert_eq!(socket.send_slice(&server_read[slot]).unwrap(), 4096);
                    socket.close();
                    peer_closed[slot] = true;
                }
                if filled[slot] {
                    let reply = rpc(
                        &mut service,
                        slot,
                        &request(
                            Operation::ReceiveTcp,
                            ids[slot],
                            tokens[slot],
                            0,
                            [0; 4],
                            0,
                            &[],
                        ),
                        tick,
                    );
                    ids[slot] += 1;
                    if reply.status() == Status::Ok {
                        client_read[slot].extend_from_slice(reply.data());
                    }
                }
                if state == ConnectionState::PeerClosed as u32
                    && client_read[slot].len() == 4096
                    && !closed[slot]
                {
                    assert_eq!(
                        rpc(
                            &mut service,
                            slot,
                            &request(
                                Operation::CloseTcp,
                                ids[slot],
                                tokens[slot],
                                0,
                                [0; 4],
                                0,
                                &[]
                            ),
                            tick
                        )
                        .status(),
                        Status::Ok
                    );
                    ids[slot] += 1;
                    closed[slot] = true;
                }
            }
            peer.poll_egress(now, &mut dev, &mut sockets);
            if let Some(frame) = dev.transmission() {
                let id = frame.id;
                service.ingress(frame.bytes, tick).unwrap();
                dev.complete(id).unwrap();
            }
            if closed.iter().all(|x| *x)
                && (0..2).all(|slot| {
                    let r = rpc(
                        &mut service,
                        slot,
                        &request(Operation::State, ids[slot], tokens[slot], 0, [0; 4], 0, &[]),
                        tick,
                    );
                    ids[slot] += 1;
                    r.header().argument == ConnectionState::Closed as u32
                })
            {
                break;
            }
        }
        assert_eq!(backpressure, [true; 2]);
        assert_eq!(closed, [true; 2]);
        assert_eq!(client_read, server_read);
        for (slot, id) in ids.into_iter().enumerate() {
            assert_eq!(
                rpc(
                    &mut service,
                    slot,
                    &request(Operation::Retire, id, 0, 0, [0; 4], 0, &[]),
                    2200
                )
                .status(),
                Status::Ok
            );
        }
        service.poll(2200).unwrap();
        assert!(service.clean());
        assert_eq!(service.counters().sent, 8192);
        assert_eq!(service.counters().received, 8192);
    });
}

#[test]
fn more_connections_than_ports_leave_both_owners_a_port() {
    service!(s, configuration(), {
        for turn in 0..12768u64 {
            let opened = rpc(
                &mut s,
                0,
                &request(Operation::OpenTcp, turn * 2 + 1, 0, 300, PEER, 8080, &[]),
                0,
            );
            assert_eq!(opened.status(), Status::Ok);
            assert_eq!(
                rpc(
                    &mut s,
                    0,
                    &request(
                        Operation::CloseTcp,
                        turn * 2 + 2,
                        opened.header().connection,
                        0,
                        [0; 4],
                        0,
                        &[]
                    ),
                    0
                )
                .status(),
                Status::Ok
            );
        }
        assert_eq!(
            rpc(
                &mut s,
                0,
                &request(Operation::OpenTcp, 25537, 0, 300, PEER, 8080, &[]),
                0
            )
            .status(),
            Status::Ok
        );
        let b = rpc(
            &mut s,
            1,
            &request(Operation::OpenTcp, 1, 0, 300, PEER, 8090, &[]),
            0,
        );
        assert_eq!(b.status(), Status::Ok);
        assert_eq!(
            rpc(
                &mut s,
                1,
                &request(
                    Operation::State,
                    2,
                    b.header().connection,
                    0,
                    [0; 4],
                    0,
                    &[]
                ),
                0
            )
            .header()
            .argument,
            ConnectionState::Connecting as u32
        );
        assert_eq!(s.counters().opened, 12770);
    });
}

#[test]
fn terminal_channel_failure_retires_one_slot_without_releasing_live_transmission() {
    service!(s, configuration(), {
        for slot in 0..2 {
            assert_eq!(
                rpc(
                    &mut s,
                    slot,
                    &request(
                        Operation::OpenTcp,
                        1,
                        0,
                        300,
                        PEER,
                        8080 + slot as u16 * 10,
                        &[]
                    ),
                    0
                )
                .status(),
                Status::Ok
            );
        }
        s.poll(0).unwrap();
        let frame = s.transmission().unwrap();
        let (id, bytes) = (frame.id, frame.bytes.to_vec());
        s.retire_slot(0, 0).unwrap();
        assert_eq!(s.retired_mask(), 1);
        assert_eq!(s.transmission().unwrap().id, id);
        assert_eq!(s.transmission().unwrap().bytes, bytes);
        assert_eq!(s.complete_transmission(id + 1), Err(Fault::Transport));
        s.complete_transmission(id).unwrap();
        s.poll(1).unwrap();
        assert_eq!(
            rpc(
                &mut s,
                0,
                &request(Operation::OpenTcp, 2, 0, 300, PEER, 8080, &[]),
                1
            )
            .status(),
            Status::Closed
        );
        assert_eq!(
            rpc(
                &mut s,
                1,
                &request(Operation::State, 2, 258, 0, [0; 4], 0, &[]),
                1
            )
            .status(),
            Status::Ok
        );
    });
}

/// One controlled smoltcp peer listening on `PEER:8080` for slot 0.
macro_rules! peer {
    ($dev:ident, $peer:ident, $sockets:ident, $handle:ident, $body:block) => {{
        let (mut prx, mut ptx) = ([0; 1514], [0; 1514]);
        let mut $dev = PacketDevice::new(&mut prx, &mut ptx);
        let mut config = IfaceConfig::new(HardwareAddress::Ethernet(EthernetAddress([
            2, 0, 0, 0, 0, 1,
        ])));
        config.random_seed = [3; 32];
        let mut $peer = Interface::new(config, &mut $dev, Instant::ZERO);
        $peer.update_ip_addrs(|ips| {
            ips.push(IpCidr::new(Ipv4Address::new(192, 0, 2, 1).into(), 24))
                .unwrap()
        });
        let mut pstorage = [SocketStorage::EMPTY];
        let mut $sockets = SocketSet::new(&mut pstorage[..]);
        let (mut pr, mut pt) = ([0; 4096], [0; 4096]);
        let mut socket = Socket::new(
            SocketBuffer::new(&mut pr[..]),
            SocketBuffer::new(&mut pt[..]),
        );
        socket.set_ack_delay(None);
        socket.listen(8080).unwrap();
        let $handle = $sockets.add(socket);
        $body
    }};
}
/// Exchange at most one frame per direction between the service and the peer.
fn step(
    service: &mut Service<'_>,
    dev: &mut PacketDevice<'_>,
    peer: &mut Interface,
    sockets: &mut SocketSet<'_>,
    tick: u64,
    echo: Option<smoltcp::iface::SocketHandle>,
) {
    service.poll(tick).unwrap();
    if let Some(frame) = service.transmission() {
        let id = frame.id;
        dev.push(frame.bytes).unwrap();
        service.complete_transmission(id).unwrap();
    }
    let now = Instant::from_micros(tick as i64 * 10_000);
    peer.poll_maintenance(now);
    peer.poll_ingress_single(now, dev, sockets);
    if let Some(handle) = echo {
        let socket = sockets.get_mut::<Socket>(handle);
        if socket.can_recv() && socket.can_send() {
            let mut buf = [0; 64];
            let n = socket.recv_slice(&mut buf).unwrap();
            assert_eq!(socket.send_slice(&buf[..n]).unwrap(), n);
        }
    }
    peer.poll_egress(now, dev, sockets);
    if let Some(frame) = dev.transmission() {
        let id = frame.id;
        service.ingress(frame.bytes, tick).unwrap();
        dev.complete(id).unwrap();
    }
}
fn tcp_state(s: &mut Service<'_>, id: &mut u64, token: u64, tick: u64) -> u32 {
    *id += 1;
    rpc(
        s,
        0,
        &request(Operation::State, *id, token, 0, [0; 4], 0, &[]),
        tick,
    )
    .header()
    .argument
}
fn tcp_rpc(
    s: &mut Service<'_>,
    id: &mut u64,
    op: Operation,
    token: u64,
    data: &[u8],
    tick: u64,
) -> Packet {
    *id += 1;
    rpc(
        s,
        0,
        &request(op, *id, token, data.len() as u32, [0; 4], 0, data),
        tick,
    )
}
/// A connect timeout is terminal for reads, just as it is for writes. The
/// diagnostic TimedOut state must not turn an aborted socket into a retry loop.
#[test]
fn receive_after_connect_timeout_reports_terminal_closed() {
    service!(s, configuration(), {
        let mut id = 1;
        let token = rpc(
            &mut s,
            0,
            &request(Operation::OpenTcp, id, 0, 3, PEER, 8080, &[]),
            0,
        )
        .header()
        .connection;
        assert_eq!(
            tcp_rpc(&mut s, &mut id, Operation::ReceiveTcp, token, &[], 0).status(),
            Status::Again
        );
        for tick in 3..=5 {
            s.poll(tick).unwrap();
            assert_eq!(
                tcp_state(&mut s, &mut id, token, tick),
                ConnectionState::TimedOut as u32
            );
            let received = tcp_rpc(&mut s, &mut id, Operation::ReceiveTcp, token, &[], tick);
            assert_eq!(received.status(), Status::Closed);
            assert!(received.data().is_empty());
        }
        assert_eq!(s.counters().received, 0);
        assert_eq!(s.counters().rejected, 0);
        assert_eq!(
            tcp_rpc(&mut s, &mut id, Operation::ReceiveTcp, token ^ 1, &[], 5).status(),
            Status::Stale
        );
        // Reopening resets the timeout diagnostic and changes the token. A
        // newly connecting socket still asks the caller to retry its read.
        id += 1;
        let reopened = rpc(
            &mut s,
            0,
            &request(Operation::OpenTcp, id, 0, 300, PEER, 8080, &[]),
            5,
        );
        assert_eq!(reopened.status(), Status::Ok);
        let next_token = reopened.header().connection;
        assert_ne!(token, next_token);
        assert_eq!(
            tcp_rpc(&mut s, &mut id, Operation::ReceiveTcp, token, &[], 5).status(),
            Status::Stale
        );
        assert_eq!(
            tcp_state(&mut s, &mut id, next_token, 5),
            ConnectionState::Connecting as u32
        );
        assert_eq!(
            tcp_rpc(&mut s, &mut id, Operation::ReceiveTcp, next_token, &[], 5).status(),
            Status::Again
        );
    });
}
/// PR #127 regression: the OpenTcp deadline bounds only connection setup. An
/// established connection with ongoing traffic must survive well past it, and
/// an idle one is still ended by the stack's own inactivity timeout.
#[test]
fn established_connection_with_traffic_outlives_connect_deadline() {
    const DEADLINE: u32 = 30;
    service!(s, configuration(), {
        peer!(dev, peer, sockets, handle, {
            let mut id = 1;
            let token = rpc(
                &mut s,
                0,
                &request(Operation::OpenTcp, id, 0, DEADLINE, PEER, 8080, &[]),
                0,
            )
            .header()
            .connection;
            let (mut established_at, mut echoed, mut last_echo) = (None, 0, 0);
            for tick in 0..=200 {
                step(
                    &mut s,
                    &mut dev,
                    &mut peer,
                    &mut sockets,
                    tick,
                    Some(handle),
                );
                let state = tcp_state(&mut s, &mut id, token, tick);
                assert_ne!(state, ConnectionState::TimedOut as u32, "tick {tick}");
                if state != ConnectionState::Established as u32 {
                    assert!(established_at.is_none(), "dropped at tick {tick}: {state}");
                    continue;
                }
                if established_at.is_none() {
                    established_at = Some(tick);
                }
                if tick % 5 == 0 {
                    let sent = tcp_rpc(&mut s, &mut id, Operation::SendTcp, token, b"p", tick);
                    assert_eq!(sent.status(), Status::Ok, "tick {tick}");
                }
                let got = tcp_rpc(&mut s, &mut id, Operation::ReceiveTcp, token, &[], tick);
                if got.status() == Status::Ok {
                    assert!(got.data().iter().all(|b| *b == b'p'));
                    echoed += got.data().len();
                    last_echo = tick;
                }
            }
            assert!(established_at.unwrap() < u64::from(DEADLINE));
            assert!(last_echo > 3 * u64::from(DEADLINE));
            assert!(echoed > 30);
            assert_eq!(
                tcp_state(&mut s, &mut id, token, 200),
                ConnectionState::Established as u32
            );
            // Without traffic the stack inactivity timeout still applies: it is
            // reported as Closed (not a service TimedOut) and sending is terminal.
            let mut closed_at = None;
            for tick in 201..=400 {
                step(
                    &mut s,
                    &mut dev,
                    &mut peer,
                    &mut sockets,
                    tick,
                    Some(handle),
                );
                let state = tcp_state(&mut s, &mut id, token, tick);
                assert_ne!(state, ConnectionState::TimedOut as u32, "tick {tick}");
                if state == ConnectionState::Closed as u32 {
                    closed_at = Some(tick);
                    break;
                }
            }
            let closed_at = closed_at.expect("idle connection must hit stack inactivity timeout");
            assert_eq!(
                tcp_rpc(
                    &mut s,
                    &mut id,
                    Operation::SendTcp,
                    token,
                    b"late",
                    closed_at
                )
                .status(),
                Status::Closed
            );
        });
    });
}
/// PR #127 regression: a reset connection is terminal for SendTcp, analogous
/// to ReceiveTcp, while a still-connecting socket only asks to retry.
#[test]
fn send_after_peer_reset_reports_terminal_closed() {
    service!(s, configuration(), {
        peer!(dev, peer, sockets, handle, {
            let mut id = 1;
            let token = rpc(
                &mut s,
                0,
                &request(Operation::OpenTcp, id, 0, 3000, PEER, 8080, &[]),
                0,
            )
            .header()
            .connection;
            assert_eq!(
                tcp_rpc(&mut s, &mut id, Operation::SendTcp, token, b"early", 0).status(),
                Status::Again
            );
            let mut tick = 0;
            while tcp_state(&mut s, &mut id, token, tick) != ConnectionState::Established as u32 {
                step(&mut s, &mut dev, &mut peer, &mut sockets, tick, None);
                tick += 1;
                assert!(tick < 100, "handshake did not complete");
            }
            sockets.get_mut::<Socket>(handle).abort();
            while tcp_state(&mut s, &mut id, token, tick) != ConnectionState::Closed as u32 {
                step(&mut s, &mut dev, &mut peer, &mut sockets, tick, None);
                tick += 1;
                assert!(tick < 200, "reset was not observed");
            }
            let counters = s.counters();
            for (op, data) in [
                (Operation::SendTcp, &b"x"[..]),
                (Operation::ReceiveTcp, &[][..]),
            ] {
                assert_eq!(
                    tcp_rpc(&mut s, &mut id, op, token, data, tick).status(),
                    Status::Closed
                );
            }
            assert_eq!(s.counters().rejected, counters.rejected);
            assert_eq!(s.counters().sent, counters.sent);
            // Terminal status grants nothing: a foreign token stays stale.
            assert_eq!(
                tcp_rpc(&mut s, &mut id, Operation::SendTcp, token ^ 1, b"x", tick).status(),
                Status::Stale
            );
        });
    });
}

/// N04: a trusted revocation aborts the live connection on the wire and every
/// later open/data operation of that owner fails with Access, while the other
/// owner keeps its own grant and cleanup operations remain available.
#[test]
fn revocation_resets_live_connection_and_denies_further_use() {
    service!(s, configuration(), {
        peer!(dev, peer, sockets, handle, {
            let mut id = 1;
            let token = rpc(
                &mut s,
                0,
                &request(Operation::OpenTcp, id, 0, 3000, PEER, 8080, &[]),
                0,
            )
            .header()
            .connection;
            let mut tick = 0;
            while tcp_state(&mut s, &mut id, token, tick) != ConnectionState::Established as u32 {
                step(&mut s, &mut dev, &mut peer, &mut sockets, tick, None);
                tick += 1;
                assert!(tick < 100, "handshake did not complete");
            }
            assert_eq!(
                tcp_rpc(&mut s, &mut id, Operation::SendTcp, token, b"hi", tick).status(),
                Status::Ok
            );
            while sockets.get_mut::<Socket>(handle).recv_queue() < 2 {
                step(&mut s, &mut dev, &mut peer, &mut sockets, tick, None);
                tick += 1;
                assert!(tick < 200, "data did not reach the peer");
            }
            assert_eq!(s.revoked_mask(), 0);
            s.revoke(0, tick).unwrap();
            assert_eq!(s.revoked_mask(), 1);
            while sockets.get_mut::<Socket>(handle).is_active() {
                step(&mut s, &mut dev, &mut peer, &mut sockets, tick, None);
                tick += 1;
                assert!(tick < 300, "peer never observed the reset");
            }
            assert_eq!(
                tcp_state(&mut s, &mut id, token, tick),
                ConnectionState::Closed as u32
            );
            let rejected = s.counters().rejected;
            let (sent, opened) = (s.counters().sent, s.counters().opened);
            for (op, port, data) in [
                (Operation::SendTcp, 0, &b"x"[..]),
                (Operation::ReceiveTcp, 0, &[][..]),
                (Operation::OpenTcp, 8081, &[][..]),
                (Operation::SendUdp, 9000, &b"u"[..]),
                (Operation::ReceiveUdp, 0, &[][..]),
            ] {
                id += 1;
                let address = if port == 0 { [0; 4] } else { PEER };
                let t = if matches!(op, Operation::SendTcp | Operation::ReceiveTcp) {
                    token
                } else {
                    0
                };
                let argument = if op == Operation::OpenTcp {
                    300
                } else {
                    data.len() as u32
                };
                assert_eq!(
                    rpc(
                        &mut s,
                        0,
                        &request(op, id, t, argument, address, port, data),
                        tick
                    )
                    .status(),
                    Status::Access,
                    "{op:?} after revocation"
                );
            }
            assert_eq!(s.counters().rejected, rejected + 5);
            assert_eq!((s.counters().sent, s.counters().opened), (sent, opened));
            assert!(
                s.transmission().is_none(),
                "denied requests emitted traffic"
            );
            // The other owner's grant is independent of the revocation.
            assert_eq!(
                rpc(
                    &mut s,
                    1,
                    &request(Operation::OpenTcp, 1, 0, 300, PEER, 8090, &[]),
                    tick
                )
                .status(),
                Status::Ok
            );
            for (op, t) in [(Operation::CloseTcp, token), (Operation::Retire, 0)] {
                assert_eq!(
                    tcp_rpc(&mut s, &mut id, op, t, &[], tick).status(),
                    Status::Ok
                );
            }
            assert_eq!(s.retired_mask(), 1);
            assert_eq!(s.revoke(2, tick), Err(Fault::Configuration));
        });
    });
}

/// Revocation also drops a datagram already buffered for the owner and stops
/// accepting new ones; nothing reaches a later ReceiveUdp.
#[test]
fn revocation_drops_buffered_and_later_udp() {
    service!(s, configuration(), {
        s.ingress(&datagram(0, 9000, b"before"), 0).unwrap();
        assert_eq!(s.counters().udp_received, 1);
        s.revoke(0, 0).unwrap();
        let (malformed, rejected) = (s.counters().malformed_frames, s.counters().rejected);
        s.ingress(&datagram(0, 9000, b"after"), 0).unwrap();
        assert_eq!(s.counters().udp_received, 1);
        // A well-formed datagram for a revoked owner is a policy refusal.
        assert_eq!(s.counters().malformed_frames, malformed);
        assert_eq!(s.counters().rejected, rejected + 1);
        let reply = rpc(
            &mut s,
            0,
            &request(Operation::ReceiveUdp, 1, 0, 0, [0; 4], 0, &[]),
            0,
        );
        assert_eq!(reply.status(), Status::Access);
        assert!(reply.data().is_empty());
    });
}

fn tcp_flags_and_payload(frame: &[u8]) -> (u8, usize) {
    let ip = &frame[14..];
    let header = usize::from(ip[0] & 15) * 4;
    let total = usize::from(u16::from_be_bytes([ip[2], ip[3]]));
    let tcp = &ip[header..total];
    (tcp[13], tcp.len() - usize::from(tcp[12] >> 4) * 4)
}

/// Integrator review of #215: a data frame already built in the shared TX
/// slot, but not yet handed to the device, must not leave after revocation.
/// Only the abort's payload-free RST may follow.
#[test]
fn revocation_discards_unpublished_data_frame_but_keeps_reset() {
    service!(s, configuration(), {
        peer!(dev, peer, sockets, _handle, {
            let mut id = 1;
            let token = rpc(
                &mut s,
                0,
                &request(Operation::OpenTcp, id, 0, 3000, PEER, 8080, &[]),
                0,
            )
            .header()
            .connection;
            let mut tick = 0;
            while tcp_state(&mut s, &mut id, token, tick) != ConnectionState::Established as u32 {
                step(&mut s, &mut dev, &mut peer, &mut sockets, tick, None);
                tick += 1;
                assert!(tick < 100, "handshake did not complete");
            }
            // Drain whatever handshake frame is still queued, then build data.
            while let Some(frame) = s.transmission() {
                let id = frame.id;
                dev.push(frame.bytes).unwrap();
                s.complete_transmission(id).unwrap();
                s.poll(tick).unwrap();
            }
            assert_eq!(
                tcp_rpc(
                    &mut s,
                    &mut id,
                    Operation::SendTcp,
                    token,
                    b"SECRETDATA",
                    tick
                )
                .status(),
                Status::Ok
            );
            s.poll(tick).unwrap();
            let built = s.transmission().expect("data frame built");
            assert_eq!(tcp_flags_and_payload(built.bytes).1, 10);
            assert!(!s.discard_revoked_unpublished().unwrap(), "not yet revoked");
            s.revoke(0, tick).unwrap();
            assert!(s.discard_revoked_unpublished().unwrap());
            assert_eq!(s.counters().revoked_frames_discarded, 1);
            assert!(s.transmission().is_none());
            s.poll(tick + 1).unwrap();
            let reset = s.transmission().expect("abort RST queued");
            let (flags, payload) = tcp_flags_and_payload(reset.bytes);
            assert!(flags & 4 != 0 && payload == 0, "only a bare RST may follow");
            // The RST is not owner data: the fence leaves it for publication.
            assert!(!s.discard_revoked_unpublished().unwrap());
            assert!(s.transmission().is_some());
        });
    });
}

/// Edge cases pinned by review: revoke in SynSent, twice, on a slot that never
/// opened, and after Retire/retire_slot. None may fault or grant anything.
#[test]
fn revocation_edge_cases_are_idempotent_and_grant_nothing() {
    service!(s, configuration(), {
        let syn = rpc(
            &mut s,
            0,
            &request(Operation::OpenTcp, 1, 0, 300, PEER, 8080, &[]),
            0,
        );
        assert_eq!(syn.status(), Status::Ok);
        let token = syn.header().connection;
        s.poll(0).unwrap();
        s.revoke(0, 0).unwrap();
        s.revoke(0, 0).unwrap();
        assert_eq!(s.revoked_mask(), 1);
        assert_eq!(
            rpc(
                &mut s,
                0,
                &request(Operation::State, 2, token, 0, [0; 4], 0, &[]),
                0
            )
            .header()
            .argument,
            ConnectionState::Closed as u32
        );
        // Slot 1 never opened: revocation is still a valid, closed state.
        s.revoke(1, 0).unwrap();
        assert_eq!(s.revoked_mask(), 3);
        assert_eq!(
            rpc(
                &mut s,
                1,
                &request(Operation::OpenTcp, 1, 0, 300, PEER, 8090, &[]),
                0
            )
            .status(),
            Status::Access
        );
        for (slot, id) in [(0, 3), (1, 2)] {
            assert_eq!(
                rpc(
                    &mut s,
                    slot,
                    &request(Operation::Retire, id, 0, 0, [0; 4], 0, &[]),
                    0
                )
                .status(),
                Status::Ok
            );
            // After Retire a revoke is harmless; requests stay Closed.
            s.revoke(slot, 0).unwrap();
        }
        assert_eq!(s.retired_mask(), 3);
        assert_eq!(
            rpc(
                &mut s,
                0,
                &request(Operation::OpenTcp, 4, 0, 300, PEER, 8080, &[]),
                0
            )
            .status(),
            Status::Closed
        );
    });
    service!(s, configuration(), {
        s.retire_slot(0, 0).unwrap();
        s.revoke(0, 0).unwrap();
        assert_eq!((s.retired_mask(), s.revoked_mask()), (1, 1));
    });
}
#[test]
fn live_socket_count_returns_to_baseline_only_after_every_owner_closes() {
    service!(s, configuration(), {
        let baseline = s.live_sockets();
        assert_eq!(baseline, 0);
        // Rejected opens never create a socket.
        let denied = request(Operation::OpenTcp, 1, 0, 300, PEER, 8090, &[]);
        assert_eq!(rpc(&mut s, 0, &denied, 0).status(), Status::Access);
        assert_eq!(s.live_sockets(), baseline);
        let a = rpc(
            &mut s,
            0,
            &request(Operation::OpenTcp, 2, 0, 300, PEER, 8080, &[]),
            0,
        );
        assert_eq!(a.status(), Status::Ok);
        let b = rpc(
            &mut s,
            1,
            &request(Operation::OpenTcp, 3, 0, 300, PEER, 8090, &[]),
            0,
        );
        assert_eq!(b.status(), Status::Ok);
        assert_eq!(s.live_sockets(), 2);
        // A leak: owner 0 closes, owner 1 never does. The count must differ.
        let close = |token| request(Operation::CloseTcp, 4, token, 0, [0; 4], 0, &[]);
        assert_eq!(
            rpc(&mut s, 0, &close(a.header().connection), 1).status(),
            Status::Ok
        );
        s.poll(2).unwrap();
        assert_eq!(s.live_sockets(), 1);
        assert_ne!(s.live_sockets(), baseline);
        // Revoke aborts the remaining socket; the count is back to baseline.
        s.revoke(1, 3).unwrap();
        s.poll(4).unwrap();
        assert_eq!(s.live_sockets(), baseline);
        // Retire after the count settled keeps it there and grants nothing.
        s.retire_all(5).unwrap();
        s.poll(6).unwrap();
        assert_eq!(s.live_sockets(), baseline);
    });
}

#[test]
fn live_socket_count_returns_to_baseline_after_connect_timeout_and_retire() {
    // A blackholed connect must not false-fail the marker: after the connect
    // timeout the socket no longer counts as live.
    service!(s, configuration(), {
        let open = rpc(
            &mut s,
            0,
            &request(Operation::OpenTcp, 1, 0, 3, PEER, 8080, &[]),
            0,
        );
        assert_eq!(open.status(), Status::Ok);
        assert_eq!(s.live_sockets(), 1);
        // The client sees `TimedOut`, never `Closed`; at that same tick the
        // socket must already count as closed.
        let mut id = 1;
        let token = open.header().connection;
        s.poll(3).unwrap();
        assert_eq!(
            tcp_state(&mut s, &mut id, token, 3),
            ConnectionState::TimedOut as u32
        );
        assert_eq!(s.live_sockets(), 0);
    });
    // Retire of a still-connecting socket also returns the count to baseline.
    service!(s, configuration(), {
        let open = rpc(
            &mut s,
            0,
            &request(Operation::OpenTcp, 1, 0, 300, PEER, 8080, &[]),
            0,
        );
        assert_eq!(open.status(), Status::Ok);
        assert_eq!(s.live_sockets(), 1);
        s.retire_slot(0, 1).unwrap();
        s.poll(2).unwrap();
        assert_eq!(s.live_sockets(), 0);
    });
}

#[test]
fn retire_slot_after_wire_retire_is_idempotent_and_keeps_the_count() {
    // FR-R02 5a: the kernel closes the designated client's slot handles after
    // its exit, so the service's next receive fails and it calls
    // `retire_slot` on a slot the client already retired over the wire.
    service!(s, configuration(), {
        let open = rpc(
            &mut s,
            0,
            &request(Operation::OpenTcp, 1, 0, 300, PEER, 8080, &[]),
            0,
        );
        assert_eq!(open.status(), Status::Ok);
        assert_eq!(
            rpc(
                &mut s,
                0,
                &request(Operation::Retire, 2, 0, 0, [0; 4], 0, &[]),
                1
            )
            .status(),
            Status::Ok
        );
        s.poll(2).unwrap();
        assert_eq!((s.retired_mask(), s.live_sockets()), (1, 0));
        s.retire_slot(0, 3).unwrap();
        s.poll(4).unwrap();
        assert_eq!((s.retired_mask(), s.live_sockets()), (1, 0));
        // The other slot is untouched and still serves.
        assert_eq!(
            rpc(
                &mut s,
                1,
                &request(Operation::OpenTcp, 1, 0, 300, PEER, 8090, &[]),
                4
            )
            .status(),
            Status::Ok
        );
    });
}

/// N04 item 4 (ADR-NET-ISSUER-20261125, decision 2A): a held helper slot has
/// no authority until the policy authority subgrants one port of its parent.
#[test]
fn subgrant_refuses_unheld_self_depth_two_and_ports_outside_the_parent() {
    service!(s, configuration(), {
        // B's Q2 condition: a slot that was never held cannot be subgranted.
        assert_eq!(s.subgrant(0, 1, 8080, 0), Ok(false));
        assert!(s.hold_for_subgrant(1, 0).unwrap());
        assert!(!s.hold_for_subgrant(1, 0).unwrap(), "held twice");
        // Held: the manifest grant of slot 1 is unusable, including UDP.
        for (id, op, port) in [(1, Operation::OpenTcp, 8090), (2, Operation::SendUdp, 9001)] {
            let (arg, data) = if op == Operation::SendUdp {
                (1, &b"u"[..])
            } else {
                (300, &[][..])
            };
            let p = request(op, id, 0, arg, PEER, port, data);
            assert_eq!(rpc(&mut s, 1, &p, 0).status(), Status::Access, "{op:?}");
        }
        s.ingress(&datagram(1, 9001, b"held"), 0).unwrap();
        let p = request(Operation::ReceiveUdp, 3, 0, 0, [0; 4], 0, &[]);
        assert_eq!(rpc(&mut s, 1, &p, 0).status(), Status::Access);
        for (parent, child, port) in [
            (0, 0, 8080), // self
            (1, 0, 8080), // held parent, unheld child
            (0, 1, 8079), // below the parent's range
            (0, 1, 8085), // above the parent's range
            (0, 1, 8090), // the child's own manifest port
            (0, 2, 8080), // no such slot
            (2, 1, 8080), // no such slot
        ] {
            assert_eq!(
                s.subgrant(parent, child, port, 0),
                Ok(false),
                "{parent}->{child}:{port}"
            );
        }
        assert_eq!(s.subgrant(0, 1, 8082, 0), Ok(true));
        // B-972-1: the parent that has never sent a request is still refused.
        assert!(!s.hold_for_subgrant(0, 0).unwrap(), "parent held");
        // Exactly one parent port: no other port, address or UDP.
        for (id, op, address, port, want) in [
            (4, Operation::OpenTcp, PEER, 8083, Status::Access),
            (5, Operation::OpenTcp, [192, 0, 2, 9], 8082, Status::Access),
            (6, Operation::SendUdp, PEER, 0, Status::Access),
            (7, Operation::SendUdp, PEER, 9001, Status::Access),
            (8, Operation::OpenTcp, PEER, 8082, Status::Ok),
        ] {
            let (arg, data) = if op == Operation::SendUdp {
                (1, &b"u"[..])
            } else {
                (300, &[][..])
            };
            let p = request(op, id, 0, arg, address, port, data);
            assert_eq!(rpc(&mut s, 1, &p, 0).status(), want, "{op:?} {port}");
        }
        // No second grant, no depth two, no re-hold of a used slot.
        assert_eq!(s.subgrant(0, 1, 8083, 0), Ok(false));
        assert_eq!(s.subgrant(1, 0, 8082, 0), Ok(false));
        assert!(
            !s.hold_for_subgrant(1, 0).unwrap(),
            "re-held a subgranted slot"
        );
        // The parent keeps its own full grant.
        let p = request(Operation::OpenTcp, 1, 0, 300, PEER, 8084, &[]);
        assert_eq!(rpc(&mut s, 0, &p, 0).status(), Status::Ok);
    });
}

/// Revoking the parent resets the helper's live connection and the helper is
/// never revived; the policy fence does not touch an unrelated slot's state.
#[test]
fn parent_revocation_cascades_to_live_helper_without_revival() {
    service!(s, configuration(), {
        peer!(dev, peer, sockets, handle, {
            assert!(s.hold_for_subgrant(1, 0).unwrap());
            assert_eq!(s.subgrant(0, 1, 8080, 0), Ok(true));
            let mut id = 1;
            let token = rpc(
                &mut s,
                1,
                &request(Operation::OpenTcp, id, 0, 3000, PEER, 8080, &[]),
                0,
            )
            .header()
            .connection;
            let mut tick = 0;
            let state = |s: &mut Service<'_>, id: &mut u64, tick| {
                *id += 1;
                rpc(
                    s,
                    1,
                    &request(Operation::State, *id, token, 0, [0; 4], 0, &[]),
                    tick,
                )
                .header()
                .argument
            };
            while state(&mut s, &mut id, tick) != ConnectionState::Established as u32 {
                step(&mut s, &mut dev, &mut peer, &mut sockets, tick, None);
                tick += 1;
                assert!(tick < 100, "helper handshake did not complete");
            }
            assert!(sockets.get_mut::<Socket>(handle).is_active());
            s.revoke(0, tick).unwrap();
            assert_eq!(s.revoked_mask(), 3, "revocation did not cascade");
            while sockets.get_mut::<Socket>(handle).is_active() {
                step(&mut s, &mut dev, &mut peer, &mut sockets, tick, None);
                tick += 1;
                assert!(tick < 300, "peer never observed the helper reset");
            }
            assert_eq!(state(&mut s, &mut id, tick), ConnectionState::Closed as u32);
            id += 1;
            let p = request(Operation::OpenTcp, id, 0, 300, PEER, 8080, &[]);
            assert_eq!(rpc(&mut s, 1, &p, tick).status(), Status::Access);
            // No revival: neither a new hold nor a new subgrant.
            assert!(!s.hold_for_subgrant(1, tick).unwrap());
            assert_eq!(s.subgrant(0, 1, 8080, tick), Ok(false));
        });
    });
}

/// Revoking the helper alone leaves the parent's grant intact.
#[test]
fn helper_revocation_does_not_reach_the_parent() {
    service!(s, configuration(), {
        assert!(s.hold_for_subgrant(1, 0).unwrap());
        assert_eq!(s.subgrant(0, 1, 8081, 0), Ok(true));
        s.revoke(1, 0).unwrap();
        assert_eq!(s.revoked_mask(), 2);
        let p = request(Operation::OpenTcp, 1, 0, 300, PEER, 8081, &[]);
        assert_eq!(rpc(&mut s, 0, &p, 0).status(), Status::Ok);
        assert_eq!(s.subgrant(0, 1, 8081, 0), Ok(false));
    });
}
/// Retiring the parent, by its own Retire or by the trusted adapter, ends the
/// helper's delegated grant as revocation does; the helper never revives.
#[test]
fn parent_retirement_revokes_the_helper() {
    for adapter in [false, true] {
        service!(s, configuration(), {
            assert!(s.hold_for_subgrant(1, 0).unwrap());
            assert_eq!(s.subgrant(0, 1, 8080, 0), Ok(true));
            if adapter {
                s.retire_slot(0, 0).unwrap();
            } else {
                let p = request(Operation::Retire, 1, 0, 0, [0; 4], 0, &[]);
                assert_eq!(rpc(&mut s, 0, &p, 0).status(), Status::Ok);
            }
            assert_eq!(s.revoked_mask(), 2, "retirement did not reach the helper");
            let p = request(Operation::OpenTcp, 1, 0, 300, PEER, 8080, &[]);
            assert_eq!(rpc(&mut s, 1, &p, 0).status(), Status::Access);
            assert!(!s.hold_for_subgrant(1, 0).unwrap());
            assert_eq!(s.subgrant(0, 1, 8080, 0), Ok(false));
        });
    }
}
fn ipv6_request(op: Operation, id: u64, arg: u32, port: u16, data: &[u8]) -> Packet {
    Packet::request(
        HeaderFields {
            operation: op,
            request: id,
            epoch: 19,
            connection: 0,
            argument: arg,
            address: [0; 4],
            port,
            family: FAMILY_IPV6,
        },
        data,
    )
    .unwrap()
}
#[test]
fn family_6_is_refused_before_any_ipv4_grant_comparison() {
    service!(s, configuration(), {
        let mut v6 = [0; 16];
        v6[..4].copy_from_slice(&[0x20, 0x01, 0x0d, 0xb8]);
        v6[15] = 1;
        let mut udp = v6.to_vec();
        udp.extend_from_slice(b"x");
        for (id, p) in [
            (1, ipv6_request(Operation::OpenTcp, 1, 300, 8080, &v6)),
            (2, ipv6_request(Operation::SendUdp, 2, 1, 9000, &udp)),
            (
                3,
                ipv6_request(Operation::Resolve, 3, 11, 0, b"example.org"),
            ),
        ] {
            let reply = rpc(&mut s, 0, &p, 0);
            assert_eq!(reply.status(), Status::Access, "request {id}");
            assert_eq!(reply.header().family, FAMILY_IPV6);
        }
        // A mapped address whose embedded IPv4 is the granted PEER never
        // reaches the grant: the codec refuses it as Malformed.
        let mut mapped = *ipv6_request(Operation::OpenTcp, 4, 300, 8080, &v6).bytes();
        mapped[48..58].fill(0);
        mapped[58..60].copy_from_slice(&[0xff, 0xff]);
        mapped[60..64].copy_from_slice(&PEER);
        let reply = s.handle(0, 11, 0, &mapped, 0).unwrap().unwrap();
        assert_eq!(reply.status(), Status::Malformed);
        assert_eq!(reply.header().family, FAMILY_IPV6);
        assert_eq!(s.counters().opened, 0);
        // The IPv4 grant still works afterwards.
        let granted = rpc(
            &mut s,
            0,
            &request(Operation::OpenTcp, 5, 0, 300, PEER, 8080, &[]),
            0,
        );
        assert_eq!(granted.status(), Status::Ok);
    });
}

#[test]
fn udp_port_zero_grants_no_udp_and_accepts_no_datagram() {
    let mut config = configuration();
    config.destinations[0].udp_port = 0;
    service!(s, config, {
        let before = s.counters();
        for (id, op, port, data) in [
            (1, Operation::SendUdp, 0, &b"u"[..]),
            (2, Operation::SendUdp, 9000, &b"u"[..]),
            (3, Operation::ReceiveUdp, 0, &[][..]),
            (4, Operation::Resolve, 0, &b"example.org"[..]),
        ] {
            let address = if op == Operation::SendUdp {
                PEER
            } else {
                [0; 4]
            };
            let p = request(op, id, 0, data.len() as u32, address, port, data);
            assert_eq!(rpc(&mut s, 0, &p, 0).status(), Status::Access, "{op:?}");
        }
        // A datagram from source port 0 (valid on the wire) is not taken as
        // the slot's grant.
        s.ingress(&datagram(0, 0, b"zero"), 0).unwrap();
        s.ingress(&datagram(1, 0, b"zero"), 0).unwrap();
        let c = s.counters();
        assert_eq!(c.rejected, before.rejected + 4);
        assert_eq!(c.malformed_frames, before.malformed_frames + 2);
        assert_eq!((c.sent, c.udp_received), (before.sent, before.udp_received));
        // TCP and the other slot's UDP are unaffected.
        let open = request(Operation::OpenTcp, 5, 0, 300, PEER, 8080, &[]);
        assert_eq!(rpc(&mut s, 0, &open, 0).status(), Status::Ok);
        s.ingress(&datagram(1, 9001, b"other"), 0).unwrap();
        let p = request(Operation::ReceiveUdp, 1, 0, 0, [0; 4], 0, &[]);
        assert_eq!(rpc(&mut s, 1, &p, 0).data(), b"other");
    });
}
