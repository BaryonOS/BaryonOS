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
- `among-others`: the update on one disk with our partitions in another order, between partitions of other systems.
  No byte outside the update store and the volume changes.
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
  stand-ins for apps before they ran, leaves the network card alone and asks for the recovery key. A wrong key opens
  nothing and changes no byte of the disk. In a second such start the right key and a new password follow; then the
  forgotten password is refused in an ordinary start and the new one opens. Only the request is gone from the update store.
  The same kernel, signed and started as a release, refuses its sign-in service the TPM.
- `forgotten`: the same from the sign-in page, on one disk as the installer makes it. "Forgot your password?" and
  "Start Recovery" write the request and restart; the recovery key gives a new password and the start after it is an
  ordinary one. Only the block of the request changes in the update store. Before that nobody else can ask, also not
  with a word in a register, in an open session or in a recovery start; with a damaged header, or on a disk that
  refuses the write or the flush, the page says that it could not ask and an ordinary start follows. The power goes
  during the write: the start after it is a whole one.
- `locked-out`: a TPM that takes two wrong passwords and then none for two hours. The third one, the right password,
  is refused with the reason, and the page names 120 minutes (`locked-out.ppm`, for a person to look at).
- `idle-lock`: nobody touches the open desktop. It locks by itself five minutes after the last key, not five minutes
  after the sign-in, and only the password opens it again. The desktop
  shows the name of a document before that, and has it nowhere in its memory after the lock.
- `unsigned`: another loader starts the same kernel without the signed start. The right password opens nothing. The
  signed start afterwards opens with it.
- `ended`, `settings-ended`, `unreadable` and `silent`: the desktop of release 3 is healthy, but its sign-in service
  ends again and again, loses the settings service after it read the accounts, cannot read them, or gets no answer of
  the TPM. The kernel then does not confirm the release.
- `no-page`: everything works, but the kernel never sees that a page was drawn. It does not confirm the release and
  restarts by itself. After three such starts release 1 is back and the password opens.
- `late-page`: everything works, but the kernel sees the page only a minute later, as on a slow computer. Until then the
  release does not wait for a sign-in. Afterwards it does, and a sign-in confirms it.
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
import hashlib
import itertools
import os
import re
import shutil
import struct
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from common import BUILD, TARGET, environment, firmware, save_json, source_hash
from evidence_paths import report_error
import hw_inventory_image as esp_image
import install_disk
import run_disk_layouts as layouts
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
WIPED = b"WINDOW:SIGN_IN:BLOCK_WIPED_AT_END"
OTHER_START = b"TPMCRB:SIGN_IN:OTHER_START"
RECOVERY_START = b"TPMCRB:SIGN_IN:RECOVERY_START"
DESKTOP = b"WINDOW:SIGN_IN:PAGE:%020d" % rsi.DESKTOP
RECORDS = b"O2STATE03"  # services/keyring/src/o2/records.rs
READ = 3  # `OP_READ` in sdk/examples/settings-volume/src/records.rs
RENEW, RECOVER = 10, 11  # services/auth/src/wire.rs
INVALID, REFUSES, AGAIN = 1, 5, 8  # the answers of ASK_RECOVERY in the kernel, without their sign
NEW = "public test words 3"  # TEST password of this runner only
# The first start makes the second copy of the release, so later ones find two good slots.
FIRST = [rpb.EMPTY_B, rpb.COPIED_B, *rpb.FLOOR_1]
RELEASE = [*rpb.FLOOR_1]
SECOND = [rpb.LOST_A, rpb.COPIED_A, *rpb.FLOOR_1[:2], "BOOT:SLOT:B:VERSION:1"]
EXHAUSTED = "BOOT:TRIAL:EXHAUSTED:3"
REFUSED = ["BOOT:TRIAL:REFUSED:3", *rpb.FLOOR_1]
ENVIRONMENT = [rpb.EMPTY_R1, "BOOT:RECOVERY:REQUESTED", "BOOT:MODE:RECOVERY:SLOT:0:VERSION:2"]
RECOVERS = [rpb.LOST_A, rpb.LOST_B, rpb.EMPTY_R1, *rpb.FLOOR_1[:2], "BOOT:FAIL:NO_VALID_SLOT",
            "BOOT:MODE:RECOVERY:SLOT:0:VERSION:2"]
