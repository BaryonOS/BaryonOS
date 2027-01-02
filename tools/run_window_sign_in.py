#!/usr/bin/env python3
"""The first account and the sign-in on the signed desktop (issue 1741, part 3).

TEST profile `test-window-session-sign-in`, started by `signed-desktop-test` on a disposable swtpm and an empty
volume. Boot 1 makes the first account, copies the recovery key from the screen's memory as a person copies it from
the screen, and reaches the desktop, where it changes the place and the time of the clock. Boot 2 refuses a wrong password, opens with the right one, locks and unlocks.

The recovery key is read from the memory of the QEMU process, never through a file. It is in no report, log or
exception. After use the runner looks for it, and for the password, in the memory of the guest. This profile opens no
keys, and nothing here shows encrypted files. TEST keys and disposable images only; no network device."""
from __future__ import annotations
import argparse
import contextlib
import hashlib
import json
import os
import re
import shutil
import socket
import sys
import struct
import threading
import time
from pathlib import Path

from common import BUILD, TARGET, environment, firmware, save_json, source_hash
from evidence_paths import report_error
import run_product_boot as rpb
import run_signed_desktop as rsd
import run_tpm
import run_window_session_net as net
import tpm_seed
import volume_disk

FEATURE = "test-window-session-sign-in"
# `Page` in sdk/examples/window-session/src/shell.rs.
LOCK, USERS, AUTH, UNLOCKING, DESKTOP = range(5)
SETTINGS, LAUNCHER = 6, 15
WELCOME, LANGUAGE, NAME, PASSWORD, STORAGE, SUMMARY = range(9, 15)
RECOVERY_KEY, RECOVERY_COPY, PLACE, CHECK, TIME = range(18, 23)
KEYS, TRY_KEYS = 23, 24
SHELL = re.compile(rb"^WINDOW:SIGN_IN:PAGE:0*(\d+)\r?$", re.M)
APP_START = re.compile(rb"^WINDOW:APP_START_PID:\d+\r?$", re.M)
LOCKED_NOW = b"WINDOW:SIGN_IN:LOCKED"
SYMBOL = rb"[0-9A-HJKMNP-TV-Z]"
RECOVERY = re.compile(SYMBOL + rb"{4}(?:-" + SYMBOL + rb"{4}){7}")
MEMORY = 256 << 20
ORDER = b"TEST:SIGN_IN:ORDER:HERE:"
VERIFY, ENROL, LIST, CONFIRM = 2, 6, 7, 8  # operations in services/auth/src/wire.rs
DENIED, THROTTLED, LOCKED, UNAVAILABLE = 1, 2, 3, 4  # statuses there, without their sign
TRIAL_START, NO_TPM, TPM_SILENT, NOT_APPROVED, TPM_LOCKOUT, DISK, NO_RANDOM, NEWER, LITTLE_MEMORY = 1, 2, 3, 4, 5, 7, 8, 9, 11  # `Cause` there
WRITTEN = 4 + 256  # `OP_WRITE` in sdk/examples/settings-volume/src/records.rs, with the last part of the records
DEFINE_EPOCH = 4  # `Op::DefineEpoch` in drivers/tpm-crb/src/o2.rs
END, LOCK_NOW, END_IN_SAVE, END_STORE, SCREEN_END, CUT, CUT_TPM, CUT_ANSWERED, NO_PAGE, ASK, CUT_ASKING, LATE_PAGE, READER_END, READER_BARE, FIND_TEXT = range(1, 16)  # orders to the kernel; with 256 * operation: while AUTH handles that request
# Two of the 16 pages stay free.
STACK = 56 << 10
SECRET, WRONG = "public test words 1", "public test words 2"  # TEST passwords of this runner only
LATE, AFTER = "late words", "words of later"
# The keys of a character where they are not the key of that name on a US keyboard.
US = {" ": ("spc",)}
AZERTY = {" ": ("spc",), "a": ("q",), "q": ("a",), "z": ("w",), "w": ("z",), "m": ("semicolon",),
          "#": ("alt_r", "3"), "é": ("2",), "à": ("0",), "ç": ("9",), "@": ("alt_r", "0"), "€": ("alt_r", "e"),
          "^": ("bracket_left",), **{digit: ("shift", digit) for digit in "0123456789"}}

# German: the letters with two dots have keys of their own.
QWERTZ = {" ": ("spc",), "z": ("y",), "y": ("z",), "#": ("backslash",), "ü": ("bracket_left",), "ö": ("semicolon",),
          "ä": ("apostrophe",), "ß": ("minus",), "@": ("alt_r", "q"), "€": ("alt_r", "e"), "^": ("grave_accent",)}


def guest_memory(pid: int, order: int | None = None, text: bytes = b"", mark: bytes = ORDER,
                 after: int = 0) -> bytes:
    """The RAM of the guest. It stays in this process: a file could outlive the test. `order` goes to `ORDER` in
    kernel/src/m2/m3/window_sign_in.rs, with `text` behind it, or `after` bytes behind another `mark`."""
    for line in Path(f"/proc/{pid}/maps").read_text().splitlines():
        start, end = (int(part, 16) for part in line.split()[0].split("-"))
        # The kernel of the host can join a neighbour to it.
        if end - start >= MEMORY and line.split()[1].startswith("rw"):
            with open(f"/proc/{pid}/mem", "rb" if order is None else "r+b", buffering=0) as memory:
                memory.seek(start)
                data = b""
                while len(data) < end - start and (part := memory.read(end - start - len(data))):
                    data += part
                if order is not None:
                    for match in re.finditer(re.escape(mark), data):
                        if text:
                            memory.seek(start + match.end() + after + 8)
                            memory.write(text)
                        memory.seek(start + match.end() + after)
                        memory.write(order.to_bytes(8, "little"))
                return data
    raise RuntimeError("the memory of the guest was not found")


class Person(net.RelinkFault):
    """Types what a person types. `steps` yields the condition it waits for; see `evidence` for what is kept."""
    reads = True  # The next reader of the screen gets a view.
    steps, tpm, places, secret, volume, layout = None, True, US, SECRET, "empty", "e"

    def __init__(self, run_dir, deadline):
        super().__init__(run_dir, deadline)
        self.done, self.page, self.pid, self.wanted, self.since = False, None, None, None, 0.0
        self.script = self.steps()

    def __call__(self, serial, process):
        if self.done:
            return
        pages = SHELL.findall(serial)
        self.page, self.pid, self.serial = int(pages[-1]) if pages else None, process.pid, serial
        if self.qmp is None:
            if self.page is None:
                return
            self.qmp, self.directory = self.connect(self.run_dir, process, self.deadline)
        try:
            if self.wanted is None or self.wanted():
                self.wanted, self.since = next(self.script), time.monotonic()
        except StopIteration:
            self.done = True

    def waited(self, seconds):
        return time.monotonic() - self.since > seconds

    def at(self, *pages):
        return lambda: self.page in pages

    def press(self, *names):
        keys = [{"type": "qcode", "data": name} for name in names]
        if self.qmp.command("send-key", {"keys": keys, "hold-time": 1}) != {}:
            raise RuntimeError("QEMU refused a key")
        time.sleep(0.12)  # without KVM the guest loses keys at 0.04 s

    def type(self, text):
        for char in text:
            self.press(*self.places.get(char.lower(), (char.lower(),)))

    def note(self, step):
        self.actions.append(dict(step=step, completed_s=round(time.monotonic() - self.started, 3)))

    def evidence(self):
        # Not the QMP trace: it holds every key.
        return dict(kind="QMP send-key; the keys are not kept", actions=list(self.actions), done=self.done)

    def form(self):
        """From the lock page to the password of the only account."""
        if self.page != USERS:
            yield self.at(LOCK)
            self.press("ret")
        # The lock page of an open session asks for the password at once.
        yield self.at(USERS, AUTH)
        if self.page == AUTH:
            return
        yield lambda: self.waited(5)  # until the list of the service is there
        self.press("ret")
        yield self.at(AUTH)

    def enter(self):
        yield self.at(AUTH, DESKTOP)
        while self.page != DESKTOP:
            self.type(self.secret)
            self.press("ret")
            # A refusal before it can leave a wait, in which the form accepts nothing.
            # On the page before the desktop it can be busy for longer.
            yield lambda: self.page == DESKTOP or self.page == AUTH and self.waited(15)
        self.note("desktop")
        yield from self.reader(1)
        yield from self.view(self.reads)

    def view(self, expected):
        """The present reader of the screen got a whole view of it, or none in ten seconds."""
        def seen():
            return b"WINDOW:READER:VIEW" in self.serial.rpartition(b"WINDOW:READER:STARTED")[2]
        yield lambda: seen() or self.waited(10)
        if seen() != expected:
            raise RuntimeError(f"the reader of the screen {'did not get' if expected else 'got'} a view")
        self.note(f"the reader of the screen has a view: {expected}")

    def reader(self, count):
        """The process that reads the screen runs only in an open session (window_reader.rs)."""
        def running():
            return (self.serial.count(b"WINDOW:READER:STARTED")
                    - self.serial.count(b"WINDOW:READER:ENDED"))
        yield lambda: running() == count or self.waited(5)
        if running() != count:
            raise RuntimeError(f"{running()} screen readers instead of {count}")
        self.note(f"screen readers: {count}")


