#!/usr/bin/env python3
"""N02-T6 host oracle for the libslirp case of tools/run_network_dhcp.py.

QEMU's built-in libslirp user network (`-netdev user`) is the guest's only L2
neighbour: its own DHCP server leases the address, it answers ARP for the
router 192.0.2.1 and the DNS address 192.0.2.3, forwards DNS to the host's
real resolver and translates TCP to 192.0.2.1:<port> to host 127.0.0.1:<port>.
`restrict=off` is required for that translation and for the DNS option; the
project owner approved this harness trust boundary on 24 November 2026 for a
separate, non-required job.

The oracle is (1) one HTTP server on 127.0.0.1:8090 that accepts exactly one
connection, checks app B's exact request and answers app B's exact response,
and (2) a bounded parser of the netdev's filter-dump pcap, which is the wire
record the runner binds to the broker counters and to app A's DNS results.
The isolated variants run in a private loopback-only namespace: the timeout
variant forwards the negative query to a silent endpoint; the truncated and
stale variants answer from a scripted resolver (one malformed then one
truncated reply; a late reply to a timed-out query sent just before the fresh
answer).
"""
from __future__ import annotations
from contextlib import contextmanager
import hashlib
import ipaddress
import json
import os
import socket
import struct
import subprocess
import threading
import time
from pathlib import Path

from network_service_peer import REQUESTS, RESPONSES

NET, HOST, DNS, DHCP_START = "192.0.2.0/24", "192.0.2.1", "192.0.2.3", "192.0.2.15"
GUEST_MAC = bytes.fromhex("020000000007")
HTTP_PORT = 8090
NAME = "example.com"
# RFC 6761 reserves .invalid: a conforming resolver answers NXDOMAIN without an address.
NEGATIVE = "missing.invalid"
ISOLATED_RESOLVER = "198.51.100.53"
SILENT_UPSTREAM = "198.51.100.54"
FIXTURE_ADDRESS = "93.184.216.34"
LATE = "late.test"
STALE_ADDRESS, FRESH_ADDRESS = "203.0.113.10", "203.0.113.20"
# Mode 11 (owner decision 2 December 2026, #529): the agreed resolver and the one
# external HTTP destination, both 1.1.1.1; the guest sends exactly this request.
INTERNET_PEER, INTERNET_PORT = "1.1.1.1", 80
INTERNET_REQUEST = (b"GET / HTTP/1.1\r\nHost: 1.1.1.1\r\nUser-Agent: BaryonOS-N02\r\n"
                    b"Connection: close\r\n\r\n")
# Simulation only (loopback namespace, never evidence): a fixed redirect answer.
# The body makes it span more than one 208-byte service reply, as the real one does.
SIMULATED_BODY = b"N02 simulated redirect body.\n" * 12
SIMULATED_RESPONSE = (b"HTTP/1.1 301 Moved Permanently\r\nLocation: https://1.1.1.1/\r\n"
                      b"Content-Length: " + str(len(SIMULATED_BODY)).encode() + b"\r\n"
                      b"Connection: close\r\n\r\n" + SIMULATED_BODY)
# Egress probes run inside the default-deny namespace before QEMU starts.
NEGATIVE_TCP = (("1.0.0.1", 80), ("8.8.8.8", 443), ("169.254.169.254", 80), ("168.63.129.16", 80),
                ("168.63.129.16", 32526), ("10.0.0.1", 80), ("172.16.0.1", 80), ("192.168.0.1", 80),
                ("1.1.1.1", 443))
NEGATIVE_DNS = ("8.8.8.8", "168.63.129.16")
NEGATIVE_TCP6 = (("2606:4700:4700::1111", 80),)
MAX_PCAP_BYTES = 4 * 1024 * 1024
MAX_FRAMES = 4096