# `LOCKED` and `Cause::TpmLockout` in services/auth/src/wire.rs.
LOCKED, TPM_LOCKOUT = 3, 5
# `rsi.ANSWERS` holds for every TPM of this process, so one machine at a time may silence its own.
SILENCE = threading.Lock()
IDLE_LOCK = 300  # seconds: the default of `lock_minutes` in sdk/settings-core
DAMAGED = [rpb.LOST_B, rpb.COPIED_B, *rpb.FLOOR_1]


class First(rsi.First):
    """Makes the account. The runner remembers the recovery key, as its person would on paper."""
    paper = None

    def finish(self, key):
        type(self).paper = key.replace("-", "")
        yield from super().finish(key)


class Final(rsi.Second):
    """A wrong password, the right one, a lock and the right one again."""


class SignIn(rsi.Second):
    def steps(self):
        yield from self.form()
        yield from self.enter()
        yield lambda: self.waited(2)
        self.gone(rsi.SECRET)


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
        # What a derivation left in memory (#2401) must be gone by then.
        if WIPED not in self.serial.split(self.ends)[0]:
            raise RuntimeError("the computer ended before the memory for passwords was wiped")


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


def right_environment(serial: bytes) -> None:
    left_out = re.findall(rb"RECOVERY:APP_LEFT_OUT:0*(\d+)\r?\n", serial)
    if left_out != [b"3", b"7"] or OTHER_START in serial:
        raise RuntimeError(f"another recovery environment: apps {left_out}")
    # `P_RECOVERY`, read by the kernel, and an answer of the TPM to the sign-in service.
    if RECOVERY_START not in serial:
        raise RuntimeError("the recovery environment has no TPM")
    if cards(serial) != {b"0"}:
        raise RuntimeError("the kernel uses the network card")


def other_key() -> str:
    """A recovery key without a typing error that opens nothing: `RecoveryKey::encode` of zeros."""
    coded = bytes(16) + hashlib.sha256(b"baryon-rk-check-v1" + bytes(16)).digest()[:4]
    number = int.from_bytes(coded, "big")
    return "".join("0123456789ABCDEFGHJKMNPQRSTVWXYZ"[number >> 5 * at & 31] for at in reversed(range(32)))


class Environment(rsi.Look):
    """The recovery environment asks for the recovery key after the lock page. A wrong key opens nothing; Shut down ends it."""
    ends, card = b"POWER:S5:WRITE", True

    def steps(self):
        yield self.at(rsi.LOCK)
        self.press("ret")
        yield self.at(rsi.RECOVERY_COPY)
        yield from self.look("the recovery environment asks for the key", 5)
        self.type(other_key())
        self.press("ret")
        yield from self.look("a wrong recovery key", 4)
        self.told(rsi.VERIFY, rsi.DENIED)
        # The wait after a wrong key, in which the button for the key is no control.
        yield lambda: self.waited(40)
        if self.page != rsi.RECOVERY_COPY:
            raise RuntimeError(f"page {self.page} after a wrong recovery key")
        right_environment(self.serial)
        self.gone(other_key())
        for _ in range(12):  # seven groups, the button, both for the keyboard and Restart come first
            self.press("tab")
        self.note("asks to shut down")
        self.press("ret")
        yield lambda: self.ends in self.serial


class Renews(rsi.Look):
    """The recovery key opens the way to a new password. Restart ends the start."""
    ends, card, account = b"POWER:RESET:WRITE", True, First

    def keyboard(self):
        yield from ()

    def steps(self):
        yield self.at(rsi.LOCK)
        self.press("ret")
        yield self.at(rsi.RECOVERY_COPY)
        yield lambda: self.waited(5)
        yield from self.keyboard()
        self.type(self.account.paper)
        self.press("ret")
        yield lambda: self.page == rsi.PASSWORD or self.waited(60)
        yield from self.look("the recovery key is right", 2)
        if self.page != rsi.PASSWORD:
            raise RuntimeError(f"page {self.page} after the recovery key")
        self.gone(self.account.paper)
        self.type(NEW)
        self.press("tab")
        self.type(NEW)
        self.press("ret")
        yield lambda: self.page == rsi.AUTH or self.waited(120)
        yield from self.look("the new password counts", 2)
        if self.page != rsi.AUTH:
            raise RuntimeError(f"page {self.page} after the new password")
        self.told(RENEW, 0)
        right_environment(self.serial)
        self.gone(self.account.paper, NEW)
        self.press("tab")
        self.note("asks to restart")
        self.press("ret")
        yield lambda: self.ends in self.serial


