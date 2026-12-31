#!/usr/bin/env python3
"""The sign-in around an update of the signed desktop (issue 1741).

One start makes the first account with release 1 in slot A. Every case then has its own copy of the disk, the UEFI
variables and the TPM of that start:

- `update`: release 3 in slot B starts as a trial. The machine is good for ten seconds and the kernel confirms
  nothing, because nobody signed in; a wrong password changes nothing. The person signs in, the kernel confirms the
  release ten seconds after the desktop, and the person locks and signs in again. The next start is final; a wrong
  password is refused and the right one opens.
- `fallback`: the power goes three times, once at the first page and twice while the release waits for somebody, the
  last time after 150 seconds in which the kernel neither confirms nor restarts. The loader then starts release 1, where the password still opens, and does not try the update again.
- `no-keyboard`: release 3 has no PS/2 keyboard, while its USB controller runs without one. A key does nothing, so
  nobody signs in. After three starts release 1 is back, and its keyboard signs in.
- `usb-keyboard`: a computer with only a USB keyboard keeps the update after a sign-in.
- `cut`: the power goes between the sign-in and the confirmation. The next start confirms after a new sign-in.
- `tpm-lost` and `store-lost`: the TPM gives no answer to the password, or the settings service ends during the check
  of it. The kernel does not confirm the release and restarts; in the next start the password opens and it does.
- `damaged`: release 3 does not match its signature. Release 1 starts and the password opens.
- `both-damaged`: neither slot holds a release that matches its signature, so the recovery copy starts. It
  shows the page of a damaged system after the first page, and Restart and Shut down end it. Each start leaves every byte of the update store and of
  the volume as it was. With the release back in its slot the password opens again.
- `asked`: somebody asked for a start of the recovery copy while the release is sound. The page of a damaged system
  stays away and the right password opens nothing.
- `recovery`: somebody asked for a recovery start and the recovery image is the recovery environment. It ends its two
  stand-ins for apps before they ran, leaves the network card alone, and the right password is no request that it knows. Shut down ends it. Only the request is gone from the update store; the next start is ordinary.
  The same kernel, signed and started as a release, refuses its sign-in service the TPM.
- `unsigned`: another loader starts the same kernel without the signed start. The right password opens nothing. The
  signed start afterwards opens with it.
- `ended`, `settings-ended`, `unreadable` and `silent`: the desktop of release 3 is healthy, but its sign-in service
  ends again and again, loses the settings service after it read the accounts, cannot read them, or gets no answer of
  the TPM. The kernel then does not confirm the release.
- `no-page`: everything works, but the kernel never sees that a page was drawn. It does not confirm the release and
  restarts by itself. After three such starts release 1 is back and the password opens.
- `no-account`: a trial start without an account makes none and shows no recovery key. Nobody can sign in, so the
  machine alone counts. The start after it makes the account.

Releases 1 and 3 hold the same program. In `no-keyboard` the machine leaves the PS/2 controller out while release 3
runs, as if only its driver were broken. This shows the states of the TPM and the loader, not a change of format. No
step waits for a time where the desktop or the kernel can say that something happened. TEST profile, TEST keys and disposable images only; only `recovery` has a
network card, in a network without a way out.
Nothing here shows encrypted files."""
from __future__ import annotations
import argparse
import contextlib
import itertools
import os
import re
import shutil
import sys
import threading
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from common import BUILD, TARGET, environment, firmware, save_json, source_hash
from evidence_paths import report_error
from run import intel_iommu_args
import run_product_boot as rpb
import run_signed_desktop as rsd
import run_tpm
import run_window_session_net as net
import run_window_sign_in as rsi
import tpm_seed

