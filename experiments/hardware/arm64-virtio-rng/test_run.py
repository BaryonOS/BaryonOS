"""Checks for the fixed, known-byte RNG transport experiment."""
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch
import run


class Trial(unittest.TestCase):
    def test_map_requires_the_exact_owned_machine_windows(self):
        for key in run.MAP:
            changed = dict(run.MAP)
            changed[key] = "0 0 0 1000"
            with self.subTest(key=key), self.assertRaises(ValueError):
                run.verify_map(lambda node, prop: changed[node, prop])

    def test_absence_cannot_pass_as_a_transfer(self):
        with self.assertRaisesRegex(ValueError, "trace"):
            run.verify(False, b"BOOT\nABSENT\n", run.material())

    def test_requires_refusal_reuse_and_acknowledged_resets(self):
        for marker in (b"POOL_REJECTED\n", b"LENGTHS_REFUSED\n", b"TRANSFER_REUSE\n",
                       b"RESET\n", b"REDISCOVER\n", b"REINIT\n", b"TRANSFER2\n", b"RESET2\n"):
            with self.subTest(marker=marker), self.assertRaisesRegex(ValueError, "trace"):
                run.verify(False, run.MARKERS.replace(marker, b""), run.material())

    def test_fixture_material_must_stay_unchanged(self):
        run.verify(False, run.MARKERS, run.material())
        for offset in (0, 256, 65535):
            data = bytearray(run.material())
            data[offset] ^= 1
            with self.subTest(offset=offset), self.assertRaisesRegex(ValueError, "material"):
                run.verify(False, run.MARKERS, data)

    def test_sources_include_nested_driver_and_core_modules(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            files = [root / crate / "src/device/nested.rs"
                     for crate in ("drivers/virtio-rng", "crates/virtio-core")]
            for path in files:
                path.parent.mkdir(parents=True)
                path.write_text("// synthetic module\n")
            with patch.object(run, "ROOT", root):
                self.assertTrue(all(path in run.source_files() for path in files))