def arguments(pcap: str) -> list[str]:
    """QEMU NIC arguments: run_system.network_arguments with the socket netdev
    replaced by libslirp and a filter-dump of every frame on that netdev."""
    return ["-fw_cfg", "name=opt/org.tianocore/VirtioNetSupport,string=no",
            "-fw_cfg", "name=opt/org.tianocore/IPv4Support,string=no",
            "-fw_cfg", "name=opt/org.tianocore/IPv6Support,string=no",
            "-netdev", f"user,id=net0,net={NET},host={HOST},dhcpstart={DHCP_START},dns={DNS},"
                       "restrict=off,ipv6=off",
            "-object", f"filter-dump,id=dump0,netdev=net0,file={pcap}",
            "-device", "virtio-net-pci,netdev=net0,id=net,addr=0x7,disable-legacy=on,mac=02:00:00:00:00:07,romfile="]


class SlirpOracle:
    """Context manager: listen before QEMU starts; finish() returns evidence."""

    def __init__(self, timeout: float):
        self.timeout = timeout
        self.listener = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        self.listener.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        self.listener.bind(("127.0.0.1", HTTP_PORT))
        self.listener.listen(4)
        self.listener.settimeout(0.2)
        self.stop = threading.Event()
        self.result = dict(connections=0, request_ok=False, response_sent=False, error=None)
        self.thread = threading.Thread(target=self._serve, daemon=True)

    def __enter__(self):
        self.thread.start()
        return self

    def __exit__(self, *_):
        self.stop.set()
        self.thread.join(5)
        self.listener.close()

    def _serve(self):
        while not self.stop.is_set():
            try:
                connection, _ = self.listener.accept()
            except socket.timeout:
                continue
            except OSError as error:
                self.result["error"] = f"accept: {error}"
                return
            with connection:
                self.result["connections"] += 1
                if self.result["connections"] != 1:
                    self.result["error"] = "more than one connection reached the oracle"
                    continue
                try:
                    connection.settimeout(self.timeout)
                    data = b""
                    while len(data) < len(REQUESTS[1]):
                        chunk = connection.recv(len(REQUESTS[1]) - len(data))
                        if not chunk:
                            break
                        data += chunk
                    if data != REQUESTS[1]:
                        self.result["error"] = "request differs from app B's request"
                        continue
                    self.result["request_ok"] = True
                    connection.sendall(RESPONSES[1])
                    self.result["response_sent"] = True
                    # Any byte after the exact request is a duplicate or corrupt exchange.
                    connection.shutdown(socket.SHUT_WR)
                    connection.settimeout(2)
                    try:
                        if connection.recv(1):
                            self.result["error"] = "bytes after app B's request"
                    except socket.timeout:
                        pass  # no byte and no EOF within the deadline: nothing extra was sent
                except OSError as error:
                    self.result["error"] = f"exchange: {error}"

    def finish(self) -> dict:
        return dict(self.result, http_port=HTTP_PORT, name=NAME)


def namespace_ids():
    return tuple(os.readlink(f"/proc/self/ns/{kind}") for kind in ("net", "mnt"))


def _ready(resolver):
    query = (struct.pack("!HHHHHH", 1, 0x0100, 1, 0, 0, 0)
             + b"\x07example\x03com\0\0\x01\0\x01")
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as client:
        client.settimeout(0.2)
        for _ in range(10):
            if resolver.poll() is not None:
                raise RuntimeError("Isolated DNS resolver exited during startup")
            client.sendto(query, (ISOLATED_RESOLVER, 53))
            try:
                reply, sender = client.recvfrom(4096)
            except TimeoutError:
                continue
            if (sender == (ISOLATED_RESOLVER, 53) and reply[:2] == query[:2]
                    and dns_answers(reply, NAME) == (0, [FIXTURE_ADDRESS])):
                return
    raise RuntimeError("Isolated DNS resolver did not answer the readiness query")