ATTEMPT, CONFIRMED = b"UPDATE:TRIAL:ATTEMPT:", b"UPDATE:TRIAL:CONFIRMED"
WAITS = "WAITS_FOR_SIGN_IN"
WAITING = b"UPDATE:TRIAL:" + WAITS.encode()
OTHER_START = b"TPMCRB:SIGN_IN:OTHER_START"
RECOVERY_START = b"TPMCRB:SIGN_IN:RECOVERY_START"
INVALID = 5  # services/auth/src/wire.rs, without its sign
DESKTOP = b"WINDOW:SIGN_IN:PAGE:%020d" % rsi.DESKTOP
RECORDS = b"O2STATE03"  # services/keyring/src/o2/records.rs
READ = 3  # `OP_READ` in sdk/examples/settings-volume/src/records.rs
# The first start makes the second copy of the release, so later ones find two good slots.
FIRST = [rpb.EMPTY_B, rpb.COPIED_B, *rpb.FLOOR_1]
RELEASE = [*rpb.FLOOR_1]
SECOND = [rpb.LOST_A, rpb.COPIED_A, *rpb.FLOOR_1[:2], "BOOT:SLOT:B:VERSION:1"]
EXHAUSTED = "BOOT:TRIAL:EXHAUSTED:3"
REFUSED = ["BOOT:TRIAL:REFUSED:3", *rpb.FLOOR_1]
ENVIRONMENT = [rpb.EMPTY_R1, "BOOT:RECOVERY:REQUESTED", "BOOT:MODE:RECOVERY:SLOT:0:VERSION:2"]
RECOVERS = [rpb.LOST_A, rpb.LOST_B, rpb.EMPTY_R1, *rpb.FLOOR_1[:2], "BOOT:FAIL:NO_VALID_SLOT",
            "BOOT:MODE:RECOVERY:SLOT:0:VERSION:2"]
# `rsi.ANSWERS` holds for every TPM of this process, so one machine at a time may silence its own.
SILENCE = threading.Lock()
DAMAGED = [rpb.LOST_B, rpb.COPIED_B, *rpb.FLOOR_1]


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


class SignInWithCard(SignIn):
    """An ordinary start of the same computer works with the card that the recovery environment left alone."""
    card = True

    def steps(self):
        yield from super().steps()
        if b"1" not in cards(self.serial):
            raise RuntimeError("the kernel does not use the network card")


class Confirms(rsi.Second):
    """Signs in once the release waits for that."""

    def steps(self):
        yield lambda: WAITING in self.serial
        yield from self.form()
        yield from self.enter()
        yield lambda: CONFIRMED in self.serial
        self.note("release confirmed")
        self.gone(rsi.SECRET)


class Trial(rsi.Second):
    def steps(self):
        yield lambda: WAITING in self.serial
        self.note("waits for a sign-in")
        yield from self.form()
        yield lambda: self.waited(3)
        # The card about the update, for a person to look at.
        self.qmp.command("screendump", {"filename": str(self.run_dir.resolve() / "update-card.ppm")})
        self.type(rsi.WRONG)
        self.press("ret")
        yield lambda: re.search(rb"REPLY_STATUS:0*%d\r?\n" % (1 + 256 * rsi.VERIFY), self.serial)
        # Longer than the ten seconds after which a right password confirms.
        yield lambda: self.waited(20)
        self.note("wrong password refused")
        if self.page != rsi.AUTH or CONFIRMED in self.serial:
            raise RuntimeError("a wrong password opened a page or confirmed the release")
        yield from self.enter()
        yield lambda: CONFIRMED in self.serial
        self.note("release confirmed")
        yield from self.again()


class PowerCut(rsi.Person):
    """The power goes at the first page: the machine was not good for ten seconds."""

    def __call__(self, serial, process):
        self.process = process
        super().__call__(serial, process)

    def steps(self):
        yield self.at(rsi.LOCK)
        self.cut()

    def cut(self):
        self.note("power cut")
        self.process.kill()
        self.process.wait()


class Nobody(PowerCut):
    """The power goes while the release waits for somebody."""

    def steps(self):
        yield lambda: WAITING in self.serial
        self.cut()


