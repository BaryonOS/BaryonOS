#!/usr/bin/env python3
"""TEST: the kernel's side of an installer start (issue #1623).

The machine starts from a signed installation medium. A probe has the place of the installer and
init asks for one known disk without a person, so this shows only what the kernel gives and refuses.
`--build` makes the medium; each `--case` starts it once with a new target disk on a computer that
never saw this system: blank firmware variables and a new TPM. The medium must never change, the
target only where the probe wrote its one sector, and the firmware only as the case says."""
from __future__ import annotations
import argparse
import hashlib
import json
import re
import shutil
import struct
import subprocess
import sys
import time
import uuid
from contextlib import nullcontext
from pathlib import Path
from tempfile import TemporaryDirectory

from common import BUILD, TARGET, environment, firmware, save_json, source_hash, tpm_args
from evidence_paths import build_reference, qemu_report_command, report_error
import hw_inventory_image as esp_image
import install_disk
import install_order
from release_image_gate import TRIAL_MARK
import run_product_boot as rpb
import run_tpm
from run_signed_desktop import TABLE_USED, reserve_for_device, table_machine
import run_window_session_net as net
import tpm_seed

PROBE_FEATURE = "test-window-session-installer"
FEATURE = PROBE_FEATURE
PROJECTS_FEATURE = "test-window-session-key-gates"
RELEASE_FEATURE = "native-window-session-product"  # What the medium installs.
OUT = BUILD / "run/installer-kernel"
SIZE = 1024 * 1024 * 1024
MEDIUM = 512 * 1024 * 1024
MEMORY = "512M"  # The loader keeps 96 MiB of the medium above the first 256 MiB.
# No room for that copy; and room for it, but not for the 64 MiB in which a password becomes a key (#2401).
SMALL = {"little-memory": "256M", "no-key-memory": "416M"}
SECTOR = 2048
MARK = b"INSTALLER-PROBE1"  # Then the 32 bytes of the token, and zeroes.
PENDING, REGISTERED = (name.encode("utf-16-le") for name in ("BaryonOsPending\0", "BaryonOsRegistered\0"))
HASH = hashlib.sha256(b"an earlier medium").digest()
KNOWN, OTHER = "BARYON-TEST-TARGET", "BARYON-TEST-OTHER"
LINE = re.compile(rb"^((?:INSTALLER:|TEST:INSTALLER_(?!GRANT)|DISK:).*?)\r?$", re.M)
# The kernel stops here, or a check of init failed.
FAILURE = re.compile(rb"^(?:WINDOW:FAIL|LANGUAGE_FILE:FAIL|KERNEL:PANIC|M\d+[A-Z]*:FAIL)", re.M)
SECTORS = SIZE // 512
# The kernel itself refuses to write the copy of the medium.
START = ["DISK:CAPTURED", "TEST:INSTALLER_MEDIUM_READ_ONLY", "INSTALLER:START"]
SEEN = f"INSTALLER:TARGET:{SECTORS:020d}"
REFUSED = [*START, SEEN, "INSTALLER:REFUSED", f"TEST:INSTALLER_EXIT:{100:020d}"]
REPLACED = SIZE * 2  # The probe then waits until the screen is replaced.
GIVEN = [*START, SEEN, "INSTALLER:WRITE_RIGHT", *(f"INSTALLER:STEP:{n:020d}" for n in (1, 2, 3)), "INSTALLER:DONE",
         f"TEST:INSTALLER_EXIT:{0:020d}"]
SCREEN = [*START, SEEN.replace(str(SECTORS), str(SECTORS * 2)), *GIVEN[4:7], f"TEST:INSTALLER_LINK:{2:020d}", *GIVEN[7:]]
# Init fetches the answer after the installer has ended, and still hears that the right was given.
ENDS = SIZE * 3
ENDED = [*START, SEEN.replace(str(SECTORS), str(SECTORS * 3)), "INSTALLER:WRITE_RIGHT", f"TEST:INSTALLER_EXIT:{101:020d}",
         f"INSTALLER:STOPPED:{0:020d}"]
# A bad question closes the first one; another question after the right was given; done and gone at once.
SPOILED, OTHER_FIRST, AT_ONCE = SIZE // 2, SIZE // 4, SIZE // 8
# One step of the writing takes longer than the watchdog of the firmware's table, which resets after 14 s.
LONG_STEP = SIZE // 16
SIZES = {"screen": REPLACED, "ends": ENDS, "spoiled": SPOILED, "other-first": OTHER_FIRST, "at-once": AT_ONCE,
         "long-step": LONG_STEP}


def sized(expected: list[str], size: int) -> list[str]:
    return [line.replace(SEEN, f"INSTALLER:TARGET:{size // 512:020d}") for line in expected]


SUPPORT = {1: "C1", 2: "C5", 3: "C5", 4: "C2", 5: "C3", 6: "C6", 7: "C6", 9: "C4", 10: "C4", 11: "C7", 12: "C8", 13: "C9", 14: "C10", 128: "D2"}
# Changes in the copied bytes, or in the separate manifest that covers them.
STORE_START = esp_image.PART_START + install_disk.FIRMWARE
CHANGES = {"changed-firmware": STORE_START - 1, "changed-header": STORE_START,
           "changed-header-copy": STORE_START + rpb.disk.HEADER_COPY}
SIGNED_CASES = ("no-release", "damaged-release", "wrong-proof-version", "swapped-manifests", "short-image",
                "whole-places")
LIMITS = ("limits-off", "limits-none", "locked-out")
REASONS = {**dict.fromkeys((*CHANGES, *SIGNED_CASES, "missing-proof", "release-as-proof"), 6),
           "no-tpm": 1, "bad-pending": 3, "bad-registered": 3, "registered": 4, "other-pending": 4, "tpm-records": 5,
           "old-release": 7,
           "older-release": 7, "owned-tpm": 9, "full-tpm": 9, "no-account": 9, "taken-probe": 9,
           "endorsement-password": 10,
           **dict.fromkeys(LIMITS, 12), "hidden-p384": 11, "weak-key": 13, "no-key-memory": 14, "device-memory": 14}
