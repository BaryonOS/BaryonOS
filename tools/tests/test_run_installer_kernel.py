"""The signed medium covers the copied pieces, including the recovery source."""
from pathlib import Path
from types import SimpleNamespace
import hashlib
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_installer_kernel as runner


class OneKind(unittest.TestCase):
    """Issue #2398: a trial medium has only trial parts, and an ordinary medium has none."""

    def store(self, **images: bytes) -> bytes:
        disk = runner.rpb.disk
        store = bytearray(disk.STORE_SIZE)
        for name, image in images.items():
            at = disk.REGIONS[name.replace("_", "-")][1] * disk.SECTOR
            store[at:at + len(image)] = image
        return bytes(store)

    def test_a_medium_of_one_kind_is_accepted(self):
        trial = b"x" + runner.TRIAL_MARK.upper()
        for part in (trial, b"ordinary"):
            runner.check_one_kind(part, self.store(inbox=part, recovery_0=part))

    def test_every_mix_is_refused(self):
        trial, plain = b"x" + runner.TRIAL_MARK.upper(), b"ordinary"
        for loader, inbox, recovery in ((plain, trial, trial), (trial, plain, plain),
                                        (trial, trial, plain), (trial, plain, trial)):
            with self.subTest(loader=loader, inbox=inbox), self.assertRaisesRegex(ValueError, "mixes"):
                runner.check_one_kind(loader, self.store(inbox=inbox, recovery_0=recovery))


class MediumProof(unittest.TestCase):
    def test_digest_covers_only_the_five_pieces_in_order(self):
        disk = SimpleNamespace(HEADER_SECTORS=2, SECTOR=512, STORE_SIZE=4608, SLOT_A_MANIFEST=2,
                               MANIFEST_SECTORS=1, MANIFEST_LEN=8, INBOX_MANIFEST=3,
                               RECOVERY_INBOX_MANIFEST=4, RECOVERY_REQUEST=5, RECOVERY_0_MANIFEST=6,
                               HEADER_COPY=7)
        store = bytearray(b"h" * 1024 + bytes(512) + b"i" * 512 + b"r" * 512 + b"q" * 512 + b"x" * 512
                          + b"c" * 1024)
        image = bytes(512) + b"e" * 512
        signed = []
        with tempfile.TemporaryDirectory() as folder, \
                patch.object(runner.rpb, "OUT", Path(folder)), \
                patch.object(runner.rpb, "disk", disk), \
                patch.object(runner.esp_image, "IMAGE_BYTES", 1024), \
                patch.object(runner.esp_image, "PART_START", 1), \
                patch.object(runner.esp_image, "PART_END", 1), \
                patch.object(runner.install_disk, "FIRMWARE", 2):
            def sign(env, name, version, role):
                self.assertEqual((env, version, role), ({}, 3, "medium"))
                signed.append((Path(folder) / f"{name}.elf").read_bytes())
                (Path(folder) / f"{name}.bin").write_bytes(b"proof123")

            with patch.object(runner.rpb, "sign", side_effect=sign):
                # The request block and the installer's own slot are not copied.
                uncopied = (2560, 3072)
                for position in (None, 0, 1023, 1536, 2048, 2559, 3584, 4607, *uncopied):
                    changed = bytearray(store)
                    if position is not None:
                        changed[position] ^= 1
                    wanted = hashlib.sha256(image[512:] + bytes(512) + changed[:1024]
                                            + changed[1536:2560] + changed[3584:4608]).digest()
                    runner.sign_copy({}, changed, image, 3)
                    self.assertEqual(signed[-1], wanted)
                    self.assertEqual(changed[1024:1032], b"proof123")
            self.assertEqual(signed[-2:], [signed[0]] * 2)
            self.assertEqual(len(set(signed[:-2])), len(signed) - 2)

    def test_standalone_medium_places_the_matching_recovery_before_signing(self):
        with tempfile.TemporaryDirectory() as folder, \
                patch.object(runner.rpb, "OUT", Path(folder)), \
                patch.object(runner.rpb, "place") as place:
            (Path(folder) / "store.img").write_bytes(b"store")
            store = runner.inbox_store("")
            self.assertEqual([call.args for call in place.call_args_list],
                             [(store, "recovery-inbox", "r2"), (store, "inbox", "i2")])