class First(Person):
    zone = 321  # Europe/Brussels in sdk/settings-core/src/zone_table.rs

    def key(self):
        found = {match.group() for match in RECOVERY.finditer(guest_memory(self.pid))}
        if len(found) > 1:
            raise RuntimeError(f"{len(found)} texts look like a recovery key")
        return found.pop().decode() if found else None

    def fill(self):
        """First use, up to the page that makes the account."""
        if self.page != WELCOME:
            yield self.at(LOCK)
            self.press("ret")
        # The empty list of the service opens first use by itself, maybe before Users is drawn.
        yield lambda: self.page == WELCOME or self.waited(60)
        if self.page != WELCOME:
            self.qmp.command("screendump", {"filename": str(self.run_dir.resolve() / "no-first-use.ppm")})
            raise RuntimeError(f"page {self.page} instead of first use")
        for page in (LANGUAGE, PLACE):
            self.press("ret")
            yield self.at(page)
        # The first place for these letters, and then the button for the next page.
        self.type("brus")
        self.press("ret")
        self.press("ret")
        yield self.at(CHECK)
        for _ in range(3):
            self.press("shift", "tab")
        self.press("ret")
        yield self.at(KEYS)
        # To the layout, Enter to choose it and Enter to go on.
        for key in self.layout:
            self.press(key)
        self.press("ret")
        self.press("ret")
        yield self.at(TRY_KEYS)
        self.type("test")
        self.press("ret")
        yield self.at(NAME)
        self.type("test person")
        self.press("ret")
        yield self.at(PASSWORD)
        self.type(self.secret)
        self.press("tab")
        self.type(self.secret)
        for page in (STORAGE, SUMMARY):
            self.press("ret")
            yield self.at(page)

    def ask(self):
        self.press("ret")
        yield self.at(RECOVERY_KEY)
        self.note("asked for an account")

    def steps(self):
        yield from self.fill()
        yield from self.ask()
        while (key := self.key()) is None:
            yield lambda: self.waited(1)
        self.note("recovery key shown")
        yield from self.finish(key)

    def finish(self, key):
        self.press("ret")
        yield self.at(RECOVERY_COPY)
        self.type(key.replace("-", ""))
        self.press("ret")
        yield self.at(LOCK, USERS, AUTH, UNLOCKING, DESKTOP)
        self.note("recovery key confirmed")
        if self.page != DESKTOP:
            yield lambda: self.page == DESKTOP or self.waited(15)
        if self.page != DESKTOP:
            if self.page != AUTH:
                yield from self.form()
            yield from self.enter()
        else:
            self.note("desktop")
        yield lambda: self.waited(2)
        self.place_stored()
        self.gone(key, key.replace("-", ""), self.secret)
        self.erased()

    def place_stored(self):
        """The settings service holds the place that first use chose; defaults would have another flag."""
        shown = int([b"0", *re.findall(rb"^WINDOW:SETTINGS:SHOWN:(\d{20})\r?$", self.serial, re.M)][-1])
        raw = shown.to_bytes(8, "little")
        zone = (raw[1] & 0x7f) >> 1 | (raw[4] & 0x7f) >> 1 << 6
        if raw[7] != 1 or zone != self.zone:
            raise RuntimeError(f"zone {zone} with flags {raw[7]} instead of the chosen place")
        self.note("the chosen place is stored")

    def erased(self):
        """The kernel saw the stacks of the sign-in service and the screen after use, and nothing left on them."""
        if len(set(re.findall(rb"WINDOW:STACK_ERASED:SLOT:0*(\d+)", self.serial))) != 2:
            raise RuntimeError("the kernel did not check both stacks")

    def gone(self, *secrets):
        memory = guest_memory(self.pid)
        if ORDER not in memory:
            raise RuntimeError("this is not the memory of the guest")
        # Adjacent guest bytes can contain other secrets.
        left = [f"{index} at {found.start():#x}"
                for index, secret in enumerate(secrets) for found in re.finditer(re.escape(secret.encode()), memory)]
        if left:
            raise RuntimeError(f"secret texts are still in the memory of the guest: {'; '.join(left)}")
        self.note("no secret text in memory")


class MoreTime(First):
    """Cross the original ten-minute deadline."""
    def steps(self):
        yield from self.fill()
        yield from self.ask()
        while (key := self.key()) is None:
            yield lambda: self.waited(1)
        yield lambda: self.waited(560)
        if self.page != RECOVERY_KEY:
            raise RuntimeError("the recovery page ended before its warning")
        self.press("f3")
        self.note("asked for more time")
        yield lambda: self.waited(80)
        if self.page != RECOVERY_KEY or self.key() != key:
            raise RuntimeError("the same recovery key did not survive the original deadline")
        self.note("same recovery key after the original deadline")
        yield from self.finish(key)


class Second(First):
    def steps(self):
        yield from self.form()
        self.type(WRONG)
        self.press("ret")
        yield lambda: self.waited(6)
        if self.page != AUTH:
            raise RuntimeError(f"page {self.page} after a wrong password")
        self.note("wrong password refused")
        # No lock follows, so nothing else erases it.
        self.gone(WRONG)
        yield from self.enter()
        self.place_stored()
        yield from self.again()

    def again(self):
        """Lock and sign in once more. Once in every start: the kernel locks in its second opening."""
        yield from self.lock()
        self.note("locked")
        yield from self.reader(0)
        yield from self.form()
        self.type(self.secret)
        self.press("ret")
        # The kernel locks once more between the check of init and its call.
        yield lambda: b"WINDOW:SIGN_IN:LOCK_IN_CALL" in self.serial
        yield lambda: self.waited(6)
        if self.page == DESKTOP or b"WINDOW:SIGN_IN:LATE_SESSION_REFUSED" not in self.serial:
            raise RuntimeError("the kernel opened a session of a sign-in from before a lock")
        self.note("sign-in from before a lock refused")
        yield from self.reader(0)
        if self.page != AUTH:
            yield from self.form()
        yield from self.enter()
        yield lambda: self.waited(2)
        self.gone(self.secret, WRONG)
        self.erased()

    def lock(self):
        yield lambda: self.waited(2)
        self.press("meta_l", "l")
        yield self.at(LOCK)


# First use chooses the keyboard. Every later start must read it from disk
# for the same physical keys to enter the test password.
FRENCH = AZERTY, "public test words #1", "f"
GERMAN = QWERTZ, "public test words #1", ("d", "down")  # after Dansk


class FirstOnAzerty(First):
    places, secret, layout = FRENCH


class SecondOnAzerty(Second):
    places, secret, layout = FRENCH


class OtherKeys(First):
    """The account was made on an English keyboard and the person sits at a French one: the layout is chosen on
    the page of the password, before the first try."""
    places = AZERTY

    def steps(self):
        yield from self.form()
        # Before Restart and Shut down.
        for _ in range(3):
            self.press("shift", "tab")
        self.press("ret")
        yield self.at(KEYS)
        self.note("the keyboard page before the sign-in")
        self.press("f")
        self.press("ret")
        self.press("ret")
        yield self.at(AUTH)
        yield from self.enter()
        # Until the choice is saved; the next start uses it.
        yield lambda: self.waited(5)


class KeptKeys(Second):
    """The next start already has the layout that was chosen on the page of the password."""
    places = AZERTY


