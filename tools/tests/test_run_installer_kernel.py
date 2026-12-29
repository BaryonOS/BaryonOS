"""The signed medium covers the copied pieces, including the recovery source."""
from pathlib import Path
from types import SimpleNamespace
import hashlib
import json
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_installer_kernel as runner


class MediumProof(unittest.TestCase):
    def test_failed_attempts_retain_separate_reports(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            out = root / "run/installer-kernel"
            out.mkdir(parents=True)
            args = ["runner", "--case", "occupied", "--bios-rom", "bios", "--vga-rom", "vga"]
            with (patch.object(runner, "BUILD", root), patch.object(runner, "OUT", out),
                  patch.object(sys, "argv", args), patch.object(runner, "require_build"),
                  patch.object(runner, "environment", return_value={"PATH": ""}),
                  patch.object(runner, "source_hash", return_value="fixture"),
                  patch.object(runner.shutil, "which", return_value="qemu"),
                  patch.object(runner, "firmware", side_effect=ValueError("fixture"))):
                for _ in range(2):
                    self.assertEqual(runner.main(), 1)
            reports = list(out.glob("occupied-*/run-result.json"))
            self.assertEqual(len(reports), 2)
            for path in reports:
                result = json.loads(path.read_bytes())
                self.assertFalse(result["passed"])
                self.assertEqual(root / result["run_directory"], path.parent)
            self.assertIn((out / "occupied.json").read_bytes(), [p.read_bytes() for p in reports])

    def test_digest_covers_only_the_five_pieces_in_order(self):
        disk = SimpleNamespace(SECTOR=512, STORE_SIZE=4096, SLOT_A_MANIFEST=1,
                               MANIFEST_SECTORS=1, MANIFEST_LEN=8, INBOX_MANIFEST=2,
                               RECOVERY_INBOX_MANIFEST=3, RECOVERY_0_MANIFEST=4, HEADER_COPY=7)
        store = bytearray(b"h" * 512 + bytes(512) + b"i" * 512 + b"r" * 512 + b"x" * 1536 + b"c" * 512)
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
                for position in (None, 0, 1024, 1536, 2047, 3584, 2048):
                    changed = bytearray(store)
                    if position is not None:
                        changed[position] ^= 1
                    wanted = hashlib.sha256(image[512:] + bytes(512) + changed[:512]
                                            + changed[1024:2048] + changed[3584:4096]).digest()
                    runner.sign_copy({}, changed, image, 3)
                    self.assertEqual(signed[-1], wanted)
                    self.assertEqual(changed[512:520], b"proof123")
            self.assertEqual(signed[0], signed[-1])
            self.assertEqual(len(set(signed[:-1])), len(signed) - 1)

    def test_standalone_medium_places_the_matching_recovery_before_signing(self):
        with tempfile.TemporaryDirectory() as folder, \
                patch.object(runner.rpb, "OUT", Path(folder)), \
                patch.object(runner.rpb, "place") as place:
            (Path(folder) / "store.img").write_bytes(b"store")
            store = runner.inbox_store("")
            self.assertEqual([call.args for call in place.call_args_list],
                             [(store, "recovery-inbox", "r2"), (store, "inbox", "i2")])
