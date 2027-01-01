#!/usr/bin/env python3
"""Host tests for the strict N02 DHCP peer, runner summary and build fingerprint; no QEMU or native evidence."""
from __future__ import annotations
import json
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from network_dhcp_peer import (BROADCAST_IP, BROADCAST_MAC, CLIENT_MAC, LEASES, PEER_IP, PEER_MAC,
                               ROUTE_MASK, ROUTER_IP, ROUTER_MACS, SPOOF_IP, ZERO_IP, DhcpMachine,
                               ProtocolError, checksum, ipv4_header, validate_transcript)
from network_service_peer import ACK, FIN, PSH, REQUESTS, RESPONSES, SYN, MASK


def dhcp(kind, xid, *, ciaddr=ZERO_IP, requested=None, server=None, chaddr=CLIENT_MAC, extra=b"",
         cookie=bytes((99, 130, 83, 99))):
    """Client message in the exact layout of services/net-protocol dhcp.rs."""
    renew = kind == 3 and requested is None
    flags = 0 if renew else 0x8000
    bootp = (struct.pack("!BBBBIHH", 1, 1, 6, 0, xid, 0, flags) + ciaddr + ZERO_IP * 3
             + chaddr + b"\0" * 10 + b"\0" * 192 + cookie)
    options = bytes((53, 1, kind, 61, 7, 1)) + CLIENT_MAC
    if requested is not None:
        options += bytes((50, 4)) + requested + bytes((54, 4)) + server
    options += bytes((55, 7, 1, 3, 6, 51, 54, 58, 59, 57, 2, 2, 64)) + extra + b"\xff"
    bootp = (bootp + options).ljust(300, b"\0")
    source, target = (ciaddr, PEER_IP) if renew else (ZERO_IP, BROADCAST_IP)
    udp = struct.pack("!HHHH", 68, 67, 8 + len(bootp), 0) + bootp
    value = checksum(source + target + struct.pack("!BBH", 0, 17, len(udp)) + udp) or 0xffff
    udp = udp[:6] + struct.pack("!H", value) + udp[8:]
    return ((PEER_MAC if renew else BROADCAST_MAC) + CLIENT_MAC + b"\x08\x00"
            + ipv4_header(source, target, 17, len(udp), 0) + udp)


def arp(sender_ip, target_ip, destination=BROADCAST_MAC):
    return (destination + CLIENT_MAC + b"\x08\x06" + struct.pack("!HHBBH", 1, 0x800, 6, 4, 1)
            + CLIENT_MAC + sender_ip + b"\0" * 6 + target_ip).ljust(60, b"\0")


def tcp(address, source, target, seq, ack, flags, payload=b"", tcp_opts=b"", destination=PEER_MAC):
    words = 5 + len(tcp_opts) // 4
    segment = (struct.pack("!HHIIBBHHH", source, target, seq & MASK, ack & MASK, words << 4, flags, 4096, 0, 0)
               + tcp_opts + payload)
    value = checksum(address + PEER_IP + struct.pack("!BBH", 0, 6, len(segment)) + segment)
    segment = segment[:16] + struct.pack("!H", value) + segment[18:]
    ip = ipv4_header(address, PEER_IP, 6, len(segment), 7)
    return (destination + CLIENT_MAC + b"\x08\x00" + ip + segment).ljust(60, b"\0")


def query(address, port, ident, name, *, flags=0x0100, kind=1, valid_checksum=True, labels=None,
          destination=PEER_MAC):
    """Guest A query in the exact layout of services/net-protocol dns.rs."""
    labels = name.split(".") if labels is None else labels
    qname = b"".join(bytes((len(label),)) + label.encode() for label in labels) + b"\0"
    message = struct.pack("!HHHHHH", ident, flags, 1, 0, 0, 0) + qname + struct.pack("!HH", kind, 1)
    udp = struct.pack("!HHHH", port, 53, 8 + len(message), 0) + message
    value = checksum(address + PEER_IP + struct.pack("!BBH", 0, 17, len(udp)) + udp) or 0xffff
    if not valid_checksum:
        value ^= 0x0101
    udp = udp[:6] + struct.pack("!H", value) + udp[8:]
    return (destination + CLIENT_MAC + b"\x08\x00" + ipv4_header(address, PEER_IP, 17, len(udp), 3) + udp).ljust(60, b"\0")


def answer(reply):
    """(destination port, source port, DNS message) with both checksums verified."""
    assert checksum(reply[14:34]) == 0
    total = struct.unpack_from("!H", reply, 16)[0]
    udp = reply[34:14 + total]
    assert checksum(reply[26:30] + reply[30:34] + struct.pack("!BBH", 0, 17, len(udp)) + udp) == 0
    source, target = struct.unpack_from("!HH", udp)
    return target, source, udp[8:]


def resolve_all(step, lease):
    """App A's queries on `lease`; returns the reply frames per name."""
    names = ("service.test", "missing.test") if lease == 0 else ("service.test",)
    return {name: step(query(LEASES[lease], 50000 + 2 * i, 0x1200 + i + 16 * lease, name,
                             destination=step.hops[lease]))
            for i, name in enumerate(names)}


def options(reply):
    found, at = {}, 14 + 20 + 8 + 240
    while reply[at] != 255:
        found[reply[at]] = reply[at + 2:at + 2 + reply[at + 1]]
        at += 2 + reply[at + 1]
    return found


class Recorder:
    """Drives the machine like Peer._run and keeps the replayable transcript.

    The expected router and per-lease next-hop MACs come from the fixture
    constants, never from the machine under test."""
    def __init__(self, case="dhcp"):
        self.machine, self.actions, self.sent = DhcpMachine(case), [], 0
        self.router = ROUTER_IP if case == "route" else PEER_IP
        self.hops = ROUTER_MACS if case == "route" else (PEER_MAC, PEER_MAC)

    def __call__(self, frame):
        output = self.machine.handle(frame, float(len(self.actions)))
        self.actions.append(dict(kind="input", at=float(len(self.actions)), input=frame.hex(),
                                 output=[p.hex() for p in output]))
        self.sent += len(output)
        return output

    def evidence(self):
        result = self.machine.summary()
        result.update(actions=list(self.actions), wire_frames_sent=self.sent)
        return result