class KeysInSettings(Second):
    """Another keyboard comes on the computer, and the person chooses its layout in Settings and tries it there."""
    def steps(self):
        yield from self.form()
        yield from self.enter()
        yield lambda: self.waited(5)  # keys while the desktop opens are dropped
        self.press("f3")
        yield lambda: self.waited(2)
        self.type("azerty")
        yield lambda: self.waited(2)
        self.press("ret")
        yield self.at(SETTINGS)
        self.press("ret")
        yield self.at(KEYS)
        self.press("f")
        self.press("ret")
        self.press("ret")
        yield self.at(TRY_KEYS)
        self.places = AZERTY
        self.type("azerty")
        self.press("ret")
        yield self.at(SETTINGS)
        self.note("chosen in Settings")
        yield lambda: self.waited(5)  # until it is stored
        self.press("esc")
        yield self.at(DESKTOP)
        # Super+A is at the A of the new layout. The key that says A on an English one does nothing.
        self.press("meta_l", "a")
        yield lambda: self.waited(2)
        if self.page != DESKTOP:
            raise RuntimeError("a shortcut still goes by the place of the key")
        self.press("meta_l", "q")
        yield self.at(LAUNCHER)
        self.press("esc")
        yield self.at(DESKTOP)
        self.note("a shortcut follows the letter")
        yield from self.lock()
        yield from self.form()
        yield from self.enter()


class AfterPreview(Second):
    """Long after the last day of any preview: the same disk starts, takes the password and opens the
    desktop, because no date may lock a person out (D-8)."""
    clock = "2099-06-30T12:00:00"


class Reopen(Second):
    """An ended app starts again only while somebody is signed in. A person cannot ask from the lock page, so the
    kernel raises its epoch behind an open desktop: init still takes the session for open, and the kernel must refuse."""
    def starts(self):
        return len(APP_START.findall(self.serial))

    def choose(self):
        self.press("f3")
        yield lambda: self.waited(2)
        self.type("calculator")
        yield lambda: self.waited(2)
        self.press("ret")

    def close(self):
        yield lambda: self.waited(3)
        self.press("alt", "f4")
        yield lambda: self.waited(3)

    def expect(self, count, step):
        yield lambda: self.waited(6)
        if self.starts() != count:
            raise RuntimeError(f"{step}: {self.starts()} starts instead of {count}")
        self.note(step)

    def steps(self):
        yield from self.form()
        yield from self.enter()
        yield lambda: self.waited(3)
        yield from self.choose()
        yield from self.close()
        yield from self.choose()
        yield from self.expect(1, "starts again while signed in")
        yield from self.close()
        guest_memory(self.pid, LOCK_NOW)
        yield lambda: b"WINDOW:SIGN_IN:EPOCH_RAISED" in self.serial
        yield from self.choose()
        yield from self.expect(1, "the kernel starts nothing after its epoch changed")
        yield from self.again()
        yield from self.expect(1, "nothing starts by itself after the next sign-in")
        yield from self.choose()
        yield from self.expect(2, "starts again after the next sign-in")
        yield from self.close()
        locks = self.serial.count(LOCKED_NOW)
        yield from self.choose()
        self.press("meta_l", "l")
        yield lambda: self.page == LOCK and self.serial.count(LOCKED_NOW) > locks
        yield from self.form()
        yield from self.enter()
        yield lambda: self.waited(6)
        if APP_START.search(self.serial.rsplit(LOCKED_NOW, 1)[1]):
            raise RuntimeError("a request from before the lock started an app after it")
        self.note(f"no start after the lock; {self.starts() - 2} just before it")


class Look(First):
    """Shows where a case ends: the pages after a step, for `--case`."""
    def look(self, step, seconds=20):
        yield lambda: self.waited(seconds)
        self.qmp.command("screendump", {"filename": str(self.run_dir.resolve() / f"{step.replace(' ', '-')}.ppm")})
        self.note(f"{step}: page {self.page}")

    def confirm(self):
        """First use up to the typed copy of the key. The next Enter makes the account."""
        yield from self.fill()
        yield from self.ask()
        while (key := self.key()) is None:
            yield lambda: self.waited(1)
        self.press("ret")
        yield self.at(RECOVERY_COPY)
        self.type(key.replace("-", ""))
        return key

    def order(self, number, operation=0, deriving=False):
        guest_memory(self.pid, 256 * operation + number + (deriving << 63))

    def told(self, op, status, cause=0):
        """The last reply to a request `op` of the screen had this status and cause."""
        replies = [divmod(int(reply), 256) for reply in re.findall(rb"SIGN_IN:REPLY_STATUS:0*(\d+)\r?\n", self.serial)]
        codes = [(code, asked >> 8) for asked, code in replies if asked & 255 == op]
        if codes[-1:] != [(status, cause)]:
            raise RuntimeError(f"the replies to {op} had status and cause {codes}, not {status} and {cause} at last")

    def ended(self, count=1):
        return lambda: self.serial.count(b"WINDOW:SIGN_IN:AUTH_ENDED") == count


class EndedMaking(Look):
    def steps(self):
        key = yield from self.confirm()
        self.order(END, CONFIRM)
        self.press("ret")
        yield self.ended()
        yield from self.look("AUTH ended while it made the account")
        self.gone(SECRET, key, key.replace("-", ""))


class EndedShown(Look):
    def steps(self):
        yield from self.fill()
        yield from self.ask()
        while (key := self.key()) is None:
            yield lambda: self.waited(1)
        self.order(END)
        yield self.ended()
        yield from self.look("AUTH ended after it showed the recovery key")
        self.gone(SECRET, key, key.replace("-", ""))


class EndedSaving(Look):
    """AUTH ends when it has just sent the last part of the records of the new account."""
    def steps(self):
        key = yield from self.confirm()
        self.order(END_IN_SAVE, WRITTEN)
        self.press("ret")
        yield self.ended()
        yield from self.look("AUTH ended during the save of the records")
        self.gone(SECRET, key, key.replace("-", ""))


class StoreEnded(EndedSaving):
    """The settings service ends instead: AUTH must not take that for an empty store."""
    def steps(self):
        key = yield from self.confirm()
        self.order(END_STORE, WRITTEN)
        self.press("ret")
        yield lambda: b"WINDOW:SIGN_IN:STORE_ENDED" in self.serial
        # The first list predates the fault. Wait for the next list reply, regardless
        # of its status, within the boot deadline. A save alone can take 105 seconds.
        yield lambda: any(
            int(reply) // 256 % 256 == LIST
            for reply in re.findall(rb"SIGN_IN:REPLY_STATUS:0*(\d+)\r?\n",
                                    self.serial.partition(b"WINDOW:SIGN_IN:STORE_ENDED")[2])
        )
        yield from self.look("the settings service ended during the save of the records", 3)
        if self.page in (WELCOME, LANGUAGE, NAME, PASSWORD):
            raise RuntimeError("a lost store opened first use")
        if b"SIGN_IN:REPLY_STATUS:%020d" % (256 * CONFIRM) in self.serial:
            raise RuntimeError("AUTH confirmed an account that was not saved")
        # The list, which a false account would be in, is not an empty one.
        self.told(LIST, UNAVAILABLE, DISK)
        self.gone(SECRET, key, key.replace("-", ""))


class SlowMaking(Look):
    """The TPM is too slow while AUTH makes the account. The screen says so, no account opens, and a second try works."""
    random = run_tpm.SlowCommands()

    def steps(self):
        key = yield from self.confirm()
        self.random.slow = True
        try:
            self.press("ret")
            yield from self.look("the TPM was too slow for the account", 60)
            if not self.random.spoiled or self.page == DESKTOP:
                raise RuntimeError("the account was made by a TPM that is too slow")
            self.told(CONFIRM, UNAVAILABLE, TPM_SILENT)
            self.gone(SECRET, key, key.replace("-", ""))
        finally:
            self.random.slow = False
        if self.page != USERS:
            raise RuntimeError(f"page {self.page} after an account that was not made")
        self.press("ret")
        yield self.at(WELCOME)
        yield from self.fill()
        yield from self.ask()
        while (again := self.key()) is None:
            yield lambda: self.waited(1)
        if again == key:
            raise RuntimeError("the second try shows the recovery key of the first")
        yield from self.finish(again)


