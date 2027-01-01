"""Validate signed physical hardware evidence; this accepts no hardware by itself.

A record is ``docs/verification/<new-directory>/hw-evidence*.json`` with a
detached OpenSSH signature ``<record>.sig`` over its exact bytes. The record
binds a protocol id and version from ``docs/drivers/physical-protocols.json``,
the HW-FR target from ``docs/drivers/hardware-matrix.json``, the image, source,
sanitised inventory and transcript hashes, the hashes of the raw inventory and
serial log they were derived from (the raw files stay private), the Secure Boot
state, the project-owner role and signer and one confirmation per forbidden
action. Signatures are checked only by the standard ``ssh-keygen -Y verify``
tool; this module implements no cryptography.

Only sanitised files are published (``--sanitise``, ADR-HW-PRIVACY-ISOLATION-20261202 part B). Sanitisation
first checks that the raw inventory agrees with the raw serial log: its PCI functions with the ``HWINV:PCI``
lines and count, its DMAR observation with the ``HWINV:ACPI:DMAR`` line and the kernel's ACPI discovery marker,
its CPUID vendor with the single ``HWINV:CPUID`` line and its Secure Boot state with the single
``HWINV:SECUREBOOT`` line (``1`` enabled, ``0`` disabled, ``ABSENT`` unknown). It then emits default-deny: the
inventory without PCI addresses and revisions, and a transcript of protocol markers only (failure markers without
their content, wildcard tails only in a fixed token grammar, everything else dropped). The validator repeats the
checks on the sanitised pair and requires the transcript to be its own sanitisation. An unknown inventory state
forbids every record that binds that inventory from claiming ``enabled``. A protocol may
be ``ready`` only while none of the owner decisions that block it is open, and a
record is accepted only when the accepted records its protocol requires exist
with the same target, ``source_sha256``, ``source_commit``, raw inventory
SHA-256 and sanitised inventory SHA-256. Every failure rejects the record (fail closed).

Every file in a record directory must also pass the privacy scan (``--scan``, ``--scan-diff``): it rejects the
excluded classes of ADR-HW-PRIVACY-ISOLATION-20261202 part B (addresses, identifiers, personal paths, secrets,
dumps and non-text files) without echoing the matched text. It is a heuristic lint, not proof of absence.
"""
from __future__ import annotations

import argparse
import base64
import codecs
import datetime
import difflib
import fnmatch
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import re
import shutil
import struct
import subprocess
import tomllib

ROOT = Path(__file__).resolve().parents[1]
PROTOCOLS = Path("docs/drivers/physical-protocols.json")
MATRIX = Path("docs/drivers/hardware-matrix.json")
SIGNERS = Path("docs/drivers/hw-allowed-signers")
KERNEL_MANIFEST = Path("kernel/Cargo.toml")
EVIDENCE = ("docs", "verification")
RECORD_GLOB = "hw-evidence*.json"
NAMESPACE = "baryonos-hw-evidence"
PHYSICAL_PROFILE = "HW-FR"
PROTOCOL_IDS = frozenset({"HW-INV", "H05-S5", "H05-S3", "H02-USB", "H03-AV", "H04-NET", "R03-INSTALL",
                          "R02-PERF"})
OWNER_DECISIONS = frozenset({"OD-HW-TARGETS", "OD-HW-BOOT", "OD-HW-DISKS", "OD-HW-CAPTURE", "OD-HW-SIGNERS",
                             "OD-HW-FAMILIES", "OD-HW-PUBLISH", "OD-HW-INV-ROUTE", "OD-HW-POWER"})
# Minimum protocols each owner decision blocks (docs/drivers/HARDWARE-TARGETS.md). The matrix may list more,
# never fewer, so shrinking a decision's `blocks` cannot open a protocol.
REQUIRED_BLOCKS = {
    "OD-HW-TARGETS": PROTOCOL_IDS, "OD-HW-BOOT": PROTOCOL_IDS, "OD-HW-DISKS": PROTOCOL_IDS,
    "OD-HW-CAPTURE": PROTOCOL_IDS, "OD-HW-SIGNERS": PROTOCOL_IDS, "OD-HW-PUBLISH": PROTOCOL_IDS,
    "OD-HW-FAMILIES": frozenset({"H02-USB", "H03-AV", "H04-NET", "R03-INSTALL"}),
    "OD-HW-INV-ROUTE": frozenset({"HW-INV"}), "OD-HW-POWER": frozenset({"H05-S3"}),
}
# Accepted records a protocol requires with the same target, source_sha256, source_commit and inventory SHA-256
# (catalogue preconditions).
PREREQUISITES = {"HW-INV": (), "H05-S5": ("HW-INV",), "H05-S3": ("HW-INV", "H05-S5"), "H02-USB": ("HW-INV",),
                 "H03-AV": ("HW-INV",), "H04-NET": ("HW-INV",), "R03-INSTALL": ("HW-INV", "H02-USB", "H05-S5"),
                 "R02-PERF": ("HW-INV",)}
# Boot and self-test markers that every profile emits; they never identify a device.
GENERIC_MARKERS = frozenset({"BOOT:EBS_OK", "KERNEL:ENTRY", "BOOTINFO:OK", "KS-01:PASS", "KS-02:PASS",
                             "KS-03:PASS", "M1:PASS", "M2:PASS"})
BOOT_MARKER = "BOOT:EBS_OK"
HWINV_DMAR_FORMAT = "HWINV:ACPI:DMAR=<PRESENT|ABSENT>:DRHD=<n>"
HWINV_DMAR_MARKER = "HWINV:ACPI:DMAR=*"
HWINV_PCI_FORMATS = ("HWINV:PCI:<ssss>:<bb>:<dd>.<f>:<vendor>:<device>:<class>:<subclass>:<prog_if>:<revision>",
                     "HWINV:PCI:COUNT=<n>")
HWINV_PCI_COUNT_MARKER = "HWINV:PCI:COUNT=*"
PCI_FIELDS = ("address", "vendor", "device", "class", "subclass", "prog_if", "revision")
# Kernel ACPI discovery outcomes (kernel/src/m2/acpi.rs report(), crates/boot-protocol/src/acpi.rs) and the
# inventory DMAR observation each one allows: (acpi.dmar, minimum drhd_units, maximum drhd_units).
KERNEL_DMAR_STATES = {"ACPI:UNAVAILABLE:NO_DMAR": ("absent", 0, 0),
                      "ACPI:UNAVAILABLE:NO_DMAR_UNITS": ("present", 0, 0),
                      "ACPI:DISCOVERY:MCFG_DMAR": ("present", 1, None)}
CONTAINED_SUFFIX = ":BUS_MASTER:CONTAINED"
# PCI (class, subclass, prog_if) the bound inventory must list for a protocol device.
DEVICE_PCI_CLASS = {"xhci": ("0c", "03", "30")}
# Bind the selected installation transport to the controller reported by the inventory.
INSTALL_PCI_CLASS = {"NVME": ("01", "08", "02"), "AHCI": ("01", "06", "01")}
MAX_DRHD = 64
BASELINE_FORBIDDEN = ("no-firmware-flash", "no-firmware-settings-save", "no-bootorder-change",
                      "removable-media-only", "no-internal-disk-access", "no-secure-boot-key-change",
                      "no-personal-data")
RECORD_SCHEMA = 2
RECORD_KEYS = ("schema", "kind", "protocol", "profile", "target", "devices", "image", "source_sha256",
               "source_commit", "inventory", "transcript", "raw_inventory_sha256", "raw_serial_log_sha256",
               "secure_boot", "operator", "signer", "date", "safety_confirmations", "steps", "dma_posture", "passed",
               "notes", "rig")
# A role, never a name: the signer principal identifies the key holder (ADR-HW-PRIVACY-ISOLATION-20261202).
OPERATOR = "project-owner"
SANITISED_SCHEMA = 3
SANITISED_KIND = "baryonos-hw-inventory-sanitised"
SANITISED_PCI_FIELDS = ("vendor", "device", "class", "subclass", "prog_if")
# Inventory summary markers kept in every protocol's transcript (the validator cross-checks them everywhere).
SUMMARY_MARKERS = ("HWINV:CPUID:*", "HWINV:SECUREBOOT=*", "HWINV:ACPI:DMAR=*", "HWINV:PCI:COUNT=*")
TOP_KEYS = {"schema", "namespace", "allowed_signers", "scope", "signing", "forbidden_action_catalogue",
            "baseline_forbidden_actions", "record_fields", "inventory_format", "hwinv_marker_format",
            "sanitisation", "protocols"}
PROTOCOL_KEYS = {"id", "version", "criterion", "fr_rows", "title", "profile", "devices", "image", "status",
                 "blocking_reasons", "markers_implemented", "preconditions", "prerequisites", "steps",
                 "required_markers", "failure_markers", "device_markers", "forbidden_actions", "recovery_route",
                 "evidence_fields", "rig"}
# Measurement rigs a protocol may require; a record carries a rig object exactly when its protocol names one.
RIG_KINDS = frozenset({"input-to-display"})
# The R02 rig object (docs/verification/r02-physical-protocol-20261202/PROTOCOL.md sections 2, 4 and 8): only
# model-level facts and hashes; samples and calibration statistics live in the bound, sanitised results files.
RIG_KEYS = {"kind", "method", "firmware_sha256", "firmware_source_commit", "usb_interfaces", "usb_speed",
            "poll_interval_us", "logging", "placements", "armed_after_desktop_marker", "calibration_passed",
            "results"}
RIG_METHOD = re.compile(r"r02-physical-protocol(?:-[a-z0-9]+)*-([0-9]{8})")
RIG_METHOD_FIRST = "20261202"  # the frozen method; later dated amendment directories may supersede it
# PCI vendors that only appear on emulated or paravirtual hardware.
HYPERVISOR_PCI_VENDORS = {"1af4": "virtio", "1b36": "QEMU", "1234": "QEMU/Bochs display",
                          "15ad": "VMware", "80ee": "VirtualBox"}
POSTURES = {"trusted kernel transport", "VT-d contained", "unsupported"}
KEY_TYPES = {"ssh-ed25519", "sk-ssh-ed25519@openssh.com", "ecdsa-sha2-nistp256", "ecdsa-sha2-nistp384",
             "ecdsa-sha2-nistp521", "sk-ecdsa-sha2-nistp256@openssh.com"}
HEX64 = re.compile(r"[0-9a-f]{64}")
HEX40 = re.compile(r"[0-9a-f]{40}")
HEX4 = re.compile(r"[0-9a-f]{4}")
HEX2 = re.compile(r"[0-9a-f]{2}")
PCI_ADDRESS = re.compile(r"[0-9a-f]{4}:[0-9a-f]{2}:[0-1][0-9a-f]\.[0-7]")
MARKER = re.compile(r"[A-Z0-9][A-Z0-9_:=.-]*\*?")
PRINCIPAL = re.compile(r"[A-Za-z0-9][A-Za-z0-9._+-]*(?:@[A-Za-z0-9][A-Za-z0-9.-]*)?")
SIGNER_LINE = re.compile(r"(?P<principals>\S+)\s+(?:(?P<options>\S+)\s+)?"
                         r"(?P<keytype>(?:ssh|ecdsa|sk)-\S+)\s+(?P<key>[A-Za-z0-9+/]+={0,2})(?:\s+\S.*)?")