def acquire(step, lease, xid, announcements=1, router_arp=True):
    offer, = step(dhcp(1, xid))
    assert offer[30:34] == BROADCAST_IP and offer[42 + 16:42 + 20] == LEASES[lease]
    ack, = step(dhcp(3, xid, requested=LEASES[lease], server=PEER_IP))
    for _ in range(3):
        assert step(arp(ZERO_IP, LEASES[lease])) == []
    for _ in range(announcements):
        assert step(arp(LEASES[lease], LEASES[lease])) == []
    if router_arp:
        reply, = step(arp(LEASES[lease], step.router))
        hop = step.hops[lease]
        assert (reply[6:12], reply[22:28], reply[28:32], reply[38:42]) == (hop, hop, step.router, LEASES[lease])
    return offer, ack


def exchange(step, address, source, port, slot):
    server = (0x6e303200 + port * 0x100 + 1) & MASK
    isn = 1000 * port
    hop = step.hops[LEASES.index(address)]
    syn_ack, = step(tcp(address, source, port, isn, 0, SYN, destination=hop))
    assert struct.unpack_from("!I", syn_ack, 38)[0] == server - 1
    assert step(tcp(address, source, port, isn + 1, server, ACK, destination=hop)) == []
    data, = step(tcp(address, source, port, isn + 1, server, ACK | PSH, REQUESTS[slot], destination=hop))
    assert data[54:54 + len(RESPONSES[slot])] == RESPONSES[slot]
    client = isn + 1 + len(REQUESTS[slot])
    end = server + len(RESPONSES[slot])
    fin, = step(tcp(address, source, port, client, end, ACK, destination=hop))
    assert fin[47] == FIN | ACK
    final, = step(tcp(address, source, port, client, end + 1, FIN | ACK, destination=hop))
    assert final[47] == ACK


def first_lease(step, router_arp=True):
    acquire(step, 0, 0x11111111, announcements=2, router_arp=router_arp)
    resolve_all(step, 0)
    exchange(step, LEASES[0], 40000, 8080, 0)
    exchange(step, LEASES[0], 40001, 8090, 1)
    server = (0x6e303200 + 8081 * 0x100 + 1) & MASK
    step(tcp(LEASES[0], 50006, 8081, 5, 0, SYN, destination=step.hops[0]))
    assert step(tcp(LEASES[0], 50006, 8081, 6, server, ACK, destination=step.hops[0])) == []


def full_run(case="dhcp", skip_router_arp=None):
    """Acquire, DNS, three exchanges and the held connection, NAK, re-acquire,
    lease-1 DNS and exchange; optionally without one lease's router ARP."""
    step = Recorder(case)
    first_lease(step, router_arp=skip_router_arp != 0)
    nak, = step(dhcp(3, 0x22222222, ciaddr=LEASES[0]))
    assert options(nak)[53] == bytes((6,))
    acquire(step, 1, 0x33333333, router_arp=skip_router_arp != 1)
    resolve_all(step, 1)
    exchange(step, LEASES[1], 44008, 8082, 0)
    return step


