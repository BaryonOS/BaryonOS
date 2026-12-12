"""HOST_ONLY checks for the FR-R02 cold-start runner's parsing, verdict and bundle checks."""
import contextlib
import hashlib
import itertools
import json
from pathlib import Path
import shutil
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_fr_r02_cold as cold

ROOT = Path(__file__).resolve().parents[2]
COLD = {"count": 100, "ready_p95_max_s": 15.0, "boot_timeout_s": 30, "stop": {"stop_timeout_s": 5},
        "isolation": {"foreign_load_max": 0.05}}

SCRIPT = '''    $arguments = @(
        "-L", ".",
        "-accel", $acceleratorArgument,
        "-m", "256M",
        "-display", "sdl",
        "-serial", "file:state/serial.txt",
        "-no-reboot"
    )
'''


class ColdStartRunner(unittest.TestCase):
    def test_launcher_parity_replaces_only_accel_display_serial(self):
        self.assertEqual(cold.launcher_args(SCRIPT, "state/s.txt", "/q.sock"), [
            "-L", ".", "-accel", "kvm", "-m", "256M", "-display", "none",
            "-serial", "file:state/s.txt", "-no-reboot", "-qmp", "unix:/q.sock,server=on,wait=off"])

    def test_unknown_launcher_variable_is_refused(self):
        with self.assertRaises(ValueError):
            cold.launcher_args(SCRIPT.replace('"256M"', "$memory"), "s", "q")

    def test_nearest_rank(self):
        values = [float(v) for v in range(1, 101)]
        self.assertEqual((cold.nearest_rank(values, 50), cold.nearest_rank(values, 95)), (50.0, 95.0))
        self.assertEqual(cold.nearest_rank([3.0], 95), 3.0)

    def test_ready_marker_is_exact(self):
        self.assertTrue(cold.READY.search(b"x\nWINDOW:INITMASK:00000000000000000031\n"))
        self.assertFalse(cold.READY.search(b"WINDOW:INITMASK:00000000000000000310\n"))

    def test_the_shipped_launcher_passes_the_option_allowlist(self):
        script = (ROOT / "tools/windows-qemu/Start-BaryonOS.ps1").read_text("utf-8")
        self.assertIn("file=fat:esp", " ".join(cold.launcher_args(script, "state/s.txt", "/q.sock")))

    def test_host_paths_and_unknown_options_are_refused(self):
        for line in ['"-drive", "if=virtio,format=raw,file=/etc/passwd"', '"-drive", "if=virtio,file=../out.img"',
                     '"-object", "rng-random,id=r,filename=/dev/urandom"', '"-device", "loader,file=C:\\boot.bin"',
                     '"-nic", "user,hostfwd=tcp::2222-:22"', '"-kernel", "kernel.elf"', '"-drive", "disk.img"',
                     '"-machine", "q35,dumpdtb=/tmp/x.dtb"']:
            with self.subTest(line=line), self.assertRaises(ValueError):
                cold.launcher_args(SCRIPT.replace('"-no-reboot"', line + ',\n        "-no-reboot"'), "s", "q")
        with self.assertRaises(ValueError):
            cold.launcher_args(SCRIPT.replace('"-L", "."', '"-L", "/usr/share/qemu"'), "s", "q")
        cold.launcher_args(SCRIPT.replace('"-no-reboot"', '"-drive", "if=virtio,readonly=on,file=fat:esp",\n'
                                          '        "-no-reboot"'), "s", "q")

    def test_manifest_must_cover_every_file_and_name_one_launcher(self):
        def check(files, listed=None, hashes=None):
            with tempfile.TemporaryDirectory() as folder:
                bundle = Path(folder)
                for name, data in files.items():
                    (bundle / name).parent.mkdir(parents=True, exist_ok=True)
                    (bundle / name).write_bytes(data)
                (bundle / "manifest.json").write_text("{}")
                manifest = {"files": {name: {"sha256": (hashes or {}).get(name, hashlib.sha256(data).hexdigest())}
                                      for name, data in files.items() if listed is None or name in listed}}
                for name in set(listed or ()) - set(files):
                    manifest["files"][name] = {"sha256": "0" * 64}
                return cold.check_bundle(bundle, manifest)
        good = {"Start-BaryonOS.ps1": b"launcher", "esp/kernel.elf": b"elf"}
        self.assertEqual(check(good), "launcher")
        for files, listed, hashes in [
                (good, {"Start-BaryonOS.ps1"}, None),  # the kernel is not listed
                (good, set(), None),  # empty manifest
                (good, set(good) | {"OVMF_CODE.fd"}, None),  # listed but missing
                (good, None, {"esp/kernel.elf": "0" * 64}),  # changed file
                (dict(good, **{"Start-Other.ps1": b"x"}), None, None),  # two launchers
                ({"esp/kernel.elf": b"elf"}, None, None)]:  # no launcher
            with self.subTest(listed=listed, hashes=hashes, files=sorted(files)), self.assertRaises(ValueError):
                check(files, listed, hashes)

    def test_a_reduced_count_never_passes_and_a_host_quit_is_never_measured(self):
        self.assertTrue(cold.series_passed([1.0] * 100, 100, COLD))
        self.assertFalse(cold.series_passed([1.0] * 3, 3, COLD))
        self.assertFalse(cold.series_passed([1.0] * 99, 100, COLD))
        self.assertTrue(cold.measured("C6", 100, "key", COLD))
        for label, count, stop in [("C6", 100, "quit"), ("C6", 3, "key"), ("dev", 100, "key")]:
            self.assertFalse(cold.measured(label, count, stop, COLD), (label, count, stop))

    def boot(self, tail=b"", clock=None):
        """One boot against a fake QEMU whose serial log gets `tail` appended when it stops."""
        class Process:
            pid, code = 0, None
            def poll(self): return self.code
            def kill(self): self.code = -9
            def wait(self, timeout=None):
                with open(console, "ab") as log:
                    log.write(tail)
                self.code = 0
                return 0

        class Qmp:
            def __init__(self, *args): pass
            def close(self): pass
            def command(self, name, arguments=None):
                if name == "screendump":
                    Path(arguments["filename"]).write_bytes(b"frame")

        with tempfile.TemporaryDirectory() as folder, contextlib.ExitStack() as stack:
            bundle = Path(folder) / "bundle"
            (bundle / "state").mkdir(parents=True)
            (bundle / "state/volume.img").write_bytes(b"volume")
            console = bundle / "state/serial-001.txt"
            console.write_bytes(b"WINDOW:INITMASK:00000000000000000031\n")
            fakes = {"Qmp": Qmp, "core_busy": lambda cores: (0, 1), "ppm": lambda data: (2, 1, b"\0" * 3 + b"\xff" * 3),
                     "process_usage": lambda pid: {"vm_rss_kib": 1, "vm_hwm_kib": 1, "cpu_ticks": 0}}
            for name, value in fakes.items():
                stack.enter_context(mock.patch.object(cold, name, value))
            stack.enter_context(mock.patch.object(cold.subprocess, "Popen", lambda *args, **kwargs: Process()))
            stack.enter_context(mock.patch.object(cold.volume_disk, "analyse", lambda data: None))
            if clock:
                stack.enter_context(mock.patch.object(cold.time, "monotonic", side_effect=clock))
            return cold.boot(1, bundle, "qemu", SCRIPT, [0], COLD, "key", {})

    def test_a_clean_boot_passes(self):
        self.assertTrue(self.boot()["passed"])

    def test_a_failure_after_the_ready_marker_fails_the_boot(self):
        record = self.boot(tail=b"WINDOW:FAIL:late\n")
        self.assertFalse(record["passed"])
        self.assertIn("after the ready marker", record["failure"])

    def test_a_ready_marker_seen_after_the_boot_timeout_fails_the_boot(self):
        record = self.boot(clock=itertools.chain([0.0], itertools.repeat(31.0)))
        self.assertFalse(record["passed"])
        self.assertIn("TimeoutError", record["failure"])

    @unittest.skipUnless(shutil.which("pwsh"), "PowerShell (pwsh) is not installed")
    def test_the_bundle_varstore_helper_runs_on_the_persistent_store(self):
        with tempfile.TemporaryDirectory() as folder:
            (Path(folder) / "VarStore.ps1").write_text(
                'function Update-BaryonOSVarStore($Path, $Template) '
                '{ [pscustomobject]@{ Reset = $true; Message = "$Path|$Template|$(Get-Location)" } }')
            result = cold.tidy_store(shutil.which("pwsh"), Path(folder))
        self.assertEqual(result, {"Reset": True, "Message": f"state/OVMF_VARS.fd|OVMF_VARS.template.fd|{folder}"})


if __name__ == "__main__":
    unittest.main()
