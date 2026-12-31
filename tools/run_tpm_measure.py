#!/usr/bin/env python3
"""QEMU runner of the measurement of one TPM (kernel feature native-tpm-measure).

The kernel measures what an account asks of the TPM of one computer, in two starts, and removes all that it made.
The trials show what that leaves and refuses:
- after both starts the TPM holds the same indices, kept keys, passwords and limits as before;
- after a power cut directly behind each write to the memory of the TPM, the next start removes the rest;
- a command that is cancelled ends in time, and a TPM that hangs on it counts no attempt;
- a TPM that answers "send again" to one command in three is asked again;
- a TPM with another key, a password, other limits or somebody else's index is left before the first write;
- the computer has a disk, and no start changes it.

A software TPM on an emulated computer: the times that it shows say nothing about a real one.
"""
from __future__ import annotations

import argparse
import contextlib
import json
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import time
import uuid
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import run_tpm
import tpm_seed
from common import BUILD, ROOT, environment, firmware, save_json, sha256, source_hash, tpm_args
from evidence_paths import qemu_report_command
from inventory_screen import screen_text
from release_image_gate import check_esp
from run_graphics import open_paused_qmp
from run_virtio_snd import fixture_machine, stage_firmware
from run_window_sign_in import relay

FEATURE = "native-tpm-measure"
TITLE = "BARYON OS MEASUREMENT OF THE SECURITY CHIP"
FIRST, SECOND, REMOVED = "MEASURE:FIRST_DONE", "MEASURE:COMPLETE", "MEASURE:REMOVED"
INDEX, NOTE, OWN_KEY = 0x0100B3F0, 0x0100B3F8, 0x8101B320
# TPM2_EvictControl, NV_UndefineSpace, NV_DefineSpace and NV_Write.
WRITES = {0x120, 0x122, 0x12A, 0x137}
CREATE_PRIMARY = 0x131


def squatted(tpm):
    """Somebody else's index at the place of the note."""
    tpm.define(tpm_seed.RH_OWNER, NOTE, tpm_seed.AUTHWRITE | tpm_seed.AUTHREAD | tpm_seed.NO_DA, size=8)


def one_left(tpm):
    """The next wrong attempt locks the TPM."""
    tpm_seed.few_attempts(tpm)
    tpm_seed.da_counted(tpm)


# What is done to the TPM before the start, and the last line. The first six stop before a key is made.
REFUSED = {
    "owner-password": (tpm_seed.foreign_owner, "MEASURE:STOPPED:STEP=1:PASSWORD_OR_LOCKED"),
    "endorsement-password": (tpm_seed.foreign_endorsement, "MEASURE:STOPPED:STEP=1:PASSWORD_OR_LOCKED"),
    "locked-out": (tpm_seed.locked_out, "MEASURE:STOPPED:STEP=1:PASSWORD_OR_LOCKED"),
    "limits": (lambda tpm: tpm_seed.set_test_policy(tpm, tpm_seed.LIMITS["limits-wide"]),
               "MEASURE:STOPPED:STEP=1:LIMITS"),
    "one-left": (one_left, "MEASURE:STOPPED:STEP=1:ONE_ATTEMPT_LEFT"),
    "foreign-index": (squatted, "MEASURE:STOPPED:STEP=1:FOREIGN"),
    "other-computer": (None, "MEASURE:STOPPED:STEP=3:OTHER_COMPUTER"),
}
CASES = ("measure", "cancel", "again", "key-gone", *REFUSED, "no-tpm", "power-cuts")


class Writes:
    """Counts the commands that write to the memory of the TPM, and turns the computer off behind number `cut`.
    With `again`, a file that says when the kernel started, one command in three gets TPM_RC_RETRY and is not done.
    The second key of a start is ready `slow` seconds later: in start 2 that is the one that the kernel cancels."""

    def __init__(self, cut: int | None = None, slow: float = 0, again: Path | None = None):
        self.cut, self.slow, self.keys, self.codes, self.last, self.process = cut, slow, 0, [], 0, None
        self.again, self.asked, self.held = again, 0, 0

    def request(self, data: bytes) -> bytes:
        self.last = int.from_bytes(data[6:10], "big")
        if self.again and b"STEP 1: " in self.again.read_bytes():
            self.asked += 1
            if self.asked % 3 == 0:
                self.last, self.held = -1, self.held + 1
                return data[:6] + bytes(4) + data[10:]  # no command
        return data

    def answer(self, data: bytes) -> bytes:
        if self.last == -1:
            data = bytes.fromhex("80010000000a00000922")
        if self.last in WRITES:
            self.codes.append(self.last)
            if len(self.codes) == self.cut:
                self.process.kill()
        self.keys += self.last == CREATE_PRIMARY
        if self.last == CREATE_PRIMARY and self.keys == 2:
            time.sleep(self.slow)
        self.last = 0
        return data


