#!/usr/bin/env python3
"""Read-only oracle for the fixed NAS-IPC-PROBE-1 disk outcome, not guest execution."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import stat
import struct
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import volume_disk

SNAPSHOT_BYTES = 17216
NS_BYTES = 4288
CORE_GENERATION = 11
# Eleven snapshot publications; all but the first also purge old volume history.
VOLUME_GENERATION = 21
# ADR-P02-GUEST-VOLUME-20261209: the guest's volume domain 1 (objects 8..15).
GUEST_OBJECTS = range(volume_disk.PER_DOMAIN, volume_disk.OBJECTS)


def check_clocks(table: dict, generation: int, label: str) -> None:
    """Domain 0 holds exactly `generation` NAS publications; domain 1 none.
    B/K N3 (#1025): domain 1 stays untouched until the oracle validates the
    sealed record framing of the guest's checkpoint (ADR item 5c)."""
    clocks = table["clocks"]
    if clocks[0] != generation or clocks[1] != 0:
        raise ValueError(f"unexpected {label} volume publication count or domain")


def untouched_or_sealed(decoded: dict) -> bool:
    """Domain-0 objects 1..7 and every domain-1 object untouched.
    shortcut: domain 1 must be empty, since no content check can tell sealed
    records from ordinary plaintext yet; accept domain-1 versions only once
    the oracle validates the sealed record framing (ADR item 5c)."""
    objects = decoded["objects"]
    return (
        all(obj["revision"] == 0 for obj in objects[1:volume_disk.PER_DOMAIN])
        and all(obj["revision"] == 0 and not obj["versions"]
                for obj in objects[volume_disk.PER_DOMAIN:])
        and all(c["revision"] == 0 for c in decoded["collections"])
    )


def principal(pid: int) -> bytes:
    if type(pid) is not int or not 0 < pid < 1 << 64:
        raise ValueError("invalid local probe PID")
    return b"NOSPROC1" + pid.to_bytes(8, "little") + bytes(16)


# P04 box 1: the stored administrator is the FIXTURE user of the manifest's
# admin session (NOSUSER1 + user_id, no authentication claim); its PID is
# still checked as a local probe PID but no longer appears on disk.
ADMIN_USER = 1


def admin_principal(admin_pid: int) -> bytes:
    principal(admin_pid)
    return b"NOSUSER1" + ADMIN_USER.to_bytes(8, "little") + bytes(16)


def identities(admin_pid: int, guest_pid: int) -> tuple[bytes, bytes]:
    """The stored administrator and guest principals. The administrator is
    stored as the fixture user, never as its PID, so comparing the principals
    cannot catch equal PIDs; every checker compares the PIDs here (#907)."""
    admin, guest = admin_principal(admin_pid), principal(guest_pid)
    if admin_pid == guest_pid:
        raise ValueError("admin and guest must be different local principals")
    return admin, guest


def check_snapshot(snapshot: bytes, admin_pid: int, guest_pid: int) -> None:
    admin, guest = identities(admin_pid, guest_pid)
    if len(snapshot) != SNAPSHOT_BYTES:
        raise ValueError("NAS snapshot length")
    namespaces = [snapshot[64 + i * NS_BYTES:96 + i * NS_BYTES] for i in range(2)]
    if any(ns == bytes(32) for ns in namespaces) or namespaces[0] == namespaces[1]:
        raise ValueError("missing or duplicate NAS namespace")
    # Reconstruct both exact final tombstones, including all cleared bytes.
    # This is deliberately not a second general-purpose NAS schema decoder.
    expected = bytearray(SNAPSHOT_BYTES)
    expected[:8] = b"NOSNAS01"
    struct.pack_into("<H", expected, 8, 1)
    struct.pack_into("<Q", expected, 16, CORE_GENERATION)
    expected[24:56] = admin
    for index, quota in enumerate((256, 128)):
        at = 64 + index * NS_BYTES
        expected[at:at + 32] = namespaces[index]
        expected[at + 32] = 4
        struct.pack_into("<Q", expected, at + 40, 2)
        struct.pack_into("<I", expected, at + 48, quota)
        expected[at + 56:at + 88] = guest
    if snapshot != expected:
        raise ValueError("NAS final tombstone, identity or cleared bytes mismatch")


def check_image(
    image: bytes, admin_pid: int, guest_pid: int, normal_sha256: str | None = None
) -> dict:
    if len(image) != volume_disk.IMAGE_SECTORS * volume_disk.SECTOR:
        raise ValueError("synthetic image size")
    digest = hashlib.sha256(image).hexdigest()
    if normal_sha256 is not None:
        if (
            len(normal_sha256) != 64
            or any(c not in "0123456789abcdef" for c in normal_sha256)
        ):
            raise ValueError("normal image SHA-256 must be 64 lowercase hex characters")
        if digest != normal_sha256:
            raise ValueError("cold recovery changed disk bytes")
    volume = image[
        volume_disk.FIRST * volume_disk.SECTOR:
        (volume_disk.FIRST + volume_disk.VOLUME_SECTORS) * volume_disk.SECTOR
    ]
    table = volume_disk.choose(volume)
    check_clocks(table, VOLUME_GENERATION, "fixed-probe")
    # Bound revisions before analyse's fixture search; arbitrary u64 revisions
    # must not turn a malicious image into an effectively unbounded host loop.
    decoded = volume_disk.analyse(image, opaque=frozenset({0, *GUEST_OBJECTS}))
    authority = decoded["objects"][0]
    if (
        not authority["present"]
        or authority["revision"] != VOLUME_GENERATION
        or len(authority["versions"]) != 1
        or authority["collection"] != 0
        or authority["tags"] != 0
        or authority["kind"] != 0
        or not untouched_or_sealed(decoded)
    ):
        raise ValueError("authority object history or unrelated volume state changed")
    current = authority["versions"][0]
    if current["name"] != "nas-authority-v1" or current["length"] != SNAPSHOT_BYTES:
        raise ValueError("wrong authority record")
    check_snapshot(bytes.fromhex(current["content_hex"]), admin_pid, guest_pid)
    return {
        "schema_version": 1,
        "oracle": "NAS-IPC-PROBE-1-fixed-end-state",
        "image_sha256": digest,
        "volume_generation": VOLUME_GENERATION,
        "core_generation": CORE_GENERATION,
        "status": "Evicted",
        "epoch": 2,
        "quota": 256,
        "namespace_count": 2,
        "stored_ciphertext_bytes": 0,
        "authority_history_versions": 0,
        "scope_canaries_valid": True,
        "cold_disk_unchanged": True if normal_sha256 is not None else None,
        "guest_execution": "not-assessed",
    }


# P04-T1 (LP-25) interrupted-purge fixture: initialize, invite, accept, commit,
# revoke, evict = six core publications. The NAS dies after evict's volume WRITE
# and before its history PURGE: volume revision 10 (1 + 4 write/purge pairs + 1
# write) keeps one history version. The repair boot's explicit PURGE gives 11.
INTERRUPT_CORE_GENERATION = 6
INTERRUPT_VOLUME_GENERATION = {"interrupt": 10, "repair": 11}
INTERRUPT_QUOTA = 128
INTERRUPT_CONTENT = bytes((i * 17 + 9) & 0xFF for i in range(96))
NS_HEADER = 128


def interrupt_snapshot(namespace: bytes, admin_pid: int, guest_pid: int, *,
                       generation: int, revoked_copy: bool) -> bytes:
    """Exact single-namespace snapshot: the Evicted tombstone, or the Revoked
    predecessor that still holds the guest's synthetic ciphertext copy."""
    admin, guest = identities(admin_pid, guest_pid)
    if admin == guest or len(namespace) != 32 or namespace == bytes(32):
        raise ValueError("invalid interrupted-purge identity")
    expected = bytearray(SNAPSHOT_BYTES)
    expected[:8] = b"NOSNAS01"
    struct.pack_into("<H", expected, 8, 1)
    struct.pack_into("<Q", expected, 16, generation)
    expected[24:56] = admin
    expected[64:96] = namespace
    expected[96] = 3 if revoked_copy else 4
    struct.pack_into("<Q", expected, 104, 2)
    struct.pack_into("<I", expected, 112, INTERRUPT_QUOTA)
    expected[120:152] = guest
    if revoked_copy:
        at = 64 + NS_HEADER
        struct.pack_into("<QH", expected, at, 1, len(INTERRUPT_CONTENT))
        expected[at + 16:at + 16 + len(INTERRUPT_CONTENT)] = INTERRUPT_CONTENT
    return bytes(expected)


def check_interrupted_image(image: bytes, admin_pid: int, guest_pid: int, stage: str) -> dict:
    """`interrupt`: Evicted current plus exactly one retained Revoked copy.
    `repair`: the same Evicted current and no history. Logical volume state
    only; freed sectors are not inspected and no physical erasure is claimed."""
    if stage not in INTERRUPT_VOLUME_GENERATION:
        raise ValueError("unknown interrupted-purge stage")
    generation = INTERRUPT_VOLUME_GENERATION[stage]
    history = 1 if stage == "interrupt" else 0
    versions = authority_versions(image, generation, history, "interrupted-purge")
    current = versions[0]
    namespace = current[64:96]
    if current != interrupt_snapshot(namespace, admin_pid, guest_pid,
                                     generation=INTERRUPT_CORE_GENERATION, revoked_copy=False):
        raise ValueError("interrupted-purge current tombstone mismatch")
    if history and versions[1] != interrupt_snapshot(
            namespace, admin_pid, guest_pid,
            generation=INTERRUPT_CORE_GENERATION - 1, revoked_copy=True):
        raise ValueError("interrupted-purge retained version is not the exact revoked copy")
    return {
        "schema_version": 1,
        "oracle": f"NAS-IPC-PROBE-1-interrupted-purge-{stage}",
        "image_sha256": hashlib.sha256(image).hexdigest(),
        "volume_generation": generation,
        "core_generation": INTERRUPT_CORE_GENERATION,
        "status": "Evicted",
        "epoch": 2,
        "quota": INTERRUPT_QUOTA,
        "namespace_count": 1,
        "authority_history_versions": history,
        "retained_ciphertext_bytes": len(INTERRUPT_CONTENT) * history,
        "scope_canaries_valid": True,
        "physical_erasure": "not-assessed",
        "guest_execution": "not-assessed",
    }


def authority_versions(image: bytes, generation: int, history: int, label: str) -> list[bytes]:
    """The authority object's current version and `history` older ones, after
    checking the exact volume publication count and untouched other objects."""
    if len(image) != volume_disk.IMAGE_SECTORS * volume_disk.SECTOR:
        raise ValueError("synthetic image size")
    volume = image[
        volume_disk.FIRST * volume_disk.SECTOR:
        (volume_disk.FIRST + volume_disk.VOLUME_SECTORS) * volume_disk.SECTOR
    ]
    table = volume_disk.choose(volume)
    check_clocks(table, generation, label)
    decoded = volume_disk.analyse(image, opaque=frozenset({0, *GUEST_OBJECTS}))
    authority = decoded["objects"][0]
    if (
        not authority["present"]
        or authority["revision"] != generation
        or len(authority["versions"]) != 1 + history
        or authority["collection"] != 0
        or authority["tags"] != 0
        or authority["kind"] != 0
        or not untouched_or_sealed(decoded)
    ):
        raise ValueError(f"{label} authority history or unrelated volume state differs")
    if any(v["name"] != "nas-authority-v1" or v["length"] != SNAPSHOT_BYTES
           for v in authority["versions"]):
        raise ValueError("wrong authority record")
    return [bytes.fromhex(v["content_hex"]) for v in authority["versions"]]


# P02-T3 offline/resume: initialize, invite, accept, commit = four core
# publications (offline); the resume boot's reconciled commit adds the fifth.
# Open, Stage, Head, Read and plain recovery publish nothing.
RESUME_CORE_GENERATION = {"offline": 4, "resume": 5}
RESUME_REVISION = {"offline": (1, INTERRUPT_CONTENT),
                   "resume": (2, bytes((i * 29 + 3) & 0xFF for i in range(32)))}


def active_snapshot(namespace: bytes, admin: bytes, guest: bytes, *, generation: int,
                    revision: int, content: bytes) -> bytes:
    """Exact single-namespace Active snapshot (epoch 1, quota 128) whose
    object 0 holds `content` at `revision`; every other byte is cleared."""
    expected = bytearray(SNAPSHOT_BYTES)
    expected[:8] = b"NOSNAS01"
    struct.pack_into("<H", expected, 8, 1)
    struct.pack_into("<Q", expected, 16, generation)
    expected[24:56] = admin
    expected[64:96] = namespace
    expected[96] = 2
    struct.pack_into("<Q", expected, 104, 1)
    struct.pack_into("<I", expected, 112, INTERRUPT_QUOTA)
    expected[120:152] = guest
    at = 64 + NS_HEADER
    struct.pack_into("<QH", expected, at, revision, len(content))
    expected[at + 16:at + 16 + len(content)] = content
    return bytes(expected)


def check_resume_image(image: bytes, admin_pid: int, guest_pid: int, stage: str) -> dict:
    """One Active namespace (epoch 1, quota 128) whose object 0 holds exactly
    revision 1 after `offline` or the reconciled revision 2 after `resume`."""
    if stage not in RESUME_CORE_GENERATION:
        raise ValueError("unknown offline/resume stage")
    core = RESUME_CORE_GENERATION[stage]
    volume = 1 + 2 * (core - 1)
    (current,) = authority_versions(image, volume, 0, "offline/resume")
    admin, guest = identities(admin_pid, guest_pid)
    namespace = current[64:96]
    if admin == guest or namespace == bytes(32):
        raise ValueError("invalid offline/resume identity")
    revision, content = RESUME_REVISION[stage]
    if current != active_snapshot(namespace, admin, guest, generation=core,
                                  revision=revision, content=content):
        raise ValueError("offline/resume snapshot, object revision or cleared bytes mismatch")
    return {
        "schema_version": 1,
        "oracle": f"NAS-IPC-PROBE-1-{stage}",
        "image_sha256": hashlib.sha256(image).hexdigest(),
        "volume_generation": volume,
        "core_generation": core,
        "status": "Active",
        "epoch": 1,
        "quota": INTERRUPT_QUOTA,
        "namespace_count": 1,
        "object_revision": revision,
        "stored_ciphertext_bytes": len(content),
        "authority_history_versions": 0,
        "scope_canaries_valid": True,
        "client_persistence": "not-assessed",
        "guest_execution": "not-assessed",
    }


# P04 (LP-25) revoke window: initialize, invite, accept, commit, revoke = five
# core publications. The NAS dies after revoke's volume WRITE and before its
# history PURGE: volume revision 8 (1 + 3 write/purge pairs + 1 write) keeps
# the Active commit snapshot as history. The repair boot's explicit PURGE (9)
# and the administrator's Evict (write 10, purge 11) end in the same exact
# state as the P04-T1 repair: one Evicted tombstone, core 6, no history.
REVOKE_INTERRUPT_VOLUME_GENERATION = 8
REVOKE_STAGES = ("revoke_interrupt", "revoke_repair")


def check_revoke_window_image(image: bytes, admin_pid: int, guest_pid: int, stage: str) -> dict:
    """`revoke_interrupt`: the Revoked current still holding the guest's
    ciphertext plus exactly one retained Active commit snapshot.
    `revoke_repair`: the exact P04-T1 repaired tombstone and no history.
    Logical volume state only; no physical erasure is claimed."""
    if stage not in REVOKE_STAGES:
        raise ValueError("unknown revoke-window stage")
    if stage == "revoke_repair":
        result = check_interrupted_image(image, admin_pid, guest_pid, "repair")
        result["oracle"] = "NAS-IPC-PROBE-1-revoke-window-revoke_repair"
        return result
    generation = INTERRUPT_CORE_GENERATION - 1
    current, retained = authority_versions(
        image, REVOKE_INTERRUPT_VOLUME_GENERATION, 1, "revoke-window")
    namespace = current[64:96]
    if current != interrupt_snapshot(namespace, admin_pid, guest_pid,
                                     generation=generation, revoked_copy=True):
        raise ValueError("revoke-window current is not the exact revoked copy")
    if retained != active_snapshot(namespace, admin_principal(admin_pid), principal(guest_pid),
                                   generation=generation - 1, revision=1,
                                   content=INTERRUPT_CONTENT):
        raise ValueError("revoke-window retained version is not the exact Active commit")
    return {
        "schema_version": 1,
        "oracle": f"NAS-IPC-PROBE-1-revoke-window-{stage}",
        "image_sha256": hashlib.sha256(image).hexdigest(),
        "volume_generation": REVOKE_INTERRUPT_VOLUME_GENERATION,
        "core_generation": generation,
        "status": "Revoked",
        "epoch": 2,
        "quota": INTERRUPT_QUOTA,
        "namespace_count": 1,
        "authority_history_versions": 1,
        "retained_ciphertext_bytes": 2 * len(INTERRUPT_CONTENT),
        "scope_canaries_valid": True,
        "physical_erasure": "not-assessed",
        "guest_execution": "not-assessed",
    }


# P04 box 5: each fault stage starts on the passing offline image (Active,
# core 4, volume 7). The volume service answers `Io` before any device or
# store access, so the oracle sees the state before the faulted operation:
# PURGE fault = revoke's WRITE landed, its PURGE did not (the exact
# revoke-window image); COMMIT fault = nothing landed (the exact offline
# image; streamed but uncommitted data sectors are not authority state). The
# cold boots on these images reuse the revoke-repair and resume oracles.
VOLUME_FAULT_ORACLE = {
    "fault_purge": (check_revoke_window_image, "revoke_interrupt"),
    "fault_purge_repair": (check_revoke_window_image, "revoke_repair"),
    "fault_commit": (check_resume_image, "offline"),
    "fault_commit_resume": (check_resume_image, "resume"),
}


def check_volume_fault_image(image: bytes, admin_pid: int, guest_pid: int, stage: str) -> dict:
    """The exact logical image a volume-service `Io` at revoke's PURGE or
    COMMIT must leave, and the exact image after the cold boot on it."""
    if stage not in VOLUME_FAULT_ORACLE:
        raise ValueError("unknown volume-fault stage")
    check, reused = VOLUME_FAULT_ORACLE[stage]
    result = check(image, admin_pid, guest_pid, reused)
    result["oracle"] = f"NAS-IPC-PROBE-1-volume-fault-{stage}"
    result["physical_erasure"] = "not-assessed"
    return result


# R41/FR-P01-S1 invite refusal: initialize, Invite A, Invite B, Invite C, the
# S5 withdrawal (Revoke) of C and Accept A are the only core publications (6);
# every refusal publishes nothing. Volume revision 11 is 1 + 5 write/purge
# pairs, with no retained history.
INVITE_REFUSAL_CORE_GENERATION = 6
INVITE_REFUSAL_VOLUME_GENERATION = 11
# The product lifetime, and the kernel's stage tick limit that bounds `now`.
INVITE_LIFETIME = 6000
STAGE_TICK_LIMIT = 20000


def check_invite_refusal_image(image: bytes, admin_pid: int, guest_pid: int) -> dict:
    """Namespace A Active (accepted once, empty), namespace B still Offered,
    namespace C withdrawn (R41/FR-P01-S5: Revoked, epoch 2, invitation and
    expiry cleared). B's nonce is random and its expiry a boot tick, so those
    40 bytes are checked by structure; every other byte is exact."""
    (current,) = authority_versions(
        image, INVITE_REFUSAL_VOLUME_GENERATION, 0, "invite-refusal")
    admin, guest = identities(admin_pid, guest_pid)
    namespaces = [current[64 + i * NS_BYTES:96 + i * NS_BYTES] for i in range(3)]
    if (admin == guest or any(ns == bytes(32) for ns in namespaces)
            or len(set(namespaces)) != 3):
        raise ValueError("invalid invite-refusal identity")
    at = 64 + NS_BYTES
    nonce = current[at + 88:at + 120]
    (expires,) = struct.unpack_from("<Q", current, at + 120)
    if nonce in (bytes(32), *namespaces):
        raise ValueError("invite-refusal offer lost its invitation nonce")
    if not INVITE_LIFETIME < expires < STAGE_TICK_LIMIT + INVITE_LIFETIME:
        raise ValueError("invite-refusal offer expiry outside the boot tick bounds")
    expected = bytearray(SNAPSHOT_BYTES)
    expected[:8] = b"NOSNAS01"
    struct.pack_into("<H", expected, 8, 1)
    struct.pack_into("<Q", expected, 16, INVITE_REFUSAL_CORE_GENERATION)
    expected[24:56] = admin
    for index, (status, epoch) in enumerate(((2, 1), (1, 1), (3, 2))):
        base = 64 + index * NS_BYTES
        expected[base:base + 32] = namespaces[index]
        expected[base + 32] = status
        struct.pack_into("<Q", expected, base + 40, epoch)
        struct.pack_into("<I", expected, base + 48, INTERRUPT_QUOTA)
        expected[base + 56:base + 88] = guest
    expected[at + 88:at + 120] = nonce
    struct.pack_into("<Q", expected, at + 120, expires)
    if current != bytes(expected):
        raise ValueError("invite-refusal snapshot, status or cleared bytes mismatch")
    return {
        "schema_version": 1,
        "oracle": "NAS-IPC-PROBE-1-invite-refusal",
        "image_sha256": hashlib.sha256(image).hexdigest(),
        "volume_generation": INVITE_REFUSAL_VOLUME_GENERATION,
        "core_generation": INVITE_REFUSAL_CORE_GENERATION,
        "status": ["Active", "Offered", "Revoked"],
        "epoch": [1, 1, 2],
        "quota": INTERRUPT_QUOTA,
        "namespace_count": 3,
        "offer_expires_tick": expires,
        "stored_ciphertext_bytes": 0,
        "authority_history_versions": 0,
        "guest_execution": "not-assessed",
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("--admin-pid", type=int, required=True)
    parser.add_argument("--guest-pid", type=int, required=True)
    parser.add_argument("--normal-sha256")
    parser.add_argument("--stage", choices=sorted((*INTERRUPT_VOLUME_GENERATION, *REVOKE_STAGES,
                                                   *VOLUME_FAULT_ORACLE)))
    args = parser.parse_args()
    try:
        with args.image.open("rb") as stream:
            info = os.fstat(stream.fileno())
            expected = volume_disk.IMAGE_SECTORS * volume_disk.SECTOR
            if not stat.S_ISREG(info.st_mode) or info.st_size != expected:
                raise ValueError("only a regular 1-MiB synthetic image is accepted")
            image = stream.read(expected + 1)
        if args.stage:
            if args.normal_sha256:
                raise ValueError("--normal-sha256 applies only to the normal/cold oracle")
            check = (check_revoke_window_image if args.stage in REVOKE_STAGES
                     else check_volume_fault_image if args.stage in VOLUME_FAULT_ORACLE
                     else check_interrupted_image)
            result = check(image, args.admin_pid, args.guest_pid, args.stage)
        else:
            result = check_image(image, args.admin_pid, args.guest_pid, args.normal_sha256)
    except (OSError, ValueError) as error:
        parser.exit(2, f"NAS disk oracle failed: {error}\n")
    print(json.dumps(result, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
