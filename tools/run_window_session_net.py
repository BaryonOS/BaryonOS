#!/usr/bin/env python3
"""FR-N01 Friday-candidate boot smoke: the product window session with the
resident ring-3 network service (kernel feature native-window-session-net).

QEMU user networking (libslirp, IPv6 off) is the DHCP server and router. The
harness re-executes itself as PID 1 of a private user, network and mount
namespace that holds only loopback, so nothing the guest sends can leave the
host; libslirp runs with restrict=off only because restrict=on omits the
router and DNS options from its DHCP replies. The gate is the kernel's
read-only NET:STATUS record carrying the libslirp lease (10.0.2.15/24 via
10.0.2.2) while the window session is up. The product session has no scripted end, so the runner stops QEMU after
the markers: this is a boot smoke with kernel markers, not an exit-33 gate,
an app network path, internet reachability or physical-hardware evidence.

`--case resolve` and `--case link` (C4, TEST kernel features
test-window-session-net-resolve and -link) boot the same window session, but
the service runs its N02 client profile and two IPC-only clients share the
image. libslirp uses the N02 address plan of tools/network_slirp_oracle.py
(192.0.2.0/24, its built-in DNS forwarder at 192.0.2.3) and forwards DNS to
the N02 scripted resolver on a loopback alias, so nothing leaves the
namespace. resolve: app A resolves example.com once and gets NotFound twice
for missing.invalid, each from its own wire query (the fixture NXDOMAIN has no SOA, so it is not
cacheable); app B has no UDP/53 grant and is
refused; nothing else is exchanged. link: the N02 box 6 case (client mode 12):
one QMP set_link down/up after app B's one HTTP exchange; the service
withdraws the lease (the status record drops address and router), libslirp
leases again and app A resolves afresh. Both end with the kernel's own
WINDOWNET:CASE:PASS and raw QEMU exit 33; they are TEST profiles, not the
product image.

`--case product-link` and `--case no-nic` boot the product image itself
(native-window-session-net, -apps or -release only) and, like the default case, end
with a runner stop of a still-running session. product-link: after the first
libslirp lease, one QMP set_link off, the withdrawn status record (address,
router and prefix 0, WITHDRAWALS 1), set_link on and the re-lease (LEASES 2);
the service follows the carrier through syscall 0x74 (FR-R02 link cycle,
one cycle only). no-nic: QEMU without any NIC (`-nic none`); the service must
degrade instead of exiting (B C2 on #998): only the all-zero NIC=0 status
record, no failure marker and QEMU still running after a 10 s settle.

`--case product-link-outage` pilots one 60 s outage. `--case product-link-cadence`
drives 513 such outages in 30-minute slots in one boot (over 256 hours).
Both require DHCP recovery after every outage. Neither runs the complete
FR-R02 workload or its scheduled reboots.

`--case relink` (#1198 part D, TEST kernel feature test-window-session-net-relink:
the product net profile with the fault-injection compositor) is runner-stopped
like the default case. Once the shell showed a settings reply, one QMP F12
makes the compositor execute ud2 (FAULT_SLOT 4, vector 6); init rebuilds the
group (RESTART_GENERATION 2) and the kernel relinks the surviving settings
service to the new compositor, which must show the service record again from a
new GET without any input. It is not the product image.

`--case settings-corrupt` and `--case settings-fallback` (#1198 recovery) boot
the product image on a host-seeded v4 disk whose domain-2 settings records are
damaged (run_settings.damaged). corrupt: the shell shows the service defaults;
the ordinary-UI Motion change is refused and reported as not saved (NOT_SAVED).
fallback: the older valid copy is shown without input. Both are runner-stopped
and require the stopped disk to equal the seed byte for byte.

`--case settings-unavailable` boots the product image on a seeded disk whose only
domain-2 settings record sits in a chunk that fails its volume checksum, so the
service cannot read the medium: the shell reports UNAVAILABLE (no record and no
defaults shown as saved) without input, and the stopped disk equals the seed.
`--case settings-full` boots the product image with two valid settings records
and all private domain-2 chunks allocated. Motion must be reported as not saved.
A cold boot without input must show the newest committed record. Neither boot
may change the disk. The host fills the remaining objects in this pool.
`--case settings-write-fail` (TEST kernel feature
test-window-session-net-settings-fault: the product net profile whose settings
service fails its first volume COMMIT with Io before sending it, after BEGIN and
APPEND) seeds one valid record and leftovers in a free chunk of that domain, which
the start must wipe; in a second such chunk one sector cannot be
read, and the start must wipe up to it, although this kernel lets each reset of the
disk take five ticks. Boot 1: the ordinary-UI Motion change is refused
(SERVING 2 marks the injected fault) and reported as not saved; the domain-2
slots on the stopped disk still decode to the seed bytes. Boot 2 (cold, same
disk, no input) shows the old record and writes nothing. It is not the product image.
"""
from __future__ import annotations
import argparse
from contextlib import ExitStack
from copy import deepcopy
import hashlib
import json
import math
from pathlib import Path
import os
import re
import shutil
import socket
import stat
import subprocess
import sys
import threading
import time
import uuid

from common import BUILD, environment, firmware, qemu_accel, qemu_machine, sha256, source_hash, tpm_args
from gate_contract import PAGE_PROTECTIONS
from evidence_paths import build_reference, report_error
from run_fpu import private_path, publish, publish_json, load_json
from run_system import check_esp, check_image
import incident_log
import volume_disk
import network_slirp_oracle as slirp
from product_serial import normalise_serial
from run_net_link import LinkControl, check_qmp
import run_settings
from run_graphics import ppm
from run_network_dhcp import (SLIRP_LINK, LinkHandshake, SlirpLinkHandshake, evaluate_scripted,
                              require_user_namespace)

# The release profile includes the resident service from -net.
FEATURES = ("native-window-session-net", "native-window-session-release")
# C4 TEST cases: each accepts only its own kernel feature; client mode at startup word 104.
# #1043: 513 complete cycles cross the historical 1024-edge lifetime limit.
TIMED_LINK = {"product-link-outage": 1, "product-link-cadence": 513}
OUTAGE_S, PERIOD_S = 60, 1800
# Fail a missed slot rather than catching up. Allow four host polls for QMP completion.
LATE_S = 1
LINK_CYCLES = {"product-link": 1, "product-link-sustained": 513, **TIMED_LINK}
BURST = "product-link-burst"
BURST_LIMIT = 2048
CASES = {"default": FEATURES, **dict.fromkeys((*LINK_CYCLES, BURST), FEATURES), "no-nic": FEATURES,
         "resolve": ("test-window-session-net-resolve",), "link": ("test-window-session-net-link",),
         "relink": ("test-window-session-net-relink",),
         "settings-corrupt": FEATURES, "settings-fallback": FEATURES, "settings-unavailable": FEATURES,
         "settings-full": FEATURES, "settings-write-fail": ("test-window-session-net-settings-fault",)}
# ADR-SERVICE-RECOVERY-20261222: faults of window_faults.rs ("SLOT KIND TICK COUNT"), and how often the
# kernel replaces the network service (slot 8) and the display group (slot 4). Past three the service stays off.
# A loop is only printed (window_silence.rs), not stored, and not for the app in slot 3.
RECOVERY = {"service-fault": ("8 1 2000 1", 1, 0), "service-exit": ("8 0 2000 1", 1, 0),
            "storage-start-hang": ("2 2 0 1", 0, 0),
            "service-device": ("8 3 2000 1", 1, 0),
            # The service ends while its first request for random data is pending (#1581).
            "service-random": ("8 5 0 1", 1, 0),
            "service-limit": ("8 1 2000 9", 3, 0), "service-and-display": ("8 1 2000 1;4 1 2000 1", 1, 1),
            "service-hang": ("8 2 2000 1;3 2 2000 1", 0, 0),
            "display-app-hang": ("7 2 900 1;4 1 2000 1", 0, 1),
            "start-app-hang": ("3 2 1 1;4 1 2000 1", 0, 1),
            "source-fault": ("5 1 2000 1", 0, 1), "source-exit": ("5 0 2000 1", 0, 1),
            "policy-fault": ("6 1 2000 1", 0, 1), "policy-exit": ("6 0 2000 1", 0, 1),
            # The policy of the new group fails at its first turn, so before that group is ready.
            "source-and-policy": ("5 1 2000 1;6 9 2000 1", 0, 2),
            # The storage service (slot 2): Files, init, Sheets and the settings service go on with the next one.
            "storage-fault": ("2 1 2000 1", 1, 0), "storage-exit": ("2 0 2000 1", 1, 0),
            "storage-limit": ("2 1 2000 9", 3, 0), "storage-and-display": ("2 1 2000 1;4 1 2000 1", 1, 1),
            # Files ends before the storage service.
            "storage-without-files": ("3 1 1500 1;2 1 2500 1", 1, 0),
            # The network service ends, and the storage service during the first disk write about that.
            "storage-write": ("8 1 2000 1;2 5 0 1", 2, 0),
            # Every new group fails before it is ready. Past three init ends the session.
            "display-limit": ("5 1 2000 9", 0, 3)}
def recovery_slots(case: str) -> list[int]:
    """The services that the case replaces, in order: storage or the network."""
    if case == "storage-write":
        return [8, 2]
    return [2 if case.startswith("storage-") else 8] * RECOVERY[case][1]


# The apps that rebind to the last display group, one bit each: Files, Calculator, Photos, Sheets and
# Diagnostics. One that loops does not.
REBOUND = {**dict.fromkeys(RECOVERY, 31), "display-app-hang": 29, "start-app-hang": 30}
CASES.update(dict.fromkeys(RECOVERY, ("test-window-session-net-recovery",)))
# Below the 0.64 seconds after which the kernel stops the source (TIMEOUT in keyring.rs). The service
# waits 2.56 seconds for the requests of other processes, which are held too.
RANDOM_HOLD_S = 0.3
CHOSEN, FAULT = rb"RECOVERY:T0:0*8\r?$", rb"WINDOW:FAULT_SLOT:0*8\r?$"
# Product-image cases: runner-stopped while the session still runs.
PRODUCT = ("default", *LINK_CYCLES, BURST, "no-nic")
# #1198 recovery on a seeded domain-2 store. "settings-reopen" is boot 2 only.
PRODUCT_SETTINGS = ("settings-corrupt", "settings-fallback", "settings-unavailable", "settings-full")
SETTINGS_CASES = (*PRODUCT_SETTINGS, "settings-write-fail")
SETTINGS_RESTART = ("settings-full", "settings-write-fail")
# Runner-stopped like PRODUCT, but on a TEST image or a seeded disk.
STOPPED = (*PRODUCT, "relink", *SETTINGS_CASES, *RECOVERY)
MODES = {"resolve": 16, "link": 12}
# #1209 slice 1: product and recovery images carry the adaptive loader; other TEST cases keep the fixed one.
LOADER = "desktop-product"
TEST_LOADER = "desktop-mode"
SERIAL_LIMIT = 4 * 1024 * 1024
# libslirp defaults: 10.0.2.0/24, router 10.0.2.2, first lease 10.0.2.15.
EXPECTED = {"NIC": 1, "IPV4": 0x0A00020F, "GATEWAY": 0x0A000202, "PREFIX": 24, "LEASES": 1, "WITHDRAWALS": 0}
NETWORK = ["-fw_cfg", "name=opt/org.tianocore/VirtioNetSupport,string=no",
           "-fw_cfg", "name=opt/org.tianocore/IPv4Support,string=no",
           "-fw_cfg", "name=opt/org.tianocore/IPv6Support,string=no",
           "-netdev", "user,id=net0,restrict=off,ipv6=off",
           "-device", "virtio-net-pci,netdev=net0,id=net,addr=0x7,disable-legacy=on,mac=02:00:00:00:00:07,romfile="]
