#!/usr/bin/env python3
"""TEST: the one registration of a computer and its TPM at the first start of a new disk (issue #1623).

Each case poses what an installation leaves: the release in slot A, the request with the token in the update
inbox, and PENDING with its hash in the firmware. The loader is the real one; the kernel is the healthy M1 test
kernel, so a start that reaches it was a normal start. The medium and the copy itself are not part of this."""
from __future__ import annotations
import argparse
import hashlib
import shutil
import struct
from contextlib import nullcontext
from datetime import datetime, timezone

from common import environment, firmware, save_json, source_hash
from evidence_paths import build_reference, report_error
import run_installer_kernel as ik
import run_product_boot as rpb
import run_tpm
import tpm_seed

OUT = rpb.OUT / "first-start"
TOKEN = hashlib.sha256(b"the token of this disk").digest()
HASH = hashlib.sha256(TOKEN).digest()
OTHER = bytes(range(32))
REQUEST = b"BARYON-INSTALL-1" + TOKEN + bytes(464)
WRITES = 10  # REGISTERED, the firmware floor, four indices, TRIAL, FLOOR, GEN, and the end of PENDING.
NORMAL = ("BOOT:MODE:KNOWN_GOOD", "BOOT:SLOT:A:VERSION:1")
DONE = "BOOT:REGISTRATION:DONE"
# The firmware gave up on one command to the emulated TPM (EFI_DEVICE_ERROR), after the loader had spoken.
# Measured by the review of #1792: 1 of 25 first starts, after 142 s without output; three new starts on it passed.
TPM_STOP = "BOOT:REGISTRATION:TPM:INDICES:SUBMIT:8000000000000007"


def pending(token=HASH, minimum=1, marked=0, attributes=3) -> bytes:
    return ik.record(ik.PENDING, struct.pack("<8s32sQQ", b"BOSPND01", token, minimum, marked), attributes)


def registered(name: bytes, token=HASH) -> bytes:
    return ik.registered(token, 1, name)


def known(name: bytes, **changes) -> bytes:
    return ik.record(ik.REGISTERED, registered(name, **changes))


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
    "other-token": (lambda ek: pending(OTHER), "fresh", REQUEST, 2),
    "no-request": (lambda ek: pending(), "fresh", bytes(512), 2),
    "half-done": (lambda ek: pending() + known(ek), "fresh", bytes(512), 2),
    "two-registrations": (lambda ek: pending() + known(ek, token=OTHER), "fresh", REQUEST, 3),
    "other-tpm": (lambda ek: pending() + known(b"\0\x0b" + OTHER), "fresh", REQUEST, 3),
    "newer-pending": (lambda ek: pending(minimum=2), "fresh", REQUEST, 4),
    "raised-floor": (lambda ek: pending() + ik.record(rpb.FLOOR_NAME, struct.pack("<Q", 2)), "fresh", REQUEST, 4),
    "two-releases": (lambda ek: pending(), "fresh", REQUEST, 4),
    "damaged-release": (lambda ek: pending(), "fresh", REQUEST, 4),
    "no-mark": (lambda ek: pending(), "update-provisioned", REQUEST, 5),
    "more-records": (lambda ek: pending(marked=1), "lrec-written", REQUEST, 5),
    "no-tpm": (lambda ek: pending(), None, REQUEST, 6),
}
# After a whole registration: what changes, and what the next start then says.
LATER = {
    "again": ((*NORMAL,), 33),
    "tpm-cleared": (("BOOT:TPM:ANCHOR_LOST", "BOOT:FAIL:TPM_ANCHOR", "BOOT:RECOVERY:REQUIRED"), 35),
    "tpm-replaced": (("BOOT:FAIL:TPM_IDENTITY", "BOOT:RECOVERY:REQUIRED"), 35),
    "tpm-off": (("BOOT:TPM:ABSENT:ENROLLED", *NORMAL), 33),
}
CASES = ["new", "marked", *(f"cut-{n}" for n in range(1, WRITES + 1)), "lost",
         "full-store", "no-pending", "enroll-file", *STOPS, *LATER]


