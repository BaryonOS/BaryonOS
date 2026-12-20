#!/usr/bin/env python3
"""Host tests for the N02-T6 libslirp oracle, pcap parser and runner binding; no QEMU or native evidence."""
from __future__ import annotations
import socket
import struct
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import network_slirp_oracle as slirp
import run_network_dhcp as runner
from network_service_peer import REQUESTS, RESPONSES

SLIRP_MAC = bytes.fromhex("5255c0000201")
LEASE = socket.inet_aton(slirp.DHCP_START)


def ip(source, target, protocol, body):
    header = struct.pack("!BBHHHBBH4s4s", 0x45, 0, 20 + len(body), 0, 0, 64, protocol, 0,
                         socket.inet_aton(source), socket.inet_aton(target))
    return header + body


def frame(destination, source, payload, ethertype=0x0800):
    return destination + source + struct.pack("!H", ethertype) + payload


def udp(sport, dport, payload):
    return struct.pack("!HHHH", sport, dport, 8 + len(payload), 0) + payload


def ack(router=slirp.HOST, dns=slirp.DNS, address=LEASE):
    bootp = (struct.pack("!BBBBIHH", 2, 1, 6, 0, 1, 0, 0) + b"\0" * 4 + address + b"\0" * 8
             + slirp.GUEST_MAC + b"\0" * 202 + b"\x63\x82\x53\x63")
    options = (bytes((53, 1, 5, 1, 4)) + socket.inet_aton("255.255.255.0") + bytes((3, 4))
               + socket.inet_aton(router) + bytes((6, 4)) + socket.inet_aton(dns)
               + bytes((51, 4)) + struct.pack("!I", 86400) + bytes((54, 4)) + socket.inet_aton(slirp.HOST) + b"\xff")
    return frame(slirp.GUEST_MAC, SLIRP_MAC, ip(slirp.HOST, slirp.DHCP_START, 17, udp(67, 68, bootp + options)))


def qname(name=slirp.NAME):
    return b"".join(bytes((len(p),)) + p.encode() for p in name.split(".")) + b"\0"


def query(ident=7, port=50000, name=slirp.NAME):
    message = struct.pack("!HHHHHH", ident, 0x0100, 1, 0, 0, 0) + qname(name) + struct.pack("!HH", 1, 1)
    return frame(bytes.fromhex("5255c0000203"), slirp.GUEST_MAC,
                 ip(slirp.DHCP_START, slirp.DNS, 17, udp(port, 53, message)))


def response(addresses, name=slirp.NAME, rcode=0):
    message = struct.pack("!HHHHHH", 7, 0x8180 | rcode, 1, len(addresses), 0, 0) + qname(name) + struct.pack("!HH", 1, 1)
    for address in addresses:
        message += b"\xc0\x0c" + struct.pack("!HHIH", 1, 1, 60, 4) + socket.inet_aton(address)
    return frame(slirp.GUEST_MAC, bytes.fromhex("5255c0000203"),
                 ip(slirp.DNS, slirp.DHCP_START, 17, udp(53, 50000, message)))


def aaaa(dns_frame):
    """Same frame with the question type changed from A to AAAA."""
    at = dns_frame.index(b"\0\x01\0\x01", 42 + 12)
    return dns_frame[:at] + b"\0\x1c" + dns_frame[at + 2:]


def syn(target=slirp.HOST, port=slirp.HTTP_PORT):
    segment = struct.pack("!HHIIBBHHH", 40000, port, 1, 0, 5 << 4, 0x02, 4096, 0, 0)
    return frame(SLIRP_MAC, slirp.GUEST_MAC, ip(slirp.DHCP_START, target, 6, segment))


def pcap(frames, *, magic=b"\xd4\xc3\xb2\xa1", linktype=1, slice_last=False):
    data = magic + struct.pack("<HHiIII", 2, 4, 0, 0, 65535, linktype)
    for i, f in enumerate(frames):
        wire = len(f) + (1 if slice_last and i == len(frames) - 1 else 0)
        data += struct.pack("<IIII", 0, 0, len(f), wire) + f
    return data


class ScriptedResolverTest(unittest.TestCase):
    def test_window_resolve_mode_replies_to_each_uncached_negative_query(self):
        peer = ("127.0.0.1", 40000)
        names = [slirp.NAME, slirp.NEGATIVE, slirp.NEGATIVE]
        queries = [slirp._dns_query(name, ident) for ident, name in enumerate(names, 1)]
        with patch.object(slirp.socket, "socket") as socket_factory, \
                patch.object(slirp.time, "monotonic", side_effect=[0, 0, 0, 2]):
            udp_socket = socket_factory.return_value
            udp_socket.recvfrom.side_effect = [(query, peer) for query in queries]
            resolver = slirp.ScriptedResolver(16, 1)
            resolver.run()
        self.assertIsNone(resolver.error)
        self.assertEqual(resolver.queries, names)
        self.assertEqual(resolver.sent, ["positive", "negative", "negative"])
        replies = [call.args[0] for call in udp_socket.sendto.call_args_list]
        self.assertEqual([reply[:2] for reply in replies], [query[:2] for query in queries])
        self.assertEqual(slirp.dns_answers(replies[0], slirp.NAME), (0, [slirp.FIXTURE_ADDRESS]))
        for reply in replies[1:]:
            self.assertEqual(slirp.dns_answers(reply, slirp.NEGATIVE), (3, []))
            self.assertEqual(struct.unpack("!H", reply[8:10])[0], 0)  # No authority SOA/cache lifetime.

    def test_subgrant_mode_is_not_a_scripted_resolver_mode(self):
        with patch.object(slirp.socket, "socket") as socket_factory:
            with self.assertRaises(ValueError):
                slirp.ScriptedResolver(15, 1)
            socket_factory.assert_not_called()