def _isolate(directory, parent_namespaces, addresses, nameserver=ISOLATED_RESOLVER):
    """Configure the disposable loopback-only namespace before launching QEMU."""
    if (parent_namespaces is None or os.getpid() != 1
            or any(current == parent for current, parent in zip(namespace_ids(), parent_namespaces, strict=True))
            or [name for _, name in socket.if_nameindex()] != ["lo"]):
        raise RuntimeError("The isolated resolver requires private PID, network and mount namespaces")
    subprocess.run(["ip", "link", "set", "lo", "up"], timeout=5, check=True)
    for address in addresses:
        subprocess.run(["ip", "address", "add", address + "/32", "dev", "lo"], timeout=5, check=True)
    for family in ("-4", "-6"):
        if subprocess.check_output(["ip", family, "route", "show", "default"], timeout=5).strip():
            raise RuntimeError("The isolated resolver namespace has a default route")
    config = directory / "resolv.conf"
    config.write_text(f"nameserver {nameserver}\n", encoding="ascii")
    resolver_config = Path("/etc/resolv.conf").resolve(strict=True)
    subprocess.run(["mount", "--bind", str(config), str(resolver_config)], timeout=5, check=True)
    if resolver_config.read_bytes() != config.read_bytes():
        raise RuntimeError("The isolated resolver configuration was not mounted")


@contextmanager
def silent_resolver(directory, parent_namespaces):
    """Mode 8: dnsmasq answers NAME and forwards NEGATIVE to a silent endpoint."""
    _isolate(directory, parent_namespaces, (ISOLATED_RESOLVER, SILENT_UPSTREAM))
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as upstream, (directory / "dnsmasq.log").open("wb") as log:
        upstream.bind((SILENT_UPSTREAM, 53))
        upstream.setblocking(False)
        resolver = subprocess.Popen(
            ["dnsmasq", "--no-daemon", "--conf-file=/dev/null", "--no-hosts", "--no-resolv", "--bind-interfaces",
             f"--listen-address={ISOLATED_RESOLVER}", "--cache-size=0", f"--address=/{NAME}/{FIXTURE_ADDRESS}",
             f"--server=/{NEGATIVE}/{SILENT_UPSTREAM}", f"--pid-file={directory / 'dnsmasq.pid'}", "--log-queries"],
            stdout=log, stderr=subprocess.STDOUT,
        )
        try:
            _ready(resolver)
            yield upstream
            if resolver.poll() is not None:
                raise RuntimeError("The isolated resolver stopped before the guest completed")
        finally:
            resolver.terminate()
            try:
                resolver.wait(timeout=3)
            except subprocess.TimeoutExpired:
                resolver.kill()
                resolver.wait(timeout=3)


def _question_end(query: bytes) -> int:
    at = 12
    while query[at]:
        at += 1 + query[at]
    return at + 5


def reply(query: bytes, *, flags=0x8180, addresses=(), ttl=60) -> bytes:
    """A response to `query` (ID and question echoed) with A records for its name."""
    end = _question_end(query)
    head = query[:2] + struct.pack("!HHHHH", flags, 1, len(addresses), 0, 0)
    answers = b"".join(struct.pack("!HHHIH", 0xc00c, 1, 1, ttl, 4) + socket.inet_aton(a) for a in addresses)
    return head + query[12:end] + answers


def malformed(query: bytes) -> bytes:
    """Mode 9: ID matches, but the question name is a pointer to itself."""
    return query[:2] + struct.pack("!HHHHH", 0x8180, 1, 0, 0, 0) + b"\xc0\x0c\0\x01\0\x01"