# Any subsystem failure marker (WINDOW, NET, KEYRING, M1, M5, ...), not only the network ones (B C1).
# The settings service answered the compositor, so the volume mounted (#1198):
# without it a volume that never mounts would still pass the boot smoke.
# The loader's selected display mode, as the kernel reports it after the boot
# handoff; desktop-mode falls back to 800x600 only when the display lacks
# 1280x720, which this gate must never accept silently.
# Matched per line: a line from another CPU may fall between the two.
DISPLAY_WIDTH = re.compile(rb"WINDOW:DISPLAY:WIDTH:([0-9]{20})\r?\n")
DISPLAY_HEIGHT = re.compile(rb"WINDOW:DISPLAY:HEIGHT:([0-9]{20})\r?\n")
PRODUCT_DISPLAY_MODE = (1280, 720)
# #1209 slice 1: QEMU VGA memory (MiB) pins which modes OVMF offers the adaptive
# product loader, and so the one mode each leg must see. 4 is the VM-FR shape.
DISPLAY_MEMORY = {4: PRODUCT_DISPLAY_MODE, 16: (1920, 1080), 2: (800, 600)}
SCALE = re.compile(rb"WINDOW:SCALE:([0-9]{20})\r?\n")
SETTINGS_SERVED = re.compile(rb"^WINDOW:SETTINGS:SERVING:0*1\n(?:.*\n)*?WINDOW:SETTINGS:SERVED:0*[1-9][0-9]*\n", re.M)
FAILURE = re.compile(rb"\b[A-Z][A-Z0-9_]*:FAIL\b[:A-Z0-9_]*|PANIC|panicked")
# After the first lease record the session must keep running this long, failure-free (B C1).
SETTLE_S = 5.0
# Opt-in machine shapes. "default" is the shape of the gates, with the page protections of a processor of today;
# "vm-fr" is the VM-FR CPU and machine (docs/FULL-TEST-RELEASE.md) at 2 GiB, which fits a
# standard hosted runner. shortcut: 8 GiB only once hosted runs show it fits reliably.
SHAPES = {"default": None, "vm-fr": ("pc-q35-8.2", "Nehalem-v1", "2048M")}
TPMS = ("none", "swtpm-crb", "swtpm12-crb")  # swtpm12-crb: TPM 1.2 behind CRB, a negative case
TPM_OUTCOME = re.compile(rb"^TPMCRB:(ABSENT|READY|UNAVAILABLE:[A-Z0-9_]+)$", re.M)
TPM_FAMILY = b"TPMCRB:FAMILY:%020d\n" % 0x322E3000  # "2.0"


def report_name(case: str, shape: str = "default", tpm: str = "none", display_memory: int = 4) -> str:
    """Default options keep today's names; other shapes never overwrite the gate's report."""
    parts = [part for part in (case, shape, tpm, "" if display_memory == 4 else f"vgamem{display_memory}")
             if part not in ("default", "none", "")]
    return "window-session-net" + "".join(f"-{part}" for part in parts) + "-report.json"


def machine_args(shape: str) -> list[str]:
    machine, cpu, memory = SHAPES[shape] or (qemu_machine(), "qemu64" + PAGE_PROTECTIONS, "256M")
    return ["-machine", machine, "-accel", qemu_accel(), "-cpu", cpu, "-smp", "1", "-m", memory]


# no-nic: the degraded service must keep the session alive this long after the NIC=0 record.
NO_NIC_SETTLE_S = 10.0
# product-link: the first lease, its withdrawal at the down edge, the re-lease after the up edge.
PRODUCT_WITHDRAWN = dict(EXPECTED, IPV4=0, GATEWAY=0, PREFIX=0, WITHDRAWALS=1)
PRODUCT_LINK = [EXPECTED, PRODUCT_WITHDRAWN, dict(EXPECTED, LEASES=2, WITHDRAWALS=1)]
# What the display shows (`State` in window-session/src/network.rs): connected, no cable,
# waiting for an address, connected.
PRODUCT_LINK_SHOWN = [6, 4, 5, 6]
NO_NIC_SHOWN, STOPPED_SHOWN = 3, 2
def display_states(serial: bytes) -> list[int]:
    return [int(state) for state in re.findall(rb"^NET:SHOWN:([0-9]{20})\r?$", serial, re.M)]
# no-nic: no NIC at all, so the kernel's broker is offline and nothing is ever leased.
NO_NIC = dict.fromkeys(EXPECTED, 0)
# N02 address plan (network_slirp_oracle.arguments): lease .15, router .1.
SLIRP_LEASE = {"NIC": 1, "IPV4": 0xC000020F, "GATEWAY": 0xC0000201, "PREFIX": 24, "LEASES": 1, "WITHDRAWALS": 0}
WITHDRAWN = {"NIC": 1, "IPV4": 0, "GATEWAY": 0, "PREFIX": 0, "LEASES": 1, "WITHDRAWALS": 1}
LEASED = {"resolve": [SLIRP_LEASE], "link": [SLIRP_LEASE, WITHDRAWN, dict(SLIRP_LEASE, LEASES=2, WITHDRAWALS=1)]}
OFFSETS = (240, 400, 408, 416, 424, 432, 440, 448, 456, 464, 472, 480, 488, 496, 504, 512, 520, 528,
           536, 544, 552, 560, 568, 576, 584, 592, 600, 608, 616, 624, 632, 640, 648, 656, 664)
FIELD = re.compile(rb"WINDOWNET:(SERVICE|APP_A|APP_B):([0-9]{20}):([0-9]{20})\n")
END = b"WINDOWNET:CASE:PASS\nM1:PASS\n"
# relink: the compositor slot, ud2's vector, and the record its shell shows from the
# empty disposable volume: service defaults with SHOWN|DEFAULTED (window-session settings::REPORT).
RELINK_SLOT, RELINK_VECTOR, RELINK_GENERATION = 4, 6, 2
SHOWN, DEFAULTED, NOT_SAVED, UNAVAILABLE = 1 << 56, 1 << 57, 1 << 58, 1 << 59
RELINK_SHOWN = run_settings.settings_value(0, True, 100) | SHOWN | DEFAULTED
RELINK_LINE = re.compile(rb"(WINDOW:(?:SETTINGS:)?[A-Z_]+):([0-9]{1,20})")
# Settings recovery (window-session settings::REPORT flags). settings-corrupt: the only
# domain-2 record fails its digest, so the service reports DEFAULTED; the ordinary-UI
# Motion change is refused (FAILED: corrupt storage is never reformatted) and the shell
# adds NOT_SAVED. settings-fallback: the newer copy fails its digest and the older valid
# record (Light, reduced motion off) is shown without input.
SETTINGS_DARK = run_settings.settings_value(2, False, 100)
SETTINGS_OLDER = run_settings.settings_value(1, False, 100)
# settings-unavailable: the service answered UNAVAILABLE (the record's chunk fails the volume
# checksum). Both restart cases add NOT_SAVED on refusal, then show the same record without input.
SETTINGS_SHOWN = {"settings-corrupt": [RELINK_SHOWN, RELINK_SHOWN | NOT_SAVED],
                  "settings-fallback": [SETTINGS_OLDER | SHOWN],
                  "settings-unavailable": [UNAVAILABLE],
                  **{case: [SETTINGS_OLDER | SHOWN, SETTINGS_OLDER | SHOWN | NOT_SAVED] for case in SETTINGS_RESTART},
                  "settings-reopen": [SETTINGS_OLDER | SHOWN]}
# The record after which the Motion input is sent; WINDOW:SETTINGS:SERVING values (deduplicated).
SETTINGS_INPUT = {case: SETTINGS_SHOWN[case][0] for case in ("settings-corrupt", *SETTINGS_RESTART)}
SERVING_FAULT = 2


# The last chunk of the system domain, which no record in settings-write-fail uses.
_FREE = (volume_disk.FIRST + volume_disk.DATA_START + max(volume_disk.pool(volume_disk.SYSTEM_DOMAIN)) * volume_disk.CHUNK_SECTORS) * 512
LEFTOVER = slice(_FREE, _FREE + volume_disk.CHUNK)
# The chunk before it, equally free, has one sector that cannot be read: the start wipes up to there.
UNREADABLE = slice(_FREE - volume_disk.CHUNK, _FREE)
UNREADABLE_AT = 3 * 512
VOLUME_DRIVE = "if=none,id=volume,format=raw,cache=writeback,file=volume.img"


def settings_seed(case: str) -> bytes:
    """Disposable v4 volume for the requested domain-2 recovery case."""
    first, second = run_settings.SLOT_OBJECTS_SYSTEM
    encode, damaged = run_settings.encode_record, run_settings.damaged
    if case == "settings-corrupt":
        return run_settings.system_image((first, damaged(encode(1, SETTINGS_DARK, None))))
    if case == "settings-full":
        # A/B alone cannot fill the pool. Each other domain-2 object consumes one private chunk.
        v = volume_disk
        image = run_settings.system_image((first, encode(1, SETTINGS_DARK, None)),
                                          (second, encode(2, SETTINGS_OLDER, SETTINGS_DARK)),
                                          *((obj, v.fixture(obj, 1, 1)) for obj in range(second + 1, v.ALL_OBJECTS)))
        state = v.analyse(image, run_settings.SLOT_OBJECTS_SYSTEM, v.VOLUME_SECTORS_V4)
        used = {chunk for obj in state["objects"][first:] for version in obj["versions"]
                for chunk in version["chunks"]}
        if used != set(v.pool(v.SYSTEM_DOMAIN)):
            raise ValueError("the private settings pool is not full")
        return image
    if case == "settings-write-fail":
        # An unfinished save left content in a free chunk; the start must wipe it.
        image = bytearray(run_settings.system_image((first, encode(1, SETTINGS_OLDER, None))))
        if any(image[UNREADABLE.start:LEFTOVER.stop]):
            raise ValueError("the last chunks of the system domain are not free")
        image[UNREADABLE] = image[LEFTOVER] = b"\xa5" * volume_disk.CHUNK
        return bytes(image)
    if case == "settings-unavailable":
        return unreadable(run_settings.system_image((first, encode(1, SETTINGS_OLDER, None))))
    return run_settings.system_image((first, encode(1, SETTINGS_OLDER, None)),
                                     (second, damaged(encode(2, SETTINGS_DARK, SETTINGS_OLDER))))


def unreadable(image: bytes) -> bytes:
    """Flip one byte of the first domain-2 data chunk (where system_image puts the
    first settings record) without repairing any volume checksum: the volume
    service then refuses the READ, which is not a settings-level digest failure."""
    v = volume_disk
    at = (v.FIRST + v.DATA_START + v.CHUNKS * v.CHUNK_SECTORS) * v.SECTOR
    if image[at:at + 8] != run_settings.MAGIC:
        raise ValueError("no settings record at the first domain-2 chunk")
    data = bytearray(image)
    data[at + 16] ^= 0x01
    return bytes(data)


def settings_slots(image: bytes) -> list[bytes]:
    """The two domain-2 settings slots of a stopped disk, by the volume oracle."""
    state = volume_disk.analyse(image, frozenset(run_settings.SLOT_OBJECTS_SYSTEM), volume_disk.VOLUME_SECTORS_V4)
    return [run_settings.slot_bytes(state, obj) for obj in run_settings.SLOT_OBJECTS_SYSTEM]


def settings_order(case: str, serial: bytes, control: dict | None) -> None:
    """The shell shows exactly the expected records in order, the service keeps
    serving and never ends, and an input case answers the input's SET and its
    resync GET (SERVED +2 after the record was shown). SERVING 2 appears exactly
    in settings-write-fail: the TEST-only COMMIT fault fired once."""
    lines = normalise_serial(serial).split(b"\n")[:-1]
    marks = [(m[1].decode(), int(m[2])) for line in lines if (m := RELINK_LINE.fullmatch(line))]
    names = {name for name, _ in marks}
    if names & {"WINDOW:SETTINGS:ENDED", "WINDOW:FAULT_SLOT", "WINDOW:EXIT_SLOT", "WINDOW:INVALID_RETURN_SLOT",
                "WINDOW:RESTART_GENERATION"}:
        raise ValueError("a session process ended or restarted")
    shown = []
    served, before = 0, None
    serving = []
    expected_service = [1, SERVING_FAULT] if case == "settings-write-fail" else [1]
    for name, value in marks:
        if name == "WINDOW:SETTINGS:SERVING":
            # Ignore initial zeros only. A later zero means the service stopped.
            if (value or serving) and (not serving or serving[-1] != value):
                serving.append(value)
        elif name == "WINDOW:SETTINGS:SERVED":
            if value < served:
                raise ValueError("the settings service counter decreased")
            served = value
        elif name == "WINDOW:SETTINGS:SHOWN":
            # Initial zeros precede the first service reply. A later zero loses it.
            if not shown and value:
                if serving != [1] or not served:
                    raise ValueError("settings shown before the initial GET or after a fault")
                before = served
                shown.append(value)
            elif shown and value != shown[-1]:
                if serving != expected_service or served != before + 1:
                    raise ValueError("expected the refusal after SET and before resync")
                shown.append(value)
    if shown != SETTINGS_SHOWN[case]:
        raise ValueError(f"the shell showed {shown}, expected {SETTINGS_SHOWN[case]}")
    if serving != expected_service:
        raise ValueError(f"settings service SERVING {serving}")
    if case not in SETTINGS_INPUT:
        if control is not None:
            raise ValueError(f"{case} takes no input")
        return
    if before is None or served < before + 2:
        raise ValueError("the service did not answer the change and its resync")
    if not isinstance(control, dict) or [a.get("keys") for a in control.get("actions") or []] \
            != [list(run_settings.MOTION_KEYS)]:
        raise ValueError("no QMP evidence of the ordinary-UI Motion change")
    exchanges = [(e["request"].get("execute"), e["request"].get("arguments"), e["response"].get("return"))
                 for e in control.get("trace") or [] if e["request"].get("execute") != "screendump"]
    keys = [("send-key", {"keys": [{"type": "qcode", "data": key}], "hold-time": 30}, {})
            for key in run_settings.MOTION_KEYS]
    if exchanges != [("qmp_capabilities", None, {}), *keys]:
        raise ValueError("QMP trace differs from the Motion key path")