class Absent(Nobody):
    """As `Nobody`, but longer than the 120 seconds in which a machine that is not good restarts."""

    def steps(self):
        yield lambda: WAITING in self.serial
        yield lambda: self.waited(150)
        self.note("nobody came")
        self.cut()


class NoKeyboard(Nobody):
    """Types while the release waits for somebody. The page stays, and the release is not confirmed."""

    def steps(self):
        yield lambda: WAITING in self.serial
        for _ in range(3):
            self.press("ret")
        yield lambda: self.waited(20)
        if self.page != rsi.LOCK or CONFIRMED in self.serial:
            raise RuntimeError("a key arrived or the release was confirmed without a keyboard")
        self.note("no key arrives")
        self.cut()


class Arrived(PowerCut):
    """The power goes at the desktop: the ten seconds after the sign-in are not over."""

    def steps(self):
        yield lambda: WAITING in self.serial
        yield from self.form()
        self.type(rsi.SECRET)
        self.press("ret")
        yield self.at(rsi.DESKTOP)
        self.note("desktop")
        self.cut()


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


class Restarts(rsi.Look):
    """After the first page comes that of a damaged system, without a list of people or a password. Then presses Restart."""
    power, ends, tabs = "restart", b"POWER:RESET:WRITE", 1

    def steps(self):
        yield self.at(rsi.LOCK)
        self.press("ret")
        yield self.at(rsi.AUTH)
        yield from self.look("a damaged system", 5)
        if self.page != rsi.AUTH:
            raise RuntimeError(f"page {self.page} after the page of a damaged system")
        yield from self.leave()

    def leave(self):
        for _ in range(self.tabs):
            self.press("tab")
        self.note(f"asks to {self.power}")
        self.press("ret")
        yield lambda: self.ends in self.serial


class ShutsDown(Restarts):
    power, ends, tabs = "shut down", b"POWER:S5:WRITE", 2


class Asked(Restarts):
    """Somebody asked for a start of the recovery copy, so nothing is damaged: the ordinary form refuses the password."""
    answer, tabs = (rsi.LOCKED, rsi.NOT_APPROVED), 1

    def right_kernel(self):
        """The kernel of a release read from the TPM that this is a recovery start, so it lets nobody use the TPM."""
        if OTHER_START not in self.serial:
            raise RuntimeError("the kernel did not refuse the TPM in a recovery start")

    def steps(self):
        yield from self.form()
        self.type(rsi.SECRET)
        self.press("ret")
        yield from self.look("a password in the recovery copy", 60)
        if self.page != rsi.AUTH:
            raise RuntimeError(f"page {self.page} after a password in the recovery copy")
        self.told(rsi.VERIFY, *self.answer)
        self.right_kernel()
        self.gone(rsi.SECRET)
        # After a refusal of the TPM nothing has the focus: Restart is the first control and Shut down the second.
        yield from self.leave()


def cards(serial: bytes) -> set[bytes]:
    """What the kernel said about the network card: 1 when it works with it."""
    return set(re.findall(rb"NET:STATUS:NIC:0*(\d)\r?\n", serial))


class Environment(Asked):
    """The same in the recovery environment."""
    power, ends = ShutsDown.power, ShutsDown.ends
    # The form stays and its password field has the focus.
    answer, card, tabs = (INVALID,), True, 6

    def right_kernel(self):
        left_out = re.findall(rb"RECOVERY:APP_LEFT_OUT:0*(\d+)\r?\n", self.serial)
        if left_out != [b"3", b"7"] or OTHER_START in self.serial:
            raise RuntimeError(f"another recovery environment: apps {left_out}")
        # `P_RECOVERY`, read by the kernel, and an answer of the TPM to the sign-in service.
        if RECOVERY_START not in self.serial:
            raise RuntimeError("the recovery environment has no TPM")
        if cards(self.serial) != {b"0"}:
            raise RuntimeError("the kernel uses the network card")