class After(Look):
    """The account was saved whole or not at all; both ways end at a desktop."""
    saved = False

    def steps(self):
        yield self.at(LOCK)
        self.press("ret")
        yield lambda: self.page in (WELCOME, USERS, AUTH) and self.waited(5)
        self.note(f"the next start: page {self.page}")
        if self.saved and self.page == WELCOME:
            raise RuntimeError("the store had the account, and the next start does not")
        yield from First.steps(self) if self.page == WELCOME else self.enter_from_list()

    def enter_from_list(self):
        if self.page != AUTH:
            yield from self.form()
        yield from self.enter()


class EndedOpen(Look):
    deriving = False

    def steps(self):
        yield from self.form()
        self.order(END, VERIFY, self.deriving)
        self.type(WRONG if self.deriving else SECRET)
        self.press("ret")
        yield self.ended()
        yield from self.look("AUTH ended while it checked the password")
        self.gone(SECRET, WRONG)
        if self.page != AUTH:
            yield from self.form()
        yield from self.enter()
        self.order(END)
        yield self.ended(2)
        yield from self.look("AUTH ended with an open session")
        order = re.findall(rb"^(?:WINDOW:SIGN_IN:(AUTH_ENDED|BLOCK_WIPED)|SERVICE:(RESTART_SLOT):0*12)\r?$", self.serial, re.M)
        if [a or b for a, b in order] != [b"AUTH_ENDED", b"BLOCK_WIPED", b"RESTART_SLOT"] * 2:
            raise RuntimeError(f"a service started before its memory was wiped: {order}")
        yield from self.reader(0)
        self.gone(SECRET)
        yield from self.form()
        yield from self.enter()
        yield lambda: self.waited(2)
        self.gone(SECRET)


class EndedDeriving(EndedOpen):
    """The first end comes in the middle of the derivation, with the memory full of what came from the password."""
    deriving = True


class ReaderEnded(Look, Second):
    """The reader of the screen faults: the desktop goes on without it, and the next sign-in starts another."""
    def steps(self):
        yield from self.form()
        yield from self.enter()
        self.order(READER_END)
        yield from self.reader(0)
        yield from self.look("the reader of the screen ended", 5)
        if self.page != DESKTOP:
            raise RuntimeError("the desktop went away with the reader of the screen")
        yield from self.again()


class ReaderBare(Look, Second):
    """A reader of the screen without the right to read asks and gets nothing; the next one gets a view."""
    def steps(self):
        yield from self.form()
        self.order(READER_BARE)
        yield lambda: b"WINDOW:SIGN_IN:READER_WITHOUT_RIGHT" in self.serial
        self.reads = False
        yield from self.enter()
        self.reads = True
        yield from self.again()


SCREEN, READER = (name + bytes(0xff ^ byte for byte in name) for name in (b"SEM1TREE", b"SEM1READ"))


def words(memory, mark, count):
    """The words that a process of an app-trees build keeps behind its mark, or nothing while it does not run."""
    places = [match.end() for match in re.finditer(re.escape(mark), memory)]
    if len(places) > 1:
        raise RuntimeError(f"{mark[:8].decode()} is at {len(places)} places")
    return struct.unpack_from(f"<{count}Q", memory, places[0]) if places else None


class ReaderWindow(Look, Second):
    """With --trees: the reader of the screen reads the window of Sheets. A lock halfway leaves no text of it at
    the screen or the reader, another process in the window gives another tree, and a reader that asks without end stops
    nobody."""
    TEXT, HOLD, FLOOD, SHEETS, COMPOSITOR = "quartzviolinmoss", 1, 2, 4, 4
    AT = ("whole", "window", "generation", "length", "digest", "ended", "half", "asked", "order", "waits", "wakes",
          "too_fast", "took")  # assist.rs

    def reads_now(self):
        memory = guest_memory(self.pid)
        # app_tree.rs: length and digest are the second and third.
        return dict(zip(self.AT, words(memory, READER, len(self.AT)) or [0] * len(self.AT))), (words(memory, SCREEN, 3) or [0] * 3)[1:]

    def tell(self, order):
        guest_memory(self.pid, order, mark=READER, after=8 * self.AT.index("order"))

    def matches(self, tree, screen, after):
        return (tree["length"] and (tree["length"], tree["digest"]) == tuple(screen)
                and tree["window"] == self.SHEETS and tree["generation"] > after)

    def same(self, step, after=0, seconds=60):
        """The reader has the tree that the screen has, of Sheets, and newer than `after`."""
        def seen():
            self.got, screen = self.reads_now()
            return self.matches(self.got, screen, after)
        yield lambda: seen() or self.waited(seconds)
        if not seen():
            raise RuntimeError(f"{step}: the reader has {self.got}, the screen {self.reads_now()[1]}")
        self.note(f"{step}: {self.got}")

    def quiet(self, seconds=32):
        """Nothing changes: the reader says each 10 seconds that it waits, and asks nothing."""
        yield lambda: self.waited(5)
        before, since = self.reads_now()[0], time.monotonic()
        yield lambda: self.waited(seconds)
        after, passed = self.reads_now()[0], time.monotonic() - since
        new = {name: after[name] - before[name] for name in ("whole", "ended", "asked", "waits", "wakes")}
        self.note(f"quiet for {passed:.0f} s: {new}")
        if any(new[name] for name in ("whole", "ended", "asked", "wakes")) or not 2 <= new["waits"] <= passed / 10 + 1:
            raise RuntimeError(f"the reader did not sleep for {passed:.0f} s in which nothing changed: {new}")

    def read_times(self, step, length, *keys):
        """Ticks of 10 ms from the first question of the reader to the whole tree, after each key."""
        ticks = []
        for key in keys:
            before, started = self.reads_now()[0], time.monotonic()
            self.press(key)
            while True:
                now, screen = self.reads_now()
                if (now["whole"] > before["whole"] and now["wakes"] > before["wakes"]
                        and not now["too_fast"] and length(now["length"])
                        and self.matches(now, screen, before["generation"])):
                    break
                if time.monotonic() - started > 60:
                    raise RuntimeError(f"{step}: the tree after a key did not come: {now}")
                yield lambda: True
            ticks.append(now["took"])
        self.note(f"{step}: {now['length']} bytes, ticks {ticks}")

    def measure(self):
        """The same with an ordinary window, a move of the focus, and the largest tree (full_tree.rs)."""
        few = lambda length: 0 < length < 4096
        yield from self.read_times("move of the focus", few, *["down", "up"] * 2)
        yield from self.read_times("letter in an ordinary window", few, *"abcd")
        self.press("esc")
        self.type("ful")
        yield from self.read_times("letter in the fullest window", lambda length: length == 37969, *"labc")
        yield from self.read_times("return to an ordinary window", few, "esc")

    def find(self, step):
        """How often the text is in the writable pages of each process, by slot."""
        before = self.serial.count(b"WINDOW:TEXT:END")
        guest_memory(self.pid, FIND_TEXT, self.TEXT.encode())
        yield lambda: self.serial.count(b"WINDOW:TEXT:END") > before
        part = self.serial.rsplit(b"WINDOW:TEXT:END", 2)[-2]
        self.found = {int(slot): int(count) for slot, count in
                      re.findall(rb"WINDOW:TEXT:SLOT:(\d+)\r?\nWINDOW:TEXT:COUNT:(\d+)", part)}
        everywhere = guest_memory(self.pid).count(self.TEXT.encode())
        self.note(f"{step}: the text by process {self.found}, in all memory {everywhere}")
        # The one that is left is in the order itself. This also finds the kernel, and a text over two pages that lie next to each other.
        if everywhere != sum(self.found.values()) + 1:
            raise RuntimeError(f"{step}: the text is outside the processes, {everywhere} times in all")
        self.found = {slot for slot, count in self.found.items() if count}

    def open(self):
        self.press("f3")
        yield lambda: self.waited(2)
        self.type("sheets")
        yield lambda: self.waited(2)
        self.press("ret")

    def steps(self):
        yield from self.form()
        yield from self.enter()
        yield from self.open()
        yield from self.same("Sheets")
        self.type(self.TEXT)
        self.press("ret")
        # The letters come one by one, each with a tree: wait for the one with all of them.
        yield lambda: self.TEXT.encode() in guest_memory(self.pid).rpartition(SCREEN)[2][:1 << 16] or self.waited(60)
        yield from self.same("with a text", self.got["generation"])
        yield from self.quiet()
        yield from self.measure()
        yield from self.find("with a text")
        if self.COMPOSITOR not in self.found or len(self.found) != 2:
            raise RuntimeError("the search does not find the text in the screen and Sheets alone")
        sheets = self.found - {self.COMPOSITOR}
        self.tell(self.HOLD)
        # It stops in a tree that it did not have yet.
        self.press("down")
        yield lambda: self.reads_now()[0]["half"] or self.waited(30)
        if not self.reads_now()[0]["half"]:
            raise RuntimeError("the reader did not stop halfway")
        # Of a short text the digest tells the text.
        digest = struct.pack("<Q", self.reads_now()[1][1])
        if digest == bytes(8) or digest not in guest_memory(self.pid):
            raise RuntimeError("the search does not find the digest of the tree before the lock")
        yield from self.lock()
        yield from self.reader(0)
        yield from self.find("locked halfway")
        kept = self.found - sheets, self.reads_now()[1], guest_memory(self.pid).count(READER), guest_memory(self.pid).count(digest)
        if kept != (set(), (0, 0), 0, 0):
            raise RuntimeError(f"the screen or the reader kept something of the window: {kept}")
        yield from self.form()
        yield from self.enter()
        yield from self.same("unlocked", self.got["generation"])
        started = self.serial.count(b"WINDOW:APP_START_PID:")
        self.press("alt", "f4")
        yield lambda: self.reads_now()[0]["length"] == 0 or self.waited(30)
        yield from self.open()
        yield from self.same("another process in the window", self.got["generation"])
        if self.serial.count(b"WINDOW:APP_START_PID:") == started:
            raise RuntimeError("Sheets is still the same process")
        self.tell(self.FLOOD)
        # It sees the order when it wakes.
        self.press("down")
        yield lambda: self.waited(3)
        before = self.reads_now()
        self.type("a")
        yield lambda: self.reads_now()[1] not in (before[1], (0, 0)) or self.waited(15)
        now = self.reads_now()
        asked = now[0]["asked"] - before[0]["asked"]
        self.note(f"{asked} questions without waiting in {time.monotonic() - self.since:.1f} s")
        if asked < 200:
            raise RuntimeError("the reader did not ask without end")
        if now[1] in (before[1], (0, 0)):
            raise RuntimeError("the window did not change while the reader asked without end")
        self.tell(0)
        yield from self.same("after the flood", self.got["generation"])