LINK_EVENTS = [b"NETLINK:EVENT:UP:%020d" % 1, b"NETLINK:EVENT:DOWN:%020d" % 2, b"NETLINK:EVENT:UP:%020d" % 3]


def serial_head(path: Path) -> bytes:
    """Read the bounded whole log; an oversized prefix cannot prove success."""
    if not path.exists():
        return b""
    with path.open("rb") as stream:
        serial = stream.read(SERIAL_LIMIT + 1)
    if len(serial) > SERIAL_LIMIT:
        raise ValueError("serial log exceeds size limit")
    return serial


class TimedSerial:
    """Keep the original verdict bound while leaving every RES sample on disk.

    The product prints a resource row per process every 10 seconds. Over 256
    hours these alone exceed SERIAL_LIMIT. Skip only complete numeric samples,
    incrementally while live and from byte zero for the post-stop verdict.
    """
    raw_limit = 96 * 1024 * 1024
    samples = re.compile(rb"^RES:\d+(?::\d+){6}\r?\n", re.MULTILINE)

    def __init__(self):
        self.offset = 0
        self.text = b""

    def __call__(self, path: Path) -> bytes:
        size = path.stat().st_size if path.exists() else 0
        if not self.offset <= size <= self.raw_limit:
            raise ValueError("timed serial log truncated or oversized")
        if size == self.offset:
            return self.text
        with path.open("rb") as stream:
            stream.seek(self.offset)
            chunk = stream.read(size - self.offset)
        # Re-read a partial final line on the next poll.
        end = chunk.rfind(b"\n") + 1
        self.offset += end
        self.text += self.samples.sub(b"", chunk[:end])
        if len(self.text) + len(chunk) - end > SERIAL_LIMIT:
            raise ValueError("serial log exceeds size limit")
        return self.text + chunk[end:]


def records(serial: bytes) -> list[dict[str, int]]:
    """Every complete NET:STATUS record, in order."""
    found = []
    for block in re.findall(rb"NET:STATUS:BEGIN\n(.*?)NET:STATUS:END\n", serial, re.S):
        fields = dict(re.findall(rb"NET:STATUS:([A-Z0-9_]+):(\d+)\n", block))
        found.append({k.decode(): int(v) for k, v in fields.items()})
    return found


def evaluate(serial: bytes) -> tuple[bool, str | None]:
    """Pass only with both manifests, no failure marker and exactly the expected lease.

    The kernel prints a record only when it changes, so any later lease-bearing
    record (a withdrawal or a different lease) is a change after the lease and fails.
    """
    failure = FAILURE.search(serial)
    if failure:
        return False, failure.group().decode(errors="replace")
    if b"WINDOW:MANIFEST:PASS\n" not in serial or b"NET:MANIFEST:PASS\n" not in serial:
        return False, "missing manifest marker"
    leased = [r for r in records(serial) if r.get("LEASES", 0) > 0]
    if not leased:
        return False, "no lease record"
    if leased != [EXPECTED]:
        return False, f"unexpected lease records {leased}"
    return True, None


def timed_status(edge: int) -> dict:
    cycles, down = divmod(edge, 2)
    return dict(PRODUCT_WITHDRAWN if down else EXPECTED, LEASES=cycles + 1, WITHDRAWALS=cycles + down)


