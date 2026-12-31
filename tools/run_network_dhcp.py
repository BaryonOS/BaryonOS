#!/usr/bin/env python3
"""N02 gate: the ring-3 network service configures itself by DHCP on the wire.

Same isolation, grants and causal localhost Ethernet peer as N01, but the
service starts unconfigured, acquires 192.0.2.66/24 by DHCP, withdraws it on a
DHCPNAK (app A's held token goes stale and OpenTcp is refused) and re-acquires
192.0.2.67 for a fresh exchange. App A resolves service.test through the
lease DNS server under its UDP/53 grant (NXDOMAIN cached, spoofs dropped and
counted, cache flushed by the withdrawal); app B has no such grant and is
refused. Lease expiry is out of scope.

`--case link` (N02-T3b) replaces the NAK with one virtio-net link down/up
driven through a private QMP socket (`qmp_capabilities` and `set_link net0`
only): the service observes the kernel link epoch (test syscall 0x74),
withdraws the lease on the down edge and acquires a fresh one after the up
edge; the peer refuses any later frame from the old address.

`--case slirp` (N02-T6) replaces the synthetic peer by QEMU's libslirp user
network: its own DHCP server, ARP, DNS forwarding to the host's real resolver
and TCP translation of 192.0.2.1:8090 to a host-loopback HTTP oracle. One
lease, no NAK; app A resolves a public name, app B fetches over HTTP. The
filter-dump pcap of the netdev is bound to the broker counters and to app A's
DNS answer (tools/network_slirp_oracle.py).

`--case slirp-timeout` runs libslirp, the HTTP oracle and a local resolver
inside a private loopback-only namespace. The resolver forwards the
negative query to a silent endpoint. The guest must report Timeout.
`--case slirp-truncated` and `--case slirp-stale` use the same namespace with
a scripted resolver instead of dnsmasq: one malformed reply, then a truncated
one (the guest must report ServerFailure); or a late reply to a timed-out
query that arrives just before the fresh answer (the guest must report
Timeout, then only the fresh address).
`--case slirp-internet` (owner decision of 2 December 2026, #529) lets app B
send one GET to 1.1.1.1:80, the only external destination, with 1.1.1.1 as the
only resolver. It runs only on an ephemeral GitHub-hosted runner inside the
default-deny egress namespace of tools/n02_internet_netns.sh and refuses
unless its positive and negative egress probes pass. With
NOS_N02_INTERNET_SIMULATION=1 it instead runs against a loopback alias of
1.1.1.1 in a private namespace; such a report is labelled as a simulation
and is never N02 evidence.

`--case route` (N02-T5) runs the dhcp case with the leases as /26 behind
router 192.0.2.65, so the unchanged grant 192.0.2.1 is off-link: DNS and TCP
must leave through the lease's router MAC and 192.0.2.1 is never ARPed.

Images, user ELFs, firmware and serial bytes are refused unless the source
fingerprint is the same before the build and after the run; an edit reverted
in between is not detected.
"""
from __future__ import annotations
import argparse
from contextlib import ExitStack
import hashlib
import ipaddress
from datetime import datetime, timezone
import math
import os
from pathlib import Path
import re
import shutil
import socket
import stat
import subprocess
import sys
import time
import uuid
from common import (ROOT, BUILD, environment, firmware, qemu_machine, sha256,
                    source_hash, without_acpi_diagnostics)
from build_users import inspect_user
from evidence_paths import build_reference, qemu_report_command, report_error
from run_fpu import private_path, publish_json, load_json
from run_system import check_esp, network_arguments
from run_network_service import BOOT, FORBIDDEN, REQUIRED, execute_native, integer, record_streams
from network_dhcp_peer import LEASES, ROUTE_MASK, ROUTER_IP, Peer, validate_transcript
from run_net_link import NETDEV, LinkControl, check_qmp
import network_slirp_oracle as slirp
import net_baseline

FEATURE = "test-net-service-dhcp"
SLIRP_TIMEOUT = "slirp-timeout"
SLIRP_TRUNCATED, SLIRP_STALE, SLIRP_LINK = "slirp-truncated", "slirp-stale", "slirp-link"
# Isolated resolver fixtures and their client modes (kernel offset 104).
ISOLATED = {SLIRP_TIMEOUT: 8, SLIRP_TRUNCATED: 9, SLIRP_STALE: 10, SLIRP_LINK: 12}
SCRIPTED = (SLIRP_TRUNCATED, SLIRP_STALE, SLIRP_LINK)
# Cases that drive one QMP link down/up and check the kernel NETLINK stream.
LINKED = ("link", SLIRP_LINK)
INTERNET = "slirp-internet"
SLIRP_CASES = ("slirp", *ISOLATED, INTERNET)
CASES = {"dhcp": FEATURE, "link": "test-net-service-link", "route": FEATURE, "slirp": "test-net-service-slirp",
         **{case: "test-net-service-" + case for case in (*ISOLATED, INTERNET)}}
SUMMARIES = {"dhcp": "network-dhcp-report.json", "link": "network-dhcp-link-report.json",
             "route": "network-dhcp-route-report.json", "slirp": "network-dhcp-slirp-report.json",
             **{case: f"network-dhcp-{case}-report.json" for case in (*ISOLATED, INTERNET)}}
LAST_TICK = 6000
# FR-R02 diagnostic AFTER pairs as (min, max): one per app exit while the service
# lives. Max is the stored slice-2 count (dhcp 2 runs, slirp 2, link 1; the slirp
# runs exit A/B in either order). ADR-K-SCHED-CONTINUE I4 (a wake stays a hint): an
# app's exit record after the service's last reply falls before or after the
# service's own exit by tick timing, and no app is held, so min is 0. Other cases
# have no stored run yet; net_baseline's positional rule binds them all.
AFTER_PAIRS = {"dhcp": (0, 2), "link": (0, 2), "slirp": (0, 2)}