class ScreenEnded(Look):
    """The screen ends while AUTH checks the password: the new one is not signed in by the answer. Then it ends with
    an open session: the new one opens with the first right password."""
    def steps(self):
        yield from self.form()
        self.order(SCREEN_END, VERIFY)
        self.type(SECRET)
        self.press("ret")
        yield lambda: b"WINDOW:SIGN_IN:SCREEN_ENDED" in self.serial
        ended = self.serial.index(b"WINDOW:SIGN_IN:SCREEN_ENDED")
        yield from self.look("the screen ended while AUTH checked the password", 30)
        if int(SHELL.findall(self.serial[ended:])[-1]) == DESKTOP:
            raise RuntimeError("the new screen opened with the sign-in of the old one")
        self.gone(SECRET)
        yield from self.form()
        yield from self.enter()
        self.order(SCREEN_END)
        yield lambda: self.serial.count(b"WINDOW:SIGN_IN:SCREEN_ENDED") == 2
        ended = self.serial.rindex(b"WINDOW:SIGN_IN:SCREEN_ENDED")
        yield from self.look("the screen ended with an open session", 30)
        if (SHELL.findall(self.serial[ended:]) or [b"%d" % DESKTOP])[-1] == b"%d" % DESKTOP:
            raise RuntimeError("the new screen shows the session of the old one")
        self.gone(SECRET)
        yield from self.form()
        self.type(SECRET)
        self.press("ret")
        # The kernel locks once in the second opening of each start, so the service accepted the password by then.
        yield lambda: b"WINDOW:SIGN_IN:LOCK_IN_CALL" in self.serial or self.waited(15)
        if b"WINDOW:SIGN_IN:LOCK_IN_CALL" not in self.serial:
            raise RuntimeError("the right password was refused after the screen was replaced")
        self.note("the first password was accepted")
        yield lambda: self.waited(6)
        if self.page != AUTH:
            yield from self.form()
        yield from self.enter()


class Raised(Look):
    deriving = False

    def steps(self):
        yield from self.form()
        self.order(LOCK_NOW, VERIFY, self.deriving)
        self.type(WRONG if self.deriving else SECRET)
        self.press("ret")
        yield lambda: b"WINDOW:SIGN_IN:EPOCH_RAISED" in self.serial
        yield from self.look("a lock while AUTH checked the password", 10)
        self.gone(SECRET, WRONG)
        if self.page == DESKTOP:
            raise RuntimeError("a sign-in from before a lock opened the desktop")
        if self.page != AUTH:
            yield from self.form()
        yield from self.enter()


class RaisedDeriving(Raised):
    deriving = True


class TypesOn(Look):
    """Goes on typing while the desktop opens. No app may get it, and Files gets what comes later."""
    def steps(self):
        yield from self.form()
        self.type(SECRET)
        self.press("ret")
        yield lambda: self.page != AUTH
        while self.page != DESKTOP:
            self.type(LATE)
            yield lambda: True
        self.type(LATE)
        self.note("typed on while the desktop opened")
        yield lambda: self.waited(5)  # let the sign-in input drain before requesting Files
        self.press("meta_l", "e")
        # The first time it opens the document that gets the next one.
        while AFTER.encode() not in guest_memory(self.pid):
            paused = time.monotonic()
            yield lambda: time.monotonic() - paused > 5
            self.type(AFTER)
        self.note("the desktop gets the keys of later")
        self.gone(LATE, SECRET)


class TypesInFiles(Look):
    """Types a document in Files on the chosen keyboard and keeps it. `^` waits for the next letter."""
    places, secret, layout = FRENCH
    keys, text = "déjà 12 @ reçu^e €", "déjà 12 @ reçuê €"

    def steps(self):
        yield from self.form()
        yield from self.enter()
        yield lambda: self.waited(5)  # keys while the desktop opens are dropped
        self.press("meta_l", "e")
        yield lambda: self.waited(2)
        self.press("spc")
        yield from self.look("a new document", 5)
        self.type(self.keys)
        yield from self.look("typed on the chosen keyboard", 3)
        if self.text.encode() not in guest_memory(self.pid):
            raise RuntimeError("Files did not get the text of the chosen keyboard")
        self.press("ctrl", "s")
        yield from self.look("kept", 5)


class ReadsInFiles(Look):
    """Nobody types the text in this start, so what is in memory comes from the disk."""
    places, secret, layout = FRENCH
    text = TypesInFiles.text

    @classmethod
    def records(cls, volume):
        """The documents with the text. What Files keeps of unsaved text has other bytes around it."""
        part = volume[volume_disk.FIRST * volume_disk.SECTOR:]
        found = [entry["current"] for entry in volume_disk.choose(part, allow_v5=True)["entries"] if entry["present"]]
        return [version["revision"] for version in found if volume_disk.content(part, version) == cls.text.encode()]

    @classmethod
    def prepare(cls, volume):
        if cls.records(volume) != [1]:
            raise ValueError("the start before did not save the document")
        return volume

    def steps(self):
        yield from self.form()
        yield from self.enter()
        yield lambda: self.waited(5)
        self.press("meta_l", "e")
        yield lambda: self.waited(2)
        # The search has the list below it.
        self.press("ctrl", "f")
        self.press("down")
        yield from self.look("the documents", 2)
        self.press("ret")
        yield from self.look("opened again", 5)
        if self.text.encode() not in guest_memory(self.pid):
            raise RuntimeError("the document does not have the text that was typed")


class FirstOnQwertz(First):
    places, secret, layout = GERMAN


class TypesOnQwertz(TypesInFiles):
    places, secret, layout = GERMAN
    keys, text = "größe zypern 12 @ schön ^e €", "größe zypern 12 @ schön ê €"


class ReadsOnQwertz(ReadsInFiles):
    places, secret, layout = GERMAN
    text = TypesOnQwertz.text


class CutMaking(Look):
    """The machine stops at once, and its power goes away. A software TPM proves nothing about its own memory."""
    def steps(self):
        yield from self.confirm()
        self.press("ret")
        yield lambda: re.search(rb"SIGN_IN:REQUEST:0*%d\r?\n" % CONFIRM, self.serial)
        self.qmp.command("stop")
        self.note("power cut while AUTH made the account")


