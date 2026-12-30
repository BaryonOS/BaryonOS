"""Host checks for the ordering and budgets of the interactive L02 runner."""
import contextlib
import io
import json
from pathlib import Path
import sys
import tempfile
import unittest
import unittest.mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import build
import run_fpu
import run_window_qsim as runner


def init_snapshot(state=1):
    fields = (("INIT_PID", 1), ("INITMASK", 255), ("INIT_STARTED", 1),
              ("STORAGE_STATE", state), ("GENERATION", 1), ("RECOVERIES", 0), ("REBIND_ACKS", 0))
    return ["WINDOW:INIT:SNAPSHOT:BEGIN", *(f"WINDOW:{name}:{value:020d}" for name, value in fields),
            "WINDOW:INIT:SNAPSHOT:END"]


def transcript():
    lines = ["KERNEL:ENTRY", "QSIMJOB:MANIFEST:PASS", f"QSIMJOB:SERVICE_PID:{13:020d}",
             f"QSIMJOB:CLIENT_PID:{14:020d}", "WINDOW:MANIFEST:PASS", *init_snapshot()]
    for sequence in (1, 2):
        values = (sequence, 15, 7, 7, 16384, 1, 1, 2, 1024, 15, 100)
        lines.extend(f"QSIMJOB:{field}:{value:020d}" for field, value in zip(runner.FIELDS, values, strict=True))
    lines += [f"QSIMJOB:SESSION_ALIVE_TICKS:{12:020d}", "SYSTEM:LOCK:LOCKED",
              f"QSIMJOB:CLEANUP_FRAMES:{50:020d}", "QSIMJOB:CLEANUP:PASS", "WINDOW:LIVE_PROCESSES:" + "0" * 20,
              "WINDOW:LIVE_HANDLES:" + "0" * 20, "WINDOW:CLEANUP:PASS", "WINDOW:CASE:PASS",
              "M1:PASS", "POWER:S5:WRITE"]
    return "\n".join(lines) + "\n"


