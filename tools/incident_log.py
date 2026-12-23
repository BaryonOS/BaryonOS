"""Independent reader of the lasting incident log (crates/system-journal/src/incident.rs)
in the system domain of a stopped volume image."""
from __future__ import annotations

import run_settings
import volume_disk

OBJECT = run_settings.SLOT_OBJECTS_SYSTEM[0] + 2
NAME = "incidents"
ENTRIES, ENTRY = 40, 88
SIZE = 16 + ENTRIES * ENTRY + 8
FAULTS = ("ProcessExit", "PageFault", "ProtectionFault", "InvalidInstruction", "StackGuard", "Timeout",
          "ResourceExhaustion", "ServiceFailure", "KernelPanic")
SERVICES = (None, "Supervisor", "BlockStorage", "ObjectStore", "Catalog", "Keyring", "Network", "Input",
            "Compositor", "Update", "Policy", "Settings", "Authentication")
OUTCOMES = ("NotAttempted", "Restarted", "SuppressedByPolicy", "Failed")


def number(data: bytes, at: int, size: int) -> int:
    return int.from_bytes(data[at:at + size], "little")


def fnv(data: bytes) -> int:
    value = 0xCBF29CE484222325
    for byte in data:
        value = (value ^ byte) * 0x100000001B3 % 2**64
    return value


def decode(data: bytes) -> list[dict]:
    if len(data) != SIZE or data[:9] != b"BARYINCI\x01" or data[9] > ENTRIES or any(data[10:16]):
        raise ValueError("no incident log")
    if number(data, SIZE - 8, 8) != fnv(data[:-8]):
        raise ValueError("incident log checksum")
    end = 16 + data[9] * ENTRY
    if any(data[end:-8]):
        raise ValueError("bytes after the last incident")
    entries = []
    for at in range(16, end, ENTRY):
        entry = data[at:at + ENTRY]
        incident = entry[24:]
        entries.append({"first": number(entry, 0, 8), "last": number(entry, 8, 8), "count": number(entry, 16, 4),
                        "fault": FAULTS[incident[0]], "service": SERVICES[incident[1]],
                        "outcome": OUTCOMES[incident[2]], "attempt": number(incident, 4, 4),
                        "seconds": number(incident, 8, 4), "image": number(incident, 16, 8),
                        "code": incident[24:56].rstrip(b"\0").decode("ascii")})
    return entries


def read(image: bytes) -> list[dict]:
    """Latest incident last; empty when nothing was ever recorded."""
    state = volume_disk.analyse(image, frozenset((*run_settings.SLOT_OBJECTS_SYSTEM, OBJECT)),
                                volume_disk.VOLUME_SECTORS_V4)
    # A volume that never held the log has no place for it in its table yet.
    entry = next((found for found in state["objects"] if found["object"] == OBJECT), None)
    if entry is None or not entry["present"]:
        return []
    if entry["versions"][0]["name"] != NAME:
        raise ValueError("another object in the place of the incident log")
    return decode(bytes.fromhex(entry["versions"][0]["content_hex"]))