class CutSaving(Look):
    """The kernel stops the machine itself: a stop from here would come much later than the place it is for."""
    cut = CUT, WRITTEN

    def steps(self):
        yield from self.confirm()
        self.order(*self.cut)
        self.press("ret")
        yield lambda: b"WINDOW:SIGN_IN:CUT" in self.serial
        self.qmp.command("stop")
        self.note("power cut in the making of the account")


class CutSaved(CutSaving):
    """The store has written the records, and AUTH does not know it yet."""
    cut = CUT_ANSWERED, WRITTEN


class CutDefined(CutSaving):
    """The TPM has the counter of the account, and the disk has nothing."""
    cut = CUT_TPM, DEFINE_EPOCH


class AfterSaved(After):
    saved = True


class CutShown(Look):
    def steps(self):
        yield from self.fill()
        yield from self.ask()
        self.qmp.command("stop")
        self.note("power cut at the recovery key")


# While it is clear, requests to the TPM wait in `relay` and get no answer.
ANSWERS = threading.Event()
ANSWERS.set()


@contextlib.contextmanager
def relay(control, random=None):
    """A control socket in front of that of swtpm. Stopping swtpm itself would not do: QEMU then
    waits for the answer to its own cancel, and the whole guest stands still."""
    path = control.with_name("relay.sock")
    listener = socket.socket(socket.AF_UNIX)
    listener.bind(os.path.relpath(path))
    listener.listen(1)

    def pump(source, target, held=False, change=bytes):
        try:
            while data := source.recv(4096):
                if held:
                    ANSWERS.wait()
                target.sendall(change(data))
        except OSError:
            pass  # One of the two ended.
        finally:
            # Not `close`: `serve` can still wait for a message on it, and then sees the end.
            with contextlib.suppress(OSError):
                target.shutdown(socket.SHUT_RDWR)

    def start(*args):
        threading.Thread(target=pump, args=args, daemon=True).start()

    def serve():
        qemu, _ = listener.accept()
        tpm = socket.socket(socket.AF_UNIX)
        tpm.connect(os.path.relpath(control))
        start(tpm, qemu)
        while True:
            data, given, _, _ = socket.recv_fds(qemu, 4096, 1)
            if not data:
                return tpm.close()
            if not given:
                tpm.sendall(data)
                continue
            # The channel for the requests themselves.
            requests = socket.socket(fileno=given[0])
            ours, theirs = socket.socketpair()
            socket.send_fds(tpm, [data], [theirs.fileno()])
            theirs.close()
            start(requests, ours, True, random.request if random else bytes)
            start(ours, requests, False, random.answer if random else bytes)

    threading.Thread(target=serve, daemon=True).start()
    try:
        yield path
    finally:
        listener.close()
        path.unlink()


class Silent(Look):
    """The TPM takes a request and gives no answer. The kernel then leaves it alone until the next start, in which the
    password must work again."""
    def steps(self):
        yield from self.form()
        ANSWERS.clear()
        try:
            self.type(SECRET)
            self.press("ret")
            yield from self.look("no answer of the TPM", 60)
            if self.page == DESKTOP:
                raise RuntimeError("the desktop opened without an answer of the TPM")
            if not re.search(rb"SIGN_IN:REQUEST:0*%d\r?\n" % VERIFY, self.serial):
                raise RuntimeError("the password never reached the service")
            self.told(VERIFY, LOCKED, TPM_SILENT)
        finally:
            ANSWERS.set()
        self.gone(SECRET)


class Without(Look):
    """The computer starts without its TPM."""
    tpm = False

    def steps(self):
        yield from self.form()
        self.type(SECRET)
        self.press("ret")
        yield from self.look("a password without the TPM")
        if self.page == DESKTOP:
            raise RuntimeError("the desktop opened without the TPM")
        self.told(VERIFY, LOCKED, NO_TPM)
        self.gone(SECRET)


class FirstWithout(Look):
    """First use without the TPM: no recovery key, because no account can be made."""
    tpm = False

    def steps(self):
        yield from self.fill()
        self.press("ret")
        yield lambda: b"WINDOW:SIGN_IN:REQUEST:%020d" % ENROL in self.serial and self.waited(5)
        self.note(f"first use without the TPM: page {self.page}")
        if self.key() is not None:
            raise RuntimeError("a recovery key was made without the TPM")
        self.told(ENROL, UNAVAILABLE, NO_TPM)
        self.gone(SECRET)


class FirstOlder(Look):
    """A TPM without P-384. The picture shows the advice at the password; the loader made and stored the key."""
    def at(self, *pages):
        reached = super().at(*pages)
        if pages != (PASSWORD,):
            return reached

        def seen():
            if reached():
                self.qmp.command("screendump", {"filename": str(self.run_dir.resolve() / "password.ppm")})
            return reached()
        return seen


class Guesses(Look):
    def steps(self):
        yield from self.form()
        for guess in range(5):
            self.type(WRONG)
            self.press("ret")
            yield lambda: self.waited(9)
        self.type(WRONG)
        self.press("ret")
        yield lambda: self.waited(3)
        self.type(SECRET)
        self.press("ret")
        yield from self.look("the right password within the delay", 3)
        if self.page == DESKTOP:
            raise RuntimeError("the right password opened within the delay")
        self.told(VERIFY, THROTTLED)


class Again(Look):
    """The delay of the service starts again with the computer; the count of the TPM does not."""
    def steps(self):
        yield from self.form()
        self.type(SECRET)
        self.press("ret")
        yield from self.look("the right password just after a restart", 5)
        yield from self.enter()


class LockedOut(Look):
    """The TPM of this case takes three attempts: after them also the right password is refused."""
    def steps(self):
        yield from self.form()
        for guess in range(3):
            self.type(WRONG)
            self.press("ret")
            yield lambda: self.waited(9)
        yield from self.refused()

    def refused(self):
        self.type(SECRET)
        self.press("ret")
        yield from self.look("the right password in a lockout of the TPM")
        if self.page != AUTH:
            raise RuntimeError(f"page {self.page} in a lockout of the TPM")
        self.told(VERIFY, LOCKED, TPM_LOCKOUT)
        self.gone(SECRET, WRONG)


class StillLockedOut(LockedOut):
    def steps(self):
        yield from self.form()
        yield from self.refused()


def boot(name: str, person, state, volume, env, qemu, roms, timeout, report, control):
    directory = rpb.OUT / f"sign-in-{name}"
    command = rsd.machine(directory, state, volume, qemu, roms, control)
    command += ["-qmp", "unix:qmp.sock,server=on,wait=off"]
    if memory := getattr(person, "memory", None):
        command[command.index("-m") + 1] = memory
    if reserved := getattr(person, "reserved", None):
        command += rsd.reserve_for_device(directory, *reserved)
    if person is Physical:
        command[command.index("-cpu") + 1] += ",-hypervisor"
    if clock := getattr(person, "clock", None):
        command += ["-rtc", f"base={clock}"]
    if processor := getattr(person, "processor", None):
        # The sources of a computer: no random device, and the instructions of the processor.
        net.as_computer(command, processor)

    physical = person is Physical
    refusal = b"WINDOW:FAIL:NOT_A_VIRTUAL_MACHINE"

    def check(_case, serial, evidence):
        if physical:
            return refusal in serial, "the kernel did not refuse"
        return bool(evidence) and evidence["done"], "the steps did not finish"

    # After a refusal the kernel stays stopped: a physical computer has no exit device, so the
    # one in this machine must see nothing. The settle time shows a later failure or start.
    result = net.stopped_boot("sign-in", command, directory, env, timeout, check,
                              lambda serial: not physical and net.FAILURE.search(rsd.split(serial)[1]),
                              hook=None if physical else person)
    if result["control_error"]:
        raise ValueError(result["control_error"])
    loader, kernel = rsd.split(result["serial"])
    report.update(loader=loader, actions=[] if physical else result["evidence"]["actions"],
                  duration_s=result["duration_s"], raw_qemu_exit=result["returncode"])
    if physical:
        if not result["alive"] or not result["settle_completed"] or b"KS-01:" in kernel \
                or kernel.splitlines().count(refusal) != 1:
            raise ValueError("the kernel did not stop before its own start")
        return state, volume
    passed, error = check(None, None, result["evidence"])
    if not passed or not result["settle_completed"]:
        failure = net.FAILURE.search(rsd.split(result["serial"])[1])
        raise ValueError(failure.group().decode() if failure else error)
    if kept := set(re.findall(rb"SIGN_IN:STACK_KEPT:0*(\d+)\r?\n", result["serial"])):
        when = {b"1": "when a process ended", b"2": "after a message of the sign-in service"}
        raise ValueError(f"the kernel stack was not erased {' and '.join(when[kind] for kind in sorted(kept))}")
    for side in (b"FROM_AUTH", b"OF_OTHERS"):
        if not re.search(rb"SIGN_IN:MARKS_%s:0*[1-9]\d*\r?\n" % side, result["serial"]):
            raise ValueError(f"no message left a mark on the kernel stack: {side.decode()}")
    net.check_sources(kernel, processor is not None)
    report["stack"] = max(int(used) for used in re.findall(rb"SIGN_IN:STACK:(\d+)", result["serial"]))
    if report["stack"] > STACK:
        raise ValueError(f"AUTH used {report['stack']} bytes of its stack")
    return ((directory / "store.img").read_bytes(), (directory / "OVMF_VARS.fd").read_bytes()), \
        (directory / "volume.img").read_bytes()