def facts(state) -> dict:
    """Every index and kept key with its public name, and the passwords and limits. Not the count of wrong attempts."""
    with tpm_seed.server(*run_tpm.swtpm(), state) as tpm:
        return facts_of(tpm)


def facts_of(tpm) -> dict:
    def handles(first: int) -> tuple:
        reply = tpm.ok("GetCapability", params=struct.pack(">III", 1, first, 64))
        count, = struct.unpack(">I", reply[15:19])
        if reply[10] or len(reply) != 19 + 4 * count:
            raise ValueError("incomplete list of TPM handles")
        return struct.unpack(f">{count}I", reply[19:])

    found = {hex(index): repr(tpm.public(index)) for index in handles(0x01000000)}
    found |= {hex(key): tpm.ok("ReadPublic", struct.pack(">I", key)).hex() for key in handles(0x81000000)}
    # TPMA_PERMANENT without inLockout, and the three limits.
    found["auth"] = tpm.property(tpm_seed.PT_PERMANENT) & ~(1 << 9)
    found["limits"] = [tpm.property(pt) for pt in (0x20F, 0x210, 0x211)]
    return found


def copy(state):
    directory = run_tpm.fresh_state()
    shutil.copytree(state / "state", directory / "state", dirs_exist_ok=True)
    return directory


def build(state, rsa: bool) -> None:
    """The kernel for the computer whose TPM is `state`, by its P-384 or its RSA key."""
    with tempfile.TemporaryDirectory() as outside:
        name = Path(outside) / "name"
        swtpm = *run_tpm.swtpm(), state
        name.write_bytes(tpm_seed.rsa_ek(*swtpm)[0] if rsa else tpm_seed.ek_name(*swtpm))
        subprocess.run([sys.executable, "-B", str(ROOT / "tools/build.py"), "--kernel-feature", FEATURE], check=True,
                       stdout=subprocess.DEVNULL, env=os.environ | {"BARYON_TRIAL_EK_NAME": str(name)})


class Bench:
    def __init__(self, timeout: int):
        self.timeout, self.machine, self.source = timeout, fixture_machine(), source_hash()
        self.env, self.starts, self.results = environment(), [], []
        self.base = BUILD / "run" / f"measure-{uuid.uuid4().hex[:8]}"
        self.base.mkdir(parents=True)

    def check(self, name: str, passed: bool) -> None:
        self.results.append(dict(name=name, passed=bool(passed)))
        print(f"{'OK  ' if passed else 'FAIL'} {name}\n", end="", flush=True)

    def start(self, state, cut: int | None = None, slow: float = 0, again: bool = False) -> tuple[list[str], Writes]:
        """One start until its last line or the cut. Returns the lines of the kernel."""
        directory = self.base / uuid.uuid4().hex[:6]
        shutil.copytree(BUILD / "esp", directory / "esp")
        code, variables = firmware()
        stage_firmware(directory, code, variables)
        (directory / "disk.img").write_bytes(b"\xa5" * (4 << 20))
        log, entry = directory / "serial.txt", {}
        writes = Writes(cut, slow, log if again else None)
        attached = run_tpm.backend(entry, state, base_env=self.env) if state else contextlib.nullcontext()
        with attached as control, (relay(control, writes) if state else contextlib.nullcontext()) as socket, \
                log.open("wb") as output:
            args = [shutil.which("qemu-system-x86_64", path=self.env["PATH"]),
                    "-machine", f"{self.machine},accel=tcg", "-cpu", "max,-hypervisor", "-m", "512M", "-smp", "1",
                    "-nodefaults", "-no-user-config", "-display", "none", "-monitor", "none", "-serial", "stdio",
                    "-no-reboot", "-nic", "none", "-S", "-qmp", "unix:qmp.sock,server=on,wait=off",
                    # Only so that a write to this port ends QEMU and fails the case.
                    "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04", "-device", "VGA,addr=0x2",
                    "-drive", "if=pflash,format=raw,unit=0,readonly=on,file=OVMF_CODE.fd",
                    "-drive", "if=pflash,format=raw,unit=1,file=OVMF_VARS.fd",
                    "-drive", "if=none,id=boot,format=raw,readonly=on,file=fat:esp",
                    "-device", "virtio-blk-pci,drive=boot,bootindex=0,addr=0x3",
                    "-drive", "if=none,id=disk,format=raw,file=disk.img",
                    "-device", "nvme,serial=synthetic,drive=disk,addr=0x4"]
            if state:
                args += tpm_args(socket, directory)
            process = subprocess.Popen(args, cwd=directory, env=self.env, stdin=subprocess.DEVNULL, stdout=output,
                                       stderr=subprocess.STDOUT)
            writes.process, shown, qmp = process, None, None
            try:
                deadline = time.monotonic() + self.timeout
                qmp, _ = open_paused_qmp(directory / "qmp.sock", deadline, process)
                qmp.command("cont")
                while not re.search(rb"MEASURE:(COMPLETE|FIRST_DONE|REMOVED|STOPPED)[^\n]*\n|EXCEPTION|PANIC|FAIL",
                                    log.read_bytes()) and process.poll() is None:
                    if time.monotonic() >= deadline:
                        raise RuntimeError(f"no end in {self.timeout} s, see {log}")
                    time.sleep(0.2)
                if cut is None:
                    time.sleep(2)  # the picture, and a write to the exit port, which would end QEMU
                    if process.poll() is not None:
                        raise RuntimeError(f"QEMU ended by itself, see {log}")
                    qmp.command("screendump", {"filename": "screen.ppm"})
                    _, size, _, pixels = (directory / "screen.ppm").read_bytes().split(b"\n", 3)
                    shown = screen_text(*map(int, size.split()), pixels, TITLE)
            finally:
                if process.poll() is None:
                    process.kill()
                process.wait(timeout=10)
                if qmp is not None:
                    qmp.close()
        text = log.read_text(encoding="utf-8", errors="replace").replace("\r", "")
        lines = text[max(text.find("STEP 1: "), 0):].splitlines()
        if cut is None:
            self.check("  the screen shows the last line", shown is not None and shown[1][-1] == lines[-1].upper())
        self.check("  the disk is as it was", set((directory / "disk.img").read_bytes()) == {0xA5})
        self.starts.append(dict(cut=cut, lines=lines, writes=[hex(code) for code in writes.codes], screen=shown,
                                command=qemu_report_command(args), **entry))
        return lines, writes