class Misplaced(PowerCut):
    """The recovery environment started as an ordinary release: its kernel refuses the TPM."""

    def steps(self):
        yield lambda: OTHER_START in self.serial
        if RECOVERY_START in self.serial:
            raise RuntimeError("the recovery environment has the TPM in an ordinary start")
        self.cut()


class NoAccount(rsi.Look):
    def steps(self):
        yield from self.fill()
        self.press("ret")
        yield lambda: self.page == rsi.RECOVERY_KEY or self.waited(30)
        if self.page == rsi.RECOVERY_KEY or self.key() is not None:
            raise RuntimeError(f"page {self.page} for a new account in a trial start")
        self.told(rsi.ENROL, rsi.UNAVAILABLE, rsi.TRIAL_START)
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
            try:
                rsi.guest_memory(self.pid, rsi.END)
            except (OSError, RuntimeError):
                # The reset that this case waits for can come first; `judge` checks how the machine ended.
                if "VmSize:" in Path(f"/proc/{self.pid}/status").read_text():
                    raise
                return
            yield lambda: self.waited(2)


class SettingsEnded(rsi.Person):
    """The settings service ends when the sign-in service has read the accounts."""

    def steps(self):
        yield self.at(rsi.LOCK)
        yield lambda: b"WINDOW:SIGN_IN:STORE_ANSWERS:" in self.serial and self.waited(2)
        rsi.guest_memory(self.pid, rsi.END_STORE)
        yield lambda: b"WINDOW:SIGN_IN:STORE_ENDED" in self.serial
        self.note("the settings service ended")


class StoreLost(rsi.Person):
    """The settings service ends while the sign-in service checks the password."""

    def steps(self):
        yield lambda: WAITING in self.serial
        yield from self.form()
        # At the next request of the sign-in service to read, which the password asks for.
        rsi.guest_memory(self.pid, 256 * READ + rsi.END_STORE)
        self.type(rsi.SECRET)
        self.press("ret")
        yield lambda: b"WINDOW:SIGN_IN:STORE_ENDED" in self.serial
        if not re.search(rb"SIGN_IN:REQUEST:0*%d\r?\n" % rsi.VERIFY, self.serial.partition(b"WINDOW:SIGN_IN:STORE_ENDED")[0]):
            raise RuntimeError("the settings service ended before the password arrived")
        self.note("the settings service ended")


class NoPage(rsi.Person):
    def steps(self):
        yield self.at(rsi.LOCK)
        rsi.guest_memory(self.pid, rsi.NO_PAGE)
        yield lambda: b"WINDOW:SIGN_IN:NO_PAGE" in self.serial
        self.note("no page")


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


class TpmLost(rsi.Person):
    """The TPM gives no answer to the password."""

    def steps(self):
        yield lambda: WAITING in self.serial
        yield from self.form()
        rsi.ANSWERS.clear()
        self.type(rsi.SECRET)
        self.press("ret")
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
    def __init__(self, name, report, kept, options):
        self.name, self.report, self.options = name, report, options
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

    def boot(self, person, lines, trial=(), signed=True, runs=True, usb: list[str] | None = None) -> dict:
        """`runs`: the desktop goes on; otherwise the kernel resets the machine.
        With `usb`, these USB devices replace the PS/2 keyboard."""
        env, qemu, roms, timeout = self.options
        directory = rpb.OUT / f"update-{self.name}-{len(self.report['boots']) + 1}"
        result = dict(person=person.__name__)
        self.report["boots"].append(result)
        cut = issubclass(person, PowerCut)

        def check(_case, _serial, evidence):
            return runs and bool(evidence) and evidence["done"], "the steps did not finish"

        silences = person in (Silent, TpmLost)
        with SILENCE if silences else contextlib.nullcontext(), run_tpm.backend(result, self.tpm) as tpm, \
                (rsi.relay if silences else contextlib.nullcontext)(tpm) as control:
            command = rsd.machine(directory, self.state, self.volume, qemu, roms, control)
            command += ["-qmp", "unix:qmp.sock,server=on,wait=off"]
            if usb is not None:
                command[command.index("-machine") + 1] += ",i8042=off"
                command += [*intel_iommu_args(), "-device", "qemu-xhci,id=xhci,addr=0xa", *usb]
            if getattr(person, "card", False):
                # `restrict`: nothing leaves this machine.
                command += ["-netdev", "user,id=net0,restrict=on", "-device",
                            "virtio-net-pci,netdev=net0,addr=0x7,disable-legacy=on,mac=02:00:00:00:00:07,romfile="]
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
        result["usb"] = [line.decode() for line in re.findall(rb"^USB:(STARTED|OFF|UNAVAILABLE.*?)\r?$", desktop, re.M)]
        result["no_ps2"] = b"PS2:ABSENT" in desktop.splitlines()
        result["power"] = [line.decode() for line in re.findall(rb"^(POWER:(?:RESET|S5):WRITE)\r?$", desktop, re.M)]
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
    if WAITS in trial and CONFIRMED in desktop and DESKTOP not in desktop.partition(CONFIRMED)[0]:
        raise ValueError("confirmed before anybody saw the desktop")