def check_after_pairs(case, count):
    low, high = AFTER_PAIRS.get(case, (0, count))
    if not low <= count <= high:
        raise ValueError("Diagnostic AFTER pair count differs from the case")
OFFSETS = (240, 400, 408, 416, 424, 432, 440, 448, 456, 464, 472, 480, 488, 496, 504, 512, 520, 528,
           536, 544, 552, 560, 568, 576, 584, 592, 600, 608, 616, 624, 632, 640, 648, 656, 664)
# Kernel summary of the one link cycle (link case only), each exactly once.
LINK_NAMES = ("SUPPORTED", "EPOCH", "EVENTS", "UPS", "DOWNS", "SYNTHETIC", "TX_REFUSED", "RX_REFUSED",
              "RX_DROPPED", "WINDOWS", "WINDOW_DELTA", "EXHAUSTED", "QUERIES", "DOWN_TICK", "UP_TICK")
DOWN_OBSERVED = b"NETLINK:QUERY:DOWN:%020d\n" % 2


def link_marker(label, value):
    return f"NETLINK:{label}:{value:020d}"


class LinkHandshake:
    """execute_native on_poll hook: one QMP link drop and restore, each gated.

    Down only after the peer asks (first lease ready and the wire quiet); up
    only after the peer withdrew the old lease and the service observed the
    down epoch. The QMP client and its private-socket checks are run_net_link's.
    """
    toggle_limit = 2

    def __init__(self, machine, run_dir, deadline, connect=None):
        self.machine, self.run_dir, self.deadline = machine, run_dir, deadline
        self.connect = connect or LinkControl._connect
        self.qmp = self.directory = None
        self.phase, self.actions, self.started = "wait-quiet", [], time.monotonic()

    def toggle(self, up, process):
        if self.qmp is None:
            self.qmp, self.directory = self.connect(self.run_dir, process, self.deadline)
        if len(self.actions) >= self.toggle_limit:
            raise RuntimeError("link toggle budget of the harness exceeded")
        # Through the shared allowlist: only qmp_capabilities and set_link.
        reply = LinkControl.command(self, "set_link", {"name": NETDEV, "up": up})
        if reply != {}:
            raise RuntimeError(f"unexpected set_link reply {reply!r}")
        self.actions.append(dict(up=up, phase=self.phase, completed_s=round(time.monotonic() - self.started, 3)))

    def __call__(self, stdout, process):
        if self.phase == "wait-quiet" and self.machine.want_down.is_set():
            self.toggle(False, process)
            self.machine.link_off.set()
            self.phase = "wait-observed"
        elif (self.phase == "wait-observed" and self.machine.withdrawn_ack.is_set()
              and DOWN_OBSERVED in stdout):
            self.toggle(True, process)
            self.phase = "done"

    def close(self):
        try:
            if self.qmp is not None:
                self.qmp.close()
        finally:
            if self.directory is not None:
                os.close(self.directory)
                self.directory = None

    def evidence(self):
        return dict(kind="QMP set_link driver; private unix socket in the run directory", phase=self.phase,
                    trace=list(self.qmp.trace) if self.qmp is not None else [], actions=list(self.actions))


def link_sequence(netlink, summary, rx_completed):
    """Exactly one quiescent down/up cycle in the kernel's NETLINK lines."""
    if set(summary) != set(LINK_NAMES):
        raise ValueError("Incomplete kernel link summary")
    held = [i for i, line in enumerate(netlink) if line.startswith("NETLINK:RX_HELD:")]
    if [netlink[i] for i in held] != [link_marker("RX_HELD", n) for n in range(1, rx_completed + 1)]:
        raise ValueError("Kernel RX_HELD lines differ from the RX completions")
    rest = [line for i, line in enumerate(netlink) if i not in held]
    refused = link_marker("DOWN_REFUSED", 2)
    if rest.count(refused) > 1:
        raise ValueError("Duplicate link refusal marker")
    has_refused = refused in rest
    if has_refused:
        rest.remove(refused)
    windows = [re.fullmatch(r"NETLINK:WINDOW_(?:OPEN|CLOSE)_(?:TX|PUBLISHED):([0-9]{20})", line)
               for line in rest[3:5] + rest[7:9]]
    if len(rest) != 11 or None in windows:
        raise ValueError("Kernel link lines differ from one down/up cycle")
    tx, published = windows[0].group(1), windows[1].group(1)
    want = ["NETLINK:ATTACH:STATUS", link_marker("EVENT:UP", 1), link_marker("QUERY:UP", 1),
            "NETLINK:WINDOW_OPEN_TX:" + tx, "NETLINK:WINDOW_OPEN_PUBLISHED:" + published,
            link_marker("EVENT:DOWN", 2), link_marker("QUERY:DOWN", 2),
            "NETLINK:WINDOW_CLOSE_TX:" + tx, "NETLINK:WINDOW_CLOSE_PUBLISHED:" + published,
            link_marker("EVENT:UP", 3), link_marker("QUERY:UP", 3)]
    if rest != want:
        raise ValueError("Kernel link lines differ from one down/up cycle")
    down, up = netlink.index(want[5]), netlink.index(want[9])
    if any(down < i < up for i in held):
        raise ValueError("RX delivered inside the link-down window")
    if has_refused and not down < netlink.index(refused) < netlink.index(want[7]):
        raise ValueError("Link refusal marker outside the down window")
ROLES = ("SERVICE", "APP_A", "APP_B")
NETWORK = ("NET_TX_SUBMITTED", "NET_TX_COMPLETED", "NET_RX_COMPLETED", "NET_RX_DELIVERED",
           "NET_DENIED", "NET_TX_TIMEOUTS", "NET_RESETS", "NET_RESET_ACKS")