class Physical:
    """A processor that names no hypervisor: the kernel stops before it makes any process."""
    tpm, volume = True, "empty"


class ComputerFirst(First):
    """No random device: the processor and the TPM together make every seed. """
    processor = net.COMPUTER


class ComputerSecond(Second):
    processor = net.COMPUTER


class NoProcessorSource(Look):
    """One source is not enough, here the TPM: no recovery key and no account."""
    processor = "+rdrand,-rdseed,enforce"

    def steps(self):
        yield from self.fill()
        self.press("ret")
        yield lambda: b"WINDOW:SIGN_IN:REQUEST:%020d" % ENROL in self.serial and self.waited(5)
        self.note(f"first use with one source: page {self.page}")
        if self.key() is not None:
            raise RuntimeError("a recovery key was made from one source")
        self.told(ENROL, UNAVAILABLE, NO_RANDOM)
        self.gone(SECRET)


class RepeatedTpm(NoProcessorSource):
    """The processor alone is not enough either: the TPM gives the same bytes every time."""
    processor = net.COMPUTER
    random = run_tpm.BadRandom("repeated")


class Unread(Look):
    """The list says why nobody can sign in. Nothing is offered and nothing is written."""
    def lists(self):
        replies = re.findall(rb"SIGN_IN:REPLY_STATUS:0*(\d+)\r?\n", self.serial)
        return sum(int(reply) // 256 % 256 == LIST for reply in replies)

    def steps(self):
        yield self.at(LOCK, USERS)
        if self.page == LOCK:
            self.press("ret")
        yield self.at(USERS)
        yield from self.look(self.why)
        self.told(LIST, UNAVAILABLE, self.cause)
        lists = self.lists()
        self.press("ret")  # Read again, the only choice beside Back.
        yield lambda: self.lists() > lists
        yield from self.look(f"{self.why} read again")
        self.told(LIST, UNAVAILABLE, self.cause)
        if self.page != USERS:
            raise RuntimeError(f"page {self.page} for {self.why}")


class LittleMemory(Unread):
    """With 256 MiB everything else works, but a password cannot become a key."""
    memory, cause, why = "256M", LITTLE_MEMORY, "too little memory"


class MovedBlock(First):
    """The firmware reserved the first place of the block and the end of the general pool for a device, and its
    memory map does not say so."""
    memory, reserved = "512M", (240 << 20, 320 << 20)

    def steps(self):
        yield from super().steps()
        if b"M2:POOL:DEVICE_MEMORY_TAKEN_OUT" not in self.serial:
            raise RuntimeError("memory of a device stayed in the general pool")


class DeviceMemory(Unread):
    """The same for all memory above 256 MiB: nothing is left in which a password can become a key."""
    memory, reserved, cause, why = "512M", (256 << 20, 512 << 20), LITTLE_MEMORY, "memory reserved for a device"


class NewerVolume(Unread):
    """A newer version wrote the volume. That is no damage."""
    cause, why = NEWER, "a volume of a newer version"

    @staticmethod
    def prepare(volume):
        sectors, sealed = bytearray(volume), 0
        for copy in range(2):
            start = (volume_disk.FIRST + volume_disk.address(copy, 0)) * volume_disk.SECTOR
            header = sectors[start:start + volume_disk.SECTOR]
            if volume_disk.classify(copy, 0, bytes(header))[0] == "valid":
                header[8:10] = (99).to_bytes(2, "little")
                header[504:] = volume_disk.sector_sum(copy, 0, bytes(header)).to_bytes(8, "little")
                sectors[start:start + volume_disk.SECTOR] = header
                sealed += 1
        if not sealed:
            raise RuntimeError("no table copy has a sealed header")
        return bytes(sectors)


class Clock(First):
    """After first use the person moves to Athens and puts a clock right that is 75 minutes slow. The shell writes the
    row with the place, and the date of the corrected clock, only from what the settings service has stored.
    The date proves a correction of an hour or more, not its size."""
    clock, shown = "2026-06-30T20:00:00", ("Time zone \u00b7 Athens".encode(), b"2026-07-01")

    def steps(self):
        yield from super().steps()
        memory = guest_memory(self.pid)
        if any(text in memory for text in self.shown):
            raise RuntimeError("the new place or date was there before the change")
        self.press("f3")
        yield lambda: self.waited(2)
        self.type("zone")
        yield lambda: self.waited(2)
        self.press("ret")
        yield self.at(SETTINGS)
        for page, answer in ((PLACE, "athens"), (TIME, "0015")):
            if page == TIME:
                self.press("down")
            self.press("ret")
            yield self.at(page)
            self.type(answer)
            self.press("ret")
            self.press("ret")
            yield self.at(SETTINGS)
            yield lambda: self.waited(5)  # until it is stored
        self.shows_change()
        self.note("place and clock changed in Settings")

    def shows_change(self):
        memory = guest_memory(self.pid)
        for text in self.shown:
            if text not in memory:
                raise RuntimeError(f"the desktop does not show {text.decode()}")


class ClockAgain(Second):
    """The place and the correction survive a restart."""
    clock, shown, zone = Clock.clock, Clock.shown, 5  # Europe/Athens

    def steps(self):
        yield from super().steps()
        Clock.shows_change(self)
        self.note("place and clock kept")


class NewerSettings(Look):
    """Back from a newer version, which stored text of 200 per cent, high contrast and a lock after a minute. The
    choices count from the first page on, the password is typed on the keys of the person, and a change is refused."""
    places, secret, layout = FRENCH
    chosen = {2: b"\xc8\x00", 4: b"\x01", 6: b"\x60"}  # `Settings::to_word` in sdk/settings-core/src/lib.rs

    @staticmethod
    def records(volume):
        """The settings records with the byte of the volume where each starts."""
        found = [match.start() for match in re.finditer(rb"BOSSET01", volume)]
        return {at: volume[at:at + 96] for at in found}

    @classmethod
    def prepare(cls, volume):
        data, base = bytearray(volume), volume_disk.FIRST * volume_disk.SECTOR
        at, record = max(cls.records(volume).items(), key=lambda item: item[1][16:24][::-1])
        body = bytearray(record[:64])
        body[8], body[50] = 14, 1
        for place, value in cls.chosen.items():
            old = body[24 + place] & (0xfe if place == 4 else 0x1f if place == 6 else 0)
            body[24 + place:24 + place + len(value)] = bytes([value[0] | old]) + value[1:]
        record = bytes(body) + hashlib.sha256(body).digest()
        data[at:at + 96] = record
        chunk = (at - base) // volume_disk.SECTOR
        chunk = (chunk - volume_disk.DATA_START) // volume_disk.CHUNK_SECTORS
        for copy in range(2):
            sectors, _ = volume_disk.extension(volume[base:], copy, *volume_disk.slot_states(volume[base:], copy))
            table = volume_disk.decode_table(copy, sectors, allow_v5=True)
            for version in (kept for entry in table["entries"] for kept in volume_disk.retained(entry)):
                if version["chunks"] == [chunk]:
                    version["content_sum"] = volume_disk.fnv(record)
                    version["sums"] = [version["content_sum"]]
            for index, sector in enumerate(volume_disk.encode_table(
                    *(table[part] for part in ("generation", "request_id", "entries", "collections", "clocks")),
                    int.from_bytes(sectors[0][8:10], "little"))):
                start = base + volume_disk.address(copy, index) * volume_disk.SECTOR
                data[start:start + volume_disk.SECTOR] = sector
        return bytes(data)

    def counts(self, flags):
        """The screen uses the choices of the newer record; `flags` as in window-session/src/settings.rs."""
        shown = int(re.findall(rb"^WINDOW:SETTINGS:SHOWN:(\d{20})\r?$", self.serial, re.M)[-1]).to_bytes(8, "little")
        if shown[7] != flags or shown[2:4] != b"\xc8\x00" or not shown[4] & 1 or shown[6] >> 5 != 3:
            raise RuntimeError(f"the choices of the newer version do not count: {shown.hex()}")

    def steps(self):
        yield from self.form()
        self.counts(3)  # shown, and not of a record of this version
        yield from self.look("the password with the choices of a newer version", 2)
        yield from self.enter()
        yield lambda: self.waited(5)  # keys while the desktop opens are dropped
        self.press("f3")
        yield lambda: self.waited(2)
        self.type("zone")
        yield lambda: self.waited(2)
        self.press("ret")
        yield self.at(SETTINGS)
        yield from self.look("settings of a newer version", 3)
        self.press("ret")
        yield self.at(PLACE)
        self.type("athens")
        self.press("ret")
        self.press("ret")
        yield from self.look("a change refused", 5)
        self.counts(7)  # and the change is not saved
        yield self.at(LOCK)
        idle = time.monotonic() - self.since
        if idle > 120:
            raise RuntimeError(f"locked after {idle:.0f} seconds instead of the chosen minute")
        self.note(f"locked by itself {idle:.0f} seconds after the last look")
        yield from self.form()
        yield from self.enter()


# The boots of each case; the first one gets its `volume`.
CASES = {
    "azerty": (FirstOnAzerty, SecondOnAzerty),
    "azerty-files": (FirstOnAzerty, TypesInFiles, ReadsInFiles),
    "qwertz-files": (FirstOnQwertz, TypesOnQwertz, ReadsOnQwertz),
    "older-chip": (FirstOlder, Again),
    "goal": (Clock, ClockAgain),
    "other-keys": (First, OtherKeys, KeptKeys),
    "extend": (MoreTime, Second),
    "physical": (Physical,),
    "computer": (ComputerFirst, ComputerSecond),
    "computer-tpm-only": (NoProcessorSource,),
    "computer-tpm-repeats": (RepeatedTpm,),
    "reopen": (First, Reopen),
    "after-preview": (First, AfterPreview),
    "ended-making": (EndedMaking, After),
    "ended-shown": (EndedShown, First),
    "ended-saving": (EndedSaving, After),
    "store-ended": (StoreEnded, After),
    "ended-open": (First, EndedOpen),
    "screen-ended": (First, ScreenEnded),
    "reader-ended": (First, ReaderEnded),
    "reader-bare": (First, ReaderBare),
    "reader-window": (First, ReaderWindow),
    "lock-during": (First, Raised),
    "ended-deriving": (First, EndedDeriving),
    "lock-deriving": (First, RaisedDeriving),
    "little-memory": (LittleMemory,),
    "less-memory": (First, LittleMemory),
    "device-memory": (MovedBlock, DeviceMemory),
    "types-on": (First, TypesOn),
    "cut-making": (CutMaking, After),
    "cut-shown": (CutShown, First),
    "cut-defined": (CutDefined, First),
    "cut-saving": (CutSaving, After),
    "cut-saved": (CutSaved, AfterSaved),
    "tpm-slow": (SlowMaking, Second),
    "tpm-silent": (First, Silent, Again),
    "tpm-absent": (FirstWithout, First, Without),
    "delay": (First, Guesses, Again),
    "keys-in-settings": (First, KeysInSettings, KeptKeys),
    "newer": (First, NewerVolume),
    "newer-settings": (FirstOnAzerty, NewerSettings),
    "lockout": (First, LockedOut, StillLockedOut),
}


def play(case, report, state, env, *machine) -> None:
    swtpm, tpm = run_tpm.swtpm(), run_tpm.fresh_state()
    tpm_seed.seed(*swtpm, tpm, "update-provisioned")
    if case != "lockout":
        with tpm_seed.server(*swtpm, tpm) as server:
            tpm_seed.set_test_policy(server, (32, 600, 86400))  # what the product loader sets
    name = tpm_seed.older(*swtpm, tpm) if case == "older-chip" else None
    state, volume = rsd.registered(state, tpm, name), CASES[case][0].volume
    report["boots"] = []
    for name, person in zip(("first", "second", "third"), CASES[case]):
        result = {}
        report["boots"].append(result)
        if prepare := getattr(person, "prepare", None):
            volume = before = prepare(volume)
        with run_tpm.backend(result, tpm) as tpm_control, relay(tpm_control, getattr(person, "random", None)) as control:
            state, volume = boot(f"{case}-{name}", person, state, volume, env, *machine, result,
                                 control if person.tpm else None)
        kept = getattr(person, "records", bytes)
        if prepare and kept(volume) != kept(before):
            raise ValueError("the start changed the volume")
        result["tpm_failed_attempts"] = tpm_seed.snapshot(*swtpm, tpm)["lockout_counter"]
    wrong = {"goal": [0, 1], "azerty": [0, 1], "other-keys": [0, 0, 1]}
    if case in wrong and [result["tpm_failed_attempts"] for result in report["boots"]] != wrong[case]:
        raise ValueError("the TPM did not count exactly the one wrong password")
    if case.endswith("-deriving") and any(result["tpm_failed_attempts"] for result in report["boots"]):
        raise ValueError("a password whose derivation was stopped cost an attempt at the TPM")
    if case == "delay" and report["boots"][1]["tpm_failed_attempts"] < 6:
        raise ValueError("the TPM did not count the wrong passwords of the earlier start")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--timeout", type=int, help="seconds per boot (default 900 for extend, 300 otherwise)")
    parser.add_argument("--prepare", action="store_true", help="Only build and sign the images")
    parser.add_argument("--prepared", action="store_true", help="Use the images of an earlier --prepare")
    parser.add_argument("--trees", action="store_true",
                        help="Sheets gives the tree of its window to the reader of the screen; only for reader-window")
    parser.add_argument("--case", nargs="+", choices=CASES, default=["goal"])
    args = parser.parse_args()
    if args.trees != (args.case == ["reader-window"]):
        parser.error("--trees and --case reader-window go together")
    from build import SIGNED_DESKTOP_LOADER, build
    frozen, env = source_hash(), environment()
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if not qemu:
        raise RuntimeError("qemu-system-x86_64 not found")
    if not args.prepared:
        rpb.prepare(env)
        os.environ["BARYON_OS_APP_TREES"] = str(int(args.trees))
        build(SIGNED_DESKTOP_LOADER, FEATURE, "signed-sign-in")
        del os.environ["BARYON_OS_APP_TREES"]
        shutil.copytree(BUILD / "esp", rpb.OUT / "esp-desktop")
        shutil.copy2(TARGET / "x86_64-unknown-none/release/os-kernel", rpb.OUT / "d1.elf")
        rpb.sign(env, "d1", 1)
        rpb.pack(env, rpb.OUT / "store.img", ("a",), "A")
        store = bytearray((rpb.OUT / "store.img").read_bytes())
        rpb.place(store, "A", "d1")
        (rpb.OUT / "store.img").write_bytes(store)
        save_json(rpb.OUT / "sign-in-source.json", dict(source_sha256=frozen, trees=args.trees))
    if args.prepare:
        return 0
    state = (rpb.OUT / "store.img").read_bytes(), rpb.seed(env, qemu, firmware()[1])
    if json.loads((rpb.OUT / "sign-in-source.json").read_text()) != dict(source_sha256=frozen, trees=args.trees):
        raise ValueError("the images are of another source or build")
    passed = True
    for case in args.case:
        report = dict(schema_version=1, case=case, source_sha256=frozen, passed=False)
        try:
            timeout = args.timeout if args.timeout is not None else (900 if case == "extend" else 300)
            play(case, report, state, env, qemu, (args.bios_rom, args.vga_rom), timeout)
            report["passed"] = source_hash() == frozen
        except Exception as error:
            report["error"] = report_error(error)
        save_json(rpb.OUT / f"sign-in-{case}.json", report)
        print(f"sign-in {case}: passed={report['passed']} {report.get('error', '')}", flush=True)
        passed &= report["passed"]
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