class RenewsOnAzerty(Renews):
    """The person sits at a French keyboard and chooses it beside the recovery key. The start after it has the
    layout of the settings again, because a recovery start saves nothing."""
    places = rsi.AZERTY

    def keyboard(self):
        for _ in range(10):  # seven groups, the button and the screen keyboard come first
            self.press("tab")
        self.press("ret")
        yield self.at(rsi.KEYS)
        yield from self.look("the keyboard page beside the recovery key", 2)
        self.press("f")
        self.press("ret")
        self.press("ret")
        yield self.at(rsi.RECOVERY_COPY)
        yield from self.look("the recovery key on another layout", 2)


class AfterReset(rsi.Look):
    """An ordinary start: the forgotten password is refused and the new one opens."""
    card = True

    def steps(self):
        yield from self.form()
        self.type(rsi.SECRET)
        self.press("ret")
        yield from self.look("the forgotten password", 10)
        self.told(rsi.VERIFY, rsi.DENIED)
        if self.page != rsi.AUTH:
            raise RuntimeError(f"page {self.page} after the forgotten password")
        self.note("forgotten password refused")
        yield lambda: self.waited(5)
        self.type(NEW)
        self.press("ret")
        yield lambda: self.page == rsi.DESKTOP or self.waited(60)
        if self.page != rsi.DESKTOP:
            raise RuntimeError(f"page {self.page} after the new password")
        self.note("desktop")
        yield lambda: self.waited(2)
        self.gone(rsi.SECRET, NEW)
        self.erased()
        if b"1" not in cards(self.serial):
            raise RuntimeError("the kernel does not use the network card")


class OwnFirst(First):
    """The account on the one disk, with its own recovery key."""


class OtherFirst(First):
    """The account between other partitions. The class holds the recovery key, and the cases run side by side."""


class OwnRenews(Renews):
    account = OwnFirst

    def steps(self):
        yield self.at(rsi.LOCK)
        yield from asks(self, OTHER=REFUSES, INIT=REFUSES, WORDS=INVALID, RIGHT=REFUSES)
        yield from super().steps()


def asks(person, **answers):
    """The kernel makes the four calls itself; see `probe` in kernel/src/m2/m3/volume_recovery_request.rs."""
    found = lambda: {name.decode(): int(code) for name, code in
                     re.findall(rb"SIGN_IN:ASK:([A-Z]+):0*(\d+)\r?\n", person.serial)}
    seen = person.serial.count(b"SIGN_IN:ASK:RIGHT:")
    person.order(rsi.ASK)
    yield lambda: person.serial.count(b"SIGN_IN:ASK:RIGHT:") == seen + 1
    if found() != answers:
        raise RuntimeError(f"the kernel answered {found()}, not {answers}")
    person.note(f"asked by the kernel: {answers}")


class Forgets(rsi.Look):
    """Asks for a recovery start on the sign-in page."""
    ends, held = b"POWER:RESET:WRITE", True

    def steps(self):
        yield from self.form()
        yield lambda: self.waited(3)
        # The eye, Unlock, another user and the screen keyboard come first.
        for _ in range(5):
            self.press("tab")
        self.press("ret")
        yield from self.look("forgot the password", 3)
        self.before()
        self.press("ret")
        yield from self.after()

    def before(self):
        pass

    def after(self):
        yield lambda: self.ends in self.serial


class InVain(Forgets):
    """The disk does not take it. The page says so, and the person restarts."""
    held = False

    def after(self):
        yield lambda: self.replied() or self.waited(60)
        yield from self.look("it could not be asked", 3)
        self.told(RECOVER, rsi.UNAVAILABLE)
        # Not for another reason: the disk did this many steps.
        if (steps := self.serial.count(b"WINDOW:SIGN_IN:ASK:STEP")) != self.steps_done:
            raise RuntimeError(f"the disk did {steps} steps, not {self.steps_done}")
        self.repair()
        if self.page != rsi.AUTH or self.ends in self.serial:
            raise RuntimeError("the page or the computer went on without a request")
        self.press("tab")
        self.press("tab")
        self.note("asks to restart")
        self.press("ret")
        yield lambda: self.ends in self.serial

    def repair(self):
        pass

    def replied(self):
        return re.search(rb"REPLY_STATUS:0*%d\r?\n" % (rsi.UNAVAILABLE + 256 * RECOVER), self.serial)


