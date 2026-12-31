#!/usr/bin/env python3
"""Host adversarial checks of N01 peer/harness; no native success claim."""
from __future__ import annotations
import hashlib
import json
import os
import re
from pathlib import Path
import socket
import struct
import subprocess
import sys
import shutil
import tempfile
import unittest
from unittest import mock
from network_service_peer import (ACK, FIN, PSH, RST, SYN, CLIENT_IP, CLIENT_MAC, PROBES, PROBE_ISN,
                                  PEER_IP, PEER_MAC, REQUESTS, RESPONSES, RESET_PROBE, UDP_PAYLOADS, scattered,
                                  FrameDecoder, Machine, DiscardMachine, Peer, ProtocolError, checksum,
                                  framed, validate_transcript, SWEEP_PEERS, SWEEP_PORTS, UDP_PROBE_PORTS,
                                  MAX_SWEEP_FRAMES, SUBGRANT_REQUEST)
from run_network_service import (BOOT, HELPER_FENCE, HELPER_ROLES, OFFSETS, REVOKE_ROLES, ROLES, ROOT, evaluate, execute_native,
                                 leak_sequence, native_limits, record_streams, sequence)


def client_ip(payload, protocol=6):
    header = struct.pack("!BBHHHBBH4s4s", 0x45, 0, 20 + len(payload), 1, 0x4000, 64, protocol, 0, CLIENT_IP, PEER_IP)
    header = header[:10] + struct.pack("!H", checksum(header)) + header[12:]
    return (PEER_MAC + CLIENT_MAC + b"\x08\x00" + header + payload).ljust(60, b"\0")


def source_of(slot, turn):
    """A local port as the service may choose it: of the slot, and not the next one up."""
    return 40000 + slot + 2 * (turn * 5003 % 12_768)


def client_tcp(port, source, seq, ack=0, flags=SYN, payload=b""):
    segment = struct.pack("!HHIIBBHHH", source, port, seq, ack, 5 << 4, flags, 4096, 0, 0) + payload
    value = checksum(CLIENT_IP + PEER_IP + struct.pack("!BBH", 0, 6, len(segment)) + segment)
    return client_ip(segment[:16] + struct.pack("!H", value) + segment[18:])


def client_udp(slot):
    payload = UDP_PAYLOADS[slot]
    udp = struct.pack("!HHHH", 45000 + slot, 9000 + slot, 8 + len(payload), 0) + payload
    value = checksum(CLIENT_IP + PEER_IP + struct.pack("!BBH", 0, 17, len(udp)) + udp) or 0xffff
    return client_ip(udp[:6] + struct.pack("!H", value) + udp[8:], 17)


def transcript(case="normal"):
    """Construct legal synthetic client packets only for host parser checks."""
    machine, actions, now = Machine(case), [], 0.0
    def feed(packet):
        nonlocal now
        now += 0.001
        output = machine.handle(packet, now)
        actions.append(dict(kind="input", at=now, input=packet.hex(), output=[p.hex() for p in output]))
        return output
    def finish(port):
        nonlocal now
        c = machine.connections[port]
        slot, case = (0, port - 8080) if port < 8090 else (1, port - 8090)
        if case in (1, 4):
            return
        if case == 3:
            feed(client_tcp(port, c.source, c.isn))
        feed(client_tcp(port, c.source, c.client_next, c.server_start, ACK))
        feed(client_tcp(port, c.source, c.client_next, c.server_start, ACK | PSH, REQUESTS[slot]))
        if case == 2:
            return
        if case == 0:
            # Explicit ACK of the unadvanced sequence is legal. Accepting
            # the checksum-broken payload would be caught by Machine.handle.
            feed(client_tcp(port, c.source, c.client_next, c.server_start, ACK))
            now += 0.251
            output = machine.poll(now)
            actions.append(dict(kind="poll", at=now, output=[p.hex() for p in output]))
        feed(client_tcp(port, c.source, c.client_next, c.data_end, ACK))
        feed(client_tcp(port, c.source, c.client_next, c.data_end + 1, ACK))
        feed(client_tcp(port, c.source, c.client_next, c.data_end + 1, FIN | ACK))
    if case == "subgrant":
        # The helper holds 8082 first; app A opens 8080 only after it. The
        # revocation cascade aborts both (app A also with the bare RST race).
        for port, source, isn, request in ((8082, 40001, 300, SUBGRANT_REQUEST), (8080, 40000, 100, REQUESTS[0])):
            feed(client_tcp(port, source, isn))
            c = machine.connections[port]
            feed(client_tcp(port, source, c.client_next, c.server_start, ACK))
            feed(client_tcp(port, source, c.client_next, c.server_start, ACK | PSH, request))
        for port, source in ((8080, 40000), (8082, 40001)):
            c = machine.connections[port]
            feed(client_tcp(port, source, c.client_next, c.server_start, RST | ACK))
        c = machine.connections[8080]
        feed(client_tcp(8080, 40000, c.client_next, 0, RST))
        result = machine.summary()
        result.update(actions=actions, wire_frames_sent=result["counts"]["server_frames"],
                      connected=True, error=None, rejected_frame=None, passed=True)
        return result
    if case in ("normal", "helper"):
        # Two owners open before either HTTP transaction completes.
        feed(client_tcp(8080, 40000, 100))
        feed(client_tcp(8090, 40001, 200))
        finish(8080)
        finish(8090)
        for offset in range(1, 5):
            for slot, base in enumerate((8080, 8090)):
                port, source = base + offset, source_of(slot, offset)
                feed(client_tcp(port, source, 1000 + source))
                finish(port)
        feed(client_udp(0))
    else:
        if case == "revoke":
            # A's live request is held; the guest answers both probes with
            # RST, then the revocation aborts A (plus the bare RST race).
            feed(client_tcp(8080, 40000, 100))
            for guest, peer in ((g, PROBES[g]) for g in (22, 443)):
                feed(client_tcp(peer, guest, 0, PROBE_ISN + guest + 1, RST | ACK))
            c = machine.connections[8080]
            feed(client_tcp(8080, 40000, c.client_next, c.server_start, ACK))
            feed(client_tcp(8080, 40000, c.client_next, c.server_start, ACK | PSH, REQUESTS[0]))
            feed(client_tcp(8080, 40000, c.client_next, c.server_start, RST | ACK))
            feed(client_tcp(50002, 40000, 0, PROBE_ISN + 40000 + 1, RST | ACK))
            feed(client_tcp(8080, 40000, c.client_next, 0, RST))
            feed(client_tcp(8090, 40001, 200))
        else:
            # A abandons a SYN-SENT connection. B continues after that event.
            feed(client_tcp(8084, 40000, 100))
            feed(client_tcp(8090, 40001, 200))
            feed(client_tcp(8084, 40000, 101, flags=RST | ACK))
        finish(8090)
        for offset in range(1, 5):
            port, source = 8090 + offset, source_of(1, offset)
            feed(client_tcp(port, source, 1000 + source))
            finish(port)
    feed(client_udp(1))
    result = machine.summary()
    result.update(actions=actions, wire_frames_sent=result["counts"]["server_frames"],
                  connected=True, error=None, rejected_frame=None, passed=True)
    return result


_CAPTURES = tempfile.TemporaryDirectory(prefix="nieuw-os-sweep-host-")


def guest_arp_reply():
    return (PEER_MAC + CLIENT_MAC + b"\x08\x06" + struct.pack("!HHBBH", 1, 0x800, 6, 4, 2)
            + CLIENT_MAC + CLIENT_IP + PEER_MAC + PEER_IP).ljust(60, b"\0")


def sweep_transcript(stop=None, primes=2, replies=2):
    """Stream a legal synthetic port-sweep run: ARP prime, pre sweep, app
    traffic, revocation, post sweep. `stop` ends early at a named point;
    `primes` ARP requests are sent before `replies` guest answers arrive."""
    machine, now = Machine("port-sweep"), 0.0
    capture = tempfile.NamedTemporaryFile(dir=_CAPTURES.name, delete=False)
    digest, count, size = hashlib.sha256(), 0, 0
    def record(action):
        nonlocal count, size
        raw = (json.dumps(action, separators=(",", ":")) + "\n").encode()
        capture.write(raw)
        digest.update(raw)
        count, size = count + 1, size + len(raw)
    def feed(packet):
        nonlocal now
        now += 0.001
        output = machine.handle(packet, now)
        record(dict(kind="input", at=now, input=packet.hex(), output=[p.hex() for p in output]))
        return output
    def poll(step):
        nonlocal now
        now += step
        output = machine.poll(now)
        if output:
            record(dict(kind="poll", at=now, output=[p.hex() for p in output]))
        return output
    def sweep():
        while machine.probes:
            guest, isn = next(iter(machine.probes.items()))
            feed(client_tcp(SWEEP_PEERS[int(machine.sweep_phase == "post")], guest, 0, isn + 1, RST | ACK))
        # Bounded: a regression that sends fewer UDP probes fails fast, not hangs.
        for _ in range(len(UDP_PROBE_PORTS)):
            if machine.sweep_phase not in ("pre", "post"):
                break
            poll(0.02)
        if machine.sweep_phase in ("pre", "post"):
            raise AssertionError("sweep phase did not finish within the UDP probe bound")
    def finish(port):
        c = machine.connections[port]
        if port - 8090 in (1, 4):
            return
        if port == 8093:
            feed(client_tcp(port, c.source, c.isn))
        feed(client_tcp(port, c.source, c.client_next, c.server_start, ACK))
        feed(client_tcp(port, c.source, c.client_next, c.server_start, ACK | PSH, REQUESTS[1]))
        if port == 8092:
            return
        if port == 8090:
            feed(client_tcp(port, c.source, c.client_next, c.server_start, ACK))
            poll(0.251)
        feed(client_tcp(port, c.source, c.client_next, c.data_end, ACK))
        feed(client_tcp(port, c.source, c.client_next, c.data_end + 1, ACK))
        feed(client_tcp(port, c.source, c.client_next, c.data_end + 1, FIN | ACK))
    poll(0.0)
    for _ in range(primes - 1):
        poll(0.6)  # The booting guest missed the earlier request.
    for _ in range(replies):
        feed(guest_arp_reply())  # Later answers belong to repeated requests.
    if stop != "pre":
        sweep()
    if stop not in ("pre", "pre-done"):
        feed(client_tcp(8080, 40000, 100))
        c = machine.connections[8080]
        feed(client_tcp(8080, 40000, c.client_next, c.server_start, ACK))
        feed(client_tcp(8080, 40000, c.client_next, c.server_start, ACK | PSH, REQUESTS[0]))
        feed(client_tcp(8080, 40000, c.client_next, c.server_start, RST | ACK))
        feed(client_tcp(8080, 40000, c.client_next, 0, RST))
        feed(client_tcp(8090, 40001, 200))
        finish(8090)
        for offset in range(1, 5):
            port, source = 8090 + offset, source_of(1, offset)
            feed(client_tcp(port, source, 1000 + source))
            finish(port)
        feed(client_udp(1))
        if stop != "armed":
            poll(2.0)
            sweep()
    capture.close()
    result = machine.summary()
    result.update(actions=[], wire_frames_sent=result["counts"]["server_frames"], connected=True,
                  error=None, rejected_frame=None, passed=True, raw_path=capture.name,
                  capture=dict(actions=count, bytes=size, sha256=digest.hexdigest()))
    return machine, result