OPTION = re.compile(r'(cert-authority|namespaces="[^"]*"|valid-(?:after|before)="?[0-9]{8,14}Z?"?)(?:,|$)')
HWINV_PCI = re.compile(r"HWINV:PCI:[0-9a-f]{4}:[0-9a-f]{2}:[0-9a-f]{2}\.[0-7]:([0-9a-f]{4}):", re.IGNORECASE)
HWINV_DMAR = re.compile(r"HWINV:ACPI:DMAR=(PRESENT|ABSENT):DRHD=(0|[1-9][0-9]?)")
# What the firmware says about the TPM: its start method and the address of its control area. As short as a PCI line, so that it fits in a column of the screen.
# The inventory JSON has no field for it, and sanitising drops the line.
HWINV_TPM2 = re.compile(r"HWINV:ACPI:TPM2=(?:ABSENT|UNCLEAR|(?:0|[1-9][0-9]{0,9}):[0-9a-f]{16})")
# Whether the kernel could refuse the interrupts of devices, or why not (#1857). Left out of the JSON in the same way.
HWINV_INTERRUPTS = re.compile(r"HWINV:ACPI:INTERRUPTS=(?:CLOSABLE|NO_UNIT|FIRMWARE|HARDWARE|IN_USE|UNUSABLE)")
# What stands after the PCI count: IOMMUs, the DMAR table, and the ports, disks and USB controllers. Left out of the JSON too.
_HWINV_AT = r"[0-9a-f]{2}:[01][0-9a-f]\.[0-7]"
HWINV_DETAIL = re.compile(
    r"HWINV:(?:UNIT:(?:[0-9]|1[0-5]):E?CAP=[0-9a-f]{16}|(?:DMAR|IVRS):[0-9a-f]{3}:(?:[0-9a-f]{2}){1,12}|MORE"
    rf"|CFG:{_HWINV_AT}:[0-9a-f]{{2}}:[0-9a-f]{{8}}|PORT:{_HWINV_AT}:[0-9a-f]{{6}}(?::[01][0-9a-f]:[01])?"
    rf"|ERRORS:{_HWINV_AT}(?::[0-9a-f]{{4}}){{3}}"
    rf"|ACS:{_HWINV_AT}:(?:ABSENT|UNCLEAR|[0-9a-f]{{4}}:[0-9a-f]{{4}})"
    rf"|IOMMU:{_HWINV_AT}:(?:OK|NO_PORT|TABLE|WIDTH|STRUCTURE|UNIT|REGISTERS|SPECIAL|RESERVED)"
    rf"|LEGACY:{_HWINV_AT}:(?:ABSENT|UNCLEAR|[0-9a-f]{{8}}:[0-9a-f]{{8}})"
    rf"|MSIX:{_HWINV_AT}:[0-9a-f]{{4}}(?::[0-9a-f]{{8}}){{2}}|BAR:{_HWINV_AT}:[0-5]:[0-9a-f]{{8}})")
# Lowercase hex exactly as in the inventory; any other line naming HWINV:PCI: is malformed.
HWINV_PCI_LINE = re.compile(r"HWINV:PCI:([0-9a-f]{4}:[0-9a-f]{2}:[0-1][0-9a-f]\.[0-7]):([0-9a-f]{4}):([0-9a-f]{4}):"
                            r"([0-9a-f]{2}):([0-9a-f]{2}):([0-9a-f]{2}):([0-9a-f]{2})")
HWINV_PCI_COUNT = re.compile(r"HWINV:PCI:COUNT=(0|[1-9][0-9]{0,3})")
KERNEL_DMAR = re.compile(r"ACPI:(?:UNAVAILABLE:NO_DMAR(?:_UNITS)?|DISCOVERY:MCFG_DMAR)")
CPUID_VENDOR = re.compile(r"[ -~]{12}")
HWINV_CPUID = re.compile(rf"HWINV:CPUID:VENDOR=({CPUID_VENDOR.pattern}):HYPERVISOR=([01])")
# CPUID leaf 0 vendor IDs of x86-64 processors. The inventory is published, so default deny: an unlisted vendor
# string is rejected even when no HWINV:CPUID line binds it, and a new vendor needs an entry here first.
CPUID_VENDORS = frozenset({"GenuineIntel", "AuthenticAMD", "HygonGenuine", "CentaurHauls", "  Shanghai  "})
HWINV_SECUREBOOT = re.compile(r"HWINV:SECUREBOOT=(0|1|ABSENT)")
# Inventory secure_boot value each HWINV:SECUREBOOT observation requires; an absent variable is unknown, not disabled.
SECUREBOOT_STATES = {"1": "enabled", "0": "disabled", "ABSENT": "unknown"}
# The START marker reports the playback duration that sets the completion deadline (H03-AV step S7).
HDA_START = re.compile(r"HDA:PLAYBACK:START:MS=([1-9][0-9]{0,5})")
INSTALL_TARGET = "INSTALL:TARGET:"
_PCI_BDF = r"[0-9a-f]{4}:[0-9a-f]{2}:[01][0-9a-f]\.[0-7]"
_PM1 = r"0x[0-9a-f]{4}:SLP_TYP=[0-7]:SCI_EN=[01]"
# Full-line grammar of every non-failure wildcard marker: a transcript keeps a wildcard line only when it matches,
# and a catalogue wildcard marker without a grammar is rejected. Emitted today: HWINV (kernel/src/m2/hw_inventory.rs),
# G0:FRAMEBUFFER (kernel/src/graphics.rs), POWER:S5:PM1A (kernel/src/m2/power.rs), HDA:PLAYBACK:START. The
# POWER:S3, HDA:CODEC (codec vendor and device id) and INSTALL:TARGET forms are the contract for emitters that do
# not exist yet; their protocols stay blocked until markers_implemented.
LINE_GRAMMARS = {
    "HWINV:CPUID:*": HWINV_CPUID, "HWINV:SECUREBOOT=*": HWINV_SECUREBOOT, HWINV_DMAR_MARKER: HWINV_DMAR,
    HWINV_PCI_COUNT_MARKER: HWINV_PCI_COUNT, "HDA:PLAYBACK:START:*": HDA_START,
    "G0:FRAMEBUFFER:*": re.compile(r"G0:FRAMEBUFFER:[1-9][0-9]{0,4}:[1-9][0-9]{0,4}:[1-9][0-9]{0,5}:[0-9]{1,2}"),
    "POWER:S5:PM1A=*": re.compile(rf"POWER:S5:PM1A={_PM1}"), "POWER:S3:PM1A=*": re.compile(rf"POWER:S3:PM1A={_PM1}"),
    "HDA:CODEC:*": re.compile(r"HDA:CODEC:[0-9a-f]{4}:[0-9a-f]{4}"),
    "INSTALL:TARGET:*": re.compile(rf"INSTALL:TARGET:(?:USB-MSC|NVME|AHCI):{_PCI_BDF}"),
    "INSTALL:TARGET:NVME:*": re.compile(rf"INSTALL:TARGET:NVME:{_PCI_BDF}"),
    "INSTALL:TARGET:AHCI:*": re.compile(rf"INSTALL:TARGET:AHCI:{_PCI_BDF}"),
}
# Point sizes of uncompressed SEC1 points (RFC 5656 section 3.1).
EC_POINT_SIZES = {"nistp256": 65, "nistp384": 97, "nistp521": 133}
MAX_JSON, MAX_LOG, MAX_SIG, MAX_SIGNERS = 1 << 20, 4 << 20, 64 << 10, 64 << 10


class EvidenceError(ValueError):
    """A physical evidence input is rejected; the message states why."""


def _require(condition: bool, message: str) -> None:
    if not condition:
        raise EvidenceError(message)


def _member(value: object, allowed) -> bool:
    """Set membership for untrusted JSON values; a list or object never raises TypeError."""
    return isinstance(value, str) and value in allowed


def repo_file(root: Path, name: str) -> Path:
    """Resolve a canonical repository-relative POSIX path to an existing file inside root."""
    _require(isinstance(name, str) and name != "", "reference must be a non-empty path")
    relative = PurePosixPath(name)
    _require(not relative.is_absolute() and relative.as_posix() == name and ".." not in relative.parts
             and "\\" not in name and ":" not in name, f"noncanonical repository path {name!r}")
    try:
        path = (root / name).resolve(strict=True)
    except OSError as error:
        raise EvidenceError(f"missing file {name}") from error
    _require(path.is_relative_to(root) and path.is_file(), f"{name} is outside the repository or not a file")
    # A symlink (or a path through a symlinked directory) would let a location rule judge a different file
    # than the one read; only the named file itself is accepted.
    _require(path.relative_to(root).as_posix() == name, f"{name} is a symlink or aliased path (fail closed)")
    return path


def _read(path: Path, limit: int) -> bytes:
    with path.open("rb") as stream:
        data = stream.read(limit + 1)
    _require(len(data) <= limit, f"{path.name} exceeds {limit} bytes")
    return data


def _json(path: Path) -> object:
    try:
        return json.loads(_read(path, MAX_JSON))
    except (UnicodeDecodeError, json.JSONDecodeError) as error:
        raise EvidenceError(f"{path.name} is not valid JSON: {error}") from error


# Privacy scan (ADR-HW-PRIVACY-ISOLATION-20261202, part B). A lint over text that is about to be published. It names
# the file, line and rule of every hit and never echoes the matched text, so a scan log cannot republish what it
# caught. It is a heuristic and no proof of absence: it backs up default-deny sanitisation (only allowlisted fields
# are emitted) and owner review; it replaces neither. Values written as <placeholder> are accepted.
# Bracketed literals such as [~] keep this file from matching its own patterns.
# Two tiers: "public" rules hold for any public repository text (the owner's binding list: home paths, usernames,
# hostnames, MAC and IP addresses, serials, keys and credentials); "physical" adds UUIDs, hex dumps and default-deny
# for non-text files, for physical evidence directories.
_HEX = r"[0-9A-Fa-f]"
# A key followed by a concrete identifier-like value; a placeholder (<x>, [x], {x}) or a call such as f(...) is not.
_VALUE = r"""["']?\s*[:=]\s*["']?(?P<value>[A-Za-z0-9][A-Za-z0-9._@/+-]*+)(?![\w.@/+-]*\()"""
# Project-defined synthetic identifiers of QEMU runs (never hardware): virtio serials and NIC addresses.
SYNTHETIC_SERIAL_PREFIX = "NOS-"
SYNTHETIC_MAC_PREFIXES = ("52:54:00:", "02:00:00:00:00:", "ff:ff:ff:ff:ff:ff", "00:00:00:00:00:00")


def _ipv4_allowed(match: re.Match) -> bool:
    octets = [int(part) for part in match[0].split(".")]
    inverse = ~int.from_bytes(bytes(octets), "big") & 0xFFFFFFFF
    # Leading 0 or 255 is only the unspecified address, broadcast or a netmask (contiguous leading ones).
    return ((octets[0] in (0, 255) and inverse & (inverse + 1) == 0)
            or octets[0] == 127 or octets[:3] == [10, 0, 2]  # loopback, QEMU user net
            or octets[:3] in ([192, 0, 2], [198, 51, 100], [203, 0, 113]))  # RFC 5737 documentation ranges


def _uuid_allowed(match: re.Match) -> bool:
    return match[0].lower() in ("00000000-0000-0000-0000-000000000000", "c12a7328-f81f-11d2-ba4b-00a0c93ec93b")


def _mac_allowed(match: re.Match) -> bool:
    return match[0].lower().replace("-", ":").startswith(SYNTHETIC_MAC_PREFIXES)


def _serial_allowed(match: re.Match) -> bool:
    value = match["value"]
    # A serial number carries a digit; "serial: PASS" is a test result, not an identifier.
    return value.startswith(SYNTHETIC_SERIAL_PREFIX) or not any(ch.isdigit() for ch in value)