class DesktopQuantum(unittest.TestCase):
    def test_result_pixels_are_taken_only_after_they_stop_changing(self):
        started, torn, result = b"started", b"torn", b"result"
        frames = iter([started, torn, result, result, b"later"])
        self.assertEqual(runner.settled(lambda: next(frames), runner.time.monotonic() + 60, pause=0), result)
        endless = iter(range(10**9))
        with self.assertRaisesRegex(TimeoutError, "kept changing"):
            runner.settled(lambda: next(endless), runner.time.monotonic() + 0.05, pause=0)

    def test_complete_pid_pair_and_session_lifetime_are_required(self):
        raw = transcript()
        self.assertEqual([run["JOB_TICKS"] for run in runner.validate_serial(raw, 0)], [100, 100])
        for line in (f"QSIMJOB:SERVICE_PID:{13:020d}", f"QSIMJOB:CLIENT_PID:{14:020d}",
                     f"QSIMJOB:SESSION_ALIVE_TICKS:{12:020d}", f"QSIMJOB:CLEANUP_FRAMES:{50:020d}"):
            with self.subTest(line=line), self.assertRaises(ValueError):
                runner.validate_serial(raw.replace(line + "\n", ""), 0)

    def test_wrong_principals_or_zero_liveness_and_cleanup_are_rejected(self):
        raw = transcript()
        cases = (
            ("service identity", f"QSIMJOB:SERVICE_PID:{13:020d}", f"QSIMJOB:SERVICE_PID:{14:020d}"),
            ("client identity", f"QSIMJOB:CLIENT_PID:{14:020d}", f"QSIMJOB:CLIENT_PID:{13:020d}"),
            ("cleanup frames zero", f"QSIMJOB:CLEANUP_FRAMES:{50:020d}", f"QSIMJOB:CLEANUP_FRAMES:{0:020d}"),
            ("alive ticks zero", f"QSIMJOB:SESSION_ALIVE_TICKS:{12:020d}", f"QSIMJOB:SESSION_ALIVE_TICKS:{0:020d}"),
        )
        for label, old, new in cases:
            with self.subTest(case=label), self.assertRaises(ValueError):
                runner.validate_serial(raw.replace(old, new), 0)

    def test_each_job_duration_is_checked_independently_at_resource_limits(self):
        raw = transcript()
        marker = f"QSIMJOB:JOB_TICKS:{100:020d}"
        first_prefix, first_suffix = raw.split(marker, 1)
        second_prefix, second_suffix = raw.rsplit(marker, 1)
        for job, prefix, suffix, expected in (
            ("first", first_prefix, first_suffix, [3999, 100]),
            ("second", second_prefix, second_suffix, [100, 3999]),
        ):
            accepted = runner.validate_serial(prefix + f"QSIMJOB:JOB_TICKS:{3999:020d}" + suffix, 0)
            self.assertEqual([run["JOB_TICKS"] for run in accepted], expected)
            for bad in (0, 4000):
                with self.subTest(job=job, value=bad), self.assertRaises(ValueError):
                    runner.validate_serial(prefix + f"QSIMJOB:JOB_TICKS:{bad:020d}" + suffix, 0)

    def test_only_two_live_budgeted_jobs_and_guest_s5_are_accepted(self):
        raw = transcript()
        self.assertEqual(len(runner.validate_serial(raw, 0)), 2)
        for label, old, bad in (("DESKTOP", 2, 1), ("SERVICE_CASES", 15, 7), ("CANCELLATIONS", 1, 0),
                                ("DEADLINES", 1, 0), ("MAX_WORK", 16384, 1048577),
                                ("PEAK_ARENA", 1024, 65537), ("CALLER_CASES", 15, 0)):
            with self.subTest(field=label), self.assertRaises(ValueError):
                runner.validate_serial(raw.replace(f"{label}:{old:020d}", f"{label}:{bad:020d}", 1), 0)
        early = raw.replace(runner.SERVICES_READY + "\n", "")
        for text, status in ((raw, 33), (raw[:-1], 0), (raw + "PANIC\n", 0), (raw + raw, 0),
                             (early.replace("SYSTEM:LOCK", runner.SERVICES_READY + "\nSYSTEM:LOCK"), 0),
                             (raw.replace("QSIMJOB:CLEANUP:PASS\n", ""), 0)):
            with self.subTest(status=status, length=len(text)), self.assertRaises(ValueError):
                runner.validate_serial(text, status)

    def test_second_job_cannot_finish_after_lock(self):
        lines = transcript().splitlines()
        lock = lines.index("SYSTEM:LOCK:LOCKED")
        lines[lock - 1], lines[lock] = lines[lock], lines[lock - 1]
        with self.assertRaisesRegex(ValueError, "outside the live desktop"):
            runner.validate_serial("\n".join(lines) + "\n", 0)

    def test_guest_fault_restart_or_lost_job_invalidates_both_results(self):
        for marker in ("QSIMJOB:FAIL:JOB", "QSIMJOB:LEFT_SLOT:1", "WINDOW:FAULT_SLOT:1",
                       "WINDOW:RESTART_GENERATION:1"):
            with self.subTest(marker=marker), self.assertRaises(ValueError):
                runner.validate_serial(transcript().replace("SYSTEM:LOCK", marker + "\nSYSTEM:LOCK"), 0)

    def test_session_must_be_ready_and_release_all_handles_and_processes(self):
        raw = transcript()
        for line in (runner.SERVICES_READY, "WINDOW:CLEANUP:PASS", "WINDOW:LIVE_HANDLES:" + "0" * 20,
                     "WINDOW:LIVE_PROCESSES:" + "0" * 20):
            with self.subTest(missing=line), self.assertRaises(ValueError):
                runner.validate_serial(raw.replace(line + "\n", ""), 0)

    def test_each_job_requires_unique_ordered_numeric_fields(self):
        raw = transcript()
        pair = f"QSIMJOB:REPLIES:{7:020d}\nQSIMJOB:REQUESTS:{7:020d}"
        replies, requests = pair.splitlines()
        for invalid in (requests, replies + "\n" + replies, requests + "\n" + replies,
                        replies + "\nQSIMJOB:REQUESTS:7"):
            with self.subTest(fields=invalid), self.assertRaises(ValueError):
                runner.validate_serial(raw.replace(pair, invalid), 0)

    def test_second_job_is_checked_independently_at_resource_limits(self):
        raw = transcript()
        for field, value, limit in (("MAX_WORK", 16384, 1048576), ("PEAK_ARENA", 1024, 65536)):
            prefix, suffix = raw.rsplit(f"QSIMJOB:{field}:{value:020d}", 1)
            at_limit = runner.validate_serial(prefix + f"QSIMJOB:{field}:{limit:020d}" + suffix, 0)
            self.assertEqual([run[field] for run in at_limit], [value, limit])
            for bad in (0, limit + 1):
                with self.subTest(field=field, value=bad), self.assertRaises(ValueError):
                    runner.validate_serial(prefix + f"QSIMJOB:{field}:{bad:020d}" + suffix, 0)

    def test_early_pair_retirement_is_never_successful_job_evidence(self):
        lines = transcript().splitlines()
        lock = lines.index("SYSTEM:LOCK:LOCKED")
        cleanup = lines[lock + 1:lock + 3]
        del lines[lock + 1:lock + 3]
        lines[lock:lock] = cleanup
        with self.assertRaisesRegex(ValueError, "outside the live desktop"):
            runner.validate_serial("\n".join(lines) + "\n", 0)

    def test_cleanup_cannot_follow_window_teardown(self):
        lines = transcript().splitlines()
        lines.remove("QSIMJOB:CLEANUP:PASS")
        lines.insert(lines.index("WINDOW:CASE:PASS"), "QSIMJOB:CLEANUP:PASS")
        with self.assertRaises(ValueError):
            runner.validate_serial("\n".join(lines) + "\n", 0)

    def test_live_serial_poll_tolerates_only_a_truncated_final_character(self):
        # Decoding only: a system temp folder, with the checkout-path guard stubbed out.
        with tempfile.TemporaryDirectory() as folder, unittest.mock.patch.object(runner, "private_path", lambda path, **_: path):
            path = Path(folder) / "serial.txt"
            path.write_bytes("M1:PASS\n".encode() + "\u2713".encode()[:2])
            self.assertEqual(runner.serial(path, live=True), "M1:PASS\n")
            with self.assertRaises(UnicodeDecodeError):
                runner.serial(path)
            path.write_bytes(b"M1:\xffPASS\n")
            with self.assertRaises(UnicodeDecodeError):
                runner.serial(path, live=True)

    def test_failure_replaces_stale_success_without_disclosing_host_paths(self):
        for stage in ("source", "build", "qemu", "firmware", "rom", "launch", "guest"):
            with self.subTest(stage=stage), tempfile.TemporaryDirectory() as folder:
                checkout = Path(folder).resolve()
                root = checkout / "build/window-session-ci/qsim"
                (root / "esp").mkdir(parents=True)
                latest = root / "native-window-qsim-result.json"
                latest.write_text('{"passed": true}')
                rom = root / "empty.rom"
                rom.touch()
                digest = unittest.mock.Mock(return_value="0" * 64)
                validate = unittest.mock.Mock(return_value={})
                firmware = unittest.mock.Mock(return_value=(rom, rom))
                qemu = str(root / "bin" / "qemu-system-x86_64")
                launching = stage in ("launch", "guest")
                if launching:
                    rom.write_bytes(b"fixture")
                elif stage not in ("rom", "qemu"):
                    step = {"source": digest, "build": validate, "firmware": firmware}[stage]
                    step.side_effect = ValueError("private detail")
                output = io.StringIO()
                clock = unittest.mock.Mock()
                clock.monotonic.side_effect = [10, 14, 17] if launching else [10, 14]
                with unittest.mock.patch.object(runner, "time", clock), \
                        unittest.mock.patch.object(run_fpu, "ROOT", checkout), \
                        unittest.mock.patch.multiple(runner, ROOT=checkout, BUILD=root, source_hash=digest, validate_build=validate,
                                                     firmware=firmware, environment=lambda: {"PATH": ""},
                                                     check_esp=lambda *args: None, check_image=lambda path: None,
                                                     qemu_accel=lambda: "tcg", qemu_machine=lambda: "fixture"), \
                        unittest.mock.patch.object(runner.shutil, "which", return_value=None if stage == "qemu" else qemu), \
                        unittest.mock.patch.object(runner.volume_disk, "create_image"), \
                        unittest.mock.patch.object(runner.subprocess, "Popen",
                                                   side_effect=None if stage == "guest" else OSError("private detail")) as start, \
                        unittest.mock.patch.object(runner, "QmpPipe", side_effect=OSError(f"Cannot open {rom}")), \
                        unittest.mock.patch.object(sys, "argv", ["runner", "--bios-rom", str(rom), "--vga-rom", str(rom)]), \
                        contextlib.redirect_stdout(output):
                    self.assertEqual(runner.main(), 1)
                self.assertEqual(start.call_count, int(launching))
                report = json.loads(latest.read_text())
                self.assertIs(report["passed"], False)
                self.assertEqual(report["error_stage"], stage)
                if stage == "qemu":
                    self.assertIn("qemu-system-x86_64", report["error"])
                if stage == "build":
                    self.assertIn(runner.FEATURE, report["error"])
                self.assertEqual(report["seconds"], 7 if launching else 4)
                self.assertNotIn("raw_qemu_exit", report)
                self.assertNotIn("private detail", output.getvalue() + latest.read_text())
                attempt, = (root / "run").glob("window-qsim-*/result.json")
                self.assertEqual(json.loads(attempt.read_text()), report)
                self.assertEqual(report["run_directory"], attempt.parent.relative_to(checkout).as_posix())
                self.assertNotIn(str(checkout), output.getvalue() + latest.read_text())
                if launching:
                    command = start.call_args.args[0]
                    self.assertEqual(command[:3], [qemu, "-L", "."])
                    self.assertEqual(report["command"], ["qemu-system-x86_64", *command[1:]])
                if stage == "guest":
                    self.assertIn("Cannot open", report["error"])
                if stage != "source":
                    self.assertEqual(report["source_sha256"], "0" * 64)

    def test_unsafe_result_path_is_never_replaced(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder).resolve()
            original = root / "unrelated"
            original.write_text("unchanged")
            latest = root / "native-window-qsim-result.json"
            latest.symlink_to(original)
            with unittest.mock.patch.object(run_fpu, "ROOT", root), unittest.mock.patch.object(runner, "BUILD", root):
                with self.assertRaises(ValueError):
                    runner.run(timeout=1, bios_rom=original, vga_rom=original)
            self.assertTrue(latest.is_symlink())
            self.assertEqual(original.read_text(), "unchanged")

    def test_profile_is_in_the_window_and_kernel_feature_lists(self):
        self.assertIn(runner.FEATURE, build.WINDOW_FEATURES)
        self.assertIn(runner.FEATURE, build.KERNEL_FEATURES)

    def test_desktop_requires_its_embedded_network_service_without_a_client(self):
        from test_display_probe import user_elf

        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder).resolve()
            kernel = root / "esp/kernel.elf"
            kernel.parent.mkdir()
            names = runner.window.NAMES | {"installer-service", "image-viewer-app", "table-editor-app", "diagnostics-help-app"}
            apps = []
            binaries = []

            def install(relative):
                path = root / "users" / relative
                path.parent.mkdir(parents=True, exist_ok=True)
                binaries.append(user_elf(len(binaries)))
                path.write_bytes(binaries[-1])
                return {"sha256": runner.sha256(path), "elf": runner.inspect_user(path)}

            for name in sorted(names):
                apps.append({"name": name, **install(f"materiaal/{name}.elf")})
            job = install("qsim-job/qsim-job-native.elf")
            report = {"passed": True, "source_sha256": runner.run_qsim_job.builder().sources(),
                      "binary_sha256": job["sha256"]}
            (root / "users/qsim-job/build-report.json").write_text(json.dumps(report))
            service = install("network-service/network-service.elf")
            kernel.write_bytes(b"".join(binaries))
            manifest = {"kernel_feature": runner.FEATURE, "loader_feature": "desktop-mode",
                        "source_sha256": "frozen", "source_fingerprint_version": 3,
                        "materiaal": {"apps": apps, "network_service": service}}
            with unittest.mock.patch.object(run_fpu, "ROOT", root), \
                    unittest.mock.patch.multiple(runner, BUILD=root, check_esp=lambda *_: None):
                def validate(**network):
                    manifest["materiaal"] = {"apps": apps, **network}
                    (root / "manifest.json").write_text(json.dumps(manifest))
                    return runner.validate_build("frozen")

                self.assertEqual(validate(network_service=service), manifest)
                for case, fields in (
                    ("missing", {}),
                    ("digest", {"network_service": dict(service, sha256=job["sha256"])}),
                    ("inspection", {"network_service": dict(service, elf={})}),
                    ("extra client", {"network_service": service, "network_client": job}),
                ):
                    with self.subTest(case=case), self.assertRaises(ValueError):
                        validate(**fields)
                kernel.write_bytes(b"".join(binaries[:-1]))
                with self.assertRaises(ValueError):
                    validate(network_service=service)