def reset_transcript(published=True):
    """Synthetic parser fixture; no native reset or DMA evidence."""
    machine, actions = Machine("device-reset"), []
    def feed(packet):
        now = (len(actions) + 1) * 0.001
        output = machine.handle(packet, now)
        actions.append(dict(kind="input", at=now, input=packet.hex(), output=[p.hex() for p in output]))
    arp = (b"\xff" * 6 + CLIENT_MAC + b"\x08\x06" + struct.pack("!HHBBH", 1, 0x800, 6, 4, 1)
           + CLIENT_MAC + CLIENT_IP + b"\0" * 6 + PEER_IP).ljust(60, b"\0")
    feed(arp)
    feed(client_tcp(8080, 40000, 100))
    c = machine.connections[8080]
    feed(client_tcp(8080, 40000, c.client_next, c.server_start, ACK))
    feed(client_tcp(8080, 40000, c.client_next, c.server_start, ACK | PSH, REQUESTS[0]))
    if published:
        feed(client_tcp(8080, 40000, c.client_next, c.server_start, ACK | PSH, RESET_PROBE))
    result = machine.summary()
    result.update(actions=actions, wire_frames_sent=machine.counts["server_frames"])
    return result


def native_serial(case="normal"):
    service = dict.fromkeys(OFFSETS, 0)
    service.update({400: 1, 408: 10, 416: 66, 424: 65, 432: 100, 440: 22,
                    448: 2, 456: 2, 464: 10, 472: 3 * sum(map(len, REQUESTS)),
                    480: 2 * sum(map(len, RESPONSES)), 488: 4, 496: 3, 512: 8, 520: 2, 528: 1})
    app = dict.fromkeys(OFFSETS, 0)
    app.update({400: 1, 408: 2, 416: 1, 424: 1, 432: 9, 440: 1, 448: 3,
                456: len(RESPONSES[0]), 464: 2, 472: 4, 480: 1, 488: 1,
                496: 1, 504: 1, 512: 1, 520: 2, 528: 1})
    if case == "client-exit":
        service.update({440: 13, 448: 1, 456: 1, 464: 6, 472: 3 * len(REQUESTS[1]),
                        480: 2 * len(RESPONSES[1]), 488: 2, 512: 4, 520: 1, 536: 1})
    if case == "helper":
        service[440] = 28
    if case == "baseline":
        service[536] = 1  # FR-R02 5a: the kernel closed app A's slot handles
    if case == "revoke":
        service.update({440: 19, 448: 1, 456: 1, 464: 6, 472: 3 * len(REQUESTS[1]) + len(REQUESTS[0]),
                        480: 2 * len(RESPONSES[1]), 488: 3, 512: 4, 520: 1, 544: 1, 552: 10})
    network = {"NET_TX_SUBMITTED": 66, "NET_TX_COMPLETED": 66, "NET_RX_COMPLETED": 65,
               "NET_RX_DELIVERED": 65, "NET_DENIED": 3 if case in ("revoke", "helper") else 2, "NET_TX_TIMEOUTS": 0,
               "NET_RESETS": 1, "NET_RESET_ACKS": 1}
    if case == "exhaustion":
        service = dict.fromkeys(OFFSETS, 0)
        service.update({400: 1, 408: 30_000, 416: 3, 432: 25_545, 440: 4,
                        464: 12_770, 488: 12_770, 496: 3, 528: 1})
        app = dict.fromkeys(OFFSETS, 0)
        app.update({400: 1, 408: 1, 416: 1, 424: 1, 440: 1,
                    464: 1, 480: 1, 504: 12, 528: 1, 544: 1, 552: 11})
        network.update({"NET_TX_SUBMITTED": 3, "NET_TX_COMPLETED": 3,
                        "NET_RX_COMPLETED": 0, "NET_RX_DELIVERED": 0})
    if case == "device-reset":
        service = dict.fromkeys(OFFSETS, 0)
        service.update({240: 12, 400: 1, 408: 10, 416: 4, 424: 3, 432: 20, 440: 4,
                        464: 1, 472: len(REQUESTS[0]) + len(RESET_PROBE), 504: 12, 536: 52,
                        544: 12, 552: 5})
        app = dict.fromkeys(OFFSETS, 0)
        app.update({400: 1, 424: 1, 440: 1, 480: 1, 504: 53, 528: 1, 536: 9})
        network.update({"NET_TX_SUBMITTED": 5, "NET_TX_COMPLETED": 4, "NET_RX_COMPLETED": 3,
                        "NET_RX_DELIVERED": 3, "NET_FAULT_TICK": 50, "NET_FAULT_TICKET": 5,
                        "NET_FAULT_TX": 5, "NET_FAULT_RX": 3, "NET_FAULT_STATUS_BEFORE": 15,
                        "NET_FAULT_STATUS_AFTER": 0, "NET_FAULT_BME_BEFORE": 1, "NET_FAULT_BME_AFTER": 1,
                        "NET_TERMINAL_READS": 1, "NET_TERMINAL_ERROR": 12, "NET_DENIED": 3,
                        "NET_FAULT_RX_ERRORS": 0, "NET_FAULT_RX_ERROR_CODE": 0})
    # FR-R02 slice 2: BASE right after the manifest (stored slice-2 serial).
    lines = [*BOOT, "NETSVC:MANIFEST:PASS", "NETSVC:BASELINE:HANDLES:00000000000000000006",
             "NETSVC:BASELINE:SOCKETS:00000000000000000000"]
    if case == "revoke":
        lines.append("NETSVC:REVOKE_TICKS:00000000000000000008")
    if case == "exhaustion":
        lines.append("NETSVC:EXHAUSTION_RELEASE_TICKS:00000000000000000010")
    if case == "helper":
        lines.extend(f"NETSVC:HELPER_FENCE:{offset:020d}:{6 if offset == 440 else 0:020d}" for offset in HELPER_FENCE)
        lines.append("NETSVC:HELPER_RELEASE_TICKS:00000000000000000010")
    roles = HELPER_ROLES if case == "helper" else REVOKE_ROLES if case == "revoke" else ROLES
    # Real exit order: each client's snapshot, exit tick and AFTER pair while the
    # service lives, then the service; device reset: the service exits first.
    app_a_exit = 60 if case == "device-reset" else 30
    exits = {"HELPER": 20, "APP_A": app_a_exit, "APP_B": 500}
    order = [r for r in roles if r not in ("SERVICE", "APP_A", "APP_B")] + ["APP_A", "APP_B"]
    order = ["SERVICE", *order] if case == "device-reset" else [*order, "SERVICE"]
    for role in order:
        values = service if role == "SERVICE" else app
        if role == "APP_A" and case == "exhaustion":
            values = dict(app)
            values.update({408: 12_769, 416: 0, 464: 12_769, 504: 0, 544: 1, 552: 9})
        if role == "APP_A" and case == "device-reset":
            values = dict(app)
            values.update({448: 2, 544: 1, 552: 49})
        if role == "APP_A" and case == "client-exit":
            values = dict.fromkeys(OFFSETS, 0)
            values.update({400: 1, 424: 1, 440: 1, 480: 1, 528: 1, 536: 1})
        if role == "APP_A" and case == "revoke":
            values = dict.fromkeys(OFFSETS, 0)
            values.update({400: 1, 424: 2, 432: 5, 440: 1, 448: 1, 480: 1, 504: 3, 528: 1, 544: 2, 552: 12})
        if role == "HELPER":
            values = dict.fromkeys(OFFSETS, 0)
            values.update({400: 1, 408: 6, 480: 1, 528: 1, 544: 6, 552: 9})
        if role == "POLICY":
            values = dict.fromkeys(OFFSETS, 0)
            values.update({400: 1, 528: 1, 544: 1, 552: 9})
        lines.extend(f"NETSVC:{role}:{offset}:{values[offset]:020d}" for offset in OFFSETS)
        if role in exits:
            lines.append(f"NETSVC:{role}_EXIT_TICKS:{exits[role]:020d}")
        if role != "SERVICE" and case != "device-reset":
            handles = 2 if case == "baseline" and role == "APP_B" else 6  # observed 1-2: teardown overlap
            lines.extend([f"NETSVC:AFTER:HANDLES:{handles:020d}", "NETSVC:AFTER:SOCKETS:00000000000000000000"])
        if role == "APP_A" and case == "baseline":
            lines.append("NETSVC:BASELINE:PASS")
    lines.extend(f"SYSTEM:{name}:{value:020d}" for name, value in network.items())
    lines.extend(["NETSVC:ENTROPY_BYTES:00000000000000000032", "NETSVC:CLEANUP:PASS", "NETSVC:PASS", "M1:PASS"])
    return "\n".join(lines) + "\n"