class DamagedHeader(InVain):
    """The first sector of the store changes while the computer runs."""
    steps_done = 1

    def before(self):
        at = self.store * 512
        with (self.run_dir / "disk.img").open("r+b") as disk:
            disk.seek(at)
            self.header = disk.read(512)
            disk.seek(at)
            disk.write(bytes([self.header[0] ^ 1]) + self.header[1:])

    def repair(self):
        with (self.run_dir / "disk.img").open("r+b") as disk:
            disk.seek(self.store * 512)
            disk.write(self.header)


class RefusedWrite(InVain):
    steps_done = 2
    fault = "inject-error.0.event=write_aio,inject-error.0.errno=5,inject-error.0.sector={request}"


class RefusedFlush(InVain):
    """The block is there afterwards, but the disk never said that it keeps it. So the next start may be either."""
    fault = ("set-state.0.event=write_aio,set-state.0.state=1,set-state.0.new_state=2,"
             "inject-error.0.event=flush_to_disk,inject-error.0.errno=5,inject-error.0.state=2,inject-error.0.once=on")
    held, steps_done = None, 3


class CutAsking(Forgets, PowerCut):
    """The power goes while the disk has the write."""
    held = None

    def before(self):
        self.order(rsi.CUT_ASKING)

    def after(self):
        yield lambda: b"WINDOW:SIGN_IN:CUT" in self.serial
        self.cut()


class SignedIn(rsi.Look):
    """In an open session nobody asks; after a lock the person can again."""
    held = True

    def steps(self):
        yield from self.form()
        yield from self.enter()
        yield from asks(self, OTHER=REFUSES, INIT=REFUSES, WORDS=INVALID, RIGHT=REFUSES)
        self.gone(rsi.SECRET)
        self.order(rsi.LOCK_NOW)
        yield lambda: b"WINDOW:SIGN_IN:EPOCH_RAISED" in self.serial
        yield from asks(self, OTHER=REFUSES, INIT=REFUSES, WORDS=INVALID, RIGHT=AGAIN)
        # Header, block, write, flush and block again.
        yield lambda: self.serial.count(b"WINDOW:SIGN_IN:ASK:STEP") == 5
        self.note("the disk holds the request")


class InTrial(rsi.Look):
    """In the trial of an update nobody asks, also not after the kernel confirmed it."""

    def steps(self):
        yield lambda: WAITING in self.serial
        yield from asks(self, OTHER=REFUSES, INIT=REFUSES, WORDS=INVALID, RIGHT=REFUSES)
        yield from self.form()
        self.type(NEW)
        self.press("ret")
        yield lambda: CONFIRMED in self.serial
        self.order(rsi.LOCK_NOW)
        yield lambda: b"WINDOW:SIGN_IN:EPOCH_RAISED" in self.serial
        yield from asks(self, OTHER=REFUSES, INIT=REFUSES, WORDS=INVALID, RIGHT=REFUSES)


class Misplaced(PowerCut):
    """The recovery environment started as an ordinary release: its kernel refuses the TPM."""

    def steps(self):
        yield lambda: OTHER_START in self.serial
        if RECOVERY_START in self.serial:
            raise RuntimeError("the recovery environment has the TPM in an ordinary start")
        self.cut()


class LockedOut(rsi.Second):
    def steps(self):
        yield from self.form()
        for number, (password, status) in enumerate((
                (rsi.WRONG, 1), (rsi.WRONG, 1), (rsi.SECRET, LOCKED + 65536 * TPM_LOCKOUT)), 1):
            self.type(password)
            self.press("ret")
            reply = b"SIGN_IN:REPLY_STATUS:%020d" % (status + 256 * rsi.VERIFY)
            yield lambda: self.serial.count(reply) == (number if status == 1 else 1)
            # The service lets a person wait after a wrong password.
            yield lambda: self.waited(8)
        if self.page != rsi.AUTH:
            raise RuntimeError(f"page {self.page} while the TPM is locked out")
        self.qmp.command("screendump", {"filename": str(self.run_dir.resolve() / "locked-out.ppm")})
        self.note("locked out")
        self.gone(rsi.SECRET, rsi.WRONG)