class ScriptedResolver(threading.Thread):
    """Modes 9, 10, 12 and 16: the only resolver libslirp may reach in the namespace.

    NAME gets FIXTURE_ADDRESS. Mode 9: NEGATIVE gets one malformed reply, then
    one truncated reply (TC set, no records). Mode 10: the first LATE query is
    held; when the second arrives, the late reply to the first (STALE_ADDRESS)
    is sent, then after a pause the fresh answer (FRESH_ADDRESS). Mode 12:
    NEGATIVE gets NXDOMAIN; NAME is answered on each lease. Mode 16 (window-net
    resolve case): as mode 12, without a link cycle.
    """

    def __init__(self, mode: int, deadline: float):
        super().__init__(daemon=True)
        if mode not in (9, 10, 12, 16):
            raise ValueError("The scripted resolver serves modes 9, 10, 12 and 16 only")
        self.mode, self.deadline = mode, deadline
        self.socket = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        self.socket.bind((ISOLATED_RESOLVER, 53))
        self.socket.settimeout(0.2)
        self.queries, self.sent, self.error, self.held = [], [], None, None
        self.stop = threading.Event()

    def _send(self, kind, payload, peer):
        self.socket.sendto(payload, peer)
        self.sent.append(kind)

    def run(self):
        try:
            while not self.stop.is_set() and time.monotonic() < self.deadline:
                try:
                    query, peer = self.socket.recvfrom(4096)
                except TimeoutError:
                    continue
                name = _qname(query)
                self.queries.append(name)
                if len(self.queries) > 4:
                    raise ValueError("Unexpected extra DNS query")
                if name == NAME:
                    self._send("positive", reply(query, addresses=(FIXTURE_ADDRESS,)), peer)
                elif self.mode in (12, 16) and name == NEGATIVE:
                    self._send("negative", reply(query, flags=0x8183), peer)
                elif self.mode == 9 and name == NEGATIVE:
                    self._send("malformed", malformed(query), peer)
                    time.sleep(0.2)
                    self._send("truncated", reply(query, flags=0x8380), peer)
                elif self.mode == 10 and name == LATE and self.held is None:
                    self.held = (query, peer)
                elif self.mode == 10 and name == LATE:
                    self._send("stale", reply(self.held[0], addresses=(STALE_ADDRESS,)), self.held[1])
                    time.sleep(0.2)
                    self._send("fresh", reply(query, addresses=(FRESH_ADDRESS,)), peer)
                else:
                    raise ValueError(f"Unexpected DNS query {name!r}")
        except (OSError, ValueError, IndexError) as error:
            self.error = f"{type(error).__name__}: {error}"

    def finish(self) -> dict:
        self.stop.set()
        self.join(timeout=2)
        self.socket.close()
        return dict(mode=self.mode, queries=self.queries, sent=self.sent, error=self.error)


@contextmanager
def scripted_resolver(directory, parent_namespaces, mode, timeout):
    """No dnsmasq: libslirp forwards to the scripted resolver for the selected mode."""
    _isolate(directory, parent_namespaces, (ISOLATED_RESOLVER,))
    resolver = ScriptedResolver(mode, time.monotonic() + timeout)
    resolver.start()
    try:
        yield resolver
    finally:
        resolver.stop.set()


def _dns_query(name: str, ident: int) -> bytes:
    return (struct.pack("!HHHHHH", ident, 0x0100, 1, 0, 0, 0)
            + b"".join(bytes([len(label)]) + label.encode("ascii") for label in name.split(".")) + b"\0\0\x01\0\x01")


def _tcp_blocked(family, address, port, wait):
    """IPv4 counts as blocked only on the namespace's own `reject` (an immediate
    refusal); a timeout or other error is not local evidence. IPv6 is disabled in
    the namespace, so any error there is local."""
    with socket.socket(family, socket.SOCK_STREAM) as probe:
        probe.settimeout(wait)
        try:
            probe.connect((address, port))
        except OSError as error:
            return family == socket.AF_INET6 or isinstance(error, ConnectionRefusedError), type(error).__name__
        return False, "connected"


def _dns_answered(server, wait):
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as probe:
        probe.settimeout(wait)
        query = _dns_query(NAME, 0x4e02)
        try:
            probe.sendto(query, (server, 53))
            reply, sender = probe.recvfrom(4096)
        except OSError as error:
            return False, type(error).__name__
        answered = sender == (server, 53) and dns_answers(reply, NAME) is not None and reply[:2] == query[:2]
        return answered, "answered" if answered else "unrelated reply"


POSITIVE_DNS_ATTEMPTS = 3