def subgrant_serial():
    """N04 item 4 serial shape, values from the first native run (9 December 2026)."""
    def block(role, values, extra=None):
        snapshot = dict.fromkeys(OFFSETS, 0)
        snapshot.update(values)
        lines = [] if extra is None else [f"NETSVC:{role}:{extra[0]}:{extra[1]:020d}"]
        return lines + [f"NETSVC:{role}:{offset}:{snapshot[offset]:020d}" for offset in OFFSETS]
    after = lambda handles, sockets: [f"NETSVC:AFTER:HANDLES:{handles:020d}", f"NETSVC:AFTER:SOCKETS:{sockets:020d}"]
    lines = [*BOOT, "NETSVC:MANIFEST:PASS", "NETSVC:BASELINE:HANDLES:00000000000000000007",
             "NETSVC:BASELINE:SOCKETS:00000000000000000000", "NETSVC:SUBGRANT_TICKS:00000000000000000005",
             "NETSVC:SUBGRANT_RELEASE_TICKS:00000000000000000059", "NETSVC:REVOKE_TICKS:00000000000000000111",
             *block("POLICY", {400: 1, 528: 1, 544: 1, 552: 111}, (560, 5)), *after(7, 2),
             *block("HELPER", {400: 1, 424: 1, 432: 7, 440: 1, 480: 1, 528: 1, 544: 2, 552: 112}, (560, 6)),
             "NETSVC:HELPER_EXIT_TICKS:00000000000000000116", *after(7, 0),
             *block("APP_A", {400: 1, 424: 2, 432: 5, 440: 1, 448: 1, 480: 1, 504: 1, 528: 1, 544: 2, 552: 112}),
             "NETSVC:APP_A_EXIT_TICKS:00000000000000000117", *after(5, 0),
             *block("SERVICE", {400: 1, 408: 769, 416: 9, 424: 5, 432: 174, 440: 20, 464: 2, 472: 85, 488: 2,
                                496: 3, 528: 1, 544: 3, 552: 111}, (624, 5))]
    lines.extend(f"SYSTEM:{name}:{value:020d}" for name, value in (
        ("NET_TX_SUBMITTED", 9), ("NET_TX_COMPLETED", 9), ("NET_RX_COMPLETED", 5), ("NET_RX_DELIVERED", 5),
        ("NET_DENIED", 3), ("NET_TX_TIMEOUTS", 0), ("NET_RESETS", 1), ("NET_RESET_ACKS", 1)))
    lines.extend(["NETSVC:ENTROPY_BYTES:00000000000000000032", "NETSVC:CLEANUP:PASS", "NETSVC:PASS", "M1:PASS"])
    return "\n".join(lines) + "\n"