def desktop_memory(memory: bytes) -> bytes:
    """Every page that the program of the desktop can write, in the order of its addresses. Its code starts at
    0x41000000 and it has more than 1 MiB of data at 0x40100000; no other program has both."""
    def entries(table: int) -> tuple:
        return struct.unpack_from("<512Q", memory, table) if table + 4096 <= len(memory) else (0,) * 512

    def user(entry: int) -> int | None:
        """The page or table that a user program reaches here."""
        return entry & 0xffffffffff000 if entry & 5 == 5 else None

    found = {}
    for root in range(0, len(memory) - 4095, 4096):
        directories = user(struct.unpack_from("<Q", memory, root)[0])
        tables = user(entries(directories)[1]) if directories is not None else None
        pages = entries(tables) if tables is not None else (0,) * 512
        if user(pages[8]) is None or (data := user(pages[0])) is None or any(x & 7 != 7 for x in entries(data)[256:]):
            continue
        found[tables] = root
    if len(found) != 1:
        raise RuntimeError(f"{len(found)} programs look like the desktop")

    def writable(table: int, level: int):
        for entry in entries(table)[:256 if level == 4 else 512]:
            if (page := user(entry)) is None or not entry & 2:
                continue
            if level == 1:
                yield memory[page:page + 4096]
            elif entry & 0x80:
                yield memory[page:page + (4096 << 9 * (level - 1))]
            else:
                yield from writable(page, level - 1)
    return b"".join(writable(*found.values(), 4))


class LeftAlone(rsi.Second):
    """The settings hold the default: five minutes without a key or the mouse. The desktop shows the name of a
    saved document. Files keeps its document through a lock, but the desktop keeps no name."""
    NAME = "violetharbour"

    def steps(self):
        yield from self.form()
        yield from self.enter()
        # A new document, its text, its name and the save of both.
        for keys in (["ret"], "words", ["f2"], ["ctrl", "a"], self.NAME, ["ret"], ["ctrl", "s"]):
            yield lambda: self.waited(3)
            self.type(keys) if isinstance(keys, str) else self.press(*keys)
        yield lambda: b"SAVE:ACK:" in self.serial
        yield lambda: self.waited(3)
        self.press("meta_l", "d")
        yield from self.again()

    def named(self) -> bool:
        return self.NAME.encode() in desktop_memory(rsi.guest_memory(self.pid))

    def lock(self):
        yield lambda: self.waited(30)
        # Without this the search after the lock proves nothing.
        if not self.named():
            raise RuntimeError("the desktop has no name of the document")
        self.note("the desktop has the name")
        last = time.monotonic()
        self.press("shift")
        yield lambda: self.page == rsi.LOCK or time.monotonic() - last > 330
        after = time.monotonic() - last
        if self.page != rsi.LOCK or after < IDLE_LOCK:
            raise RuntimeError(f"page {self.page}, {after:.0f} seconds after the last key")
        yield lambda: self.waited(2)
        if self.named():
            raise RuntimeError("the desktop still has the name of the document after the lock")
        self.note("no name after the lock")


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


class LatePage(Confirms):
    """The page comes long after the services work, and before the 120 seconds of the kernel are over."""

    def steps(self):
        yield self.at(rsi.LOCK)
        rsi.guest_memory(self.pid, rsi.NO_PAGE)
        yield lambda: b"WINDOW:SIGN_IN:NO_PAGE" in self.serial
        yield lambda: self.waited(60)
        if WAITING in self.serial:
            raise RuntimeError("the release waited for a sign-in before its page was there")
        self.note("no page for a minute")
        rsi.guest_memory(self.pid, rsi.LATE_PAGE)
        yield from super().steps()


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

    def machine(self, directory, qemu, roms, control, person) -> list[str]:
        return rsd.machine(directory, self.state, self.volume, qemu, roms, control)

    def keep(self, directory) -> None:
        self.state = (directory / "store.img").read_bytes(), (directory / "OVMF_VARS.fd").read_bytes()
        self.volume = (directory / "volume.img").read_bytes()
        (directory / "store.img").unlink()  # 385 MiB for each start; `state` has the same bytes.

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
            command = self.machine(directory, qemu, roms, control, person)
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
        self.keep(directory)
        result["usb"] = [line.decode() for line in re.findall(rb"^USB:(STARTED|OFF|UNAVAILABLE.*?)\r?$", desktop, re.M)]
        result["no_ps2"] = b"PS2:ABSENT" in desktop.splitlines()
        result["power"] = [line.decode() for line in re.findall(rb"^(POWER:(?:RESET|S5):WRITE)\r?$", desktop, re.M)]
        facts = self.facts()
        result["tpm_failed_attempts"] = facts["lockout_counter"]
        result["confirmed"] = facts["confirm"].get("value") is not None
        return result


