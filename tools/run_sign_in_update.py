#!/usr/bin/env python3
"""The sign-in around an update of the signed desktop (issue 1741).

One start makes the first account with release 1 in slot A. Every case then has its own copy of the disk, the UEFI
variables and the TPM of that start:

- `update`: release 3 in slot B starts as a trial. The person signs in, the kernel confirms the release after ten
  healthy seconds, and the person locks and signs in again. The next start is final; a wrong password is refused and
  the right one opens.
- `fallback`: the power goes three times before the confirmation. The loader then starts release 1, where the
  password still opens, and does not try the update again.
- `damaged`: release 3 does not match its signature. Release 1 starts and the password opens.
- `unsigned`: another loader starts the same kernel without the signed start. The right password opens nothing. The
  signed start afterwards opens with it.
- `ended`, `settings-ended`, `unreadable` and `silent`: the desktop of release 3 is healthy, but its sign-in service
  ends again and again, loses the settings service after it read the accounts, cannot read them, or gets no answer of
  the TPM. The kernel then does not confirm the release.
- `no-account`: a trial start without an account makes none and shows no recovery key. The start after it does.

Releases 1 and 3 hold the same program: this shows the states of the TPM and the loader, not a change of format. The
kernel can confirm a release while nobody has signed in. Whether the confirmation came before the desktop depends on
the speed of the machine; the report says it. TEST profile, TEST keys and disposable images only; no network device.
Nothing here shows encrypted files."""
from __future__ import annotations
import argparse
import contextlib
import re
import shutil
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from common import BUILD, TARGET, environment, firmware, save_json, source_hash
from evidence_paths import report_error
import run_product_boot as rpb
import run_signed_desktop as rsd
import run_tpm
import run_window_session_net as net
import run_window_sign_in as rsi
import tpm_seed

ATTEMPT, CONFIRMED = b"UPDATE:TRIAL:ATTEMPT:", b"UPDATE:TRIAL:CONFIRMED"
DESKTOP = b"WINDOW:SIGN_IN:PAGE:%020d" % rsi.DESKTOP
RECORDS = b"O2STATE02"  # services/keyring/src/o2/records.rs
RELEASE = [rpb.EMPTY_B, *rpb.FLOOR_1]
EXHAUSTED = "BOOT:TRIAL:EXHAUSTED:3"
REFUSED = ["BOOT:TRIAL:REFUSED:3", *rpb.FLOOR_1]
DAMAGED = ["BOOT:SLOT:B:REJECTED:DIGEST", *rpb.FLOOR_1]


class First(rsi.First):
    """Makes the account; `rsi.First` with nothing changed."""


class Final(rsi.Second):
    """A wrong password, the right one, a lock and the right one again."""


class SignIn(rsi.Second):
    def steps(self):
        yield from self.form()
        yield from self.enter()
        yield lambda: self.waited(2)
        self.gone(rsi.SECRET)


class Trial(rsi.Second):
    def steps(self):
        yield from self.form()
        yield from self.enter()
        yield lambda: CONFIRMED in self.serial
        self.note("release confirmed")
        yield from self.again()


class PowerCut(rsi.Person):
    """The power goes at the first page: the ten seconds before the confirmation are not over."""

    def __call__(self, serial, process):
        self.process = process
        super().__call__(serial, process)

    def steps(self):
        yield self.at(rsi.LOCK)
        self.note("power cut")
        self.process.kill()
        self.process.wait()


class Refused(rsi.Second):
    """Types the right password twice; the second time the wait of the first refusal is over."""

    def steps(self):
        yield from self.form()
        for _ in range(2):
            self.type(rsi.SECRET)
            self.press("ret")
            yield lambda: self.page == rsi.DESKTOP or self.waited(60)
            if self.page != rsi.AUTH:
                raise RuntimeError(f"page {self.page} after a password in an unsigned start")
        self.note("right password refused")
        self.gone(rsi.SECRET)