class PeerChecks(unittest.TestCase):
    def test_subgrant_serial_requires_ordered_signals_and_attenuated_helper(self):
        serial = subgrant_serial()
        observed = sequence(serial, "subgrant")
        self.assertEqual(observed["subgrant_ticks"], {"SUBGRANT": 5, "SUBGRANT_RELEASE": 59})
        self.assertEqual(observed["subgrant_extra"], {"POLICY": 5, "HELPER": 6, "SERVICE": 5})
        with self.assertRaises(ValueError):
            sequence(serial, "revoke")
        tick = lambda name, value: f"NETSVC:{name}_TICKS:{value:020d}"
        mutations = {
            "release-before-subgrant": (tick("SUBGRANT", 5) + "\n" + tick("SUBGRANT_RELEASE", 59),
                                        tick("SUBGRANT_RELEASE", 59) + "\n" + tick("SUBGRANT", 5)),
            "revoke-before-release": (tick("SUBGRANT_RELEASE", 59) + "\n" + tick("REVOKE", 111),
                                      tick("REVOKE", 111) + "\n" + tick("SUBGRANT_RELEASE", 59)),
            "helper-opened-after-release": ("NETSVC:HELPER:560:00000000000000000006",
                                            "NETSVC:HELPER:560:00000000000000000060"),
            "helper-missing-extra": ("NETSVC:HELPER:560:00000000000000000006\n", ""),
            "helper-extra-udp": ("NETSVC:HELPER:456:00000000000000000000", "NETSVC:HELPER:456:00000000000000000001"),
            "helper-closed-before-revoke": ("NETSVC:HELPER:552:00000000000000000112",
                                            "NETSVC:HELPER:552:00000000000000000110"),
            "service-unrevoked-helper": ("NETSVC:SERVICE:544:00000000000000000003",
                                         "NETSVC:SERVICE:544:00000000000000000001"),
        }
        for name, (old, new) in mutations.items():
            self.assertEqual(serial.count(old), 1, name)
            with self.subTest(name=name), self.assertRaises(ValueError):
                sequence(serial.replace(old, new), "subgrant")

    def test_full_quota_budget_is_specific_to_exhaustion(self):
        self.assertEqual(native_limits("exhaustion"), (11_999, 150))
        for case in ("normal", "client-exit", "revoke", "device-reset", "helper"):
            self.assertEqual(native_limits(case), (6000, 90))
            serial = native_serial(case)
            boundary = serial.replace("NETSVC:APP_B_EXIT_TICKS:00000000000000000500",
                                      "NETSVC:APP_B_EXIT_TICKS:00000000000000006000")
            sequence(boundary, case)
            with self.assertRaises(ValueError):
                sequence(boundary.replace("NETSVC:APP_B_EXIT_TICKS:00000000000000006000",
                                          "NETSVC:APP_B_EXIT_TICKS:00000000000000006001"), case)
        with self.assertRaises(ValueError):
            native_limits("unknown")

    def test_full_quota_completion_must_precede_aggregate_deadline(self):
        # Synthetic serial checks the oracle only, never native timing evidence.
        serial = native_serial("exhaustion")
        for label, old, new in (
            ("NETSVC:APP_A:552", 9, 11_995),
            ("NETSVC:EXHAUSTION_RELEASE_TICKS", 10, 11_996),
            ("NETSVC:APP_B:552", 11, 11_997),
            ("NETSVC:APP_B:504", 12, 11_998),
            ("NETSVC:APP_A_EXIT_TICKS", 30, 11_999),
            ("NETSVC:APP_B_EXIT_TICKS", 500, 11_999),
        ):
            serial = serial.replace(f"{label}:{old:020d}", f"{label}:{new:020d}")
        self.assertEqual(sequence(serial, "exhaustion")["exit_ticks"]["APP_A"], 11_999)
        for role in ("APP_A", "APP_B"):
            for tick in (12_000, 12_001):
                with self.subTest(role=role, tick=tick), self.assertRaises(ValueError):
                    sequence(serial.replace(f"NETSVC:{role}_EXIT_TICKS:{11_999:020d}",
                                            f"NETSVC:{role}_EXIT_TICKS:{tick:020d}"), "exhaustion")

    def test_exhaustion_capture_rejects_fifo_without_blocking(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "fifo"
            os.mkfifo(path)
            code = """import sys
from network_service_peer import ProtocolError, validate_transcript
try:
    validate_transcript(dict(case='exhaustion', raw_path=sys.argv[1], actions=[], wire_frames_sent=0))
except ProtocolError:
    pass
else:
    raise AssertionError('FIFO accepted')
"""
            result = subprocess.run([sys.executable, "-c", code, str(path)], timeout=2,
                                    env={**os.environ, "PYTHONPATH": str(Path(__file__).resolve().parent)},
                                    capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)

    def test_exhaustion_stream_replays_beyond_normal_frame_limit(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "discard.bin"
            machine = DiscardMachine()
            arp = (b"\xff" * 6 + CLIENT_MAC + b"\x08\x06" + struct.pack("!HHBBH", 1, 0x800, 6, 4, 1)
                   + CLIENT_MAC + CLIENT_IP + b"\0" * 6 + PEER_IP).ljust(60, b"\0")
            frames = [arp] + [client_tcp(8080, 40000 + 2 * i, i + 1) for i in range(300)]
            frames += [client_tcp(8080, 65534, 999), client_tcp(8090, 65535, 1000)]
            with path.open("wb") as stream:
                for frame in frames:
                    self.assertEqual(machine.handle(frame), [])
                    stream.write(framed(frame))
            evidence = machine.summary()
            evidence.update(raw_path=str(path), actions=[], wire_frames_sent=0)
            self.assertTrue(validate_transcript(evidence, case="exhaustion")["complete"])
            self.assertEqual(evidence["capture"]["frames"], 303)
            self.assertEqual(evidence["capture"]["bytes"], path.stat().st_size)
            self.assertEqual(evidence["counts"]["server_frames"], 0)
            with self.assertRaises(ProtocolError):
                validate_transcript(evidence, case="normal")
            for key, value in (("frames", 302), ("bytes", 1), ("sha256", "0" * 64)):
                changed = dict(evidence, capture={**evidence["capture"], key: value})
                with self.assertRaises(ProtocolError):
                    validate_transcript(changed)
            original = path.read_bytes()
            for changed in (original[:-1], original + b"\0", original + framed(arp), b"\xff" * 4 + original[4:]):
                path.write_bytes(changed)
                with self.assertRaises(ProtocolError):
                    validate_transcript(evidence)
            path.write_bytes(original)
            alias = Path(directory) / "alias.bin"
            alias.symlink_to(path)
            with self.assertRaises(ProtocolError):
                validate_transcript(dict(evidence, raw_path=str(alias)))

    def test_exhaustion_peer_rejects_cross_owner_payload_and_frame_overflow(self):
        for packet in (client_tcp(8080, 40001, 1), client_tcp(8090, 40000, 1),
                       client_tcp(8081, 40000, 1), client_tcp(8080, 39998, 1),
                       client_tcp(8080, 40000, 1, flags=ACK | PSH, payload=b"data")):
            with self.assertRaises(ProtocolError):
                DiscardMachine().handle(packet)
        from network_service_peer import MAX_EXHAUSTION_FRAMES
        machine = DiscardMachine()
        machine.counts["client_frames"] = MAX_EXHAUSTION_FRAMES
        with self.assertRaises(ProtocolError):
            machine.handle(client_tcp(8080, 40000, 1))
        with self.assertRaises(ProtocolError):
            Machine().handle(client_tcp(8080, 39998, 1))

    def test_exhaustion_oracle_requires_full_quota_and_causal_survivor(self):
        serial = native_serial("exhaustion")
        observed = sequence(serial, "exhaustion")
        self.assertEqual(observed["processes"]["SERVICE"]["464"], 12_770)
        for role, offset, old, new in (("SERVICE", 432, 25_545, 25_544),
                                      ("SERVICE", 464, 12_770, 12_769),
                                      ("SERVICE", 488, 12_770, 12_769),
                                      ("SERVICE", 496, 3, 1),
                                      ("APP_A", 408, 12_769, 12_768),
                                      ("APP_A", 544, 1, 0),
                                      ("APP_B", 416, 1, 0),
                                      ("APP_B", 504, 12, 10),
                                      ("APP_B", 552, 11, 8)):
            changed = serial.replace(f"NETSVC:{role}:{offset}:{old:020d}", f"NETSVC:{role}:{offset}:{new:020d}")
            with self.assertRaises(ValueError):
                sequence(changed, "exhaustion")
        for old, new in (("NET_RX_DELIVERED:00000000000000000000", "NET_RX_DELIVERED:00000000000000000001"),
                         ("NET_DENIED:00000000000000000002", "NET_DENIED:00000000000000000003"),
                         ("NET_RESET_ACKS:00000000000000000001", "NET_RESET_ACKS:00000000000000000000"),
                         ("NETSVC:EXHAUSTION_RELEASE_TICKS:00000000000000000010\n", "")):
            with self.assertRaises(ValueError):
                sequence(serial.replace(old, new), "exhaustion")

    def test_device_reset_wire_allows_one_uncertain_publication_without_replay(self):
        for published in (False, True):
            evidence = reset_transcript(published)
            self.assertTrue(validate_transcript(evidence, case="device-reset")["complete"])
            self.assertEqual(evidence["counts"]["device_reset_probes"], int(published))
            with self.assertRaises(ProtocolError):
                validate_transcript(evidence, case="normal")
        for payload in (b"wrong", RESET_PROBE + b"x"):
            m = Machine("device-reset")
            for action in reset_transcript(False)["actions"]:
                m.handle(bytes.fromhex(action["input"]), action["at"])
            c = m.connections[8080]
            with self.assertRaises(ProtocolError):
                m.handle(client_tcp(8080, 40000, c.client_next, c.server_start, ACK | PSH, payload))
        m = Machine("device-reset")
        value = reset_transcript(True)
        for action in value["actions"]:
            m.handle(bytes.fromhex(action["input"]), action["at"])
        with self.assertRaises(ProtocolError):
            m.handle(bytes.fromhex(value["actions"][-1]["input"]), 1.0)
        m = Machine("device-reset")
        for action in value["actions"][:2]:
            m.handle(bytes.fromhex(action["input"]), action["at"])
        self.assertFalse(m.summary()["complete"])

    def test_device_reset_serial_requires_live_ticket_error_and_containment(self):
        good = native_serial("device-reset")
        self.assertEqual(sequence(good, "device-reset")["reset_tick"], 50)
        rx_first = good
        for label, old, new in (
            ("NETSVC:SERVICE:240", 12, 15), ("NETSVC:SERVICE:504", 12, 15),
            ("NETSVC:SERVICE:520", 0, 12), ("SYSTEM:NET_FAULT_RX_ERRORS", 0, 1),
            ("SYSTEM:NET_FAULT_RX_ERROR_CODE", 0, 12), ("SYSTEM:NET_DENIED", 3, 4),
        ):
            rx_first = rx_first.replace(f"{label}:{old:020d}", f"{label}:{new:020d}")
        self.assertEqual(sequence(rx_first, "device-reset")["reset_tick"], 50)
        with self.assertRaises(ValueError):
            sequence(rx_first.replace("SYSTEM:NET_DENIED:00000000000000000004",
                                      "SYSTEM:NET_DENIED:00000000000000000003"), "device-reset")
        for label, old, new in (
            ("SYSTEM:NET_FAULT_STATUS_BEFORE", 15, 0),
            ("SYSTEM:NET_FAULT_STATUS_AFTER", 0, 15),
            ("SYSTEM:NET_FAULT_BME_AFTER", 1, 0),
            ("SYSTEM:NET_TERMINAL_READS", 1, 0),
            ("SYSTEM:NET_TERMINAL_ERROR", 12, 14),
            ("SYSTEM:NET_TX_SUBMITTED", 5, 6),
            ("SYSTEM:NET_RESET_ACKS", 1, 0),
            ("NETSVC:SERVICE:552", 5, 6),
            ("NETSVC:SERVICE:240", 12, 0),
            ("NETSVC:APP_A:552", 49, 51),
            ("NETSVC:APP_A:536", 9, 0),
            ("NETSVC:APP_B:504", 53, 51),
        ):
            bad = good.replace(f"{label}:{old:020d}", f"{label}:{new:020d}")
            self.assertNotEqual(bad, good)
            with self.subTest(label=label), self.assertRaises(ValueError):
                sequence(bad, "device-reset")
        with self.assertRaises(ValueError):
            sequence(good, "normal")

    def test_helper_peer_preserves_both_owners_and_rejects_extra_traffic(self):
        evidence = transcript("helper")
        observed = validate_transcript(evidence, case="helper")
        self.assertTrue(observed["complete"])
        self.assertEqual(observed["counts"]["udp_requests"], 2)
        self.assertEqual(set(observed["cases"]), set(map(str, (*range(8080, 8085), *range(8090, 8095)))))
        with self.assertRaises(ProtocolError):
            validate_transcript(evidence, case="normal")
        # A copied ordinary transcript is not bound to the helper profile.
        with self.assertRaises(ProtocolError):
            validate_transcript(transcript(), case="helper")
        for packet in (client_tcp(8080, 40000, 100), client_tcp(8090, 40001, 200), client_udp(0), client_udp(1)):
            bad = dict(evidence, actions=list(evidence["actions"]))
            bad["actions"].append(dict(kind="input", at=bad["actions"][-1]["at"] + .001,
                                       input=packet.hex(), output=[]))
            with self.subTest(packet=packet.hex()), self.assertRaises(ProtocolError):
                validate_transcript(bad, case="helper")

    def test_helper_evaluation_binds_wire_counts_to_actual_serial(self):
        peer = transcript("helper")
        tx, rx = (peer["counts"][key] for key in ("client_frames", "server_frames"))
        serial = native_serial("helper")
        for key, old, value in (("NETSVC:SERVICE:416", 66, tx), ("NETSVC:SERVICE:424", 65, rx),
                                ("SYSTEM:NET_TX_SUBMITTED", 66, tx), ("SYSTEM:NET_TX_COMPLETED", 66, tx),
                                ("SYSTEM:NET_RX_COMPLETED", 65, rx), ("SYSTEM:NET_RX_DELIVERED", 65, rx)):
            serial = serial.replace(f"{key}:{old:020d}", f"{key}:{value:020d}")
        report = dict(case="helper", raw_qemu_exit=33, timed_out=False, kernel_feature="test-net-service-helper",
                      qemu_version="QEMU emulator version host-unit-fixture", duration_s=1, timeout_s=90, stdout=serial)
        self.assertEqual(evaluate(report, peer, case="helper")["helper_fence"]["440"], 6)
        for key in ("NETSVC:SERVICE:416", "SYSTEM:NET_TX_SUBMITTED", "SYSTEM:NET_TX_COMPLETED"):
            serial = serial.replace(f"{key}:{tx:020d}", f"{key}:{tx + 1:020d}")
        with self.assertRaisesRegex(ValueError, "wire/service/broker"):
            evaluate(dict(report, stdout=serial), peer, case="helper")

    def test_helper_fence_requires_all_counters_once_before_release(self):
        good = native_serial("helper")
        result = sequence(good, "helper")
        self.assertEqual(result["helper_release_tick"], 10)
        self.assertEqual(result["helper_fence"], {str(k): 6 if k == 440 else 0 for k in HELPER_FENCE})
        release = "NETSVC:HELPER_RELEASE_TICKS:00000000000000000010\n"
        for offset in HELPER_FENCE:
            fence = f"NETSVC:HELPER_FENCE:{offset:020d}:{6 if offset == 440 else 0:020d}\n"
            cases = {
                "missing": good.replace(fence, ""),
                "duplicate": good.replace(fence, fence + fence),
                "late": good.replace(fence, "").replace(release, release + fence),
                "side-effect-or-wrong-denials": good.replace(fence, f"NETSVC:HELPER_FENCE:{offset:020d}:{7 if offset == 440 else 1:020d}\n"),
            }
            for name, bad in cases.items():
                with self.subTest(offset=offset, mutation=name), self.assertRaises(ValueError):
                    sequence(bad, "helper")
        for bad in (good.replace(release, ""), good.replace(release, release * 2),
                    good.replace(release, "").replace("NETSVC:MANIFEST:PASS\n", "NETSVC:MANIFEST:PASS\n" + release)):
            with self.assertRaises(ValueError):
                sequence(bad, "helper")
        with self.assertRaises(ValueError):
            sequence(good, "normal")

    def test_helper_snapshot_and_causal_exit_evidence_are_mandatory(self):
        good = native_serial("helper")
        sequence(good, "helper")
        mutations = [
            ("NETSVC:HELPER:408:00000000000000000006", "NETSVC:HELPER:408:00000000000000000005"),
            ("NETSVC:HELPER:480:00000000000000000001", "NETSVC:HELPER:480:00000000000000000000"),
            ("NETSVC:HELPER:544:00000000000000000006", "NETSVC:HELPER:544:00000000000000000005"),
            ("NETSVC:HELPER:552:00000000000000000009", "NETSVC:HELPER:552:00000000000000000000"),
            ("NETSVC:HELPER:552:00000000000000000009", "NETSVC:HELPER:552:00000000000000000011"),
            ("NETSVC:SERVICE:440:00000000000000000028", "NETSVC:SERVICE:440:00000000000000000027"),
            ("SYSTEM:NET_DENIED:00000000000000000003", "SYSTEM:NET_DENIED:00000000000000000002"),
        ]
        for role, tick in (("HELPER", 20), ("APP_A", 30), ("APP_B", 500)):
            exit_line = f"NETSVC:{role}_EXIT_TICKS:{tick:020d}"
            mutations.extend(((exit_line, f"NETSVC:{role}_EXIT_TICKS:{9:020d}"), (exit_line + "\n", "")))
            # The numeric time alone cannot repair a reordered serial sequence.
            early = good.replace(exit_line + "\n", "").replace("NETSVC:MANIFEST:PASS\n", "NETSVC:MANIFEST:PASS\n" + exit_line + "\n")
            with self.subTest(role=role), self.assertRaises(ValueError):
                sequence(early, "helper")
        for old, new in mutations:
            with self.subTest(old=old), self.assertRaises(ValueError):
                sequence(good.replace(old, new), "helper")
        for offset in (416, 424, 432, 440, 448, 456, 464, 472, 488, 496, 504, 512, 520, 536):
            with self.subTest(offset=offset), self.assertRaises(ValueError):
                sequence(good.replace(f"NETSVC:HELPER:{offset}:00000000000000000000",
                                      f"NETSVC:HELPER:{offset}:00000000000000000001"), "helper")

    def test_revoke_case_requires_reset_probes_and_no_reuse(self):
        value = transcript("revoke")
        summary = validate_transcript(value, case="revoke")
        self.assertTrue(summary["complete"])
        self.assertEqual(summary["cases"]["8080"]["phase"], "revoked")
        self.assertEqual((summary["counts"]["probe_rsts"], summary["counts"]["revoke_rsts"]), (3, 2))
        for wrong in ("normal", "client-exit"):
            with self.assertRaises(ProtocolError):
                validate_transcript(value, case=wrong)
        # Without the abort's RST|ACK, or without a probe RST, nothing is proven.
        for drop in ("abort", "probe"):
            machine = Machine("revoke")
            machine.handle(client_tcp(8080, 40000, 100))
            if drop != "probe":
                for guest, peer in ((g, PROBES[g]) for g in (22, 443)):
                    machine.handle(client_tcp(peer, guest, 0, PROBE_ISN + guest + 1, RST | ACK))
            c = machine.connections[8080]
            machine.handle(client_tcp(8080, 40000, c.client_next, c.server_start, ACK | PSH, REQUESTS[0]))
            if drop != "abort":
                machine.handle(client_tcp(8080, 40000, c.client_next, c.server_start, RST | ACK))
            self.assertFalse(machine.summary()["complete"], drop)

    def test_revoke_case_rejects_listening_port_reuse_and_late_traffic(self):
        def held():
            machine = Machine("revoke")
            machine.handle(client_tcp(8080, 40000, 100))
            c = machine.connections[8080]
            machine.handle(client_tcp(8080, 40000, c.client_next, c.server_start, ACK | PSH, REQUESTS[0]))
            return machine, c
        attempts = {
            "probe-syn-ack": lambda m, c: m.handle(client_tcp(50000, 22, 0, PROBE_ISN + 23, SYN | ACK)),
            "probe-wrong-ack": lambda m, c: m.handle(client_tcp(50000, 22, 0, PROBE_ISN, RST | ACK)),
            "probe-twice": lambda m, c: [m.handle(client_tcp(50000, 22, 0, PROBE_ISN + 23, RST | ACK))
                                         for _ in range(2)],
            "reset-twice": lambda m, c: [m.handle(client_tcp(8080, 40000, c.client_next, c.server_start, RST | ACK))
                                         for _ in range(2)],
            "reset-wrong-seq": lambda m, c: m.handle(client_tcp(8080, 40000, c.client_next + 1, c.server_start, RST | ACK)),
            "data-after-reset": lambda m, c: [m.handle(client_tcp(8080, 40000, c.client_next, c.server_start, RST | ACK)),
                                              m.handle(client_tcp(8080, 40000, c.client_next, c.server_start, ACK | PSH, b"x"))],
            "new-syn": lambda m, c: m.handle(client_tcp(8081, 40002, 1)),
            "unsolicited-40000-probe-reply": lambda m, c: m.handle(
                client_tcp(50002, 40000, 0, PROBE_ISN + 40001, RST | ACK)),
            "udp": lambda m, c: m.handle(client_udp(0)),
            "fin-while-held": lambda m, c: m.handle(client_tcp(8080, 40000, c.client_next, c.server_start, FIN | ACK)),
        }
        for name, attempt in attempts.items():
            machine, c = held()
            with self.subTest(name=name), self.assertRaises(ProtocolError):
                attempt(machine, c)

    def test_subgrant_case_holds_helper_then_parent_until_cascade(self):
        value = transcript("subgrant")
        summary = validate_transcript(value, case="subgrant")
        self.assertTrue(summary["complete"])
        self.assertEqual({p: (c["phase"], c["source"]) for p, c in summary["cases"].items()},
                         {"8082": ("revoked", 40001), "8080": ("revoked", 40000)})
        self.assertEqual((summary["counts"]["held_requests"], summary["counts"]["revoke_rsts"]), (2, 3))
        for wrong in ("revoke", "normal"):
            with self.assertRaises(ProtocolError):
                validate_transcript(value, case=wrong)
        def held(parent=True):
            machine = Machine("subgrant")
            for port, source, request in ((8082, 40001, SUBGRANT_REQUEST), (8080, 40000, REQUESTS[0]))[:1 + parent]:
                machine.handle(client_tcp(port, source, 100))
                c = machine.connections[port]
                machine.handle(client_tcp(port, source, c.client_next, c.server_start, ACK | PSH, request))
            return machine, machine.connections[8082]
        # Without either abort nothing is proven.
        machine, _ = held()
        c = machine.connections[8080]
        machine.handle(client_tcp(8080, 40000, c.client_next, c.server_start, RST | ACK))
        self.assertFalse(machine.summary()["complete"])
        revoked = lambda m, h: m.handle(client_tcp(8082, 40001, h.client_next, h.server_start, RST | ACK))
        attempts = {
            "parent-before-helper": lambda m, h: Machine("subgrant").handle(client_tcp(8080, 40000, 1)),
            "helper-wrong-source": lambda m, h: Machine("subgrant").handle(client_tcp(8082, 40004, 1)),
            "helper-wrong-request": lambda m, h: [
                (n := Machine("subgrant")).handle(client_tcp(8082, 40001, 1)),
                n.handle(client_tcp(8082, 40001, 2, n.connections[8082].server_start, ACK | PSH, REQUESTS[0]))],
            "helper-other-port": lambda m, h: m.handle(client_tcp(8081, 40003, 1)),
            "helper-data-after-revoke": lambda m, h: [revoked(m, h), m.handle(
                client_tcp(8082, 40001, h.client_next, h.server_start, ACK | PSH, b"x"))],
            "helper-syn-after-revoke": lambda m, h: [revoked(m, h), m.handle(client_tcp(8082, 40001, 100))],
            "helper-new-syn-after-revoke": lambda m, h: [revoked(m, h), m.handle(client_tcp(8082, 40003, 500))],
            "helper-fin-while-held": lambda m, h: m.handle(
                client_tcp(8082, 40001, h.client_next, h.server_start, FIN | ACK)),
            "udp": lambda m, h: m.handle(client_udp(1)),
        }
        for name, attempt in attempts.items():
            machine, h = held(parent=name != "helper-other-port")
            with self.subTest(name=name), self.assertRaises(ProtocolError):
                attempt(machine, h)

    def test_port_sweep_streams_every_port_at_both_quiescent_points(self):
        _, value = sweep_transcript()
        summary = validate_transcript(value, case="port-sweep")
        self.assertTrue(summary["complete"])
        self.assertEqual(summary["sweeps"], {
            phase: dict(syns=SWEEP_PORTS, rsts=SWEEP_PORTS, udp=len(UDP_PROBE_PORTS)) for phase in ("pre", "post")})
        counts = summary["counts"]
        self.assertEqual((counts["probe_rsts"], counts["probe_udp_sent"], counts["probe_syn_acks"],
                          counts["probe_udp_replies"]), (2 * SWEEP_PORTS, 2 * len(UDP_PROBE_PORTS), 0, 0))
        self.assertEqual((counts["sweep_arp_requests"], counts["sweep_arp_replies"]), (2, 2))
        self.assertEqual(summary["cases"]["8080"]["phase"], "revoked")
        for wrong in ("revoke", "normal"):
            with self.assertRaises(ProtocolError):
                validate_transcript(value, case=wrong)
        # The digest binds every streamed action; a changed byte cannot pass.
        with open(value["raw_path"], "r+b") as stream:
            stream.seek(-3, os.SEEK_END)
            stream.write(b"0")
        with self.assertRaises(ProtocolError):
            validate_transcript(value, case="port-sweep")

    def test_port_sweep_incomplete_phases_never_pass(self):
        for stop in ("pre", "pre-done", "armed"):
            machine, value = sweep_transcript(stop)
            with self.subTest(stop=stop):
                self.assertFalse(value["complete"])
                with self.assertRaises(ProtocolError):
                    validate_transcript(value, case="port-sweep")
        # Without the revocation and app B's UDP exchange the post sweep never starts.
        machine, _ = sweep_transcript("pre-done")
        self.assertEqual(machine.poll(299), [])
        self.assertEqual(machine.sweep_phase, "pre-done")

    def test_port_sweep_rejects_listeners_replies_and_traffic_during_sweeps(self):
        def pre():
            machine = Machine("port-sweep")
            machine.poll(0.0)
            machine.handle(guest_arp_reply())
            return machine
        attempts = {
            "syn-ack": lambda m: m.handle(client_tcp(50000, 1, 0, PROBE_ISN + 2, SYN | ACK)),
            "wrong-ack": lambda m: m.handle(client_tcp(50000, 1, 0, PROBE_ISN + 1, RST | ACK)),
            "bare-rst": lambda m: m.handle(client_tcp(50000, 1, PROBE_ISN + 1, 0, RST)),
            # Tuple, seq and ack exact; only the flags differ from one RST|ACK.
            "ack-only": lambda m: m.handle(client_tcp(50000, 1, 0, PROBE_ISN + 2, ACK)),
            "rst-ack-fin": lambda m: m.handle(client_tcp(50000, 1, 0, PROBE_ISN + 2, RST | ACK | FIN)),
            "rst-without-ack": lambda m: m.handle(client_tcp(50000, 1, 0, PROBE_ISN + 2, RST)),
            "post-peer": lambda m: m.handle(client_tcp(50001, 1, 0, PROBE_ISN + 2, RST | ACK)),
            "unsent-port": lambda m: m.handle(client_tcp(50000, 9, 0, PROBE_ISN + 10, RST | ACK)),
            "twice": lambda m: [m.handle(client_tcp(50000, 1, 0, PROBE_ISN + 2, RST | ACK)) for _ in range(2)],
            "app-syn": lambda m: m.handle(client_tcp(8080, 40000, 100)),
            "guest-arp-request": lambda m: m.handle((b"\xff" * 6 + CLIENT_MAC + b"\x08\x06" + struct.pack("!HHBBH", 1, 0x800, 6, 4, 1)
                                                    + CLIENT_MAC + CLIENT_IP + b"\0" * 6 + PEER_IP).ljust(60, b"\0")),
            "unrequested-arp-reply": lambda m: m.handle(guest_arp_reply()),
            "udp-reply": lambda m: m.handle(client_ip(struct.pack("!HHHH", 1, 53000, 8, 0), 17)),
            "app-udp": lambda m: m.handle(client_udp(1)),
        }
        for name, attempt in attempts.items():
            with self.subTest(name=name), self.assertRaises(ProtocolError):
                attempt(pre())
        # Positive control: the same fields with exactly RST|ACK are accepted.
        machine = pre()
        machine.handle(client_tcp(50000, 1, 0, PROBE_ISN + 2, RST | ACK))
        self.assertEqual(machine.counts["probe_rsts"], 1)
        # Before the guest answers the ARP prime, no traffic is accepted at all.
        with self.assertRaises(ProtocolError):
            Machine("port-sweep").handle(client_tcp(8080, 40000, 100))
        # A missing reply stalls the finite four-frame window, never a pass.
        machine = pre()
        self.assertEqual((len(machine.probes), machine.poll(299), machine.counts["probe_syns"]), (4, [], 4))
        self.assertFalse(machine.summary()["complete"])
        # The prime is bounded while the guest stays silent.
        machine = Machine("port-sweep")
        with self.assertRaises(ProtocolError):
            for tick in range(1000):
                machine.poll(tick * 0.5)

    def test_port_sweep_aggregate_frame_budget_and_lifetime(self):
        machine = Machine("port-sweep")
        machine.counts["client_frames"] = MAX_SWEEP_FRAMES
        with self.assertRaisesRegex(ProtocolError, "input frame budget"):
            machine.handle(guest_arp_reply())
        for case in ("revoke", "normal"):
            with self.assertRaises(ValueError):
                Peer(181, case=case)
        with tempfile.TemporaryDirectory() as directory:
            Peer(520, case="port-sweep", raw_path=Path(directory) / "sweep.jsonl")
            with self.assertRaises(ValueError):
                Peer(521, case="port-sweep", raw_path=Path(directory) / "sweep.jsonl")
            with self.assertRaises(ValueError):
                Peer(520, case="port-sweep")

    def test_live_sweep_decoder_crosses_old_256_frame_budget_with_bounded_window(self):
        with tempfile.TemporaryDirectory() as directory:
            with Peer(case="port-sweep", raw_path=Path(directory) / "sweep.jsonl") as peer:
                with socket.create_connection(("127.0.0.1", peer.port), timeout=2) as connection:
                    decoder, replied = FrameDecoder(), 0
                    while replied < 300:
                        # Host fixture decodes only one finite four-frame batch.
                        decoder.count = 0
                        chunk = connection.recv(4096)
                        if not chunk:
                            # Repeated EOF reads are not bounded by the socket timeout.
                            self.fail("peer closed before all replies")
                        for frame in decoder.feed(chunk):
                            if frame[12:14] == b"\x08\x06":
                                connection.sendall(framed(guest_arp_reply()))
                                continue
                            guest = struct.unpack_from("!H", frame, 36)[0]
                            isn = struct.unpack_from("!I", frame, 38)[0]
                            connection.sendall(framed(client_tcp(50000, guest, 0, isn + 1, RST | ACK)))
                            replied += 1
                    connection.shutdown(socket.SHUT_WR)
                    while connection.recv(4096):
                        pass
                result = peer.finish()
                self.assertIsNone(result["error"])
                self.assertGreaterEqual(result["counts"]["probe_rsts"], 300)
                self.assertLessEqual(len(peer.machine.probes), 4)
                self.assertEqual(result["actions"], [])
                self.assertFalse(result["complete"])
                self.assertEqual(result["capture"]["actions"], len(Path(result["raw_path"]).read_bytes().splitlines()))

    def test_port_sweep_evaluation_subtracts_exactly_the_unanswered_arp_primes(self):
        # Three primes, one answer: requests, answers, gap and zero all differ.
        _, peer = sweep_transcript(primes=3, replies=1)
        counts = peer["counts"]
        self.assertEqual((counts["sweep_arp_requests"], counts["sweep_arp_replies"]), (3, 1))
        (ROOT / "build").mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(dir=ROOT / "build", prefix="sweep-evaluate-") as directory:
            raw = Path(directory) / "network-sweep.jsonl"
            shutil.move(peer["raw_path"], raw)
            peer["raw_path"] = str(raw)
            revoke = "NETSVC:REVOKE_TICKS:00000000000000000008\n"
            base = native_serial("revoke").replace(revoke, (
                "NETSVC:SWEEP_PRE_RELEASE_TICKS:00000000000000000005\n" + revoke
                + "NETSVC:SWEEP_POST_BASE_TICKS:00000000000000000020\n"
                + "NETSVC:SWEEP_POST_RELEASE_TICKS:00000000000000000025\n"))
            def report(rx, tx=counts["client_frames"]):
                serial = base
                for key, old, value in (("NETSVC:SERVICE:416", 66, tx), ("NETSVC:SERVICE:424", 65, rx),
                                        ("SYSTEM:NET_TX_SUBMITTED", 66, tx), ("SYSTEM:NET_TX_COMPLETED", 66, tx),
                                        ("SYSTEM:NET_RX_COMPLETED", 65, rx), ("SYSTEM:NET_RX_DELIVERED", 65, rx)):
                    serial = serial.replace(f"{key}:{old:020d}", f"{key}:{value:020d}")
                return dict(case="port-sweep", raw_qemu_exit=33, timed_out=False,
                            kernel_feature="test-net-service-port-sweep",
                            qemu_version="QEMU emulator version host-unit-fixture", duration_s=1,
                            timeout_s=300, stdout=serial, run_directory=directory)
            server = counts["server_frames"]
            observed = evaluate(report(server - 2), peer, case="port-sweep")
            self.assertEqual(observed["sweep_ticks"]["POST_RELEASE"], 25)
            portable = dict(report(server - 2), run_directory=raw.parent.relative_to(ROOT).as_posix())
            captured = dict(peer, raw_path=raw.relative_to(ROOT).as_posix())
            self.assertEqual(evaluate(portable, captured, case="port-sweep"), observed)
            self.assertEqual(captured["raw_path"], raw.relative_to(ROOT).as_posix())
            with self.assertRaisesRegex(ValueError, "not bound"):
                evaluate(portable, dict(captured, raw_path=raw.name), case="port-sweep")
            with self.assertRaises(ValueError):
                evaluate(dict(portable, run_directory="../" + portable["run_directory"]), captured, case="port-sweep")
            # Over-subtracting every prime, or forgetting the undelivered ones, is refused.
            for rx in (server - 3, server - 1, server):
                with self.subTest(rx=server - rx), self.assertRaisesRegex(ValueError, "wire/service/broker"):
                    evaluate(report(rx), peer, case="port-sweep")
            # The exact-gap premise must hold: replay cannot yield these, so doctor
            # the replay with otherwise consistent arithmetic.
            replay = validate_transcript(peer, case="port-sweep")
            # bool passes the arithmetic but is not an exact int count.
            for requests, replies in ((3, 4), (3, 0), (0, 0), (3, True), (True, True)):
                doctored = dict(replay, counts=dict(replay["counts"], sweep_arp_requests=requests,
                                                    sweep_arp_replies=replies))
                with (self.subTest(requests=requests, replies=replies),
                      mock.patch("run_network_service.validate_transcript", return_value=doctored),
                      self.assertRaisesRegex(ValueError, "ARP prime accounting")):
                    evaluate(report(server - (requests - replies)), peer, case="port-sweep")

    def test_port_sweep_budget_matches_the_kernel_and_the_watchdog_outlasts_it(self):
        source = (ROOT / "kernel/src/m2/m3/network_service.rs").read_text()
        match = re.search(r"const PORT_SWEEP_TICK_DEADLINE: u64 = ([0-9_]+);", source)
        kernel = int(match[1].replace("_", ""))
        ceiling, watchdog = native_limits("port-sweep")
        self.assertEqual(ceiling + 1, kernel)
        # 100 Hz guest ticks: the kernel deadline must fail the run before the host kills QEMU.
        self.assertGreaterEqual(watchdog, kernel // 100 + 30)
        # The peer (lifetime and transcript clock) must accept the runner's default watchdog.
        with tempfile.TemporaryDirectory() as directory:
            Peer(watchdog, case="port-sweep", raw_path=Path(directory) / "sweep.jsonl")

    def test_port_sweep_serial_requires_quiescent_phase_order(self):
        self.assertEqual(native_limits("port-sweep"), (47_999, 520))
        revoke = "NETSVC:REVOKE_TICKS:00000000000000000008\n"
        def serial(pre=5, base=20, post=25):
            return native_serial("revoke").replace(revoke, (
                f"NETSVC:SWEEP_PRE_RELEASE_TICKS:{pre:020d}\n" + revoke
                + f"NETSVC:SWEEP_POST_BASE_TICKS:{base:020d}\n"
                + f"NETSVC:SWEEP_POST_RELEASE_TICKS:{post:020d}\n"))
        observed = sequence(serial(), "port-sweep")
        self.assertEqual(observed["sweep_ticks"], {"PRE_RELEASE": 5, "POST_BASE": 20, "POST_RELEASE": 25})
        for case in ("revoke", "normal"):
            with self.assertRaises(ValueError):
                sequence(serial(), case)
        bad = {
            "no-sweep": native_serial("revoke"),
            "pre-after-revoke": serial(pre=9),
            "post-after-exit": serial(post=31),
            "base-before-revoke": serial(base=7),
            "missing-post": serial().replace("NETSVC:SWEEP_POST_RELEASE_TICKS:00000000000000000025\n", ""),
            "duplicate": serial().replace(revoke, revoke + "NETSVC:SWEEP_PRE_RELEASE_TICKS:00000000000000000009\n"),
            "reordered": serial().replace("NETSVC:SWEEP_POST_BASE_TICKS:00000000000000000020\nNETSVC:SWEEP_POST_RELEASE_TICKS:00000000000000000025\n",
                                          "NETSVC:SWEEP_POST_RELEASE_TICKS:00000000000000000025\nNETSVC:SWEEP_POST_BASE_TICKS:00000000000000000020\n"),
        }
        for name, text in bad.items():
            with self.subTest(name=name), self.assertRaises(ValueError):
                sequence(text, "port-sweep")

    def test_revoke_native_serial_binds_policy_latency_and_denials(self):
        good = native_serial("revoke")
        observed = sequence(good, "revoke")
        self.assertEqual(observed["revoke_ticks"], 8)
        self.assertEqual(observed["processes"]["POLICY"]["544"], 1)
        with self.assertRaises(ValueError):
            sequence(good, "normal")
        for old, new in (
            ("NETSVC:REVOKE_TICKS:00000000000000000008\n", ""),
            ("NETSVC:APP_A:504:00000000000000000003", "NETSVC:APP_A:504:00000000000000000500"),
            ("NETSVC:APP_A:432:00000000000000000005", "NETSVC:APP_A:432:00000000000000000004"),
            ("NETSVC:APP_A:456:00000000000000000000", "NETSVC:APP_A:456:00000000000000000001"),
            ("NETSVC:POLICY:448:00000000000000000000", "NETSVC:POLICY:448:00000000000000000001"),
            ("NETSVC:SERVICE:544:00000000000000000001", "NETSVC:SERVICE:544:00000000000000000000"),
            ("SYSTEM:NET_DENIED:00000000000000000003", "SYSTEM:NET_DENIED:00000000000000000002"),
            # Causal order: service revocation after app A saw Closed, or policy send before the request.
            ("NETSVC:SERVICE:552:00000000000000000010", "NETSVC:SERVICE:552:00000000000000000013"),
            ("NETSVC:POLICY:552:00000000000000000009", "NETSVC:POLICY:552:00000000000000000007"),
        ):
            bad = good.replace(old, new)
            self.assertNotEqual(bad, good)
            with self.subTest(old=old), self.assertRaises(ValueError):
                sequence(bad, "revoke")

    def test_client_exit_case_requires_survivor_packets_and_correct_binding(self):
        value = transcript("client-exit")
        self.assertTrue(validate_transcript(value, case="client-exit")["complete"])
        self.assertEqual(value["counts"]["udp_requests"], 1)
        self.assertEqual(set(value["cases"]), {"8084", *map(str, range(8090, 8095))})
        self.assertEqual(sequence(native_serial("client-exit"), "client-exit")["processes"]["SERVICE"]["536"], 1)
        for wrong in ("normal", "unknown"):
            with self.assertRaises(ValueError):
                validate_transcript(value, case=wrong)
        with self.assertRaises(ValueError):
            sequence(native_serial("client-exit"), "normal")
        bad = native_serial("client-exit").replace("NETSVC:APP_B_EXIT_TICKS:00000000000000000500", "NETSVC:APP_B_EXIT_TICKS:00000000000000000029")
        with self.assertRaises(ValueError):
            sequence(bad, "client-exit")
        machine = Machine("client-exit")
        with self.assertRaises(ProtocolError):
            machine.handle(client_tcp(8080, 40000, 1))
        with self.assertRaises(ProtocolError):
            machine.handle(client_tcp(8091, 40002, 1))

    def test_raw_binary_pipes_are_verbatim_and_utf8_failure_is_terminal(self):
        raw = b"\xff\n" + native_serial().encode()
        script = "import sys; sys.stdout.buffer.write(bytes.fromhex(sys.argv[1])); sys.stderr.buffer.write(b'err\\r\\n')"
        rc, stdout, stderr, timed_out, overflow = execute_native([sys.executable, "-c", script, raw.hex()], os.environ, timeout=2)
        self.assertEqual((rc, stdout, stderr, timed_out, overflow), (0, raw, b"err\r\n", False, False))
        base = ROOT / "build"
        base.mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(dir=base) as name:
            directory = Path(name)
            with self.assertRaises(UnicodeDecodeError):
                record_streams(directory, stdout, stderr)
            self.assertEqual((directory / "serial.txt").read_bytes(), raw)
            self.assertEqual((directory / "stderr.txt").read_bytes(), b"err\r\n")
            text = native_serial().encode()
            self.assertEqual(record_streams(directory, text, b"err\r\n"), (text.decode(), "err\r\n"))
            with self.assertRaises(UnicodeDecodeError):
                record_streams(directory, text, b"\xff")

    def test_process_output_and_lifetime_have_hard_bounds(self):
        rc, stdout, stderr, timed_out, overflow = execute_native(
            [sys.executable, "-c", "import sys;sys.stdout.buffer.write(b'x'*200000);sys.stdout.flush()"], os.environ, timeout=2, limit=100)
        self.assertLessEqual(len(stdout), 100)
        self.assertTrue(overflow)
        self.assertFalse(timed_out)
        rc, stdout, stderr, timed_out, overflow = execute_native(
            [sys.executable, "-c", "import time;time.sleep(5)"], os.environ, timeout=0.05)
        self.assertTrue(timed_out)
        self.assertNotEqual(rc, 0)
        self.assertFalse(overflow)

    def test_full_two_owner_wire_transcript_replays(self):
        value = transcript()
        summary = validate_transcript(value)
        self.assertTrue(summary["complete"])
        self.assertEqual(summary["counts"]["udp_requests"], 2)
        for name in ("udp_corrupt_sent", "udp_wrong_scope_sent", "udp_echo_sent", "udp_overflow_sent"):
            self.assertEqual(summary["counts"][name], 2)
        self.assertEqual(summary["counts"]["client_fins_acked"], 4)
        self.assertNotEqual(summary["request_sha256"][0], summary["request_sha256"][1])

    def test_fragment_fixtures_have_valid_ipv4_headers_and_real_offsets(self):
        machine = Machine()
        for kind, flags, size in (("first", 0x2000, 16), ("tail", 2, 8 + len(UDP_PAYLOADS[0]) - 16)):
            packet = machine.udp_packet(0, "udp-fragment-" + kind, UDP_PAYLOADS[0], fragment=kind)
            ip = packet[14:]
            self.assertEqual(checksum(ip[:20]), 0)
            self.assertEqual(struct.unpack_from("!H", ip, 6)[0], flags)
            self.assertEqual(struct.unpack_from("!H", ip, 2)[0], 20 + size)
            self.assertEqual(ip[9], 17)
            self.assertEqual(ip[12:20], PEER_IP + CLIENT_IP)
        machine = Machine()
        syn = client_tcp(8080, 40000, 100)
        self.assertEqual(len(machine.handle(syn)), 3)
        self.assertEqual(len(machine.handle(syn)), 1)
        self.assertEqual(machine.counts["udp_fragment_first_sent"], 1)
        self.assertEqual(machine.counts["udp_fragment_tail_sent"], 1)
        for case, owners in (("normal", 2), ("client-exit", 1)):
            summary = validate_transcript(transcript(case), case=case)
            for kind in ("first", "tail"):
                self.assertEqual(summary["counts"]["udp_fragment_" + kind + "_sent"], owners)

    def test_native_serial_requires_fragment_rejections_not_only_old_udp_cases(self):
        for case, old_count in (("normal", 4), ("client-exit", 2)):
            original = native_serial(case)
            lines = [
                f"NETSVC:SERVICE:512:{old_count:020d}" if line.startswith("NETSVC:SERVICE:512:") else line
                for line in original.splitlines()
            ]
            with self.subTest(case=case), self.assertRaisesRegex(ValueError, "fragment"):
                sequence("\n".join(lines) + "\n", case)

    def test_native_serial_requires_actual_terminal_receive_after_timeout(self):
        for case in ("normal", "client-exit"):
            original = native_serial(case)
            for role in (("APP_A", "APP_B") if case == "normal" else ("APP_B",)):
                bad = original.replace(f"NETSVC:{role}:520:00000000000000000002",
                                       f"NETSVC:{role}:520:00000000000000000000")
                with self.subTest(case=case, role=role), self.assertRaises(ValueError):
                    sequence(bad, case)

    def test_raw_input_reply_and_summary_tampering_is_rejected(self):
        for kind in ("input", "output", "events", "counts", "time", "wire", "missing"):
            value = transcript()
            if kind == "input":
                value["actions"][0]["input"] = "00" * 60
            elif kind == "output":
                value["actions"][0]["output"][0] = "00" * 60
            elif kind == "events":
                value["events"][0]["frame_sha256"] = "0" * 64
            elif kind == "counts":
                value["counts"]["udp_requests"] = 0
            elif kind == "time":
                value["actions"][1]["at"] = float("nan")
            elif kind == "wire":
                value["wire_frames_sent"] -= 1
            else:
                value["actions"].pop()
            with self.subTest(kind=kind), self.assertRaises(ProtocolError):
                validate_transcript(value)

    def test_local_ports_that_count_up_or_repeat_are_refused(self):
        self.assertTrue(scattered([source_of(0, turn) for turn in range(5)]))
        for ports in ([40000, 40002, 40004], [40001, 40003, 40005, 40007, 40009], [40000, 40000], [40000, 50000, 50000]):
            self.assertFalse(scattered(ports), ports)
        for ports in ([], [40000], [40000, 40002], [40000, 50000, 40000]):  # Two in a row can be chance.
            self.assertTrue(scattered(ports), ports)
        real = source_of
        for name, choice in (("counts up", lambda slot, turn: 40000 + slot + 2 * turn), ("repeats", lambda slot, turn: 40000 + slot)):
            globals()["source_of"] = choice
            try:
                with self.subTest(name=name):
                    if name == "repeats":
                        with self.assertRaisesRegex(ProtocolError, "last connection reused"):
                            transcript("client-exit")
                    else:
                        self.assertFalse(transcript("client-exit")["complete"])
            finally:
                globals()["source_of"] = real

    def test_malformed_tuple_checksum_lengths_and_order_are_rejected(self):
        for case in ("short", "mac", "checksum", "port", "local", "order"):
            packet = client_tcp(8081 if case == "order" else 8080, 40001 if case == "local" else 40000, 10)
            if case == "short":
                packet = packet[:20]
            elif case == "mac":
                packet = packet[:6] + b"\xff" * 6 + packet[12:]
            elif case == "checksum":
                packet = packet[:50] + bytes([packet[50] ^ 1]) + packet[51:]
            elif case == "port":
                packet = client_tcp(9000, 40000, 10)
            with self.subTest(case=case), self.assertRaises(ProtocolError):
                Machine().handle(packet)

    def test_other_owner_payload_cannot_be_counted_as_http_success(self):
        machine = Machine()
        machine.handle(client_tcp(8080, 40000, 10))
        c = machine.connections[8080]
        machine.handle(client_tcp(8080, 40000, c.client_next, c.server_start, ACK))
        with self.assertRaises(ProtocolError):
            machine.handle(client_tcp(8080, 40000, c.client_next, c.server_start, ACK | PSH, REQUESTS[1]))

    def test_corrupt_tcp_data_ack_is_rejected(self):
        machine = Machine()
        machine.handle(client_tcp(8080, 40000, 10))
        c = machine.connections[8080]
        machine.handle(client_tcp(8080, 40000, c.client_next, c.server_start, ACK))
        machine.handle(client_tcp(8080, 40000, c.client_next, c.server_start, ACK | PSH, REQUESTS[0]))
        with self.assertRaises(ProtocolError):
            machine.handle(client_tcp(8080, 40000, c.client_next, c.data_end, ACK))

    def test_socket_framing_rejects_untrusted_lengths_and_truncation(self):
        decoder = FrameDecoder()
        packet = client_tcp(8080, 40000, 10)
        stream = framed(packet)
        self.assertEqual(decoder.feed(stream[:3]), [])
        self.assertEqual(decoder.feed(stream[3:]), [packet])
        decoder.finish()
        for length in (0, 13, 1515, 0xffffffff):
            with self.subTest(length=length), self.assertRaises(ProtocolError):
                FrameDecoder().feed(struct.pack("!I", length))
        decoder = FrameDecoder()
        decoder.feed(stream[:-1])
        with self.assertRaises(ProtocolError):
            decoder.finish()

    def test_native_serial_rejects_missing_duplicate_fault_and_backpressure(self):
        original = native_serial()
        self.assertEqual(sequence(original)["network"]["NET_DENIED"], 2)
        cases = [original.replace("NETSVC:PASS\n", ""), original + "NETSVC:PASS\n",
                 original.replace("NETSVC:SERVICE:520:00000000000000000002", "NETSVC:SERVICE:520:00000000000000000000"),
                 original.replace("NETSVC:APP_A:240:00000000000000000000", "NETSVC:APP_A:240:00000000000000000001"),
                 original.replace("SYSTEM:NET_DENIED:00000000000000000002", "SYSTEM:NET_DENIED:00000000000000000001"),
                 original.replace("NETSVC:MANIFEST:PASS", "NETSVC:MANIFEST:PASS\nUNKNOWN")]
        for data in cases:
            with self.subTest(data=data[-60:]), self.assertRaises(ValueError):
                sequence(data)

    def test_lifetimes_and_unbounded_transcripts_are_rejected(self):
        for timeout in (0, -1, float("nan"), 181):
            with self.assertRaises(ValueError):
                Peer(timeout)
        for actions in (None, [], [{}] * 1025):
            with self.assertRaises(ProtocolError):
                validate_transcript({"actions": actions})


class BaselineMarkerChecks(unittest.TestCase):
    """FR-R02 slice 3: diagnostic BASE/AFTER lines at their real serial positions."""
    PAIR = "NETSVC:AFTER:HANDLES:00000000000000000006\nNETSVC:AFTER:SOCKETS:00000000000000000000\n"

    def test_pairs_are_pinned_per_case(self):
        self.assertEqual([len(sequence(native_serial(c), c)["baseline"]["after"])
                          for c in ("normal", "revoke", "device-reset")], [2, 3, 0])
        good = native_serial("revoke")
        mutants = {
            "missing pair": good.replace(self.PAIR, "", 1),
            "duplicate pair": good.replace(self.PAIR, self.PAIR * 2, 1),
            "missing BASE": good.replace("NETSVC:BASELINE:HANDLES:00000000000000000006\n", "").replace(
                "NETSVC:BASELINE:SOCKETS:00000000000000000000\n", ""),
            "verdict in a diagnostic profile": good.replace(self.PAIR, self.PAIR + "NETSVC:BASELINE:PASS\n", 1),
            "unreadable record": good.replace("NETSVC:AFTER:HANDLES:00000000000000000006",
                                              "NETSVC:AFTER:HANDLES:18446744073709551615", 1),
        }
        for name, bad in mutants.items():
            with self.subTest(name), self.assertRaises(ValueError):
                sequence(bad, "revoke")
        with self.assertRaisesRegex(ValueError, "count differs"):
            # Two pairs in a device-reset boot would mean the service outlived the reset.
            sequence(native_serial("normal"), "device-reset")
    def test_designated_client_passes_only_with_an_equal_sample_first(self):
        good = native_serial("baseline")
        self.assertEqual(sequence(good, "baseline")["baseline"]["verdict"], "NETSVC:BASELINE:PASS")
        # FR-R02 5a: after app A's PASS the kernel closed its slot's two service handles.
        pair_b = self.PAIR.replace("HANDLES:00000000000000000006", "HANDLES:00000000000000000002")
        self.assertIn("NETSVC:APP_B_EXIT_TICKS:00000000000000000500\n" + pair_b, good)
        leak = good.replace(self.PAIR + "NETSVC:BASELINE:PASS\n",
                            self.PAIR.replace("SOCKETS:00000000000000000000", "SOCKETS:00000000000000000001")
                            + "NETSVC:BASELINE:PASS\n")
        mutants = {
            "no verdict": good.replace("NETSVC:BASELINE:PASS\n", ""),
            "printed PASS over a leak": leak,
            "app B exits first": good.replace("NETSVC:APP_A_EXIT_TICKS:00000000000000000030",
                                              "NETSVC:APP_A_EXIT_TICKS:00000000000000000600"),
            "verdict after app B": good.replace(self.PAIR + "NETSVC:BASELINE:PASS\n", self.PAIR).replace(
                "NETSVC:APP_B_EXIT_TICKS:00000000000000000500\n" + pair_b,
                "NETSVC:APP_B_EXIT_TICKS:00000000000000000500\n" + pair_b + "NETSVC:BASELINE:PASS\n"),
            "normal serial": native_serial("normal"),
            "slot handles not closed (service 536 = 0)": good.replace(
                "NETSVC:SERVICE:536:00000000000000000001", "NETSVC:SERVICE:536:00000000000000000000"),
        }
        for name, bad in mutants.items():
            with self.subTest(name), self.assertRaises(ValueError):
                sequence(bad, "baseline")
        with self.assertRaisesRegex(ValueError, "diagnostic profile"):
            sequence(good, "normal")

    def test_baseline_evaluation_uses_the_normal_peer(self):
        peer = transcript("normal")
        tx, rx = (peer["counts"][key] for key in ("client_frames", "server_frames"))
        serial = native_serial("baseline")
        for key, old, value in (("NETSVC:SERVICE:416", 66, tx), ("NETSVC:SERVICE:424", 65, rx),
                                ("SYSTEM:NET_TX_SUBMITTED", 66, tx), ("SYSTEM:NET_TX_COMPLETED", 66, tx),
                                ("SYSTEM:NET_RX_COMPLETED", 65, rx), ("SYSTEM:NET_RX_DELIVERED", 65, rx)):
            serial = serial.replace(f"{key}:{old:020d}", f"{key}:{value:020d}")
        report = dict(case="baseline", raw_qemu_exit=33, timed_out=False, kernel_feature="test-net-service-baseline",
                      qemu_version="QEMU emulator version host-unit-fixture", duration_s=1, timeout_s=90, stdout=serial)
        self.assertEqual(evaluate(report, peer, case="baseline")["baseline"]["verdict"], "NETSVC:BASELINE:PASS")


class BaselineLeakChecks(unittest.TestCase):
    """FR-R02 slice 4: a leaking designated client must stop the boot with BASELINE_LEAK."""

    @staticmethod
    def serial(sockets=1, verdict="NETSVC:FAIL:BASELINE_LEAK", handles=6):
        app = dict.fromkeys(OFFSETS, 0)
        app.update({400: 1, 528: 1})
        return "\n".join([*BOOT, "NETSVC:MANIFEST:PASS", "NETSVC:BASELINE:HANDLES:00000000000000000006",
                          "NETSVC:BASELINE:SOCKETS:00000000000000000000",
                          *(f"NETSVC:APP_A:{offset}:{value:020d}" for offset, value in app.items()),
                          "NETSVC:APP_A_EXIT_TICKS:00000000000000000466",
                          f"NETSVC:AFTER:HANDLES:{handles:020d}", f"NETSVC:AFTER:SOCKETS:{sockets:020d}",
                          verdict]) + "\n"

    def report(self, stdout, raw=35):
        return dict(case="baseline-leak", raw_qemu_exit=raw, timed_out=False,
                    kernel_feature="test-net-service-baseline-leak",
                    qemu_version="QEMU emulator version host-unit-fixture", duration_s=1, timeout_s=90, stdout=stdout)

    def test_only_the_injected_leak_is_accepted(self):
        observed = leak_sequence(self.serial())
        self.assertEqual(observed["baseline"]["verdict"], "NETSVC:FAIL:BASELINE_LEAK")
        mutants = {
            "equal counts printed as a leak": self.serial(sockets=0),
            "two leaked sockets": self.serial(sockets=2),
            "handle count changed": self.serial(handles=5),
            "PASS over a leak": self.serial(verdict="NETSVC:BASELINE:PASS"),
            "late sample": self.serial(verdict="NETSVC:FAIL:BASELINE_LATE_AFTER"),
            "missing verdict": self.serial().replace("NETSVC:FAIL:BASELINE_LEAK\n", ""),
            "output after the verdict": self.serial() + "NETSVC:APP_B_EXIT_TICKS:00000000000000000900\n",
            "app B ran": self.serial().replace("NETSVC:MANIFEST:PASS\n", "NETSVC:MANIFEST:PASS\nNETSVC:APP_B:00000000000000000240:00000000000000000000\n"),
            "missing snapshot word": self.serial().replace("NETSVC:APP_A:528:00000000000000000001\n", ""),
            "panic": self.serial() + "PANIC\n",
        }
        for name, bad in mutants.items():
            with self.subTest(name), self.assertRaises(ValueError):
                leak_sequence(bad)

    def test_evaluation_requires_the_kernel_stop_and_a_known_peer_state(self):
        peer = {"connected": True, "error": "ProtocolError: second connection to a port of the peer"}
        self.assertEqual(evaluate(self.report(self.serial()), peer, case="baseline-leak")["exit_tick"], 466)
        self.assertEqual(evaluate(self.report(self.serial()), dict(peer, error=None), case="baseline-leak")["exit_tick"], 466)
        for name, report, bad_peer in (("clean exit", self.report(self.serial(), raw=33), peer),
                                       ("other peer error", self.report(self.serial()), dict(peer, error="ProtocolError: x")),
                                       ("no link", self.report(self.serial()), dict(peer, connected=False))):
            with self.subTest(name), self.assertRaises(ValueError):
                evaluate(report, bad_peer, case="baseline-leak")


if __name__ == "__main__":
    unittest.main()