# What someone between the computer and its TPM changes.
CHANGED_TPM = {"hidden-p384": "hidden", "weak-key": "weak"}
HALTS = {"release-only": b"BOOT:FAIL:NO_INSTALLER", "old-installer": b"BOOT:FAIL:NO_INSTALLER",
         "installer-on-disk": b"BOOT:RECOVERY:REQUIRED", "medium-read-error": b"BOOT:FAIL:MEDIUM_READ",
         "little-memory": b"BOOT:FAIL:MEDIUM_MEMORY"}
# What the screen says.
SAID = {"installer-on-disk": b"Reason: L5 (TPM_UNENROLLED)", "medium-read-error": b"Reason: L4 (MEDIUM_READ)",
        "little-memory": b"Reason: L4 (MEDIUM_MEMORY)"}
SEEDED = {"tpm-records": "update-provisioned", "unfinished-tpm": "update-provisioned",
          "owned-tpm": "foreign-owner", "full-tpm": "nv-full", "no-account": "nv-four", "taken-probe": "probe-taken",
          "endorsement-password": "foreign-endorsement",
          **{name: name for name in LIMITS}}
# The power goes after this write of the loader: the five trial indices, then the two of the firmware.
CUTS = {"cut-probe": 1, "cut-1": 2, "cut-2": 3}

# Installers whose kernel has a service that no installer start may have.
SERVICES = {"projects": "p2", "sign-in": "p3"}


# Name: identity and options of the target (None: no such disk), serial of the medium, lines.
CASES = {
    "given": (KNOWN, "", "MEDIUM", GIVEN),
    "read-only-medium": (KNOWN, "", "MEDIUM", GIVEN),
    "occupied": (KNOWN, "", "MEDIUM", GIVEN),
    "other-identity": (OTHER, "", "MEDIUM", REFUSED),
    "no-identity": ("", "", "MEDIUM", REFUSED),
    "medium-named": (OTHER, "", KNOWN, REFUSED),
    "large-sectors": (KNOWN, ",logical_block_size=4096,physical_block_size=4096", "MEDIUM", REFUSED),
    "changed": (KNOWN, "", "MEDIUM", REFUSED),
    "screen": (KNOWN, "", "MEDIUM", SCREEN),
    "ends": (KNOWN, "", "MEDIUM", ENDED),
    "spoiled": (KNOWN, "", "MEDIUM", sized(REFUSED, SPOILED)),
    "other-first": (KNOWN, "", "MEDIUM", sized(GIVEN, OTHER_FIRST)),
    "at-once": (KNOWN, "", "MEDIUM", sized(GIVEN, AT_ONCE)),
    "long-step": (KNOWN, "", "MEDIUM", sized(GIVEN, LONG_STEP)),
    # The kernel needs no driver for the medium: only the firmware reads it.
    "usb": (KNOWN, "", "MEDIUM", GIVEN),
    "usb-preview": (KNOWN, "", "MEDIUM", []),
    "usb-storage": (KNOWN, "", "MEDIUM", []),
    "usb-cancel": (KNOWN, "", "MEDIUM", []),
    "nvme": (KNOWN, "", "MEDIUM", GIVEN),
    "usb-gone": (KNOWN, "", "MEDIUM", GIVEN),
    # The probe asks this target whether it is zero, before it has a right to write.
    "nvme-target": (KNOWN, "", "MEDIUM", GIVEN),
    # The target is a copy of the medium, or has one of its two partition tables.
    "copy": (KNOWN, "", "MEDIUM", REFUSED),
    "first-table": (KNOWN, "", "MEDIUM", REFUSED),
    "last-table": (KNOWN, "", "MEDIUM", REFUSED),
    # Neither checksum is right, so this is no table.
    "broken-tables": (KNOWN, "", "MEDIUM", GIVEN),
    "table-read-error": (KNOWN, "", "MEDIUM", REFUSED),
    "write-error": (KNOWN, "", "MEDIUM", [*START, SEEN, "INSTALLER:WRITE_RIGHT", *GIVEN[5:7],
                                          f"TEST:INSTALLER_EXIT:{41:020d}", f"INSTALLER:STOPPED:{0:020d}"]),
    **{name: (None, "", "MEDIUM", [*START, "INSTALLER:REFUSED", f"TEST:INSTALLER_EXIT:{100:020d}"])
       for name in ("no-target", "empty-bridge")},
    # The loader gives the reason and no token, and the kernel then never a right to write.
    **{name: (KNOWN, "", "MEDIUM", [*START[:2], f"INSTALLER:NO_TOKEN:{reason:020d}",
                                    f"INSTALLER:SUPPORT:{SUPPORT[reason]}", START[2], SEEN,
                                    f"TEST:INSTALLER_EXIT:{100:020d}"]) for name, reason in REASONS.items()},
    # A registration that was cut, by the definition of the design: a new medium goes on.
    "unfinished": (KNOWN, "", "MEDIUM", GIVEN),
    "unfinished-tpm": (KNOWN, "", "MEDIUM", GIVEN),
    **dict.fromkeys(CUTS, (KNOWN, "", "MEDIUM", GIVEN)),
    # The loader starts nothing.
    **dict.fromkeys(HALTS, (KNOWN, "", "MEDIUM", [])),
    # An image with a sign-in, key or project service stops before it makes any process.
    **dict.fromkeys(SERVICES, (KNOWN, "", "MEDIUM", [])),
}