class DhcpPeerTest(unittest.TestCase):
    def test_full_acquire_nak_reacquire_replays(self):
        step = Recorder()
        offer, ack = acquire(step, 0, 0x11111111, announcements=2)
        for reply in (offer, ack):
            found = options(reply)
            self.assertEqual((found[1], found[3], found[6], found[54]),
                             (bytes((255, 255, 255, 0)), PEER_IP, PEER_IP, PEER_IP))
        replies = resolve_all(step, 0)
        spoof, real = replies["service.test"]
        self.assertEqual(answer(spoof)[:2], (50000, 53))
        self.assertEqual(struct.unpack_from("!H", answer(spoof)[2])[0], 0x1200 ^ 1)
        self.assertEqual(answer(spoof)[2][-4:], SPOOF_IP)
        port, source, message = answer(real)
        self.assertEqual((port, source), (50000, 53))
        self.assertEqual(struct.unpack_from("!HHHHHH", message), (0x1200, 0x8180, 1, 1, 0, 0))
        self.assertEqual(message[-4:], PEER_IP)
        self.assertEqual(message[12:12 + 18], query(LEASES[0], 50000, 0x1200, "service.test")[54:72])
        spoof, real = replies["missing.test"]
        self.assertEqual(answer(spoof)[:2], (50002, 54))
        self.assertEqual(struct.unpack_from("!HH", answer(spoof)[2]), (0x1201, 0x8180))
        self.assertEqual(answer(spoof)[2][-4:], SPOOF_IP)
        self.assertEqual(struct.unpack_from("!HHHHHH", answer(real)[2]), (0x1201, 0x8183, 1, 0, 1, 0))
        exchange(step, LEASES[0], 40000, 8080, 0)
        exchange(step, LEASES[0], 40001, 8090, 1)
        server = (0x6e303200 + 8081 * 0x100 + 1) & MASK
        step(tcp(LEASES[0], 50006, 8081, 5, 0, SYN))
        step(tcp(LEASES[0], 50006, 8081, 6, server, ACK))
        nak, = step(dhcp(3, 0x22222222, ciaddr=LEASES[0]))
        self.assertEqual((nak[:6], nak[30:34], nak[42 + 16:42 + 20]), (BROADCAST_MAC, BROADCAST_IP, ZERO_IP))
        self.assertEqual(options(nak)[53], bytes((6,)))
        acquire(step, 1, 0x33333333)
        real, = resolve_all(step, 1)["service.test"]
        self.assertEqual(answer(real)[2][-4:], PEER_IP)
        exchange(step, LEASES[1], 44008, 8082, 0)
        evidence = step.evidence()
        self.assertEqual(evidence["counts"]["dns_queries"], 3)
        self.assertEqual(evidence["counts"]["dns_spoofs"], 2)
        self.assertTrue(evidence["complete"])
        self.assertEqual(evidence["withdrawn"], ["192.0.2.66"])
        self.assertEqual(validate_transcript(dict(evidence, case="dhcp"))["counts"]["naks"], 1)
        tampered = dict(evidence, case="dhcp", actions=[dict(a) for a in evidence["actions"]])
        tampered["actions"][1]["output"] = list(tampered["actions"][0]["output"])
        with self.assertRaises(ProtocolError):
            validate_transcript(tampered)

    def test_renewal_before_held_connection_is_acked_not_nakked(self):
        step = Recorder()
        acquire(step, 0, 1)
        ack, = step(dhcp(3, 2, ciaddr=LEASES[0]))
        self.assertEqual(options(ack)[53], bytes((5,)))
        self.assertEqual((ack[:6], ack[30:34]), (CLIENT_MAC, LEASES[0]))
        self.assertEqual(step.machine.counts["naks"], 0)

    def test_renewal_before_second_announcement_is_acked_not_nakked(self):
        step = Recorder()
        acquire(step, 0, 0x11111111)
        resolve_all(step, 0)
        exchange(step, LEASES[0], 40000, 8080, 0)
        exchange(step, LEASES[0], 40001, 8090, 1)
        server = (0x6e303200 + 8081 * 0x100 + 1) & MASK
        step(tcp(LEASES[0], 50006, 8081, 5, 0, SYN))
        step(tcp(LEASES[0], 50006, 8081, 6, server, ACK))
        ack, = step(dhcp(3, 0x22222222, ciaddr=LEASES[0]))
        self.assertEqual(options(ack)[53], bytes((5,)))
        self.assertEqual(step.machine.counts["naks"], 0)
        self.assertEqual(step(arp(LEASES[0], LEASES[0])), [])  # second announcement still accepted
        nak, = step(dhcp(3, 0x22222223, ciaddr=LEASES[0]))
        self.assertEqual(options(nak)[53], bytes((6,)))
        self.assertEqual(step.machine.counts["naks"], 1)
        acquire(step, 1, 0x33333333)
        resolve_all(step, 1)
        exchange(step, LEASES[1], 44008, 8082, 0)
        # An ACKed early renewal means the NAK was not tested on the first renewal.
        self.assertEqual(step.machine.counts["early_renewal_acks"], 1)
        self.assertFalse(step.evidence()["complete"])

    def test_illegal_tcp_option_lengths_are_refused(self):
        for bad, reason in ((bytes((2, 0, 0, 0)), "option length"), (bytes((2, 1, 0, 0)), "option length"),
                            (bytes((2, 3, 5, 0)), "MSS"), (bytes((2, 4, 0, 0)), "MSS"),
                            (bytes((3, 5, 1, 1)), "option length"), (bytes((0, 0, 0, 1)), "padding")):
            step = Recorder()
            acquire(step, 0, 1, announcements=2)
            with self.assertRaisesRegex(ProtocolError, reason):
                step(tcp(LEASES[0], 40000, 8080, 1000 * 8080, 0, SYN, tcp_opts=bad))
        for good in (bytes((2, 4, 5, 0xb4)), bytes((1, 1, 1, 0)), b""):
            step = Recorder()
            acquire(step, 0, 1, announcements=2)
            self.assertEqual(len(step(tcp(LEASES[0], 40000, 8080, 1000 * 8080, 0, SYN, tcp_opts=good))), 1)

    def test_frames_from_withdrawn_address_are_refused(self):
        for late in (tcp(LEASES[0], 50006, 8081, 6, 0, ACK), arp(LEASES[0], PEER_IP),
                     arp(LEASES[0], LEASES[0]), dhcp(3, 0x44444444, ciaddr=LEASES[0])):
            step = Recorder()
            first_lease(step)
            step(dhcp(3, 0x22222222, ciaddr=LEASES[0]))
            with self.assertRaisesRegex(ProtocolError, "withdrawn"):
                step(late)

    def test_stale_xids_are_refused(self):
        step = Recorder()
        first_lease(step)
        with self.assertRaisesRegex(ProtocolError, "stale XID"):
            step(dhcp(3, 0x11111111, ciaddr=LEASES[0]))
        step(dhcp(3, 0x22222222, ciaddr=LEASES[0]))
        with self.assertRaisesRegex(ProtocolError, "stale XID"):
            step(dhcp(1, 0x11111111))
        step = Recorder()
        step(dhcp(1, 5))
        with self.assertRaisesRegex(ProtocolError, "outstanding OFFER"):
            step(dhcp(3, 6, requested=LEASES[0], server=PEER_IP))

    def test_malformed_or_truncated_dhcp_is_refused(self):
        valid = dhcp(1, 9)
        broken_udp = bytearray(valid)
        broken_udp[41] ^= 1
        broken_ip = bytearray(valid)
        broken_ip[22] = 1
        cases = {
            "truncated": valid[:-1],
            "truncated option area": valid[:14 + 20 + 8 + 241],
            "cookie": dhcp(1, 9, cookie=b"\0\0\0\0"),
            "udp checksum": bytes(broken_udp),
            "ttl": bytes(broken_ip),
            "wrong chaddr": dhcp(1, 9, chaddr=bytes.fromhex("020000000008")),
            "unexpected option": dhcp(1, 9, extra=bytes((12, 3)) + b"abc"),
            "renewal without lease": dhcp(3, 9, ciaddr=LEASES[0]),
        }
        for name, frame in cases.items():
            with self.subTest(name), self.assertRaises(ProtocolError):
                DhcpMachine().handle(frame)

    def test_rfc5227_frames_and_tcp_need_the_current_lease(self):
        step = Recorder()
        with self.assertRaisesRegex(ProtocolError, "RFC 5227"):
            step(arp(ZERO_IP, LEASES[0]))
        step = Recorder()
        step(dhcp(1, 1))
        step(dhcp(3, 1, requested=LEASES[0], server=PEER_IP))
        with self.assertRaisesRegex(ProtocolError, "outside a bound lease"):
            step(tcp(LEASES[0], 40000, 8080, 1, 0, SYN))
        with self.assertRaisesRegex(ProtocolError, "announcement"):
            step(arp(LEASES[0], LEASES[0]))
        with self.assertRaisesRegex(ProtocolError, "RFC 5227"):
            step(arp(ZERO_IP, LEASES[1]))
        for _ in range(3):
            step(arp(ZERO_IP, LEASES[0]))
        with self.assertRaisesRegex(ProtocolError, "probe"):
            step(arp(ZERO_IP, LEASES[0]))
        step(arp(LEASES[0], LEASES[0]))
        with self.assertRaisesRegex(ProtocolError, "selected lease"):
            step(tcp(LEASES[0], 44008, 8082, 1, 0, SYN))

    def test_dns_queries_are_strict_and_never_repeated(self):
        cases = {
            "repeat": query(LEASES[0], 50004, 9, "missing.test"),
            "unknown name": query(LEASES[0], 50004, 9, "other.test"),
            "app B port": query(LEASES[0], 50005, 9, "service.test"),
            "fixed port": query(LEASES[0], 45000, 9, "service.test"),
            "checksum": query(LEASES[0], 50004, 9, "service.test", valid_checksum=False),
            "flags": query(LEASES[0], 50004, 9, "service.test", flags=0),
            "AAAA": query(LEASES[0], 50004, 9, "service.test", kind=28),
            "wrong source": query(LEASES[1], 50004, 9, "service.test"),
        }
        for name, frame in cases.items():
            with self.subTest(name):
                step = Recorder()
                acquire(step, 0, 1)
                step(query(LEASES[0], 50002, 8, "missing.test"))
                with self.assertRaises(ProtocolError):
                    step(frame)
        step = Recorder()
        with self.assertRaisesRegex(ProtocolError, "DNS outside a bound lease"):
            step(query(LEASES[0], 50000, 1, "service.test"))
        step = Recorder()
        first_lease(step)
        step(dhcp(3, 0x22222222, ciaddr=LEASES[0]))
        with self.assertRaisesRegex(ProtocolError, "withdrawn"):
            step(query(LEASES[0], 50000, 1, "service.test"))

    def test_single_label_with_a_dot_is_not_the_fixture_name(self):
        step = Recorder()
        acquire(step, 0, 1)
        with self.assertRaisesRegex(ProtocolError, "unexpected or repeated DNS query"):
            step(query(LEASES[0], 50000, 1, "service.test", labels=["service.test"]))
        self.assertEqual(step.machine.dns_seen, [])
        self.assertEqual(len(step(query(LEASES[0], 50000, 1, "service.test"))), 2)

    def test_dns_queries_out_of_order_leave_the_run_incomplete(self):
        def run(names):
            step = Recorder()
            acquire(step, 0, 0x11111111, announcements=2)
            for i, name in enumerate(names):
                step(query(LEASES[0], 50000 + 2 * i, 0x1200 + i, name))
            exchange(step, LEASES[0], 40000, 8080, 0)
            exchange(step, LEASES[0], 40001, 8090, 1)
            server = (0x6e303200 + 8081 * 0x100 + 1) & MASK
            step(tcp(LEASES[0], 50006, 8081, 5, 0, SYN))
            step(tcp(LEASES[0], 50006, 8081, 6, server, ACK))
            step(dhcp(3, 0x22222222, ciaddr=LEASES[0]))
            acquire(step, 1, 0x33333333)
            resolve_all(step, 1)
            exchange(step, LEASES[1], 44008, 8082, 0)
            return step.evidence()
        self.assertTrue(run(("service.test", "missing.test"))["complete"])
        reversed_run = run(("missing.test", "service.test"))
        self.assertEqual(reversed_run["counts"]["dns_queries"], 3)
        self.assertEqual(reversed_run["counts"]["dns_spoofs"], 2)
        self.assertFalse(reversed_run["complete"])

    def test_incomplete_run_is_not_complete(self):
        step = Recorder()
        first_lease(step)
        self.assertFalse(step.evidence()["complete"])
        with self.assertRaises(ProtocolError):
            validate_transcript(dict(step.evidence(), case="dhcp"))


