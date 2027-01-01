"""TEST: a disk with a write cache that survives a restart of the computer but not a power failure.

QEMU alone cannot show this. It does not pass on a flush when it wrote nothing itself since the last one, so a
start that only reads never reaches the disk with its flush. Here the disk is a small NBD server that outlives
each QEMU: `path` holds what the computer reads, `medium` what is left without power.
QEMU 11 flushes the disk itself when it ends in order. A power failure has no such moment, so what a flush
directly before the goodbye confirmed goes back to the cache. `flushes` does count it.
Only the part of the NBD protocol that QEMU needs: fixed newstyle handshake, simple replies, one connection."""
from __future__ import annotations
from pathlib import Path
import socket
import struct
import threading

OPTION, REPLY, REQUEST, ANSWER = 0x49484156454F5054, 0x0003E889045565A9, 0x25609513, 0x67446698
READ, WRITE, CLOSE, FLUSH = range(4)
EIO, EINVAL = 5, 22
ZEROS = bytes(1 << 20)


def write_sparse(path: Path, data: bytes | bytearray) -> None:
    """The file has every byte of `data`. A block of zeros takes no room on the computer that runs this."""
    with path.open("wb") as file:
        file.truncate(len(data))
        for at in range(0, len(data), len(ZEROS)):
            block = data[at:at + len(ZEROS)]
            if block != ZEROS[:len(block)]:
                file.seek(at)
                file.write(block)


class VolatileDisk:
    def __init__(self, path: Path, socket_path: Path):
        self.path, self.socket_path = path, socket_path
        self.medium = bytearray(path.read_bytes())
        self.dirty: list[tuple[int, int]] = []
        self.writes = self.flushes = 0
        self.refuse = False  # Refuse each flush.
        self.refuse_after: int | None = None  # Refuse from the first write to this byte on.
        self.refuse_skip = 0  # Let this many writes to that byte pass first.
        self.lies = False  # Confirm each flush and keep nothing of it.
        # Bytes that no read gets, that no write reaches, and whose writes get lost without an error.
        self.unreadable = self.read_only = self.lost = range(0)

    def drive(self) -> str:
        return ("if=none,id=store,cache=writeback,werror=report,rerror=report,driver=nbd,"
                f"server.type=unix,server.path={self.socket_path}")

    def power_cut(self, keep: int = 0) -> None:
        """The cache is gone. A flush that was under way may have moved its first `keep` bytes."""
        view = self.path.read_bytes()
        for at, length in self.dirty:
            part = min(keep, length)
            self.medium[at:at + part] = view[at:at + part]
            keep -= part
        write_sparse(self.path, self.medium)
        self.dirty.clear()

    def __enter__(self) -> VolatileDisk:
        """One start of the computer. The counts are those of this start."""
        self.writes = self.flushes = 0
        self.error: Exception | None = None
        self.server = socket.socket(socket.AF_UNIX)
        self.server.bind(str(self.socket_path))
        self.server.listen(1)
        self.thread = threading.Thread(target=self._serve, daemon=True)
        self.thread.start()
        return self

    def __exit__(self, kind, *_) -> None:
        # Wakes an accept() that no computer ever reached.
        self.server.shutdown(socket.SHUT_RDWR)
        self.thread.join(10)
        self.server.close()
        self.socket_path.unlink()
        if kind is None and (self.thread.is_alive() or self.error):
            raise RuntimeError(f"the disk did not work: {self.error}")

    def _serve(self) -> None:
        try:
            try:
                link, _ = self.server.accept()
            except OSError:
                return
            with link, link.makefile("rwb") as wire, self.path.open("r+b") as view:
                self._handshake(wire)
                self._transmit(wire, view)
        except (ConnectionError, EOFError):
            pass  # QEMU ended without a goodbye.
        except Exception as error:  # noqa: BLE001 - reported by __exit__
            self.error = error

    @staticmethod
    def _touches(part: range, at: int, length: int) -> bool:
        return max(at, part.start) < min(at + length, part.stop)

    @staticmethod
    def _take(wire, length: int) -> bytes:
        data = wire.read(length)
        if len(data) != length:
            raise EOFError
        return data

    def _handshake(self, wire) -> None:
        wire.write(b"NBDMAGIC" + struct.pack(">QH", OPTION, 3))
        wire.flush()
        self._take(wire, 4)
        while True:
            magic, option, length = struct.unpack(">QII", self._take(wire, 16))
            if magic != OPTION or length > 4096:
                raise ValueError("this is no NBD client")
            self._take(wire, length)
            if option == 7:  # GO: size, and the flags "has flags" and "takes a flush"
                info = struct.pack(">HQH", 0, len(self.medium), 1 | 4)
                wire.write(struct.pack(">QIII", REPLY, option, 3, len(info)) + info)
                wire.write(struct.pack(">QIII", REPLY, option, 1, 0))
                wire.flush()
                return
            wire.write(struct.pack(">QIII", REPLY, option, 1 if option == 2 else 0x80000001, 0))
            wire.flush()
            if option == 2:  # ABORT
                raise EOFError

    def _transmit(self, wire, view) -> None:
        own: list[tuple[int, bytes]] = []  # What the flushes since the last read or write replaced.
        dirty = list(self.dirty)
        while True:
            magic, _, kind, cookie, at, length = struct.unpack(">IHHQQI", self._take(wire, 28))
            if magic != REQUEST:
                raise ValueError("this is no NBD request")
            data, error = b"", 0
            if kind == CLOSE:
                for start, old in reversed(own):
                    self.medium[start:start + len(old)] = old
                self.dirty = dirty
                return
            if kind in (READ, WRITE) and at + length > len(self.medium):
                raise ValueError("a request goes past the disk")
            if kind == READ:
                if self._touches(self.unreadable, at, length):
                    error = EIO
                else:
                    view.seek(at)
                    data = view.read(length)
            elif kind == WRITE:
                sent = self._take(wire, length)
                if self._touches(self.read_only, at, length):
                    error = EIO
                elif not self._touches(self.lost, at, length):
                    view.seek(at)
                    view.write(sent)
                    view.flush()
                    self.dirty.append((at, length))
                self.writes += 1
                if self.refuse_after is not None and at <= self.refuse_after < at + length:
                    self.refuse |= self.refuse_skip == 0
                    self.refuse_skip = max(0, self.refuse_skip - 1)
            elif kind == FLUSH:
                self.flushes += 1
                if self.refuse:
                    error = EIO
                elif not self.lies:
                    for start, size in self.dirty:
                        view.seek(start)
                        own.append((start, bytes(self.medium[start:start + size])))
                        self.medium[start:start + size] = view.read(size)
                    self.dirty.clear()
            else:
                error = EINVAL
            if kind in (READ, WRITE):
                own.clear()
                dirty = list(self.dirty)
            wire.write(struct.pack(">IIQ", ANSWER, error, cookie) + data)
            wire.flush()
