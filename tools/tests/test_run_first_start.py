"""Exact recovery writes in the first-registration harness; synthetic bytes, no signatures."""
from pathlib import Path
import hashlib
import struct
import sys
import tempfile
import unittest
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_first_start as runner


class RecoveryWrites(unittest.TestCase):
    def setUp(self):
        self.image = b"recovery-body" * 73
        self.manifest = bytearray(runner.rpb.disk.MANIFEST_LEN)
        self.manifest[:8] = runner.rpb.disk.MANIFEST_MAGIC
        struct.pack_into("<IIIQQ", self.manifest, 8, 1, 2, len(self.image), 2, 1)
        self.manifest[36:68] = hashlib.sha256(self.image).digest()
        self.manifest = bytes(self.manifest)
        self.mapping = patch.dict(runner.rpb.disk.REGIONS, {"recovery-0": (2, 9)})
        self.mapping.start()
        self.addCleanup(self.mapping.stop)
        self.blank = bytes(16 * 512)

    def written(self, before, stage):
        after = bytearray(before)
        for at, data in runner.recovery_writes(self.manifest, self.image, stage):
            after[at:at + len(data)] = data
        return bytes(after)

    def check(self, before, after, stage):
        return runner.recovery_transition(before, after, self.manifest, self.image, stage)

    def test_image_cut_then_manifest_cut_and_good_slot_retry_are_exact(self):
        image = self.written(self.blank, "image")
        whole = self.written(image, "whole")
        self.assertEqual(image[2 * 512:9 * 512], bytes(7 * 512))
        self.assertEqual(image[9 * 512:9 * 512 + len(self.image)], self.image)
        self.assertEqual(whole[2 * 512:2 * 512 + len(self.manifest)], self.manifest)
        for before, after, stage in [(self.blank, image, "image"), (image, whole, "whole"),
                                     (whole, whole, "whole"), (self.blank, self.blank, "none")]:
            self.assertEqual(self.check(before, after, stage)["recovery_stage"], stage)

    def test_a_partial_copy_and_early_manifest_do_not_count(self):
        whole = self.written(self.blank, "whole")
        with self.assertRaises(ValueError):
            self.check(self.blank, whole, "image")
        partial = bytearray(self.written(self.blank, "image"))
        partial[9 * 512 + len(self.image) - 1] ^= 1
        with self.assertRaises(ValueError):
            self.check(self.blank, bytes(partial), "image")

    def test_each_payload_padding_and_outside_byte_is_checked(self):
        whole = self.written(self.blank, "whole")
        for at in [0, 2 * 512, 2 * 512 + len(self.manifest), 9 * 512,
                   9 * 512 + len(self.image), len(whole) - 1]:
            with self.subTest(at=at), self.assertRaises(ValueError):
                changed = bytearray(whole)
                changed[at] ^= 1
                self.check(self.blank, bytes(changed), "whole")
        with self.assertRaises(ValueError):
            self.check(self.blank, whole[:-1], "whole")

    def test_a_rejected_recovery_cannot_write_even_one_byte(self):
        whole = self.written(self.blank, "whole")
        with self.assertRaises(ValueError):
            self.check(self.blank, whole, "none")

    def test_authentication_refusal_allows_only_the_exact_recovery_handover(self):
        marker = "BOOT:MODE:RECOVERY:SLOT:0:VERSION:2"
        with tempfile.TemporaryDirectory() as folder, patch.object(runner.rpb, "screen"):
            computer = runner.Computer.__new__(runner.Computer)
            computer.state = Path(folder)
            (computer.state / "store.img").write_bytes(self.blank)
            computer.name, computer.env, computer.qemu = "host", {}, "unused"
            computer.tpm, computer.enrollment, computer.report = None, None, {"starts": []}
            computer.manifest, computer.image = self.manifest, self.image
            valid = "BOOT:FAIL:TPM_IDENTITY\n" + marker + "\nBOOT:SIGNED:OK\nM1:PASS\n"
            for extra in ["", "BOOT:MODE:KNOWN_GOOD\n", "BOOT:SLOT:A:VERSION:1\n", marker + "\n"]:
                with patch.object(runner.rpb, "boot", return_value=dict(stdout=valid + extra, timed_out=False, raw_qemu_exit=33)):
                    if extra:
                        with self.assertRaises(ValueError):
                            computer.start(33, "BOOT:FAIL:TPM_IDENTITY", marker)
                    else:
                        computer.start(33, "BOOT:FAIL:TPM_IDENTITY", marker)
            stopped = "BOOT:REGISTRATION:STOPPED:3\n" + marker + "\n"
            with patch.object(runner.rpb, "boot", return_value=dict(stdout=stopped, timed_out=False, raw_qemu_exit=35)), \
                    self.assertRaises(ValueError):
                computer.start(35, "BOOT:REGISTRATION:STOPPED:3")

    def test_fixture_length_hash_and_role_must_agree(self):
        for manifest, image in [(self.manifest, self.image[:-1]),
                                (self.manifest, bytes(len(self.image))),
                                (self.manifest[:12] + struct.pack("<I", 1) + self.manifest[16:], self.image)]:
            with self.assertRaises(ValueError):
                runner.recovery_writes(manifest, image, "whole")

    def test_temporary_read_fault_counts_even_an_identical_write_or_discard(self):
        with tempfile.TemporaryDirectory() as folder, patch.object(runner.rpb, "screen"):
            computer = runner.Computer.__new__(runner.Computer)
            computer.state = Path(folder)
            (computer.state / "store.img").write_bytes(self.blank)
            computer.name, computer.env, computer.qemu = "host", {}, "unused"
            computer.tpm, computer.enrollment, computer.report = None, None, {"starts": []}
            computer.manifest, computer.image = self.manifest, self.image
            for kind in ("none", "identical", "discard", "malformed"):
                def boot(*args, **options):
                    drive = options["store"]
                    self.assertIn("driver=blkdebug", drive)
                    self.assertIn("inject-error.0.sector=9,inject-error.0.once=on", drive)
                    self.assertIn("inject-error.0.iotype=read", drive)
                    self.assertIn("image.driver=blklogwrites", drive)
                    log = Path(drive.split("image.log.filename=")[1])
                    if kind != "none":
                        payload = (struct.pack("<QQQI", runner.install_order.MAGIC, 1, 1, 512).ljust(512, b"\0")
                                   + struct.pack("<QQQQ", 9, 1, 4 if kind == "discard" else 0, 0).ljust(512, b"\0"))
                        log.write_bytes(b"bad" if kind == "malformed" else payload + (bytes(512) if kind != "discard" else b""))
                    return dict(stdout="what you can do.\nBOOT:REGISTRATION:STOPPED:7\n",
                                timed_out=False, raw_qemu_exit=35)
                with self.subTest(kind=kind), patch.object(runner.rpb, "boot", side_effect=boot):
                    if kind == "none":
                        computer.start(35, "BOOT:REGISTRATION:STOPPED:7", read_fault=9)
                        self.assertEqual(computer.report["starts"][-1]["store_write_requests"], 0)
                    else:
                        with self.assertRaises(ValueError):
                            computer.start(35, "BOOT:REGISTRATION:STOPPED:7", read_fault=9)

    def test_each_read_failure_preserves_pending_then_reuses_the_filled_slot(self):
        for name, sector in (("recovery-read-manifest", 2), ("recovery-read-image", 9)):
            computer = Mock(minimum=1, normal=runner.NORMAL)
            computer.firmware.return_value = [[], [b"pending"], []]
            computer.start.return_value = ""
            runner.run(name, computer)
            starts = computer.start.call_args_list
            self.assertEqual([call.args[0] for call in starts], [37, 35, 33])
            self.assertEqual(starts[0].kwargs, dict(loader="cut", cut=";P", recovery="whole"))
            self.assertEqual(starts[1].kwargs, dict(read_fault=sector))
            self.assertEqual(starts[2].kwargs, dict(recovery="whole"))
            self.assertEqual([call.kwargs for call in computer.complete.call_args_list],
                             [dict(waiting=True), dict(waiting=True), {}])
            computer.reset_mock()
            computer.start.return_value = "BOOT:RECOVERY:0:INSTALLED"
            with self.assertRaises(ValueError):
                runner.run(name, computer)
            computer.start.return_value = ""
            computer.firmware.side_effect = [[[], [b"pending"], []], [[], [b"changed"], []]]
            with self.assertRaises(ValueError):
                runner.run(name, computer)


if __name__ == "__main__":
    unittest.main()