class Resize(net.RelinkFault):
    """The disk gets another size after the installer saw it and before init asks for the right."""

    def __call__(self, serial, process):
        if self.actions or SEEN.encode() not in serial:
            return
        self.qmp, self.directory = self.connect(self.run_dir, process, self.deadline)
        self.qmp.command("block_resize", {"device": "target", "size": SIZE * 2})
        self.actions.append(dict(resized=SIZE * 2))


class Screen(net.RelinkFault):
    """F12 ends the TEST compositor while the installer writes."""

    def __call__(self, serial, process):
        if self.actions or f"INSTALLER:STEP:{2:020d}".encode() not in serial:
            return
        self.qmp, self.directory = self.connect(self.run_dir, process, self.deadline)
        self.qmp.command("send-key", {"keys": [{"type": "qcode", "data": "f12"}], "hold-time": 1})
        self.actions.append(dict(key="f12"))


class Unplug(net.RelinkFault):
    """The person takes the medium out as soon as the kernel starts."""

    def __call__(self, serial, process):
        if self.actions or b"BOOT:EBS_OK" not in serial:
            return
        self.qmp, self.directory = self.connect(self.run_dir, process, self.deadline)
        def attached():
            devices = self.qmp.command("qom-list", {"path": "/machine/peripheral"})
            return any(device["name"] == "stick" for device in devices)

        if not attached():
            raise ValueError("USB stick missing before removal")
        self.qmp.command("device_del", {"id": "stick"})
        while attached():
            time.sleep(0.01)  # Each QMP command enforces the shared deadline.
        if b"INSTALLER:DONE" in (self.run_dir / "serial.txt").read_bytes():
            raise ValueError("USB removal came after installation")
        self.actions.append(dict(removed="stick"))


READY = b"BOOT:INSTALLER_PREVIEW:READY"
CONTINUE = b"BOOT:INSTALLER_PREVIEW:CONTINUE"
CANCELLED = b"BOOT:INSTALLER_PREVIEW:CANCELLED"


def preview_markers(output: bytes) -> list[bytes] | None:
    """Return complete preview lines, or None if preparation is unsafe."""
    if b"BOOT:FAIL:" in output:
        return None
    prefix = b"BOOT:INSTALLER_PREVIEW:"
    before, exited, after = output.partition(b"BOOT:EBS_OK")
    complete, _, partial = before.rpartition(b"\n")
    if prefix in partial or prefix in after:
        return None
    markers = [line.removesuffix(b"\r") for line in complete.split(b"\n") if prefix in line]
    if exited and markers != [READY, CONTINUE]:
        return None
    return markers


class Prepare(net.RelinkFault):
    """Choose preparation once. The existing disk choice is a separate action."""

    key = "f8"

    def __call__(self, serial, process):
        if self.actions or preview_markers(serial) != [READY]:
            return
        self.qmp, self.directory = self.connect(self.run_dir, process, self.deadline)
        try:
            if self.qmp.command("send-key", {"keys": [{"type": "qcode", "data": self.key}], "hold-time": 50}) != {}:
                raise ValueError("could not select the firmware action")
            self.actions.append(dict(key=self.key))
        finally:
            net.RelinkFault.close(self)
            self.qmp = None

    def evidence(self):
        return dict(actions=self.actions)


class Cancel(Prepare):
    key = "esc"


def preparing(hook):
    if hook is None:
        return Prepare

    class WithPreview(Prepare):
        def __init__(self, directory, deadline):
            super().__init__(directory, deadline)
            self.after = hook(directory, deadline)

        def __call__(self, serial, process):
            super().__call__(serial, process)
            if self.actions and preview_markers(serial) == [READY, CONTINUE]:
                self.after(serial, process)

        def close(self):
            super().close()
            self.after.close()

        def evidence(self):
            return self.after.evidence()

    return WithPreview


HOOKS = {"changed": Resize, "screen": Screen, "usb-gone": Unplug}


def lines(serial: bytes) -> list[str]:
    return [line.decode("ascii", "replace") for line in LINE.findall(serial)]


def services_refused(serial: bytes) -> bool:
    """KS-01 marks kernel startup, well before the first process."""
    markers = [line for line in serial.splitlines()
               if line.startswith((b"BOOT:INSTALLER:", b"BOOT:EBS_OK", b"BOOT:FAIL:", b"TEST:INSTALLER_"))
               or LINE.match(line) or FAILURE.match(line)]
    return b"KS-01:" not in serial and markers == [
        b"BOOT:INSTALLER:TOKEN", b"BOOT:EBS_OK", b"WINDOW:FAIL:SERVICES_ON_MEDIUM"]


def digest(path: Path, skip: int | None = None) -> str:
    """SHA-256 of a disk; the sector `skip` counts as zeroes."""
    result = hashlib.sha256()
    with path.open("rb") as file:
        for at in range(0, path.stat().st_size, 1 << 20):
            block = bytearray(file.read(1 << 20))
            if skip is not None and at <= skip * 512 < at + len(block):
                block[skip * 512 - at:skip * 512 - at + 512] = bytes(512)
            result.update(block)
    return result.hexdigest()


def record(name: bytes, data: bytes, attributes: int = 3, guid: bytes = rpb.FLOOR_GUID) -> bytes:
    """An edk2 AUTHENTICATED_VARIABLE_HEADER (NV and boot services), the name and the data."""
    header = struct.pack("<HBBIQ16sIII", 0x55AA, rpb.VAR_ADDED, 0, attributes, 0, bytes(16), 0, len(name), len(data))
    return (header + guid + name + data).ljust(rpb.VAR_HEADER + len(name) + len(data) + 3 & ~3, b"\xff")


def posed(variables: bytes, records: bytes) -> bytes:
    """The same variable store with more records after its last one."""
    at = 0x48 + 28  # The headers of the firmware volume and of the variable store.
    while variables[at:at + 2] == b"\xaa\x55":
        name, data = struct.unpack_from("<II", variables, at + 36)
        at = at + rpb.VAR_HEADER + name + data + 3 & ~3
    if variables[at:at + len(records)] != b"\xff" * len(records):
        raise ValueError("no free space after the last variable")
    return variables[:at] + records + variables[at + len(records):]