def sequence(stdout, case="dhcp"):
    if not isinstance(stdout, str) or len(stdout) > 128 * 1024 or any(s in stdout for s in FORBIDDEN):
        raise ValueError("Failed/oversized actual native serial")
    lines = without_acpi_diagnostics(stdout).splitlines()
    # Kernel link events interleave with boot and process output; the link
    # case checks them as their own ordered stream.
    netlink = [line for line in lines if line.startswith("NETLINK:")] if case in LINKED else []
    if case in LINKED:
        lines = [line for line in lines if not line.startswith("NETLINK:")]
    if any(lines.count(marker) != 1 for marker in REQUIRED):
        raise ValueError("Missing/duplicate required native marker")
    start = lines.index(BOOT[0])
    if any(re.search(r"(?:BOOT:|BOOTINFO:|KERNEL:|KS-|M[0-9]+:|NETSVC:)", line) for line in lines[:start]):
        raise ValueError("Native marker before actual EBS")
    if tuple(lines[start:start + len(BOOT)]) != BOOT or lines.index("NETSVC:MANIFEST:PASS") != start + len(BOOT):
        raise ValueError("Native boot/manifest order differs")
    if lines[-3:] != ["NETSVC:CLEANUP:PASS", "NETSVC:PASS", "M1:PASS"]:
        raise ValueError("Native clean ending missing")
    found, network, exit_ticks, entropy, link = {r: {} for r in ROLES}, {}, {}, None, {}
    numeric = re.compile(r"NETSVC:(SERVICE|APP_A|APP_B):([0-9]+):([0-9]{20})")
    body, baseline = net_baseline.parse(lines[start + len(BOOT) + 1:-3])
    check_after_pairs(case, len(baseline["after"]))
    for line in body:
        if match := re.fullmatch(r"NETSVC:(APP_A|APP_B)_EXIT_TICKS:([0-9]{20})", line):
            name, value = match.groups()
            if name in exit_ticks:
                raise ValueError("Duplicate actual exit tick")
            exit_ticks[name] = integer(int(value), 1, LAST_TICK)
        elif match := re.fullmatch(r"NETSVC:ENTROPY_BYTES:([0-9]{20})", line):
            if entropy is not None:
                raise ValueError("Duplicate entropy observation")
            entropy = integer(int(match.group(1)))
        elif match := numeric.fullmatch(line):
            role, offset, value = match.groups()
            if int(offset) not in OFFSETS or int(offset) in found[role]:
                raise ValueError("Unknown/duplicate native process observation")
            found[role][int(offset)] = integer(int(value))
        elif match := re.fullmatch(r"SYSTEM:(NET_[A-Z_]+):([0-9]{20})", line):
            name, value = match.groups()
            if name not in NETWORK or name in network:
                raise ValueError("Unknown/duplicate broker observation")
            network[name] = integer(int(value))
        elif case in LINKED and (match := re.fullmatch(r"SYSTEM:NETLINK_([A-Z_]+):([0-9]{20})", line)):
            name, value = match.groups()
            if name not in LINK_NAMES or name in link:
                raise ValueError("Unknown/duplicate kernel link observation")
            link[name] = integer(int(value))
        else:
            raise ValueError("Unknown/reordered native evidence: " + line)
    if (any(set(values) != set(OFFSETS) for values in found.values()) or set(network) != set(NETWORK)
            or set(exit_ticks) != {"APP_A", "APP_B"} or entropy is None):
        raise ValueError("Incomplete native process, broker, exit or entropy evidence")
    service = found["SERVICE"]
    # libslirp leases once and never withdraws; the other cases lease twice.
    once = case in SLIRP_CASES and case != SLIRP_LINK
    leases, withdrawals = (1, 0) if once else (2, 1)
    if (service[560] != leases or service[568] != withdrawals or service[608] != 0
            or entropy != 32 + 4 * service[600] or not 0 < service[616] <= LAST_TICK
            or not (service[592] == 0 if once else 0 < service[592] <= service[616])):
        raise ValueError("Native DHCP lease/withdrawal/entropy evidence differs")
    observed = {"processes": {r: {str(k): v for k, v in values.items()} for r, values in found.items()},
                "network": network, "entropy_bytes": entropy, "exit_ticks": exit_ticks, "baseline": baseline}
    if case not in LINKED:
        if service[656] or service[664]:
            raise ValueError("The DHCP case observed the link")
        return observed
    link_sequence(netlink, link, network["NET_RX_COMPLETED"])
    if ([link[n] for n in ("SUPPORTED", "EPOCH", "EVENTS", "UPS", "DOWNS", "SYNTHETIC", "RX_DROPPED", "WINDOWS",
                           "WINDOW_DELTA", "EXHAUSTED")] != [1, 3, 3, 2, 1, 0, 0, 1, 0, 0]
            or link["QUERIES"] == 0 or (service[656], service[664]) != (1, 2)
            or network["NET_DENIED"] != 2 + link["TX_REFUSED"] + link["RX_REFUSED"]
            or link["TX_REFUSED"] > 1 or link["RX_REFUSED"] > 1
            # Withdrawal no earlier than the down edge; re-lease after the up edge.
            or not 0 < link["DOWN_TICK"] <= service[592] or not link["DOWN_TICK"] < link["UP_TICK"] < service[616]):
        raise ValueError("Native link cycle evidence differs")
    observed.update(link=link, netlink=netlink)
    return observed