class NoAccount(rsi.Look):
    def steps(self):
        yield from self.fill()
        self.press("ret")
        yield lambda: self.page == rsi.RECOVERY_KEY or self.waited(30)
        if self.page == rsi.RECOVERY_KEY or self.key() is not None:
            raise RuntimeError(f"page {self.page} for a new account in a trial start")
        self.told(rsi.ENROL, rsi.UNAVAILABLE)
        self.note("new account refused")
        yield lambda: CONFIRMED in self.serial
        self.note("release confirmed")
        self.gone(rsi.SECRET)


class Ended(rsi.Person):
    """The sign-in service ends every two seconds, so it never runs for ten."""

    def steps(self):
        yield self.at(rsi.LOCK)
        self.note("first page")
        while True:
            rsi.guest_memory(self.pid, rsi.END)
            yield lambda: self.waited(2)


class SettingsEnded(rsi.Person):
    """The settings service ends when the sign-in service has read the accounts."""

    def steps(self):
        yield self.at(rsi.LOCK)
        yield lambda: b"WINDOW:SIGN_IN:STORE_ANSWERS:" in self.serial and self.waited(2)
        rsi.guest_memory(self.pid, rsi.END_STORE)
        yield lambda: b"WINDOW:SIGN_IN:STORE_ENDED" in self.serial
        self.note("the settings service ended")


class Unreadable(rsi.Person):
    def steps(self):
        yield self.at(rsi.LOCK)
        self.note("first page")


class Silent(rsi.Person):
    """The TPM answers no request from before the first of the sign-in service."""
    steps = staticmethod(lambda: None)  # nobody types

    def __call__(self, serial, process):
        if not self.actions and ATTEMPT in serial:
            rsi.ANSWERS.clear()
            self.note("TPM silent")

    def close(self):
        rsi.ANSWERS.set()
        super().close()


def machine_state(state, volume, tpm: Path) -> tuple:
    """A copy of what one computer keeps without power."""
    directory = run_tpm.fresh_state()
    shutil.copytree(tpm / "state", directory / "state", dirs_exist_ok=True)
    return state, volume, directory


class Computer:
    def __init__(self, name, report, kept, options, enrollment):
        self.name, self.report, self.options, self.enrollment = name, report, options, enrollment
        self.state, self.volume, self.tpm = machine_state(*kept)
        report["boots"] = []

    def facts(self) -> dict:
        return tpm_seed.snapshot(*run_tpm.swtpm(), self.tpm)

    def update(self, damaged=False) -> None:
        """What the update service does: the new release in slot B and its recovery image in the inbox."""
        store = bytearray(self.state[0])
        rpb.place(store, "B", "d3")
        rpb.place(store, "recovery-inbox", "d4")
        if damaged:
            rpb.ru.mutate(store, [("flip_image", "B", 1000)])
        self.state = bytes(store), self.state[1]

    def boot(self, person, lines, trial=(), signed=True, runs=True) -> dict:
        """`runs`: the desktop goes on; otherwise the kernel resets the machine."""
        env, qemu, roms, timeout = self.options
        directory = rpb.OUT / f"update-{self.name}-{len(self.report['boots']) + 1}"
        result = dict(person=person.__name__)
        self.report["boots"].append(result)
        cut = person is PowerCut

        def check(_case, _serial, evidence):
            return runs and bool(evidence) and evidence["done"], "the steps did not finish"

        with run_tpm.backend(result, self.tpm) as tpm, \
                (rsi.relay if person is Silent else contextlib.nullcontext)(tpm) as control:
            command = rsd.machine(directory, self.state, self.volume, qemu, roms, self.enrollment, control)
            command += ["-qmp", "unix:qmp.sock,server=on,wait=off"]
            if not signed:
                shutil.rmtree(directory / "esp")
                shutil.copytree(rpb.OUT / "esp-unsigned", directory / "esp")
            boot = net.stopped_boot("sign-in", command, directory, env, timeout, check,
                                    lambda serial: net.FAILURE.search(system(serial, signed)[1]), hook=person)
        decision, desktop = system(boot["serial"], signed)
        result.update(loader=decision, actions=boot["evidence"]["actions"], duration_s=boot["duration_s"],
                      raw_qemu_exit=boot["returncode"], trial=[line.decode() for line in rsd.TRIAL_LINE.findall(desktop)])
        judge(result, boot, desktop, lines, trial, "cut" if cut else "runs" if runs else "resets")
        self.state = (directory / "store.img").read_bytes(), (directory / "OVMF_VARS.fd").read_bytes()
        self.volume = (directory / "volume.img").read_bytes()
        facts = self.facts()
        result["tpm_failed_attempts"] = facts["lockout_counter"]
        result["confirmed"] = facts["confirm"].get("value") is not None
        return result