class PcapTest(unittest.TestCase):
    def parse(self, data):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "slirp.pcap"
            path.write_bytes(data)
            return slirp.parse_pcap(path)

    def test_summary_counts_and_extracts_lease_dns_and_syn(self):
        summary = self.parse(pcap([syn(), ack(), query(), response(["93.184.215.14", "96.7.128.198"])]))
        self.assertEqual((summary["guest_frames"], summary["slirp_frames"], summary["other_frames"]), (2, 2, 0))
        self.assertEqual(summary["other_ip"], 0)
        self.assertEqual(summary["dhcp_acks"], [dict(address=slirp.DHCP_START, router=slirp.HOST, dns=slirp.DNS,
                                                     mask="255.255.255.0", lease_s=86400)])
        self.assertEqual(summary["dns_responses"],
                         [dict(name=slirp.NAME, rcode=0, addresses=["93.184.215.14", "96.7.128.198"])])
        self.assertEqual((summary["http_syns"], summary["foreign"]), (1, []))

    def test_internet_exchange_binds_request_and_response_to_one_connection(self):
        def tcp(guest_to_peer, port, seq, flags, payload=b"", peer_port=slirp.INTERNET_PORT):
            ports = (port, peer_port) if guest_to_peer else (peer_port, port)
            segment = struct.pack("!HHIIBBHHH", *ports, seq, 0, 5 << 4, flags, 4096, 0, 0) + payload
            if guest_to_peer:
                return frame(SLIRP_MAC, slirp.GUEST_MAC, ip(slirp.DHCP_START, slirp.INTERNET_PEER, 6, segment))
            return frame(slirp.GUEST_MAC, SLIRP_MAC, ip(slirp.INTERNET_PEER, slirp.DHCP_START, 6, segment))

        answer = b"HTTP/1.1 301 Moved Permanently\r\n\r\n"

        def exchange(request=slirp.INTERNET_REQUEST, port=40001, extra=()):
            return [tcp(True, port, 100, 0x02), tcp(False, port, 500, 0x12),
                    tcp(True, port, 101, 0x18, request), tcp(False, port, 501, 0x18, answer), *extra]

        good = self.parse(pcap(exchange(extra=[tcp(True, 40001, 100, 0x02)])))["internet"]  # SYN retransmitted
        self.assertEqual(good, dict(connections=1, other=0, request_ok=True, bytes=len(answer), status=301, gaps=False))
        post = slirp.INTERNET_REQUEST.replace(b"GET", b"POST", 1)
        for name, frames, expected in (
                ("post", exchange(post), dict(request_ok=False)),
                ("two requests", exchange(slirp.INTERNET_REQUEST * 2), dict(request_ok=False)),
                ("second connection", exchange(extra=exchange(port=40002)), dict(connections=2)),
                ("other port", exchange(extra=[tcp(True, 40003, 7, 0x02, peer_port=443)]), dict(other=1)),
                ("data without syn", exchange(extra=[tcp(True, 40004, 9, 0x18, b"x")]), dict(other=1, connections=1)),
                ("data before syn", [tcp(True, 40001, 101, 0x18, b"x"), *exchange()], dict(other=1)),
                # A shorter retransmission must not hide the second request.
                ("shorter retransmission", exchange(slirp.INTERNET_REQUEST * 2,
                                                    extra=[tcp(True, 40001, 101, 0x18, slirp.INTERNET_REQUEST)]),
                 dict(request_ok=False, gaps=False)),
                ("conflicting request", exchange(post, extra=[tcp(True, 40001, 101, 0x18, slirp.INTERNET_REQUEST)]),
                 dict(gaps=True)),
                ("conflicting response", exchange(extra=[tcp(False, 40001, 501, 0x18, answer.replace(b"301", b"200"))]),
                 dict(gaps=True))):
            with self.subTest(name):
                self.assertEqual({k: self.parse(pcap(frames))["internet"][k] for k in expected}, expected)

    def test_nxdomain_for_the_negative_name_is_recorded(self):
        frames = [query(ident=7), response(["1.2.3.4"]), query(ident=8, name=slirp.NEGATIVE)]
        negative = bytearray(response([], name=slirp.NEGATIVE, rcode=3))
        negative[42:44] = struct.pack("!H", 8)
        summary = self.parse(pcap(frames + [bytes(negative)]))
        self.assertEqual(summary["dns_responses"], [dict(name=slirp.NAME, rcode=0, addresses=["1.2.3.4"]),
                                                    dict(name=slirp.NEGATIVE, rcode=3, addresses=[])])

    def test_unanswered_query_and_even_unparseable_reply_are_distinct(self):
        frames = [query(), response([slirp.FIXTURE_ADDRESS]), query(ident=8, name=slirp.NEGATIVE)]
        silent = self.parse(pcap(frames))
        self.assertEqual(silent["dns_queries"], [slirp.NAME, slirp.NEGATIVE])
        self.assertEqual(silent["dns_reply_packets"], 1)
        unbound = self.parse(pcap([*frames, response([], name=slirp.NEGATIVE, rcode=3)]))
        self.assertEqual(unbound["dns_responses"], silent["dns_responses"])
        self.assertEqual(unbound["dns_reply_packets"], 2)

    def test_answers_must_match_the_question_of_their_query(self):
        for name, frames in (("negative answer to positive query", [query(), response([], name=slirp.NEGATIVE, rcode=3)]),
                             ("unbound negative", [response([], name=slirp.NEGATIVE, rcode=3)]),
                             ("other name", [query(name="other.example"), response(["1.2.3.4"], name="other.example")]),
                             ("aaaa query", [aaaa(query(name=slirp.NEGATIVE)), response([], name=slirp.NEGATIVE, rcode=3)]),
                             ("aaaa answer", [query(name=slirp.NEGATIVE), aaaa(response([], name=slirp.NEGATIVE, rcode=3))]),
                             ("response as query", [query(name=slirp.NEGATIVE)[:44] + b"\x81"
                                                    + query(name=slirp.NEGATIVE)[45:],
                                                    response([], name=slirp.NEGATIVE, rcode=3)])):
            with self.subTest(name):
                self.assertEqual(self.parse(pcap(frames))["dns_responses"], [])

    def test_other_questions_and_off_net_guest_traffic_are_not_hidden(self):
        summary = self.parse(pcap([query(), response(["1.2.3.4"], name="other.example"), syn(target="198.51.100.9")]))
        self.assertEqual(summary["dns_responses"], [])
        self.assertEqual(summary["foreign"], [f"{slirp.DHCP_START}->198.51.100.9"])

    def test_answers_without_a_matching_guest_query_are_ignored(self):
        for name, frames in (("no query", [response(["1.2.3.4"])]), ("other id", [query(ident=8), response(["1.2.3.4"])]),
                             ("other port", [query(port=50001), response(["1.2.3.4"])])):
            with self.subTest(name):
                self.assertEqual(self.parse(pcap(frames))["dns_responses"], [])

    def test_bad_ipv4_headers_and_fragments_are_counted_not_parsed(self):
        good = syn()
        for name, patch_at, value in (("ihl", 14, 0x44), ("version", 14, 0x65), ("fragment", 20, 0x20)):
            bad = bytearray(good)
            bad[patch_at] = value
            with self.subTest(name):
                summary = self.parse(pcap([bytes(bad)]))
                self.assertEqual((summary["other_ip"], summary["http_syns"]), (1, 0))
        for name, bad in (("short ipv4", good[:30]), ("ipv6", good[:12] + b"\x86\xdd" + good[14:])):
            with self.subTest(name):
                self.assertEqual(self.parse(pcap([bad]))["other_ip"], 1)

    def test_dns_answers_follow_the_guest_resolver_rules(self):
        def message(records):
            body = struct.pack("!HHHHHH", 7, 0x8180, 1, len(records), 0, 0) + qname() + struct.pack("!HH", 1, 1)
            for owner, rtype, rclass, data in records:
                body += owner + struct.pack("!HHIH", rtype, rclass, 60, len(data)) + data
            return body
        a = lambda ip, owner=b"\xc0\x0c", rclass=1: (owner, 1, rclass, socket.inet_aton(ip))
        alias = qname("cdn.example")
        cases = {
            "duplicate": ([a("1.2.3.4"), a("1.2.3.4"), a("5.6.7.8")], ["1.2.3.4", "5.6.7.8"]),
            "class": ([a("1.2.3.4", rclass=3), a("5.6.7.8")], ["5.6.7.8"]),
            "cname": ([(b"\xc0\x0c", 5, 1, alias), a("9.9.9.9", owner=alias), a("1.1.1.1", owner=qname("x.example"))],
                      ["9.9.9.9"]),
        }
        for name, (records, expected) in cases.items():
            with self.subTest(name):
                self.assertEqual(slirp.dns_answers(message(records), slirp.NAME), (0, expected))
        with self.subTest("cname loop"):
            loop = [(b"\xc0\x0c", 5, 1, alias), (alias, 5, 1, qname())]
            self.assertIsNone(slirp.dns_answers(message(loop), slirp.NAME))

    def test_malformed_captures_are_refused(self):
        for name, data in (("magic", pcap([ack()], magic=b"\xa1\xb2\xc3\xd4")), ("linktype", pcap([ack()], linktype=0)),
                           ("sliced", pcap([ack()], slice_last=True)), ("truncated", pcap([ack()])[:-3]),
                           ("empty", b"")):
            with self.subTest(name), self.assertRaises(ValueError):
                self.parse(data)

    def test_truncated_dns_answers_are_ignored(self):
        payload = response(["1.2.3.4"])[14 + 20 + 8:]
        self.assertIsNone(slirp.dns_answers(payload[:-2], slirp.NAME))
        self.assertEqual(slirp.dns_answers(payload, slirp.NAME), (0, ["1.2.3.4"]))