def link_ready(case="link"):
    """First lease complete and quiet; the peer has asked for the link drop."""
    step = Recorder()
    step.machine = DhcpMachine(case)
    step.machine.record = step.actions.append
    first_lease(step)
    step.machine.poll(float(len(step.actions)))
    return step


class LinkPeerTest(unittest.TestCase):
    """N02-T3b: a link drop, not a NAK, withdraws the first lease."""
    def test_link_drop_withdraws_and_reacquire_replays(self):
        step = link_ready()
        machine = step.machine
        self.assertTrue(machine.want_down.is_set())
        # Nothing is withdrawn until the runner reports the QMP set_link off.
        machine.poll(float(len(step.actions)))
        self.assertEqual((machine.phase, machine.counts["link_downs"]), ("bound", 0))
        with self.assertRaises(ProtocolError):
            machine.handle(dhcp(1, 0x33333333), float(len(step.actions)))
        machine.link_off.set()
        machine.poll(float(len(step.actions)))
        self.assertTrue(machine.withdrawn_ack.is_set())
        self.assertEqual(step.actions[-1], dict(kind="link", at=float(len(step.actions) - 1), up=False))
        with self.assertRaisesRegex(ProtocolError, "withdrawn"):
            machine.handle(arp(LEASES[0], PEER_IP), 99.0)
        acquire(step, 1, 0x33333333)
        resolve_all(step, 1)
        exchange(step, LEASES[1], 44008, 8082, 0)
        evidence = step.evidence()
        self.assertTrue(evidence["complete"])
        self.assertEqual((evidence["case"], evidence["counts"]["naks"], evidence["counts"]["renewals"]), ("link", 0, 0))
        self.assertEqual(validate_transcript(evidence)["counts"]["link_downs"], 1)
        link = step.actions.index(next(a for a in step.actions if a["kind"] == "link"))
        for name, actions in (("moved first", [step.actions[link]] + step.actions[:link] + step.actions[link + 1:]),
                              ("duplicated", step.actions[:link + 1] + step.actions[link:]),
                              ("dropped", step.actions[:link] + step.actions[link + 1:]),
                              ("up", step.actions[:link] + [dict(step.actions[link], up=True)] + step.actions[link + 1:]),
                              ("extra key", step.actions[:link] + [dict(step.actions[link], output=[])]
                               + step.actions[link + 1:]),
                              ("not quiet", step.actions[:link] + [dict(step.actions[link],
                               at=step.actions[link - 1]["at"] + 0.1)] + step.actions[link + 1:])):
            with self.subTest(name), self.assertRaises(ProtocolError):
                validate_transcript(dict(evidence, actions=actions))
        with self.assertRaises(ProtocolError):
            validate_transcript(dict(evidence, case="dhcp"))

    def test_link_case_never_naks_and_dhcp_case_never_drops_the_link(self):
        step = link_ready()
        ack, = step(dhcp(3, 0x22222222, ciaddr=LEASES[0]))
        self.assertEqual(options(ack)[53], bytes((5,)))
        self.assertEqual(struct.unpack_from("!I", options(ack)[58])[0], 1800)
        self.assertEqual(step.machine.counts["naks"], 0)
        step = link_ready("dhcp")
        self.assertFalse(step.machine.want_down.is_set())
        with self.assertRaisesRegex(ProtocolError, "link drop"):
            step.machine.link_down(99.0)

    def test_link_drop_waits_for_quiet_wire(self):
        step = Recorder()
        step.machine = DhcpMachine("link")
        first_lease(step)
        step.machine.poll(float(len(step.actions) - 1) + 0.4)
        self.assertFalse(step.machine.want_down.is_set())


