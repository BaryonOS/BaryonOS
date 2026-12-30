"""Synthetic host tests for fixture ordering and whole-disk evidence only."""
import importlib.util
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tools"))
spec = importlib.util.spec_from_file_location("ahci_guest_probe_runner", Path(__file__).with_name("run.py"))
runner = importlib.util.module_from_spec(spec)
spec.loader.exec_module(runner)


class Protocol:
    def __init__(self, status=None, fail=None):
        self.trace = []
        self.status = status if status is not None else {"running": False, "status": "paused"}
        self.fail = fail
        self.closed = False

    def command(self, name, args=None):
        self.trace.append((name, args))
        if name == self.fail:
            raise RuntimeError("synthetic QMP failure")
        return self.status if name == "query-status" else {}

    def close(self):
        self.closed = True


class Evidence(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        (ROOT / "build/e287-runner").mkdir(parents=True, exist_ok=True)
        cls.before = runner.initial_disk()
        cls.after = bytearray(cls.before)
        cls.after[4096:4608] = bytes((0xa5 ^ (i * 13)) & 255 for i in range(512))

    def test_exact_sector_mutation_and_whole_disk(self):
        self.assertTrue(runner.disk_matches(self.before, self.after, False))
        self.assertFalse(runner.disk_matches(self.before, self.before, False))
        for offset in (0, 7*512, 4096, 4608, runner.SIZE-1):
            changed = bytearray(self.after)
            changed[offset] ^= 1
            self.assertFalse(runner.disk_matches(self.before, changed, False), offset)
        self.assertFalse(runner.disk_matches(self.before, self.after[:-1], False))

    def test_preexisting_must_leave_every_byte_unchanged(self):
        self.assertTrue(runner.disk_matches(self.before, self.before, True))
        self.assertFalse(runner.disk_matches(self.before, self.after, True))

    def test_marker_oracle_is_ordered_unique_and_exit_bound(self):
        lines = runner.BOOT + runner.POSITIVE
        out = "\n".join(lines)
        self.assertTrue(runner.guest_pass(33, out, False, False))
        for mutated in (lines[1:], lines + ("M1:PASS",), lines + (runner.POSITIVE[1],),
                        tuple(reversed(lines)), lines + ("AHCI:GUEST:FAIL",),
                        lines + ("M6A:PASS",)):
            self.assertFalse(runner.guest_pass(33, "\n".join(mutated), False, False))
        self.assertFalse(runner.guest_pass(35, out, False, False))
        self.assertFalse(runner.guest_pass(33, out, True, False))

    def test_negative_requires_refusal_and_no_success(self):
        out = "\n".join(runner.BOOT + runner.NEGATIVE)
        self.assertTrue(runner.guest_pass(35, out, False, True))
        for changed in (out + "\nM1:PASS", out + "\nAHCI:GUEST:READY", ""):
            self.assertFalse(runner.guest_pass(35, changed, False, True))
        self.assertFalse(runner.guest_pass(33, out, False, True))

    def observe(self, protocol, lines=runner.POSITIVE[:2]):
        observer = runner.FreshHba(Path("not-a-real-qmp-socket"))
        with patch.object(runner, "Qmp", return_value=protocol):
            for line in lines:
                observer(line, None, 100)
        return observer

    def test_fresh_hba_only_after_absent_ready_pause_verified(self):
        protocol = Protocol()
        observer = self.observe(protocol)
        self.assertTrue(observer.attached)
        self.assertTrue(protocol.closed)
        self.assertEqual(protocol.trace, [("stop", None), ("query-status", None),
            ("device_add", runner.HBA), ("device_add", runner.DISK), ("cont", None)])

    def test_ready_before_absent_and_duplicates_never_attach(self):
        for lines in ((runner.POSITIVE[1],), (runner.POSITIVE[0],)*2):
            protocol = Protocol()
            with self.assertRaises(ValueError):
                self.observe(protocol, lines)
            self.assertEqual(protocol.trace, [])
        with self.assertRaises(ValueError):
            self.observe(Protocol(), runner.POSITIVE[:2] + (runner.POSITIVE[1],))

    def test_unpaused_or_malformed_status_never_attaches_or_continues(self):
        for status in ({}, {"running": True, "status": "paused"},
                       {"running": False, "status": "running"}):
            protocol = Protocol(status)
            with self.assertRaises(ValueError):
                self.observe(protocol)
            self.assertEqual([x[0] for x in protocol.trace], ["stop", "query-status"])
            self.assertTrue(protocol.closed)

    def test_failed_add_never_resumes_guest(self):
        protocol = Protocol(fail="device_add")
        with self.assertRaises(RuntimeError):
            self.observe(protocol)
        self.assertNotIn(("cont", None), protocol.trace)
        self.assertTrue(protocol.closed)

    def test_execute_observer_failure_kills_and_waits_for_child(self):
        child = []
        def observer(line, process, deadline):
            child.append(process)
            self.assertEqual(line, "synthetic-ready")
            raise ValueError("synthetic observer refusal")
        with self.assertRaisesRegex(ValueError, "synthetic observer refusal"):
            runner.execute([sys.executable, "-u", "-c",
                "import time; print('synthetic-ready',flush=True); time.sleep(20)"],
                dict(os.environ), timeout=2, observer=observer)
        self.assertEqual(len(child), 1)
        self.assertIsNotNone(child[0].poll())

    def test_run_case_keeps_guarded_runtime_disk_separate_from_ahci_target(self):
        import m6_disk
        with tempfile.TemporaryDirectory(prefix="host-only-", dir=ROOT / "build/e287-runner") as tmp:
            build = Path(tmp)
            (build / "esp/EFI/BOOT").mkdir(parents=True)
            kernel = build / "esp/kernel.elf"
            loader = build / "esp/EFI/BOOT/BOOTX64.EFI"
            kernel.write_bytes(b"synthetic host test kernel")
            loader.write_bytes(b"synthetic host test loader")
            firmware = build / "synthetic-firmware.fd"
            firmware.write_bytes(b"synthetic firmware")
            (build / "manifest.json").write_text(json.dumps({
                "kernel_feature": "test-m6a-ahci-guest", "loader_feature": None,
                "source_sha256": "synthetic-source", "kernel": {"sha256": runner.sha256(kernel)},
                "loader": {"sha256": runner.sha256(loader)}}), encoding="utf-8")
            observed = []
            def execute(args, env, *, capture_directory, observer, timeout):
                drives = [args[i+1] for i, arg in enumerate(args) if arg == "-drive"]
                runtime = next(x for x in drives if "id=m6-test," in x)
                target = next(x for x in drives if "id=ahci-test-disk," in x)
                self.assertNotEqual(runtime.split("file=", 1)[1], target.split("file=", 1)[1])
                runtime_path = ROOT / runtime.split("file=", 1)[1]
                self.assertEqual(json.loads((runtime_path.parent / "volume.json").read_text())["bdf"], "00:05.0")
                self.assertIn("virtio-blk-pci,drive=m6-test,id=m6blk,addr=0x5,disable-legacy=on,num-queues=1,queue-size=8,serial=NOS-M6A-TEST", args)
                self.assertEqual(args[args.index("-nic")+1], "none")
                preexisting = observer is None
                if not preexisting:
                    observer.attached = True  # Explicit host adapter, not QMP/native evidence.
                    (capture_directory / "test-disk.img").write_bytes(self.after)
                observed.append(preexisting)
                out = "\n".join(runner.BOOT + (runner.NEGATIVE if preexisting else runner.POSITIVE))
                (capture_directory / "serial.txt").write_text(out, encoding="utf-8")
                (capture_directory / "stderr.txt").write_text("", encoding="utf-8")
                return 35 if preexisting else 33, out, "", False, {}
            with patch.object(runner, "BUILD", build), patch.object(m6_disk, "BUILD", build), \
                 patch.object(runner, "source_hash", return_value="synthetic-source"), \
                 patch.object(runner, "firmware", return_value=(firmware, firmware)), \
                 patch.object(runner, "environment", return_value=dict(os.environ)), \
                 patch.object(runner, "initial_disk", return_value=self.before), \
                 patch.object(runner.shutil, "which", return_value="host-only-qemu"), \
                 patch.object(runner.subprocess, "check_output", return_value="host-only-version"), \
                 patch.object(runner, "execute", side_effect=execute), patch("builtins.print"):
                report = runner.run()
            self.assertTrue(report["passed"])
            self.assertEqual(observed, [False, True])


if __name__ == "__main__":
    unittest.main()