def times(lines: list[str]) -> dict:
    return {name: int(value) for line in lines for name, value in re.findall(r"\b([CO]\d+)=(\d+)", line)}


def measure(bench: Bench, state, again: bool = False) -> None:
    before, (lines, writes) = facts(state), bench.start(state, again=again)
    bench.check("start 1 ends well", lines[-1].startswith(FIRST) and "THE KEY IS: SAME" in lines)
    between = facts(state)
    bench.check("and leaves only what start 2 needs", {hex(INDEX), hex(NOTE)} <= between.keys() - before.keys()
                and len(between.keys() - before.keys()) <= 3)
    bench.check("it measured making an account and signing in", len(times(lines)) >= 15)
    bench.check("and the key from the password", any(line.startswith("A KEY FROM A PASSWORD. ") for line in lines))
    lines, more = bench.start(state, again=again)
    bench.check("the TPM asked to send again", not again or min(writes.held, more.held) > 5)
    bench.check("start 2 ends well", lines[-1].startswith(SECOND))
    bench.check("PCR 7 is the same and the orderly stop counted no attempt",
                {"PCR 7 IS THE SAME: YES", "AN ATTEMPT WAS COUNTED: NO"} <= set(lines))
    bench.check("the TPM is as before", facts(state) == before)


def cancel(bench: Bench, fresh) -> None:
    before = facts(fresh)
    bench.start(fresh)
    late = copy(fresh)
    lines, _ = bench.start(fresh, slow=1)
    took = [int(line.split(": ")[1]) for line in lines if line.startswith("THE CANCEL. MICROSECONDS")]
    bench.check("a cancelled command ends in time", lines[-1].startswith(SECOND) and took and took[0] < 2_100_000)
    lines, _ = bench.start(late, slow=5)
    bench.check("a TPM that hangs is given up", lines[-1] == "MEASURE:STOPPED:STEP=5:TPM"
                and "THE TPM: NO END AFTER THE CANCEL 0" in lines)
    bench.check("nothing is left in either", facts(fresh) == before == facts(late))
    # Its next start would count an attempt now, if a sealed value had been open.
    lines, _ = bench.start(late)
    bench.check("and no attempt was counted", "WRONG ATTEMPTS AT THE START: 0" in lines)


