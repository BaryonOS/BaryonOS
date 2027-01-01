#!/usr/bin/env python3
"""TEST: the one registration of a computer and its TPM at the first start of a new disk (issue #1623).

Each case poses what an installation leaves: the release in slot A, the request with the token in the update
inbox, a signed recovery inbox with empty recovery slots, and PENDING with its hash in the firmware. The loader is the real one; the kernel is the healthy M1 test
kernel; a completed handover reaches it as the explicitly checked release or recovery role.
The medium and the copy itself are not part of this."""
from __future__ import annotations
import argparse
import hashlib
import shutil
import struct
import tempfile
import uuid
from concurrent.futures import ThreadPoolExecutor
from contextlib import nullcontext
from datetime import datetime, timezone
from pathlib import Path

from common import environment, firmware, save_json, source_hash
from evidence_paths import build_reference, report_error
import run_installer_kernel as ik
import run_product_boot as rpb
import run_tpm
from run_window_sign_in import relay
import tpm_seed
import install_order
from volatile_disk import VolatileDisk

OUT = rpb.OUT / "first-start"
TOKEN = hashlib.sha256(b"the token of this disk").digest()
HASH = hashlib.sha256(TOKEN).digest()
OTHER = bytes(range(32))
REQUEST = b"BARYON-INSTALL-1" + TOKEN + bytes(464)
WRITES = 12  # Nine registration writes, recovery image, recovery manifest, then PENDING clear.
NORMAL = ("BOOT:MODE:KNOWN_GOOD", "BOOT:SLOT:A:VERSION:1")
DONE = "BOOT:REGISTRATION:DONE"


def pending(token=HASH, minimum=1, marked=0, attributes=3) -> bytes:
    return ik.record(ik.PENDING, struct.pack("<8s32sQQ", b"BOSPND01", token, minimum, marked), attributes)


def registered(name: bytes, token=HASH, minimum=1) -> bytes:
    return ik.registered(token, minimum, name)


def known(name: bytes, **changes) -> bytes:
    return ik.record(ik.REGISTERED, registered(name, **changes))


