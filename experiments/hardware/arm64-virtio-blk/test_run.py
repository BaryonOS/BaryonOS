"""Host checks for the fixed ARM block experiment."""
import unittest

import run


class Trial(unittest.TestCase):
    def test_rejects_moved_or_short_windows(self):
        for key in run.MAP:
            changed = dict(run.MAP)
            changed[key] = "0 0 0 1000"
            with self.subTest(key=key), self.assertRaises(ValueError):
                run.verify_map(lambda node, prop: changed[node, prop])

    def test_absence_cannot_pass_as_a_transfer(self):
        with self.assertRaisesRegex(ValueError, "trace"):
            run.verify(False, b"BOOT\nABSENT\n", run.image(True))

    def test_requires_reset_and_flush(self):
        for marker in (b"POOL_REJECTED\n", b"FLUSH\n", b"RESET\n", b"REDISCOVER\n"):
            with self.subTest(marker=marker), self.assertRaisesRegex(ValueError, "trace"):
                run.verify(False, run.MARKERS.replace(marker, b""), run.image(True))

    def test_checks_whole_image(self):
        for offset in (0, 7 * 512, 8 * 512, (8 << 20) - 1):
            disk = run.image(True)
            disk[offset] ^= 1
            with self.subTest(offset=offset), self.assertRaisesRegex(ValueError, "disk"):
                run.verify(False, run.MARKERS, disk)
