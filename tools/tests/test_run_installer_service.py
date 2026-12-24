"""The disk of a power cut, made from QEMU's log of writes and flushes."""
from pathlib import Path
import struct
import sys
import tempfile
import unittest.mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_installer_service as runner

WRITES = [(0, b"a"), (1, b"b"), None, (2, b"c"), (3, b"d"), (4, b"e"), None]


def log(requests, magic=0x6A736677736872, flags=0) -> bytes:
    data = struct.pack("<QQQI", magic, 1, len(requests), 512).ljust(512, b"\0")
    for request in requests:
        first, content = request or (0, b"")
        data += struct.pack("<QQQQ", first, len(content), flags if request else 1, 0).ljust(512, b"\0")
        data += content * 512
    return data


class PowerCuts(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.path = Path(directory.name)

    def requests(self, data):
        (self.path / "log").write_bytes(data)
        return runner.entries(self.path / "log")

    def test_a_cut_keeps_what_was_flushed_and_half_of_the_rest(self):
        requests = self.requests(log(WRITES))
        for upto, disk in ((0, b"....."), (2, b"a...."), (3, b"ab..."), (4, b"abc.."), (6, b"abc.e"), (7, b"abcde")):
            target = self.path / f"cut-{upto}"
            with unittest.mock.patch.object(runner, "SIZE", 5 * 512):
                runner.cut(self.path / "log", requests, upto, target)
            self.assertEqual(target.read_bytes()[::512].replace(b"\0", b"."), disk, upto)
        with unittest.mock.patch.object(runner, "SIZE", 5 * 512):
            runner.cut(self.path / "log", requests, 6, self.path / "odd", 1)
        self.assertEqual((self.path / "odd").read_bytes()[::512].replace(b"\0", b"."), b"ab.d.")

    def test_every_group_of_writes_has_a_cut(self):
        self.assertEqual(runner.moments(self.requests(log(WRITES))), [(1, 0), (1, 1), (2, 0), (2, 1), (5, 0), (5, 1), (6, 0), (6, 1)])
        many = self.requests(log([(0, b"a"), None, *[(1, b"b"), (2, b"c"), None] * 5]))
        self.assertEqual({upto for upto, _ in runner.moments(many)}, {1, 3, 4, 9, 10, 15, 16})
        with self.assertRaises(ValueError):
            runner.moments(self.requests(log(WRITES[:3])))

    def test_another_log_or_request_is_refused(self):
        for data in (log(WRITES, magic=1), log(WRITES, flags=4)):
            with self.assertRaises(ValueError):
                self.requests(data)

    def test_a_half_drawn_last_picture_is_refused(self):
        def picture(*rows):
            return b"P6\n1 9\n255\n" + b"".join(b"abc" if y in rows else b"\0\0\0" for y in range(9))

        before = picture(3, 4, 5)
        self.assertTrue(runner.whole(before, picture(2, 3, 4, 5, 6)))
        for end in (before, picture(2, 3, 4, 5)):
            self.assertFalse(runner.whole(before, end))

    def test_only_a_start_without_any_output_is_repeated_and_counted(self):
        for outputs, starts in (([b"", b"BOOT:FAIL:INSTALLER_TPM"], 2), ([b"BOOT:FAIL:INSTALLER_TPM"], 1), ([b""] * 3, 3)):
            report, directory = {}, Path("/nonexistent")
            with unittest.mock.patch.object(runner.medium.net, "stopped_boot", side_effect=[dict(serial=s) for s in outputs]) as boot:
                result = runner.medium.boot(report, None, [], directory)
            self.assertEqual((boot.call_count, result["serial"]), (starts, outputs[-1]))
            self.assertEqual(report.get("silent_starts", 0), starts - 1)
        with unittest.mock.patch.object(runner.medium.net, "stopped_boot", return_value=dict(serial=b"")) as boot:
            runner.medium.boot(report, None, [], directory)  # the same case has used its two
        self.assertEqual(boot.call_count, 1)



if __name__ == "__main__":
    unittest.main()