class LinkRunnerTest(unittest.TestCase):
    """Host checks of the link handshake, NETLINK grammar and on_poll hook; no QEMU."""
    def setUp(self):
        import run_network_dhcp as runner
        self.runner = runner

    def test_handshake_toggles_down_then_up_only_after_withdrawal_and_observation(self):
        class Fake:
            trace, calls = [], []
            def command(self, name, arguments):
                self.calls.append((name, arguments))
                return {}
            def close(self):
                pass
        fake, machine = Fake(), DhcpMachine("link")
        control = self.runner.LinkHandshake(machine, Path("."), 0, connect=lambda *_: (fake, None))
        seen = self.runner.DOWN_OBSERVED
        control(seen, None)
        self.assertEqual(fake.calls, [])
        machine.want_down.set()
        control(b"", None)
        self.assertTrue(machine.link_off.is_set())
        control(seen, None)  # peer has not withdrawn yet
        machine.withdrawn_ack.set()
        control(b"NETLINK:QUERY:DOWN:00000000000000000001\n", None)  # wrong epoch
        self.assertEqual(len(fake.calls), 1)
        control(seen, None)
        control(seen, None)
        self.assertEqual([a["up"] for _, a in fake.calls], [False, True])
        self.assertEqual(control.phase, "done")
        control.close()

    def netlink(self):
        m = self.runner.link_marker
        return (["NETLINK:ATTACH:STATUS", m("EVENT:UP", 1), m("QUERY:UP", 1), m("RX_HELD", 1),
                 "NETLINK:WINDOW_OPEN_TX:" + "0" * 19 + "5", "NETLINK:WINDOW_OPEN_PUBLISHED:" + "0" * 19 + "7",
                 m("EVENT:DOWN", 2), m("DOWN_REFUSED", 2), m("QUERY:DOWN", 2),
                 "NETLINK:WINDOW_CLOSE_TX:" + "0" * 19 + "5", "NETLINK:WINDOW_CLOSE_PUBLISHED:" + "0" * 19 + "7",
                 m("EVENT:UP", 3), m("QUERY:UP", 3), m("RX_HELD", 2)])

    def test_link_grammar_accepts_one_cycle_and_rejects_mutants(self):
        summary = dict.fromkeys(self.runner.LINK_NAMES, 0)
        good = self.netlink()
        self.runner.link_sequence(good, summary, 2)
        m = self.runner.link_marker
        mutants = {
            "missing query down": [line for line in good if line != m("QUERY:DOWN", 2)],
            "rx inside window": good[:7] + [m("RX_HELD", 2)] + good[7:13],
            "window mismatch": [line.replace("5", "6") if "CLOSE_TX" in line else line for line in good],
            "synthetic": good + [m("SYNTHETIC:UP", 3)],
            "rx dropped": good + [m("RX_DROPPED", 1)],
            "refusal after up": [line for line in good if "DOWN_REFUSED" not in line] + [m("DOWN_REFUSED", 2)],
            "two refusals": good[:8] + [m("DOWN_REFUSED", 2)] + good[8:],
        }
        for name, lines in mutants.items():
            with self.subTest(name), self.assertRaises(ValueError):
                self.runner.link_sequence(lines, summary, 2)
        with self.assertRaises(ValueError):
            self.runner.link_sequence(good, summary, 3)
        with self.assertRaises(ValueError):
            self.runner.link_sequence(good, {}, 2)

    def serial(self, case="link", service=None, network=None, link=None, netlink=None, late=()):
        """A synthetic native serial that sequence() accepts unless overridden."""
        r = self.runner
        svc = dict.fromkeys(r.OFFSETS, 0)
        svc.update({560: 2, 568: 1, 592: 1071, 600: 1, 616: 2482})
        svc.update({656: 1, 664: 2} if case == "link" else {})
        svc.update(service or {})
        net = dict.fromkeys(r.NETWORK, 0)
        net.update(NET_RX_COMPLETED=2, NET_DENIED=3)
        net.update(network or {})
        kernel = dict(zip(r.LINK_NAMES, (1, 3, 3, 2, 1, 0, 1, 0, 0, 1, 0, 0, 9, 1071, 1073)))
        kernel.update(link or {})
        num = lambda prefix, value: f"{prefix}:{value:020d}"
        # Real slice-2 order: BASE first; each app's snapshot, exit tick and
        # AFTER pair; then the service snapshot and the broker counters.
        lines = list(r.BOOT) + ["NETSVC:MANIFEST:PASS", num("NETSVC:BASELINE:HANDLES", 6),
                                num("NETSVC:BASELINE:SOCKETS", 0)]
        apps = {role: [num(f"NETSVC:{role}:{offset}", 0) for offset in r.OFFSETS]
                + [num(f"NETSVC:{role}_EXIT_TICKS", tick)] for role, tick in (("APP_A", 2486), ("APP_B", 2490))}
        pair = [num("NETSVC:AFTER:HANDLES", 6), num("NETSVC:AFTER:SOCKETS", 0)]
        lines += [line for role in apps if role not in late for line in apps[role] + pair]
        lines += [num(f"NETSVC:SERVICE:{offset}", svc[offset]) for offset in r.OFFSETS]
        # `late` apps exit after the service (ADR-K-SCHED-CONTINUE I4), so without a pair.
        lines += [line for role in late for line in apps[role]]
        lines += [num(f"SYSTEM:{name}", value) for name, value in net.items()]
        lines += [num("NETSVC:ENTROPY_BYTES", 36)]
        if case == "link":
            lines += [num(f"SYSTEM:NETLINK_{name}", value) for name, value in kernel.items()]
        lines += self.netlink() if netlink is None else netlink
        return "\n".join(lines + ["NETSVC:CLEANUP:PASS", "NETSVC:PASS", "M1:PASS"]) + "\n"

    def test_link_sequence_binds_service_kernel_and_broker_counters(self):
        observed = self.runner.sequence(self.serial(), "link")
        self.assertEqual((observed["link"]["DOWN_TICK"], observed["link"]["UP_TICK"]), (1071, 1073))
        self.assertEqual(self.runner.sequence(self.serial("dhcp", netlink=[]))["processes"]["SERVICE"]["656"], 0)
        mutants = {
            "no withdrawal": dict(service={656: 0}),
            "one acquire": dict(service={664: 1}),
            "denied formula": dict(network=dict(NET_DENIED=4)),
            "two tx refusals": dict(network=dict(NET_DENIED=4), link=dict(TX_REFUSED=2)),
            "two rx refusals": dict(network=dict(NET_DENIED=5), link=dict(RX_REFUSED=2)),
            "withdrawn before edge": dict(link=dict(DOWN_TICK=1072)),
            "leased before up edge": dict(link=dict(UP_TICK=2482)),
            "up before down": dict(link=dict(UP_TICK=1071)),
            "no queries": dict(link=dict(QUERIES=0)),
            "second cycle": dict(link=dict(EPOCH=5)),
        }
        for name, change in mutants.items():
            with self.subTest(name), self.assertRaises(ValueError):
                self.runner.sequence(self.serial(**change), "link")
        with self.subTest("dhcp observed link"), self.assertRaisesRegex(ValueError, "observed the link"):
            self.runner.sequence(self.serial("dhcp", service={656: 1}, netlink=[]))
        with self.subTest("netlink in dhcp case"), self.assertRaises(ValueError):
            self.runner.sequence(self.serial("dhcp"))
        good = self.serial("dhcp", netlink=[])
        pair = "NETSVC:AFTER:HANDLES:" + "0" * 19 + "6\nNETSVC:AFTER:SOCKETS:" + "0" * 20 + "\n"
        baseline_mutants = {
            "missing AFTER pair": good.replace(pair, "", 1),
            "AFTER pair after the service exit": good.replace(
                "SYSTEM:NET_TX_SUBMITTED", pair + "SYSTEM:NET_TX_SUBMITTED"),
            "missing BASE": good.replace("NETSVC:BASELINE:HANDLES:" + "0" * 19 + "6\n", "").replace(
                "NETSVC:BASELINE:SOCKETS:" + "0" * 20 + "\n", ""),
            "verdict in diagnostic profile": good.replace(pair, pair + "NETSVC:BASELINE:PASS\n", 1),
        }
        for name, bad in baseline_mutants.items():
            with self.subTest(name), self.assertRaises(ValueError):
                self.runner.sequence(bad)
        self.assertEqual(len(self.runner.sequence(good)["baseline"]["after"]), 2)
        with self.subTest("kernel summary in dhcp case"), self.assertRaisesRegex(ValueError, "Unknown/reordered"):
            self.runner.sequence(self.serial("dhcp", netlink=[]).replace(
                "NETSVC:CLEANUP:PASS", "SYSTEM:NETLINK_EPOCH:" + "0" * 19 + "3\nNETSVC:CLEANUP:PASS"))

    def test_after_pair_count_is_a_range_under_continuation(self):
        """ADR-K-SCHED-CONTINUE I4: an app may exit after the service; min 0, max 2."""
        for late in ((), ("APP_B",), ("APP_A", "APP_B")):
            with self.subTest(late=late):
                observed = self.runner.sequence(self.serial("dhcp", netlink=[], late=late))
                self.assertEqual(len(observed["baseline"]["after"]), 2 - len(late))
        for case in ("dhcp", "link", "slirp"):
            with self.subTest(case):
                self.runner.check_after_pairs(case, 0)
                self.runner.check_after_pairs(case, 2)
                with self.assertRaisesRegex(ValueError, "AFTER pair count"):
                    self.runner.check_after_pairs(case, 3)

    def test_on_poll_exception_kills_qemu_stand_in(self):
        from run_network_service import execute_native
        seen = []
        def hook(stdout, process):
            seen.append(process)
            raise RuntimeError("hook failed")
        with self.assertRaisesRegex(RuntimeError, "hook failed"):
            execute_native([sys.executable, "-c", "import time; time.sleep(60)"], dict(os.environ),
                           timeout=30, on_poll=hook)
        self.assertIsNotNone(seen[0].poll())