_IPV6_HEAD = r"(?:[23][0-9A-Fa-f]{3}|[Ff][CcDd][0-9A-Fa-f]{2}|[Ff][Ee][89ABab][0-9A-Fa-f])"  # global, ULA, link-local
# (rule, tier, pattern, allowed(match) or None); a line is a hit when some match is not allowed.
PRIVACY_RULES = (
    ("mac-address", "public", re.compile(rf"(?<![0-9A-Za-z:-])(?:{_HEX}{{2}}[:-]){{5}}{_HEX}{{2}}(?![0-9A-Za-z:-])"),
     _mac_allowed),
    ("ipv4-address", "public",
     re.compile(r"(?<![\w.-])(?:(?:25[0-5]|2[0-4]\d|1?\d?\d)\.){3}(?:25[0-5]|2[0-4]\d|1?\d?\d)(?![\w-]|\.\d)"),
     _ipv4_allowed),
    ("ipv6-address", "public", re.compile(rf"(?<![\w:.]){_IPV6_HEAD}:(?:(?:{_HEX}{{1,4}}:){{2,6}}{_HEX}{{1,4}}"
                                          rf"|(?:{_HEX}{{1,4}}:){{0,5}}:{_HEX}{{1,4}}(?::{_HEX}{{1,4}}){{0,5}})"
                                          r"(?![\w:])"), None),
    ("home-path", "public", re.compile(r"(?:(?<![\w.])(?:/home|/Users|/run/media|/media)/(?![<{])[^\s/\"'<>]+"
                                       r"|(?<![\w.])/roo[t]/\S|(?<![\w.])[~]/\S"
                                       r"|(?i:[A-Z]:\\+Users\\+)(?![<{])[^\s\\\"'<>]+)"), None),
    ("serial-number", "public",
     re.compile(r"(?i)\b(?:serial(?:[ _-]?(?:number|no|nr))?|s/n|service[ _-]?tag|asset[ _-]?tag)" + _VALUE),
     _serial_allowed),
    ("hostname", "public",
     re.compile(r"(?i)\b(?:host[ _-]?name|computer[ _-]?name|node[ _-]?name|machine[ _-]?name)" + _VALUE
                + r"|\b[a-z0-9-]+\.(?:local|lan|localdomain|home\.arpa)\b(?!\()"), None),
    ("username", "public", re.compile(r"(?i)\b(?:user[ _-]?name|login[ _-]?name|logname)" + _VALUE), None),
    ("network-credential", "public",
     re.compile(r"(?i)\b(?:ssid|psk|wpa[ _-]?passphrase|wifi[ _-]?password)" + _VALUE), None),
    ("tpm-identity", "public",
     re.compile(r"(?i)\b(?:ek[ _-]?(?:pub|cert|public)|tpm[ _-]?(?:identity|serial|ek))" + _VALUE), None),
    ("private-key", "public", re.compile(r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----"), None),
    ("credential", "public", re.compile(r"(?i)\b(?:api[ _-]?key|secret|token|passw(?:or)?d|passphrase)"
                                        r"""["']?\s*[:=]\s*["']?(?![<\[{])[A-Za-z0-9+/_.=-]{12,}"""
                                        r"|\b(?:gh[pousr]_[A-Za-z0-9]{36,}|AKIA[0-9A-Z]{16}"
                                        r"|xox[baprs]-[A-Za-z0-9-]{10,})\b"), None),
    ("uuid", "physical", re.compile(rf"(?<![0-9A-Za-z]){_HEX}{{8}}-{_HEX}{{4}}-{_HEX}{{4}}-{_HEX}{{4}}-{_HEX}{{12}}"
                                    r"(?![0-9A-Za-z])"), _uuid_allowed),
    ("binary-dump", "physical", re.compile(rf"(?<![0-9A-Fa-f])[0-9A-Fa-f]{{130,}}(?![0-9A-Fa-f])"
                                           rf"|^\s*{_HEX}{{6,8}}:?\s+(?:{_HEX}{{2}}\s+){{8,}}"), None),
)
PRIVACY_MAX_FILES = 256
PRIVACY_DIFF_PATHS = ("docs/verification", "docs/drivers")


def scan_text(text: str, physical: bool = True) -> list[tuple[int, str]]:
    """Return (line number, rule) for every line of text that hits a privacy rule; the match is never returned.

    physical=False applies only the public tier."""
    findings = []
    for number, line in enumerate(text.splitlines(), 1):
        for rule, tier, pattern, allowed in PRIVACY_RULES:
            if (physical or tier == "public") and any(allowed is None or not allowed(match)
                                                      for match in pattern.finditer(line)):
                findings.append((number, rule))
    return findings


def _shown(label: str, physical: bool) -> tuple[str, list[str]]:
    """Return the label to print and the rules the name itself hits; a name that hits a rule is never printed."""
    found = [rule for _, rule in scan_text(label, physical)]
    return ("<redacted-name>" if found else label), found


def _git_unquote(name: str) -> str:
    """Undo git's C-style quoting of an odd path name (quotes, backslashes, control and octal escapes)."""
    if len(name) > 1 and name[0] == name[-1] == '"':
        return codecs.escape_decode(name[1:-1].encode())[0].decode("utf-8", "replace")
    return name


def scan_bytes(label: str, data: bytes, physical: bool = True) -> list[str]:
    """Scan one file's bytes and its name. In the physical tier anything that is not UTF-8 text is rejected: a
    photograph, dump or archive cannot be judged by this scanner, so default-deny applies."""
    label, found = _shown(label, physical)
    problems = [f"{label}: file name: {rule}" for rule in found]
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError:
        return problems + ([f"{label}: not UTF-8 text (default deny)"] if physical else [])
    if "\x00" in text:
        return problems + ([f"{label}: contains NUL bytes (default deny)"] if physical else [])
    return problems + [f"{label}:{number}: {rule}" for number, rule in scan_text(text, physical)]


def scan_files(root: Path, directory: Path, physical: bool = True) -> list[str]:
    """Scan every file below directory, not following symlinks; returns problems, empty when clean."""
    relative = directory.relative_to(root).as_posix()
    top = "<root>" if relative == "." else _shown(relative, physical)[0]
    _require(directory.is_dir(), f"{top}: not a directory")

    def unreadable(error: OSError) -> None:
        raise EvidenceError(f"{top}: a directory below it is unreadable")  # OSError text would echo a local path

    problems, count = [], 0
    def entries():  # lazy, so the file limit stops the walk early; os.walk does not follow symlinked directories
        for parent, dirs, files in os.walk(directory, onerror=unreadable):
            dirs.sort()
            yield from (Path(parent, name) for name in sorted(dirs + files))

    for path in entries():
        label = path.relative_to(root).as_posix()
        if path.is_symlink():
            problems.append(f"{_shown(label, physical)[0]}: symlink or aliased path (default deny)")
        elif path.is_file():
            count += 1
            if count > PRIVACY_MAX_FILES:
                return problems + [f"{top}: more than {PRIVACY_MAX_FILES} files"]
            try:
                data = _read(path, MAX_LOG)
            except (OSError, EvidenceError):  # their messages carry the unredacted name
                problems.append(f"{_shown(label, physical)[0]}: unreadable or larger than {MAX_LOG} bytes "
                                "(default deny)")
                continue
            problems.extend(scan_bytes(label, data, physical))
        elif not path.is_dir():  # FIFO, socket or device: never opened, as reading a FIFO can block
            problems.append(f"{_shown(label, physical)[0]}: special file (default deny)")
    return problems


def scan_diff(root: Path, base: str, pathspecs: tuple[str, ...] = PRIVACY_DIFF_PATHS,
              physical: bool = False) -> list[str]:
    """Scan the lines and file names added or changed against base (a git revision) below the pathspecs.

    Removed lines are ignored, so a change that only sanitises existing text passes. The public tier applies by
    default; physical=True adds the physical rules and rejects every changed binary file and non-UTF-8 line.
    Text conversion is off, and in the public tier a file git shows as binary (real binary content or a "-diff"
    attribute) is scanned blob by blob, so an attribute or diff driver cannot hide added text.
    """
    _require(re.fullmatch(r"[0-9A-Za-z][0-9A-Za-z._/~^-]*", base) is not None, f"unsafe revision {base!r}")
    run = subprocess.run(["git", "-C", str(root), "-c", "core.quotepath=off", "diff", "--unified=0", "--no-color",
                          "--no-ext-diff", "--no-textconv", "--find-renames", "--src-prefix=a/", "--dst-prefix=b/",
                          "--diff-filter=ACMRT", base,
                          "--", *pathspecs],
                         capture_output=True, check=False)
    _require(run.returncode == 0, f"git diff against {base!r} failed")
    problems, path, label, number, in_hunk, source = [], "", "", 0, False, ""

    def destination(name: str) -> None:
        nonlocal path, label
        if name != path:  # each file section names its destination once
            path = name
            label, found = _shown(name, physical)
            problems.extend(f"{label}: file name: {rule}" for rule in found)

    # Split on newlines only: str.splitlines() would also break an added line at form feeds and similar.
    for line in run.stdout.split(b"\n"):
        try:
            raw, utf8 = line.decode("utf-8"), True
        except UnicodeDecodeError:
            raw, utf8 = line.decode("utf-8", "replace"), False
        if raw.startswith("diff --git "):
            in_hunk, path, label, source = False, "", "", ""
            # "a/P b/P": the name is taken from the header, so a rename-only or binary change is named too; a
            # rename's old name is not scanned (it may be what the change removes), its "rename to" line follows.
            rest = raw[len("diff --git "):]
            half = len(rest) // 2
            if rest[half:half + 1] == " " and rest[:half].replace("a/", "b/", 1) == rest[half + 1:]:
                destination(_git_unquote(rest[half + 1:])[2:])
        elif raw.startswith("@@"):
            in_hunk = True
            hunk = re.match(r"@@ -\S+ \+(\d+)", raw)
            number = int(hunk[1]) if hunk else 0
        elif in_hunk:
            if raw.startswith("+"):  # inside a hunk "+++" is an added line that begins with "++"
                if physical and not utf8:
                    problems.append(f"{label}:{number}: not UTF-8 text (default deny)")
                elif physical and "\x00" in raw:  # git treats NUL after its 8000-byte probe as text
                    problems.append(f"{label}:{number}: NUL byte (default deny)")
                else:
                    problems.extend(f"{label}:{number}: {rule}" for _, rule in scan_text(raw[1:], physical))
                number += 1
        elif raw.startswith(("rename from ", "copy from ")):  # the base blob of a renamed or copied file
            source = _git_unquote(raw.split(" from ", 1)[1])
        elif raw.startswith(("rename to ", "copy to ")):
            destination(_git_unquote(raw.split(" to ", 1)[1]))
        elif raw.startswith(("+++ b/", '+++ "b/')):
            destination(_git_unquote(raw[4:])[2:])
        elif raw.startswith("Binary files ") and physical:
            problems.append(f"{label}: binary file changed (default deny)")
        elif raw.startswith("Binary files "):
            problems.extend(f"{label}:{number}: {rule}" for number, rule in _binary_added(root, base, path, source))
    return problems


# Leading bytes of compressed and image formats (gzip, zip, xz, zstd, PNG, JPEG; WebP is checked separately).
BINARY_SIGNATURES = (b"\x1f\x8b", b"PK\x03\x04", b"PK\x05\x06", b"\xfd7zXZ\x00", b"\x28\xb5\x2f\xfd",
                     b"\x89PNG\r\n\x1a\n", b"\xff\xd8\xff")


def _binary_format(data: bytes) -> bool:
    return data.startswith(BINARY_SIGNATURES) or (data[:4] == b"RIFF" and data[8:12] == b"WEBP")


def _blob_lines(data: bytes) -> list[str]:
    """Lines of a blob with NUL bytes dropped, so UTF-16 text of ASCII characters still reads as text."""
    return data.replace(b"\x00", b"").decode("utf-8", "replace").splitlines()


def _binary_added(root: Path, base: str, path: str, source: str = "") -> list[tuple[int, str]]:
    """Public-tier (line, rule) hits in the lines the working-tree file adds against its base blob.

    The base blob is read at source (the "rename from" or "copy from" path) when the file was renamed or copied.
    A file that starts with a compressed or image signature is skipped: such bytes match the public rules by chance
    (a sanitised .json.gz did), and tools/privacy_diff_scan.py checks them in CI. Any other content is scanned with
    invalid UTF-8 replaced, so one stray byte cannot hide an added line (fail closed: it may over-report)."""
    target = root / path
    try:
        _require(path != "", "binary change without a file name")
        data = os.readlink(target).encode() if target.is_symlink() else target.read_bytes()
    except OSError:  # its message would echo a local path
        raise EvidenceError("a changed binary file is unreadable (fail closed)") from None
    if _binary_format(data):
        return []
    new = _blob_lines(data)
    old = subprocess.run(["git", "-C", str(root), "cat-file", "blob", f"{base}:{source or path}"], capture_output=True)
    old_lines = _blob_lines(old.stdout) if old.returncode == 0 else []
    added = [index for tag, _, _, start, end in difflib.SequenceMatcher(None, old_lines, new, autojunk=False)
             .get_opcodes() if tag in ("insert", "replace") for index in range(start, end)]
    return [(index + 1, rule) for index in added for _, rule in scan_text(new[index], physical=False)]


def _text_list(value: object, label: str, *, empty: bool = False) -> list[str]:
    _require(isinstance(value, list) and (empty or value)
             and all(isinstance(item, str) and item.strip() for item in value), f"{label} must be a list of text")
    return value


def _matrix(root: Path) -> dict:
    matrix = _json(repo_file(root, MATRIX.as_posix()))
    _require(isinstance(matrix, dict) and isinstance(matrix.get("profiles"), list), "invalid hardware matrix")
    return matrix


def matrix_profile(root: Path, matrix: dict | None = None) -> tuple[str | None, set[str]]:
    """Return the HW-FR target (None when unselected) and its device ids."""
    matrix = _matrix(root) if matrix is None else matrix
    found = [p for p in matrix["profiles"] if isinstance(p, dict) and p.get("id") == PHYSICAL_PROFILE]
    _require(len(found) == 1 and found[0].get("kind") == "hardware", "hardware matrix lacks one HW-FR profile")
    target = found[0].get("target")
    _require(target is None or (isinstance(target, str) and target.strip()), "invalid HW-FR target")
    devices = found[0].get("devices")
    _require(isinstance(devices, list), "invalid HW-FR devices")
    return target, {d.get("id") for d in devices if isinstance(d, dict)}


def decision_problem(decision: object) -> str | None:
    """Why one hardware-matrix owner_decisions entry is malformed, or None (shared with tools/hw_matrix.py)."""
    if (not isinstance(decision, dict) or not {"id", "decision", "status", "blocks"} <= set(decision)
            or not set(decision) <= {"id", "decision", "status", "blocks", "reference"}):
        return "invalid owner decision"
    ident, blocks = decision["id"], decision["blocks"]
    if not _member(ident, OWNER_DECISIONS):
        return "unknown or duplicate owner decision"
    if not isinstance(decision["decision"], str) or not decision["decision"].strip():
        return "owner decision lacks a question"
    if (not isinstance(blocks, list) or not blocks or not all(_member(block, PROTOCOL_IDS) for block in blocks)
            or len(set(blocks)) != len(blocks)):
        return "owner decision must block known physical protocols"
    if not set(blocks) >= REQUIRED_BLOCKS[ident]:
        return (f"{ident} blocks fewer protocols than the documented minimum "
                f"({', '.join(sorted(REQUIRED_BLOCKS[ident]))})")
    reference = decision.get("reference")
    if decision["status"] != "open" and (decision["status"] != "decided" or not isinstance(reference, str)
                                         or not reference.strip()):
        return "a decided owner decision needs a reference"
    return None


def open_blockers(matrix: dict) -> dict[str, list[str]]:
    """Map every protocol to the owner decisions that still block it (fail closed).

    A decision is closed only when exactly one entry carries its id, the entry is valid under
    decision_problem() (the hardware-matrix rules, including the REQUIRED_BLOCKS minimum) and its status is
    ``decided`` with a non-empty ``reference``. An open decision blocks its listed protocols plus
    REQUIRED_BLOCKS. Missing, duplicate or malformed entries stay open; an unknown entry blocks every protocol;
    a matrix without ``owner_decisions`` (schema 1) blocks every protocol.
    """
    blockers: dict[str, set[str]] = {ident: set() for ident in PROTOCOL_IDS}
    decisions = matrix.get("owner_decisions")
    if not isinstance(decisions, list):
        for found in blockers.values():
            found.add("owner decisions not recorded")
        return {ident: sorted(found) for ident, found in blockers.items()}
    entries: dict[str, list[dict]] = {}
    for entry in decisions:
        ident = entry.get("id") if isinstance(entry, dict) else None
        if isinstance(ident, str) and ident in OWNER_DECISIONS:
            entries.setdefault(ident, []).append(entry)
            continue
        for found in blockers.values():
            found.add(ident if isinstance(ident, str) else "malformed owner decision")
    for ident in OWNER_DECISIONS:
        found = entries.get(ident, [])
        if len(found) == 1 and found[0].get("status") == "decided" and decision_problem(found[0]) is None:
            continue
        listed = {block for entry in found if isinstance(entry.get("blocks"), list)
                  for block in entry["blocks"] if _member(block, PROTOCOL_IDS)}
        for protocol in listed | REQUIRED_BLOCKS[ident]:
            blockers[protocol].add(ident)
    return {ident: sorted(found) for ident, found in blockers.items()}


def _kernel_features(root: Path) -> set[str]:
    try:
        manifest = tomllib.loads(_read(repo_file(root, KERNEL_MANIFEST.as_posix()), MAX_JSON).decode("utf-8"))
    except (UnicodeDecodeError, tomllib.TOMLDecodeError) as error:
        raise EvidenceError(f"invalid {KERNEL_MANIFEST}: {error}") from error
    features = manifest.get("features")
    _require(isinstance(features, dict), f"{KERNEL_MANIFEST} has no feature table")
    return set(features)


def load_protocols(root: Path = ROOT) -> dict[str, dict]:
    """Validate the protocol catalogue against the matrix, kernel features and this validator."""
    root = root.resolve(strict=True)
    doc = _json(repo_file(root, PROTOCOLS.as_posix()))
    _require(isinstance(doc, dict) and set(doc) == TOP_KEYS, "protocol catalogue has unknown or missing keys")
    _require(type(doc["schema"]) is int and doc["schema"] == 2, "unknown protocol catalogue schema")
    _require(doc["namespace"] == NAMESPACE and doc["allowed_signers"] == SIGNERS.as_posix(),
             "protocol catalogue namespace or signer file differs from the validator")
    _require(doc["record_fields"] == list(RECORD_KEYS), "record_fields differ from the validator's record schema")
    _require(isinstance(doc["sanitisation"], dict) and doc["sanitisation"]
             and all(isinstance(v, str) and v.strip() for v in doc["sanitisation"].values()),
             "sanitisation must describe the transform as text")
    catalogue = doc["forbidden_action_catalogue"]
    _require(isinstance(catalogue, dict) and all(isinstance(v, str) and v.strip() for v in catalogue.values()),
             "invalid forbidden-action catalogue")
    _require(doc["baseline_forbidden_actions"] == list(BASELINE_FORBIDDEN)
             and set(BASELINE_FORBIDDEN) <= set(catalogue), "baseline forbidden actions differ from the validator")
    formats = doc["hwinv_marker_format"]
    _require(isinstance(formats, list) and all(isinstance(f, str) for f in formats)
             and {HWINV_DMAR_FORMAT, *HWINV_PCI_FORMATS} <= set(formats),
             f"hwinv_marker_format must list {HWINV_DMAR_FORMAT} and {' and '.join(HWINV_PCI_FORMATS)}")
    matrix = _matrix(root)
    target, devices = matrix_profile(root, matrix)
    blockers = open_blockers(matrix)
    if target is None:  # as in tools/hw_matrix.py: OD-HW-TARGETS cannot be decided without a selected target
        for found in blockers.values():
            if "OD-HW-TARGETS" not in found:
                found.append("OD-HW-TARGETS")
    features = _kernel_features(root)
    protocols: dict[str, dict] = {}
    _require(isinstance(doc["protocols"], list), "protocols must be a list")
    for protocol in doc["protocols"]:
        _require(isinstance(protocol, dict) and set(protocol) == PROTOCOL_KEYS, "protocol has unknown or missing keys")
        ident = protocol["id"]
        _require(protocol["rig"] is None or protocol["rig"] in RIG_KINDS, f"{ident}: unknown rig")
        _require(ident in PROTOCOL_IDS and ident not in protocols, f"unknown or duplicate protocol {ident!r}")
        _require(type(protocol["version"]) is int and protocol["version"] >= 1, f"{ident}: invalid version")
        _require(isinstance(protocol["criterion"], str) and re.fullmatch(r"[A-Z][0-9]{2}", protocol["criterion"]),
                 f"{ident}: invalid criterion")
        _require(all(re.fullmatch(r"FR-[A-Z][0-9]{2}", row) for row in _text_list(protocol["fr_rows"], "fr_rows")),
                 f"{ident}: invalid FULL-TEST-RELEASE row")
        _require(isinstance(protocol["title"], str) and protocol["title"].strip(), f"{ident}: missing title")
        _require(protocol["profile"] == PHYSICAL_PROFILE, f"{ident}: physical protocols apply only to HW-FR")
        scope = _text_list(protocol["devices"], f"{ident} devices", empty=True)
        _require(len(set(scope)) == len(scope) and set(scope) <= devices, f"{ident}: devices absent from HW-FR")
        image = protocol["image"]
        _require(isinstance(image, dict) and set(image) == {"kernel_feature", "kernel_feature_present",
                                                            "physical_image"}
                 and isinstance(image["kernel_feature"], str) and type(image["kernel_feature_present"]) is bool
                 and image["physical_image"] in {"missing", "available"}, f"{ident}: invalid image description")
        _require(image["kernel_feature_present"] == (image["kernel_feature"] in features),
                 f"{ident}: kernel feature {image['kernel_feature']!r} presence disagrees with {KERNEL_MANIFEST}")
        _require(type(protocol["markers_implemented"]) is bool, f"{ident}: markers_implemented must be boolean")
        if protocol["status"] == "ready":
            _require(protocol["blocking_reasons"] == [] and protocol["markers_implemented"]
                     and image["kernel_feature_present"] and image["physical_image"] == "available",
                     f"{ident}: ready requires implemented markers, a present kernel feature and a physical image")
            _require(not blockers[ident],
                     f"{ident}: ready while owner decision(s) {', '.join(blockers[ident])} remain open")
        else:
            _require(protocol["status"] == "blocked", f"{ident}: status must be ready or blocked")
            _text_list(protocol["blocking_reasons"], f"{ident} blocking_reasons")
        _text_list(protocol["preconditions"], f"{ident} preconditions")
        _require(protocol["prerequisites"] == list(PREREQUISITES[ident]),
                 f"{ident}: prerequisites differ from the validator")
        _text_list(protocol["recovery_route"], f"{ident} recovery_route")
        steps = protocol["steps"]
        _require(isinstance(steps, list) and steps, f"{ident}: steps missing")
        for step in steps:
            _require(isinstance(step, dict) and set(step) == {"id", "actor", "action", "expect"}
                     and isinstance(step["id"], str) and re.fullmatch(r"S[0-9]{1,2}", step["id"])
                     and step["actor"] in {"operator", "serial", "host"}
                     and all(isinstance(step[k], str) and step[k].strip() for k in ("action", "expect")),
                     f"{ident}: invalid step")
        _require(len({s["id"] for s in steps}) == len(steps), f"{ident}: duplicate step id")
        for key in ("required_markers", "failure_markers"):
            _require(all(MARKER.fullmatch(m) for m in _text_list(protocol[key], f"{ident} {key}")),
                     f"{ident}: invalid marker in {key}")
        device_markers, claimed = protocol["device_markers"], []
        _require(isinstance(device_markers, dict) and set(device_markers) == set(scope),
                 f"{ident}: device_markers must name exactly the protocol devices")
        for device, listed in device_markers.items():
            for marker in _text_list(listed, f"{ident} device_markers {device}"):
                _require(MARKER.fullmatch(marker) is not None, f"{ident}: invalid device marker {marker!r}")
                _require(not any(_matches(marker, generic) for generic in GENERIC_MARKERS),
                         f"{ident}: generic marker {marker!r} cannot identify device {device}")
                # A line one device's pattern matches must never also satisfy another device's pattern.
                for owner, other in claimed:
                    _require(marker != other and (owner == device or not _overlap(marker, other)),
                             f"{ident}: device marker {marker!r} ({device}) overlaps {other!r} ({owner}); "
                             "markers are shared between devices")
                claimed.append((device, marker))
        wildcards = [m for m in [*protocol["required_markers"], *(m for ms in device_markers.values() for m in ms)]
                     if m.endswith("*") and m not in LINE_GRAMMARS]
        _require(not wildcards, f"{ident}: wildcard marker(s) {', '.join(wildcards)} have no sanitisation grammar")
        forbidden = _text_list(protocol["forbidden_actions"], f"{ident} forbidden_actions")
        _require(len(set(forbidden)) == len(forbidden) and set(forbidden) <= set(catalogue)
                 and set(BASELINE_FORBIDDEN) <= set(forbidden), f"{ident}: forbidden actions omit the baseline")
        evidence_fields = protocol["evidence_fields"]
        _require(isinstance(evidence_fields, list) and sorted(evidence_fields) == sorted(RECORD_KEYS)
                 and len(evidence_fields) == len(RECORD_KEYS), f"{ident}: evidence_fields differ from the record schema")
        protocols[ident] = protocol
    _require(set(protocols) == PROTOCOL_IDS, "required physical protocol missing")
    _require(HWINV_DMAR_MARKER in protocols["HW-INV"]["required_markers"],
             f"HW-INV must require the {HWINV_DMAR_MARKER} marker")
    _require(HWINV_PCI_COUNT_MARKER in protocols["HW-INV"]["required_markers"],
             f"HW-INV must require the {HWINV_PCI_COUNT_MARKER} marker")
    return protocols


def _signer_options(text: str, number: int) -> dict[str, str]:
    _require(not text.endswith(","), f"allowed signers line {number}: malformed options")
    found: dict[str, str] = {}
    position = 0
    while position < len(text):
        match = OPTION.match(text, position)
        _require(match is not None, f"allowed signers line {number}: unsupported option")
        name = match.group(1).split("=", 1)[0]
        _require(name not in found, f"allowed signers line {number}: duplicate option {name}")
        found[name] = match.group(1)
        position = match.end()
    return found


def _ssh_strings(blob: bytes) -> list[bytes]:
    """Split an SSH wire-format blob into its uint32-length strings (format parsing only)."""
    fields, offset = [], 0
    while offset < len(blob):
        _require(offset + 4 <= len(blob), "truncated length prefix")
        (length,) = struct.unpack(">I", blob[offset:offset + 4])
        fields.append(blob[offset + 4:offset + 4 + length])
        _require(len(fields[-1]) == length, "truncated string")
        offset += 4 + length
    return fields


def _public_key_ok(keytype: str, blob: bytes) -> bool:
    """True when the blob has exactly the public-key layout of its type (RFC 8709, RFC 5656, PROTOCOL.u2f)."""
    try:
        fields = _ssh_strings(blob)
    except EvidenceError:
        return False
    if not fields or fields[0] != keytype.encode():
        return False
    if keytype == "ssh-ed25519":
        return len(fields) == 2 and len(fields[1]) == 32
    if keytype == "sk-ssh-ed25519@openssh.com":
        return len(fields) == 3 and len(fields[1]) == 32 and len(fields[2]) > 0
    curve = keytype.removeprefix("sk-").removeprefix("ecdsa-sha2-").removesuffix("@openssh.com")
    size = EC_POINT_SIZES.get(curve)
    point_ok = (size is not None and len(fields) >= 3 and fields[1] == curve.encode() and len(fields[2]) == size
                and fields[2][:1] == b"\x04")
    if keytype.startswith("ecdsa-sha2-"):
        return point_ok and len(fields) == 3
    if keytype == "sk-ecdsa-sha2-nistp256@openssh.com":
        return point_ok and len(fields) == 4 and len(fields[3]) > 0
    return False


def load_signers(root: Path = ROOT) -> set[str]:
    """Return the exact principals of the allowed-signers file; malformed entries reject the whole file."""
    path = repo_file(root.resolve(strict=True), SIGNERS.as_posix())
    try:
        text = _read(path, MAX_SIGNERS).decode("utf-8")
    except UnicodeDecodeError as error:
        raise EvidenceError("allowed signers file is not UTF-8") from error
    principals: set[str] = set()
    for number, raw in enumerate(text.splitlines(), 1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        match = SIGNER_LINE.fullmatch(line)
        _require(match is not None, f"allowed signers line {number}: unsupported format")
        names = match["principals"].split(",")
        _require(all(PRINCIPAL.fullmatch(name) for name in names),
                 f"allowed signers line {number}: principals must be exact identities, not patterns")
        options = _signer_options(match["options"] or "", number)
        _require("cert-authority" not in options, f"allowed signers line {number}: cert-authority is not accepted")
        _require(options.get("namespaces") == f'namespaces="{NAMESPACE}"',
                 f'allowed signers line {number}: entry must carry exactly namespaces="{NAMESPACE}"')
        _require(match["keytype"] in KEY_TYPES, f"allowed signers line {number}: key type not accepted")
        try:
            blob = base64.b64decode(match["key"], validate=True)
        except ValueError as error:
            raise EvidenceError(f"allowed signers line {number}: invalid key encoding") from error
        _require(_public_key_ok(match["keytype"], blob),
                 f"allowed signers line {number}: key blob does not match its key type")
        principals.update(names)
    return principals


def ssh_keygen() -> str | None:
    return shutil.which("ssh-keygen")


def _sshsig_namespace(data: bytes) -> str:
    """Read the namespace field of an armored SSHSIG blob (format parsing only)."""
    try:
        lines = data.decode("ascii").strip().splitlines()
        _require(len(lines) >= 3 and lines[0].strip() == "-----BEGIN SSH SIGNATURE-----"
                 and lines[-1].strip() == "-----END SSH SIGNATURE-----", "signature is not an armored SSHSIG")
        blob = base64.b64decode("".join(line.strip() for line in lines[1:-1]), validate=True)
        _require(blob[:6] == b"SSHSIG" and len(blob) >= 10, "signature is not an SSHSIG blob")
        offset, fields = 10, []
        for _ in range(2):
            (length,) = struct.unpack(">I", blob[offset:offset + 4])
            fields.append(blob[offset + 4:offset + 4 + length])
            _require(len(fields[-1]) == length, "truncated SSHSIG blob")
            offset += 4 + length
        return fields[1].decode("utf-8")
    except EvidenceError:
        raise
    except (UnicodeDecodeError, ValueError, struct.error) as error:
        raise EvidenceError(f"malformed signature: {error}") from error


def verify_signature(root: Path, record: Path, data: bytes, signer: str) -> None:
    signature_name = record.relative_to(root).as_posix() + ".sig"
    _require((root / signature_name).is_file(), f"unsigned: detached signature {signature_name} is missing")
    signature = repo_file(root, signature_name)
    namespace = _sshsig_namespace(_read(signature, MAX_SIG))
    _require(namespace == NAMESPACE, f"wrong signature namespace {namespace!r}; expected {NAMESPACE!r}")
    tool = ssh_keygen()
    _require(tool is not None, "ssh-keygen is unavailable, so the signature cannot be verified (fail closed)")
    try:
        result = subprocess.run([tool, "-Y", "verify", "-f", str(repo_file(root, SIGNERS.as_posix())),
                                 "-I", signer, "-n", NAMESPACE, "-s", str(signature)],
                                input=data, capture_output=True, timeout=30, check=False,
                                env={"PATH": os.environ.get("PATH", ""), "LC_ALL": "C"})
    except (OSError, subprocess.TimeoutExpired) as error:
        raise EvidenceError(f"ssh-keygen verification did not complete: {error}") from error
    detail = (result.stderr or result.stdout).decode("utf-8", "replace").strip().splitlines()
    _require(result.returncode == 0, f"signature verification failed for signer {signer!r}"
             + (f": {detail[-1]}" if detail else ""))


def _sha256_ref(root: Path, record_dir: Path, value: object, label: str) -> bytes:
    _require(isinstance(value, dict) and set(value) == {"path", "sha256"}, f"{label} must be {{path, sha256}}")
    _require(isinstance(value["sha256"], str) and HEX64.fullmatch(value["sha256"]), f"{label} sha256 is not hex")
    path = repo_file(root, value["path"])
    _require(path.parent == record_dir, f"{label} must be in the record directory")
    data = _read(path, MAX_LOG)
    _require(hashlib.sha256(data).hexdigest() == value["sha256"], f"{label} SHA-256 mismatch")
    return data


def _rig(root: Path, record_dir: Path, rig: object, kind: str) -> list[str]:
    """Validate a record's rig object (default deny: a closed key set); return the bound results file names."""
    _require(isinstance(rig, dict) and set(rig) == RIG_KEYS, "rig has unknown or missing keys")
    _require(rig["kind"] == kind, f"rig kind must be {kind!r}")
    method = rig["method"]
    found = RIG_METHOD.fullmatch(method) if isinstance(method, str) else None
    _require(found is not None and found[1] >= RIG_METHOD_FIRST and (root / "docs/verification" / method).is_dir(),
             "rig method must name the frozen R02 method directory or a later dated amendment")
    _require(isinstance(rig["firmware_sha256"], str) and HEX64.fullmatch(rig["firmware_sha256"]) is not None,
             "rig firmware_sha256 must be a lowercase SHA-256")
    _require(isinstance(rig["firmware_source_commit"], str)
             and HEX40.fullmatch(rig["firmware_source_commit"]) is not None,
             "rig firmware_source_commit must be a full lowercase commit id")
    _require(rig["usb_interfaces"] == ["hid-keyboard", "hid-mouse"],
             "rig usb_interfaces must be exactly hid-keyboard and hid-mouse")
    _require(_member(rig["usb_speed"], {"low", "full", "high"}), "rig usb_speed must be low, full or high")
    interval = rig["poll_interval_us"]
    _require(type(interval) is int and 125 <= interval <= 255000
             and (rig["usb_speed"] == "high" or interval % 1000 == 0),
             "rig poll_interval_us must be 125..255000, a multiple of 1000 at low and full speed")
    _require(_member(rig["logging"], {"microsd", "isolated-serial"}), "rig logging must be microsd or isolated-serial")
    placements = rig["placements"]
    _require(isinstance(placements, list) and placements and len(set(placements)) == len(placements)
             and all(isinstance(item, str) and re.fullmatch(r"[A-Z][A-Z0-9-]{0,15}", item) for item in placements),
             "rig placements must be unique identifiers")
    _require(rig["armed_after_desktop_marker"] is True and rig["calibration_passed"] is True,
             "a rig session requires arming after the desktop marker and a passed calibration")
    results = rig["results"]
    _require(isinstance(results, list) and results, "rig results must bind at least one sanitised results file")
    names = [PurePosixPath(_require_ref(item)).name for item in results]
    _require(len(set(names)) == len(names), "rig results name a file twice")
    for index, item in enumerate(results):
        _sha256_ref(root, record_dir, item, f"rig results[{index}]")
    return names


def _require_ref(value: object) -> str:
    _require(isinstance(value, dict) and isinstance(value.get("path"), str), "rig results entries must be {path, sha256}")
    return value["path"]


def _pci_key(function: object) -> str:
    return json.dumps(function, sort_keys=True)


def _inventory(data: bytes, sanitised: bool = False) -> dict:
    """Parse a raw (schema 2) or sanitised (schema 3) inventory; both share every check they have in common."""
    try:
        inventory = json.loads(data)
    except (UnicodeDecodeError, json.JSONDecodeError) as error:
        # The decoder's own message can quote raw input bytes.
        raise EvidenceError(f"inventory is not valid JSON ({type(error).__name__})") from error
    keys, schema, kind, fields = ({"schema", "kind", "cpuid", "secure_boot", "acpi", "pci"}, 2,
                                  "baryonos-hw-inventory", PCI_FIELDS)
    if sanitised:
        keys, schema, kind, fields = keys | {"pci_count"}, SANITISED_SCHEMA, SANITISED_KIND, SANITISED_PCI_FIELDS
    _require(isinstance(inventory, dict) and set(inventory) == keys
             and type(inventory["schema"]) is int and inventory["schema"] == schema and inventory["kind"] == kind,
             "inventory has an unknown format")
    cpuid = inventory["cpuid"]
    _require(isinstance(cpuid, dict) and set(cpuid) == {"vendor", "hypervisor_bit"}
             and isinstance(cpuid["vendor"], str) and type(cpuid["hypervisor_bit"]) is bool,
             "inventory lacks the CPUID vendor and hypervisor bit")
    # Never echo the vendor: it may be raw text that must not leave the private input.
    _require(CPUID_VENDOR.fullmatch(cpuid["vendor"]) is not None and cpuid["vendor"] in CPUID_VENDORS,
             "inventory CPUID vendor is not a listed 12-character x86-64 CPUID vendor ID")
    _require(not cpuid["hypervisor_bit"], "virtual capture: inventory records the CPUID hypervisor bit")
    _require(_member(inventory["secure_boot"], {"enabled", "disabled", "unknown"}),
             "inventory Secure Boot state invalid")
    acpi = inventory["acpi"]
    _require(isinstance(acpi, dict) and set(acpi) == {"dmar", "drhd_units"}
             and _member(acpi["dmar"], {"present", "absent"})
             and type(acpi["drhd_units"]) is int and 0 <= acpi["drhd_units"] <= MAX_DRHD
             and (acpi["dmar"] == "present" or acpi["drhd_units"] == 0),
             f"inventory acpi must be {{dmar: present|absent, drhd_units: 0..{MAX_DRHD}}}; absent needs 0 units")
    pci = inventory["pci"]
    _require(isinstance(pci, list) and 0 < len(pci) <= 1024, "inventory lists no PCI functions")
    for function in pci:
        _require(isinstance(function, dict) and set(function) == set(fields)
                 and (sanitised or (isinstance(function["address"], str) and PCI_ADDRESS.fullmatch(function["address"])))
                 and all(isinstance(function[k], str) and HEX4.fullmatch(function[k]) for k in ("vendor", "device"))
                 and all(isinstance(function[k], str) and HEX2.fullmatch(function[k])
                         for k in fields if k not in ("address", "vendor", "device")), "invalid inventory PCI function")
        vendor = function["vendor"]
        _require(vendor != "ffff", "inventory lists an absent PCI function")
        _require(vendor not in HYPERVISOR_PCI_VENDORS,
                 f"virtual capture: PCI vendor {vendor} ({HYPERVISOR_PCI_VENDORS.get(vendor)}) is not physical")
    if sanitised:
        _require(type(inventory["pci_count"]) is int and inventory["pci_count"] == len(pci),
                 "inventory pci_count differs from its PCI functions")
        _require(pci == sorted(pci, key=_pci_key), "sanitised inventory PCI functions are not in canonical order")
    else:
        _require(len({function["address"] for function in pci}) == len(pci), "inventory lists a PCI address twice")
    return inventory


def sanitise_inventory(inventory: dict) -> dict:
    """The publishable form of a raw inventory: PCI addresses and revisions dropped, functions in canonical order.

    Values are copied as they are, so a malformed input stays malformed for the validator to reject."""
    pci = inventory.get("pci")
    if isinstance(pci, list):
        pci = sorted(({k: f.get(k) for k in SANITISED_PCI_FIELDS} if isinstance(f, dict) else f for f in pci),
                     key=_pci_key)
    return dict(schema=SANITISED_SCHEMA, kind=SANITISED_KIND, cpuid=inventory.get("cpuid"),
                secure_boot=inventory.get("secure_boot"), acpi=inventory.get("acpi"),
                pci_count=len(pci) if isinstance(pci, list) else None, pci=pci)


def _matches(marker: str, line: str) -> bool:
    return line.startswith(marker[:-1]) if marker.endswith("*") else line == marker


def _overlap(first: str, second: str) -> bool:
    """True when some serial line can match both marker patterns (a trailing '*' is the only wildcard)."""
    one, two = first.removesuffix("*"), second.removesuffix("*")
    if first.endswith("*") and second.endswith("*"):
        return one.startswith(two) or two.startswith(one)
    if first.endswith("*"):
        return two.startswith(one)
    if second.endswith("*"):
        return one.startswith(two)
    return one == two


def pci_log_problem(lines: list[str], pci: list[dict], *, required: bool) -> str | None:
    """Return why the serial log's HWINV:PCI lines differ from inventory.pci, or None when they agree.

    When the log names HWINV:PCI anywhere, or the protocol requires HWINV:PCI:COUNT (HW-INV), the log must list
    every inventory PCI function exactly once as an HWINV:PCI line and nothing else, and carry exactly one
    HWINV:PCI:COUNT equal to their number. Messages carry no line content or PCI address: they reach the
    sanitiser's command line, and the sanitiser drops addresses.
    """
    listed, counts = [], []
    for line in lines:
        if "HWINV:PCI:" not in line.upper():
            continue
        if (count := HWINV_PCI_COUNT.fullmatch(line)) is not None:
            counts.append(int(count[1]))
        elif (function := HWINV_PCI_LINE.fullmatch(line)) is not None:
            listed.append(function.groups())
        else:
            return "malformed HWINV:PCI line"
    if not (required or listed or counts):
        return None
    if len(counts) != 1:
        return f"serial log carries {len(counts)} HWINV:PCI:COUNT lines; exactly one is required"
    if len(set(listed)) != len(listed):
        return "serial log lists a PCI function twice"
    inventory = {tuple(function[key] for key in PCI_FIELDS) for function in pci}
    missing, extra = len(inventory - set(listed)), len(set(listed) - inventory)
    if missing or extra:
        return (f"HWINV:PCI lines differ from inventory.pci ({missing} function(s) absent from the log; "
                f"{extra} absent from the inventory)")
    if counts[0] != len(listed):
        return f"HWINV:PCI:COUNT={counts[0]} differs from the {len(listed)} listed PCI functions"
    return None


def _ordered_match(marker: str, line: str) -> bool:
    # The loader writes BOOT:EBS_OK without a preceding newline, so firmware bytes can precede it on its line; the
    # marker must still end the line. The restart count below counts every occurrence the same way or more.
    return line.endswith(BOOT_MARKER) if marker == BOOT_MARKER else _matches(marker, line)


def outcome(protocol: dict, lines: list[str], steps: list[dict]) -> str | None:
    """Return why a run failed, or None when every step and marker passed."""
    failed = [step["id"] for step in steps if step["result"] != "pass"]
    if failed:
        return f"step(s) {', '.join(failed)} did not pass"
    hit = next((line for line in lines for marker in protocol["failure_markers"] if _matches(marker, line)), None)
    if hit is not None:
        return f"failure marker {hit!r} in serial log"
    position = 0
    for marker in protocol["required_markers"]:
        while position < len(lines) and not _ordered_match(marker, lines[position]):
            position += 1
        if position == len(lines):
            return f"required marker {marker!r} missing or out of order"
        position += 1
    # Every occurrence counts, also after firmware output on the same line: the loader writes the marker without
    # a preceding newline, so a restart must not hide behind console bytes.
    boots = sum(line.count(BOOT_MARKER) for line in lines)
    expected = protocol["required_markers"].count(BOOT_MARKER)
    if boots != expected:
        return f"{BOOT_MARKER} appears {boots} time(s); protocol expects exactly {expected} (unexpected restart)"
    return None


def _log_consistency(protocol: dict, inventory: dict, lines: list[str], *, raw: bool) -> None:
    """Cross-check a serial log (raw) or transcript (sanitised) against its inventory of the same form.

    Record-dependent checks (the record's own Secure Boot claim) stay in the validator."""
    for line in lines:
        _require(not (line.startswith("HWINV:CPUID:") and "HYPERVISOR=1" in line),
                 "virtual capture: serial log records the CPUID hypervisor bit")
        vendor = HWINV_PCI.match(line)
        _require(vendor is None or vendor.group(1).lower() not in HYPERVISOR_PCI_VENDORS,
                 f"virtual capture: serial log lists PCI vendor {vendor and vendor.group(1)}")
    cpuid_lines = [line for line in lines if line.startswith("HWINV:CPUID:")]
    _require(len(cpuid_lines) <= 1, "serial log repeats the HWINV:CPUID observation")
    for line in cpuid_lines:
        cpuid = HWINV_CPUID.fullmatch(line)
        _require(cpuid is not None, "malformed HWINV:CPUID marker")
        _require(cpuid[1] == inventory["cpuid"]["vendor"], "serial log CPUID vendor contradicts the inventory")
    secure_lines = [line for line in lines if line.startswith("HWINV:SECUREBOOT")]
    _require(len(secure_lines) <= 1, "serial log repeats the HWINV:SECUREBOOT observation")
    for line in secure_lines:
        secure = HWINV_SECUREBOOT.fullmatch(line)
        _require(secure is not None, "malformed HWINV:SECUREBOOT marker")
        _require(inventory["secure_boot"] == SECUREBOOT_STATES[secure[1]],
                 f"serial log Secure Boot observation {secure[1]} contradicts the inventory "
                 f"(secure_boot={inventory['secure_boot']})")
    start_lines = [line for line in lines if line.startswith("HDA:PLAYBACK:START")]
    _require(len(start_lines) <= 1, "serial log repeats HDA:PLAYBACK:START")
    for line in start_lines:
        _require(HDA_START.fullmatch(line) is not None,
                 "malformed HDA:PLAYBACK:START marker; expected HDA:PLAYBACK:START:MS=<n>")
    # One install target per run: a later target line (for example during recovery) cannot rebind the claim.
    target = None
    for line in lines:
        if INSTALL_TARGET in line:
            _require(target is None, "serial log repeats INSTALL:TARGET")
            target = line
    if target is not None and LINE_GRAMMARS["INSTALL:TARGET:*"].fullmatch(target):
        transport, address = target.removeprefix(INSTALL_TARGET).split(":", 1)
        wanted = INSTALL_PCI_CLASS.get(transport)
        if wanted is not None:
            # Sanitisation drops PCI addresses. Bind the exact function before that step.
            _require(any((not raw or f["address"] == address)
                         and (f["class"], f["subclass"], f["prog_if"]) == wanted for f in inventory["pci"]),
                     f"inventory has no matching {transport} PCI controller for INSTALL:TARGET")
    dmar_lines = [line for line in lines if line.startswith("HWINV:ACPI:DMAR=")]
    _require(len(dmar_lines) <= 1, "serial log repeats the HWINV:ACPI:DMAR observation")
    for line in dmar_lines:
        dmar = HWINV_DMAR.fullmatch(line)
        _require(dmar is not None and int(dmar[2]) <= MAX_DRHD, "malformed DMAR marker")
        _require((dmar[1].lower(), int(dmar[2])) == (inventory["acpi"]["dmar"], inventory["acpi"]["drhd_units"]),
                 "serial log DMAR observation contradicts the inventory")
    acpi = inventory["acpi"]
    for line in lines:
        for found in KERNEL_DMAR.finditer(line):
            state, low, high = KERNEL_DMAR_STATES[found[0]]
            _require(acpi["dmar"] == state and low <= acpi["drhd_units"] <= (MAX_DRHD if high is None else high),
                     f"kernel ACPI marker {found[0]} in the serial log contradicts the inventory "
                     f"(acpi.dmar={acpi['dmar']}, drhd_units={acpi['drhd_units']})")
    required = HWINV_PCI_COUNT_MARKER in protocol["required_markers"]
    if raw:
        pci_problem = pci_log_problem(lines, inventory["pci"], required=required)
        _require(pci_problem is None, f"inventory not bound to the serial log: {pci_problem}")
    else:
        pci_lines = [line for line in lines if "HWINV:PCI:" in line.upper()]
        _require(all(HWINV_PCI_COUNT.fullmatch(line) for line in pci_lines),
                 "sanitised transcript carries an HWINV:PCI line other than the count")
        _require(not (required or pci_lines)
                 or [int(HWINV_PCI_COUNT.fullmatch(line)[1]) for line in pci_lines] == [inventory["pci_count"]],
                 "transcript must carry exactly one HWINV:PCI:COUNT equal to the inventory pci_count")
    if any(marker.endswith(CONTAINED_SUFFIX) for marker in protocol["required_markers"]):
        _require(acpi["dmar"] == "present" and acpi["drhd_units"] >= 1,
                 f"{protocol['id']} needs an inventory with an ACPI DMAR table and at least one DRHD unit")
    for device in protocol["devices"]:
        wanted = DEVICE_PCI_CLASS.get(device)
        if wanted is not None:
            _require(any((f["class"], f["subclass"], f["prog_if"]) == wanted for f in inventory["pci"]),
                     f"inventory lists no {device} PCI function (class {'/'.join(wanted)})")


def sanitise_lines(protocol: dict, lines: list[str]) -> list[str]:
    """Default-deny transcript of a serial log: only protocol markers survive, the rest is dropped.

    Each boot-marker occurrence becomes one bare marker; a failure-marker line becomes the marker without its
    content; kernel ACPI discovery tokens are kept as tokens; an exact marker line is kept; a wildcard marker line
    is kept only when it matches its LINE_GRAMMARS entry and is refused (EvidenceError) otherwise. The result is a
    fixed point: sanitising it again changes nothing.
    """
    markers = [*protocol["required_markers"], *(m for ms in protocol["device_markers"].values() for m in ms),
               *SUMMARY_MARKERS]
    kept = []
    for number, raw in enumerate(lines, 1):
        line = raw.strip()
        if BOOT_MARKER in line:
            kept += [BOOT_MARKER] * line.count(BOOT_MARKER)
            continue
        failure = next((m for m in protocol["failure_markers"] if _matches(m, line)), None)
        if failure is not None:
            kept.append(failure.removesuffix("*"))
            continue
        if tokens := KERNEL_DMAR.findall(line):
            kept += tokens
            continue
        hits = [m for m in markers if line and _matches(m, line)]
        if any(not m.endswith("*") or (m in LINE_GRAMMARS and LINE_GRAMMARS[m].fullmatch(line)) for m in hits):
            kept.append(line)
        elif hits:
            # Name the marker and line number only: the refused content may be exactly what must not be published.
            raise EvidenceError(f"serial line {number}: {hits[0]} content is outside its sanitisation grammar; refused")
    return kept


def encode_transcript(lines: list[str]) -> bytes:
    return "".join(line + "\n" for line in lines).encode("ascii")


def _all_pass(protocol: dict) -> list[dict]:
    return [dict(id=step["id"], result="pass") for step in protocol["steps"]]


def sanitise(protocol_id: str, raw_inventory: bytes, raw_log: bytes, root: Path = ROOT) -> dict:
    """Turn a private raw inventory and serial log into the publishable inventory and transcript.

    The raw pair must agree first; sanitisation must not change the run's outcome or any device's marker
    presence, its result must pass the same checks in sanitised form and the privacy scan, or nothing is returned.
    """
    protocols = load_protocols(root)
    _require(protocol_id in protocols, f"unknown protocol {protocol_id!r}")
    protocol = protocols[protocol_id]
    _require(len(raw_inventory) <= MAX_JSON and len(raw_log) <= MAX_LOG, "raw input too large")
    inventory = _inventory(raw_inventory)
    lines = [line.strip() for line in raw_log.decode("utf-8", "replace").splitlines()]
    _log_consistency(protocol, inventory, lines, raw=True)
    clean = sanitise_inventory(inventory)
    inventory_bytes = (json.dumps(clean, indent=2) + "\n").encode("ascii")
    transcript_lines = sanitise_lines(protocol, lines)
    transcript = encode_transcript(transcript_lines)
    _log_consistency(protocol, _inventory(inventory_bytes, sanitised=True), transcript_lines, raw=False)
    _require(sanitise_lines(protocol, transcript_lines) == transcript_lines, "sanitisation is not a fixed point")
    steps = _all_pass(protocol)
    _require((outcome(protocol, lines, steps) is None) == (outcome(protocol, transcript_lines, steps) is None),
             "sanitisation would change the run's outcome; refused")
    for device, listed in protocol["device_markers"].items():
        _require(all(any(_matches(m, line) for line in lines) for m in listed)
                 == all(any(_matches(m, line) for line in transcript_lines) for m in listed),
                 f"sanitisation would change the transport markers of device {device}; refused")
    leaks = scan_bytes("inventory.json", inventory_bytes) + scan_bytes("transcript.log", transcript)
    _require(not leaks, "privacy scan rejected the sanitised output: " + "; ".join(leaks))
    return dict(inventory=inventory_bytes, transcript=transcript,
                raw_inventory_sha256=hashlib.sha256(raw_inventory).hexdigest(),
                raw_serial_log_sha256=hashlib.sha256(raw_log).hexdigest())


def is_record_path(name: str) -> bool:
    parts = PurePosixPath(name).parts
    return len(parts) >= 4 and parts[:2] == EVIDENCE and fnmatch.fnmatchcase(parts[-1], RECORD_GLOB)


class _PrerequisiteCycle(EvidenceError):
    """The prerequisite table loops; never skipped as an ordinary rejected candidate."""


def _record_protocol(path: Path) -> object:
    """Read only a candidate record's protocol id, to pre-filter candidates before full validation."""
    try:
        record = json.loads(_read(path, MAX_JSON))
    except (EvidenceError, OSError, UnicodeDecodeError, json.JSONDecodeError):
        return None
    reference = record.get("protocol") if isinstance(record, dict) else None
    return reference.get("id") if isinstance(reference, dict) else None


def _require_prerequisites(root: Path, name: str, summary: dict, active: frozenset[str]) -> None:
    """Require an accepted, passing prerequisite record with the same target, source hash, commit and inventory.

    The raw inventory hash is only asserted by the record; the sanitised inventory hash is verified against its
    file, and sanitisation is deterministic, so both must match. raw_serial_log_sha256 is likewise only asserted
    by the signer: nothing checks it against a file, and prerequisites do not bind it.

    Every candidate is fully validated (signature, protocol status, owner decisions and its own prerequisites);
    a candidate that fails validation never counts.
    """
    chain = active | {summary["protocol"]}
    candidates: list[str] | None = None
    for required in PREREQUISITES[summary["protocol"]]:
        if required in chain:
            raise _PrerequisiteCycle(f"prerequisite cycle: {' -> '.join(sorted(chain))} -> {required}")
        if candidates is None:
            candidates = sorted(p.relative_to(root).as_posix() for p in root.joinpath(*EVIDENCE).rglob(RECORD_GLOB)
                                if p.is_file())
        found = False
        for candidate in candidates:
            if candidate == name or _record_protocol(root / candidate) != required:
                continue
            try:
                other = _validate_record(candidate, root, chain)
            except _PrerequisiteCycle:
                raise
            except (EvidenceError, OSError):
                continue
            found = (other["protocol"] == required and other["passed"] is True
                     and all(other[key] == summary[key]
                             for key in ("target", "source_sha256", "source_commit", "raw_inventory_sha256",
                                     "inventory_sha256")))
            if found:
                break
        _require(found, f"precondition unmet: no accepted, passing {required} record with the same target, "
                        "source_sha256, source_commit, raw inventory SHA-256 and sanitised inventory SHA-256")


def validate_record(name: str | Path, root: Path = ROOT) -> dict:
    """Validate one record and return its binding summary; raise EvidenceError on any defect."""
    root = root.resolve(strict=True)
    if isinstance(name, Path):
        name = (name.relative_to(root) if name.is_absolute() else name).as_posix()
    return _validate_record(name, root, frozenset())


def _validate_record(name: str, root: Path, active: frozenset[str]) -> dict:
    shown = _shown(name, True)[0]  # a record path that hits a privacy rule is never echoed
    _require(is_record_path(name), f"{shown}: records must be docs/verification/<dir>/{RECORD_GLOB}")
    path = repo_file(root, name)
    _require(is_record_path(path.relative_to(root).as_posix()),
             f"{shown}: records must be docs/verification/<dir>/{RECORD_GLOB}")
    data = _read(path, MAX_JSON)
    # Publication gate: every file in the record directory must pass the privacy scan, before any signature work.
    leaks = scan_files(root, path.parent)
    _require(not leaks, f"privacy scan rejected the record directory ({len(leaks)} finding(s)): "
                        + "; ".join(leaks[:20]))
    principals = load_signers(root)
    _require(bool(principals), f"no allowed signers: {SIGNERS} lists no key; the project owner must add a signing "
             "key (open owner decision OD-HW-SIGNERS), so every physical evidence record is rejected (fail closed)")
    try:
        record = json.loads(data)
    except (UnicodeDecodeError, json.JSONDecodeError) as error:
        raise EvidenceError(f"record is not valid JSON: {error}") from error
    _require(isinstance(record, dict), "record must be a JSON object")
    signer = record.get("signer")
    _require(isinstance(signer, str) and PRINCIPAL.fullmatch(signer) is not None, "record lacks an exact signer")
    _require(signer in principals, f"unknown signer {signer!r}: not listed in {SIGNERS}")
    verify_signature(root, path, data, signer)

    _require(set(record) == set(RECORD_KEYS), "record has unknown or missing fields")
    _require(type(record["schema"]) is int and record["schema"] == RECORD_SCHEMA and record["kind"] == NAMESPACE,
             "unknown record schema or kind")
    protocols = load_protocols(root)
    reference = record["protocol"]
    _require(isinstance(reference, dict) and set(reference) == {"id", "version"}, "protocol must be {id, version}")
    protocol = protocols.get(reference["id"]) if isinstance(reference["id"], str) else None
    _require(protocol is not None, f"unknown protocol {reference['id']!r}")
    _require(type(reference["version"]) is int and reference["version"] == protocol["version"],
             f"protocol version mismatch: record {reference['version']!r}, catalogue {protocol['version']}")
    if protocol["status"] != "ready":
        raise EvidenceError(f"protocol {protocol['id']} v{protocol['version']} is blocked: "
                            + "; ".join(protocol["blocking_reasons"]))
    target, matrix_devices = matrix_profile(root)
    _require(record["profile"] == PHYSICAL_PROFILE, f"profile must be {PHYSICAL_PROFILE}")
    _require(target is not None, "HW-FR target not selected in the hardware matrix (owner decision OD-HW-TARGETS)")
    _require(record["target"] == target, "record target differs from the hardware-matrix HW-FR target")
    devices = record["devices"]
    _require(isinstance(devices, list) and all(isinstance(d, str) for d in devices)
             and len(set(devices)) == len(devices) and set(devices) <= set(protocol["devices"])
             and set(devices) <= matrix_devices, "record devices are outside the protocol or matrix")
    image = record["image"]
    _require(isinstance(image, dict) and set(image) == {"name", "sha256"} and isinstance(image["name"], str)
             and image["name"].strip() and isinstance(image["sha256"], str) and HEX64.fullmatch(image["sha256"]),
             "image must be {name, sha256} with a lowercase SHA-256")
    _require(isinstance(record["source_sha256"], str) and HEX64.fullmatch(record["source_sha256"]),
             "source_sha256 must be a lowercase SHA-256")
    _require(isinstance(record["source_commit"], str) and HEX40.fullmatch(record["source_commit"]),
             "source_commit must be a full lowercase commit id")
    inventory = _inventory(_sha256_ref(root, path.parent, record["inventory"], "inventory"), sanitised=True)
    transcript = _sha256_ref(root, path.parent, record["transcript"], "transcript")
    try:
        lines = transcript.decode("ascii").splitlines()
    except UnicodeDecodeError as error:
        raise EvidenceError("transcript is not ASCII, so it is not sanitised") from error
    if protocol["rig"] is None:
        _require(record["rig"] is None, "rig must be null for a protocol without a measurement rig")
        results = []
    else:
        results = _rig(root, path.parent, record["rig"], protocol["rig"])
    # Default deny: the directory holds exactly one record, its signature, its two files, the rig's results files
    # and an optional README.
    allowed = {path.name, path.name + ".sig", "README.md", PurePosixPath(record["inventory"]["path"]).name,
               PurePosixPath(record["transcript"]["path"]).name, *results}
    # An allowed name counts only as a regular file: a directory under it would admit unsanitised nested files.
    extra = sorted(entry.name for entry in path.parent.iterdir()
                   if entry.name not in allowed or entry.is_symlink() or not entry.is_file())
    _require(not extra, f"record directory holds entries outside the record (default deny): {', '.join(extra)}")
    for key in ("raw_inventory_sha256", "raw_serial_log_sha256"):
        _require(isinstance(record[key], str) and HEX64.fullmatch(record[key]) is not None,
                 f"{key} must be a lowercase SHA-256")
    _require(_member(record["secure_boot"], {"enabled", "disabled"}), "secure_boot must be enabled or disabled")
    # An unknown inventory state cannot support an enabled claim in any record, whatever its own log shows.
    _require(inventory["secure_boot"] == record["secure_boot"]
             or (inventory["secure_boot"] == "unknown" and record["secure_boot"] == "disabled"),
             "Secure Boot state differs between record and inventory")
    _require(record["operator"] == OPERATOR, f"operator must be the role {OPERATOR!r}, never a name")
    date = record["date"]
    _require(isinstance(date, str) and re.fullmatch(r"[0-9]{4}-[0-9]{2}-[0-9]{2}", date), "date must be YYYY-MM-DD")
    try:
        datetime.date.fromisoformat(date)
    except ValueError as error:
        raise EvidenceError("date must be a valid YYYY-MM-DD date") from error
    confirmations = record["safety_confirmations"]
    _require(isinstance(confirmations, dict) and set(confirmations) == set(protocol["forbidden_actions"]),
             "safety confirmations must cover exactly the protocol's forbidden actions")
    unconfirmed = sorted(k for k, v in confirmations.items() if v is not True)
    _require(not unconfirmed, f"safety confirmation(s) not given: {', '.join(unconfirmed)}")
    steps = record["steps"]
    _require(isinstance(steps, list) and all(isinstance(s, dict) and set(s) == {"id", "result"}
                                             and _member(s["result"], {"pass", "fail", "not-run"}) for s in steps)
             and [s["id"] for s in steps] == [s["id"] for s in protocol["steps"]],
             "steps must list every protocol step in order with pass, fail or not-run")
    _require(_member(record["dma_posture"], POSTURES), "unknown DMA posture")
    contained = any(marker.endswith(CONTAINED_SUFFIX) for marker in protocol["required_markers"])
    _require(record["dma_posture"] != "VT-d contained" or contained,
             f"VT-d contained posture needs a protocol that requires a *{CONTAINED_SUFFIX} marker; an ACPI DMAR "
             "table in the inventory is not containment")
    _require(type(record["passed"]) is bool, "passed must be boolean")
    _require(isinstance(record["notes"], str) and len(record["notes"]) <= 4000, "notes must be text")
    for line in lines:
        secure = HWINV_SECUREBOOT.fullmatch(line)
        # Firmware without the SecureBoot variable cannot have enforced it, whatever the operator recorded.
        _require(secure is None or secure[1] != "ABSENT" or record["secure_boot"] != "enabled",
                 "serial log Secure Boot observation ABSENT contradicts the record (secure_boot=enabled)")
    _log_consistency(protocol, inventory, lines, raw=False)
    # After the specific checks, so a malformed line is reported as such; a refused line raises here too.
    _require(transcript == encode_transcript(sanitise_lines(protocol, lines)),
             "transcript is not sanitised: it differs from its own sanitisation (publish only --sanitise output)")
    failure = outcome(protocol, lines, steps)
    _require(not (record["passed"] and failure), f"failed run relabelled as passed: {failure}")
    # Also for failed runs: a record never names a device whose own transport markers are absent.
    for device in devices:
        for marker in protocol["device_markers"][device]:
            _require(any(_matches(marker, line) for line in lines),
                     f"device {device} listed without its transport marker {marker}")
    summary = dict(path=name, protocol=protocol["id"], version=protocol["version"], profile=record["profile"],
                   target=record["target"], devices=list(devices), passed=record["passed"],
                   dma_posture=record["dma_posture"], signer=signer, source_sha256=record["source_sha256"],
                   source_commit=record["source_commit"], raw_inventory_sha256=record["raw_inventory_sha256"],
                   inventory_sha256=record["inventory"]["sha256"])
    _require_prerequisites(root, name, summary, active)
    return summary


def check(root: Path = ROOT) -> dict:
    root = root.resolve(strict=True)
    protocols = load_protocols(root)
    principals = load_signers(root)
    records = sorted(p.relative_to(root).as_posix() for p in root.joinpath(*EVIDENCE).rglob(RECORD_GLOB)
                     if p.is_file())
    accepted, errors = [], []
    for name in records:
        try:
            accepted.append(validate_record(name, root))
        except (EvidenceError, OSError) as error:
            # Neither the record path nor an OSError text (an absolute local path) may republish what the scan
            # redacts: a record directory named after a MAC address must not leak through --check.
            label, found = _shown(name, True)
            text = (error.strerror or "unreadable") if isinstance(error, OSError) else str(error)
            for part in (name, PurePosixPath(name).parent.as_posix()) if found else ():
                text = text.replace(part, "<redacted-name>")
            errors.append(f"{label}: {text}")
    if errors:
        raise EvidenceError("rejected physical evidence: " + "; ".join(errors))
    return dict(
        protocols=len(protocols),
        ready=sorted(i for i, p in protocols.items() if p["status"] == "ready"),
        blocked=sorted(i for i, p in protocols.items() if p["status"] == "blocked"),
        signers=len(principals),
        signer_status=("configured" if principals else
                       "none: every physical evidence record is rejected until the project owner adds a key"),
        records=len(records), accepted=accepted,
        limit="Signature, binding and plausibility checks only; no physical acceptance without owner-signed runs.")


def sanitise_files(protocol_id: str, raw_inventory: Path, raw_log: Path, out: Path, root: Path = ROOT) -> dict:
    """Sanitise private raw files into out/inventory.json and out/transcript.log; never overwrites a file.

    Raw inputs must lie outside the repository, so a raw log is never staged next to published evidence. Errors
    name no path (an OSError keeps only its reason)."""
    sources = []
    for raw, limit in ((raw_inventory, MAX_JSON), (raw_log, MAX_LOG)):
        try:
            resolved = raw.resolve(strict=True)
            _require(not resolved.is_relative_to(root.resolve()), "raw input must stay outside the repository")
            # One byte over the limit is enough for sanitise() to refuse it; _read would name the file.
            with resolved.open("rb") as stream:
                sources.append(stream.read(limit + 1))
        except OSError as error:
            raise EvidenceError(f"cannot read raw input: {error.strerror or type(error).__name__}") from error
    # No sanitise() message carries raw-derived text: only markers, line numbers, counts, and values from closed
    # sets or that the sanitised output publishes anyway.
    result = sanitise(protocol_id, *sources, root=root)
    written = {}
    try:
        out.mkdir(parents=True, exist_ok=True)
        for name, key in (("inventory.json", "inventory"), ("transcript.log", "transcript")):
            with (out / name).open("xb") as stream:
                stream.write(result[key])
            written[f"{key}_sha256"] = hashlib.sha256(result[key]).hexdigest()
    except OSError as error:
        raise EvidenceError(f"cannot write sanitised output: {error.strerror or type(error).__name__}") from error
    return dict(protocol=protocol_id, files=["inventory.json", "transcript.log"], **written,
                raw_inventory_sha256=result["raw_inventory_sha256"],
                raw_serial_log_sha256=result["raw_serial_log_sha256"],
                limit="Sanitised and privacy-scanned; owner review and signature still required before publication.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true", help="validate the catalogue, signers and every record")
    mode.add_argument("--scan", nargs="+", metavar="DIR", help="privacy-scan every file below these directories")
    mode.add_argument("--scan-diff", metavar="BASE",
                      help="privacy-scan the lines added against BASE below docs/verification and docs/drivers "
                           "(or --path)")
    mode.add_argument("--sanitise", metavar="PROTOCOL",
                      help="sanitise --raw-inventory and --raw-log (outside the repository) into --out")
    parser.add_argument("--raw-inventory", type=Path, help="--sanitise: private raw inventory (schema 2)")
    parser.add_argument("--raw-log", type=Path, help="--sanitise: private raw serial log")
    parser.add_argument("--out", type=Path, help="--sanitise: directory for inventory.json and transcript.log")
    parser.add_argument("--path", action="append", metavar="PATHSPEC", help="pathspec for --scan-diff")
    parser.add_argument("--physical", action="store_true",
                        help="--scan-diff: apply the physical tier (UUIDs, dumps, binary files) too")
    args = parser.parse_args()
    try:
        if args.check:
            print(json.dumps(check(), indent=2))
        elif args.sanitise is not None:
            if None in (args.raw_inventory, args.raw_log, args.out):
                parser.error("--sanitise needs --raw-inventory, --raw-log and --out")
            print(json.dumps(sanitise_files(args.sanitise, args.raw_inventory, args.raw_log, args.out), indent=2))
        else:
            if args.scan_diff is not None:
                found = scan_diff(ROOT, args.scan_diff, tuple(args.path or PRIVACY_DIFF_PATHS), args.physical)
            else:
                # Labels are relative to each scanned directory, so a scan log never echoes a local path.
                for index, directory in enumerate(args.scan, 1):
                    if not Path(directory).is_dir():
                        parser.exit(1, f"privacy scan: --scan argument {index} is not a directory\n")
                found = [item for directory in map(Path, args.scan)
                         for item in scan_files(directory.resolve(strict=True), directory.resolve(strict=True))]
            if found:
                parser.exit(1, f"privacy scan: {len(found)} finding(s)\n" + "\n".join(found) + "\n")
            print(json.dumps(dict(findings=0, limit="Heuristic lint; no proof of absence and no owner approval.")))
    except (OSError, ValueError, TypeError) as error:
        parser.exit(1, f"hardware evidence: {error}\n")