def attempt(number: int, *verdict: str) -> list[str]:
    return [f"ATTEMPT:{number:020}", *verdict]


def expect(name: str, found, wanted) -> None:
    if found != wanted:
        raise ValueError(f"{name}: {found}, expected {wanted}")


def update(computer: Computer) -> None:
    computer.update()
    trial = computer.boot(Trial, [*rpb.INSTALLED, *rpb.trial(2, 1)], attempt(1, WAITS, "CONFIRMED"))
    expect("the confirmation in the TPM", trial["confirmed"], True)
    final = computer.boot(Final, [rpb.RETIRED, *rpb.final(2)])
    expect("failed attempts in the TPM", [trial["tpm_failed_attempts"], final["tpm_failed_attempts"]], [1, 2])
    expect("the version floor", rpb.live_floor(computer.state[1]), 3)


def fallback(computer: Computer) -> None:
    computer.update()
    for number, person in enumerate((PowerCut, Nobody, Absent), 1):
        lines = [*(rpb.INSTALLED if number == 1 else ()), *rpb.trial(number + 1, number)]
        result = computer.boot(person, lines, attempt(number, *[WAITS] * issubclass(person, Nobody)))
        expect("the confirmation in the TPM", result["confirmed"], False)
    result = computer.boot(SignIn, [EXHAUSTED, *REFUSED])
    # A password in the old release does not bring the update back.
    again = computer.boot(SignIn, REFUSED)
    expect("failed attempts in the TPM", [result["tpm_failed_attempts"], again["tpm_failed_attempts"]], [0, 0])
    expect("the version floor", rpb.live_floor(computer.state[1]), 1)


def no_page(computer: Computer) -> None:
    computer.update()
    for number in (1, 2, 3):
        lines = [*(rpb.INSTALLED if number == 1 else ()), *rpb.trial(number + 1, number)]
        result = computer.boot(NoPage, lines, attempt(number, "UNHEALTHY"), runs=False)
        expect("the confirmation in the TPM", result["confirmed"], False)
    computer.boot(SignIn, [EXHAUSTED, *REFUSED])
    expect("the version floor", rpb.live_floor(computer.state[1]), 1)


def no_keyboard(computer: Computer) -> None:
    computer.update()
    for number in (1, 2, 3):
        lines = [*(rpb.INSTALLED if number == 1 else ()), *rpb.trial(number + 1, number)]
        result = computer.boot(NoKeyboard, lines, attempt(number, WAITS), usb=[])
        expect("the USB controller", result["usb"], ["STARTED"])
        expect("a start without a PS/2 keyboard", result["no_ps2"], True)
        expect("the confirmation in the TPM", result["confirmed"], False)
    computer.boot(SignIn, [EXHAUSTED, *REFUSED])
    expect("the version floor", rpb.live_floor(computer.state[1]), 1)


