"""HOST_ONLY checks for the FR-R02 cold-start runner's parsing, verdict and bundle checks."""
import contextlib
import hashlib
import itertools
import json
import os
from pathlib import Path
import shutil
import sys
import tempfile
import unittest.mock
import zipfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_fr_r02_cold as cold

ROOT = Path(__file__).resolve().parents[2]
COLD = {"candidates": ["C3", "C6"], "count": 100, "ready_p95_max_s": 15.0, "boot_timeout_s": 30, "stop": {"stop_timeout_s": 5},
        "isolation": {"foreign_load_max": 0.05}}

BASE = [(flag, value) for flag in ("-device", "-object") for value in sorted(cold.PINNED_VALUES[flag])]
BASE_ARGS = [token for pair in BASE for token in pair]
BASE_LINES = "".join(f'        "{flag}", "{value}",\n' for flag, value in BASE)
SCRIPT = f'''    $arguments = @(
        "-L", ".",
        "-accel", $acceleratorArgument,
        "-m", "256M",
        "-display", "sdl",
        "-serial", "file:state/serial.txt",
{BASE_LINES}        "-no-reboot"
    )
'''


class ColdStartRunner(unittest.TestCase):
    def test_launcher_parity_replaces_only_accel_display_serial(self):
        self.assertEqual(cold.launcher_args(SCRIPT, "state/s.txt", "/q.sock"), [
            "-L", ".", "-accel", "kvm", "-m", "256M", "-display", "none",
            "-serial", "file:state/s.txt", *BASE_ARGS, "-no-reboot", "-qmp", "unix:/q.sock,server=on,wait=off"])

    def test_unknown_launcher_variable_is_refused(self):
        with self.assertRaises(ValueError):
            cold.launcher_args(SCRIPT.replace('"256M"', "$memory"), "s", "q")

    def test_nearest_rank(self):
        values = [float(v) for v in range(1, 101)]
        self.assertEqual((cold.nearest_rank(values, 50), cold.nearest_rank(values, 95)), (50.0, 95.0))
        self.assertEqual(cold.nearest_rank([3.0], 95), 3.0)

    def test_ready_marker_is_exact(self):
        def frame(mask):
            return f"WINDOW:INIT:SNAPSHOT:BEGIN\nWINDOW:INITMASK:{mask:020d}\nWINDOW:INIT:SNAPSHOT:END\n".encode()

        entry = b"KERNEL:ENTRY\n"
        self.assertFalse(cold.ready(frame(31), cold.NET))
        self.assertFalse(cold.ready(entry * 2 + frame(31), cold.NET))
        self.assertTrue(cold.ready(entry + frame(31), cold.NET))
        manifests = b"NET:MANIFEST:PASS\nWINDOW:MANIFEST:PASS\n"
        startup = entry + manifests
        self.assertFalse(cold.ready(frame(255), cold.NET, True))
        self.assertFalse(cold.ready(entry + frame(255), cold.NET, True))
        self.assertFalse(cold.ready(entry * 2 + manifests + frame(255), cold.NET, True))
        self.assertFalse(cold.ready(startup + frame(255) + manifests, cold.NET, True))
        self.assertTrue(cold.ready(startup + frame(31) + frame(255), cold.NET, True))
        for raw in (frame(31), frame(63), frame(310), frame(255)[:-2], frame(255) + frame(31),
                    b"noise" + frame(255), frame(255).split(b"\n", 1)[1]):
            self.assertFalse(cold.ready(startup + raw, cold.NET, True))
        self.assertFalse(cold.ready(startup + frame(255) + b"WINDOW:FAULT_SLOT:00000000000000000011\n", cold.NET, True))
        self.assertFalse(cold.ready(entry + frame(310), cold.PLAIN))
        with self.assertRaises(ValueError):
            cold.ready(frame(31), "native-window-session-probe")

    def test_stop_command_and_exit_share_one_deadline(self):
        for clock in ([0, 1, 2, 3, 8.1], [0, 1, 2, 3, 7, 8.1]):
            record = self.boot(clock=iter(clock))
            self.assertFalse(record["passed"])
            self.assertIn("stop_timeout_s", record["failure"])

    def test_network_args_match_the_launcher(self):
        script = (ROOT / "tools/windows-qemu/Start-BaryonOS.ps1").read_text("utf-8")
        args = cold.launcher_args(script, "s", "q", cold.NET)
        self.assertIn("-netdev", args)
        self.assertNotIn("-nic", args)
        for flag, value in zip(cold.NETWORK[::2], cold.NETWORK[1::2]):
            self.assertIn(f'"{flag}", "{value}"', script)
        with self.assertRaises(ValueError):
            cold.launcher_args(script.replace("restrict=off", "restrict=on"), "s", "q", cold.NET)

    def test_each_bundle_format_gets_its_own_vga_device_and_reviewed_launcher(self):
        current = (ROOT / "tools/windows-qemu/Start-BaryonOS.ps1").read_text("utf-8")
        # Exact bytes of the last SeaBIOS-format launcher, as carried by pre-change candidates.
        legacy = (ROOT / "tools/tests/data/fr-r02-legacy-Start-BaryonOS.ps1").read_text("utf-8")
        self.assertEqual(hashlib.sha256(legacy.encode()).hexdigest(), cold.LEGACY_LAUNCHER_SHA256)
        for feature in (cold.PLAIN, cold.NET):
            with self.subTest(feature=feature):
                new_args = cold.launcher_args(current, "s", "q", feature, cold.OVMF_ONLY)
                old_args = cold.launcher_args(legacy, "s", "q", feature, cold.LEGACY_SEABIOS)
                self.assertIn("VGA,vgamem_mb=4,romfile=", new_args)
                self.assertNotIn("VGA,vgamem_mb=16,romfile=VGA.rom", new_args)
                self.assertIn("VGA,vgamem_mb=16,romfile=VGA.rom", old_args)
                self.assertNotIn("-bios", new_args + old_args)
                # Only the VGA option ROM and read-only boot source differ.
                old_disk = "if=virtio,index=0,format=raw,readonly=on,file=fat:esp"
                new_disk = "if=virtio,index=0,format=raw,readonly=on,file=boot.img"
                self.assertEqual(old_args.count(old_disk), 1)
                self.assertEqual(new_args.count(new_disk), 1)
                self.assertEqual([new_disk if a == old_disk else a for a in old_args if not a.startswith("VGA,")],
                                 [a for a in new_args if not a.startswith("VGA,")])
                # A launcher of one format never runs under the other format's pins.
                for script, firmware in ((current, cold.LEGACY_SEABIOS), (legacy, cold.OVMF_ONLY)):
                    with self.assertRaises(ValueError):
                        cold.launcher_args(script, "s", "q", feature, firmware)
        with self.assertRaisesRegex(ValueError, "unreviewed network launcher"):
            cold.launcher_args(legacy + "# unreviewed\n", "s", "q", cold.NET, cold.LEGACY_SEABIOS)
        with self.assertRaises(ValueError):
            cold.launcher_args(current, "s", "q", cold.PLAIN, "unknown")

    def test_bundle_firmware_format_is_complete_and_never_mixed(self):
        base = {"OVMF_CODE.fd", "OVMF_VARS.template.fd", "esp/kernel.elf", "licenses/OVMF-COPYRIGHT"}
        new = {"licenses/OVMF-edk2-License.txt", "licenses/OVMF-OpenSSL-LICENSE.txt"}
        old = {"bios-256k.bin", "VGA.rom"}
        self.assertEqual(cold.bundle_firmware(base | new), cold.OVMF_ONLY)
        self.assertEqual(cold.bundle_firmware(base | old), cold.LEGACY_SEABIOS)
        self.assertEqual(cold.bundle_firmware(base | old | {"licenses/SeaBIOS-COPYRIGHT"}), cold.LEGACY_SEABIOS)
        for names in (base, base | {"VGA.rom"}, base | {"bios-256k.bin"}, base | {"licenses/OVMF-edk2-License.txt"},
                      base | new | {"VGA.rom"}, base | new | old, base | new | {"licenses/SeaBIOS-COPYRIGHT"},
                      base | {"licenses/OVMF-OpenSSL-LICENSE.txt"} | old):
            with self.subTest(names=sorted(names - base)), self.assertRaisesRegex(ValueError, "mixed"):
                cold.bundle_firmware(names)

    def test_the_shipped_launcher_passes_the_option_allowlist(self):
        script = (ROOT / "tools/windows-qemu/Start-BaryonOS.ps1").read_text("utf-8")
        args = cold.launcher_args(script, "state/s.txt", "/q.sock")
        self.assertIn("if=virtio,index=0,format=raw,readonly=on,file=boot.img", args)
        self.assertNotIn("file=fat:esp", " ".join(args))

    def test_pinned_device_and_object_entries_cannot_be_dropped_or_duplicated(self):
        script = (ROOT / "tools/windows-qemu/Start-BaryonOS.ps1").read_text("utf-8")
        # Positive control: the shipped launcher passes device validation for PLAIN.
        args = cold.launcher_args(script, "s", "q")
        lines = script.splitlines(keepends=True)
        start = lines.index("    $arguments = @(\n") + 1
        end = lines.index("    )\n", start)
        for flag, value in BASE:
            self.assertIn(value, args)
            needle = f'"{flag}", "{value}"'
            # Match the parser's own normalisation, so the trailing-comma-free
            # final array item is found and mutated like every other entry.
            hits = [index for index, line in enumerate(lines)
                    if line.strip().rstrip(",") == needle]
            self.assertEqual(len(hits), 1, f"expected one launcher line for {needle}")
            index = hits[0]
            # Rebuild just the base array to preserve valid separators even
            # when the last device is omitted or duplicated.
            for count in (0, 2):
                block = lines[start:index] + [lines[index]] * count + lines[index + 1:end]
                base = ",\n".join(line.rstrip().removesuffix(",") for line in block) + "\n"
                mutated = "".join(lines[:start]) + base + "".join(lines[end:])
                with self.subTest(entry=needle, count=count), self.assertRaises(ValueError):
                    cold.launcher_args(mutated, "s", "q")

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

    def test_base_launcher_cannot_select_other_backends_or_malformed_keys(self):
        for flag, value in [
            ("-nic", "bridge,br=test"),
            ("-nic", "tap,script=x"),
            ("-device", "usb-host,hostbus=1,hostaddr=2"),
            ("-device", "VGA,vgamem_mb=32,romfile="),
            ("-device", "VGA,vgamem_mb=16,romfile=VGA.rom"),
            ("-object", "rng-builtin,id=other"),
            ("-drive", "if=virtio,bad/key=x,file=fat:esp"),
            ("-drive", "if=virtio,=x,file=fat:esp"),
        ]:
            with self.subTest(flag=flag, value=value), self.assertRaises(ValueError):
                cold.launcher_args(SCRIPT.replace('"-no-reboot"', f'"{flag}", "{value}"'), "s", "q")
        cold.check_options(["-nic", "none", *BASE_ARGS])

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

    def boot(self, tail=b"POWER:S5:WRITE\n", clock=None, entries=1, feature=cold.PLAIN, early_exit=None, apps=False):
        """Host-only transcript replay. Expose the supplied tail only after the requested key."""
        class Process:
            pid, code = 0, early_exit
            def poll(self): return self.code
            def kill(self): self.code = -9
            def wait(self, timeout=None):
                self.code = 0
                return 0

        class Qmp:
            def __init__(self, *args): pass
            def close(self): pass
            def command(self, name, arguments=None):
                if name == "screendump":
                    Path(arguments["filename"]).write_bytes(b"frame")
                elif (name, arguments) == cold.STOP["key"]:
                    with console.open("ab") as replay:
                        replay.write(tail)

        with tempfile.TemporaryDirectory() as folder, contextlib.ExitStack() as stack:
            bundle = Path(folder) / "bundle"
            (bundle / "state").mkdir(parents=True)
            (bundle / "state/volume.img").write_bytes(b"volume")
            console = bundle / "state/serial-001.txt"
            preamble = b"NET:MANIFEST:PASS\nWINDOW:MANIFEST:PASS\n" if apps else b""
            mask = 255 if apps else 31
            fields = (("INIT_PID", 1), ("INITMASK", mask), ("INIT_STARTED", 1),
                      ("STORAGE_STATE", 1), ("GENERATION", 1), ("RECOVERIES", 0), ("REBIND_ACKS", 0))
            snapshot = (b"WINDOW:INIT:SNAPSHOT:BEGIN\n"
                        + b"".join(f"WINDOW:{name}:{value:020d}\n".encode() for name, value in fields)
                        + b"WINDOW:INIT:SNAPSHOT:END\n")
            console.write_bytes(b"KERNEL:ENTRY\n" * entries + preamble + snapshot)
            fakes = {"Qmp": Qmp, "core_busy": lambda cores: (0, 1), "ppm": lambda data: (2, 1, b"\0" * 3 + b"\xff" * 3),
                     "process_usage": lambda pid: {"vm_rss_kib": 1, "vm_hwm_kib": 1, "cpu_ticks": 0}}
            for name, value in fakes.items():
                stack.enter_context(unittest.mock.patch.object(cold, name, value))
            spawn = stack.enter_context(unittest.mock.patch.object(cold.subprocess, "Popen", return_value=Process()))
            stack.enter_context(unittest.mock.patch.object(cold.volume_disk, "analyse", lambda data, scope=None: None))
            if clock:
                stack.enter_context(unittest.mock.patch.object(cold.time, "monotonic", side_effect=clock))
            script = (ROOT / "tools/windows-qemu/Start-BaryonOS.ps1").read_text("utf-8")
            result = cold.boot(1, bundle, "qemu", script, [0], COLD, "key", {}, feature, apps=apps)
            self.command = spawn.call_args.args[0]
            return result

    def test_apps_f10_requires_key_erasure_before_cleanup_and_poweroff(self):
        lock = b"SYSTEM:LOCK:LOCKED\n"
        cleanup = (b"WINDOW:LIVE_PROCESSES:00000000000000000000\n"
                   b"WINDOW:LIVE_HANDLES:00000000000000000000\n"
                   b"WINDOW:CLEANUP:PASS\nWINDOW:CASE:PASS\nM1:PASS\n")
        stop = b"POWER:S5:WRITE\n"
        self.assertTrue(self.boot(feature=cold.NET, apps=True, tail=lock + cleanup + stop)["passed"])
        for bad in (cleanup, lock, lock * 2 + cleanup, cleanup + lock,
                    lock + cleanup.replace(b"00000000\n", b"00000001\n")):
            with self.subTest(events=bad):
                self.assertFalse(self.boot(feature=cold.NET, apps=True, tail=bad + stop)["passed"])

    def test_network_boot_creates_private_user_and_network_namespaces(self):
        self.assertTrue(self.boot(feature=cold.NET)["passed"])
        self.assertEqual(self.command[:6], ["unshare", "--user", "--map-root-user", "--net", "--", "taskset"])
        self.assertTrue(self.boot()["passed"])
        self.assertEqual(self.command[0], "taskset")

    def test_restarts_before_and_after_readiness_fail_the_boot(self):
        for record in (self.boot(entries=2), self.boot(tail=b"KERNEL:ENTRY\nPOWER:S5:WRITE\n")):
            self.assertFalse(record["passed"])
            self.assertIn("KERNEL:ENTRY", record["failure"])

    def test_early_exit_is_not_a_timeout(self):
        for status in (0, 35, -9):
            with self.subTest(status=status):
                record = self.boot(early_exit=status)
                self.assertFalse(record["passed"])
                self.assertEqual(record["raw_exit"], status)
                self.assertIn("before readiness", record["failure"])

    def test_spawn_failure_is_retained_and_stops_the_series(self):
        with tempfile.TemporaryDirectory() as folder, contextlib.ExitStack() as stack:
            root = Path(folder)
            archive = root / "cold.zip"
            files = {"Start-Test.ps1": SCRIPT, "OVMF_VARS.template.fd": "vars", "volume.empty.img": "empty",
                     "licenses/OVMF-edk2-License.txt": "edk2", "licenses/OVMF-OpenSSL-LICENSE.txt": "openssl"}
            manifest = {
                "kernel_feature": cold.PLAIN, "loader_feature": "desktop-mode", "source_commit": "a" * 40,
                "files": {name: {"sha256": hashlib.sha256(value.encode()).hexdigest()}
                          for name, value in files.items()},
            }
            with zipfile.ZipFile(archive, "w") as out:
                out.writestr("manifest.json", json.dumps(manifest))
                for name, value in files.items():
                    out.writestr(name, value)
            argv = ["runner", "--zip", str(archive), "--expected-zip-sha256", cold.sha256(archive),
                    "--label", "dev", "--count", "2", "--cores", str(min(os.sched_getaffinity(0))), "--stop", "key"]
            stack.enter_context(unittest.mock.patch.object(cold, "BUILD", root))
            stack.enter_context(unittest.mock.patch.object(cold, "environment", return_value={"PATH": ""}))
            stack.enter_context(unittest.mock.patch.object(sys, "argv", argv))
            stack.enter_context(unittest.mock.patch.object(shutil, "which", return_value="qemu"))
            stack.enter_context(unittest.mock.patch.object(cold.subprocess, "check_output", return_value="QEMU"))
            spawn = stack.enter_context(unittest.mock.patch.object(cold.subprocess, "Popen", side_effect=OSError("spawn")))
            self.assertEqual(cold.main(), 1)
            spawn.assert_called_once()
            report = json.loads(next(root.glob("run/*/report.json")).read_text())
            self.assertFalse(report["measured"] or report["passed"])
            self.assertEqual(len(report["boots"]), 1)
            self.assertIn("OSError: spawn", report["boots"][0]["failure"])

    @unittest.skipUnless(hasattr(os, "sched_getaffinity"), "Linux runner")
    def test_wrong_candidate_digest_stops_before_extraction(self):
        with tempfile.TemporaryDirectory() as tmp:
            archive = Path(tmp) / "candidate.zip"
            archive.write_bytes(b"unexpected archive")
            argv = ["runner", "--zip", str(archive), "--expected-zip-sha256", "0" * 64,
                    "--label", "dev", "--cores", str(min(os.sched_getaffinity(0))), "--stop", "key"]
            with (unittest.mock.patch.object(cold, "BUILD", Path(tmp)),
                  unittest.mock.patch.object(sys, "argv", argv),
                  unittest.mock.patch.object(cold, "environment", return_value={"PATH": ""}),
                  unittest.mock.patch.object(shutil, "which", return_value="qemu"),
                  unittest.mock.patch.object(zipfile, "ZipFile") as extract):
                with self.assertRaisesRegex(ValueError, "expected candidate digest"):
                    cold.main()
                extract.assert_not_called()
                self.assertFalse((Path(tmp) / "run").exists())

    def test_a_clean_boot_passes(self):
        self.assertTrue(self.boot()["passed"])

    def test_raw_zero_without_one_guest_shutdown_marker_is_insufficient(self):
        for suffix in (b"", b"POWER:S5:WRITE\n" * 2, b"other:POWER:S5:WRITE\n"):
            record = self.boot(tail=suffix)
            self.assertEqual(record["raw_exit"], 0)
            self.assertFalse(record["passed"])
            self.assertIn("shutdown marker", record["failure"])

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