def lease_of(address):
    return LEASES.index(address)


class RoutePeerTest(unittest.TestCase):
    """N02-T5: 192.0.2.1 is off-link behind the DHCP router .65 (one MAC per lease)."""
    def test_route_transcript_goes_through_the_router_and_replays(self):
        step = full_run("route")
        offer, ack = (bytes.fromhex(a["output"][0]) for a in step.actions[:2])
        for reply in (offer, ack):
            found = options(reply)
            self.assertEqual((found[1], found[3], found[6], found[54]), (ROUTE_MASK, ROUTER_IP, PEER_IP, PEER_IP))
        dhcp_frames = ip_frames = renewals = 0
        for action in step.actions:
            for frame, own in [(bytes.fromhex(action["input"]), 26)] + [(bytes.fromhex(p), 30) for p in action["output"]]:
                if frame[12:14] != b"\x08\x00":
                    continue
                if 67 in struct.unpack_from("!HH", frame, 34):
                    # DHCP never uses a router MAC; the unicast renewal goes to the
                    # server's learned MAC (net-config service.rs server_neighbor).
                    self.assertFalse({frame[:6], frame[6:12]} & set(ROUTER_MACS))
                    renewals += own == 26 and frame[:6] == PEER_MAC
                    dhcp_frames += 1
                    continue
                # Every DNS/TCP frame carries IP 192.0.2.1 and that lease's router MAC.
                hop = ROUTER_MACS[lease_of(frame[own:own + 4])]
                self.assertEqual(frame[:6] if own == 26 else frame[6:12], hop)
                self.assertEqual(frame[30:34] if own == 26 else frame[26:30], PEER_IP)
                ip_frames += 1
        self.assertGreater(ip_frames, 20)
        self.assertEqual((dhcp_frames, renewals), (10, 1))  # 2 x (DISCOVER, OFFER, REQUEST, ACK) + renewal + NAK
        evidence = step.evidence()
        self.assertTrue(evidence["complete"])
        self.assertEqual((evidence["router_arps"], evidence["mask"], evidence["router"]),
                         ([1, 1], "255.255.255.192", "192.0.2.65"))
        self.assertEqual((evidence["counts"]["naks"], evidence["counts"]["dns_spoofs"]), (1, 2))
        # The runner publishes and reloads the peer evidence before comparing it.
        self.assertEqual(json.loads(json.dumps(evidence)), evidence)
        self.assertEqual(validate_transcript(evidence)["router_arps"], [1, 1])
        self.assertNotIn("router_arps", full_run().evidence())

    def test_only_the_router_is_arped(self):
        step = Recorder("route")
        acquire(step, 0, 1)
        for frame in (arp(LEASES[0], PEER_IP), arp(LEASES[0], PEER_IP, destination=PEER_MAC),
                      arp(LEASES[0], ROUTER_IP, destination=PEER_MAC),
                      arp(LEASES[0], ROUTER_IP, destination=ROUTER_MACS[1])):
            with self.assertRaisesRegex(ProtocolError, "ARP request outside the bound lease"):
                step(frame)
        reply, = step(arp(LEASES[0], ROUTER_IP, destination=ROUTER_MACS[0]))
        self.assertEqual((reply[22:28], reply[28:32]), (ROUTER_MACS[0], ROUTER_IP))
        self.assertEqual(step.machine.router_arps, [2, 0])
        step = Recorder()
        acquire(step, 0, 1)
        with self.assertRaisesRegex(ProtocolError, "ARP request outside the bound lease"):
            step(arp(LEASES[0], ROUTER_IP))
        self.assertEqual(len(step(arp(LEASES[0], PEER_IP))), 1)

    def test_dns_and_tcp_need_the_current_router_mac(self):
        step = Recorder("route")
        acquire(step, 0, 1)
        with self.assertRaisesRegex(ProtocolError, "DNS frame bound or Ethernet identity"):
            step(query(LEASES[0], 50000, 1, "service.test"))
        with self.assertRaisesRegex(ProtocolError, "TCP frame bound or Ethernet identity"):
            step(tcp(LEASES[0], 40000, 8080, 1, 0, SYN))
        self.assertEqual(len(step(query(LEASES[0], 50000, 1, "service.test", destination=ROUTER_MACS[0]))), 2)
        self.assertEqual(len(step(tcp(LEASES[0], 40000, 8080, 1, 0, SYN, destination=ROUTER_MACS[0]))), 1)
        step = Recorder("route")
        first_lease(step)
        step(dhcp(3, 0x22222222, ciaddr=LEASES[0]))
        acquire(step, 1, 0x33333333)
        for frame in (query(LEASES[1], 50000, 1, "service.test", destination=ROUTER_MACS[0]),
                      tcp(LEASES[1], 44008, 8082, 1, 0, SYN, destination=ROUTER_MACS[0])):
            with self.assertRaisesRegex(ProtocolError, "frame bound or Ethernet identity"):
                step(frame)
        self.assertEqual(len(step(query(LEASES[1], 50000, 1, "service.test", destination=ROUTER_MACS[1]))), 1)
        self.assertEqual(len(step(tcp(LEASES[1], 44008, 8082, 1, 0, SYN, destination=ROUTER_MACS[1]))), 1)

    def test_router_arp_must_come_from_the_bound_lease(self):
        step = Recorder("route")
        acquire(step, 0, 1)
        for sender in (LEASES[1], bytes((192, 0, 2, 70))):
            with self.subTest(sender), self.assertRaisesRegex(ProtocolError, "ARP request outside the bound lease"):
                step(arp(sender, ROUTER_IP))
        self.assertEqual(step.machine.router_arps, [1, 0])
        self.assertEqual(len(step(arp(LEASES[0], ROUTER_IP))), 1)

    def test_each_route_criterion_alone_makes_the_run_incomplete(self):
        self.assertTrue(full_run("route").evidence()["complete"])
        for lease in (0, 1):
            with self.subTest(router_arp=lease):
                step = full_run("route", skip_router_arp=lease)
                self.assertEqual(step.machine.router_arps, [lease, 1 - lease])
                self.assertFalse(step.evidence()["complete"])
                with self.assertRaisesRegex(ProtocolError, "incomplete"):
                    validate_transcript(step.evidence())
                step.machine.router_arps = [1, 1]  # the missing ARP was the only failing criterion
                self.assertTrue(step.evidence()["complete"])
        for name, value in (("naks", 0), ("naks", 2), ("link_downs", 1)):
            with self.subTest(name=name, value=value):
                step = full_run("route")
                step.machine.counts[name] = value
                self.assertFalse(step.evidence()["complete"])

    def test_route_case_naks_and_cases_cannot_be_swapped(self):
        step = Recorder("route")
        first_lease(step)
        nak, = step(dhcp(3, 0x22222222, ciaddr=LEASES[0]))
        self.assertEqual((nak[:6], options(nak)[53]), (BROADCAST_MAC, bytes((6,))))
        for recorded, claimed in (("dhcp", "route"), ("route", "dhcp")):
            with self.subTest(recorded=recorded):
                evidence = full_run(recorded).evidence()
                with self.assertRaisesRegex(ProtocolError, "server reply differs"):
                    validate_transcript(dict(evidence, case=claimed))