class OneDisk(Computer):
    """The firmware volume, the update store and the volume on one disk, as the installer makes it."""

    def __init__(self, name, report, kept, options):
        super().__init__(name, report, kept, options)
        store = bytearray(self.state[0])
        rpb.place(store, "recovery-0", "d5")
        self.state = bytes(store), self.state[1]
        self.disk = rpb.OUT / f"{name}-disk.img"
        install_disk.write(self.disk, self.state[0], esp_image.installation_image(rpb.OUT / "esp-desktop"), install_disk.SIZE)
        self.parts = install_disk.check(self.disk, self.state[0])
        self.volume = self.part("data")

    def part(self, name) -> bytes:
        first, count = self.parts[name]
        with self.disk.open("rb") as disk:
            disk.seek(first * 512)
            return disk.read(count * 512)

    def machine(self, directory, qemu, roms, control, person) -> list[str]:
        command = rsd.machine(directory, self.state, "empty", qemu, roms, control)
        for name in ("store.img", "volume.img"):
            (directory / name).unlink()
        shutil.copyfile(self.disk, directory / "disk.img")
        with (directory / "disk.img").open("r+b") as disk:
            disk.seek(self.parts["store"][0] * 512)
            disk.write(self.state[0])
        # The disk takes the place of the volume; the two other disks go.
        for own in ("file=fat:esp", "file=store.img", "drive=store,"):
            at = next(at for at, word in enumerate(command) if own in word)
            del command[at - 1:at + 1]
        store = person.store = self.parts["store"][0]
        at = next(at for at, word in enumerate(command) if "file=volume.img" in word)
        command[at] = "if=none,id=volume,format=raw,cache=writeback,file=disk.img"
        if fault := getattr(person, "fault", None):
            words = fault.format(request=store + rpb.disk.RECOVERY_REQUEST).split(",")
            command[at] = ",".join(["if=none,id=volume,format=raw,cache=writeback,werror=report,rerror=report",
                                    "file.driver=blkdebug,file.image.driver=file,file.image.filename=disk.img",
                                    *(f"file.{word}" for word in words)])
        command[at + 2] += ",bootindex=0"
        return command

    def keep(self, directory) -> None:
        self.disk = directory / "disk.img"
        self.state = self.part("store"), (directory / "OVMF_VARS.fd").read_bytes()
        self.volume = self.part("data")


class AmongOthers(OneDisk):
    """That disk with our partitions in another order, between partitions of other systems."""

    def __init__(self, name, report, kept, options):
        super().__init__(name, report, kept, options)
        self.parts = layouts.spread(self.disk)

    def others(self) -> str:
        """The digest of all bytes but those of the update store and the volume."""
        return layouts.outside(self.disk, *sorted((self.parts["store"], self.parts["data"])))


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


def late_page(computer: Computer) -> None:
    computer.update()
    result = computer.boot(LatePage, [*rpb.INSTALLED, *rpb.trial(2, 1)], attempt(1, WAITS, "CONFIRMED"))
    expect("the confirmation in the TPM", result["confirmed"], True)
    computer.boot(SignIn, [rpb.RETIRED, *rpb.final(2)])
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
    settled = requested(computer)
    result = computer.boot(Asked, ENVIRONMENT, runs=False)
    expect("the end of the start", result["power"], [Asked.ends.decode()])
    expect("changed sectors of the update store", changes(settled, computer.state[0]), [])


