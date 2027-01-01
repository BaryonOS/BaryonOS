"""A simulated security key on the QEMU device `usb-redir` (USB redirection protocol 0.7).

The packets of the key come from the example `stdio` of tools/security-key-simulator. This file
is only the USB side: descriptors, and what a broken or hostile device does. It never touches a
real USB device.
"""
from __future__ import annotations

from dataclasses import dataclass
import socket
import struct
import subprocess
import threading
import time

HELLO, CONNECT, DISCONNECT, RESET, INTERFACES, ENDPOINTS, SET_CONFIGURATION = range(7)
CONFIGURATION_STATUS, SET_ALTERNATE, ALTERNATE_STATUS = 8, 9, 11
START_INTERRUPTS, STOP_INTERRUPTS, INTERRUPTS_STATUS, CANCEL = 15, 16, 17, 21
CONTROL, INTERRUPT = 100, 103
# Device version, maximum packet size, 64-bit numbers and 32-bit lengths: QEMU wants all for xHCI.
CAPABILITIES = 1 << 1 | 1 << 4 | 1 << 5 | 1 << 6
CANCELLED, STALL = 1, 4
KEY_REPORT = bytes.fromhex("06d0f10901a1010920150026ff007508954081020921150026ff00750895409102c0")
KEYBOARD_REPORT = bytes.fromhex("05010906a101050719e029e71500250175019508810295087501810195067508150026ff00050719002aff008100c0")


@dataclass(frozen=True)
class Kind:
    """What the device is. The first interface is a keyboard when `keyboard` is set."""
    keyboard: bool = False
    report: bytes | None = KEY_REPORT  # None: the request stalls.
    silent: bool = False  # The request for the report descriptor gets no answer.
    size: int = 64
    keys: int = 1

    def configuration(self) -> bytes:
        body, interfaces = b"", 0
        if self.keyboard:
            body += bytes([9, 4, 0, 0, 1, 3, 1, 1, 0, 9, 0x21, 0x11, 1, 0, 1, 0x22, len(KEYBOARD_REPORT), 0,
                           7, 5, 0x81, 3, 8, 0, 10])
            interfaces = 1
        for number in range(self.keys):
            endpoint = 2 + number
            body += bytes([9, 4, interfaces, 0, 2, 3, 0, 0, 0, 9, 0x21, 0x11, 1, 0, 1, 0x22, len(KEY_REPORT), 0,
                           7, 5, endpoint, 3, self.size, 0, 5, 7, 5, 0x80 | endpoint, 3, self.size, 0, 5])
            interfaces += 1
        return bytes([9, 2]) + struct.pack("<H", 9 + len(body)) + bytes([interfaces, 1, 0, 0x80, 50]) + body