class RouteRunnerTest(unittest.TestCase):
    """evaluate()'s route branch in isolation; validate_transcript and sequence are covered elsewhere."""
    def setUp(self):
        import run_network_dhcp as runner
        self.runner = runner

    def evaluate(self, peer):
        counts = peer["counts"]
        observed = dict(network=dict(NET_TX_COMPLETED=counts["client_frames"],
                                     NET_RX_DELIVERED=counts["server_frames"]),
                        processes=dict(SERVICE={"576": int.from_bytes(LEASES[0], "big"),
                                                "584": int.from_bytes(LEASES[1], "big"),
                                                "448": counts["dns_queries"], "512": counts["dns_spoofs"]}))
        report = dict(raw_qemu_exit=33, timed_out=False, kernel_feature=self.runner.FEATURE, timeout_s=90,
                      qemu_version="QEMU emulator version 9", duration_s=1.0, stdout="")
        with patch.object(self.runner, "sequence", return_value=observed), \
                patch.object(self.runner, "validate_transcript", side_effect=lambda p: p):
            return self.runner.evaluate(report, dict(peer, passed=True, connected=True, error=None,
                                                     rejected_frame=None), "route")

    def test_route_branch_requires_nak_router_arps_and_lease(self):
        self.assertEqual(self.runner.CASES["route"], self.runner.FEATURE)
        self.assertEqual(len(set(self.runner.SUMMARIES.values())), len(self.runner.SUMMARIES))
        good = full_run("route").evidence()
        self.evaluate(good)
        mutants = {"no nak": dict(counts=dict(good["counts"], naks=0)),
                   "link drop": dict(counts=dict(good["counts"], link_downs=1)),
                   "lease 1 not routed": dict(router_arps=[1, 0]), "one lease": dict(router_arps=[1]),
                   "text count": dict(router_arps=["1", 1]), "missing": dict(router_arps=None),
                   "/24": dict(mask="255.255.255.0"), "on-link router": dict(router="192.0.2.1")}
        for name, change in mutants.items():
            with self.subTest(name), self.assertRaisesRegex(ValueError, "route case"):
                self.evaluate(dict(good, **change))