def usb_keyboard(computer: Computer) -> None:
    keyboard = ["-device", "usb-kbd,bus=xhci.0"]
    computer.update()
    result = computer.boot(Confirms, [*rpb.INSTALLED, *rpb.trial(2, 1)], attempt(1, WAITS, "CONFIRMED"), usb=keyboard)
    expect("the confirmation in the TPM", result["confirmed"], True)
    computer.boot(SignIn, [rpb.RETIRED, *rpb.final(2)], usb=keyboard)
    expect("the version floor", rpb.live_floor(computer.state[1]), 3)


def confirms(computer: Computer) -> None:
    """The second start of the update, after a first one that did not confirm it."""
    result = computer.boot(Confirms, rpb.trial(3, 2), attempt(2, WAITS, "CONFIRMED"))
    expect("the confirmation in the TPM", result["confirmed"], True)
    computer.boot(SignIn, [rpb.RETIRED, *rpb.final(3)])


def cut(computer: Computer) -> None:
    computer.update()
    result = computer.boot(Arrived, [*rpb.INSTALLED, *rpb.trial(2, 1)], attempt(1, WAITS))
    expect("the confirmation in the TPM", result["confirmed"], False)
    confirms(computer)


def lost(person):
    def case(computer: Computer) -> None:
        computer.update()
        result = computer.boot(person, [*rpb.INSTALLED, *rpb.trial(2, 1)], attempt(1, WAITS, "UNHEALTHY"), runs=False)
        expect("the confirmation in the TPM", result["confirmed"], False)
        confirms(computer)
    return case


def damaged(computer: Computer) -> None:
    computer.update(damaged=True)
    result = computer.boot(SignIn, DAMAGED)
    expect("failed attempts in the TPM", result["tpm_failed_attempts"], 0)


def second_copy(computer: Computer) -> None:
    """The second copy opens the same account on the same TPM, and repairs the damaged first one."""
    whole = computer.state[0]
    store = bytearray(whole)
    rpb.ru.mutate(store, [("flip_image", "A", 1000)])
    computer.state = bytes(store), computer.state[1]
    for lines in (SECOND, RELEASE):
        result = computer.boot(SignIn, lines)
        expect("failed attempts in the TPM", result["tpm_failed_attempts"], 0)
        expect("changed sectors of the update store", changes(whole, computer.state[0]), [])


def both_damaged(computer: Computer) -> None:
    whole = computer.state[0]
    store = bytearray(whole)
    rpb.place(store, "B", "d1")
    rpb.ru.mutate(store, [("flip_image", "A", 1000), ("flip_image", "B", 1000)])
    computer.state = bytes(store), computer.state[1]
    before = computer.state[0], computer.volume
    for person in (Restarts, ShutsDown):
        result = computer.boot(person, RECOVERS, runs=False)
        expect("the end of the start", result["power"], [person.ends.decode()])
        # The page tells the person that this start did not change the files.
        for name, old, new in zip(("update store", "volume"), before, (computer.state[0], computer.volume)):
            if changed := changes(old, new):
                raise ValueError(f"the {name} changed in sectors {changed}")
    expect("the version floor", rpb.live_floor(computer.state[1]), 1)
    computer.state = whole, computer.state[1]
    result = computer.boot(SignIn, RELEASE)
    expect("failed attempts in the TPM", result["tpm_failed_attempts"], 0)


def asked(computer: Computer) -> None:
    disk = rpb.disk
    store = bytearray(computer.state[0])
    settled, at = bytes(store), disk.RECOVERY_REQUEST * disk.SECTOR
    store[at:at + disk.SECTOR] = disk.recovery_request(disk.parse_header(settled[:disk.SECTOR])["generation"])
    computer.state = bytes(store), computer.state[1]
    result = computer.boot(Asked, ENVIRONMENT, runs=False)
    expect("the end of the start", result["power"], [Asked.ends.decode()])
    expect("changed sectors of the update store", changes(settled, computer.state[0]), [])