class BindCaptureTest(unittest.TestCase):
    """N1: the retained pcap must match the report's hash and parsed summary."""

    def test_only_the_hashed_and_parsed_capture_binds(self):
        import hashlib
        data = pcap([syn(), ack(), query(), response(["93.184.215.14"])])
        other = pcap([syn(), ack()])
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "slirp.pcap"
            path.write_bytes(data)
            report = dict(wire=slirp.parse_pcap(path), pcap_sha256=hashlib.sha256(data).hexdigest())
            slirp.bind_capture(report, path)
            for name, bad in (("other bytes", None), ("hash only", dict(report, wire={})),
                              ("summary only", dict(report, pcap_sha256="0" * 64))):
                with self.subTest(name), self.assertRaises(ValueError):
                    if bad is None:
                        path.write_bytes(other)
                        slirp.bind_capture(report, path)
                        path.write_bytes(data)
                    else:
                        slirp.bind_capture(bad, path)
            path.unlink()
            with self.assertRaises(OSError):
                slirp.bind_capture(report, path)


class OracleTest(unittest.TestCase):
    def test_silent_resolver_refuses_without_a_private_namespace(self):
        with patch.object(slirp.subprocess, "run") as setup, self.assertRaises(RuntimeError):
            with slirp.silent_resolver(Path("."), slirp.namespace_ids()):
                self.fail("resolver setup escaped its namespace check")
        setup.assert_not_called()

    def test_exactly_app_b_request_gets_app_b_response(self):
        with patch.object(slirp, "HTTP_PORT", 0):
            with slirp.SlirpOracle(2) as oracle:
                port = oracle.listener.getsockname()[1]
                with socket.create_connection(("127.0.0.1", port)) as client:
                    client.sendall(REQUESTS[1])
                    data = b""
                    while chunk := client.recv(4096):
                        data += chunk
        evidence = oracle.finish()
        self.assertEqual(data, RESPONSES[1])
        self.assertEqual((evidence["connections"], evidence["request_ok"], evidence["error"]), (1, True, None))

    def test_bytes_after_the_request_are_refused(self):
        with patch.object(slirp, "HTTP_PORT", 0):
            with slirp.SlirpOracle(2) as oracle:
                with socket.create_connection(("127.0.0.1", oracle.listener.getsockname()[1])) as client:
                    client.sendall(REQUESTS[1] + b"x")
                    while client.recv(4096):
                        pass
        self.assertEqual(oracle.finish()["error"], "bytes after app B's request")

    def test_wrong_request_is_refused(self):
        with patch.object(slirp, "HTTP_PORT", 0):
            with slirp.SlirpOracle(2) as oracle:
                with socket.create_connection(("127.0.0.1", oracle.listener.getsockname()[1])) as client:
                    client.sendall(REQUESTS[0])
                    self.assertEqual(client.recv(4096), b"")
        evidence = oracle.finish()
        self.assertEqual((evidence["request_ok"], evidence["error"]), (False, "request differs from app B's request"))