class DhcpRunnerSummaryTest(unittest.TestCase):
    """F8/F11: a newer attempt always replaces an earlier passing stable summary."""
    def setUp(self):
        import build as builder
        import run_network_dhcp as runner
        self.builder, self.runner = builder, runner
        (runner.ROOT / "build").mkdir(exist_ok=True)
        # Under the checkout (private_path) but never the real BUILD that holds native evidence.
        self.build = Path(tempfile.mkdtemp(prefix="test-dhcp-summary-", dir=runner.ROOT / "build"))
        self.addCleanup(shutil.rmtree, self.build)
        self.summary = self.build / "network-dhcp-report.json"
        self.summary.write_text(json.dumps({"passed": True, "network_dhcp_gate": True}))

    def summary_json(self):
        return json.loads(self.summary.read_text())

    def test_stale_no_build_failure_replaces_earlier_pass(self):
        with patch.object(self.runner, "BUILD", self.build), \
                patch.object(self.runner, "source_hash", return_value="a" * 64):
            with self.assertRaises(ValueError):
                self.runner.main(["--no-build"])  # no source-matching manifest in this BUILD
        summary = self.summary_json()
        self.assertIs(summary["passed"], False)
        self.assertIs(summary["network_dhcp_gate"], False)
        self.assertIn("ValueError", summary["error"])

    def test_build_failure_is_published_and_summary_invalidated_first(self):
        seen = []
        def failing_build(*_):
            seen.append(self.summary_json()["passed"])
            raise subprocess.CalledProcessError(101, ["cargo", "build", "--target-dir", str(self.build)])
        with patch.object(self.runner, "BUILD", self.build), \
                patch.object(self.runner, "source_hash", return_value="a" * 64), \
                patch.object(self.builder, "ensure_lockfile"), \
                patch.object(self.builder, "build", side_effect=failing_build), \
                patch.object(self.runner, "run_network_dhcp") as run:
            with self.assertRaises(subprocess.CalledProcessError):
                self.runner.main([])
        self.assertEqual(seen, [False])
        run.assert_not_called()
        summary = self.summary_json()
        self.assertIs(summary["passed"], False)
        self.assertIn("CalledProcessError", summary["error"])
        self.assertNotIn(str(self.build), summary["error"])

    def test_source_is_frozen_before_build_and_success_publishes_normally(self):
        order = []
        def fingerprint():
            order.append("hash")
            return "f" * 64
        def run(*, timeout, frozen):
            order.append(("run", frozen))
            self.runner.publish_json(self.summary, {"passed": True})
            return {"passed": True}
        with patch.object(self.runner, "BUILD", self.build), \
                patch.object(self.runner, "source_hash", side_effect=fingerprint), \
                patch.object(self.builder, "ensure_lockfile", side_effect=lambda: order.append("lock")), \
                patch.object(self.builder, "build", side_effect=lambda *_: order.append("build")), \
                patch.object(self.runner, "run_network_dhcp", side_effect=run):
            self.assertEqual(self.runner.main([]), 0)
        # Cargo.lock exists before the freeze, so a first build cannot change the fingerprint.
        self.assertEqual(order, ["lock", "hash", "build", ("run", "f" * 64)])
        self.assertIs(self.summary_json()["passed"], True)


class BuildSourceFingerprintTest(unittest.TestCase):
    """F11: build() refuses a source that changed between its first and last fingerprint."""
    def setUp(self):
        import build as builder
        self.builder, self.calls = builder, []
        (builder.ROOT / "build").mkdir(exist_ok=True)

    def assert_fingerprint_brackets_compiles(self):
        # First fingerprint before any compile, second after the last one.
        self.assertEqual((self.calls[0], self.calls[-1], self.calls.count("hash")), ("hash", "hash", 2))
        self.assertGreaterEqual(self.calls.count("compile"), 2)

    def fingerprints(self, *values):
        values = iter(values)
        def fingerprint():
            self.calls.append("hash")
            return next(values)
        return fingerprint

    def test_source_change_during_build_fails_before_manifest(self):
        with patch.object(self.builder, "source_hash", side_effect=self.fingerprints("a" * 64, "b" * 64)), \
                patch.object(self.builder, "run_logged", side_effect=lambda *_, **__: self.calls.append("compile")), \
                patch.object(self.builder, "inspect_pe") as pe, \
                patch.object(self.builder.shutil, "copy2") as copy, \
                patch.object(self.builder, "save_json") as save:
            with self.assertRaisesRegex(ValueError, "Source changed during the build"):
                self.builder.build()
        self.assert_fingerprint_brackets_compiles()
        pe.assert_not_called()
        copy.assert_not_called()
        save.assert_not_called()

    def test_unchanged_source_records_build_start_fingerprint(self):
        build = Path(tempfile.mkdtemp(prefix="test-build-fingerprint-", dir=self.builder.ROOT / "build"))
        self.addCleanup(shutil.rmtree, build)
        with patch.object(self.builder, "source_hash", side_effect=self.fingerprints("a" * 64, "a" * 64)), \
                patch.object(self.builder, "run_logged", side_effect=lambda *_, **__: self.calls.append("compile")), \
                patch.object(self.builder, "BUILD", build), \
                patch.object(self.builder, "sha256", return_value="0" * 64), \
                patch.object(Path, "read_bytes", return_value=b""), \
                patch.object(self.builder, "inspect_pe", return_value={}), \
                patch.object(self.builder, "inspect_elf", return_value={"segments": [{"page_end": self.builder.KERNEL_START}]}), \
                patch.object(self.builder.shutil, "copy2"), \
                patch.object(self.builder, "save_json") as save:
            manifest = self.builder.build()
        self.assert_fingerprint_brackets_compiles()
        self.assertEqual(manifest["source_sha256"], "a" * 64)
        self.assertEqual(save.call_args_list[0].args[1]["source_sha256"], "a" * 64)


    def test_missing_lockfile_is_generated_before_the_first_fingerprint(self):
        lockfile, exists = self.builder.ROOT / "Cargo.lock", Path.exists
        def step(args, name, **_):
            self.calls.append("lockfile" if name == "lockfile" else "compile")
        with patch.object(Path, "exists", lambda path: False if path == lockfile else exists(path)), \
                patch.object(self.builder, "source_hash", side_effect=self.fingerprints("a" * 64, "b" * 64)), \
                patch.object(self.builder, "run_logged", side_effect=step), \
                patch.object(self.builder, "inspect_pe"), \
                patch.object(self.builder.shutil, "copy2"), \
                patch.object(self.builder, "save_json") as save:
            with self.assertRaisesRegex(ValueError, "Source changed during the build"):
                self.builder.build()
        self.assertEqual(self.calls[:2], ["lockfile", "hash"])
        save.assert_not_called()

if __name__ == "__main__":
    unittest.main()