def validate_build(frozen, feature=FEATURE):
    manifest = load_json(private_path(BUILD / "manifest.json", regular=True))
    if (manifest.get("kernel_feature") != feature or manifest.get("loader_feature") is not None
            or manifest.get("source_sha256") != frozen or manifest.get("source_fingerprint_version") != 3
            or manifest.get("sdk_runtime") is not False or manifest.get("document_session") is not False):
        raise ValueError("Build the DHCP native service profile on the unchanged current source")
    check_esp(private_path(BUILD / "esp"), manifest)
    users = manifest.get("network_service")
    if not isinstance(users, dict) or set(users) != {"service", "client"}:
        raise ValueError("Missing exact inspected network-service ELF manifest")
    kernel = private_path(BUILD / "esp/kernel.elf", regular=True).read_bytes()
    for role, name in (("service", "network-service"), ("client", "network-client")):
        path = private_path(BUILD / f"users/network-service/{name}.elf", regular=True)
        if users[role] != {"sha256": sha256(path), "elf": inspect_user(path)} or path.read_bytes() not in kernel:
            raise ValueError("User ELF hash/inspection/embedding differs: " + role)
    return manifest


def evaluate(report, peer, case="dhcp", control=None):
    if (type(report.get("raw_qemu_exit")) is not int or report["raw_qemu_exit"] != 33
            or report.get("timed_out") is not False or report.get("kernel_feature") != CASES[case]
            or not isinstance(report.get("qemu_version"), str) or not report["qemu_version"].startswith("QEMU emulator version ")
            or type(report.get("duration_s")) not in (int, float) or not math.isfinite(report["duration_s"])
            or not 0 <= report["duration_s"] <= report["timeout_s"] + 5):
        raise ValueError("Native QEMU exit/lifetime/profile evidence failed")
    observed = sequence(report["stdout"], case)
    if case in SLIRP_CASES:
        return evaluate_slirp(report, peer, observed, case=case)
    if (peer.get("case") != case or peer.get("passed") is not True or peer.get("connected") is not True
            or peer.get("error") is not None or peer.get("rejected_frame") is not None):
        raise ValueError("Actual synthetic DHCP peer failed: " + str(peer.get("error")))
    counts = validate_transcript(peer)["counts"]
    net, service = observed["network"], observed["processes"]["SERVICE"]
    if net["NET_TX_COMPLETED"] != counts["client_frames"] or net["NET_RX_DELIVERED"] != counts["server_frames"]:
        raise ValueError("Actual wire transcript contradicts broker TX/RX counts")
    if [service["576"], service["584"]] != [int.from_bytes(lease, "big") for lease in LEASES]:
        raise ValueError("Native leased addresses differ from the peer's leases")
    # DNS is the only guest UDP; each peer spoof must be a native malformed drop.
    if service["448"] != counts["dns_queries"] or service["512"] != counts["dns_spoofs"]:
        raise ValueError("Native DNS query/spoof counters contradict the peer transcript")
    if case == "link":
        command = report.get("command", [])
        qmp = [command[i + 1] for i, item in enumerate(command[:-1]) if item == "-qmp"]
        private = f"unix:{build_reference(report['run_directory'], ROOT)}/qmp.sock,server=on,wait=off"
        if qmp != [private] or command.count("-monitor") != 1:
            raise ValueError("unexpected QEMU monitor: only one private QMP socket is allowed")
        check_qmp("link", control, {"toggles": [False, True]})
        if counts["naks"] or counts["link_downs"] != 1:
            raise ValueError("The link case withdrew the lease other than by one link drop")
    if case == "route":
        arps = peer.get("router_arps")
        if (counts["naks"] != 1 or counts["link_downs"] != 0 or not isinstance(arps, list) or len(arps) != 2
                or not all(type(n) is int and n >= 1 for n in arps)
                or peer.get("mask") != ".".join(map(str, ROUTE_MASK))
                or peer.get("router") != ".".join(map(str, ROUTER_IP))):
            raise ValueError("The route case lacks the NAK, a per-lease router ARP or the /26 router lease")
    return observed


def evaluate_slirp(report, oracle, observed, *, case="slirp"):
    """Bind the native evidence to the libslirp wire capture and the oracle."""
    command = report.get("command", [])
    netdevs = [command[i + 1] for i, item in enumerate(command[:-1]) if item in ("-netdev", "-nic", "-net")]
    pcap = build_reference(report["run_directory"], ROOT) + "/slirp.pcap"
    if (netdevs != ["none", slirp.arguments(pcap)[7]] or command.count("-object") != 2
            or slirp.arguments(pcap)[9] not in command or any("fwd" in str(item) for item in command)):
        raise ValueError("unexpected QEMU network: only the pinned libslirp netdev and its dump are allowed")
    internet = case == INTERNET
    if internet:
        if oracle.get("connections") != 0 or oracle.get("error") is not None:
            raise ValueError("The loopback HTTP oracle must stay untouched in the internet case")
    elif (oracle.get("connections") != 1 or oracle.get("request_ok") is not True
            or oracle.get("response_sent") is not True or oracle.get("error") is not None):
        raise ValueError("Host HTTP oracle did not see exactly app B's exchange: " + str(oracle.get("error")))
    wire, net = report.get("wire") or {}, observed["network"]
    processes = observed["processes"]
    service, app_a = processes["SERVICE"], processes["APP_A"]
    allowed = {f"{slirp.DHCP_START}->{slirp.INTERNET_PEER}"} if internet else set()
    if (wire.get("other_frames") != 0 or wire.get("other_ip") != 0 or not set(wire.get("foreign", [None])) <= allowed
            or (wire.get("http_syns", 0) != 0 if internet else wire.get("http_syns", 0) < 1)
            or net["NET_TX_COMPLETED"] != wire.get("guest_frames")
            or net["NET_RX_DELIVERED"] != wire.get("slirp_frames")):
        raise ValueError("libslirp wire capture contradicts broker TX/RX counts or scope")
    acks = wire.get("dhcp_acks")
    lease = dict(address=slirp.DHCP_START, router=slirp.HOST, dns=slirp.DNS, mask="255.255.255.0")
    leases = 2 if case == SLIRP_LINK else 1
    if (not isinstance(acks, list) or len(acks) != leases or any({k: a.get(k) for k in lease} != lease for a in acks)
            or service["576"] != service["584"] or service["576"] != int(ipaddress.ip_address(slirp.DHCP_START))):
        raise ValueError("Native lease differs from the one libslirp DHCPACK on the wire")
    first = str(ipaddress.ip_address(app_a["656"])) if 0 < app_a["656"] < 2 ** 32 else None
    responses = wire.get("dns_responses", [])
    positive = [r for r in responses if r.get("name") == slirp.NAME]
    negative = [r for r in responses if r.get("name") == slirp.NEGATIVE]
    if len(positive) != leases or not any(r.get("rcode") == 0 and r.get("addresses", [None])[:1] == [first]
                                     and app_a["664"] == min(len(r["addresses"]), 8) for r in positive):
        raise ValueError("App A's resolved address/count is not a DNS answer seen on the wire")
    if service["448"] != (3 if case in (SLIRP_STALE, SLIRP_LINK) else 2):
        raise ValueError("The service did not send exactly the fixture's UDP queries")
    if internet:
        evaluate_internet(report, wire, oracle, processes["APP_B"])
    if case == SLIRP_LINK:
        check_link_control(report, observed)
    if case in SCRIPTED:
        evaluate_scripted(wire, oracle, app_a, case)
    elif case == SLIRP_TIMEOUT:
        if (wire.get("dns_queries") != [slirp.NAME, slirp.NEGATIVE] or wire.get("dns_reply_packets") != 1
                or len(responses) != 1 or positive[0]["addresses"] != [slirp.FIXTURE_ADDRESS]
                or oracle.get("silent_upstream_queries") != [slirp.NEGATIVE]
                or not 300 <= app_a["632"] < 700):
            raise ValueError("Missing isolated unanswered query or in-guest Timeout deadline evidence")
    else:
        # NotFound also covers an empty NOERROR; check the actual wire response.
        if negative != [dict(name=slirp.NEGATIVE, rcode=3, addresses=[])] or len(responses) != 2:
            raise ValueError("The .invalid query did not get exactly one NXDOMAIN without addresses on the wire")
    address = ipaddress.ip_address(first)
    if not address.is_global or address.is_multicast:
        raise ValueError("App A's resolved address is not a public unicast address")
    return observed