def check_cadence(actions: list, edges: int) -> None:
    """Replay the host's monotonic QMP completion times against the first down."""
    if len(actions) != edges:
        raise ValueError("missing timed link actions")
    for i, action in enumerate(actions):
        when = action["completed_s"]
        if (action["up"] is not bool(i % 2) or type(when) is not float or not math.isfinite(when)
                or when < 0):
            raise ValueError("invalid timed link action")
        due = (actions[i - 1]["completed_s"] + OUTAGE_S if i % 2
               else actions[0]["completed_s"] + i // 2 * PERIOD_S)
        if not 0 <= round(when - due, 3) <= LATE_S:
            raise ValueError(f"link action {i} outside its slot")


def link_order(serial: bytes, edges: int = 2, *, exhausted: bool = False, timed: bool = False) -> None:
    """Bind the lease changes to the carrier epochs actually observed by the service."""
    blocks = [m.start() for m in re.finditer(rb"NET:STATUS:BEGIN\n", serial)]
    starts = [at for at, r in zip(blocks, records(serial)) if r.get("LEASES", 0) > 0]
    if edges == 2 and not timed:
        events = list(re.finditer(rb"^NETLINK:EVENT:.*$", serial, re.M))
        if [event[0] for event in events] != LINK_EVENTS:
            raise ValueError("kernel link events differ from one down/up cycle")
        if not starts[0] < events[1].start() < starts[1] < events[2].start() < starts[2]:
            raise ValueError("status records and link edges are out of order")
        return
    observed = list(re.finditer(rb"^NETLINK:(?:EVENT|QUERY|EXHAUSTED):.*$", serial, re.M))
    expected = [b"NETLINK:%s:%s:%020d" % (kind, b"UP" if n % 2 else b"DOWN", n)
                for n in range(1, edges + 2) for kind in (b"EVENT", b"QUERY")]
    if exhausted:
        expected.append(b"NETLINK:EXHAUSTED:%020d" % (edges + 1))
    if [m[0] for m in observed] != expected:
        raise ValueError("carrier events, queries or exhaustion differ from the requested sequence")
    if timed:
        if len(starts) != edges + 1 or any(
                not observed[2 * i + 1].start() < at < (observed[2 * i + 2].start() if i < edges else len(serial))
                for i, at in enumerate(starts)):
            raise ValueError("each timed link query must precede its own status change")
        return
    if not (observed[1].start() < starts[0] < observed[2].start()
            < observed[3].start() < starts[1] < observed[4].start()
            < observed[-1].start() < starts[2]):
        raise ValueError("lease change precedes the service observation or follows the next edge")


def relink_order(serial: bytes) -> None:
    """One compositor fault after the shell showed the service record, one group
    restart, then the surviving service serves the new compositor, whose shell
    shows that record again. Only lines after RESTART_GENERATION count for it."""
    lines = normalise_serial(serial).split(b"\n")[:-1]
    marks = [(i, m[1].decode(), int(m[2])) for i, line in enumerate(lines)
             if (m := RELINK_LINE.fullmatch(line))]

    def values(name, lo=0, hi=len(lines)):
        return [v for i, n, v in marks if n == "WINDOW:" + name and lo <= i < hi]

    def first(name, value):
        return next(i for i, n, v in marks if n == "WINDOW:" + name and v == value)

    if values("FAULT_SLOT") != [RELINK_SLOT] or values("FAULT_VECTOR") != [RELINK_VECTOR]:
        raise ValueError("expected exactly one compositor ud2 fault")
    if values("RESTART_GENERATION") != [RELINK_GENERATION]:
        raise ValueError("expected exactly one group restart")
    if values("EXIT_SLOT") or values("INVALID_RETURN_SLOT") or values("SETTINGS:ENDED"):
        raise ValueError("a process other than the compositor ended (the settings service must survive)")
    restart, fault = first("RESTART_GENERATION", RELINK_GENERATION), first("FAULT_SLOT", RELINK_SLOT)
    before, after = values("SETTINGS:SHOWN", 0, restart), values("SETTINGS:SHOWN", restart + 1)
    if not set(before) | set(after) <= {0, RELINK_SHOWN}:
        raise ValueError("a shell showed a record other than the service's")
    if RELINK_SHOWN not in before or first("SETTINGS:SHOWN", RELINK_SHOWN) > fault:
        raise ValueError("the fault preceded the first shown service record")
    if RELINK_SHOWN not in after:
        raise ValueError("the restarted compositor never showed the service record")
    served = values("SETTINGS:SERVED", 0, restart)
    if not served or max(values("SETTINGS:SERVED", restart + 1), default=0) <= served[-1]:
        raise ValueError("the service served no request after the restart")
    serving = values("SETTINGS:SERVING")
    if 1 not in serving or any(v != 1 for v in serving[serving.index(1):]) \
            or values("SETTINGS:SERVING", restart + 1) == []:
        raise ValueError("the settings service did not keep serving across the restart")


def check_fault(control: dict | None) -> None:
    """Exactly one runner F12 through the private QMP socket, nothing else."""
    if not isinstance(control, dict) or len(control.get("actions") or []) != 1:
        raise ValueError("no single QMP F12 evidence")
    trace = control.get("trace") or []
    exchanges = [(entry["request"].get("execute"), entry["request"].get("arguments"), entry["response"].get("return"))
                 for entry in trace]
    key = {"keys": [{"type": "qcode", "data": "f12"}], "hold-time": 1}
    if [e[0] for e in exchanges] != ["qmp_capabilities", "send-key"] or exchanges[1][1:] != (key, {}):
        raise ValueError("QMP trace differs from one F12")


def apps_ready(serial: bytes) -> bool:
    """The latest init snapshot must show all eight roles before settling."""
    if any(marker in serial for marker in (b"WINDOW:EXIT_SLOT:", b"WINDOW:FAULT_SLOT:",
                                           b"WINDOW:INVALID_RETURN_SLOT:")):
        return False
    begin = b"WINDOW:INIT:SNAPSHOT:BEGIN"
    end = b"WINDOW:INIT:SNAPSHOT:END"
    lines = normalise_serial(serial).split(b"\n")[:-1]
    if begin not in lines:
        return False
    start = len(lines) - 1 - lines[::-1].index(begin)
    # Never join a previous boot's lease or ready mask to a later boot.
    for marker in (b"WINDOW:MANIFEST:PASS", b"NET:MANIFEST:PASS"):
        if lines.count(marker) != 1 or lines.index(marker) >= start:
            return False
    if any(line in (b"BOOT:EBS_OK", b"KERNEL:ENTRY", b"BOOTINFO:OK") for line in lines[start:]):
        return False
    final = lines[start + 1:]
    if final.count(end) != 1:
        return False
    masks = [line for line in final[:final.index(end)] if line.startswith(b"WINDOW:INITMASK:")]
    return masks == [b"WINDOW:INITMASK:00000000000000000255"]


def storage_start_pending(serial: bytes) -> bool:
    """Closed, consistent startup snapshots; storage never became usable or off."""
    serial = normalise_serial(serial)
    if b"\x00" in serial or not serial.endswith(b"\n") or not apps_ready(serial):
        return False
    current, snapshots, started, previous_mask = None, [], False, 0
    fields = {"INIT_PID", "INITMASK", "INIT_STARTED", "STORAGE_STATE", "GENERATION", "RECOVERIES", "REBIND_ACKS"}
    for line in serial.split(b"\n")[:-1]:
        if line == b"WINDOW:INIT:SNAPSHOT:BEGIN":
            if current is not None:
                return False
            current = {}
        elif line == b"WINDOW:INIT:SNAPSHOT:END":
            if current is None or set(current) != fields:
                return False
            if (current["INIT_STARTED"] not in (0, 1) or current["STORAGE_STATE"] not in (0, 1)
                    or current["GENERATION"] != 1 or current["INIT_PID"] != 1
                    or current["RECOVERIES"] or current["REBIND_ACKS"]):
                return False
            if started and not current["INIT_STARTED"]:
                return False
            mask = current["INITMASK"]
            if mask > 255 or mask & previous_mask != previous_mask:
                return False
            previous_mask = mask
            if current["INIT_STARTED"]:
                # INIT queues GO after the three group roles (bits 5..7),
                # before the five apps acknowledge. Only the latest full mask
                # permits input; intermediate app acknowledgements are progress.
                if current["STORAGE_STATE"] != 1 or mask & 224 != 224:
                    return False
                started = True
            snapshots.append(current)
            current = None
        else:
            match = re.fullmatch(rb"WINDOW:([A-Z_]+):(\d{20})", line)
            if any(line.startswith(b"WINDOW:" + key.encode() + b":") for key in fields):
                if match is None:
                    return False
                key, value = match[1].decode(), int(match[2])
                if current is None or key in current or value >= 1 << 64:
                    return False
                current[key] = value
    return (current is None and bool(snapshots) and snapshots[-1]["INITMASK"] == 255
            and snapshots[-1]["INIT_STARTED"] == snapshots[-1]["STORAGE_STATE"] == 1)


def recovery_ui(serial: bytes) -> tuple[int, int] | None:
    """Complete TEST-only numeric observations; a partial line is not a new sample."""
    values = {}
    for line in normalise_serial(serial).split(b"\n")[:-1]:
        for label in (b"INPUT", b"DISPLAY_READY"):
            prefix = b"RECOVERY:" + label + b":"
            if not line.startswith(prefix):
                continue
            number = line[len(prefix):]
            if not re.fullmatch(rb"\d{20}", number) or int(number) >= 1 << 64:
                raise ValueError("malformed recovery UI observation")
            value = int(number)
            if label == b"DISPLAY_READY" and value not in (0, 1) or value < values.get(label, 0):
                raise ValueError("regressing recovery UI observation")
            values[label] = value
    return (values[b"INPUT"], values[b"DISPLAY_READY"]) if len(values) == 2 else None


def storage_start_hang(serial: bytes, control: dict | None) -> None:
    if not storage_start_pending(serial):
        raise ValueError("missing consistent started UI with pending storage")
    ui = recovery_ui(serial)
    if ui is None or ui[1] != 1:
        raise ValueError("no complete TEST display/input observations")
    def values(label):
        return [int(x) for x in re.findall(rb"^" + label + rb":(\d+)\r?$", serial, re.M)]
    if values(b"RECOVERY:PLAN") != [2] or values(b"RECOVERY:T0") != [2] or values(b"SERVICE:SILENT") != [2]:
        raise ValueError("missing unique first-turn storage hang and silent observation")
    if (first_ends(serial) or any(label in serial for label in (b"SERVICE:RESTART_", b"SERVICE:LIMIT:",
            b"WINDOW:RESTART_GENERATION:", b"WINDOW:VOLUME:HEAD:", b"PANIC", b"FAIL", b"WINDOW:INVALID_RETURN_SLOT:"))):
        raise ValueError("the pending storage or an app ended, became ready or restarted")
    first = re.search(rb"^WINDOW:INIT_STARTED:0*1\r?$", serial, re.M)
    if first is None or serial.index(b"RECOVERY:T0:") >= first.start():
        raise ValueError("storage hang did not precede startup")
    found = records(serial)
    if not found or found[-1] != EXPECTED or NO_NIC in found[found.index(EXPECTED):]:
        raise ValueError("the pending storage changed the network lease")
    if (not control or not control.get("responsive") or control.get("input_after", 0) <= control.get("input_before", 0)
            or not control.get("before_sha256") or not control.get("after_sha256")
            or control["before_sha256"] == control["after_sha256"] or control.get("input_after", 0) > ui[0]):
        raise ValueError("no local input and changed stable frame evidence")
    keys = [entry for entry in control.get("trace", []) if entry["request"].get("execute") == "send-key"]
    if (len(keys) != 1 or keys[0]["request"].get("arguments") != StartHangInput.KEY
            or any(entry["request"].get("execute") not in ("qmp_capabilities", "send-key", "screendump")
                   or entry["response"].get("return") != {} for entry in control["trace"])):
        raise ValueError("not exactly one acknowledged local F3")


def storage_start_image(image: bytes, feature: str) -> None:
    if image != volume_disk.empty_image_bytes(volume_disk.scope_for(feature)):
        raise ValueError("pending storage changed its volume or outside canaries")


def tpm_outcome(serial: bytes, tpm_option: str) -> None:
    """Exactly one TPM probe outcome, the one the attached device implies.

    The product degrades on an absent or unusable TPM (ADR-OWNER-BUILDER-20261216
    item 6), so ABSENT and UNAVAILABLE are passes only where the device explains them.
    """
    if b"TPMCRB:BOUNDS:PASS\n" not in serial or b"TPMCRB:MAPPING:PASS\n" not in serial:
        raise ValueError("missing TPM bounds or mapping check")
    outcomes = TPM_OUTCOME.findall(serial)
    if len(outcomes) != 1:
        raise ValueError(f"expected one TPM outcome, got {outcomes}")
    outcome = outcomes[0]
    # The kernel reports a family only for TPM 2.0, exactly once.
    family = serial.count(TPM_FAMILY)
    if tpm_option == "swtpm-crb":
        if outcome != b"READY" or family != 1 or serial.find(TPM_FAMILY) > serial.find(b"TPMCRB:READY\n"):
            raise ValueError(f"a TPM 2.0 is attached, but the probe reported {outcome!r}")
    elif b"TPMCRB:FAMILY:" in serial:
        raise ValueError(f"a TPM 2.0 family reported with --tpm {tpm_option}")
    elif tpm_option == "none":
        if outcome != b"ABSENT":
            raise ValueError(f"no TPM attached, but the probe reported {outcome!r}")
    elif tpm_option == "swtpm12-crb":
        if not outcome.startswith(b"UNAVAILABLE:"):
            raise ValueError(f"a TPM 1.2 is attached, but the probe reported {outcome!r}")
    else:
        raise ValueError(f"unknown TPM option {tpm_option!r}")


def first_ends(serial: bytes) -> list[int]:
    """The slots that ended, without the followers in a display group.

    After the first end of a group its input source or input policy can still run once,
    find its peer gone and exit, before the kernel replaces the group. A fault always counts.
    """
    ends, group_ended = [], False
    for label, value in re.findall(rb"^WINDOW:(RESTART_GENERATION|FAULT_SLOT|EXIT_SLOT):(\d+)\r?$", serial, re.MULTILINE):
        slot = int(value)
        if label == b"RESTART_GENERATION":
            group_ended = False
        elif not (group_ended and label == b"EXIT_SLOT" and slot in (5, 6)):
            ends.append(slot)
            group_ended = group_ended or slot in (4, 5, 6)
    return ends


def recovery_order(case: str, serial: bytes) -> None:
    """Each end of the service: the record goes to zero, then a new process gets a new lease."""
    plan, services, displays = RECOVERY[case]
    limit, hang = case in ("service-limit", "storage-limit"), case == "service-hang"
    slots, storage = recovery_slots(case), set(recovery_slots(case)) == {2}
    def numbers(label: bytes) -> list[int]:
        return [int(value) for value in re.findall(rb"^" + label + rb":(\d+)\r?$", serial, re.MULTILINE)]
    seen = {name: numbers(name.encode()) for name in
            ("SERVICE:RESTART_SLOT", "SERVICE:RESTART_EPOCH", "SERVICE:LIMIT", "SERVICE:SILENT",
             "WINDOW:RESTART_GENERATION")}
    wanted = {"SERVICE:RESTART_SLOT": slots,
              "SERVICE:RESTART_EPOCH": [slots[:at + 1].count(slot) + 1 for at, slot in enumerate(slots)],
              "SERVICE:LIMIT": slots[:1] * limit, "SERVICE:SILENT": [8] * hang,
              "WINDOW:RESTART_GENERATION": [*range(2, 2 + displays)]}
    if seen != wanted:
        raise ValueError(f"replacements {seen}, expected {wanted}")
    done = (numbers(b"WINDOW:RECOVERIES")[-1:], numbers(b"WINDOW:REBIND_ACKS")[-1:])
    if displays and done != ([displays], [REBOUND[case]]):
        raise ValueError(f"finished display replacements and apps on the last one: {done}")
    # Only what the plan ends may end first; the kernel ends the rest of the group.
    ended = sorted(first_ends(serial))
    planned = sorted(int(part.split()[0]) for part in plan.split(";") if int(part.split()[1]) & 7 < 2)
    if (displays or case == "storage-without-files") and ended != planned:
        raise ValueError(f"processes that ended {ended}, expected {planned}")
    stored = numbers(b"WINDOW:INCIDENTS:STORED")
    # Each next storage service ends at its first turn, so nothing of this can be stored.
    unstored = (services + limit) * (limit and storage)
    count = services + limit + displays - unstored
    if stored[-1:] != [count] * bool(stored or count) or numbers(b"WINDOW:INCIDENTS:LOST")[-1:] not in ([], [unstored]):
        raise ValueError(f"incidents stored {stored}")
    if hang:
        # Both loops ran and the app passed the limit too: it is left out, not unseen.
        loops = re.findall(rb"^RECOVERY:SILENT:(\d+):(\d+)\r?$", serial, re.MULTILINE)
        if (sorted(numbers(b"RECOVERY:T0")) != [3, 8]
                or max((int(ticks) for slot, ticks in loops if int(slot) == 3), default=0) < 100):
            raise ValueError(f"loops started in {numbers(b'RECOVERY:T0')}, longest {loops}")
    found = records(serial)
    if case == "service-random":
        # No random data, no search: the first service ends before any lease.
        if found[-1:] != [EXPECTED] or EXPECTED in records(serial[:serial.index(b"SERVICE:RESTART_SLOT:")]):
            raise ValueError(f"no lease after the replacement only in {found}")
        return
    if storage:
        # The network goes on as if nothing happened.
        if found[-1:] != [EXPECTED] or NO_NIC in found[found.index(EXPECTED):]:
            raise ValueError(f"the end of the storage service changed the lease: {found}")
        return
    if EXPECTED not in found or services and NO_NIC not in found[found.index(EXPECTED):]:
        raise ValueError(f"no lease followed by an ended service in {found}")
    if found[-1] != (NO_NIC if limit else EXPECTED):
        raise ValueError(f"last record {found[-1]}")
    if limit and display_states(serial)[-1:] != [STOPPED_SHOWN]:
        raise ValueError("the display does not name the service that stays off")


def recovery_log(case: str, image: bytes, serial: bytes) -> list[dict]:
    """The stopped disk holds one entry per service and kind of fault, with the time of the run."""
    if case == "storage-limit":
        if any(image[:volume_disk.VOLUME_SECTORS_V4 * 512]):
            raise ValueError("a disk that nobody used was written")
        return []
    entries = incident_log.read(image)
    limit = case in ("service-limit", "storage-limit")
    # After a device error the service ends by itself, so that it gets the device back.
    fault = "ProcessExit" if case in ("service-exit", "storage-exit", "service-device", "source-exit", "policy-exit") else "InvalidInstruction"
    services = [("ObjectStore" if slot == 2 else "Network", fault, "SuppressedByPolicy" if limit else "Restarted", 0 if limit else 1, 4 if limit else 1)
                for slot in sorted(set(recovery_slots(case)))]
    # The log names the process whose end took each group down: the first of its three.
    names = [{5: "Input", 6: "Policy"}.get(slot, "Compositor") for slot in first_ends(serial) if slot in (4, 5, 6)]
    # A loop is not stored: its limit is not measured yet (window_silence.rs).
    wanted = services + [
        (name, fault, "Restarted", attempt, 1) for attempt, name in enumerate(names, 1)]
    seen = [tuple(entry[key] for key in ("service", "fault", "outcome", "attempt", "count")) for entry in entries]
    if sorted(seen) != sorted(wanted):
        raise ValueError(f"incidents {seen}, expected {wanted}")
    if not all(time.time() - 900 < entry["first"] <= entry["last"] <= time.time() + 5 for entry in entries):
        raise ValueError(f"incident times {entries}")
    return entries


def guest_dhcp(path: Path) -> list[tuple[int, str | None, bool]]:
    """Each DHCP message of the guest: its type, the address it asks for, and whether it names a server."""
    data, at, sent = path.read_bytes(), 24, []
    while at + 16 <= len(data):
        length = int.from_bytes(data[at + 8:at + 12], "little")
        frame, at = data[at + 16:at + 16 + length], at + 16 + length
        # Ethernet, an IPv4 header without options, UDP from port 68 to 67, the DHCP cookie.
        if frame[12:15] == b"\x08\x00\x45" and frame[34:38] == b"\x00\x44\x00\x43" and frame[278:282] == b"\x63\x82\x53\x63":
            options = slirp._options(frame[42:])
            sent.append((options[53][0], socket.inet_ntoa(options[50]) if 50 in options else None, 54 in options))
    return sent


def resumed(case: str, sent: list[tuple[int, str | None, bool]]) -> None:
    """Only the first service searches. A replacement asks for the address of the one before it.

    In service-random the first service ends before it can search, so its replacement does."""
    address = socket.inet_ntoa(EXPECTED["IPV4"].to_bytes(4, "big"))
    # The replacements of service-limit end before they send anything.
    replacements = 0 if case in ("service-limit", "service-random") else recovery_slots(case).count(8)
    wanted = [(1, None, False), (3, address, True)] + [(3, address, False)] * replacements
    if sent != wanted:
        raise ValueError(f"DHCP messages of the guest {sent}, expected {wanted}")


def evaluate_product(case: str, serial: bytes, link_control: dict | None = None, *,
                     feature: str = FEATURES[0], tpm_option: str = "none",
                     display_memory: int = 4) -> tuple[bool, str | None]:
    """Product-image verdict before the settle. The runner adds the liveness rule."""
    if case == "display-limit":
        replaced = [int(value) for value in re.findall(rb"^WINDOW:RESTART_GENERATION:(\d+)\r?$", serial, re.MULTILINE)]
        failures = [found.decode() for found in FAILURE.findall(serial)]
        ends = first_ends(serial)
        codes = [int(value) for value in re.findall(rb"^WINDOW:EXIT_CODE:(\d+)\r?$", serial, re.MULTILINE)][-1:]
        # Code 11: the kernel refused a further replacement.
        passed = (replaced, ends, codes, failures) == ([2, 3, 4], [5, 5, 5, 5, 0], [11], ["WINDOW:FAIL:INIT_EXIT"])
        return passed, None if passed else f"replacements {replaced}, ends {ends}, last code {codes} and failures {failures}"
    # Report the guest failure even if startup never produced an init snapshot.
    if failure := FAILURE.search(serial):
        return False, failure.group().decode(errors="replace")
    if feature in FEATURES and not apps_ready(serial):
        return False, "missing complete eight-role window init snapshot"
    serial = normalise_serial(serial)
    # Every product case boots the same image on the same volume disk.
    if not SETTINGS_SERVED.search(serial):
        return False, "settings service never served the compositor"
    widths = [int(width) for width in DISPLAY_WIDTH.findall(serial)]
    heights = [int(height) for height in DISPLAY_HEIGHT.findall(serial)]
    modes = list(zip(widths, heights)) if len(widths) == len(heights) else [(widths, heights)]
    expected = DISPLAY_MEMORY[display_memory]
    if modes != [expected]:
        return False, f"display modes {modes}, expected one {expected}"
    # The mode never sets the scale: the product keeps 100% at every mode.
    scales = {int(scale) for scale in SCALE.findall(serial)}
    if scales != {1}:
        return False, f"display scales {sorted(scales)}, expected only 1"
    try:
        tpm_outcome(serial, tpm_option)
    except ValueError as error:
        return False, str(error)
    if case == "storage-start-hang":
        try:
            storage_start_hang(serial, link_control)
            if tuple(link_control["dimensions"]) != expected:
                raise ValueError("local frame dimensions differ from the selected display mode")
            return True, None
        except (ValueError, KeyError, TypeError) as error:
            return False, str(error)
    if case == "relink":
        try:
            check_fault(link_control)
            relink_order(serial)
        except (ValueError, KeyError, TypeError, IndexError, StopIteration) as error:
            return False, report_error(error, build=BUILD)
    if case in RECOVERY:
        try:
            recovery_order(case, serial)
        except ValueError as error:
            return False, str(error)
        return True, None
    if case in (*SETTINGS_CASES, "settings-reopen"):
        try:
            settings_order(case, serial, link_control)
        except (ValueError, KeyError, TypeError, AttributeError) as error:
            return False, report_error(error, build=BUILD)
    if case in ("default", "relink", *SETTINGS_CASES, "settings-reopen"):
        return evaluate(serial)
    try:
        if b"WINDOW:MANIFEST:PASS\n" not in serial or b"NET:MANIFEST:PASS\n" not in serial:
            raise ValueError("missing manifest marker")
        found = records(serial)
        if case == "no-nic":
            if NO_NIC not in found or any(r != NO_NIC for r in found):
                raise ValueError(f"expected only the NIC=0 status record, got {found}")
            if b"NETLINK:" in serial:
                raise ValueError("a link line without a NIC")
            return True, None
        leased = [r for r in found if r.get("LEASES", 0) > 0]
        if link_control is None:
            raise ValueError("no QMP link control evidence")
        if case == BURST:
            # One extra toggle was refused. The latched device must publish no stale route.
            attempts = len(link_control["trace"]) - 1
            if not 1024 < attempts <= BURST_LIMIT:
                raise ValueError("burst did not reach the product bound within the harness limit")
            wanted = [EXPECTED, PRODUCT_WITHDRAWN, dict(PRODUCT_WITHDRAWN, NIC=0)]
        else:
            attempts = 2 * LINK_CYCLES[case]
            wanted = PRODUCT_LINK
        timed = case in TIMED_LINK
        if timed:
            if (serial.count(b"WINDOW:MANIFEST:PASS\n") != 1 or serial.count(b"NET:MANIFEST:PASS\n") != 1
                    or b"WINDOW:RESTART_GENERATION:" in serial):
                raise ValueError("the timed link test requires one uninterrupted session")
            check_cadence(link_control["actions"], attempts)
            wanted = [timed_status(i) for i in range(attempts + 1)]
        if leased != wanted or ((timed or attempts > 2) and found[found.index(EXPECTED):] != wanted):
            raise ValueError(f"unexpected status sequence after lease ({len(leased)} records)")
        if case == "product-link" and (shown := display_states(serial))[-4:] != PRODUCT_LINK_SHOWN:
            raise ValueError(f"the display showed {shown}, expected {PRODUCT_LINK_SHOWN} at the end")
        if case == BURST and display_states(serial)[-1:] != [STOPPED_SHOWN]:
            raise ValueError("the display does not name the link that stays off")
        check_qmp("link", link_control, {"toggles": [bool(i % 2) for i in range(attempts)]})
        link_order(serial, attempts - int(case == BURST), exhausted=case == BURST, timed=timed)
    except (ValueError, KeyError, TypeError, IndexError) as error:
        return False, report_error(error, build=BUILD)
    return True, None


def mismatches(manifest: dict, frozen: str, case: str = "default") -> list[str]:
    feature = [] if manifest.get("kernel_feature") in CASES[case] else ["kernel_feature"]
    return feature + [name for name, expected in (("loader_feature", LOADER if case in (*PRODUCT, *PRODUCT_SETTINGS, *RECOVERY) else TEST_LOADER),
                                                  ("source_sha256", frozen),
                                                  ("source_fingerprint_version", 3)) if manifest.get(name) != expected]


def check_settings_service(manifest: dict, case: str, kernel: bytes) -> None:
    """Only settings-write-fail may run the TEST write-fault settings service, and it
    must: the recorded TEST feature set and the embedded ELF both decide."""
    recorded = (manifest.get("materiaal") or {}).get("settings_service") or {}
    expected = ["test-write-fault"] if case == "settings-write-fail" else None
    if recorded.get("test_features") != expected:
        raise ValueError(f"settings service TEST features {recorded.get('test_features')}, expected {expected}")
    settings = private_path(BUILD / "users/settings-service/settings-service.elf", regular=True).read_bytes()
    if hashlib.sha256(settings).hexdigest() != recorded.get("sha256") or settings not in kernel:
        raise ValueError("The recorded settings service ELF is not embedded in this kernel")


def validate_build(frozen: str, case: str = "default") -> dict:
    manifest = load_json(private_path(BUILD / "manifest.json", regular=True))
    mismatched = mismatches(manifest, frozen, case)
    if mismatched:
        raise ValueError(f"Build {' or '.join(CASES[case])} from this source first; "
                         f"differing fields: {', '.join(mismatched)}")
    check_esp(BUILD / "esp", manifest)
    service = private_path(BUILD / "users/network-service/network-service.elf", regular=True)
    kernel = private_path(BUILD / "esp/kernel.elf", regular=True).read_bytes()
    if service.read_bytes() not in kernel:
        raise ValueError("The network service ELF is not embedded in this kernel")
    check_settings_service(manifest, case, kernel)
    if case in MODES:
        client = private_path(BUILD / "users/network-service/network-client.elf", regular=True)
        if client.read_bytes() not in kernel:
            raise ValueError("The network client ELF is not embedded in this kernel")
    return manifest


def fields(serial: bytes) -> dict[str, dict[str, int]]:
    """The kernel's exit snapshots of the network slots, keyed like run_network_dhcp."""
    found: dict[str, dict[str, int]] = {}
    for role, offset, value in FIELD.findall(serial):
        words = found.setdefault(role.decode(), {})
        key = str(int(offset))
        if key in words:
            raise ValueError("duplicate kernel snapshot field")
        words[key] = int(value)
    return found


def evaluate_case(case: str, serial: bytes, raw_exit: int | None, wire: dict, oracle: dict,
                  link_control: dict | None = None) -> tuple[bool, str | None]:
    """C4 verdict: kernel markers and raw exit 33, the status records, and the
    scripted resolver, wire and oracle evidence bound to the clients' reports."""
    try:
        failure = FAILURE.search(serial)
        if failure:
            raise ValueError(failure.group().decode(errors="replace"))
        if raw_exit != 33:
            raise ValueError(f"raw QEMU exit {raw_exit}, not 33")
        if (b"WINDOW:MANIFEST:PASS\n" not in serial or b"NET:MANIFEST:PASS\n" not in serial
                or serial.count(END) != 1 or not serial.endswith(END)):
            raise ValueError("missing manifest or final kernel marker")
        words = fields(serial)
        if set(words) != {"SERVICE", "APP_A", "APP_B"} or any(
                set(role) != {str(at) for at in OFFSETS} for role in words.values()):
            raise ValueError("incomplete kernel exit snapshots")
        leased = [r for r in records(serial) if r.get("LEASES", 0) > 0]
        if leased != LEASED[case]:
            raise ValueError(f"unexpected status records {leased}")
        app_a = words["APP_A"]
        if app_a["656"] != int.from_bytes(bytes(map(int, slirp.FIXTURE_ADDRESS.split("."))), "big"):
            raise ValueError("app A's first answer differs from the scripted resolver")
        if case == "link":
            evaluate_scripted(wire, oracle, app_a, SLIRP_LINK)
            if (oracle.get("error") is not None or oracle.get("connections") != 1
                    or not oracle.get("request_ok") or not oracle.get("response_sent")):
                raise ValueError("app B's one HTTP exchange is missing at the oracle")
            check_qmp("link", link_control, {"toggles": [False, True]})
            link_order(serial)
        else:
            scripted = oracle.get("scripted_resolver") or {}
            positive = dict(query=0, name=slirp.NAME, parsed=True, truncated=False, rcode=0,
                            addresses=[slirp.FIXTURE_ADDRESS])
            negative = dict(query=1, name=slirp.NEGATIVE, parsed=True, truncated=False, rcode=3, addresses=[])
            queries = [slirp.NAME, slirp.NEGATIVE, slirp.NEGATIVE]
            replies = [positive, negative, dict(negative, query=2)]
            if (scripted.get("error") is not None or scripted.get("queries") != queries
                    or scripted.get("sent") != ["positive", "negative", "negative"] or wire.get("dns_queries") != queries
                    or wire.get("dns_replies") != replies or wire.get("dns_reply_packets") != 3):
                raise ValueError("resolve: scripted resolver, wire or NXDOMAIN answers disagree")
            if (oracle.get("connections") != 0 or wire.get("http_syns") != 0 or wire.get("foreign")
                    or app_a["632"] != 2):
                raise ValueError("resolve: an exchange beyond the resolution")
    except (ValueError, KeyError, TypeError, IndexError) as error:
        return False, report_error(error, build=BUILD)
    return True, None


def require_isolation(parent_namespaces: list[str]) -> None:
    """Refuse unless this is PID 1 of fresh namespaces whose only link is loopback."""
    if (os.getpid() != 1 or any(current == parent for current, parent in
                                zip(slirp.namespace_ids(), parent_namespaces, strict=True))
            or [name for _, name in socket.if_nameindex()] != ["lo"]):
        raise RuntimeError("the window network smoke must run inside its private loopback-only namespace")


def run(timeout: int, bios_rom: Path, vga_rom: Path, parent_namespaces: list[str], case: str = "default",
        shape: str = "default", tpm: str = "none", display_memory: int = 4) -> dict:
    require_isolation(parent_namespaces)  # before swtpm starts
    if tpm == "none":
        return run_shaped(timeout, bios_rom, vga_rom, parent_namespaces, case, shape, None, tpm, display_memory)
    from run_tpm import backend  # only the TPM path needs swtpm
    record: dict = {}
    report = None
    try:
        with backend(record, tpm2=tpm == "swtpm-crb") as control:
            # The live backend appends the exit status and log digest to this same record.
            if info := record.get("backend"):
                for key in ("directory", "log"):
                    info[key] = build_reference(info[key], BUILD)
                info["command"] = [Path(info["command"][0]).name, *info["command"][1:]]
            report = run_shaped(timeout, bios_rom, vga_rom, parent_namespaces, case, shape, (control, record), tpm,
                                display_memory)
    except Exception as error:  # any teardown failure, not only RuntimeError
        if report is None:
            raise
        # swtpm failed at teardown: never leave a passing report behind, and keep the guest's own error first.
        teardown = f"swtpm teardown: {report_error(error, build=BUILD)}"
        report.update(passed=False, error=f"{report['error']}; {teardown}" if report.get("error") else teardown)
    # Republish once swtpm has stopped, so the report carries its exit status and log hash.
    publish_json(BUILD / report_name(case, shape, tpm, display_memory), report)
    return report


class HeldRandom:
    """Random source of QEMU (EGD protocol) for service-random.

    An immediate answer comes before the process has ended. So once the kernel has read its fault
    plan, an answer waits until the fault of slot 8 is on the serial line, or RANDOM_HOLD_S at most.
    The kernel writes RECOVERY:T0 only while the process has a request open, and the process ends at
    its next turn. `ended_first` therefore says that no answer was sent between those two lines, so
    the request was still open at the end; one sent just before the first line can escape it. The
    firmware reads random data too, before the plan."""

    def __init__(self, directory: Path):
        self.answered: list[dict] = []
        self._output = directory / "serial.txt"
        self._server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        # An absolute path can exceed the 107 bytes of a socket address.
        handle = os.open(directory, os.O_PATH | os.O_DIRECTORY)
        try:
            self._server.bind(f"/proc/self/fd/{handle}/rng.sock")
        finally:
            os.close(handle)
        self._server.listen(1)
        threading.Thread(target=self._serve, daemon=True).start()

    def _seen(self, line: bytes) -> bool:
        return self._output.exists() and re.search(rb"^" + line, self._output.read_bytes(), re.MULTILINE) is not None

    def _serve(self) -> None:
        last = end = 0.0
        try:
            connection, _ = self._server.accept()
            with connection, connection.makefile("rb") as stream:
                # Command 2 is a blocking read of the length in the next byte.
                while len(request := stream.read(2)) == 2 and request[0] == 2:
                    # QEMU splits a guest request of 256 bytes into 255 and 1; both share one hold.
                    read = time.monotonic()
                    if last != 255:
                        end = read + RANDOM_HOLD_S
                    last = request[1]
                    planned = self._seen(rb"RECOVERY:PLAN:")
                    while planned and time.monotonic() < end and not self._seen(FAULT):
                        time.sleep(0.005)
                    # In this order: a fault after the first look can only make the verdict stricter.
                    ended = self._seen(FAULT)
                    connection.sendall(os.urandom(request[1]))
                    if planned:
                        self.answered.append(dict(held_s=round(time.monotonic() - read, 3), ended=ended,
                                                  chosen=self._seen(CHOSEN)))
        except OSError:
            pass  # QEMU stopped; the verdict reads the guest and the count

    def ended_first(self) -> bool:
        return self._seen(CHOSEN) and self._seen(FAULT) and not any(one["chosen"] and not one["ended"] for one in self.answered)

    def close(self) -> None:
        self._server.close()


def stage(directory: Path, bios_rom: Path, vga_rom: Path) -> None:
    """The boot files of one run, copied into its private directory."""
    code, variables = firmware()
    shutil.copytree(BUILD / "esp", directory / "esp")
    for original, name in ((code, "OVMF_CODE.fd"), (variables, "OVMF_VARS.fd"),
                           (bios_rom, "bios-256k.bin"), (vga_rom, "VGA.rom")):
        info = original.lstat()
        if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or not 0 < info.st_size <= 16 << 20:
            raise ValueError("Invalid external firmware/ROM")
        publish(directory / name, original.read_bytes())


# The instructions of a computer that count as a source. Without RDRAND, because newer firmware makes
# EFI_RNG_PROTOCOL from it. In a virtual machine the loader takes that alone and asks neither source.
COMPUTER = "-rdrand,+rdseed,enforce"


def as_computer(command: list[str], processor: str = COMPUTER) -> None:
    """Take the random device away and give the processor its own instructions."""
    for option in ("rng-random,id=rng0", "virtio-rng-pci,"):
        at = next(at for at, value in enumerate(command) if value.startswith(option))
        del command[at - 1:at + 1]
    command[command.index("-cpu") + 1] += f",{processor}"


def check_sources(serial: bytes, computer: bool) -> None:
    """A kernel that started must have used the sources of this machine and no other."""
    if serial.splitlines().count(b"ENTROPY:SOURCES:PROCESSOR,TPM") != int(computer and b"WINDOW:" in serial):
        raise ValueError("the kernel took other random sources than this machine has")


def guest_command(qemu: Path, shape: str = "default", display_memory: int = 4) -> list[str]:
    """QEMU on the staged files and `volume.img`, without a network choice."""
    return [str(qemu), "-L", ".", *machine_args(shape), "-nodefaults", "-display", "none", "-monitor", "none", "-serial", "file:serial.txt",
            "-no-reboot", "-device", f"VGA,vgamem_mb={display_memory},romfile=VGA.rom",
            "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
            "-drive", "if=pflash,unit=0,format=raw,readonly=on,file=OVMF_CODE.fd",
            "-drive", "if=pflash,unit=1,format=raw,file=OVMF_VARS.fd",
            "-drive", "if=virtio,index=0,format=raw,readonly=on,file=fat:esp",
            "-object", "rng-random,id=rng0,filename=/dev/urandom",
            "-device", "virtio-rng-pci,rng=rng0,id=rng,addr=0x6,disable-legacy=on,max-bytes=1048576,period=1000",
            "-drive", VOLUME_DRIVE,
            "-device", ("virtio-blk-pci,drive=volume,id=volblk,addr=0x5,disable-legacy=on,num-queues=1,queue-size=8,"
                        + "serial=NOS-SYSTEM-TEST")]


def run_shaped(timeout: int, bios_rom: Path, vga_rom: Path, parent_namespaces: list[str], case: str,
               shape: str, tpm, tpm_option: str, display_memory: int = 4) -> dict:
    private_path(BUILD)
    frozen = source_hash()
    feature = validate_build(frozen, case)["kernel_feature"]
    env = environment()
    qemu = Path(shutil.which("qemu-system-x86_64", path=env["PATH"]) or "missing")
    directory = private_path(BUILD / "run" / ("window-net-" + uuid.uuid4().hex))
    directory.mkdir(parents=True)
    stage(directory, bios_rom, vga_rom)
    seed = None
    if case in SETTINGS_CASES:
        seed = settings_seed(case)
        publish(directory / "volume.img", seed)
    else:
        volume_disk.create_image(directory / "volume.img", "empty", volume_disk.scope_for(feature))
    check_image(directory / "volume.img")
    command = guest_command(qemu, shape, display_memory)
    if case == "settings-write-fail":
        at = command.index(VOLUME_DRIVE)
        command[at] = (VOLUME_DRIVE.replace("file=", "file.image.filename=") + ",file.driver=blkdebug,file.image.driver=file,"
                       "file.inject-error.0.event=none,file.inject-error.0.iotype=read,file.inject-error.0.errno=5,"
                       f"file.inject-error.0.sector={(UNREADABLE.start + UNREADABLE_AT) // 512}")
    if case == "storage-write":
        # Slow enough for the service to end while a write runs.
        command[command.index(VOLUME_DRIVE)] += ",throttling.iops-write=50"
    if case in RECOVERY:
        command += ["-fw_cfg", "name=opt/baryonos/fault,string=" + RECOVERY[case][0],
                    "-object", "filter-dump,id=dump0,netdev=net0,file=net.pcap"]
    held_random = None
    if case == "service-random":
        held_random = HeldRandom(directory)
        command[command.index("rng-random,id=rng0,filename=/dev/urandom")] = "rng-egd,id=rng0,chardev=rng-channel"
        command[1:1] = ["-chardev", "socket,id=rng-channel,path=rng.sock"]
    if case in ("default", *LINK_CYCLES, BURST, "relink", *SETTINGS_CASES, *RECOVERY):
        command += NETWORK
    elif case == "no-nic":
        command += ["-nic", "none"]
    else:
        command += slirp.arguments("slirp.pcap")
    if case in ("link", *LINK_CYCLES, BURST, "relink", "storage-start-hang", *SETTINGS_INPUT):
        command += ["-qmp", "unix:qmp.sock,server=on,wait=off"]
    if tpm is not None:
        command += tpm_args(tpm[0], directory)
    report = dict(schema_version=1, passed=False, native_gate=False, case=case, feature=feature,
                  machine_shape=shape, tpm_option=tpm_option, display_memory=display_memory,
                  tpm=None if tpm is None else tpm[1], source_sha256=frozen, qemu_sha256=sha256(qemu),
                  command=[qemu.name, *command[1:]], run_directory=build_reference(directory, BUILD),
                  scope={**PRODUCT_SCOPES, **SCOPES}[case], error=None, records=[], raw_qemu_exit=None)
    if case not in STOPPED:
        report["expected"] = LEASED[case]
        return run_case(case, command, directory, env, timeout, parent_namespaces, report)
    report["expected"] = {"default": EXPECTED, "product-link": PRODUCT_LINK, "no-nic": NO_NIC,
                          **{name: {"cycles": count, "outage_s": OUTAGE_S, "period_s": PERIOD_S, "max_late_s": LATE_S}
                             for name, count in TIMED_LINK.items()},
                          BURST: {"max_attempts": BURST_LIMIT, "offline": True},
                          "product-link-sustained": {"cycles": LINK_CYCLES["product-link-sustained"]},
                          "relink": {"lease": EXPECTED, "shown": RELINK_SHOWN},
                          **{name: {"faults": plan, "services": services, "displays": displays,
                                    "silent": [2] if name == "storage-start-hang" else [8] * (name == "service-hang")}
                             for name, (plan, services, displays) in RECOVERY.items()},
                          **{name: {"lease": EXPECTED, "shown": SETTINGS_SHOWN[name], "disk": "unchanged"}
                             for name in PRODUCT_SETTINGS},
                          "settings-write-fail": {"lease": EXPECTED, "shown": SETTINGS_SHOWN["settings-write-fail"],
                                                  "disk": "domain-2 slots equal the seed"}}[case]
    if case in SETTINGS_RESTART:
        report["expected"].update(reopen_shown=SETTINGS_SHOWN["settings-reopen"], reopen_disk="unchanged")

    def check(phase, serial, evidence):
        return evaluate_product(phase, serial, evidence, feature=feature, tpm_option=tpm_option,
                                display_memory=display_memory)

    started = time.monotonic()
    boot = stopped_boot(case, command, directory, env, timeout, check)
    serial, link_control = boot["serial"], boot["evidence"]
    passed, error = check(case, serial, link_control)
    if held_random is not None:
        held_random.close()
        report["random_source"] = {"hold_s": RANDOM_HOLD_S, "answered": held_random.answered}
        if passed and not held_random.ended_first():
            passed, error = False, "the request for random data was answered before the service ended"
    if passed and case in RECOVERY and case != "storage-start-hang":
        try:
            resumed(case, guest_dhcp(directory / "net.pcap"))
        except (ValueError, OSError, KeyError, IndexError) as problem:
            passed, error = False, report_error(problem, build=BUILD)
    # Not in the shared verdict: the signed desktop and Projects runners stop on their own markers.
    if passed and case == "no-nic" and (shown := display_states(serial))[-1:] != [NO_NIC_SHOWN]:
        passed, error = False, f"the display does not name the missing adapter: {shown}"
    if boot["control_error"]:
        passed, error = False, boot["control_error"]
        report["control_error"] = boot["control_error"]
    if seed is not None:
        # Read only after QEMU stopped: a damaged store is never reformatted or rewritten.
        after = private_path(directory / "volume.img", regular=True).read_bytes()
        report.update(seed_sha256=hashlib.sha256(seed).hexdigest(), disk_after_sha256=hashlib.sha256(after).hexdigest(),
                      disk_unchanged=after == seed)
        if case == "settings-write-fail":
            # BEGIN and APPEND ran, so other bytes may differ; the committed slots may not.
            try:
                if settings_slots(after) != settings_slots(seed):
                    raise ValueError("the domain-2 settings slots changed after the refused write")
                if any(after[LEFTOVER]):
                    raise ValueError("a free chunk of the system domain kept its old content")
                if after[UNREADABLE] != bytes(UNREADABLE_AT) + seed[UNREADABLE][UNREADABLE_AT:]:
                    raise ValueError("a free chunk was not wiped up to the sector that cannot be read")
            except (ValueError, KeyError, IndexError) as problem:
                if passed:
                    passed, error = False, report_error(problem, build=BUILD)
        elif passed and after != seed:
            passed, error = False, "the seeded settings store changed on disk"
    if passed and case == "storage-start-hang":
        try:
            storage_start_image(private_path(directory / "volume.img", regular=True).read_bytes(), feature)
            report["entire_volume_unchanged"] = True
        except ValueError as problem:
            passed, error = False, str(problem)
    if case in RECOVERY and case not in ("display-limit", "storage-start-hang") and passed:
        try:
            report["incidents"] = recovery_log(case, private_path(directory / "volume.img", regular=True).read_bytes(), serial)
        except (ValueError, KeyError, IndexError) as problem:
            passed, error = False, report_error(problem, build=BUILD)
    if passed and case != "display-limit" and not (boot["alive"] and boot["settle_completed"]):
        passed = False
        error = ("The run ended before the lease settled" if boot["alive"]
                 else f"QEMU exited by itself ({boot['returncode']})")
    report.update(passed=passed, error=error, records=records(normalise_serial(serial)), alive_at_stop=boot["alive"],
                  settle_completed_before_stop=boot["settle_completed"],
                  settled_while_running=boot["settle_completed"],
                  raw_qemu_exit=boot["returncode"], duration_s=boot["duration_s"],
                  link_control=link_control)
    if case in SETTINGS_RESTART and passed:
        passed, error = reopen(directory, command, env, max(1, int(started + timeout - time.monotonic())),
                               check, after, report)
        report.update(passed=passed, error=error)
    publish_json(BUILD / report_name(case, shape, tpm_option, display_memory), report)
    print(json.dumps({k: report[k] for k in ("passed", "error", "alive_at_stop", "raw_qemu_exit", "run_directory",
                                             "duration_s")}), flush=True)
    return report


PRODUCT_SCOPES = {
    **dict.fromkeys(RECOVERY, "TEST image: the product net profile with faults at a chosen tick; the kernel replaces "
                              "the ended service, or leaves it off after the last attempt, while the session goes on."),
    "storage-start-hang": "TEST first-turn storage CPU loop: local UI/input starts while storage remains pending; "
                          "no replacement, data readiness or IPC/write-attempt claim.",
    "display-limit": "TEST image: the product net profile in which every new display group fails at its first turn; "
                     "init ends the session when the kernel refuses a further replacement.",
    "service-hang": "TEST image: the product net profile with a loop in the network service and in one app; the "
                    "kernel prints one record for the service and none for the app, and replaces nothing.",
    "default": "boot smoke: window session plus resident DHCP service on QEMU user networking "
               "(libslirp) in a private loopback-only namespace; runner-stopped, no app network path, "
               "no internet, no hardware",
    "product-link": "product image: the default boot smoke plus one QMP set_link off/on of the libslirp netdev; "
                    "the resident service withdraws and re-acquires its lease through syscall 0x74; "
                    "runner-stopped, one cycle only (not the FR-R02 24 h run), no internet, no hardware",
    BURST: "product image: accelerated carrier burst, budget exhaustion and offline withdrawal. "
           "No physical NIC or real-time scheduling claim.",
    "product-link-sustained": "product image: service-confirmed QMP cycles beyond the old lifetime "
                              "budget, runner-stopped. No FR-R02 cadence, internet or hardware claim.",
    "product-link-outage": "product image: one 60 s DHCP outage pilot only. No duration credit.",
    "product-link-cadence": "product image: 513 DHCP outages in 30-minute slots in one boot. "
                            "Network leg only, without the full FR-R02 workload or reboots.",
    "no-nic": "product image without any NIC (-nic none): the resident service degrades instead of exiting "
              "and the session keeps running (B C2 on #998); runner-stopped, no hardware"}


class ProductLinkHandshake(LinkHandshake):
    """product-link poll hook, gated on the kernel's status records only: link
    off after the first lease, on after the withdrawn record, done at the re-lease."""

    def __init__(self, run_dir, deadline, connect=None):
        super().__init__(None, run_dir, deadline, connect)
        self.phase = "wait-lease"

    def __call__(self, serial, process):
        leased = [r for r in records(normalise_serial(serial)) if r.get("LEASES", 0) > 0]
        if self.phase == "wait-lease" and leased[:1] == PRODUCT_LINK[:1]:
            self.toggle(False, process)
            self.phase = "wait-withdrawn"
        elif self.phase == "wait-withdrawn" and leased[1:2] == PRODUCT_LINK[1:2]:
            self.toggle(True, process)
            self.phase = "wait-release"
        elif self.phase == "wait-release" and leased[2:3] == PRODUCT_LINK[2:3]:
            self.phase = "done"


class TimedLinkHandshake(ProductLinkHandshake):
    """Wait for each DHCP change and for the next real-time QMP slot."""

    def __init__(self, run_dir, deadline, cycles):
        super().__init__(run_dir, deadline)
        self.toggle_limit = 2 * cycles
        self.latest_start = deadline - (cycles - 1) * PERIOD_S - OUTAGE_S - SETTLE_S
        self.due = None

    def __call__(self, serial, process):
        now = time.monotonic()
        if self.phase == "done" or (self.due is not None and now < self.due):
            return
        if not self.actions and now >= self.latest_start:
            raise ValueError("insufficient time left for the complete link schedule")
        if self.due is not None and now > self.due + LATE_S:
            raise ValueError("missed timed link slot")
        edges = len(self.actions)
        if records(normalise_serial(serial))[-1:] != [timed_status(edges)]:
            return
        if edges == self.toggle_limit:
            self.phase = "done"
            return
        up = bool(edges % 2)
        self.toggle(up, process)
        completed = time.monotonic()
        if self.due is not None and completed > self.due + LATE_S:
            raise ValueError("late QMP link completion")
        if up:
            self.phase = "wait-release"
            self.due = (self.first_down + (edges + 1) // 2 * PERIOD_S
                        if edges + 1 < self.toggle_limit else None)
        else:
            if not edges:
                self.first_down = completed
            self.phase = "wait-withdrawn"
            self.due = completed + OUTAGE_S


class SustainedLinkHandshake(ProductLinkHandshake):
    """Wait for each 0x74 observation. Only the last up epoch settles into a new lease."""
    toggle_limit = 2 * LINK_CYCLES["product-link-sustained"]

    def __call__(self, serial, process):
        if self.phase == "done":
            return
        edges = len(self.actions)
        epoch = edges + 1
        query = b"NETLINK:QUERY:%s:%020d" % (b"UP" if epoch % 2 else b"DOWN", epoch)
        if query not in serial:
            return
        if edges < 2:
            super().__call__(serial, process)
        elif edges < self.toggle_limit:
            self.phase = "cycling"
            self.toggle(bool(edges % 2), process)
        else:
            self.phase = "done"


class BurstLinkHandshake(SustainedLinkHandshake):
    toggle_limit = BURST_LIMIT

    def __call__(self, serial, process):
        if b"NETLINK:EXHAUSTED:" in serial:
            self.phase = "done"
        elif len(self.actions) == self.toggle_limit:
            if b"NETLINK:QUERY:UP:%020d" % (self.toggle_limit + 1) in serial:
                raise RuntimeError("no exhaustion within the burst bound")
        else:
            super().__call__(serial, process)


class RelinkFault:
    """relink poll hook: one QMP F12 once a shell showed the service record;
    only the fault-injection compositor turns it into ud2."""

    def __init__(self, run_dir, deadline, connect=None):
        self.run_dir, self.deadline = run_dir, deadline
        self.connect = connect or LinkControl._connect
        self.qmp = self.directory = None
        self.actions, self.started = [], time.monotonic()

    def __call__(self, serial, process):
        shown = re.search(rb"^WINDOW:SETTINGS:SHOWN:0*%d\r?$" % RELINK_SHOWN, serial, re.M)
        if self.actions or shown is None:
            return
        self.qmp, self.directory = self.connect(self.run_dir, process, self.deadline)
        reply = self.qmp.command("send-key", {"keys": [{"type": "qcode", "data": "f12"}], "hold-time": 1})
        if reply != {}:
            raise RuntimeError(f"unexpected send-key reply {reply!r}")
        self.actions.append(dict(key="f12", completed_s=round(time.monotonic() - self.started, 3)))

    def close(self):
        try:
            if self.qmp is not None:
                self.qmp.close()
        finally:
            if self.directory is not None:
                os.close(self.directory)
                self.directory = None

    def evidence(self):
        return dict(kind="QMP send-key F12; private unix socket in the run directory",
                    trace=list(self.qmp.trace) if self.qmp is not None else [], actions=list(self.actions))


class StartHangInput(RelinkFault):
    """One local search key; two equal changed, nonempty QMP frames under the existing deadline."""
    KEY = {"keys": [{"type": "qcode", "data": "f3"}], "hold-time": 1}

    def __init__(self, *args, **kwargs):
        super().__init__(*args, **kwargs)
        self.before = self.previous = None
        self.input_before = self.input_after = 0
        self.responsive = False
        self.dimensions = None

    def __call__(self, serial, process):
        if self.responsive or not storage_start_pending(serial):
            return
        ui = recovery_ui(serial)
        if ui is None or ui[1] != 1:
            return
        if self.qmp is None:
            self.qmp, self.directory = self.connect(self.run_dir, process, self.deadline)
        name = "start-hang-after.ppm" if self.before is not None else "start-hang-before.ppm"
        if self.qmp.command("screendump", {"filename": name}) != {}:
            raise RuntimeError("failed startup-hang screenshot")
        raw = (self.run_dir / name).read_bytes()
        width, height, pixels = ppm(raw)
        if len(set(pixels[at:at + 3] for at in range(0, len(pixels), 3))) < 2:
            raise ValueError("empty local UI frame")
        if self.before is None:
            self.before, self.input_before = raw, ui[0]
            self.dimensions = (width, height)
            if self.qmp.command("send-key", self.KEY) != {}:
                raise RuntimeError("local F3 was not acknowledged")
        else:
            self.input_after = ui[0]
            self.responsive = (self.dimensions == (width, height) and raw != self.before
                               and raw == self.previous and self.input_after > self.input_before)
            self.previous = raw

    def evidence(self):
        return dict(kind="one local F3 and stable changed nonempty frame; private QMP", responsive=self.responsive,
                    input_before=self.input_before, input_after=self.input_after, dimensions=self.dimensions,
                    before_sha256=hashlib.sha256(self.before).hexdigest() if self.before is not None else None,
                    after_sha256=hashlib.sha256(self.previous).hexdigest() if self.previous is not None else None,
                    trace=list(self.qmp.trace) if self.qmp is not None else [])


def changed_rows(before: bytes, after: bytes) -> list[int]:
    """The first and last row in which two PPM pictures of one size differ."""
    _, width, height = before.split(maxsplit=3)[:3]
    size, count = 3 * int(width), int(height)
    start = len(after) - size * count  # behind the header
    rows = [row for row in range(count)
            if before[(at := start + row * size):at + size] != after[at:at + size]]
    return [rows[0], rows[-1]]


def press_drawn(qmp, directory: Path, key: str) -> list[int]:
    """One key, or a chord as "meta_l+a", then wait until the screen changed and stood still. The input
    service holds 16 events and drops all of them when more wait, so a run of keys must not get ahead
    of a slow guest.
    `qmp` ends the wait at the deadline of the case. Returns the rows that changed."""
    def screen() -> bytes:
        if qmp.command("screendump", {"filename": "key.ppm"}) != {}:
            raise RuntimeError("failed key screenshot")
        return (directory / "key.ppm").read_bytes()

    try:
        before = last = screen()
        reply = qmp.command("send-key", {"keys": [{"type": "qcode", "data": one} for one in key.split("+")],
                                         "hold-time": 30})
        if reply != {}:
            raise RuntimeError(f"unexpected send-key reply {reply!r}")
        while True:
            time.sleep(0.2)
            now = screen()
            if now == last != before:
                return changed_rows(before, now)
            last = now
    except TimeoutError as error:
        seen = b" ".join(FAILURE.findall(serial_head(directory / "serial.txt"))).decode()
        raise TimeoutError(f"the screen did not settle after the key {key}; "
                           f"failures in the log: {seen or 'none'}; {error}") from error


class SettingsInput(RelinkFault):
    """Send the Motion keys over QMP once the shell shows the case's SETTINGS_INPUT record."""

    def __init__(self, run_dir, deadline, connect=None, case="settings-corrupt"):
        super().__init__(run_dir, deadline, connect)
        self.trigger = SETTINGS_INPUT[case]

    def __call__(self, serial, process):
        shown = re.search(rb"^WINDOW:SETTINGS:SHOWN:0*%d\r?$" % self.trigger, serial, re.M)
        if self.actions or shown is None:
            return
        self.qmp, self.directory = self.connect(self.run_dir, process, self.deadline)
        # The rows tell after which key the pages went another way than usual.
        action = dict(keys=list(run_settings.MOTION_KEYS), changed_rows=[])
        self.actions.append(action)
        for key in run_settings.MOTION_KEYS:
            action["changed_rows"].append(press_drawn(self.qmp, self.run_dir, key))
        action["completed_s"] = round(time.monotonic() - self.started, 3)

    def evidence(self):
        return dict(super().evidence(), kind="QMP send-key Motion path; private unix socket in the run directory")


SCOPES = {"resolve": "C4 TEST profile: window session plus the N02 client-profile network service and two IPC-only "
                     "clients on libslirp in a private loopback-only namespace; one positive and two uncached NXDOMAIN "
                     "resolution through the scripted resolver, one refused client; kernel-ended (raw exit 33); "
                     "no product image, no internet, no hardware",
          "link": "C4 TEST profile: the resolve profile plus one QMP set_link down/up of the libslirp netdev "
                  "(N02 box 6 client mode 12: withdrawal, re-lease, fresh resolution, one HTTP exchange to the "
                  "host-loopback oracle); kernel-ended (raw exit 33); no product image, no internet, no Wi-Fi, "
                  "no hardware",
          "relink": "#1198 part D TEST profile: the product net session with the fault-injection compositor; "
                    "one QMP F12 (ud2) after the shell showed the settings record, one group restart, the "
                    "surviving settings service relinked to the new compositor, whose shell shows the record "
                    "again from a new GET without input; runner-stopped; no product image, no hardware",
          "settings-corrupt": "#1198 recovery, product image on a host-seeded v4 disk whose only domain-2 settings "
                              "record fails its digest: the shell shows the service defaults (DEFAULTED), the "
                              "ordinary-UI Motion change is refused (FAILED) and reported as not saved; the stopped "
                              "disk is byte-identical to the seed (no reformat); runner-stopped; no write-path "
                              "fault injection, no pixel check of the notice, no hardware",
          "settings-fallback": "#1198 recovery, product image on a host-seeded v4 disk whose newer domain-2 settings "
                               "copy fails its digest: the shell shows the older valid record without input; the "
                               "stopped disk is byte-identical to the seed; runner-stopped; no hardware",
          "settings-unavailable": "#1198 recovery, product image on a host-seeded v4 disk whose only domain-2 "
                                  "settings record lies in a chunk failing its volume checksum: the service "
                                  "answers UNAVAILABLE and the shell reports it (no record or defaults shown as "
                                  "saved) without input; the stopped disk is byte-identical to the seed (no "
                                  "write); runner-stopped; an absent device (timeout path) is not covered; no "
                                  "pixel check of the notice, no hardware",
          "settings-full": "#1198 product image with all private domain-2 chunks allocated on a host-seeded v4 "
                           "disk. Motion is reported as not saved. A cold boot without input shows the newest "
                           "committed record. Both stopped disks equal the seed. No fault injection, pixel check "
                           "or hardware evidence.",
          "settings-write-fail": "#1198 TEST profile (not the product image): the product net session whose "
                                 "settings service fails its first volume COMMIT with Io before sending it, "
                                 "after BEGIN and APPEND (then ABORT); on a seeded valid record the ordinary-UI "
                                 "Motion change is refused (FAILED) and reported as not saved, the stopped "
                                 "disk's domain-2 slots equal the seed by the volume oracle, and a cold second "
                                 "boot of the same disk without input shows the old record and writes nothing; "
                                 "runner-stopped; injected client-side fault, not a device or volume-service "
                                 "failure; no hardware"}


def final_read_error(previous: str | None, error: Exception) -> str:
    """Keep the original control failure first if the post-stop serial read also fails."""
    detail = report_error(error, build=BUILD)
    return f"{previous}; {detail}" if previous and previous != detail else detail


def stopped_boot(case: str, command: list[str], directory: Path, env: dict, timeout: int, check,
                 failure=FAILURE.search, hook=None) -> dict:
    """One runner-stopped boot: `check(case, serial, evidence)` gates the settle,
    after which QEMU is stopped while the session still runs; `failure(serial)` stops it early."""
    settle = NO_NIC_SETTLE_S if case == "no-nic" else SETTLE_S
    hooks = {"product-link": ProductLinkHandshake, "relink": RelinkFault, "storage-start-hang": StartHangInput,
             "product-link-sustained": SustainedLinkHandshake, BURST: BurstLinkHandshake}
    if hook is not None:
        control = hook(directory, time.monotonic() + timeout)
    elif case in TIMED_LINK:
        control = TimedLinkHandshake(directory, time.monotonic() + timeout, TIMED_LINK[case])
    elif case in SETTINGS_INPUT:
        control = SettingsInput(directory, time.monotonic() + timeout, case=case)
    else:
        control = hooks[case](directory, time.monotonic() + timeout) if case in hooks else None
    start = time.monotonic()
    deadline = start + timeout
    settled = None
    settle_completed = False
    previous = None
    ready = False
    alive = False
    control_error = None
    read_serial = TimedSerial() if case in TIMED_LINK else serial_head
    last_text = None
    with (directory / "stderr.txt").open("xb") as stderr:
        process = subprocess.Popen(command, cwd=directory, env=env, stdin=subprocess.DEVNULL,
                                   stdout=subprocess.DEVNULL, stderr=stderr)
        try:
            while time.monotonic() < deadline and process.poll() is None:
                time.sleep(0.02 if case == BURST else 0.25)
                path = directory / "serial.txt"
                text = read_serial(path)
                if text != last_text and failure(text):
                    break
                last_text = text
                if control is not None:
                    control(text, process)
                    if case in ("product-link-sustained", BURST, *TIMED_LINK) and control.phase != "done":
                        continue
                evidence = control.evidence() if control is not None else None
                # Only reuse a live verdict for identical bytes and QMP evidence.
                # Liveness, deadlines and the independent post-stop check remain fresh.
                if previous != (text, evidence):
                    ready, _ = check(case, text, evidence)
                    previous = (text, deepcopy(evidence))
                if not ready:
                    settled = None
                elif settled is None:
                    settled = time.monotonic() + settle
                if settled is not None and process.poll() is None:
                    observed = time.monotonic()
                    if settled <= observed < deadline:
                        # Latch before TERM/cleanup: waiting for shutdown must
                        # never complete an unfinished live-guest interval.
                        settle_completed = True
                        break
        except (OSError, RuntimeError, ValueError) as error:
            control_error = report_error(error, build=BUILD)
        finally:
            # The window session never ends by itself: a QEMU exit means a halt.
            alive = process.poll() is None
            if alive:
                process.terminate()
                try:
                    process.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
            if control is not None:
                control.close()
    try:
        path = directory / "serial.txt"
        text = TimedSerial()(path) if case in TIMED_LINK else serial_head(path)
    except (OSError, ValueError) as error:
        text = b""
        control_error = final_read_error(control_error, error)
    return {"serial": text, "evidence": control.evidence() if control is not None else None, "alive": alive,
            "settle_completed": settle_completed, "returncode": process.returncode,
            "duration_s": round(time.monotonic() - start, 3), "control_error": control_error}


def reopen(directory: Path, command: list[str], env: dict, timeout: int, check, before: bytes,
           report: dict) -> tuple[bool, str | None]:
    """Cold boot of the same disk without QMP or input after a refused write.
    Boot 1's serial and stderr move to boot-1/; the shell must show the old record
    and the stopped disk must equal boot 1's."""
    first = directory / "boot-1"
    first.mkdir()
    for name in ("serial.txt", "stderr.txt"):
        (directory / name).rename(first / name)
    if "-qmp" in command:
        at = command.index("-qmp")
        command = command[:at] + command[at + 2:]
    boot = stopped_boot("settings-reopen", command, directory, env, timeout, check)
    passed, error = check("settings-reopen", boot["serial"], None)
    if boot["control_error"]:
        passed, error = False, boot["control_error"]
    after = private_path(directory / "volume.img", regular=True).read_bytes()
    if passed and after != before:
        passed, error = False, "the cold reopen changed the disk"
    if passed and not (boot["alive"] and boot["settle_completed"]):
        passed, error = False, ("The reopen ended before the lease settled" if boot["alive"]
                                else f"QEMU exited by itself in the reopen ({boot['returncode']})")
    report["reopen"] = dict(passed=passed, error=error, command=[Path(command[0]).name, *command[1:]],
                            disk_after_sha256=hashlib.sha256(after).hexdigest(),
                            disk_unchanged=after == before, alive_at_stop=boot["alive"],
                            settle_completed_before_stop=boot["settle_completed"], raw_qemu_exit=boot["returncode"],
                            duration_s=boot["duration_s"], records=records(normalise_serial(boot["serial"])))
    return passed, error and f"reopen: {error}"


def run_case(case: str, command: list[str], directory: Path, env: dict, timeout: int,
             parent_namespaces: list[str], report: dict) -> dict:
    """C4: the scripted resolver and HTTP oracle live inside this namespace;
    the kernel ends the run itself, so the runner waits for QEMU to exit."""
    start = time.monotonic()
    control = None
    with ExitStack() as stack:
        scripted = stack.enter_context(slirp.scripted_resolver(directory, parent_namespaces, MODES[case], timeout))
        oracle = stack.enter_context(slirp.SlirpOracle(timeout))
        if case == "link":
            control = SlirpLinkHandshake(scripted, oracle, directory, start + timeout)
        stderr = stack.enter_context((directory / "stderr.txt").open("xb"))
        process = subprocess.Popen(command, cwd=directory, env=env, stdin=subprocess.DEVNULL,
                                   stdout=subprocess.DEVNULL, stderr=stderr)
        try:
            while time.monotonic() - start < timeout and process.poll() is None:
                time.sleep(0.02 if case == BURST else 0.25)
                path = directory / "serial.txt"
                serial = serial_head(path)
                if FAILURE.search(serial):
                    break
                if control is not None:
                    control(serial, process)
        except (OSError, RuntimeError, ValueError) as error:
            report["control_error"] = report_error(error, build=BUILD)
        finally:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
            if control is not None:
                control.close()
        evidence = oracle.finish()
        evidence["scripted_resolver"] = scripted.finish()
    try:
        wire = slirp.parse_pcap(private_path(directory / "slirp.pcap", regular=True))
    except (ValueError, OSError) as error:
        wire = dict(error=report_error(error, build=BUILD))
    link_control = control.evidence() if control is not None else None
    try:
        serial = serial_head(directory / "serial.txt")
    except (OSError, ValueError) as error:
        serial = b""
        report["control_error"] = final_read_error(report.get("control_error"), error)
    passed, error = evaluate_case(case, serial, process.returncode, wire, evidence, link_control)
    if report.get("control_error"):
        passed, error = False, report["control_error"]
    report.update(passed=passed, error=error, records=records(serial), raw_qemu_exit=process.returncode,
                  duration_s=round(time.monotonic() - start, 3), peer=evidence, wire=wire,
                  link_control=link_control, kernel_fields=fields(serial) if passed else None)
    publish_json(BUILD / report_name(case, report.get("machine_shape", "default"), report.get("tpm_option", "none")),
                 report)
    print(json.dumps({k: report[k] for k in ("passed", "error", "raw_qemu_exit", "run_directory", "duration_s")}),
          flush=True)
    return report


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--timeout", type=int)
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--case", choices=tuple(CASES), default="default",
                        help="product-link-burst: exhaust the product carrier budget; "
                             "product-link-sustained: 513 service-confirmed carrier cycles; "
                             "product-link-outage: one 60 s outage pilot; product-link-cadence: "
                             "513 outages every 30 minutes in one boot (over 256 hours); "
                             "default: product boot smoke; product-link/no-nic: product link cycle and no-NIC "
                             "degraded mode; resolve/link: C4 TEST profiles ending in raw exit 33; relink: "
                             "TEST compositor fault and settings relink, runner-stopped; settings-corrupt/"
                             "settings-fallback/settings-unavailable: product image on a damaged settings "
                             "store, runner-stopped; settings-full: product image with a full private pool; "
                             "settings-write-fail: TEST COMMIT fault. Both refusal cases cold-reopen the disk; "
                             "service-*: TEST faults in the network service and the display")
    parser.add_argument("--machine-shape", choices=tuple(SHAPES), default="default",
                        help="vm-fr: pc-q35-8.2, Nehalem-v1, 1 vCPU, 2 GiB (opt-in; default keeps the gate shape)")
    parser.add_argument("--tpm", choices=TPMS, default="none",
                        help="swtpm-crb: attach a fresh TPM 2.0 swtpm as a CRB TPM; swtpm12-crb: a TPM 1.2 one")
    parser.add_argument("--display-memory", type=int, choices=sorted(DISPLAY_MEMORY), default=4,
                        help="QEMU VGA memory in MiB; pins the one display mode the product case must select "
                             "(4: 1280x720, the VM-FR shape; 16: 1920x1080; 2: 800x600 fallback)")
    parser.add_argument("--inside", nargs="+", help=argparse.SUPPRESS)
    args = parser.parse_args(argv)
    if args.timeout is None:
        args.timeout = 900 if args.case == "product-link-sustained" else 240
        if args.case in TIMED_LINK:
            args.timeout += (TIMED_LINK[args.case] - 1) * PERIOD_S
    if args.display_memory != 4 and args.case not in (*PRODUCT, "storage-start-hang"):
        parser.error("--display-memory applies to product cases and storage-start-hang only")
    if args.tpm != "none" and args.case in SETTINGS_RESTART:
        parser.error(f"{args.case} boots twice and takes no TPM")
    if args.inside:
        return 0 if run(args.timeout, args.bios_rom, args.vga_rom, args.inside, args.case,
                        args.machine_shape, args.tpm, args.display_memory)["passed"] else 1
    require_user_namespace()
    # The child is PID 1 of the new namespaces; killing it removes QEMU too.
    command = ["unshare", "--user", "--map-root-user", "--net", "--mount", "--propagation", "private",
               "--pid", "--fork", "--kill-child", "--", sys.executable, "-B", str(Path(__file__).resolve()),
               "--timeout", str(args.timeout), "--bios-rom", str(args.bios_rom.resolve()),
               "--vga-rom", str(args.vga_rom.resolve()), "--case", args.case]
    # Only non-default options are passed on, so the default command stays unchanged.
    if args.machine_shape != "default":
        command += ["--machine-shape", args.machine_shape]
    if args.tpm != "none":
        command += ["--tpm", args.tpm]
    if args.display_memory != 4:
        command += ["--display-memory", str(args.display_memory)]
    command += ["--inside", *slirp.namespace_ids()]
    try:
        return subprocess.run(command, cwd=Path(__file__).parent, timeout=args.timeout + 60,
                              check=False).returncode
    except subprocess.TimeoutExpired:
        # subprocess.run has killed and waited for unshare; --kill-child removes
        # its namespace init and the QEMU descendants. No native verdict exists.
        report = dict(schema_version=1, passed=False, native_gate=False, case=args.case,
                      error=f"namespace wrapper timed out after {args.timeout + 60}s",
                      command=[Path(arg).name if Path(arg).is_absolute() else arg for arg in command],
                      run_directory=None, records=[], raw_qemu_exit=None)
        private_path(BUILD).mkdir(parents=True, exist_ok=True)
        publish_json(BUILD / report_name(args.case, args.machine_shape, args.tpm, args.display_memory), report)
        print(json.dumps({key: report[key] for key in ("passed", "error", "case")}), flush=True)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