def egress_probes(wait=2.0) -> dict:
    """Positive and negative egress results inside the default-deny namespace.

    The only positive probe is one DNS query to the agreed resolver: the HTTP
    destination receives nothing but the guest's single request.
    """
    results = []
    # A lost UDP datagram on the hosted runner is not a policy result: only a timeout
    # is retried, a bounded number of times; any other outcome is final at once.
    for attempt in range(1, POSITIVE_DNS_ATTEMPTS + 1):
        ok, detail = _dns_answered(INTERNET_PEER, wait)
        if ok or detail != "TimeoutError":
            break
    detail = f"{detail} (attempt {attempt} of {POSITIVE_DNS_ATTEMPTS})"
    results.append(dict(kind="positive", target=f"{INTERNET_PEER}:53/udp", ok=ok,
                        detail=detail if ok else detail + " (host forward blocked or resolver unreachable)"))
    for address, port in NEGATIVE_TCP:
        blocked, detail = _tcp_blocked(socket.AF_INET, address, port, wait)
        results.append(dict(kind="negative", target=f"{address}:{port}/tcp", ok=blocked, detail=detail))
    for server in NEGATIVE_DNS:
        # Only the namespace's own reject (EPERM on send) counts; any reply, even unparseable, fails.
        _, detail = _dns_answered(server, wait)
        results.append(dict(kind="negative", target=f"{server}:53/udp", ok=detail == "PermissionError",
                            detail=detail))
    for address, port in NEGATIVE_TCP6:
        blocked, detail = _tcp_blocked(socket.AF_INET6, address, port, wait)
        results.append(dict(kind="negative", target=f"[{address}]:{port}/tcp", ok=blocked, detail=detail))
    return dict(passed=all(r["ok"] for r in results), results=results)


class InternetSimulation(threading.Thread):
    """Mode 11 simulation in a private loopback-only namespace: 1.1.1.1 is a
    local alias serving DNS and one fixed HTTP answer. Not N02 evidence."""

    def __init__(self, deadline: float):
        super().__init__(daemon=True)
        self.deadline, self.error, self.queries, self.requests = deadline, None, [], []
        self.dns = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        self.dns.bind((INTERNET_PEER, 53))
        self.dns.settimeout(0.1)
        self.http = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        self.http.bind((INTERNET_PEER, INTERNET_PORT))
        self.http.listen(2)
        self.http.settimeout(0.1)
        self.stop = threading.Event()

    def run(self):
        try:
            while not self.stop.is_set() and time.monotonic() < self.deadline:
                try:
                    query, peer = self.dns.recvfrom(4096)
                    name = _qname(query)
                    self.queries.append(name)
                    if name == NAME:
                        self.dns.sendto(reply(query, addresses=(FIXTURE_ADDRESS,)), peer)
                    elif name == NEGATIVE:
                        self.dns.sendto(reply(query, flags=0x8183), peer)
                except TimeoutError:
                    pass  # No DNS query in this 0.1 s slice; poll the HTTP listener next.
                try:
                    connection, _ = self.http.accept()
                except TimeoutError:
                    continue
                with connection:
                    connection.settimeout(5)
                    request = b""
                    while not request.endswith(b"\r\n\r\n") and len(request) < 4096:
                        chunk = connection.recv(4096)
                        if not chunk:
                            break
                        request += chunk
                    self.requests.append(request == INTERNET_REQUEST)
                    connection.sendall(SIMULATED_RESPONSE)
        except (OSError, ValueError) as error:
            self.error = f"{type(error).__name__}: {error}"

    def finish(self) -> dict:
        self.stop.set()
        self.join(timeout=2)
        self.dns.close()
        self.http.close()
        return dict(simulation=True, queries=self.queries, requests=self.requests, error=self.error)


@contextmanager
def internet_simulation(directory, parent_namespaces, timeout):
    _isolate(directory, parent_namespaces, (INTERNET_PEER,), nameserver=INTERNET_PEER)
    simulation = InternetSimulation(time.monotonic() + timeout)
    simulation.start()
    try:
        yield simulation
    finally:
        simulation.stop.set()


def upstream_queries(upstream):
    """At most two observations suffice to distinguish the exact one-query case."""
    names = []
    for _ in range(2):
        try:
            payload, _, flags, _ = upstream.recvmsg(4096)
        except BlockingIOError:
            break
        names.append(None if flags & socket.MSG_TRUNC else _qname(payload))
    return names


