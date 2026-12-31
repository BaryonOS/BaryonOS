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
    def test_digest_covers_only_the_copied_pieces_in_order(self):
        """Each place has room for more than the image: what is behind that is not signed."""
        def parse(data, role=1):
            return {"image_length": 4000 * role} if data == b"m" * 8 else None

        disk = SimpleNamespace(HEADER_SECTORS=2, SECTOR=512, STORE_SIZE=43 * 512, SLOT_A_MANIFEST=2,
                               MANIFEST_SECTORS=1, MANIFEST_LEN=8, INBOX_MANIFEST=3, RECOVERY_INBOX_MANIFEST=21,
                               HEADER_COPY=41, TARGET_RECOVERY=2, parse_manifest=parse)
        store = bytearray(b"x" * disk.STORE_SIZE)
        store[1024:1536] = bytes(512)
        for at in (3, 21):
            store[at * 512:at * 512 + 8] = b"m" * 8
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

            def digest(data, system, recovery):
                return hashlib.sha256(image[512:] + bytes(512) + data[:1024] + data[3 * 512:(4 + system) * 512]
                                      + data[21 * 512:(22 + recovery) * 512] + data[41 * 512:]).digest()

            with patch.object(runner.rpb, "sign", side_effect=sign):
                # Behind an image of 8 and one of 16 sectors: not copied.
                uncopied = (12 * 512, 38 * 512)
                for position in (None, 0, 1023, 3 * 512 + 8, 12 * 512 - 1, 22 * 512, 38 * 512 - 1, 41 * 512,
                                 43 * 512 - 1, *uncopied):
                    changed = bytearray(store)
                    if position is not None:
                        changed[position] ^= 1
                    runner.sign_copy({}, changed, image, 3)
                    self.assertEqual(signed[-1], digest(changed, 8, 16))
                    self.assertEqual(changed[1024:1032], b"proof123")
                self.assertEqual(signed[-2:], [signed[0]] * 2)
                self.assertEqual(len(set(signed[:-2])), len(signed) - 2)
                # Without two manifests no image is copied.
                for at in (3, 21):
                    changed = bytearray(store)
                    changed[at * 512] ^= 1
                    runner.sign_copy({}, changed, image, 3)
                    self.assertEqual(signed[-1], digest(changed, 0, 0))

    def test_standalone_medium_places_the_matching_recovery_before_signing(self):
        with tempfile.TemporaryDirectory() as folder, \
                patch.object(runner.rpb, "OUT", Path(folder)), \
                patch.object(runner.rpb, "place") as place:
            (Path(folder) / "store.img").write_bytes(b"store")
            store = runner.inbox_store("")
            self.assertEqual([call.args for call in place.call_args_list],
                             [(store, "recovery-inbox", "r2"), (store, "inbox", "i2")])