def system(serial: bytes, signed: bool) -> tuple[list[str], bytes]:
    return rsd.split(serial) if signed else ([], serial)


def judge(result, boot, desktop: bytes, lines, trial, end: str) -> None:
    """Refuse a boot whose person, loader or kernel did something else than the case says."""
    if boot["control_error"]:
        raise ValueError(boot["control_error"])
    ended = {"cut": boot["evidence"]["done"],
             "runs": boot["evidence"]["done"] and boot["settle_completed"] and boot["alive"],
             "resets": bool(result["actions"]) and not boot["alive"] and boot["returncode"] == 0}
    if not ended[end]:
        failure = net.FAILURE.search(desktop)
        raise ValueError(failure.group().decode() if failure else f"not the end that the case has: {end}")
    if result["loader"] != list(lines):
        raise ValueError(f"loader lines {result['loader']}")
    if result["trial"] != list(trial):
        raise ValueError(f"trial lines {result['trial']}")
    if CONFIRMED in desktop and DESKTOP in desktop:
        result["confirmed_before_desktop"] = desktop.index(CONFIRMED) < desktop.index(DESKTOP)


def attempt(number: int, *verdict: str) -> list[str]:
    return [f"ATTEMPT:{number:020}", *verdict]


def expect(name: str, found, wanted) -> None:
    if found != wanted:
        raise ValueError(f"{name}: {found}, expected {wanted}")


def update(computer: Computer) -> None:
    computer.update()
    trial = computer.boot(Trial, [*rpb.INSTALLED, *rpb.trial(2, 1)], attempt(1, "CONFIRMED"))
    expect("the confirmation in the TPM", trial["confirmed"], True)
    final = computer.boot(Final, [rpb.RETIRED, *rpb.final(2)])
    expect("failed attempts in the TPM", [trial["tpm_failed_attempts"], final["tpm_failed_attempts"]], [0, 1])
    expect("the version floor", rpb.live_floor(computer.state[1]), 3)


def fallback(computer: Computer) -> None:
    computer.update()
    for number in (1, 2, 3):
        lines = [*(rpb.INSTALLED if number == 1 else ()), *rpb.trial(number + 1, number)]
        result = computer.boot(PowerCut, lines, attempt(number))
        expect("the confirmation in the TPM", result["confirmed"], False)
    result = computer.boot(SignIn, [EXHAUSTED, *REFUSED])
    # A password in the old release does not bring the update back.
    again = computer.boot(SignIn, REFUSED)
    expect("failed attempts in the TPM", [result["tpm_failed_attempts"], again["tpm_failed_attempts"]], [0, 0])
    expect("the version floor", rpb.live_floor(computer.state[1]), 1)


def damaged(computer: Computer) -> None:
    computer.update(damaged=True)
    result = computer.boot(SignIn, DAMAGED)
    expect("failed attempts in the TPM", result["tpm_failed_attempts"], 0)


def unsigned(computer: Computer) -> None:
    computer.boot(Refused, [], signed=False)
    result = computer.boot(SignIn, RELEASE)
    # The TPM refuses the start before it looks at the password.
    expect("failed attempts in the TPM", result["tpm_failed_attempts"], 0)


def no_account(computer: Computer) -> None:
    computer.volume = "empty"
    computer.update()
    computer.boot(NoAccount, [*rpb.INSTALLED, *rpb.trial(2, 1)], attempt(1, "CONFIRMED"))
    computer.boot(First, [rpb.RETIRED, *rpb.final(2)])