def evaluate_internet(report, wire, oracle, app_b):
    """Mode 11: app B's one exchange with 1.1.1.1:80 as seen on the guest wire."""
    stream = wire.get("internet") or {}
    simulation = report.get("simulation") is True
    if simulation:
        sim = oracle.get("internet_simulation") or {}
        if sim.get("error") is not None or sim.get("requests") != [True]:
            raise ValueError("Simulation did not receive exactly the approved request")
    else:
        probes = report.get("egress_probes") or {}
        if probes.get("passed") is not True:
            raise ValueError("Egress probes did not pass")
    # ADR-N02-INTERNET-EGRESS-20261202: exactly one connection carrying exactly the authorized request.
    if (stream.get("connections") != 1 or stream.get("other") != 0 or stream.get("request_ok") is not True
            or stream.get("gaps") is not False or stream.get("status") is None
            or stream["status"] != app_b["632"] or stream.get("bytes") != app_b["456"]
            or app_b["640"] != int(ipaddress.ip_address(slirp.INTERNET_PEER)) or app_b["648"] != slirp.INTERNET_PORT
            or (simulation and stream["status"] != 301)):
        raise ValueError("App B's status, length or peer differs from the 1.1.1.1:80 response on the wire")


def internet_gate(directory):
    """Refuse the real internet case anywhere but inside the default-deny
    namespace of an ephemeral GitHub-hosted runner; return the probe results."""
    if os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
        raise RuntimeError("slirp-internet runs only on an ephemeral GitHub-hosted runner")
    # The n02inet namespace holds only loopback and its veth end (tools/n02_internet_netns.sh).
    if {name for _, name in socket.if_nameindex()} != {"lo", "n02g"}:
        raise RuntimeError("slirp-internet must run inside the n02inet egress namespace")
    if Path("/etc/resolv.conf").read_text(encoding="ascii").split() != ["nameserver", slirp.INTERNET_PEER]:
        raise RuntimeError("slirp-internet needs the n02inet namespace resolver (nameserver 1.1.1.1 only)")
    probes = slirp.egress_probes()
    publish_json(directory / "egress-probes.json", probes)
    if not probes["passed"]:
        failed = [r["target"] + ": " + r["detail"] for r in probes["results"] if not r["ok"]]
        raise RuntimeError("egress allowlist probes failed: " + "; ".join(failed))
    return probes


def check_link_control(report, observed):
    """Mode 12: one private QMP socket, exactly one gated down/up."""
    command = report.get("command", [])
    qmp = [command[i + 1] for i, item in enumerate(command[:-1]) if item == "-qmp"]
    private = f"unix:{build_reference(report['run_directory'], ROOT)}/qmp.sock,server=on,wait=off"
    if qmp != [private] or command.count("-monitor") != 1:
        raise ValueError("unexpected QEMU monitor: only one private QMP socket is allowed")
    check_qmp("link", report.get("link_control"), {"toggles": [False, True]})


class SlirpLinkHandshake(LinkHandshake):
    """Mode 12 on_poll hook: down only after app A's NXDOMAIN and app B's HTTP
    exchange are complete and the wire is quiet; up after the service observed
    the down edge (the kernel's DOWN_OBSERVED line)."""

    QUIET_S = 0.5

    def __init__(self, resolver, oracle, run_dir, deadline, connect=None):
        super().__init__(None, run_dir, deadline, connect)
        self.resolver, self.oracle, self.ready_at = resolver, oracle, None

    def __call__(self, stdout, process):
        if self.phase == "wait-quiet":
            ready = "negative" in self.resolver.sent and self.oracle.result.get("response_sent") is True
            if ready and self.ready_at is None:
                self.ready_at = time.monotonic()
            if self.ready_at is not None and time.monotonic() - self.ready_at >= self.QUIET_S:
                self.toggle(False, process)
                self.phase = "wait-observed"
        elif self.phase == "wait-observed" and DOWN_OBSERVED in stdout:
            self.toggle(True, process)
            self.phase = "done"