def requested(computer: Computer) -> bytes:
    """Asks for a recovery start, as a person will do from the sign-in page; returns the update store without that."""
    disk = rpb.disk
    store = bytearray(computer.state[0])
    settled, at = bytes(store), disk.RECOVERY_REQUEST * disk.SECTOR
    store[at:at + disk.SECTOR] = disk.recovery_request(disk.parse_header(settled[:disk.SECTOR])["generation"])
    computer.state = bytes(store), computer.state[1]
    return settled


def recovery(computer: Computer) -> None:
    store = bytearray(computer.state[0])
    rpb.place(store, "recovery-0", "d5")
    computer.state = bytes(store), computer.state[1]
    volume = computer.volume
    for person in (Environment, RenewsOnAzerty):
        settled = requested(computer)
        result = computer.boot(person, ENVIRONMENT, runs=False)
        expect("the end of the start", result["power"], [person.ends.decode()])
        expect("changed sectors of the update store", changes(settled, computer.state[0]), [])
        # Only a new password writes.
        expect("a changed volume", computer.volume != volume, person is RenewsOnAzerty)
    computer.boot(AfterReset, RELEASE)
    store = bytearray(computer.state[0])
    rpb.place(store, "A", "d6")
    computer.state = bytes(store), computer.state[1]
    computer.boot(Misplaced, RELEASE)


def forgotten(computer: OneDisk) -> None:
    computer.boot(OwnFirst, FIRST)
    settled, request = computer.state[0], rpb.disk.RECOVERY_REQUEST
    for person in (SignedIn, DamagedHeader, RefusedWrite, RefusedFlush, CutAsking, Forgets):
        result = computer.boot(person, RELEASE, runs=person is SignedIn)
        if person is not SignedIn and not issubclass(person, PowerCut):
            expect("the end of the start", result["power"], [person.ends.decode()])
        changed = changes(settled, computer.state[0])
        if changed not in {None: ([], [request]), True: ([request],), False: ([],)}[person.held]:
            raise ValueError(f"{person.__name__}: the update store changed in sectors {changed}")
        if person is not Forgets and changed:
            # Nobody knows it, so the next start is the recovery environment. It offers an ordinary start.
            result["asked_all_the_same"] = True
            expect("the end of the start", computer.boot(Environment, ENVIRONMENT, runs=False)["power"],
                   [Environment.ends.decode()])
            expect("changed sectors of the update store", changes(settled, computer.state[0]), [])
    expect("the end of the start", computer.boot(OwnRenews, ENVIRONMENT, runs=False)["power"], [Renews.ends.decode()])
    expect("changed sectors of the update store", changes(settled, computer.state[0]), [])
    computer.boot(AfterReset, RELEASE)
    computer.update()
    computer.boot(InTrial, [*rpb.INSTALLED, *rpb.trial(2, 1)], attempt(1, WAITS, "CONFIRMED"))


def among_others(computer: AmongOthers) -> None:
    before = computer.others()
    computer.boot(OtherFirst, FIRST)
    update(computer)
    expect("the bytes outside our partitions", computer.others(), before)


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


def locked_out(computer: Computer) -> None:
    tpm_seed.seed(*run_tpm.swtpm(), computer.tpm, "few-attempts")
    expect("failed attempts in the TPM", computer.boot(LockedOut, RELEASE)["tpm_failed_attempts"], 2)


def idle_lock(computer: Computer) -> None:
    *options, timeout = computer.options
    computer.options = *options, timeout + IDLE_LOCK
    computer.boot(LeftAlone, RELEASE)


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
         "both-damaged": both_damaged, "asked": asked, "recovery": recovery, "forgotten": forgotten, "among-others": among_others,
         "locked-out": locked_out, "idle-lock": idle_lock,
         "unsigned": unsigned, "no-account": no_account,
         "ended": refused(Ended), "settings-ended": refused(SettingsEnded), "unreadable": refused(Unreadable), "silent": refused(Silent),
         "no-page": no_page, "late-page": late_page, "cut": cut, "tpm-lost": lost(TpmLost), "store-lost": lost(StoreLost),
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
            try:
                computer = {"forgotten": OneDisk, "among-others": AmongOthers}.get(name, Computer)(name, report, kept, options)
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
            results = list(pool.map(lambda name: bool(run(name, CASES[name], new if name in ("no-account", "forgotten", "among-others") else old)),
                                    dict.fromkeys(args.case or CASES)))
    finally:
        build()  # restore the normal artifacts, as tools/test.py does
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