def dns_answers(payload: bytes, question: str):
    """(rcode, A addresses) of a well-formed DNS response to `question`, else None.

    Mirrors net-protocol dns::resolve_path: only class-IN answer records owned
    by the current name count, CNAMEs are followed (at most 8 hops) and
    duplicate addresses are dropped, so the result matches the guest's view.
    """
    def name(at, depth=0):
        out = []
        while True:
            if at >= len(payload) or depth > 16:
                raise ValueError("truncated DNS name")
            length = payload[at]
            if length & 0xc0 == 0xc0:
                pointer = struct.unpack("!H", payload[at:at + 2])[0] & 0x3fff
                return out + name(pointer, depth + 1)[0], at + 2
            if length == 0:
                return out, at + 1
            out.append(payload[at + 1:at + 1 + length].decode("ascii", "replace").lower())
            at += 1 + length
    try:
        flags, qd, an = struct.unpack("!2xHHH", payload[:8])
        if not flags & 0x8000 or qd != 1:
            return None
        labels, at = name(12)
        at += 4
        if ".".join(labels) != question or payload[at - 4:at] != b"\0\x01\0\x01":
            return None
        records = []
        for _ in range(an):
            owner, at = name(at)
            rtype, rclass, _, length = struct.unpack("!HHIH", payload[at:at + 10])
            at += 10
            if at + length > len(payload):
                return None
            if rclass == 1 and rtype == 1 and length == 4:
                records.append((".".join(owner), "A", socket.inet_ntoa(payload[at:at + 4])))
            elif rclass == 1 and rtype == 5:
                records.append((".".join(owner), "CNAME", ".".join(name(at)[0])))
            at += length
        current, seen = question, set()
        for _ in range(9):
            if current in seen:
                return None
            seen.add(current)
            addresses = list(dict.fromkeys(v for o, t, v in records if o == current and t == "A"))
            aliases = {v for o, t, v in records if o == current and t == "CNAME"}
            if not aliases:
                return flags & 0xf, addresses
            if addresses or len(aliases) != 1:
                return None
            current = aliases.pop()
        return None
    except (ValueError, struct.error):
        return None


def _qname(payload: bytes):
    """Lower-case question name of an uncompressed one-question class-IN A query, else None."""
    labels, at = [], 12
    while at < len(payload) and payload[at] and payload[at] < 64:
        labels.append(payload[at + 1:at + 1 + payload[at]].decode("ascii", "replace").lower())
        at += 1 + payload[at]
    if (at + 5 > len(payload) or payload[at] or payload[2] & 0x80 or struct.unpack("!H", payload[4:6])[0] != 1
            or payload[at + 1:at + 5] != b"\0\x01\0\x01"):
        return None
    return ".".join(labels)


def _options(payload: bytes) -> dict:
    options, i = {}, 240
    while i + 1 < len(payload) and payload[i] != 255:
        if payload[i] == 0:
            i += 1
            continue
        options[payload[i]] = payload[i + 2:i + 2 + payload[i + 1]]
        i += 2 + payload[i + 1]
    return options


def _reassemble(isn, segments) -> tuple[bytes, bool]:
    """Payload by sequence from `isn` over every captured (seq, bytes) range, so a
    shorter retransmission cannot hide bytes. True on a hole or on an overlap
    whose bytes differ (a conflicting retransmission)."""
    data = bytearray()
    for seq, payload in sorted(segments, key=lambda item: ((item[0] - isn) & 0xffffffff, len(item[1]))):
        at = (seq - isn) & 0xffffffff
        if at > len(data) or data[at:at + len(payload)] != payload[:len(data) - at]:
            return bytes(data), True
        data[at:at + len(payload)] = payload
    return bytes(data), False