def pending(token: bytes = HASH, unfinished: int = 0) -> bytes:
    return struct.pack("<8s32sQQ", b"BOSPND01", token, 2, unfinished)


def registered(token: bytes = HASH, minimum: int = 2, name: bytes = b"\0\x0c" + bytes(range(48))) -> bytes:
    kind = b"BOSREG02" if name[1] == 0x0C else b"BOSREG04" if name[34] else b"BOSREG03"
    return struct.pack("<8s32sQ50s6x", kind, token, minimum, name)


def firmware_records(name: str) -> bytes:
    """What the firmware already holds in this case."""
    unfinished = record(PENDING, pending()) + record(REGISTERED, registered())
    return {
        "bad-pending": record(PENDING, pending(), 7),
        "bad-registered": record(PENDING, pending()) + record(REGISTERED, registered()[:-1]),
        "registered": record(REGISTERED, registered()),
        "other-pending": record(PENDING, pending(bytes(32))) + record(REGISTERED, registered()),
        "unfinished": unfinished, "unfinished-tpm": unfinished, **dict.fromkeys(CUTS, unfinished),
        "old-release": record(rpb.FLOOR_NAME, (3).to_bytes(8, "little")),
        "old-installer": record(rpb.FLOOR_NAME, (3).to_bytes(8, "little")),
    }.get(name, b"")


def records(directory: Path) -> list:
    """Every record of the three variables of this system, deleted ones included."""
    variables = (directory / "OVMF_VARS.fd").read_bytes()
    return [rpb.floor_records(variables, name) for name in (rpb.FLOOR_NAME, PENDING, REGISTERED)]


def probes(tpm: Path, env: dict | None = None) -> list[int]:
    """Which of the five trial indices of the loader the TPM holds."""
    with tpm_seed.server(*run_tpm.swtpm(env), tpm) as server:
        return [n for n in range(5) if not isinstance(server.public(tpm_seed.PROBE + n), int)]


def live(found: list) -> list:
    return [[data for state, attributes, data in one if (state, attributes) == (rpb.VAR_ADDED, 3)] for one in found]


def change_byte(path: Path, sector: int) -> None:
    with path.open("r+b") as file:
        file.seek(sector * rpb.disk.SECTOR)
        byte = file.read(1)[0]
        file.seek(-1, 1)
        file.write(bytes([byte ^ 1]))


def inbox_store(name: str) -> bytearray:
    store = bytearray((rpb.OUT / "store.img").read_bytes())
    rpb.place(store, "recovery-inbox", "a2" if name == "account" else "r2")
    if name != "no-release":
        rpb.place(store, "inbox", "i2")
    if name == "damaged-release":
        store[(rpb.disk.REGIONS["inbox"][1] + 9) * 512] ^= 1
    first, second = (slice(at := rpb.disk.REGIONS[region][0] * 512, at + rpb.disk.MANIFEST_LEN)
                     for region in ("inbox", "recovery-inbox"))
    if name == "swapped-manifests":
        store[first], store[second] = store[second], store[first]
    if name == "short-image":
        # Rightly signed, for the front part of the image that is there.
        store[first] = (rpb.OUT / "i2-short.bin").read_bytes()
    return store