NEGATIVE = dict(name=slirp.NEGATIVE, rcode=3, addresses=[])
POSITIVE = dict(name=slirp.NAME, rcode=0, addresses=["93.184.215.14", "96.7.128.198"])


class SlirpRunnerTest(unittest.TestCase):
    """evaluate_slirp() in isolation; sequence() and the pcap parser are covered elsewhere."""
    RUN = runner.ROOT / "build/run/network-dhcp-x"

    def report(self, **wire):
        pcap_rel = self.RUN.relative_to(runner.ROOT).as_posix() + "/slirp.pcap"
        good = dict(guest_frames=20, slirp_frames=18, other_frames=0, other_ip=0, foreign=[], http_syns=1,
                    dhcp_acks=[dict(address=slirp.DHCP_START, router=slirp.HOST, dns=slirp.DNS,
                                    mask="255.255.255.0", lease_s=86400)],
                    dns_responses=[dict(name=slirp.NAME, rcode=0, addresses=["93.184.215.14", "96.7.128.198"]),
                                   NEGATIVE])
        command = ["qemu", "-nic", "none", "-object", "rng-random,id=rng0"] + slirp.arguments(pcap_rel)
        return dict(command=command, run_directory=str(self.RUN), wire=dict(good, **wire))

    def evaluate(self, report, oracle=None, a656=None, a664=2, address=None, queries=2, elapsed=0, fresh=0,
                 case="slirp"):
        lease = int.from_bytes(LEASE, "big") if address is None else address
        observed = dict(network=dict(NET_TX_COMPLETED=20, NET_RX_DELIVERED=18),
                        processes=dict(SERVICE={"576": lease, "584": lease, "448": queries},
                                       APP_A={"656": int.from_bytes(socket.inet_aton("93.184.215.14"), "big")
                                              if a656 is None else a656, "664": a664, "632": elapsed,
                                              "640": fresh}))
        oracle = dict(connections=1, request_ok=True, response_sent=True, error=None) if oracle is None else oracle
        return runner.evaluate_slirp(report, oracle, observed, case=case)

    def test_checkout_relative_run_binds_the_same_capture(self):
        relative = self.RUN.relative_to(runner.ROOT).as_posix()
        self.evaluate(dict(self.report(), run_directory=relative))
        for other in (relative + "-other", "../" + relative):
            with self.subTest(path=other), self.assertRaises(ValueError):
                self.evaluate(dict(self.report(), run_directory=other))

    def test_good_report_passes_and_case_is_registered(self):
        self.assertEqual(runner.CASES["slirp"], "test-net-service-slirp")
        self.evaluate(self.report())

    def test_silent_case_requires_guest_deadline_and_actual_upstream_and_wire_evidence(self):
        self.assertEqual(runner.CASES["slirp-timeout"], "test-net-service-slirp-timeout")
        wire = dict(dns_queries=[slirp.NAME, slirp.NEGATIVE], dns_reply_packets=1,
                    dns_responses=[dict(POSITIVE, addresses=[slirp.FIXTURE_ADDRESS])])
        oracle = dict(connections=1, request_ok=True, response_sent=True, error=None,
                      silent_upstream_queries=[slirp.NEGATIVE])
        expected = dict(oracle=oracle, a656=int.from_bytes(socket.inet_aton(slirp.FIXTURE_ADDRESS), "big"),
                        a664=1, elapsed=300, case="slirp-timeout")
        self.evaluate(self.report(**wire), **expected)
        for name, wire_change, change in (
                ("early", {}, {"elapsed": 299}),
                ("late", {}, {"elapsed": 700}),
                ("missing upstream", {}, {"oracle": dict(oracle, silent_upstream_queries=[])}),
                ("unseen query", {"dns_queries": [slirp.NAME]}, {}),
                ("extra reply", {"dns_reply_packets": 2}, {}),
                ("NXDOMAIN", {"dns_responses": [*wire["dns_responses"], NEGATIVE]}, {})):
            with self.subTest(name), self.assertRaises(ValueError):
                self.evaluate(self.report(**dict(wire, **wire_change)), **dict(expected, **change))

    def scripted_case(self, case):
        positive = dict(query=0, name=slirp.NAME, parsed=True, truncated=False, rcode=0,
                        addresses=[slirp.FIXTURE_ADDRESS])
        fixture = dict(oracle=None, a656=int.from_bytes(socket.inet_aton(slirp.FIXTURE_ADDRESS), "big"), a664=1,
                       case=case)
        if case == "slirp-truncated":
            queries, sent = [slirp.NAME, slirp.NEGATIVE], ["positive", "malformed", "truncated"]
            replies = [positive,
                       dict(query=1, name=slirp.NEGATIVE, parsed=False, truncated=False, rcode=None, addresses=None),
                       dict(query=1, name=slirp.NEGATIVE, parsed=True, truncated=True, rcode=0, addresses=[])]
            fixture.update(elapsed=12)
        else:
            queries, sent = [slirp.NAME, slirp.LATE, slirp.LATE], ["positive", "stale", "fresh"]
            replies = [positive,
                       dict(query=1, name=slirp.LATE, parsed=True, truncated=False, rcode=0,
                            addresses=[slirp.STALE_ADDRESS]),
                       dict(query=2, name=slirp.LATE, parsed=True, truncated=False, rcode=0,
                            addresses=[slirp.FRESH_ADDRESS])]
            fixture.update(elapsed=300, queries=3, fresh=int.from_bytes(socket.inet_aton(slirp.FRESH_ADDRESS), "big"))
        fixture["oracle"] = dict(connections=1, request_ok=True, response_sent=True, error=None,
                                 scripted_resolver=dict(mode=runner.ISOLATED[case], queries=queries, sent=sent,
                                                        error=None))
        wire = dict(dns_queries=queries, dns_reply_packets=3, dns_replies=replies,
                    dns_responses=[dict(POSITIVE, addresses=[slirp.FIXTURE_ADDRESS])])
        return wire, fixture

    def test_scripted_cases_bind_every_reply_to_its_query_and_status(self):
        for case in ("slirp-truncated", "slirp-stale"):
            self.assertEqual(runner.CASES[case], "test-net-service-" + case)
            wire, fixture = self.scripted_case(case)
            self.evaluate(self.report(**wire), **fixture)
            replies = wire["dns_replies"]
            oracle = fixture["oracle"]
            for name, wire_change, change in (
                    ("reordered", {"dns_replies": [replies[0], replies[2], replies[1]]}, {}),
                    ("missing reply", {"dns_replies": replies[:2], "dns_reply_packets": 2}, {}),
                    ("late answers fresh query", {"dns_replies": [replies[0], dict(replies[1], query=2), replies[2]]},
                     {}),
                    ("extra query", {"dns_queries": [*wire["dns_queries"], slirp.NAME]}, {}),
                    ("resolver error", {}, {"oracle": dict(oracle, scripted_resolver=dict(
                        oracle["scripted_resolver"], error="ValueError: x"))}),
                    ("wrong status", {}, {"elapsed": 11 if case == "slirp-truncated" else 299}),
                    ("stale address accepted", {}, {"fresh": int.from_bytes(socket.inet_aton(slirp.STALE_ADDRESS),
                                                                            "big")}),
                    ("query count", {}, {"queries": 2 if case == "slirp-stale" else 3})):
                with self.subTest(case=case, mutation=name), self.assertRaises(ValueError):
                    self.evaluate(self.report(**dict(wire, **wire_change)), **dict(fixture, **change))

    def test_scripted_replies_are_what_the_guest_parser_sees(self):
        query = (struct.pack("!HHHHHH", 0x1234, 0x0100, 1, 0, 0, 0) + b"\x04late\x04test\0\0\x01\0\x01")
        self.assertEqual(slirp.dns_answers(slirp.reply(query, addresses=(slirp.FRESH_ADDRESS,)), slirp.LATE),
                         (0, [slirp.FRESH_ADDRESS]))
        truncated = slirp.reply(query, flags=0x8380)
        self.assertEqual((truncated[:2], struct.unpack("!H", truncated[2:4])[0] & 0x0200), (query[:2], 0x0200))
        self.assertIsNone(slirp.dns_answers(slirp.malformed(query), slirp.LATE))
        with self.assertRaises(ValueError):
            slirp.ScriptedResolver(8, 0)

    def internet_case(self, simulation=False):
        peer = int.from_bytes(socket.inet_aton(slirp.INTERNET_PEER), "big")
        wire = dict(http_syns=0, foreign=[f"{slirp.DHCP_START}->{slirp.INTERNET_PEER}"],
                    internet=dict(connections=1, other=0, request_ok=True, bytes=345, status=301, gaps=False))
        oracle = dict(connections=0, request_ok=False, response_sent=False, error=None)
        if simulation:
            oracle["internet_simulation"] = dict(simulation=True, queries=[], requests=[True], error=None)
        b = {"632": 301, "640": peer, "648": 80, "456": 345}
        return wire, oracle, b

    def evaluate_internet(self, report, oracle, b):
        lease = int.from_bytes(LEASE, "big")
        observed = dict(network=dict(NET_TX_COMPLETED=20, NET_RX_DELIVERED=18),
                        processes=dict(SERVICE={"576": lease, "584": lease, "448": 2},
                                       APP_A={"656": int.from_bytes(socket.inet_aton("93.184.215.14"), "big"),
                                              "664": 2, "632": 0, "640": 0},
                                       APP_B=b))
        return runner.evaluate_slirp(report, oracle, observed, case="slirp-internet")

    def test_internet_case_binds_app_b_to_the_one_destination(self):
        self.assertEqual(runner.CASES["slirp-internet"], "test-net-service-slirp-internet")
        for simulation in (False, True):
            wire, oracle, b = self.internet_case(simulation)
            report = self.report(**wire)
            if simulation:
                report["simulation"] = True
            else:
                report["egress_probes"] = dict(passed=True, results=[])
            self.evaluate_internet(report, oracle, b)
            for name, wire_change, oracle_change, b_change, report_change in (
                    ("oracle touched", {}, {"connections": 1}, {}, {}),
                    ("other destination", {"foreign": [f"{slirp.DHCP_START}->1.0.0.1"]}, {}, {}, {}),
                    ("loopback http", {"http_syns": 1}, {}, {}, {}),
                    ("no connection", {"internet": dict(wire["internet"], connections=0)}, {}, {}, {}),
                    ("two connections", {"internet": dict(wire["internet"], connections=2)}, {}, {}, {}),
                    ("other port", {"internet": dict(wire["internet"], other=1)}, {}, {}, {}),
                    ("request differs", {"internet": dict(wire["internet"], request_ok=False)}, {}, {}, {}),
                    ("gap", {"internet": dict(wire["internet"], gaps=True)}, {}, {}, {}),
                    ("status differs", {}, {}, {"632": 200}, {}),
                    ("length differs", {}, {}, {"456": 344}, {}),
                    ("peer differs", {}, {}, {"640": 0x01000001}, {}),
                    ("port differs", {}, {}, {"648": 443}, {}),
                    ("probes", {}, {}, {}, {"simulation": None, "egress_probes": dict(passed=False)}
                     if not simulation else {"simulation": None})):
                report = self.report(**dict(wire, **wire_change))
                report.update({"simulation": True} if simulation else {"egress_probes": dict(passed=True)})
                report.update({k: v for k, v in report_change.items() if v is not None})
                for key, value in report_change.items():
                    if value is None:
                        report.pop(key, None)
                with self.subTest(simulation=simulation, mutation=name), self.assertRaises(ValueError):
                    self.evaluate_internet(report, dict(oracle, **oracle_change), dict(b, **b_change))

    def test_internet_gate_refuses_outside_a_github_hosted_runner(self):
        with tempfile.TemporaryDirectory() as directory, patch.dict(
                "os.environ", {"GITHUB_ACTIONS": "", "RUNNER_ENVIRONMENT": ""}), self.assertRaises(RuntimeError):
            runner.internet_gate(Path(directory))

    def test_egress_positive_probe_retries_only_timeouts(self):
        replies = iter([(False, "TimeoutError"), (False, "TimeoutError"), (True, "answered")])
        local = lambda server, wait: next(replies) if server == slirp.INTERNET_PEER else (False, "PermissionError")
        with patch.object(slirp, "_dns_answered", side_effect=local), \
                patch.object(slirp, "_tcp_blocked", return_value=(True, "ConnectionRefusedError")):
            result = slirp.egress_probes()
        self.assertTrue(result["passed"])
        self.assertEqual(result["results"][0]["detail"], "answered (attempt 3 of 3)")
        calls = []
        def peer_once(server, wait):
            calls.append(server)
            return (False, "unrelated reply") if server == slirp.INTERNET_PEER else (False, "PermissionError")
        with patch.object(slirp, "_dns_answered", side_effect=peer_once), \
                patch.object(slirp, "_tcp_blocked", return_value=(True, "ConnectionRefusedError")):
            self.assertFalse(slirp.egress_probes()["passed"])
        self.assertEqual(calls.count(slirp.INTERNET_PEER), 1)  # a wrong reply is never retried

    def test_egress_probes_need_every_negative_blocked(self):
        local = lambda server, wait: (True, "answered") if server == slirp.INTERNET_PEER else (False, "PermissionError")
        with patch.object(slirp, "_dns_answered", side_effect=local), \
                patch.object(slirp, "_tcp_blocked", return_value=(True, "ConnectionRefusedError")):
            result = slirp.egress_probes()
        self.assertTrue(result["passed"])
        self.assertEqual(sum(r["kind"] == "positive" for r in result["results"]), 1)
        self.assertIn("169.254.169.254:80/tcp", [r["target"] for r in result["results"]])
        with patch.object(slirp, "_dns_answered", return_value=(True, "answered")), \
                patch.object(slirp, "_tcp_blocked", return_value=(True, "x")):
            self.assertFalse(slirp.egress_probes()["passed"])  # 8.8.8.8 answered
        with patch.object(slirp, "_dns_answered", return_value=(False, "TimeoutError")), \
                patch.object(slirp, "_tcp_blocked", return_value=(True, "x")):
            failed = slirp.egress_probes()
        self.assertFalse(failed["passed"])
        self.assertIn("host forward blocked", failed["results"][0]["detail"])
        # A negative DNS probe that times out or gets any reply is not the namespace's own reject.
        for detail in ("TimeoutError", "unrelated reply"):
            with patch.object(slirp, "_dns_answered", side_effect=lambda server, wait: (
                    (True, "answered") if server == slirp.INTERNET_PEER else (False, detail))), \
                    patch.object(slirp, "_tcp_blocked", return_value=(True, "ConnectionRefusedError")), \
                    self.subTest(detail=detail):
                self.assertFalse(slirp.egress_probes()["passed"])

    def test_tcp_probe_counts_only_a_local_refusal_as_blocked(self):
        class Probe:
            def __init__(self, error):
                self.error = error
            def __enter__(self):
                return self
            def __exit__(self, *exc):
                return False
            def settimeout(self, wait):
                pass
            def connect(self, address):
                if self.error:
                    raise self.error

        for family, error, blocked in ((socket.AF_INET, ConnectionRefusedError(), True),
                                       (socket.AF_INET, TimeoutError(), False),
                                       (socket.AF_INET, None, False),
                                       (socket.AF_INET6, OSError(101, "unreachable"), True)):
            with patch.object(slirp.socket, "socket", return_value=Probe(error)), self.subTest(error=error):
                self.assertEqual(slirp._tcp_blocked(family, "192.0.2.9", 80, 1)[0], blocked)

    def test_internet_gate_requires_the_egress_namespace(self):
        hosted = {"GITHUB_ACTIONS": "true", "RUNNER_ENVIRONMENT": "github-hosted"}
        with tempfile.TemporaryDirectory() as directory, patch.dict("os.environ", hosted), \
                patch.object(runner.socket, "if_nameindex", return_value=[(1, "lo"), (2, "eth0")]), \
                self.assertRaisesRegex(RuntimeError, "n02inet"):
            runner.internet_gate(Path(directory))

    def test_internet_stream_reassembles_by_sequence(self):
        line = b"HTTP/1.1 301 Moved Permanently\r\n"
        segments = [(1001, line[:10]), (1011, line[10:]), (1001 + len(line), b"rest"), (1001, line[:4])]
        request = [(7, slirp.INTERNET_REQUEST[:5]), (12, slirp.INTERNET_REQUEST[5:])]
        self.assertEqual(slirp._internet_stream({(1, 6)}, 1001, segments, 7, request),
                         dict(connections=1, other=0, request_ok=True, bytes=len(line) + 4, status=301, gaps=False))
        self.assertTrue(slirp._internet_stream({(1, 6)}, 1001, [(1011, line[10:])])["gaps"])
        self.assertTrue(slirp._internet_stream({(1, 6)}, 1001, segments, 7, request[1:])["gaps"])
        self.assertTrue(slirp._internet_stream({(1, 6)}, 1001, segments + [(1001, b"HTTP/1.1 200")])["gaps"])
        self.assertEqual(slirp._internet_stream(set(), None, {})["status"], None)

    def test_slirp_link_handshake_waits_for_quiet_then_down_observed(self):
        class Fake:
            pass
        resolver, oracle = Fake(), Fake()
        resolver.sent, oracle.result = ["positive"], dict(response_sent=False)
        control = runner.SlirpLinkHandshake(resolver, oracle, self.RUN, 0)
        toggles = []
        control.toggle = lambda up, process: toggles.append(up)
        control(b"", None)
        self.assertEqual((toggles, control.phase), ([], "wait-quiet"))
        resolver.sent.append("negative")
        oracle.result["response_sent"] = True
        control(b"", None)
        control.ready_at -= control.QUIET_S
        control(b"", None)
        self.assertEqual((toggles, control.phase), ([False], "wait-observed"))
        control(b"NETLINK:QUERY:DOWN:" + b"%020d" % 1 + b"\n", None)
        self.assertEqual(toggles, [False])
        control(runner.DOWN_OBSERVED, None)
        self.assertEqual((toggles, control.phase), ([False, True], "done"))
        self.assertEqual(runner.ISOLATED["slirp-link"], 12)
        self.assertEqual(runner.CASES["slirp-link"], "test-net-service-slirp-link")

    def test_mutants_are_refused(self):
        first_ack = self.report()["wire"]["dhcp_acks"][0]
        mutants = {
            "tx count": (self.report(guest_frames=21), {}),
            "rx count": (self.report(slirp_frames=17), {}),
            "other frame": (self.report(other_frames=1), {}),
            "other ip": (self.report(other_ip=1), {}),
            "foreign": (self.report(foreign=["192.0.2.15->198.51.100.9"]), {}),
            "no http": (self.report(http_syns=0), {}),
            "two acks": (self.report(dhcp_acks=[first_ack, first_ack]), {}),
            "router": (self.report(dhcp_acks=[dict(first_ack, router="192.0.2.2")]), {}),
            "lease": (self.report(), dict(address=0xc0000210)),
            "unseen answer": (self.report(), dict(a656=0x01020304)),
            "count": (self.report(), dict(a664=1)),
            "second answer": (self.report(dns_responses=[POSITIVE, POSITIVE, NEGATIVE]), {}),
            "nxdomain": (self.report(dns_responses=[dict(POSITIVE, rcode=3), NEGATIVE]), {}),
            "private answer": (self.report(dns_responses=[dict(POSITIVE, addresses=["10.0.0.1"]), NEGATIVE]),
                               dict(a656=0x0a000001, a664=1)),
            "multicast answer": (self.report(dns_responses=[dict(POSITIVE, addresses=["224.0.0.1"]), NEGATIVE]),
                                 dict(a656=0xe0000001, a664=1)),
            "no negative answer": (self.report(dns_responses=[POSITIVE]), dict(queries=1)),
            "negative hijacked": (self.report(dns_responses=[POSITIVE, dict(NEGATIVE, rcode=0, addresses=["1.2.3.4"])]), {}),
            "negative nodata": (self.report(dns_responses=[POSITIVE, dict(NEGATIVE, rcode=0)]), {}),
            "negative servfail": (self.report(dns_responses=[POSITIVE, dict(NEGATIVE, rcode=2)]), {}),
            "negative twice": (self.report(dns_responses=[POSITIVE, NEGATIVE, NEGATIVE]), dict(queries=3)),
            "query count": (self.report(), dict(queries=3)),
            "oracle": (self.report(), dict(oracle=dict(connections=2, request_ok=True, response_sent=True,
                                                       error="more than one connection reached the oracle"))),
        }
        for name, (report, change) in mutants.items():
            with self.subTest(name), self.assertRaises(ValueError):
                self.evaluate(report, **change)

    def test_extra_network_forwarding_is_refused(self):
        for extra in (["-netdev", "socket,id=n1,connect=127.0.0.1:9"], ["-object", "filter-dump,id=d,netdev=net0,file=x"]):
            report = self.report()
            report["command"] += extra
            with self.subTest(extra), self.assertRaisesRegex(ValueError, "QEMU network"):
                self.evaluate(report)
        report = self.report()
        report["command"] = [item.replace("ipv6=off", "ipv6=off,hostfwd=tcp::1-:22") for item in report["command"]]
        with self.assertRaisesRegex(ValueError, "QEMU network"):
            self.evaluate(report)


if __name__ == "__main__":
    unittest.main()