class Computer:
    """One disk, one firmware and one TPM, over several starts."""

    def __init__(self, name: str, env: dict, qemu: str, template: bytes, report: dict):
        self.name, self.env, self.qemu, self.report = name, env, qemu, report
        self.state = OUT / "state" / name
        self.state.mkdir(parents=True)
        self.tpm = run_tpm.fresh_state()
        self.ek = tpm_seed.ek_name(*run_tpm.swtpm(), self.tpm)
        rpb.pack(env, self.state / "store.img", ("a", "b") if name == "two-releases" else ("a",), "A")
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

    def boot(self, loader: str, cut: str | None) -> dict:
        """One start, again when nothing at all came out: see `ik.boot`. At most twice per case."""
        while True:
            found = {}
            with run_tpm.backend(found, self.tpm) if self.tpm else nullcontext() as control:
                found.update(rpb.boot(self.name, loader, self.state, self.qemu, self.env, control, rng=True, cut=cut,
                                      enrollment=self.enrollment, silent=ik.SILENT_S))
            if found["stdout"] or self.report.get("silent_starts", 0) == 2:
                return found
            self.report["silent_starts"] = self.report.get("silent_starts", 0) + 1

    def start(self, code: int, *said: str, loader: str = "strict", cut: str | None = None) -> str:
        before = (self.state / "store.img").read_bytes()
        while True:
            found = self.boot(loader, cut)
            text = found.pop("stdout")
            markers = [line for line in text.splitlines() if line.startswith("BOOT:")]
            self.report["starts"].append(dict(found, markers=markers))
            # Once per case, and only with the disk unchanged, a new start on the same state must do what this one did not.
            if (TPM_STOP not in markers or found["timed_out"] or found["raw_qemu_exit"] != 35 or "tpm_stops" in self.report
                    or (self.state / "store.img").read_bytes() != before):
                break
            self.report["tpm_stops"] = [dict(code=TPM_STOP, duration_s=found["duration_s"])]
        if found["timed_out"] or found["raw_qemu_exit"] != code or any(line not in markers for line in said):
            raise ValueError(f"exit {found['raw_qemu_exit']}, expected {code} with {said}: {markers}")
        # A person sees what to do; the console of the firmware is also on the serial port.
        for line in ("Start the computer from the installation medium.", "Reason: "):
            if (line in text) != any(marker.startswith("BOOT:REGISTRATION:STOPPED") for marker in markers):
                raise ValueError(f"the message on the screen is wrong: {line}")
        # No kernel but the healthy one, and never as recovery.
        if ("M1:PASS" in text) != (code == 33) or "BOOT:MODE:RECOVERY" in text:
            raise ValueError(f"something else started: {markers}")
        if (self.state / "store.img").read_bytes() != before:
            raise ValueError("the disk was written")
        return text

    def unchanged(self, code: int, *said: str) -> str:
        """A start that writes neither the variables of this system nor the TPM."""
        before = ik.records(self.state), self.facts()
        text = self.start(code, *said)
        if (ik.records(self.state), self.facts()) != before:
            raise ValueError("the firmware or the TPM was written")
        return text

    def complete(self) -> None:
        """Exactly one finished registration of this TPM."""
        if self.firmware() != [[struct.pack("<Q", 1)], [], [registered(self.ek)]]:
            raise ValueError(f"the firmware holds {self.firmware()}")
        with tpm_seed.server(*run_tpm.swtpm(), self.tpm) as tpm:
            values = [tpm.value(index) for index in (tpm_seed.TRIAL, tpm_seed.FLOOR)]
            confirm, counter = tpm.public(tpm_seed.CONFIRM), tpm.public(tpm_seed.GEN)
        if values != [b"BOSTRL01" + bytes(56), b"BOSFLR01" + struct.pack("<QQQ", 0, 1, 0) + bytes(32)]:
            raise ValueError("TRIAL or FLOOR has another record")
        if confirm[0] & tpm_seed.WRITTEN or not counter[0] & tpm_seed.WRITTEN:
            raise ValueError("CONFIRM is written, or GEN is not")


def run(name: str, computer: Computer) -> None:
    if name in STOPS:
        records, seed, request, reason = STOPS[name]
        if seed is None:
            computer.tpm = None
        else:
            tpm_seed.seed(*run_tpm.swtpm(), computer.tpm, seed)
        computer.pose(records(computer.ek), request)
        computer.unchanged(35, f"BOOT:REGISTRATION:STOPPED:{reason}", "BOOT:FAIL:REGISTRATION")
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
    computer.pose(pending(marked=int(name == "marked")), REQUEST)
    if name == "lost":
        # The TPM does not keep the seventh write.
        computer.start(35, "BOOT:REGISTRATION:STOPPED:7", loader="cut", cut="6L")
        if not computer.firmware()[1]:
            raise ValueError("PENDING went away before the registration was whole")
        computer.start(33, DONE, *NORMAL)
        computer.complete()
        return
    if name.startswith("cut-"):
        cut = int(name[4:])
        computer.start(37, "BOOT:CUT", loader="cut", cut=f"{chr(48 + cut)}P")
        waiting = computer.firmware()[1]
        if bool(waiting) != (cut < WRITES):
            raise ValueError("PENDING did not wait for the last write")
        computer.start(33, *([DONE] if waiting else []), *NORMAL)
        computer.complete()
        return
    computer.start(33, DONE, *NORMAL)
    computer.complete()
    if name in LATER:
        # The request is still on the disk and must count for nothing.
        if name == "tpm-cleared":
            tpm_seed.seed(*run_tpm.swtpm(), computer.tpm, "clear")
        elif name == "tpm-replaced":
            computer.tpm = run_tpm.fresh_state()
        elif name == "tpm-off":
            computer.tpm = None
        said, code = LATER[name]
        if "BOOT:REGISTRATION" in computer.unchanged(code, *said):
            raise ValueError("a finished registration was started again")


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
        OUT.mkdir()
        save_json(OUT / "build.json", dict(source_sha256=source_hash()))
        return 0
    if frozen not in (OUT / "build.json").read_text(encoding="utf-8"):
        raise RuntimeError("run --build on this source first")
    shutil.rmtree(OUT / "state", ignore_errors=True)
    passed = True
    for name in args.case or CASES:
        report = dict(schema_version=1, case=name, source_sha256=frozen, passed=False,
                      started_utc=datetime.now(timezone.utc).isoformat())
        try:
            run(name, Computer(name, env, qemu, firmware()[1].read_bytes(), report))
            report["passed"] = source_hash() == frozen
        except Exception as error:
            report["error"] = report_error(error)
        passed &= report["passed"]
        save_json(OUT / f"{name}.json", report)
        print(f"first start {name}: passed={report['passed']} silent={report.get('silent_starts', 0)} "
              f"tpm_stops={len(report.get('tpm_stops', ()))} {report.get('error', '')}", flush=True)
        print(f"  {build_reference(OUT / f'{name}.json', rpb.ROOT)}") if "error" in report else None
    return 0 if passed else 1


if __name__ == "__main__":
    raise SystemExit(main())