def copied(disk, inbox: bytes, recovery: bytes) -> list[int]:
    """`copied_sectors` of the loader: the sectors of each image that it copies, with the
    padding of the last block. Without two good manifests it copies no image."""
    try:
        found = [disk.parse_manifest(inbox), disk.parse_manifest(recovery, disk.TARGET_RECOVERY)]
    except ValueError:
        return [0, 0]
    if not all(found):
        return [0, 0]
    return [-(-manifest["image_length"] // 4096) * 8 for manifest in found]


def sign_copy(env: dict, store: bytearray, image: bytes, version: int, whole: bool = False) -> None:
    """Sign the digest of install_plan::pieces, in order, including all padding in them. With `whole`: the places of
    both images to their end, as before the copy had the length of the images."""
    disk = rpb.disk
    start = disk.SLOT_A_MANIFEST * disk.SECTOR
    if len(store) != disk.STORE_SIZE or len(image) != esp_image.IMAGE_BYTES:
        raise ValueError("unexpected installation image size")
    if any(store[start:start + disk.MANIFEST_SECTORS * disk.SECTOR]):
        raise ValueError("installation medium slot A is occupied")
    # Hash the firmware partition in place, followed by its on-disk padding.
    volume = memoryview(image)[esp_image.PART_START * disk.SECTOR:(esp_image.PART_END + 1) * disk.SECTOR]
    digest = hashlib.sha256(volume)
    digest.update(bytes(install_disk.FIRMWARE * disk.SECTOR - len(volume)))
    with memoryview(store) as data:
        digest.update(data[:disk.HEADER_SECTORS * disk.SECTOR])
        places = [at * disk.SECTOR for at in (disk.INBOX_MANIFEST, disk.RECOVERY_INBOX_MANIFEST)]
        lengths = copied(disk, *(bytes(data[at:at + disk.MANIFEST_LEN]) for at in places))
        if whole:
            lengths = [disk.IMAGE_CAPACITY_SECTORS] * 2
        for at, length in zip(places, lengths):
            digest.update(data[at:at + (disk.MANIFEST_SECTORS + length) * disk.SECTOR])
        digest.update(data[disk.HEADER_COPY * disk.SECTOR:(disk.HEADER_COPY + disk.HEADER_SECTORS) * disk.SECTOR])
    # Reuse the TEST signer without overwriting any of the desktop release files.
    with TemporaryDirectory(dir=rpb.OUT) as directory:
        name = f"{Path(directory).name}/copy"
        (rpb.OUT / f"{name}.elf").write_bytes(digest.digest())
        rpb.sign(env, name, version, "medium")
        proof = (rpb.OUT / f"{name}.bin").read_bytes()
    if len(proof) != disk.MANIFEST_LEN:
        raise ValueError("invalid installation manifest length")
    store[start:start + len(proof)] = proof


def prepare_proof(env: dict, esp: str, case: str = "") -> None:
    store = inbox_store(case)
    version = 3 if case == "wrong-proof-version" else 2
    sign_copy(env, store, esp_image.installation_image(rpb.OUT / f"esp-{esp}"), version, whole=case == "whole-places")
    start = rpb.disk.SLOT_A_MANIFEST * rpb.disk.SECTOR
    (rpb.OUT / f"copy-{case or esp}.bin").write_bytes(store[start:start + rpb.disk.MANIFEST_LEN])


def check_one_kind(esp: bytes, store: bytes) -> None:
    """A loader or a kernel of a trial installation never shares a medium with an ordinary one (issue #2398)."""
    images = (store[image * rpb.disk.SECTOR:][:rpb.disk.IMAGE_CAPACITY_SECTORS * rpb.disk.SECTOR]
              for _, image in rpb.disk.REGIONS.values())
    if len({TRIAL_MARK in part.lower() for part in (esp, *filter(any, images))}) != 1:
        raise ValueError("the medium mixes parts of a trial installation with ordinary parts")


def write_medium(path: Path, name: str, esp: str = "installer") -> None:
    """The installer in a recovery slot and the release that it copies in the inbox; or what the case spoils."""
    store = inbox_store(name)
    if name == "release-only":
        # A release and a recovery image where a normal disk would start them.
        rpb.place(store, "A", "i2")
        rpb.place(store, "recovery-0", "r2")
        rpb.place(store, "recovery-1", "i2")
    else:
        rpb.place(store, "recovery-0", {"old-release": "s3", "older-release": "s3", **SERVICES}.get(name, "s2"))
    normal = name == "installer-on-disk"
    if not normal and name != "release-only":
        start = rpb.disk.SLOT_A_MANIFEST * rpb.disk.SECTOR
        proof = name if name in (*SIGNED_CASES, "account") else esp
        store[start:start + rpb.disk.MANIFEST_LEN] = (rpb.OUT / f"copy-{proof}.bin").read_bytes()
    firmware_part = esp_image.installation_image(rpb.OUT / f"esp-{esp}")
    check_one_kind(firmware_part, bytes(store))
    path.unlink(missing_ok=True)
    install_disk.write(path, bytes(store), firmware_part, SIZE if normal else MEDIUM,
                       medium=not normal)


def prepare(env: dict, qemu: str, *, account: bool = False) -> None:
    from build import SIGNED_DESKTOP_LOADER, build
    rpb.prepare(env)
    build(SIGNED_DESKTOP_LOADER, FEATURE, "signed-installer")
    shutil.copytree(BUILD / "esp", rpb.OUT / "esp-installer")
    kernel = TARGET / "x86_64-unknown-none/release/os-kernel"
    for image, version in (("s2", 2), ("s3", 3)):
        shutil.copy2(kernel, rpb.OUT / f"{image}.elf")
        rpb.sign(env, image, version, "installer")
    # Keep the existing disk and power-cut cases on their original release.
    if account:
        build(SIGNED_DESKTOP_LOADER, RELEASE_FEATURE, "signed-release")
    for image, version in (("i1", 1), ("i2", 2)):
        shutil.copy2(kernel, rpb.OUT / f"{image}.elf")
        rpb.sign(env, image, version, "release")
    (rpb.OUT / "i2-short.elf").write_bytes((rpb.OUT / "i2.elf").read_bytes()[:1 << 20])
    rpb.sign(env, "i2-short", 2, "release")
    if account:
        # Keep the sign-in profile under a separately signed recovery role.
        shutil.copy2(rpb.OUT / "i2.elf", rpb.OUT / "a2.elf")
        rpb.sign(env, "a2", 2, "recovery")
    # The kernel probe also checks that a sign-in kernel refuses the installer role.
    if FEATURE == PROBE_FEATURE:
        build(SIGNED_DESKTOP_LOADER, RELEASE_FEATURE, "signed-release")
        shutil.copy2(kernel, rpb.OUT / "p3.elf")
        rpb.sign(env, "p3", 2, "installer")
    # The same installer with a kernel that has a sign-in, key and project service.
    build(SIGNED_DESKTOP_LOADER, PROJECTS_FEATURE, "signed-key-gates")
    shutil.copy2(kernel, rpb.OUT / "p2.elf")
    rpb.sign(env, "p2", 2, "installer")
    rpb.pack(env, rpb.OUT / "store.img", (), "A")
    shutil.rmtree(OUT, ignore_errors=True)
    OUT.mkdir(parents=True)
    # Isolate the release check even when the medium signer accepted a bad inbox.
    for case in ("", *SIGNED_CASES):
        prepare_proof(env, "installer", case)
    if account:
        prepare_proof(env, "installer", "account")
    write_medium(OUT / "medium.img", "account" if account else "")
    for name, writes in CUTS.items():
        esp = rpb.OUT / f"esp-{name}"
        shutil.copytree(rpb.OUT / "esp-cut", esp)
        (esp / "CUT").write_bytes(b"%dP" % writes)
        prepare_proof(env, name)
    # A system that starts by itself, but not from a disk that is only the target.
    store = bytearray((rpb.OUT / "store.img").read_bytes())
    rpb.place(store, "A", "i1")
    install_disk.write(OUT / "installed.img", bytes(store), esp_image.installation_image(rpb.OUT / "esp-installer"), SIZE)
    save_json(OUT / "build.json", dict(source_sha256=source_hash(), kernel_feature=FEATURE,
                                          release_feature=RELEASE_FEATURE if account else FEATURE))


def require_build(frozen: str, feature: str, *, account: bool = False) -> None:
    """Different installer kernels can share the same source fingerprint."""
    build = json.loads((OUT / "build.json").read_text(encoding="utf-8"))
    if not isinstance(build, dict):
        raise RuntimeError("expected an installer build metadata object")
    release = RELEASE_FEATURE if account else feature
    if (build.get("source_sha256") != frozen or build.get("kernel_feature") != feature
            or build.get("release_feature") != release):
        raise RuntimeError("run --build for this source and installer profile first")


TABLES = {"first-table": [1], "last-table": [-1], "broken-tables": [1, -1]}


def table_of(medium: Path, sector: int, broken: bool) -> bytes:
    """The first or the last header of the partition table of the medium."""
    with medium.open("rb") as file:
        file.seek(sector * 512 % MEDIUM)
        header = bytearray(file.read(512))
    if header[:8] != b"EFI PART":
        raise ValueError("no partition table there")
    header[16] ^= broken
    return bytes(header)


def medium_device(bus: str, place: str, serial_number: str) -> list[str]:
    if bus == "usb":
        return ["-device", f"qemu-xhci,id=usb,addr={place}",
                "-device", "usb-storage,id=stick,bus=usb.0,drive=medium,removable=on,bootindex=0"]
    if bus == "nvme":
        return ["-device", f"nvme,drive=medium,addr={place},serial={serial_number},bootindex=0"]
    return ["-device", f"virtio-blk-pci,drive=medium,disable-legacy=on,addr={place},serial={serial_number},bootindex=0"]


def loader_ends(command: list, directory: Path, env: dict, report: dict, tpm: Path | None, expected: int,
                after=None) -> bytes:
    """A start that ends in the loader with this exit code; what it wrote to the serial port. `after` gets the
    machine once the loader has its answer."""
    with run_tpm.backend(report, tpm, base_env=env) if tpm else nullcontext():
        deadline = time.monotonic() + 120
        choose = Prepare(directory, deadline)
        with subprocess.Popen(command, cwd=directory, env=env, stdout=subprocess.DEVNULL) as process:
            try:
                while process.poll() is None and not choose.actions and time.monotonic() < deadline:
                    choose(net.serial_head(directory / "serial.txt"), process)
                    time.sleep(0.05)
                if after:
                    after(choose.connect(directory, process, deadline)[0], process, deadline)
                code = process.wait(timeout=max(0, deadline - time.monotonic()))
            finally:
                if process.poll() is None:
                    process.kill()
    if code != expected:
        raise ValueError(f"the loader ended with {code}")
    return (directory / "serial.txt").read_bytes()


def run(name: str, report: dict, env: dict, qemu: str, roms: tuple, timeout: int) -> None:
    from run_window_sign_in import relay  # That module imports one that imports this one.
    identity, options, serial_number, expected = CASES[name]
    directory = OUT / f"{name}-{uuid.uuid4().hex[:8]}"
    directory.mkdir()
    for source, target in zip((firmware()[0], *roms), ("OVMF_CODE.fd", "bios-256k.bin", "VGA.rom")):
        shutil.copyfile(source, directory / target)
    medium = directory / "medium.img"
    if name in (*SIGNED_CASES, "old-release", "older-release", *SERVICES, *HALTS):
        write_medium(medium, name)
    elif name.startswith("cut-"):
        write_medium(medium, name, name)
    else:
        shutil.copyfile(OUT / "medium.img", medium)
    (directory / "OVMF_VARS.fd").write_bytes(posed(firmware()[1].read_bytes(), firmware_records(name)))
    known = records(directory)
    tpm = None if name == "no-tpm" else run_tpm.fresh_state()
    if name in SEEDED:
        tpm_seed.seed(*run_tpm.swtpm(env), tpm, SEEDED[name])
    if name in CHANGES:
        change_byte(medium, CHANGES[name])
    elif name in ("missing-proof", "release-as-proof"):
        proof = bytes(rpb.disk.MANIFEST_LEN) if name == "missing-proof" else (rpb.OUT / "i2.bin").read_bytes()
        with medium.open("r+b") as file:
            file.seek((STORE_START + rpb.disk.SLOT_A_MANIFEST) * rpb.disk.SECTOR)
            file.write(proof)
    target = directory / "target.img"
    if name == "occupied":
        shutil.copyfile(OUT / "installed.img", target)
    elif name == "copy":
        # On a larger disk, so its last sector is empty.
        shutil.copyfile(medium, target)
        with target.open("r+b") as file:
            file.truncate(SIZE)
    else:
        with target.open("xb") as file:
            size = SIZES.get(name, SIZE)
            file.truncate(size)
            for table in TABLES.get(name, ()):
                file.seek(table * 512 % size)
                file.write(table_of(medium, table, name == "broken-tables"))
    before = digest(directory / "medium.img"), digest(target), digest(target, SECTOR)
    command = [qemu, "-L", ".", *net.machine_args("default"), "-nodefaults", "-display", "none", "-monitor", "none",
               "-serial", "file:serial.txt", "-no-reboot", "-nic", "none", "-qmp", "unix:qmp.sock,server=on,wait=off",
               "-device", "VGA,vgamem_mb=4,romfile=VGA.rom,addr=0x2", "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
               "-drive", "if=pflash,unit=0,format=raw,readonly=on,file=OVMF_CODE.fd",
               "-drive", "if=pflash,unit=1,format=raw,file=OVMF_VARS.fd",
               "-object", "rng-random,id=rng0,filename=/dev/urandom",
               "-device", "virtio-rng-pci,rng=rng0,id=rng,addr=0x6,disable-legacy=on,max-bytes=1048576,period=1000",
               ]
    command[command.index("-m") + 1] = SMALL.get(name, MEMORY)
    if name == "device-memory":  # The firmware reserved everything above 256 MiB, and only its DMAR table says so.
        command += reserve_for_device(directory, 256 << 20, 512 << 20)
    source = "format=raw,cache=writeback,file=medium.img" + (",readonly=on" if name == "read-only-medium" else "")
    if name == "medium-read-error":
        # In the release, which the loader reads last.
        source = ("driver=blkdebug,image.driver=raw,image.file.driver=file,image.file.filename=medium.img,"
                  "inject-error.0.event=none,inject-error.0.iotype=read,inject-error.0.errno=5,inject-error.0.sector="
                  f"{install_disk.MIB + install_disk.FIRMWARE + install_disk.INBOX_MANIFEST + 9}")
    place = "0x8" if name == "occupied" else "0x9"
    if name == "usb-storage":
        logs = [directory / f"{disk}.log" for disk in ("medium", "target", "sata")]
        for log in logs:
            log.touch(exist_ok=False)
        command += ["-drive", install_order.drive("medium")]
    else:
        command += ["-drive", f"if=none,id=medium,{source}"]
    command += medium_device("usb" if name.startswith("usb") else name, place, serial_number)
    if name == "empty-bridge":
        command += ["-device", "pcie-root-port,id=bridge,addr=0x5,chassis=1"]
    if name == "usb-storage":
        # Use the built-in AHCI controller of the Q35 machine alongside a 512e NVMe disk.
        sata = directory / "sata.img"
        with sata.open("xb") as file:
            file.truncate(SIZE)
        untouched = digest(sata)
        command += ["-drive", install_order.drive("target"),
                    "-device", "nvme,drive=target,serial=synthetic,addr=0x5,logical_block_size=512,physical_block_size=4096",
                    "-drive", install_order.drive("sata"),
                    "-device", "ide-hd,drive=sata,bus=ide.0"]
    elif identity is not None:
        drive = "if=none,id=target,format=raw,cache=writeback,file=target.img"
        if name == "write-error":
            drive = ("driver=blkdebug,if=none,id=target,werror=report,cache.writeback=on,image.driver=raw,"
                     "image.file.driver=file,image.file.filename=target.img,inject-error.0.event=pwritev,"
                     f"inject-error.0.sector={SECTOR},inject-error.0.errno=5")
        if name == "table-read-error":
            drive = ("driver=blkdebug,if=none,id=target,rerror=report,cache.writeback=on,image.driver=raw,"
                     "image.file.driver=file,image.file.filename=target.img,inject-error.0.event=none,inject-error.0.iotype=read,"
                     f"inject-error.0.sector={SECTORS - 1},inject-error.0.errno=5")
        if name == "long-step":
            drive += ",throttling.iops-write=1"
        command += ["-drive", drive, "-device",
                    f"nvme,drive=target,serial={identity},addr=0x5" if name == "nvme-target" else
                    "virtio-blk-pci,drive=target,addr=0x5,disable-legacy=on,num-queues=1,queue-size=8"
                    + (f",serial={identity}" if identity else "") + options]
    if name == "long-step":
        command += table_machine(directory)
    if tpm:
        command += tpm_args(tpm / ("relay.sock" if name in CHANGED_TPM else "ctrl.sock"), directory)
    if name == "changed":
        # The probe reads its refusals; the kernel must not follow the new size.
        report["fault"] = "block_resize over QMP between the first look and the request for the right"
    report.update(expected=expected, command=qemu_report_command(command), run_directory=build_reference(directory, BUILD))

    if name in ("usb-preview", "usb-cancel", "usb-storage"):
        markers = [READY, CANCELLED] if name == "usb-cancel" else [READY]

        def paused(_case, serial, _evidence):
            return preview_markers(serial) == markers, "installation preview missing"

        with run_tpm.backend(report, tpm, base_env=env):
            result = net.stopped_boot("no-nic", command, directory, env, timeout, paused,
                                      lambda data: b"BOOT:INSTALLER_PREVIEW:UNAVAILABLE" in data
                                      or CONTINUE in data or FAILURE.search(data),
                                      hook=Cancel if name == "usb-cancel" else None)
        output = result["serial"]
        report.update(duration_s=result["duration_s"], raw_qemu_exit=result["returncode"])
        if not result["alive"] or not result["settle_completed"] or result["control_error"]:
            raise ValueError(result["control_error"] or "the preview did not remain stopped")
        if (preview_markers(output) != markers
                or any(step in output for step in (CONTINUE, b"BOOT:INSTALLER:", b"BOOT:EBS_OK", b"BOOT:FAIL:"))):
            raise ValueError("unexpected handover or preparation during inspection")
        if records(directory) != known or probes(tpm, env) or (digest(medium), digest(target)) != before[:2]:
            raise ValueError("inspection changed the firmware, TPM indices or a disk")
        if name == "usb-storage" and (digest(sata) != untouched or any(log.stat().st_size for log in logs)):
            raise ValueError("storage inspection wrote to a disk")
        expected = [b"BOOT:STORAGE:NVMe and SATA"] if name == "usb-storage" else []
        if [line for line in output.splitlines() if line.startswith(b"BOOT:STORAGE:")] != expected:
            raise ValueError("incorrect firmware storage report")
        return
    if name in HALTS:
        serial = loader_ends(command, directory, env, report, tpm, 35)
        said = SAID.get(name, b"Reason: L4 (NO_INSTALLER)")
        if serial.count(b"Baryon OS did not start.") != 1 or said not in serial:
            raise ValueError("the message on the screen is wrong")
        if HALTS[name] not in serial or b"BOOT:EBS_OK" in serial or records(directory) != known:
            raise ValueError("the loader did not stop, or it wrote the firmware")
        if (digest(medium), digest(target)) != before[:2]:
            raise ValueError("a disk was written")
        if probes(tpm, env):
            raise ValueError("the loader wrote the TPM")
        return
    if name.startswith("cut-"):
        # A new start goes on from there.
        serial = loader_ends(command, directory, env, report, tpm, 37)
        floor, pendings, registrations = live(records(directory))
        kept = pendings == [pending()]
        good = records(directory) == known if name == "cut-probe" else not registrations and kept == (name == "cut-1")
        if b"BOOT:CUT" not in serial or len(pendings) != 1 or not good or probes(tpm, env) != ([0, 1, 2, 3, 4] if name == "cut-probe" else []):
            raise ValueError("the cut left something else")
        shutil.copyfile(OUT / "medium.img", medium)
        before = digest(medium), *before[1:]

    first_progress = None

    def check(_case, serial, _evidence):
        nonlocal first_progress
        if name in ("usb", "usb-gone", "nvme", "given"):
            # Host observations at the runner's polling interval, including console I/O.
            if first_progress is None and b"Reading the installation drive: 0 %" in serial:
                first_progress = time.monotonic()
            if first_progress is not None and b"BOOT:MEDIUM:" in serial and "read_observed_s" not in report:
                report["read_observed_s"] = round(time.monotonic() - first_progress, 3)
        found = lines(serial)
        answers = serial.count(b"TEST:INSTALLER_GRANT_ANSWERED")
        good = found == expected and answers >= (expected is ENDED)
        reason = REASONS.get(name)
        # Only a refused trial index or endorsement key names its step and the answer of the TPM.
        if (reason in (9, 10, 11, 12, 13)) != (b"BOOT:INSTALLER_TPM:" in serial):
            return False, "the step of the TPM"
        good = good and (f"NO_TOKEN:{reason}" if reason else "TOKEN") in re.findall(
            r"^BOOT:INSTALLER:(.*?)\r?$", serial.decode("ascii", "replace"), re.M)
        if name in SERVICES:
            good = good and services_refused(serial)
        if name == "long-step":
            good = good and TABLE_USED == [line for line in serial.splitlines() if line.startswith(b"WATCHDOG:")]
        return good, f"lines {found}, {answers} answers"
    older = run_tpm.OlderTpm(CHANGED_TPM[name]) if name in CHANGED_TPM else None
    with (run_tpm.backend(report, tpm, base_env=env) if tpm else nullcontext() as control,
          relay(control, older) if older else nullcontext()):
        result = net.stopped_boot("no-nic", command, directory, env, timeout, check,
                                  (lambda _: False) if name in SERVICES else FAILURE.search,
                                  hook=preparing(HOOKS.get(name)))
    if older and not older.spoiled:
        raise ValueError("nothing was changed on the way to the TPM")
    passed, error = check(name, result["serial"], None)
    report.update(lines=lines(result["serial"]), duration_s=result["duration_s"], raw_qemu_exit=result["returncode"])
    if not passed or result["control_error"]:
        raise ValueError(result["control_error"] or error)
    if name == "usb-gone":
        if result["evidence"]["actions"] != [dict(removed="stick")]:
            raise ValueError("USB removal was not confirmed")
        report["removed"] = True
    if name in ("usb", "usb-gone", "nvme", "given"):
        progress = re.findall(rb"Reading the installation drive: (\d+) %", result["serial"])
        if [int(n) for n in progress] != list(range(0, 101, 10)) or "read_observed_s" not in report:
            raise ValueError("missing installation drive progress")
    if name in SERVICES and result["returncode"] != 35:
        raise ValueError("the forbidden service profile did not exit with the refusal code")
    if name not in SERVICES and not (result["alive"] and result["settle_completed"]):
        raise ValueError("the system stopped after the installer ended")
    if digest(directory / "medium.img") != before[0]:
        raise ValueError("the medium was written")
    if tpm and probes(tpm, env) != ([2] if name == "taken-probe" else []):
        raise ValueError("the loader left an index in the TPM, or it removed one of somebody else")
    after = records(directory)
    if name in REASONS:
        if after != known:
            raise ValueError("a refused start wrote the firmware")
    else:
        floor, pendings, registrations = live(after)
        hashes = [data[8:40] for data in pendings]
        if floor or registrations or len(hashes) != 1 or HASH in hashes or pendings != [
                pending(hashes[0], name in SEEDED)]:
            raise ValueError("the firmware holds something else than one new PENDING")
    if "INSTALLER:DONE" in expected:
        with target.open("rb") as file:
            file.seek(SECTOR * 512)
            sector = file.read(512)
        if sector[:16] != MARK or any(sector[48:]) or hashlib.sha256(sector[16:48]).digest() != hashes[0]:
            raise ValueError("the marked sector with the token is not on the target")
        if digest(target, SECTOR) != before[2]:
            raise ValueError("more than the marked sector was written")
    else:
        if name == "changed":
            with target.open("r+b") as file:
                file.truncate(SIZE)
        if digest(target) != before[1]:
            raise ValueError("a refused disk was written")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--timeout", type=int, default=180)
    parser.add_argument("--build", action="store_true")
    parser.add_argument("--case", action="append", choices=CASES)
    args = parser.parse_args()
    frozen, env = source_hash(), environment()
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if not qemu:
        raise RuntimeError("qemu-system-x86_64 not found")
    if args.build:
        prepare(env, qemu)
        return 0
    require_build(frozen, FEATURE)
    passed = True
    for name in args.case or CASES:
        report = dict(schema_version=1, case=name, source_sha256=frozen, passed=False)
        try:
            run(name, report, env, qemu, (args.bios_rom, args.vga_rom), args.timeout)
            report["passed"] = source_hash() == frozen
        except Exception as error:
            report["error"] = report_error(error)
        save_json(OUT / f"{name}.json", report)
        print(f"installer kernel {name}: passed={report['passed']} {report.get('error', '')}", flush=True)
        passed &= report["passed"]
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