def evaluate_scripted(wire, oracle, app_a, case):
    """Modes 9 and 10: bind every scripted reply to the guest query it answers."""
    scripted = oracle.get("scripted_resolver") or {}
    replies = wire.get("dns_replies") or []
    positive = dict(query=0, name=slirp.NAME, parsed=True, truncated=False, rcode=0,
                    addresses=[slirp.FIXTURE_ADDRESS])
    if case == SLIRP_LINK:
        expected_queries, sent = [slirp.NAME, slirp.NEGATIVE, slirp.NAME], ["positive", "negative", "positive"]
        expected_replies = [positive,
                            dict(query=1, name=slirp.NEGATIVE, parsed=True, truncated=False, rcode=3, addresses=[]),
                            dict(positive, query=2)]
        fixture = int(ipaddress.ip_address(slirp.FIXTURE_ADDRESS))
        status = app_a["648"] == fixture and 0 < app_a["632"] <= app_a["640"]
    elif case == SLIRP_TRUNCATED:
        expected_queries, sent = [slirp.NAME, slirp.NEGATIVE], ["positive", "malformed", "truncated"]
        expected_replies = [positive,
                            dict(query=1, name=slirp.NEGATIVE, parsed=False, truncated=False, rcode=None, addresses=None),
                            dict(query=1, name=slirp.NEGATIVE, parsed=True, truncated=True, rcode=0, addresses=[])]
        status = app_a["632"] == 12 and app_a["640"] == 0
    else:
        expected_queries, sent = [slirp.NAME, slirp.LATE, slirp.LATE], ["positive", "stale", "fresh"]
        expected_replies = [positive,
                            dict(query=1, name=slirp.LATE, parsed=True, truncated=False, rcode=0,
                                 addresses=[slirp.STALE_ADDRESS]),
                            dict(query=2, name=slirp.LATE, parsed=True, truncated=False, rcode=0,
                                 addresses=[slirp.FRESH_ADDRESS])]
        status = (300 <= app_a["632"] < 700
                  and app_a["640"] == int(ipaddress.ip_address(slirp.FRESH_ADDRESS)))
    if (scripted.get("error") is not None or scripted.get("queries") != expected_queries
            or scripted.get("sent") != sent or wire.get("dns_queries") != expected_queries
            or replies != expected_replies or wire.get("dns_reply_packets") != 3 or not status):
        raise ValueError(f"{case}: scripted resolver, wire replies or in-guest status disagree")