def _internet_stream(syns, isn, segments, request_isn=None, request_segments=(), other=0) -> dict:
    """The guest's exchange with 1.1.1.1:80, both directions bound to the first
    guest connection. `syns` holds each distinct guest (port, ISN) SYN, so a
    retransmitted SYN is one connection; `other` counts any other guest frame to
    1.1.1.1. Reports the connection count, whether the request equals the one
    authorized request, the response byte count and its status code."""
    request, request_gaps = _reassemble(request_isn, request_segments) if request_isn is not None else (b"", False)
    data, gaps = _reassemble(isn, segments) if isn is not None else (b"", False)
    line = data[:13]
    status = (int(line[9:12]) if len(line) == 13 and line.startswith(b"HTTP/1.") and line[8:9] == b" "
              and line[12:13] == b" " and line[9:12].isdigit() else None)
    return dict(connections=len(syns), other=other, request_ok=request == INTERNET_REQUEST,
                bytes=len(data), status=status, gaps=gaps or request_gaps)


def bind_capture(report: dict, capture: Path) -> None:
    """N1: a retained capture (run directory or CI artifact) must be the one the
    report hashed (`pcap_sha256`) and summarized (`wire`)."""
    if (hashlib.sha256(capture.read_bytes()).hexdigest() != report.get("pcap_sha256")
            or parse_pcap(capture) != report.get("wire")):
        raise ValueError("Retained pcap differs from the report's pcap_sha256 or wire summary")


