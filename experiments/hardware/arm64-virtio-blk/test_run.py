"""Host checks for the fixed ARM block experiment."""
import unittest
from pathlib import Path
import tempfile
from unittest.mock import patch

import run


class Trial(unittest.TestCase):
    def test_readonly_requires_refusal_and_an_unchanged_disk(self):
        run.verify(False, run.READONLY_MARKERS, run.image(False), readonly=True)
        for marker in (b"WRITABLE_REJECTED\n", b"READONLY_REFUSED\n", b"READONLY_RESET\n"):
            with self.subTest(marker=marker), self.assertRaisesRegex(ValueError, "trace"):
                run.verify(False, run.READONLY_MARKERS.replace(marker, b""),
                           run.image(False), readonly=True)
        with self.assertRaisesRegex(ValueError, "disk"):
            run.verify(False, run.READONLY_MARKERS, run.image(True), readonly=True)
    def test_pair_requires_default_refusal_canaries_and_reset_reinitialization(self):
        # Synthetic host traces exercise the oracle only, never native evidence.
        for marker in (b"PAIR_DEFAULT_REFUSED\n", b"PAIR_INIT\n", b"PAIR_READ\n",
                       b"PAIR_CANARIES\n", b"PAIR_RESET\n", b"PAIR_REINIT\n",
                       b"PAIR_READ2\n", b"PAIR_RESET2\n"):
            with self.subTest(marker=marker):
                for trace in (run.MARKERS.replace(marker, b""), run.MARKERS + marker,
                              run.MARKERS.replace(marker, marker.replace(b"PAIR", b"FAIL")),
                              marker + run.MARKERS.replace(marker, b"")):
                    with self.assertRaisesRegex(ValueError, "trace"):
                        run.verify(False, trace, run.image(True))
        for offset in (32 * 512, 32 * 512 + 4095, 40 * 512, 48 * 512 - 1):
            disk = run.image(True)
            disk[offset] ^= 1
            with self.subTest(offset=offset), self.assertRaisesRegex(ValueError, "disk"):
                run.verify(False, run.MARKERS, disk)
        self.assertNotEqual(run.pair_bytes()[:4096], run.pair_bytes()[4096:])

    def test_source_snapshot_includes_nested_modules(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            nested = [root / crate / "src/device/nested.rs"
                      for crate in ("drivers/virtio-blk", "crates/virtio-core")]
            for path in nested:
                path.parent.mkdir(parents=True)
                path.write_text("// synthetic module\n")
            with patch.object(run, "ROOT", root):
                files = run.source_files()
            self.assertTrue(all(path in files for path in nested), files)
    def test_rejects_moved_or_short_windows(self):
        for key in run.MAP:
            changed = dict(run.MAP)
            changed[key] = "0 0 0 1000"
            with self.subTest(key=key), self.assertRaises(ValueError):
                run.verify_map(lambda node, prop: changed[node, prop])

    def test_absence_cannot_pass_as_a_transfer(self):
        with self.assertRaisesRegex(ValueError, "trace"):
            run.verify(False, b"BOOT\nABSENT\n", run.image(True))

    def test_requires_reuse_reset_and_reinitialization(self):
        for marker in (b"POOL_REJECTED\n", b"FLUSH\n", b"REUSE\n", b"RESET\n",
                       b"REDISCOVER\n", b"REINIT\n", b"READ2\n", b"RESET2\n"):
            with self.subTest(marker=marker), self.assertRaisesRegex(ValueError, "trace"):
                run.verify(False, run.MARKERS.replace(marker, b""), run.image(True))

    def test_checks_whole_image(self):
        for offset in (0, 7 * 512, 8 * 512, (8 << 20) - 1):
            disk = run.image(True)
            disk[offset] ^= 1
            with self.subTest(offset=offset), self.assertRaisesRegex(ValueError, "disk"):
                run.verify(False, run.MARKERS, disk)