def run_network_dhcp(*, timeout=90, frozen=None, case="dhcp", parent_namespaces=None):
    if type(timeout) is not int or not 1 <= timeout <= 180:
        raise ValueError("Native timeout must be bounded 1..180 seconds")
    feature = CASES[case]
    private_path(BUILD)
    frozen = source_hash() if frozen is None else frozen
    manifest = validate_build(frozen, feature)
    env = environment()
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if qemu is None:
        raise RuntimeError("Missing QEMU")
    qemu_hash = sha256(Path(qemu))
    code, variables = firmware()
    for image in (code, variables):
        details = image.lstat()
        if not stat.S_ISREG(details.st_mode) or not 1 <= details.st_size <= 16 * 1024 * 1024:
            raise ValueError("Firmware must be a bounded regular file")
    original_firmware = {"code": sha256(code), "vars_template": sha256(variables)}
    directory = private_path(BUILD / "run" / ("network-dhcp-" + uuid.uuid4().hex))
    directory.mkdir(parents=True, exist_ok=False)
    shutil.copytree(BUILD / "esp", directory / "esp")
    check_esp(directory / "esp", manifest)
    for path, name in ((code, "OVMF_CODE.fd"), (variables, "OVMF_VARS.template.fd")):
        shutil.copy2(path, private_path(directory / name))
    # Boot only firmware bytes that match the recorded digests; VARS starts from the verified template.
    if (sha256(directory / "OVMF_CODE.fd"), sha256(directory / "OVMF_VARS.template.fd")) != (
            original_firmware["code"], original_firmware["vars_template"]):
        raise ValueError("Firmware changed while it was copied")
    shutil.copy2(directory / "OVMF_VARS.template.fd", private_path(directory / "OVMF_VARS.fd"))
    if sha256(directory / "OVMF_VARS.fd") != original_firmware["vars_template"]:
        raise ValueError("Initial writable firmware variables differ from the template")
    snapshots = {p.relative_to(directory).as_posix(): sha256(p) for p in
                 (directory / "OVMF_CODE.fd", directory / "OVMF_VARS.template.fd", directory / "esp/kernel.elf", directory / "esp/EFI/BOOT/BOOTX64.EFI")}
    rel = directory.relative_to(ROOT).as_posix()
    command = [qemu, "-machine", qemu_machine(), "-accel", "tcg,thread=single", "-cpu", "qemu64", "-smp", "1", "-m", "256M",
               "-nodefaults", "-display", "none", "-monitor", "none", "-serial", "stdio", "-nic", "none", "-no-reboot",
               "-drive", f"if=pflash,unit=0,format=raw,readonly=on,file={rel}/OVMF_CODE.fd",
               "-drive", f"if=pflash,unit=1,format=raw,file={rel}/OVMF_VARS.fd",
               "-drive", f"if=virtio,index=0,format=raw,readonly=on,file=fat:{rel}/esp",
               "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
               "-object", "rng-random,id=rng0,filename=/dev/urandom",
               "-device", "virtio-rng-pci,rng=rng0,id=rng,addr=0x6,disable-legacy=on,max-bytes=1048576,period=1000"]
    if case in LINKED:
        command += ["-qmp", f"unix:{rel}/qmp.sock,server=on,wait=off"]
    if (Path(qemu).parent / "share").is_dir():
        command += ["-L", str(Path(qemu).parent / "share")]
    link_scope = ("three actual isolated ring-3 processes; one QMP set_link down/up on emulated virtio-net STATUS "
                  "withdraws the DHCPv4 lease and a fresh one is acquired, DNS re-resolved through the new lease "
                  "server; no NAK, repeated flapping, physical NIC, Wi-Fi or production link ABI claim")
    dhcp_scope = ("three actual isolated ring-3 processes; DHCPv4 acquire/NAK withdrawal/re-acquire on synthetic "
                  "localhost Ethernet; A-record DNS through the lease server with one synthetic responder; no link "
                  "control, lease expiry, TCP DNS, DNSSEC, TLS or physical hardware claim")
    slirp_scope = ("three actual isolated ring-3 processes; QEMU libslirp user network as the only L2 neighbour "
                   "(its DHCP server, ARP, DNS forwarding to the host's real resolver, TCP translation of "
                   "192.0.2.1:8090 to a host-loopback oracle); one lease, one public A lookup, one NXDOMAIN for a .invalid name from the host-configured "
                   "resolver, one HTTP exchange; no DNS timeout, truncation or stale-response case; "
                   "NAT and resolver are the host's, no physical NIC, Wi-Fi, TLS or internet HTTP claim")
    scopes = {"dhcp": dhcp_scope, "link": link_scope, "slirp": slirp_scope,
              SLIRP_TIMEOUT: ("three actual ring-3 processes; loopback-only private namespace; libslirp DHCP,"
                              " local dnsmasq forwarding, a silent UDP endpoint and the host-loopback HTTP"
                              " oracle; no WAN, physical NIC, DNSSEC or authenticated transport evidence"),
              **{fixture: ("three actual ring-3 processes; loopback-only private namespace; libslirp DHCP, a "
                           "scripted resolver (" + detail + ") and the host-loopback HTTP oracle; no WAN, "
                           "physical NIC, TCP DNS, DNSSEC or authenticated transport evidence")
                 for fixture, detail in ((SLIRP_TRUNCATED, "one malformed reply, then a truncated reply"),
                                         (SLIRP_STALE, "a late reply to a timed-out query before the fresh answer"))},
              SLIRP_LINK: ("three actual ring-3 processes; loopback-only private namespace; one QMP set_link "
                           "down/up of the libslirp netdev withdraws the lease, libslirp DHCP leases again and a "
                           "fresh query through a scripted resolver answers; host-loopback HTTP oracle; no WAN, "
                           "physical NIC, Wi-Fi or roaming evidence"),
              INTERNET: ("three actual ring-3 processes; QEMU libslirp behind a default-deny egress namespace on an "
                         "ephemeral GitHub-hosted runner; resolver 1.1.1.1 only; one public A lookup and one NXDOMAIN "
                         "through it; one GET to 1.1.1.1:80 (status recorded, never followed); no physical NIC, "
                         "TLS, IPv6 or other destination"),
              "route": dhcp_scope + "; one default route via the DHCP router on a synthetic L2 peer (one Python "
                       "process plays router, host and server): no forwarding, TTL, ICMP, static or multiple routes"}
    report = dict(schema_version=1, passed=False, case=case, kernel_feature=feature,
                  scope=scopes[case],
                  source_commit=subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
                  source_fingerprint_version=3, source_sha256=frozen, manifest=manifest,
                  run_directory=rel, timeout_s=timeout, started_utc=datetime.now(timezone.utc).isoformat(),
                  qemu_sha256=qemu_hash, firmware_sha256=original_firmware, snapshot_sha256=snapshots,
                  qemu_version=subprocess.check_output([qemu, "--version"], env=env, text=True, timeout=10).strip())
    control = None
    with ExitStack() as stack:
        upstream = (stack.enter_context(slirp.silent_resolver(directory, parent_namespaces))
                    if case == SLIRP_TIMEOUT else None)
        scripted = (stack.enter_context(slirp.scripted_resolver(directory, parent_namespaces, ISOLATED[case], timeout))
                    if case in SCRIPTED else None)
        simulation = None
        if case == INTERNET and os.environ.get("NOS_N02_INTERNET_SIMULATION") == "1":
            simulation = stack.enter_context(slirp.internet_simulation(directory, parent_namespaces, timeout))
            report.update(simulation=True, scope="SIMULATION, not N02 evidence: " + report["scope"])
        elif case == INTERNET:
            report["egress_probes"] = internet_gate(directory)
        peer = stack.enter_context(slirp.SlirpOracle(timeout) if case in SLIRP_CASES else Peer(timeout=timeout, case=case))
        command += slirp.arguments(f"{rel}/slirp.pcap") if case in SLIRP_CASES else network_arguments(peer.port)
        begin = time.monotonic()
        if case == "link":
            control = LinkHandshake(peer.machine, directory, begin + timeout)
        elif case == SLIRP_LINK:
            control = SlirpLinkHandshake(scripted, peer, directory, begin + timeout)
        try:
            rc, stdout_raw, stderr_raw, timed_out, output_overflow = execute_native(
                command, env, timeout=timeout, on_poll=control)
        finally:
            if control is not None:
                control.close()
        report.update(command=qemu_report_command(command), duration_s=time.monotonic() - begin, raw_qemu_exit=rc,
                      timed_out=timed_out, output_overflow=output_overflow,
                      stdout_sha256=hashlib.sha256(stdout_raw).hexdigest(), stderr_sha256=hashlib.sha256(stderr_raw).hexdigest(),
                      stdout_bytes=len(stdout_raw), stderr_bytes=len(stderr_raw))
        upstream_queries = slirp.upstream_queries(upstream) if upstream is not None else None
        scripted_log = scripted.finish() if scripted is not None else None
        simulation_log = simulation.finish() if simulation is not None else None
    evidence = peer.finish()
    if scripted_log is not None:
        evidence["scripted_resolver"] = scripted_log
    if simulation_log is not None:
        evidence["internet_simulation"] = simulation_log
    if upstream_queries is not None:
        evidence["silent_upstream_queries"] = upstream_queries
    publish_json(directory / "network-peer.json", evidence)
    report["peer"] = evidence
    if case in SLIRP_CASES:
        try:
            capture = private_path(directory / "slirp.pcap", regular=True)
            report.update(wire=slirp.parse_pcap(capture), pcap_sha256=sha256(capture))
        except (ValueError, OSError) as error:
            report["wire"] = dict(error=report_error(error, build=BUILD))
    if control is not None:
        report["link_control"] = control.evidence()
    try:
        stdout, stderr = record_streams(directory, stdout_raw, stderr_raw)
        report.update(stdout=stdout, stderr=stderr)
        if output_overflow:
            raise ValueError("Native output exceeded bounded pipe storage")
        report["observed"] = evaluate(report, evidence, case, report.get("link_control"))
        if load_json(private_path(directory / "network-peer.json", regular=True)) != evidence:
            raise ValueError("Stored peer transcript differs from actual server bytes")
        check_esp(directory / "esp", manifest)
        if {name: sha256(private_path(directory / name, regular=True)) for name in snapshots} != snapshots:
            raise ValueError("Immutable firmware/ESP snapshot changed during run")
        if {"code": sha256(code), "vars_template": sha256(variables)} != original_firmware or sha256(Path(qemu)) != qemu_hash:
            raise ValueError("QEMU or original firmware changed during run")
        if validate_build(frozen, feature) != manifest or source_hash() != frozen:
            raise ValueError("Source/build/user artifacts changed during run")
        report.update(passed=True, network_dhcp_gate=True)
    except (ValueError, KeyError, TypeError, OSError) as error:
        report.update(error=report_error(error, build=BUILD), network_dhcp_gate=False)
    publish_json(directory / "result.json", report)
    publish_json(BUILD / SUMMARIES[case], report)
    print(f"N02 native DHCP ({case}) passed={report['passed']} raw={rc} duration={report['duration_s']:.3f}s {rel}")
    if "error" in report:
        print(report["error"])
    return report