def recovery_writes(manifest: bytes, image: bytes, stage: str) -> list[tuple[int, bytes]]:
    """The loader's exact image-before-manifest writes, including sector padding."""
    info = rpb.disk.parse_manifest(manifest, rpb.disk.TARGET_RECOVERY)
    if info is None or info["image_length"] != len(image) or info["image_sha256"] != hashlib.sha256(image).hexdigest():
        raise ValueError("recovery fixture does not match its manifest")
    first, body = rpb.disk.REGIONS["recovery-0"]
    writes = [(body * 512, image.ljust((len(image) + 511) // 512 * 512, b"\0")),
              (first * 512, manifest.ljust(rpb.disk.MANIFEST_SECTORS * 512, b"\0"))]
    return writes[:{"none": 0, "image": 1, "whole": 2}[stage]]


def recovery_transition(before: bytes, after: bytes, manifest: bytes, image: bytes, stage: str) -> dict:
    writes = sorted(recovery_writes(manifest, image, stage))
    if len(before) != len(after):
        raise ValueError("the store size changed")
    old, new, at = hashlib.sha256(), hashlib.sha256(), 0
    for start, data in writes:
        end = start + len(data)
        if start < at or end > len(after) or after[start:end] != data:
            raise ValueError("the recovery copy differs from its signed fixture")
        old.update(before[at:start])
        new.update(after[at:start])
        at = end
    old.update(before[at:])
    new.update(after[at:])
    if old.digest() != new.digest():
        raise ValueError("the disk changed outside the expected recovery writes")
    return dict(recovery_stage=stage, outside_sha256=new.hexdigest())


def retain_read_fault(state, log, directory, before_store, before_variables, source) -> dict:
    """Private TEST evidence survives cleanup of the disposable computer."""
    raw = log.read_bytes()
    after_store = (state / "store.img").read_bytes()
    after_variables = (state / "OVMF_VARS.fd").read_bytes()
    directory = directory / uuid.uuid4().hex
    directory.mkdir(parents=True, exist_ok=False)
    retained = directory / log.name
    retained.write_bytes(raw)
    result = dict(source_sha256=source, source_paths=["tools/run_first_start.py", "tools/install_order.py"],
                  original_log=log.resolve().as_posix(), original_state=state.resolve().as_posix(),
                  raw_write_log=retained.resolve().as_posix(), raw_write_log_sha256=hashlib.sha256(raw).hexdigest())
    for label, store, variables in (("before", before_store, before_variables), ("after", after_store, after_variables)):
        path = directory / f"{label}-OVMF_VARS.fd"
        path.write_bytes(variables)
        records = []
        for status, attributes, payload in rpb.floor_records(variables, ik.PENDING):
            if len(payload) != 56 or payload[:8] != b"BOSPND01":
                raise ValueError("malformed PENDING in read-fault evidence")
            _, token_hash, minimum, marked = struct.unpack("<8s32sQQ", payload)
            records.append(dict(state=status, attributes=attributes, payload_hex=payload.hex(),
                                token_sha256=token_hash.hex(), minimum=minimum, marked=marked))
        result[label] = dict(disk_sha256=hashlib.sha256(store).hexdigest(),
                             ovmf_variables=path.resolve().as_posix(), ovmf_sha256=hashlib.sha256(variables).hexdigest(),
                             pending=records)
    save_json(directory / "evidence.json", result)
    return result


def filled(variables: bytes) -> bytes:
    """The same variable store with less room left than one more record needs."""
    end = 0x48 + struct.unpack_from("<I", variables, 0x48 + 16)[0]
    # The firmware frees the room of deleted records at a start, so they go first.
    start = at = 0x48 + 28
    live = b""
    while variables[at:at + 2] == b"\xaa\x55":
        name, data = struct.unpack_from("<II", variables, at + 36)
        record = variables[at:at + rpb.VAR_HEADER + name + data + 3 & ~3]
        live += record if record[2] == rpb.VAR_ADDED else b""
        at += len(record)
    variables = variables[:start] + live.ljust(end - start, b"\xff") + variables[end:]
    room = end - len(variables[:end].rstrip(b"\xff")) - 64
    for number in range(100):
        name = f"Filler{number:02}\0".encode("utf-16-le")
        size = min(room, 0x8000) - rpb.VAR_HEADER - len(name)
        if size <= 0:
            return variables
        filler = ik.record(name, bytes(size & ~3))
        variables, room = ik.posed(variables, filler), room - len(filler)
    raise ValueError("the variable store is too large")


# Case: (records in the firmware for this EK name, seed of the TPM or None for no TPM, request, reason of the stop).
STOPS = {
    "bad-pending": (lambda ek: pending(attributes=7), "fresh", REQUEST, 1),
    "bad-registered": (lambda ek: ik.record(ik.REGISTERED, registered(ek)[:-1]), "fresh", REQUEST, 1),
    # A registration of the first format, with the name of a P-256 key: never taken for no registration.
    "old-registered": (lambda ek: pending() + ik.record(ik.REGISTERED, struct.pack(
        "<8s32sQ34s6x", b"BOSREG01", HASH, 1, b"\0\x0b" + bytes(32))), "fresh", REQUEST, 1),
    "other-token": (lambda ek: pending(OTHER), "fresh", REQUEST, 2),
    "no-request": (lambda ek: pending(), "fresh", bytes(512), 2),
    "half-done": (lambda ek: pending() + known(ek), "fresh", bytes(512), 2),
    "two-registrations": (lambda ek: pending() + known(ek, token=OTHER), "fresh", REQUEST, 3),
    "other-tpm": (lambda ek: pending() + known(b"\0\x0c" + OTHER + OTHER[:16]), "fresh", REQUEST, 3),
    "newer-pending": (lambda ek: pending(minimum=2), "fresh", REQUEST, 4),
    "raised-floor": (lambda ek: pending() + ik.record(rpb.FLOOR_NAME, struct.pack("<Q", 2)), "fresh", REQUEST, 4),
    "two-releases": (lambda ek: pending(), "fresh", REQUEST, 4),
    "damaged-release": (lambda ek: pending(), "fresh", REQUEST, 4),
    "no-mark": (lambda ek: pending(), "update-provisioned", REQUEST, 5),
    "more-records": (lambda ek: pending(marked=1), "lrec-written", REQUEST, 5),
    "no-tpm": (lambda ek: pending(), None, REQUEST, 6),
    # Someone on the wires of the TPM hides P-384, so that the loader takes the weaker key.
    "hidden-p384": (lambda ek: pending(), "fresh", REQUEST, 6),
    "bad-floor": (lambda ek: pending() + ik.record(rpb.FLOOR_NAME, struct.pack("<Q", 1), 7), "fresh", REQUEST, 1),
    "taken-index": (lambda ek: pending(marked=1), "trial-taken", REQUEST, 5),
}
# After a whole registration: what changes, and what the next start then says.
LATER = {
    "again": ((*NORMAL,), 33),
    # The recovery image is lost later: the copy in the inbox that the installation left comes back.
    "recovery-lost": (("BOOT:RECOVERY:0:RESTORED", *NORMAL), 33),
    "tpm-cleared": (("BOOT:TPM:ANCHOR_LOST", "BOOT:FAIL:TPM_ANCHOR", "BOOT:MODE:RECOVERY:SLOT:0:VERSION:2"), 33),
    "tpm-replaced": (("BOOT:FAIL:TPM_IDENTITY", "BOOT:MODE:RECOVERY:SLOT:0:VERSION:2"), 33),
    # The TPM got P-384 with a new firmware: the key of the registration stays.
    "older-key": (NORMAL, 33),
    # Another system took the RSA key out of the TPM.
    "older-key-gone": (NORMAL, 33),
    # The same for a registration from when the TPM had P-384 without SHA-384.
    "sha256-key": (NORMAL, 33),
    "tpm-off": (("BOOT:TPM:ABSENT:ENROLLED", *NORMAL), 33),
    "registered-lost": (("BOOT:FAIL:TPM_UNENROLLED", "BOOT:MODE:RECOVERY:SLOT:0:VERSION:2"), 33),
}
RECOVERY = {"recovery-old": (1, 1), "recovery-floor-2": (2, 2),
            "recovery-floor-3": (3, 3), "recovery-below-3": (3, 2)}
CONFIRM = ("recovery-cut-before-confirm", "recovery-cut-in-confirm", "recovery-cut-after-confirm")
CASES = [*RECOVERY, "new", "no-sha384", "marked", "taken-probe", *(f"cut-{n}" for n in range(1, WRITES + 1)), "lost",
         "recovery-read-manifest", "recovery-read-image", *CONFIRM, "full-store", "no-pending", "enroll-file", *STOPS, *LATER]


class Computer:
    """One disk, one firmware and one TPM, over several starts."""
    between = None  # Someone on the wires of the TPM.

    def __init__(self, name: str, env: dict, qemu: str, template: bytes, report: dict):
        self.name, self.env, self.qemu, self.report = name, env, qemu, report
        self.state = OUT / "state" / name
        self.state.mkdir(parents=True)
        self.tpm = run_tpm.fresh_state()
        self.ek = tpm_seed.ek_name(*run_tpm.swtpm(), self.tpm)
        rpb.pack(env, self.state / "store.img", ("a", "b") if name == "two-releases" else ("a",), "A")
        self.minimum, version = RECOVERY.get(name, (1, 2))
        self.normal = ("BOOT:MODE:KNOWN_GOOD", f"BOOT:SLOT:A:VERSION:{self.minimum}")
        self.manifest = (rpb.OUT / f"r{version}.bin").read_bytes()
        self.image = (rpb.OUT / f"r{version}.elf").read_bytes()
        store = bytearray((self.state / "store.img").read_bytes())
        rpb.place(store, "recovery-inbox", f"r{version}")
        if self.minimum > 1:
            rpb.place(store, "A", "first-release-2" if self.minimum == 2 else "m3")
        (self.state / "store.img").write_bytes(store)
        self.variables = self.state / "OVMF_VARS.fd"
        self.template = template
        self.enrollment = None
        report["starts"] = []

    def pose(self, records: bytes, request: bytes) -> None:
        self.variables.write_bytes(ik.posed(self.template, records))
        store = bytearray((self.state / "store.img").read_bytes())
        at = rpb.disk.REGIONS["inbox"][0] * 512
        store[at:at + 512] = request
        if self.name == "damaged-release":
            store[(rpb.disk.REGIONS["A"][1] + 9) * 512] ^= 1
        (self.state / "store.img").write_bytes(store)

    def firmware(self) -> list:
        return ik.live(ik.records(self.state))

    def facts(self) -> dict | None:
        return self.tpm and tpm_seed.snapshot(*run_tpm.swtpm(), self.tpm)

    def start(self, code: int, *said: str, loader: str = "strict", cut: str | None = None,
              recovery: str = "none", read_fault: int | None = None, disk: VolatileDisk | None = None) -> str:
        before = (self.state / "store.img").read_bytes()
        found = {}
        options = {}
        if read_fault is not None:
            before_variables = (self.state / "OVMF_VARS.fd").read_bytes()
            log = self.state / f"read-fault-{len(self.report['starts'])}.log"
            log.touch(exist_ok=False)
            options["store"] = (
                "if=none,id=store,cache=writeback,rerror=report,driver=blkdebug,"
                "inject-error.0.event=none,inject-error.0.iotype=read,inject-error.0.errno=5,"
                f"inject-error.0.sector={read_fault},inject-error.0.once=on,"
                f"image.driver=blklogwrites,image.file.driver=file,image.file.filename={self.state.resolve()}/store.img,"
                f"image.log.driver=file,image.log.filename={log.resolve()}")
        if disk is not None:
            options["store"] = disk.drive()
        with run_tpm.backend(found, self.tpm) if self.tpm else nullcontext() as control, \
                relay(control, self.between) if self.between else nullcontext(), disk or nullcontext():
            if self.between:
                control = control.with_name("relay.sock")
            found.update(rpb.boot(self.name, loader, self.state, self.qemu, self.env, control, rng=True, cut=cut,
                                  enrollment=self.enrollment, **options))
        if read_fault is not None:
            found["read_fault_evidence"] = retain_read_fault(
                self.state, log, OUT / "read-fault-evidence" / self.name / log.stem,
                before, before_variables, self.report["source_sha256"])
            with log.open("rb") as file:
                writes = list(install_order.entries(file)) if log.stat().st_size else []
            found.update(read_fault_sector=read_fault, store_write_requests=sum(bool(length) or bool(flags & install_order.DISCARD)
                         for _, length, flags, _ in writes))
        if disk is not None:
            found.update(store_flushes=disk.flushes, store_writes=disk.writes)
        text = found.pop("stdout")
        markers = [line for line in text.splitlines() if line.startswith("BOOT:")]
        self.report["starts"].append(dict(found, markers=markers))
        if found.get("store_write_requests"):
            raise ValueError("a recovery read failure caused a disk write or discard")
        if found["timed_out"] or found["raw_qemu_exit"] != code or any(line not in markers for line in said):
            raise ValueError(f"exit {found['raw_qemu_exit']}, expected {code} with {said}: {markers}")
        # A person sees what to do; the console of the firmware is also on the serial port.
        reasons = [marker.split(":")[3] for marker in markers if marker.startswith("BOOT:REGISTRATION:STOPPED:")]
        if ("what you can do." in text) != bool(reasons):
            raise ValueError("the message about the registration is wrong")
        rpb.screen([f"BOOT:FAIL:REGISTRATION_{reasons[0]}"] if reasons else markers, code == 33, text)
        # Recovery is a separate verified role after an authentication refusal.
        recovery_boot = "BOOT:MODE:RECOVERY:SLOT:0:VERSION:2" in said
        modes = [line for line in markers if line.startswith("BOOT:MODE:")]
        if ("M1:PASS" in text) != (code == 33):
            raise ValueError(f"something else started: {markers}")
        if recovery_boot:
            if modes != ["BOOT:MODE:RECOVERY:SLOT:0:VERSION:2"] or "BOOT:SIGNED:OK" not in markers or any(
                    line.startswith(("BOOT:SLOT:A:VERSION:", "BOOT:SLOT:B:VERSION:")) for line in markers):
                raise ValueError("recovery did not make its exclusive verified handover")
            # This marker follows the loader's successful P_RECOVERY extend/readback.
            self.report["starts"][-1]["phase_evidence"] = "loader-verified RECOVERY; no independent PCR capture"
        elif any("BOOT:MODE:RECOVERY" in line for line in markers):
            raise ValueError("unexpected recovery handover")
        self.report["starts"][-1].update(recovery_transition(
            rpb.with_copies(before, markers), (self.state / "store.img").read_bytes(), self.manifest, self.image,
            recovery))
        return text

    def unchanged(self, code: int, *said: str, recovery: str = "none") -> str:
        """A start that writes neither system variables nor persistent TPM indices."""
        before = ik.records(self.state), self.facts()
        text = self.start(code, *said, recovery=recovery)
        if (ik.records(self.state), self.facts()) != before:
            raise ValueError("the firmware or the TPM was written")
        return text

    def complete(self, *, waiting: bool = False) -> None:
        """Exactly one finished registration of this TPM."""
        expected_pending = [struct.pack("<8s32sQQ", b"BOSPND01", HASH, self.minimum, 0)] if waiting else []
        if self.firmware() != [[struct.pack("<Q", self.minimum)], expected_pending,
                               [registered(self.ek, minimum=self.minimum)]]:
            raise ValueError(f"the firmware holds {self.firmware()}")
        with tpm_seed.server(*run_tpm.swtpm(), self.tpm) as tpm:
            values = [tpm.value(index) for index in (tpm_seed.TRIAL, tpm_seed.FLOOR)]
            confirm, counter = tpm.public(tpm_seed.CONFIRM), tpm.public(tpm_seed.GEN)
            generation = tpm.value(tpm_seed.GEN, 8)
        if values != [b"BOSTRL01" + bytes(56), b"BOSFLR01" + struct.pack("<QQQ", 0, self.minimum, 0) + bytes(32)]:
            raise ValueError("TRIAL or FLOOR has another record")
        if confirm[0] & tpm_seed.WRITTEN or not counter[0] & tpm_seed.WRITTEN:
            raise ValueError("CONFIRM is written, or GEN is not")
        # Of a new software TPM; a TPM with older counters starts higher.
        if generation != struct.pack(">Q", 1):
            raise ValueError(f"GEN is {generation.hex()}, not one increment")


def confirm(name: str, computer: Computer, disk: VolatileDisk) -> None:
    """The recovery copy is only in the write cache of the disk when the computer starts again (issue #2263)."""
    refused = ("BOOT:REGISTRATION:RECOVERY:REJECTED", "BOOT:REGISTRATION:STOPPED:7")
    disk.refuse_after = rpb.disk.REGIONS["recovery-0"][0] * 512
    computer.start(35, *refused, recovery="whole", disk=disk)
    disk.refuse_after = None
    waiting = computer.firmware()[1]
    # The copy reads well, but the disk does not confirm that it is on the medium.
    computer.start(35, *refused, disk=disk)
    if disk.writes or not disk.flushes or computer.firmware()[1] != waiting:
        raise ValueError("the disk was written or not asked to confirm, or PENDING changed")
    computer.complete(waiting=True)
    disk.refuse = False
    if name != "recovery-cut-after-confirm":
        disk.power_cut(keep=512 if name == "recovery-cut-in-confirm" else 0)
    text = computer.start(33, DONE, *computer.normal, recovery="whole", disk=disk)
    if ("BOOT:RECOVERY:0:INSTALLED" in text) != (name != "recovery-cut-after-confirm"):
        raise ValueError("the recovery copy was not installed exactly when it was gone")
    computer.complete()
    # From now on a power failure costs nothing.
    disk.power_cut()
    recovery_transition(disk.medium, computer.state.joinpath("store.img").read_bytes(), computer.manifest,
                        computer.image, "whole")
    computer.start(33, *computer.normal, recovery="whole", disk=disk)


def run(name: str, computer: Computer) -> None:
    if name in STOPS:
        records, seed, request, reason = STOPS[name]
        if seed is None:
            computer.tpm = None
        else:
            tpm_seed.seed(*run_tpm.swtpm(), computer.tpm, seed)
        computer.pose(records(computer.ek), request)
        said = [f"BOOT:REGISTRATION:STOPPED:{reason}", "BOOT:FAIL:REGISTRATION"]
        if name == "hidden-p384":
            computer.between = run_tpm.OlderTpm("hidden")
            said.append("BOOT:REGISTRATION:TPM:PROOF:HIDDEN:0000000000000000")
        computer.unchanged(35, *said)
        return
    if name in ("no-pending", "enroll-file"):
        # A copy of a new disk, or missing state: it never registers. Nor with a valid ENROLL for this very TPM.
        computer.pose(b"", REQUEST)
        if name == "enroll-file":
            tpm_seed.seed(*run_tpm.swtpm(), computer.tpm, "update-provisioned")
            computer.enrollment = rpb.enroll(computer.env, computer.state, "own", computer.tpm)
        if "BOOT:REGISTRATION" in computer.unchanged(35, "BOOT:FAIL:TPM_UNENROLLED", "BOOT:RECOVERY:REQUIRED"):
            raise ValueError("a request without PENDING counted")
        return
    if name == "full-store":
        # Without room for its own variables at a first start, the firmware shows no text at all.
        computer.pose(b"", REQUEST)
        computer.start(35, "BOOT:FAIL:TPM_UNENROLLED")
        computer.variables.write_bytes(filled(ik.posed(computer.variables.read_bytes(), pending())))
        before = computer.facts()
        computer.start(35, "BOOT:REGISTRATION:STOPPED:7")
        if computer.facts() != before or computer.firmware()[2]:
            raise ValueError("something was written after the store was full")
        return
    if name == "marked":
        # A newer medium after a registration that was cut: the TPM still has all of it.
        tpm_seed.seed(*run_tpm.swtpm(), computer.tpm, "update-provisioned")
    if name == "taken-probe":
        # Only a medium uses that number for a moment: the first start goes on and leaves the index there.
        tpm_seed.seed(*run_tpm.swtpm(), computer.tpm, "probe-taken")
    if name == "no-sha384":
        # The loader takes the P-384 key with SHA-256.
        computer.ek = tpm_seed.sha256_curve(*run_tpm.swtpm(), computer.tpm)
        computer.between = run_tpm.OlderTpm("sha384")
    computer.pose(pending(minimum=computer.minimum, marked=int(name == "marked")), REQUEST)
    if name in ("recovery-read-manifest", "recovery-read-image"):
        computer.start(37, "BOOT:CUT", loader="cut", cut=";P", recovery="whole")
        computer.complete(waiting=True)
        waiting = computer.firmware()[1]
        sector = rpb.disk.REGIONS["recovery-0"][name == "recovery-read-image"]
        computer.start(35, "BOOT:REGISTRATION:RECOVERY:REJECTED", "BOOT:REGISTRATION:STOPPED:7", read_fault=sector)
        if computer.firmware()[1] != waiting:
            raise ValueError("PENDING changed after a temporary recovery read failure")
        computer.complete(waiting=True)
        text = computer.start(33, DONE, *computer.normal, recovery="whole")
        if "BOOT:RECOVERY:0:INSTALLED" in text:
            raise ValueError("a verified recovery slot was installed again after a read failure")
        computer.complete()
        return
    if name in CONFIRM:
        # The socket needs a short path.
        with tempfile.TemporaryDirectory() as folder:
            confirm(name, computer, VolatileDisk(computer.state / "store.img", Path(folder) / "disk"))
        return
    if name in ("recovery-old", "recovery-below-3"):
        computer.start(35, "BOOT:REGISTRATION:RECOVERY:REJECTED", "BOOT:REGISTRATION:STOPPED:7")
        computer.complete(waiting=True)
        before = computer.firmware(), computer.facts()
        computer.start(35, "BOOT:REGISTRATION:RECOVERY:REJECTED", "BOOT:REGISTRATION:STOPPED:7")
        if (computer.firmware(), computer.facts()) != before:
            raise ValueError("a rejected recovery retry changed the registration")
        return
    if name == "lost":
        # The TPM does not keep the seventh write.
        computer.start(35, "BOOT:REGISTRATION:STOPPED:7", loader="cut", cut="6L")
        if not computer.firmware()[1]:
            raise ValueError("PENDING went away before the registration was whole")
        computer.start(33, DONE, *computer.normal, recovery="whole")
        computer.complete()
        return
    if name.startswith("cut-"):
        cut = int(name[4:])
        stage = "none" if cut < 10 else "image" if cut == 10 else "whole"
        computer.start(37, "BOOT:CUT", loader="cut", cut=f"{chr(48 + cut)}P", recovery=stage)
        waiting = computer.firmware()[1]
        if bool(waiting) != (cut < WRITES):
            raise ValueError("PENDING did not wait for the last write")
        text = computer.start(33, *([DONE] if waiting else []), *computer.normal, recovery="whole")
        if cut >= 11 and "BOOT:RECOVERY:0:INSTALLED" in text:
            raise ValueError("a verified recovery slot was installed again")
        computer.complete()
        return
    computer.start(33, DONE, *computer.normal, recovery="whole")
    computer.complete()
    if name == "taken-probe":
        with tpm_seed.server(*run_tpm.swtpm(), computer.tpm) as tpm:
            if not isinstance(tpm.public(tpm_seed.PROBE + 2), tuple):
                raise ValueError("the index of somebody else is gone")
    if name in LATER:
        # The request is still on the disk and must count for nothing.
        if name == "tpm-cleared":
            tpm_seed.seed(*run_tpm.swtpm(), computer.tpm, "clear")
        elif name == "tpm-replaced":
            computer.tpm = run_tpm.fresh_state()
        elif name == "tpm-off":
            computer.tpm = None
        elif name == "registered-lost":
            computer.pose(ik.record(rpb.FLOOR_NAME, struct.pack("<Q", 1)), REQUEST)
        elif name == "recovery-lost":
            store = bytearray((computer.state / "store.img").read_bytes())
            first, body = (sector * 512 for sector in rpb.disk.REGIONS["recovery-0"])
            store[first:body + len(computer.image)] = bytes(body + len(computer.image) - first)
            (computer.state / "store.img").write_bytes(store)
        elif name == "sha256-key":
            ek = tpm_seed.sha256_curve(*run_tpm.swtpm(), computer.tpm)
            computer.pose(ik.record(rpb.FLOOR_NAME, struct.pack("<Q", 1)) + known(ek), REQUEST)
        elif name.startswith("older-key"):
            ek, _ = tpm_seed.rsa_ek(*run_tpm.swtpm(), computer.tpm)
            computer.pose(ik.record(rpb.FLOOR_NAME, struct.pack("<Q", 1)) + known(ek), REQUEST)
            computer.start(33, *NORMAL)
            if not tpm_seed.rsa_ek(*run_tpm.swtpm(), computer.tpm, remove=name.endswith("gone"))[1]:
                raise ValueError("the TPM does not keep its RSA key")
        said, code = LATER[name]
        text = computer.unchanged(code, *said, recovery="whole" if name == "recovery-lost" else "none")
        if "BOOT:REGISTRATION" in text:
            raise ValueError("a finished registration was started again")
        if ("Preparing the security chip." in text) != (name == "older-key-gone"):
            raise ValueError("the screen asks for patience at the wrong time, or not at all")
        if name == "older-key-gone" and not tpm_seed.rsa_ek(*run_tpm.swtpm(), computer.tpm)[1]:
            raise ValueError("the RSA key did not come back")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--build", action="store_true", help="only build the loaders and kernels")
    parser.add_argument("--case", action="append", choices=CASES)
    args = parser.parse_args()
    frozen, env = source_hash(), environment()
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if not qemu:
        raise RuntimeError("qemu-system-x86_64 not found")
    if args.build:
        rpb.prepare(env)
        # The existing v2 release is the deliberately broken kernel; registration needs a healthy one.
        shutil.copy2(rpb.OUT / "k1.elf", rpb.OUT / "first-release-2.elf")
        rpb.sign(env, "first-release-2", 2)
        OUT.mkdir()
        save_json(OUT / "build.json", dict(source_sha256=source_hash()))
        return 0
    if frozen not in (OUT / "build.json").read_text(encoding="utf-8"):
        raise RuntimeError("run --build on this source first")
    cases = args.case or CASES
    if len(set(cases)) != len(cases):
        parser.error("each case needs a distinct state and report path")
    shutil.rmtree(OUT / "state", ignore_errors=True)

    def check(name: str) -> dict:
        report = dict(schema_version=1, case=name, source_sha256=frozen, passed=False,
                      started_utc=datetime.now(timezone.utc).isoformat())
        try:
            run(name, Computer(name, env, qemu, firmware()[1].read_bytes(), report))
            report["passed"] = source_hash() == frozen
        except Exception as error:
            report["error"] = report_error(error)
        save_json(OUT / f"{name}.json", report)
        return report

    # As in run_product_boot, only independent computers overlap. Each keeps its
    # own disk, firmware variables and TPM across its ordered sequence of boots.
    passed = True
    with ThreadPoolExecutor(max_workers=4) as pool:
        for report in pool.map(check, cases):
            name = report["case"]
            passed &= report["passed"]
            print(f"first start {name}: passed={report['passed']} {report.get('error', '')}", flush=True)
            if "error" in report:
                print(f"  {build_reference(OUT / f'{name}.json', rpb.ROOT)}")
    return 0 if passed else 1


if __name__ == "__main__":
    raise SystemExit(main())