def key_gone(bench: Bench, state) -> None:
    """The medium of a trial may take the RSA key away between the starts. What is left still goes."""
    before = facts(state)
    bench.start(state)
    with tpm_seed.server(*run_tpm.swtpm(), state) as tpm:
        if stored := hex(OWN_KEY) in facts_of(tpm):
            tpm.ok("EvictControl", struct.pack(">II", tpm_seed.RH_OWNER, OWN_KEY), tpm_seed.password(),
                   struct.pack(">I", OWN_KEY))
    print(f"  the key was stored: {stored}", flush=True)
    lines, _ = bench.start(state)
    bench.check("start 2 removes the rest without the key", lines[-1].startswith((REMOVED, SECOND)) and facts(state) == before)


def power_cuts(bench: Bench, fresh) -> None:
    before = facts(fresh)
    whole = copy(fresh)
    first = len(bench.start(whole)[1].codes)
    middle = copy(whole)
    second = len(bench.start(whole)[1].codes)
    print(f"  {first} writes in start 1, {second} in start 2", flush=True)
    bench.check("both starts write", first and second)
    cuts = []
    for name, source, count in (("start 1", fresh, first), ("start 2", middle, second)):
        for cut in range(1, count + 1):
            cuts.append((name, source, cut))

    def one(name: str, source, cut: int) -> None:
        state = copy(source)
        _, writes = bench.start(state, cut)
        # A cut behind the last write of start 1 leaves start 2 as it is.
        lines, _ = bench.start(state) if facts(state) != before else ([REMOVED], None)
        bench.check(f"{name}, power off behind write {cut} ({writes.codes[-1]:#x}): the next start leaves nothing",
                    len(writes.codes) == cut and lines[-1].startswith((REMOVED, SECOND)) and facts(state) == before)

    with ThreadPoolExecutor(3) as pool:
        list(pool.map(lambda given: one(*given), cuts))


def run(case: str, bench: Bench, fresh) -> None:
    print(f"== {case}", flush=True)
    if case == "measure":
        measure(bench, copy(fresh))
    elif case == "again":
        measure(bench, copy(fresh), again=True)
    elif case == "cancel":
        cancel(bench, copy(fresh))
    elif case == "key-gone":
        key_gone(bench, copy(fresh))
    elif case == "power-cuts":
        power_cuts(bench, fresh)
    elif case == "no-tpm":
        bench.check("without a TPM it stops", bench.start(None)[0][-1] == "MEASURE:STOPPED:STEP=1:OTHER_PLACE")
    else:
        change, last = REFUSED[case]
        state = copy(fresh) if change else run_tpm.fresh_state()
        if change:
            with tpm_seed.server(*run_tpm.swtpm(), state) as tpm:
                change(tpm)
        before = facts(state)
        lines, writes = bench.start(state)
        bench.check(f"it stops with {last}", lines[-1] == last)
        bench.check("before any write", not writes.codes and facts(state) == before)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--case", choices=CASES, action="append", help="default: every case")
    parser.add_argument("--rsa", action="store_true", help="name the RSA key, as for a TPM without P-384")
    parser.add_argument("--timeout", type=int, default=300)
    arguments = parser.parse_args()
    computer = run_tpm.fresh_state()
    build(computer, arguments.rsa)
    bench = Bench(arguments.timeout)
    manifest = json.loads((BUILD / "manifest.json").read_text(encoding="utf-8"))
    refused = {(found["rule"], found["where"]) for found in check_esp(BUILD / "esp")}
    bench.check("a release cannot hold this kernel", ("R-5", "esp/kernel.elf") in refused)
    code = (BUILD / "esp/kernel.elf").read_bytes()
    bench.check("it has no disk, USB or installer in it", not [word for word in (b"NVME", b"XHCI", b"USB", b"VIRTIO",
                                                                                b"INSTALLER:") if word in code])
    for case in arguments.case or CASES:
        run(case, bench, computer)
    bench.check("the source did not change", source_hash() == bench.source == manifest["source_sha256"])
    passed = all(result["passed"] for result in bench.results)
    save_json(BUILD / f"tpm-measure{'-rsa' * arguments.rsa}-report.json", dict(
        passed=passed, key="rsa" if arguments.rsa else "p384", results=bench.results, starts=bench.starts, qemu_machine=bench.machine,
        source_sha256=bench.source, kernel_sha256=manifest["kernel"]["sha256"],
        kernel_file=sha256(BUILD / "esp/kernel.elf"),
        scope="A software TPM on an emulated computer; no physical TPM and no time that says something about one"))
    raise SystemExit(0 if passed else 1)