def recovery(computer: Computer) -> None:
    disk = rpb.disk
    store = bytearray(computer.state[0])
    rpb.place(store, "recovery-0", "d5")
    settled, at = bytes(store), disk.RECOVERY_REQUEST * disk.SECTOR
    store[at:at + disk.SECTOR] = disk.recovery_request(disk.parse_header(settled[:disk.SECTOR])["generation"])
    volume = computer.volume
    computer.state = bytes(store), computer.state[1]
    result = computer.boot(Environment, ENVIRONMENT, runs=False)
    expect("the end of the start", result["power"], [Environment.ends.decode()])
    expect("changed sectors of the update store", changes(settled, computer.state[0]), [])
    expect("changed sectors of the volume", changes(volume, computer.volume), [])
    result = computer.boot(SignInWithCard, RELEASE)
    expect("failed attempts in the TPM", result["tpm_failed_attempts"], 0)
    store = bytearray(computer.state[0])
    rpb.place(store, "A", "d6")
    computer.state = bytes(store), computer.state[1]
    computer.boot(Misplaced, RELEASE)


def changes(old: bytes, new: bytes, most: int = 8) -> list[int]:
    """The first sectors that differ; a changed length counts as its first extra or missing sector."""
    if old == new:
        return []
    size = max(len(old), len(new))
    found = (at // 512 for at in range(0, size, 512) if old[at:at + 512] != new[at:at + 512])
    return list(itertools.islice(found, most))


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


CASES = {"update": update, "fallback": fallback, "damaged": damaged, "second-copy": second_copy,
         "both-damaged": both_damaged, "asked": asked, "recovery": recovery, "unsigned": unsigned, "no-account": no_account,
         "ended": refused(Ended), "settings-ended": refused(SettingsEnded), "unreadable": refused(Unreadable), "silent": refused(Silent),
         "no-page": no_page, "cut": cut, "tpm-lost": lost(TpmLost), "store-lost": lost(StoreLost),
         "no-keyboard": no_keyboard, "usb-keyboard": usb_keyboard}


def prepare(env) -> None:
    from build import SIGNED_DESKTOP_LOADER, build
    rpb.prepare(env)
    build(None, rsi.FEATURE, "unsigned-sign-in")
    shutil.copytree(BUILD / "esp", rpb.OUT / "esp-unsigned")
    build(SIGNED_DESKTOP_LOADER, "test-window-session-recovery", "signed-recovery")
    shutil.copy2(TARGET / "x86_64-unknown-none/release/os-kernel", rpb.OUT / "d5.elf")
    shutil.copy2(rpb.OUT / "d5.elf", rpb.OUT / "d6.elf")
    rpb.sign(env, "d5", 2, "recovery")
    rpb.sign(env, "d6", 1, "release")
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
        start = (rpb.OUT / "store.img").read_bytes(), rpb.seed(env, qemu, firmware()[1])
        new = rsd.registered(start, tpm), "empty", tpm

        def run(name, case, kept) -> Computer | None:
            report = dict(schema_version=1, case=name, source_sha256=frozen, passed=False)
            computer = Computer(name, report, kept, options)
            try:
                case(computer)
                report["passed"] = source_hash() == frozen
            except Exception as error:
                report["error"] = report_error(error)
            save_json(rpb.OUT / f"sign-in-update-{name}.json", report)
            print(f"sign-in update {name}: passed={report['passed']} {report.get('error', '')}", flush=True)
            return computer if report["passed"] else None

        first = run("first", lambda computer: computer.boot(First, FIRST), new)
        if first is None:
            return 1
        old = first.state, first.volume, first.tpm
        # Two at a time on a hosted runner, which has four CPUs; one start uses one and its TPM another.
        with ThreadPoolExecutor(max(2, min(6, (os.cpu_count() or 4) // 4))) as pool:
            results = list(pool.map(lambda name: run(name, CASES[name], new if name == "no-account" else old),
                                    dict.fromkeys(args.case or CASES)))
    finally:
        build()  # restore the normal artifacts, as tools/test.py does
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
