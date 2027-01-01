"""The disk with a write cache that the first-start trials use, spoken to as QEMU does."""
from pathlib import Path
import socket
import struct
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from volatile_disk import ANSWER, CLOSE, EIO, EINVAL, FLUSH, OPTION, READ, REPLY, REQUEST, WRITE, ZEROS, VolatileDisk, write_sparse


class Client:
    def __init__(self, path):
        self.link = socket.socket(socket.AF_UNIX)
        self.link.settimeout(5)
        self.link.connect(str(path))
        self.wire = self.link.makefile("rwb")
        assert self.wire.read(18) == b"NBDMAGIC" + struct.pack(">QH", OPTION, 3)
        self.wire.write(struct.pack(">I", 3) + struct.pack(">QII", OPTION, 8, 0))
        self.wire.flush()
        assert struct.unpack(">QIII", self.wire.read(20)) == (REPLY, 8, 0x80000001, 0)
        self.wire.write(struct.pack(">QII", OPTION, 7, 6) + bytes(6))
        self.wire.flush()
        assert struct.unpack(">QIII", self.wire.read(20)) == (REPLY, 7, 3, 12)
        _, self.size, self.flags = struct.unpack(">HQH", self.wire.read(12))
        assert struct.unpack(">QIII", self.wire.read(20)) == (REPLY, 7, 1, 0)

    def ask(self, kind, at=0, length=0, data=b""):
        self.wire.write(struct.pack(">IHHQQI", REQUEST, 0, kind, 7, at, length) + data)
        self.wire.flush()
        magic, error, cookie = struct.unpack(">IIQ", self.wire.read(16))
        assert (magic, cookie) == (ANSWER, 7)
        return error, self.wire.read(length) if kind == READ and not error else b""

    def close(self):
        self.wire.write(struct.pack(">IHHQQI", REQUEST, 0, CLOSE, 7, 0, 0))
        self.wire.close()
        self.link.close()


class SparseFile(unittest.TestCase):
    def test_every_byte_is_there_and_zeros_take_no_room(self):
        data = bytearray(5 * len(ZEROS) + 700)
        data[len(ZEROS) - 1] = data[3 * len(ZEROS)] = data[-1] = 1
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "disk"
            path.write_bytes(b"an older and longer file" * len(ZEROS))
            for content in (data, bytes(5 * len(ZEROS))):
                write_sparse(path, content)
                self.assertEqual(path.read_bytes(), content)
                self.assertLess(path.stat().st_blocks * 512, 4 * len(ZEROS))


class Disk(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.path = Path(folder.name) / "store.img"
        self.path.write_bytes(bytes(4096))
        self.disk = VolatileDisk(self.path, Path(folder.name) / "s")

    def start(self, *steps):
        with self.disk:
            client = Client(self.disk.socket_path)
            self.assertEqual((client.size, client.flags), (4096, 5))
            answers = [client.ask(*step) for step in steps]
            client.close()
        return answers

    def test_the_cache_survives_a_restart_and_a_power_failure_takes_only_what_no_flush_followed(self):
        self.start((WRITE, 512, 512, b"a" * 512), (FLUSH,), (WRITE, 1024, 512, b"b" * 512))
        self.assertEqual((self.disk.writes, self.disk.flushes), (2, 1))
        self.assertEqual(self.start((READ, 1024, 512)), [(0, b"b" * 512)])
        self.disk.power_cut()
        self.assertEqual(self.start((READ, 512, 1024)), [(0, b"a" * 512 + bytes(512))])

    def test_a_refused_flush_keeps_nothing_and_a_flush_that_was_cut_keeps_a_part(self):
        self.disk.refuse_after = 1024
        self.assertEqual(self.start((WRITE, 0, 512, b"a" * 512), (FLUSH,), (WRITE, 1024, 512, b"b" * 512), (FLUSH,)),
                         [(0, b""), (0, b""), (0, b""), (EIO, b"")])
        self.disk.power_cut(keep=100)
        self.assertEqual(self.path.read_bytes()[1024:1536], b"b" * 100 + bytes(412))

    def test_only_a_read_that_touches_the_worn_part_fails(self):
        self.disk.unreadable = range(1024, 2048)
        self.assertEqual(self.start((READ, 512, 512), (READ, 512, 513), (READ, 2047, 1), (READ, 2048, 4)),
                         [(0, bytes(512)), (EIO, b""), (EIO, b""), (0, bytes(4))])

    def test_a_write_can_be_refused_or_lost_and_a_flush_can_lie(self):
        self.disk.read_only, self.disk.lost = range(0, 512), range(512, 1024)
        steps = [(WRITE, at, 512, b"a" * 512) for at in (0, 512, 1024)]
        self.assertEqual(self.start(*steps), [(EIO, b""), (0, b""), (0, b"")])
        self.assertEqual(self.path.read_bytes()[:1536], bytes(1024) + b"a" * 512)
        self.disk.lies = True
        self.assertEqual(self.start((FLUSH,)), [(0, b"")])
        self.disk.power_cut()
        self.assertEqual(self.path.read_bytes(), bytes(4096))

    def test_a_flush_of_a_later_start_confirms_an_earlier_write(self):
        self.start((WRITE, 0, 512, b"a" * 512))
        self.start((FLUSH,), (READ, 0, 512))
        self.disk.power_cut()
        self.assertEqual(self.path.read_bytes()[:512], b"a" * 512)

    def test_the_flushes_with_which_qemu_closes_the_disk_confirm_nothing(self):
        self.start((WRITE, 0, 512, b"a" * 512), (FLUSH,), (WRITE, 0, 512, b"b" * 512), (FLUSH,), (FLUSH,))
        self.assertEqual((self.disk.writes, self.disk.flushes), (2, 3))
        self.disk.power_cut()
        self.assertEqual(self.path.read_bytes()[:512], b"a" * 512)

    def test_an_unknown_request_is_refused_and_one_past_the_disk_fails_the_trial(self):
        self.assertEqual(self.start((9,)), [(EINVAL, b"")])
        with self.assertRaises(RuntimeError), self.disk:
            client = Client(self.disk.socket_path)
            client.wire.write(struct.pack(">IHHQQI", REQUEST, 0, READ, 7, 4096, 1))
            client.wire.flush()
            self.assertEqual(client.wire.read(1), b"")
            client.wire.close()
            client.link.close()

    def test_a_computer_that_never_reaches_the_disk_does_not_hang_the_trial(self):
        with self.disk:
            pass
        self.assertFalse(self.disk.socket_path.exists())


if __name__ == "__main__":
    unittest.main()
