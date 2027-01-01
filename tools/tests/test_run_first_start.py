"""First-registration scheduling and exact recovery writes with synthetic inputs."""
from contextlib import redirect_stderr, redirect_stdout
from io import StringIO
from pathlib import Path
import hashlib
import json
import shutil
import struct
import sys
import tempfile
import threading
import unittest
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_first_start as runner


class CaseScheduling(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.out = Path(tmp.name)
        self.enterContext(redirect_stdout(StringIO()))
        self.enterContext(redirect_stderr(StringIO()))
        (self.out / "build.json").write_text('{"source_sha256":"frozen"}', encoding="utf-8")
        for obj, name, value in ((runner, "OUT", self.out), (runner.rpb, "ROOT", self.out),
                                 (runner, "source_hash", Mock(return_value="frozen")),
                                 (runner, "environment", Mock(return_value={"PATH": ""})),
                                 (runner, "firmware", Mock(return_value=(None, self.out / "build.json"))),
                                 (runner.shutil, "which", Mock(return_value="qemu")),
                                 (runner, "Computer", lambda name, env, qemu, template, report: report)):
            self.enterContext(patch.object(obj, name, value))

    def test_independent_cases_overlap_and_one_failure_still_fails_the_batch(self):
        together = threading.Barrier(2, timeout=5)

        def run(name, report):
            self.assertEqual(report["case"], name)
            together.wait()
            if name == "new":
                raise ValueError("unexpected marker")

        with patch.object(runner, "run", run), patch.object(sys, "argv", ["test", "--case", "new", "--case", "lost"]):
            self.assertEqual(runner.main(), 1)
        failed = json.loads((self.out / "new.json").read_text())
        self.assertFalse(failed["passed"])
        self.assertIn("unexpected marker", str(failed["error"]))
        self.assertTrue(json.loads((self.out / "lost.json").read_text())["passed"])

    def test_repeated_case_cannot_share_or_clear_state(self):
        state = self.out / "state"
        state.mkdir()
        with patch.object(runner, "run"), patch.object(sys, "argv", ["test", "--case", "new", "--case", "new"]):
            with self.assertRaises(SystemExit) as stopped:
                runner.main()
        self.assertEqual(stopped.exception.code, 2)
        self.assertTrue(state.is_dir())


class RecoveryWrites(unittest.TestCase):
    def setUp(self):
        self.image = b"recovery-body" * 73
        self.manifest = bytearray(runner.rpb.disk.MANIFEST_LEN)
        self.manifest[:8] = runner.rpb.disk.MANIFEST_MAGIC
        struct.pack_into("<IIIQQ", self.manifest, 8, 1, 2, len(self.image), 2, 1)
        self.manifest[36:68] = hashlib.sha256(self.image).digest()
        self.manifest = bytes(self.manifest)
        self.mapping = patch.dict(runner.rpb.disk.REGIONS, {"recovery-0": (2, 18)})
        self.mapping.start()
        self.addCleanup(self.mapping.stop)
        self.blank = bytes(25 * 512)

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
        self.assertEqual(image[2 * 512:18 * 512], bytes(16 * 512))
        self.assertEqual(image[18 * 512:18 * 512 + len(self.image)], self.image)
        self.assertEqual(whole[2 * 512:2 * 512 + len(self.manifest)], self.manifest)
        for before, after, stage in [(self.blank, image, "image"), (image, whole, "whole"),
                                     (whole, whole, "whole"), (self.blank, self.blank, "none")]:
            self.assertEqual(self.check(before, after, stage)["recovery_stage"], stage)

    def test_a_partial_copy_and_early_manifest_do_not_count(self):
        whole = self.written(self.blank, "whole")
        with self.assertRaises(ValueError):
            self.check(self.blank, whole, "image")
        partial = bytearray(self.written(self.blank, "image"))
        partial[18 * 512 + len(self.image) - 1] ^= 1
        with self.assertRaises(ValueError):
            self.check(self.blank, bytes(partial), "image")

    def test_each_payload_padding_and_outside_byte_is_checked(self):
        whole = self.written(self.blank, "whole")
        for at in [0, 2 * 512, 2 * 512 + len(self.manifest), 18 * 512,
                   18 * 512 + len(self.image), len(whole) - 1]:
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
        with tempfile.TemporaryDirectory() as folder, patch.object(runner.rpb, "screen"), \
                patch.object(runner, "OUT", Path(folder) / "retained"):
            computer = runner.Computer.__new__(runner.Computer)
            computer.state = Path(folder)
            (computer.state / "store.img").write_bytes(self.blank)
            (computer.state / "OVMF_VARS.fd").write_bytes(runner.pending())
            computer.name, computer.env, computer.qemu = "host", {}, "unused"
            computer.tpm, computer.enrollment, computer.report = None, None, {"starts": [], "source_sha256": "host-fixture"}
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
                    if kind == "malformed":
                        self.assertEqual(next((runner.OUT / "read-fault-evidence/host/read-fault-3").glob("*/*.log")).read_bytes(), b"bad")

    def test_raw_log_and_pending_evidence_survive_state_cleanup(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            state = root / "state"
            state.mkdir()
            variables = runner.pending(minimum=3, marked=1)
            (state / "store.img").write_bytes(self.blank)
            (state / "OVMF_VARS.fd").write_bytes(variables)
            log = state / "read.log"
            log.touch()
            evidence = root / "retained"
            result = runner.retain_read_fault(state, log, evidence, self.blank, variables, "source")
            shutil.rmtree(state)
            self.assertEqual(json.loads((Path(result["raw_write_log"]).parent / "evidence.json").read_text()), result)
            self.assertEqual(Path(result["raw_write_log"]).read_bytes(), b"")
            self.assertEqual(result["raw_write_log_sha256"], hashlib.sha256(b"").hexdigest())
            self.assertEqual(result["source_sha256"], "source")
            for label in ("before", "after"):
                self.assertEqual(Path(result[label]["ovmf_variables"]).read_bytes(), variables)
                self.assertEqual(result[label]["ovmf_sha256"], hashlib.sha256(variables).hexdigest())
                self.assertEqual(result[label]["disk_sha256"], hashlib.sha256(self.blank).hexdigest())
                pending = result[label]["pending"][0]
                self.assertEqual((pending["token_sha256"], pending["minimum"], pending["marked"]),
                                 (runner.HASH.hex(), 3, 1))

    def test_missing_input_or_malformed_pending_cannot_produce_evidence(self):
        with tempfile.TemporaryDirectory() as folder:
            state = Path(folder)
            log = state / "read.log"
            variables = runner.pending()
            for missing in ("log", "store", "variables"):
                for path, data in ((log, b""), (state / "store.img", self.blank), (state / "OVMF_VARS.fd", variables)):
                    path.write_bytes(data)
                {"log": log, "store": state / "store.img", "variables": state / "OVMF_VARS.fd"}[missing].unlink()
                with self.subTest(missing=missing), self.assertRaises(FileNotFoundError):
                    runner.retain_read_fault(state, log, state / "evidence", self.blank, variables, "source")
            (state / "OVMF_VARS.fd").write_bytes(runner.ik.record(runner.ik.PENDING, b"bad"))
            with self.assertRaises(ValueError):
                runner.retain_read_fault(state, log, state / "evidence", self.blank, variables, "source")
            self.assertFalse(list((state / "evidence").glob("*/evidence.json")))

    def test_same_case_and_start_number_preserve_both_distinct_retained_runs(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            state = root / "state"
            state.mkdir()
            variables = runner.pending()
            (state / "OVMF_VARS.fd").write_bytes(variables)
            log = state / "read-fault-1.log"
            evidence = root / "read-fault-evidence/recovery-read-image/read-fault-1"
            results = []
            for content in (b"first", b"second"):
                log.write_bytes(content)
                (state / "store.img").write_bytes(content)
                results.append(runner.retain_read_fault(state, log, evidence, content, variables, "same-source"))
            shutil.rmtree(state)
            self.assertNotEqual(results[0]["raw_write_log"], results[1]["raw_write_log"])
            for result, content in zip(results, (b"first", b"second")):
                retained = Path(result["raw_write_log"])
                self.assertEqual(retained.read_bytes(), content)
                self.assertEqual(result["raw_write_log_sha256"], hashlib.sha256(content).hexdigest())
                self.assertEqual(json.loads((retained.parent / "evidence.json").read_text()), result)
                for label in ("before", "after"):
                    self.assertEqual(Path(result[label]["ovmf_variables"]).read_bytes(), variables)
                    self.assertEqual(result[label]["disk_sha256"], hashlib.sha256(content).hexdigest())

    def test_each_read_failure_preserves_pending_then_reuses_the_filled_slot(self):
        for name, sector in (("recovery-read-manifest", 2), ("recovery-read-image", 18)):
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