class SimulatedKey:
    def __init__(self, path: str, simulator: list[str]):
        self.simulator, self.kind, self.process = simulator, None, None
        self.lock, self.held, self.hold = threading.RLock(), [], False
        self.ready: list[bytes] = []  # Answers that the computer did not fetch yet.
        self.unanswered = None
        self.described = threading.Event()
        self.socket = socket.socket(socket.AF_UNIX)
        self.socket.connect(path)
        self.stream = self.socket.makefile("rb")
        self.wide, self.listening, self.stopped = False, set(), False
        self.interrupts = 0
        self.send(HELLO, 0, b"simulated key".ljust(64, b"\0") + struct.pack("<I", CAPABILITIES))
        threading.Thread(target=self.read, daemon=True).start()

    def send(self, kind: int, number: int, body: bytes) -> None:
        with self.lock:
            head = struct.pack("<IIQ" if self.wide else "<III", kind, len(body), number)
            try:
                self.socket.sendall(head + body)
            except OSError:
                if not self.stopped:
                    raise

    def close(self) -> None:
        self.stopped = True
        self.unplug_simulator()
        self.socket.close()

    def unplug_simulator(self) -> None:
        if self.process is not None:
            self.process.kill()
            self.process.wait()
            self.process = None

    def plug(self, kind: Kind = Kind(), hold: bool = False) -> None:
        with self.lock:
            self.kind, self.hold, self.held = kind, hold, []
            self.described.clear()
            self.process = subprocess.Popen(self.simulator, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
            threading.Thread(target=self.answers, args=(self.process,), daemon=True).start()
            self.describe()
            self.send(CONNECT, 0, struct.pack("<BBBBHHH", 1, 0, 0, 0, 0x1209, 1, 0x100))

    def pull(self) -> None:
        with self.lock:
            self.kind = None
            self.listening.clear()
            self.held, self.ready = [], []
            self.unplug_simulator()
            self.send(DISCONNECT, 0, b"")

    def describe(self) -> None:
        types, intervals, owners, sizes = [255] * 32, [0] * 32, [0] * 32, [0] * 32
        types[0] = types[16] = 0
        sizes[0] = sizes[16] = 64
        protocols = [1] * self.kind.keyboard + [0] * self.kind.keys
        if self.kind.keyboard:
            types[17], intervals[17], sizes[17] = 3, 10, 8
        for key in range(self.kind.keys):
            for at in (2 + key, 18 + key):
                types[at], intervals[at], sizes[at] = 3, 5, self.kind.size
                owners[at] = key + self.kind.keyboard
        self.send(ENDPOINTS, 0, bytes(types + intervals + owners) + struct.pack("<32H", *sizes))
        rows = [list(range(len(protocols))), [3] * len(protocols), protocols, protocols]
        self.send(INTERFACES, 0, struct.pack("<I", len(protocols))
                  + b"".join(bytes(row).ljust(32, b"\0") for row in rows))

    def packet(self, endpoint: int, data: bytes) -> bool:
        """The device sends by itself. False when the computer does not listen."""
        with self.lock:
            if self.kind is None or endpoint not in self.listening:
                return False
            self.send(INTERRUPT, self.interrupts, struct.pack("<BBH", endpoint, 0, len(data)) + data)
            self.interrupts += 1
            return True

    def press(self, usage: int) -> None:
        """The keyboard in the device types one key."""
        for report in (bytes([0, 0, usage, 0, 0, 0, 0, 0]), bytes(8)):
            limit = time.monotonic() + 10  # QEMU starts to listen shortly after the driver asks.
            while not (sent := self.packet(0x81, report)) and time.monotonic() < limit:
                time.sleep(0.01)
            if not sent:
                raise ValueError("The keyboard of the device is not in use")
            time.sleep(0.1)

    def known(self) -> None:
        """Waits until the computer has read what the key is: the last thing that it asks before a
        process opens the key."""
        if not self.described.wait(40):
            raise ValueError("The computer did not ask what the key is")

    def release(self) -> None:
        """The key takes the packets that it kept waiting."""
        with self.lock:
            self.hold = False
            held, self.held = self.held, []
            for number, data in held:
                self.take(number, data)

    def take(self, number: int, data: bytes) -> None:
        self.process.stdin.write(data)
        self.process.stdin.flush()
        self.send(INTERRUPT, number, struct.pack("<BBH", 2, 0, len(data)))

    def answers(self, process) -> None:
        while len(data := process.stdout.read(64)) == 64:
            with self.lock:
                if process is self.process:  # Not of a key that was pulled.
                    self.ready.append(data)
                    self.fetch()

    def fetch(self) -> None:
        while self.ready and self.packet(0x82, self.ready[0]):
            self.ready.pop(0)

    def read(self) -> None:
        try:
            while True:
                size = 16 if self.wide else 12
                head = self.stream.read(size)
                if len(head) < size:
                    return
                kind, length, number = struct.unpack("<IIQ" if self.wide else "<III", head)
                body = self.stream.read(length)
                with self.lock:
                    self.handle(kind, number, body)
        except (OSError, ValueError):
            if not self.stopped:
                raise

    def handle(self, kind: int, number: int, body: bytes) -> None:
        if kind == HELLO:
            self.wide = bool(struct.unpack_from("<I", body, 64)[0] & 1 << 5)
        elif self.kind is None:
            return
        elif kind == RESET:
            self.listening.clear()
        elif kind == SET_CONFIGURATION:
            self.describe()
            self.send(CONFIGURATION_STATUS, number, bytes([0, body[0]]))
        elif kind == SET_ALTERNATE:
            self.describe()
            self.send(ALTERNATE_STATUS, number, bytes([0, *body]))
        elif kind in (START_INTERRUPTS, STOP_INTERRUPTS):
            (self.listening.add if kind == START_INTERRUPTS else self.listening.discard)(body[0])
            self.send(INTERRUPTS_STATUS, number, bytes([0, body[0]]))
            self.fetch()
        elif kind == CANCEL and self.unanswered is not None and self.unanswered[0] == number:
            head = bytearray(self.unanswered[1])
            head[3], head[8:10] = CANCELLED, b"\0\0"
            self.unanswered = None
            self.send(CONTROL, number, bytes(head))
        elif kind == CANCEL:
            if any(held == number for held, _ in self.held):
                self.held = [(held, data) for held, data in self.held if held != number]
                self.send(INTERRUPT, number, struct.pack("<BBH", 2, CANCELLED, 0))
        elif kind == CONTROL:
            self.control(number, body)
        elif kind == INTERRUPT:
            if self.hold:
                self.held.append((number, body[4:]))
            else:
                self.take(number, body[4:])

    def control(self, number: int, body: bytes) -> None:
        endpoint, request, target, _, value, index, length = struct.unpack_from("<BBBBHHH", body)
        data, status = b"", 0
        if (target, request) == (0x80, 6):
            data = {1: bytes([18, 1, 0, 2, 0, 0, 0, 64, 9, 0x12, 1, 0, 0, 1, 0, 0, 0, 1]),
                    2: self.kind.configuration()}.get(value >> 8)
        elif (target, request, value) == (0x81, 6, 0x2200):
            if index < self.kind.keyboard:
                data = KEYBOARD_REPORT
            elif self.kind.silent:
                self.unanswered = number, body[:10]
                return
            else:
                data = self.kind.report
                self.described.set()
        if data is None:
            data, status = b"", STALL
        data = data[:length]
        self.send(CONTROL, number, struct.pack("<BBBBHHH", endpoint, request, target, status, value, index,
                                               len(data)) + data)