def refused(person):
    def case(computer: Computer) -> None:
        computer.update()
        if person is Unreadable:
            computer.volume = without_accounts(computer.volume)
        result = computer.boot(person, [*rpb.INSTALLED, *rpb.trial(2, 1)], attempt(1, "UNHEALTHY"), runs=False)
        expect("the confirmation in the TPM", result["confirmed"], False)
    return case


def without_accounts(volume: bytes) -> bytes:
    """Damages every copy of the account records, and nothing else."""
    changed = bytearray(volume)
    places = [match.start() for match in re.finditer(RECORDS, volume)]
    if not places:
        raise ValueError("no account records on the disk")
    for at in places:
        changed[at] ^= 1
    return bytes(changed)


CASES = {"update": update, "fallback": fallback, "damaged": damaged, "unsigned": unsigned, "no-account": no_account,
         "ended": refused(Ended), "settings-ended": refused(SettingsEnded), "unreadable": refused(Unreadable), "silent": refused(Silent)}


def prepare(env) -> None:
    from build import SIGNED_DESKTOP_LOADER, build
    rpb.prepare(env)
    build(None, rsi.FEATURE, "unsigned-sign-in")
    shutil.copytree(BUILD / "esp", rpb.OUT / "esp-unsigned")
    build(SIGNED_DESKTOP_LOADER, rsi.FEATURE, "signed-sign-in")
    shutil.copytree(BUILD / "esp", rpb.OUT / "esp-desktop")
    if (rpb.OUT / "esp-desktop/kernel.elf").exists():
        raise ValueError("the signed desktop ESP holds an unsigned kernel")
    for name, version, role in (("d1", 1, "release"), ("d2", 2, "recovery"), ("d3", 3, "release"),
                                ("d4", 3, "recovery")):
        shutil.copy2(TARGET / "x86_64-unknown-none/release/os-kernel", rpb.OUT / f"{name}.elf")
        rpb.sign(env, name, version, role)
    rpb.pack(env, rpb.OUT / "store.img", ("a",), "A")
    store = bytearray((rpb.OUT / "store.img").read_bytes())
    rpb.place(store, "A", "d1")
    rpb.place(store, "recovery-0", "d2")
    (rpb.OUT / "store.img").write_bytes(store)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--timeout", type=int, default=400, help="Seconds for one start")
    parser.add_argument("--case", action="append", choices=CASES)
    args = parser.parse_args()
    from build import build
    frozen, env = source_hash(), environment()
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if not qemu:
        raise RuntimeError("qemu-system-x86_64 not found")
    options = env, qemu, (args.bios_rom, args.vga_rom), args.timeout
    try:
        prepare(env)
        tpm = run_tpm.fresh_state()
        tpm_seed.seed(*run_tpm.swtpm(), tpm, "update-provisioned")
        enrollment = rpb.enroll(env, tpm, "own", tpm)
        new = ((rpb.OUT / "store.img").read_bytes(), rpb.seed(env, qemu, firmware()[1])), "empty", tpm

        def run(name, case, kept) -> Computer | None:
            report = dict(schema_version=1, case=name, source_sha256=frozen, passed=False)
            computer = Computer(name, report, kept, options, enrollment)
            try:
                case(computer)
                report["passed"] = source_hash() == frozen
            except Exception as error:
                report["error"] = report_error(error)
            save_json(rpb.OUT / f"sign-in-update-{name}.json", report)
            print(f"sign-in update {name}: passed={report['passed']} {report.get('error', '')}", flush=True)
            return computer if report["passed"] else None

        first = run("first", lambda computer: computer.boot(First, RELEASE), new)
        if first is None:
            return 1
        old = first.state, first.volume, first.tpm
        # Two at a time, as run_signed_desktop.py: a hosted runner has four CPUs.
        with ThreadPoolExecutor(2) as pool:
            results = list(pool.map(lambda name: run(name, CASES[name], new if name == "no-account" else old),
                                    dict.fromkeys(args.case or CASES)))
    finally:
        build()  # restore the normal artifacts, as tools/test.py does
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