def parse_pcap(path: Path) -> dict:
    """Bounded summary of the filter-dump capture of the libslirp netdev."""
    with path.open("rb") as capture:
        data = capture.read(MAX_PCAP_BYTES + 1)
    if len(data) > MAX_PCAP_BYTES or len(data) < 24 or data[:4] != b"\xd4\xc3\xb2\xa1":
        raise ValueError("Missing, oversized or non-little-endian pcap")
    if struct.unpack("<I", data[20:24])[0] != 1:
        raise ValueError("pcap link type is not Ethernet")
    at, frames, guest, slirp, other = 24, 0, 0, 0, 0
    acks, dns, http_syns, foreign = [], [], 0, []
    queries, query_names, reply_packets, other_ip, replies = {}, [], 0, 0, []
    internet_syns, internet_segments, internet_isn = set(), [], None
    internet_port, request_isn, request_segments, internet_other = None, None, [], 0
    order = {}
    network = ipaddress.ip_network(NET)
    while at < len(data):
        if at + 16 > len(data):
            raise ValueError("Truncated pcap record header")
        caplen, wirelen = struct.unpack("<II", data[at + 8:at + 16])
        frame = data[at + 16:at + 16 + caplen]
        at += 16 + caplen
        frames += 1
        if frames > MAX_FRAMES or caplen != wirelen or len(frame) != caplen or caplen < 14:
            raise ValueError("Truncated, sliced or excess pcap frame")
        destination, source, ethertype = frame[:6], frame[6:12], struct.unpack("!H", frame[12:14])[0]
        if source == GUEST_MAC:
            guest += 1
        elif destination in (GUEST_MAC, b"\xff" * 6):
            slirp += 1
        else:
            other += 1
        if ethertype == 0x0806:
            continue
        # Only ARP and unfragmented IPv4 with a sane header are expected; count anything else.
        if (ethertype != 0x0800 or len(frame) < 34 or frame[14] >> 4 != 4 or (frame[14] & 0xf) < 5
                or len(frame) < 14 + (frame[14] & 0xf) * 4 or struct.unpack("!H", frame[20:22])[0] & 0x3fff):
            other_ip += 1
            continue
        ihl = (frame[14] & 0xf) * 4
        protocol, src, dst = frame[23], socket.inet_ntoa(frame[26:30]), socket.inet_ntoa(frame[30:34])
        # Trim to the IP total length: short frames carry Ethernet padding.
        body = frame[14 + ihl:14 + max(ihl, struct.unpack("!H", frame[16:18])[0])]
        if source == GUEST_MAC and src != "0.0.0.0" and (ipaddress.ip_address(src) not in network
                                                        or ipaddress.ip_address(dst) not in network
                                                        and dst != "255.255.255.255"):
            foreign.append(f"{src}->{dst}")
        if protocol == 6 and len(body) >= 14 and source == GUEST_MAC and dst == HOST:
            if body[13] & 0x12 == 0x02 and struct.unpack("!H", body[2:4])[0] == HTTP_PORT:
                http_syns += 1
        if source == GUEST_MAC and dst == INTERNET_PEER:
            if protocol != 6 or len(body) < 20 or struct.unpack("!H", body[2:4])[0] != INTERNET_PORT:
                internet_other += 1
            else:
                guest_port, seq = struct.unpack("!H", body[:2])[0], struct.unpack("!I", body[4:8])[0]
                if body[13] & 0x12 == 0x02:
                    internet_syns.add((guest_port, seq))
                    if internet_port is None:
                        internet_port, request_isn = guest_port, (seq + 1) & 0xffffffff
                elif guest_port != internet_port:
                    internet_other += 1  # Not the first connection, or sent before its SYN.
                elif len(body) > (body[12] >> 4) * 4:
                    request_segments.append((seq, body[(body[12] >> 4) * 4:]))
        if (protocol == 6 and len(body) >= 20 and destination == GUEST_MAC and src == INTERNET_PEER
                and struct.unpack("!HH", body[:4]) == (INTERNET_PORT, internet_port)):
            seq, offset = struct.unpack("!I", body[4:8])[0], (body[12] >> 4) * 4
            if body[13] & 0x12 == 0x12:
                internet_isn = (seq + 1) & 0xffffffff
            elif len(body) > offset:
                internet_segments.append((seq, body[offset:]))
        if protocol != 17 or len(body) < 8:
            continue
        sport, dport = struct.unpack("!HH", body[:4])
        payload = body[8:]
        if (sport, dport) == (67, 68) and len(payload) >= 240 and payload[236:240] == b"\x63\x82\x53\x63":
            options = _options(payload)
            if options.get(53) == b"\x05":
                four = lambda code: socket.inet_ntoa(options[code][:4]) if len(options.get(code, b"")) >= 4 else None
                acks.append(dict(address=socket.inet_ntoa(payload[16:20]), router=four(3), dns=four(6),
                                 mask=four(1), lease_s=struct.unpack("!I", options[51])[0]
                                 if len(options.get(51, b"")) == 4 else None))
        elif dport == 53 and dst == DNS and source == GUEST_MAC and len(payload) >= 2:
            question = _qname(payload)
            queries[(payload[:2], sport)] = question
            order.setdefault((payload[:2], sport), len(query_names))
            query_names.append(question)
        elif sport == 53 and src == DNS and destination == GUEST_MAC:
            reply_packets += 1
            # Bind each answer to a guest query seen earlier: same ID, port and name.
            question = queries.get((payload[:2], dport))
            answer = dns_answers(payload, question) if question in (NAME, NEGATIVE, LATE) else None
            if answer is not None and question in (NAME, NEGATIVE):
                dns.append(dict(name=question, rcode=answer[0], addresses=answer[1]))
            # Every reply in wire order, bound to the index of the guest query it answers.
            flags = struct.unpack("!H", payload[2:4])[0] if len(payload) >= 4 else 0
            replies.append(dict(query=order.get((payload[:2], dport)), name=question, parsed=answer is not None,
                                truncated=bool(flags & 0x0200), rcode=answer[0] if answer else None,
                                addresses=answer[1] if answer else None))
    return dict(frames=frames, guest_frames=guest, slirp_frames=slirp, other_frames=other,
                dhcp_acks=acks, dns_responses=dns, dns_queries=query_names, dns_reply_packets=reply_packets, dns_replies=replies,
                internet=_internet_stream(internet_syns, internet_isn, internet_segments,
                                          request_isn, request_segments, internet_other),
                http_syns=http_syns, foreign=foreign,
                other_ip=other_ip)


if __name__ == "__main__":
    import sys
    if len(sys.argv) != 3:
        raise SystemExit("usage: network_slirp_oracle.py <report.json> <slirp.pcap>")
    bind_capture(json.loads(Path(sys.argv[1]).read_text()), Path(sys.argv[2]))
    print("pcap bound to report: pcap_sha256 and wire summary match")