def require_user_namespace():
    """Refuse distinctly when the host forbids unprivileged user namespaces
    (for example Ubuntu's kernel.apparmor_restrict_unprivileged_userns=1)."""
    probe = subprocess.run(["unshare", "--user", "--map-root-user", "--net", "--mount", "true"],
                           capture_output=True, text=True, timeout=10, check=False)
    if probe.returncode != 0:
        raise RuntimeError("user namespace unavailable: " + (probe.stderr.strip() or f"exit {probe.returncode}"))


def run_isolated(case, timeout, frozen):
    require_user_namespace()
    # The child becomes PID 1. Killing the child also removes its resolver and
    # QEMU if the outer deadline or a signal interrupts the harness.
    command = [
        "unshare", "--user", "--map-root-user", "--net", "--mount", "--propagation", "private",
        "--pid", "--fork", "--kill-child", "--", sys.executable, "-B", "-c",
        "import sys\nfrom run_network_dhcp import run_network_dhcp\n"
        "result = run_network_dhcp(timeout=int(sys.argv[2]), frozen=sys.argv[3], "
        "case=sys.argv[1], parent_namespaces=sys.argv[4:])\nsys.exit(0 if result['passed'] else 1)",
        case, str(timeout), frozen, *slirp.namespace_ids(),
    ]
    return subprocess.run(command, cwd=Path(__file__).parent, timeout=timeout + 20, check=False).returncode


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--timeout", type=int, default=90, help="host timeout seconds (default 90)")
    parser.add_argument("--no-build", action="store_true", help="require an existing source-matching build")
    parser.add_argument("--case", choices=tuple(CASES), default="dhcp",
                        help="dhcp: DHCPNAK withdrawal (default); link: QMP link down/up withdrawal; "
                             "route: dhcp with 192.0.2.1 off-link behind the DHCP router; "
                             "slirp: one lease, real DNS and HTTP through QEMU's libslirp router; "
                             "slirp-timeout: isolated DNS timeout with a live positive answer and HTTP control; "
                             "slirp-truncated: isolated malformed then truncated reply (ServerFailure); "
                             "slirp-stale: isolated late reply to a timed-out query is never accepted; "
                             "slirp-internet: one GET to 1.1.1.1:80 inside the default-deny egress namespace")
    args = parser.parse_args(argv)
    feature = CASES[args.case]
    # The stable summary never outlives a newer attempt; each run keeps its own run directory.
    summary = BUILD / SUMMARIES[args.case]
    private_path(BUILD).mkdir(parents=True, exist_ok=True)
    failure = dict(schema_version=1, passed=False, case=args.case, kernel_feature=feature, network_dhcp_gate=False,
                   error="N02 build/run did not complete")
    publish_json(summary, failure)
    try:
        if not args.no_build:
            from build import build, ensure_lockfile
            ensure_lockfile()
        # Fingerprint before the build, so the post-run check compares against the build-start source.
        frozen = source_hash()
        if not args.no_build:
            build(None, feature, feature)
        if args.case in ISOLATED or (args.case == INTERNET and os.environ.get("NOS_N02_INTERNET_SIMULATION") == "1"):
            return run_isolated(args.case, args.timeout, frozen)
        # The dhcp call keeps its original signature.
        extra = {"case": args.case} if args.case != "dhcp" else {}
        return 0 if run_network_dhcp(timeout=args.timeout, frozen=frozen, **extra)["passed"] else 1
    except BaseException as error:
        failure["error"] = report_error(error, build=BUILD)
        publish_json(summary, failure)
        raise


if __name__ == "__main__":
    raise SystemExit(main())
