"""Host-only checks for the B04 Secure Boot TEST runner; no QEMU, no signing."""
import inspect
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
import unittest.mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_secure_boot as sb

DENIED = ('BdsDxe: failed to load Boot0002 "UEFI Misc Device" from PciRoot(0x0)/Pci(0x1,0x0): '
          'Access Denied -- rejected probably by Secure Boot\nBdsDxe: No bootable option or device was found.\n')


def pe(size=0x200, header=0x80):
    data = bytearray(size)
    data[:2] = b"MZ"
    data[0x3C:0x40] = header.to_bytes(4, "little")
    data[header:header + 4] = b"PE\0\0"
    return bytes(data)


class RefusalTests(unittest.TestCase):
    def test_denial_with_timeout_is_refusal(self):
        self.assertEqual(sb.classify_refusal(DENIED, -9, True), [])

    def test_guest_marker_is_not_refusal(self):
        self.assertTrue(sb.classify_refusal(DENIED + "BOOT:FLOOR:0\n", -9, True))
        self.assertTrue(sb.classify_refusal(DENIED + "xxBOOT:EBS_OK\n", -9, True))

    def test_real_firmware_output_is_no_guest_marker(self):
        # Verbatim serial of the unsigned case (ovmf 2025.11-3ubuntu7.3), ANSI escapes and CRLF included.
        screen = "\x1b[2J\x1b[001;001H\x1b[=3h\x1b[2J\x1b[001;001H\x1b[2J\x1b[001;001H\x1b[8;056;240t\x1b[2J\x1b[001;001H"
        real = (screen + 'BdsDxe: loading Boot0002 "UEFI Misc Device" from PciRoot(0x0)/Pci(0x1,0x0)\r\n'
                'BdsDxe: failed to load Boot0002 "UEFI Misc Device" from PciRoot(0x0)/Pci(0x1,0x0): '
                'Access Denied -- rejected probably by Secure Boot\r\n'
                'BdsDxe: failed to load Boot0003 "UEFI Misc Device 2" from PciRoot(0x0)/Pci(0x5,0x0): Not Found\r\n'
                "BdsDxe: No bootable option or device was found.\r\n"
                "BdsDxe: Press any key to enter the Boot Manager Menu.\r\n")
        self.assertEqual(sb.classify_refusal(real, -9, True), [])
        # Unanchored on purpose: a guest line behind firmware escapes must still fail the refusal.
        self.assertTrue(sb.classify_refusal(real + screen + "BOOT:FLOOR:0\r\n", -9, True))

    def test_silence_without_denial_is_not_refusal(self):
        # A hang or crash must not count as a firmware refusal.
        self.assertTrue(sb.classify_refusal("", -9, True))
        self.assertTrue(sb.classify_refusal("Access Denied\n", -9, True))

    def test_denial_of_another_device_is_not_refusal(self):
        other = DENIED.replace("Boot0002", "Boot0003").replace("Pci(0x1,0x0)", "Pci(0x5,0x0)")
        self.assertTrue(sb.classify_refusal(other, -9, True))
        split = ('BdsDxe: failed to load Boot0002 "UEFI Misc Device" from PciRoot(0x0)/Pci(0x1,0x0): Not Found\n'
                 "Access Denied -- rejected probably by Secure Boot\n")
        self.assertTrue(sb.classify_refusal(split, -9, True))

    def test_smoke_exit_is_not_refusal(self):
        self.assertTrue(sb.classify_refusal(DENIED, 33, False))

    def test_early_exit_after_denial_is_not_refusal(self):
        # Only a refusal that lasts until the host timeout can serve as Secure Boot proof.
        for rc in (0, 1, None, -11):
            problems = sb.classify_refusal(DENIED, rc, False)
            self.assertEqual(len(problems), 1, rc)
            self.assertIn("did not reach the host timeout", problems[0])


class JudgeTests(unittest.TestCase):
    def refused(self, problems):
        return {"case": "unsigned", "expected": "refused", "store_stage": "install",
                "passed": False, "problems": list(problems)}

    def test_clean_refusal_passes(self):
        report = self.refused([])
        with unittest.mock.patch.object(sb, "source_hash", return_value="f"):
            sb.judge(report, DENIED, -9, True, b"s", b"s", {}, "f")
        self.assertEqual(report["problems"], [])
        self.assertTrue(report["passed"])

    def test_pin_problem_survives_clean_refusal(self):
        report = self.refused(["secboot CODE sha256 x is not the pinned build"])
        with unittest.mock.patch.object(sb, "source_hash", return_value="f"):
            sb.judge(report, DENIED, -9, True, b"s", b"s", {}, "f")
        self.assertEqual(report["problems"], ["secboot CODE sha256 x is not the pinned build"])
        self.assertFalse(report["passed"])


class ArgumentTests(unittest.TestCase):
    BASE = ["qemu", "-machine", "pc-q35-10.0", "-accel", "tcg,thread=single", "-drive", "x"]

    def test_smm_and_secure_pflash(self):
        args = sb.secure_boot_args(self.BASE, "pc-q35-10.0")
        self.assertEqual(args[2], "pc-q35-10.0,smm=on")
        self.assertIn("driver=cfi.pflash01,property=secure,value=on", args)
        self.assertEqual(self.BASE[2], "pc-q35-10.0")

    def test_machine_mismatch_refused(self):
        with self.assertRaises(ValueError):
            sb.secure_boot_args(self.BASE, "pc-q35-8.2")


class DestinationTests(unittest.TestCase):
    def test_system_vars_refused(self):
        for path in (sb.SNAKEOIL_VARS, Path("/usr/share/OVMF/x.fd"), Path("/etc/x")):
            with self.assertRaises(ValueError):
                sb.writable_destination(path)

    def test_outside_run_refused(self):
        with self.assertRaises(ValueError):
            sb.writable_destination(sb.BUILD / "esp" / "OVMF_VARS.fd")

    def test_run_dir_allowed(self):
        path = sb.BUILD / "run" / "secure-boot-x" / "OVMF_VARS.fd"
        self.assertEqual(sb.writable_destination(path), path.resolve())


class TamperTests(unittest.TestCase):
    def test_flips_exactly_the_timestamp_byte(self):
        image = pe()
        changed = sb.tamper(image)
        diff = [i for i, (a, b) in enumerate(zip(image, changed)) if a != b]
        self.assertEqual(diff, [0x80 + 8])

    def test_rejects_non_pe(self):
        with self.assertRaises(ValueError):
            sb.timestamp_offset(b"\0" * 0x200)
        bad = bytearray(pe())
        bad[0x80:0x84] = b"XXXX"
        with self.assertRaises(ValueError):
            sb.timestamp_offset(bytes(bad))


class CaseTableTests(unittest.TestCase):
    def test_mandatory_cases_and_expectations(self):
        expected = {"unsigned": "refused", "signed": "boot", "wrong-key": "refused", "tampered": "refused"}
        for case, outcome in expected.items():
            self.assertEqual(sb.CASES[case][3], outcome)
        self.assertEqual(set(sb.ORDER), set(sb.CASES))



class KeyCleanupTests(unittest.TestCase):
    def test_key_removed_when_signing_fails(self):
        for case in ("signed", "wrong-key"):
            with tempfile.TemporaryDirectory() as temp:
                work = Path(temp)
                loader = work / "loader.efi"
                loader.write_bytes(b"MZ")

                def fake_run(command, **kwargs):
                    if command[0] == "openssl":
                        flag = "-out" if command[1] == "pkey" else "-keyout"
                        Path(command[command.index(flag) + 1]).write_text("TEST KEY")
                        if "-x509" in command:
                            Path(command[command.index("-out") + 1]).write_text("TEST CERT")
                        return subprocess.CompletedProcess(command, 0)
                    raise subprocess.CalledProcessError(1, command)

                with unittest.mock.patch.object(sb.subprocess, "run", side_effect=fake_run) as run:
                    with self.assertRaises(subprocess.CalledProcessError):
                        sb.make_loader(case, loader, work, {})
                self.assertEqual(run.call_args.args[0][0], "sbsign")
                self.assertFalse((work / "signing-key.pem").exists(), case)

    def test_the_signed_loader_gets_its_exact_length(self):
        with tempfile.TemporaryDirectory() as temp:
            work = Path(temp)
            (work / "loader.efi").write_bytes(b"MZ")
            seen = []

            def fake_sign(env, source, out, key, cert):
                seen.append(source.stat().st_size)
                out.write_bytes(source.read_bytes() + b"s" * 1512)

            with unittest.mock.patch.object(sb, "sign", side_effect=fake_sign):
                sb.sign_filled({}, work / "loader.efi", work / "out.efi", work, work)
            self.assertEqual(seen, [4_194_304, 4_194_304 - 1512])
            self.assertEqual((work / "out.efi").stat().st_size, 4_194_304)
            self.assertFalse((work / "filled.efi").exists())
            growing = iter(range(1000, 2000))

            def never_the_same(env, source, out, key, cert):
                out.write_bytes(bytes(source.stat().st_size + next(growing)))

            with unittest.mock.patch.object(sb, "sign", side_effect=never_the_same), \
                    self.assertRaisesRegex(ValueError, "exact length"):
                sb.sign_filled({}, work / "loader.efi", work / "out.efi", work, work)

    def test_wrong_key_must_verify_against_its_own_cert(self):
        # Wrong-key proves refusal only of a validly signed foreign-key image.
        with tempfile.TemporaryDirectory() as temp:
            work = Path(temp)
            loader = work / "loader.efi"
            loader.write_bytes(b"MZ")

            def fake_run(command, **kwargs):
                if command[0] == "openssl":
                    Path(command[command.index("-keyout") + 1]).write_text("TEST KEY")
                    Path(command[command.index("-out") + 1]).write_text("TEST CERT")
                elif command[0] == "sbsign":
                    Path(command[command.index("--output") + 1]).write_bytes(b"MZ signed".ljust(sb.LOADER_BYTES, b"\0"))
                return subprocess.CompletedProcess(command, 0)

            with unittest.mock.patch.object(sb.subprocess, "run", side_effect=fake_run), \
                    unittest.mock.patch.object(sb, "sbverify", return_value=False):
                with self.assertRaisesRegex(ValueError, "own ephemeral cert"):
                    sb.make_loader("wrong-key", loader, work, {})
            self.assertFalse((work / "signing-key.pem").exists())
            self.assertFalse((work / "ephemeral-cert.pem").exists())


def parameters(function):
    return list(inspect.signature(function).parameters)


class InterfaceTests(unittest.TestCase):
    """The runner composes B03 internals; fail here if their shape changes."""

    def test_run_update_interfaces(self):
        import run_update
        self.assertEqual(parameters(run_update.qemu_command), ["qemu", "run_dir", "state_dir"])
        self.assertEqual(parameters(run_update.execute), ["args", "env", "cut_marker", "timeout"])
        self.assertEqual(parameters(run_update.pack_store), ["stage", "images", "env", "path"])
        self.assertEqual(parameters(run_update.mutate), ["store", "steps"])
        self.assertEqual(parameters(run_update.evaluate),
                         ["stage", "stdout", "rc", "timed_out", "killed", "running"])
        self.assertEqual(parameters(run_update.check_store), ["stage", "before", "after", "images"])
        self.assertEqual(parameters(run_update.load_images), [])
        for stage in ("install", "bad-digest"):
            self.assertLessEqual({"pack", "mutate", "loader", "outcome"}, set(run_update.STAGES[stage]))
        self.assertTrue(callable(run_update.disk.sha256))
        self.assertIsInstance(run_update.MAX_TIMEOUT, int)

    def test_qemu_command_shape(self):
        import run_update
        run = sb.BUILD / "run" / "x"
        args = run_update.qemu_command("qemu", run, run)
        self.assertEqual(args.count("-machine"), 1)
        self.assertEqual(sb.secure_boot_args(args, args[args.index("-machine") + 1])[-1],
                         "driver=cfi.pflash01,property=secure,value=on")

    def test_test_update_interface(self):
        import test_update
        self.assertEqual(parameters(test_update.prepare_images), ["frozen"])


def report(case, expected, passed, code=sb.EXPECTED_CODE_SHA256, vars_=sb.EXPECTED_VARS_SHA256, run=None):
    return {"case": case, "expected": expected, "passed": passed, "problems": [],
            "firmware": {"code_sha256": code, "vars_template_sha256": vars_,
                         "vars_run_before_sha256": run or vars_}}


class SecureBootProofTests(unittest.TestCase):
    def test_boot_alone_is_unproven(self):
        reports = [report("signed", "boot", True)]
        sb.require_refusal_proof(reports)
        self.assertFalse(reports[0]["passed"])
        self.assertIn("unproven", reports[0]["problems"][0])

    def test_failed_refusal_is_no_proof(self):
        reports = [report("unsigned", "refused", False), report("signed", "boot", True)]
        sb.require_refusal_proof(reports)
        self.assertFalse(reports[1]["passed"])

    def test_refusal_on_other_firmware_is_no_proof(self):
        for kwargs in ({"code": "0" * 64}, {"vars_": "1" * 64}, {"run": "2" * 64}):
            reports = [report("unsigned", "refused", True, **kwargs), report("signed", "boot", True)]
            sb.require_refusal_proof(reports)
            self.assertFalse(reports[1]["passed"], kwargs)

    def test_matching_refusal_proves_boot(self):
        reports = [report("unsigned", "refused", True), report("signed", "boot", True),
                   report("kernel-digest", "boot", True)]
        sb.require_refusal_proof(reports)
        self.assertTrue(reports[1]["passed"] and reports[2]["passed"])
        self.assertEqual(reports[1]["secure_boot_proof"], ["unsigned"])

    def test_failed_boot_stays_failed(self):
        reports = [report("unsigned", "refused", True), report("signed", "boot", False)]
        sb.require_refusal_proof(reports)
        self.assertFalse(reports[1]["passed"])

    def test_firmware_pins_fail_closed(self):
        self.assertEqual(sb.firmware_pin_problems(sb.EXPECTED_CODE_SHA256, sb.EXPECTED_VARS_SHA256), [])
        self.assertTrue(sb.firmware_pin_problems("0" * 64, sb.EXPECTED_VARS_SHA256))
        self.assertTrue(sb.firmware_pin_problems(sb.EXPECTED_CODE_SHA256, "0" * 64))

    def test_main_refuses_unpinned_firmware_before_any_run(self):
        with unittest.mock.patch.object(sb, "sha256", return_value="0" * 64), \
                unittest.mock.patch.object(sb, "prepare", side_effect=AssertionError("must not build")):
            self.assertEqual(sb.main(["--case", "signed"]), 1)


class RunCaseVerdictTests(unittest.TestCase):
    def test_verdict_written_only_after_refusal_proof(self):
        self.check_verdict(linked=False)

    @unittest.skipIf(sys.platform == "win32", "Directory symlinks may require privileges")
    def test_verdict_with_linked_run_root(self):
        self.check_verdict(linked=True)

    def check_verdict(self, *, linked):
        # An interrupted run must not leave an unchecked passed:true in build/run.
        with tempfile.TemporaryDirectory() as temp:
            build = Path(temp) / "build"
            (build / "esp" / "EFI" / "BOOT").mkdir(parents=True)
            if linked:
                target = Path(temp) / "runs"
                target.mkdir()
                (build / "run").symlink_to(target, target_is_directory=True)
            firmware = build / "firmware.fd"
            firmware.write_bytes(b"fw")

            def fake_loader(case, loader, work, env):
                (work / "BOOTX64.EFI").write_bytes(b"MZ")
                return {}

            def fake_pack(stage, images, env, path):
                path.write_bytes(b"store")

            patches = [unittest.mock.patch.object(sb, name, value) for name, value in (
                ("BUILD", build), ("SECBOOT_CODE", firmware), ("SNAKEOIL_VARS", firmware),
                ("SNAKEOIL_CERT", firmware),
                ("environment", lambda: {"PATH": ""}), ("make_loader", fake_loader),
                ("qemu_machine", lambda: "m"), ("secure_boot_args", lambda args, _: args),
                ("firmware_pin_problems", lambda *_: []),
                ("judge", lambda report, *_: report.update(passed=True)))]
            patches += [unittest.mock.patch.object(sb.shutil, "which", return_value="qemu"),
                        unittest.mock.patch.object(sb.subprocess, "check_output", return_value="QEMU x\n"),
                        unittest.mock.patch.object(sb.run_update, "pack_store", fake_pack),
                        unittest.mock.patch.object(sb.run_update, "qemu_command", return_value=[str(build / "qemu")]),
                        unittest.mock.patch.object(sb.run_update, "execute",
                                                   return_value=(-9, DENIED, "", True, False, False))]
            for patcher in patches:
                patcher.start()
                self.addCleanup(patcher.stop)
            result = sb.run_case("unsigned", {"kernels": {}, "manifests": {}}, firmware, "f")
            run_dir = build / result["run_directory"]
            self.assertEqual(Path(result["run_directory"]).parent, Path("run"))
            self.assertEqual(result["command"], ["qemu"])
            self.assertEqual(result["firmware"]["code"], firmware.name)
            self.assertNotIn(str(build), json.dumps(result))
            self.assertTrue((run_dir / "serial.txt").exists())
            self.assertFalse((run_dir / "result.json").exists())
            sb.save_local_report(result)
            self.assertTrue(result["passed"])
            self.assertEqual(json.loads((run_dir / "result.json").read_text()), result)


class EvidenceDestinationTests(unittest.TestCase):
    """--evidence must claim a new direct child of docs/verification before anything is built."""

    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name) / "docs" / "verification"
        self.root.mkdir(parents=True)
        for name, value in (("EVIDENCE_ROOT", self.root),
                            ("firmware_pin_problems", lambda *_: []),
                            ("sha256", lambda *_: "0" * 64),
                            ("prepare", unittest.mock.Mock(side_effect=AssertionError("must not build")))):
            patcher = unittest.mock.patch.object(sb, name, value)
            patcher.start()
            self.addCleanup(patcher.stop)

    def test_existing_destination_rejected_and_unchanged(self):
        earlier = self.root / "earlier-capture"
        (earlier / "signed").mkdir(parents=True)
        (earlier / "signed" / "result.json").write_text("original")
        self.assertEqual(sb.main(["--case", "all", "--evidence", str(earlier)]), 1)
        self.assertEqual(sorted(p.relative_to(earlier).as_posix() for p in earlier.rglob("*")),
                         ["signed", "signed/result.json"])
        self.assertEqual((earlier / "signed" / "result.json").read_text(), "original")
        sb.prepare.assert_not_called()

    def test_outside_verification_rejected(self):
        outside = self.root.parent / "elsewhere"
        for path in (outside, self.root, self.root / "a" / "nested", self.root / ".." / "escape"):
            self.assertEqual(sb.main(["--case", "all", "--evidence", str(path)]), 1, path)
            self.assertFalse(path.resolve().exists() and path.resolve() != self.root, path)
        sb.prepare.assert_not_called()

    def test_new_child_is_reserved_before_building_and_released_if_empty(self):
        target = self.root / "new-capture"
        seen = []

        def failing_prepare():
            seen.append(target.is_dir())
            raise RuntimeError("build failed")

        with unittest.mock.patch.object(sb, "prepare", side_effect=failing_prepare):
            with self.assertRaisesRegex(RuntimeError, "build failed"):
                sb.main(["--case", "all", "--evidence", str(target)])
        self.assertEqual(seen, [True])
        self.assertFalse(target.exists())

    def test_rejected_reports_leave_only_local_diagnostics(self):
        target = self.root / "rejected-capture"
        run = self.root.parent / "local"
        run.mkdir()
        (run / "serial.txt").write_bytes(b"serial")
        result = dict(report("signed", "boot", True), run_directory=str(run),
                      raw_qemu_exit=33, timed_out=False, duration_s=1.0)

        def reject(staged):
            self.assertTrue((staged / "signed" / "result.json").exists())
            self.assertEqual(list(target.iterdir()), [])
            raise ValueError("publication refused")

        with unittest.mock.patch.object(sb, "prepare", return_value=({}, Path("loader"), "f")), \
                unittest.mock.patch.object(sb, "run_case", return_value=result), \
                unittest.mock.patch.object(sb, "scrub_tree", side_effect=reject):
            with self.assertRaisesRegex(ValueError, "publication refused"):
                sb.main(["--case", "signed", "--evidence", str(target)])
        self.assertFalse(target.exists())
        self.assertEqual((run / "serial.txt").read_bytes(), b"serial")
        self.assertEqual(json.loads((run / "result.json").read_text())["run_directory"], str(run))

    def test_staging_failures_keep_all_local_verdicts_after_refusal_proof(self):
        def partial_copy(source, destination):
            destination.mkdir()
            (destination / "partial").write_bytes(b"incomplete")
            raise OSError("cannot stage")

        for owner, operation, failure in ((sb.tempfile, "TemporaryDirectory", OSError("cannot stage")),
                                          (sb, "capture_source", OSError("cannot stage")),
                                          (sb.shutil, "copytree", partial_copy)):
            with self.subTest(operation=operation):
                target = self.root / operation
                runs = self.root.parent / "runs" / operation

                def complete(case, *_):
                    run = runs / case
                    run.mkdir(parents=True)
                    (run / "serial.txt").write_text(case)
                    expected = sb.CASES[case][3]
                    # Without a passing refusal, even an initially successful boot is unproven.
                    return dict(report(case, expected, expected == "boot"), run_directory=str(run),
                                raw_qemu_exit=33 if expected == "boot" else -9,
                                timed_out=expected != "boot", duration_s=1.0)

                with unittest.mock.patch.object(sb, "prepare", return_value=({}, Path("loader"), "f")), \
                        unittest.mock.patch.object(sb, "run_case", side_effect=complete), \
                        unittest.mock.patch.object(owner, operation, side_effect=failure) as fail:
                    with self.assertRaisesRegex(OSError, "cannot stage"):
                        sb.main(["--case", "all", "--evidence", str(target)])
                fail.assert_called_once()
                self.assertFalse(target.exists())
                self.assertEqual(list(self.root.iterdir()), [])
                self.assertCountEqual([p.parent.name for p in runs.glob("*/result.json")], sb.ORDER)
                for case in sb.ORDER:
                    self.assertEqual((runs / case / "serial.txt").read_text(), case)
                    saved = json.loads((runs / case / "result.json").read_text())
                    self.assertEqual(saved["case"], case)
                    self.assertFalse(saved["passed"])
                    if sb.CASES[case][3] == "boot":
                        self.assertIsNone(saved["secure_boot_proof"])
                        self.assertIn("unproven", saved["problems"][0])

    def test_final_copy_failure_publishes_nothing_and_keeps_unrelated_evidence(self):
        # Unrelated files are earlier captures beside the new reservation; the reservation itself starts empty.
        earlier = self.root / "earlier-capture" / "signed"
        earlier.mkdir(parents=True)
        (earlier / "result.json").write_bytes(b'{"passed": true}\n')
        (self.root / "index.txt").write_bytes(b"kept\r\n\x00\xff")
        unrelated = {p.relative_to(self.root).as_posix(): p.read_bytes()
                     for p in self.root.rglob("*") if p.is_file()}
        real_copytree, real_copy2 = sb.shutil.copytree, sb.shutil.copy2

        for fail_at in (3, None):
            with self.subTest(fail_at=fail_at):
                name = f"final-copy-{fail_at}"
                target = self.root / name
                runs = self.root.parent / "runs" / name
                copied = []

                def complete(case, *_):
                    run = runs / case
                    run.mkdir(parents=True)
                    (run / "serial.txt").write_text(case)
                    expected = sb.CASES[case][3]
                    return dict(report(case, expected, True), run_directory=str(run),
                                raw_qemu_exit=33 if expected == "boot" else -9,
                                timed_out=expected != "boot", duration_s=1.0)

                def nth_copy_fails(source, destination, **kwargs):
                    copied.append(destination)
                    if len(copied) == fail_at:  # earlier scrubbed files already exist in the pending copy
                        raise OSError("final copy failed")
                    return real_copy2(source, destination, **kwargs)

                def final_copy(source, destination, *args, **kwargs):
                    if args or kwargs:  # copytree recursing into a case directory keeps its copy function
                        return real_copytree(source, destination, *args, **kwargs)
                    return real_copytree(source, destination, copy_function=nth_copy_fails)

                with unittest.mock.patch.object(sb, "prepare", return_value=({}, Path("loader"), "f")), \
                        unittest.mock.patch.object(sb, "run_case", side_effect=complete), \
                        unittest.mock.patch.object(sb.shutil, "copytree", side_effect=final_copy):
                    if fail_at is None:
                        self.assertEqual(sb.main(["--case", "all", "--evidence", str(target)]), 0)
                        self.assertEqual(sorted(p.name for p in target.iterdir()), sorted(sb.ORDER))
                    else:
                        with self.assertRaisesRegex(OSError, "final copy failed"):
                            sb.main(["--case", "all", "--evidence", str(target)])
                        self.assertGreater(len(copied), fail_at)
                        # A partial set is never acceptance: nothing is published, no pending copy remains.
                        self.assertFalse(target.exists())
                        self.assertEqual(sorted(p.name for p in self.root.iterdir()),
                                         ["earlier-capture", "index.txt"])
                for case in sb.ORDER:
                    self.assertTrue(json.loads((runs / case / "result.json").read_text())["passed"], case)
                self.assertEqual({p.relative_to(self.root).as_posix(): p.read_bytes()
                                  for p in self.root.rglob("*") if p.is_file()
                                  and p.relative_to(self.root).parts[0] != "final-copy-None"}, unrelated)

    def test_publish_refuses_a_reservation_filled_during_capture(self):
        target = self.root / "busy"
        other = target / "other"

        def interrupted_case(*_):
            other.write_bytes(b"keep")
            raise RuntimeError("interrupted")

        with unittest.mock.patch.object(sb, "prepare", return_value=({}, Path("loader"), "f")), \
                unittest.mock.patch.object(sb, "run_case", side_effect=interrupted_case):
            with self.assertRaises(OSError):
                sb.main(["--case", "signed", "--evidence", str(target)])
        self.assertEqual(list(self.root.iterdir()), [target])
        self.assertEqual(list(target.iterdir()), [other])
        self.assertEqual(other.read_bytes(), b"keep")

    def test_windows_rename_failure_preserves_a_new_reservation(self):
        target = self.root / "busy"

        def reserve_again(destination):
            self.assertEqual(destination, target)
            destination.mkdir()
            raise FileExistsError("reserved again")

        with unittest.mock.patch.object(sb, "prepare", return_value=({}, Path("loader"), "f")), \
                unittest.mock.patch.object(sb, "run_case", side_effect=RuntimeError("interrupted")), \
                unittest.mock.patch.object(sb, "os", name="windows") as windows, \
                unittest.mock.patch.object(Path, "rename", side_effect=reserve_again):
            windows.name = "nt"
            with self.assertRaisesRegex(FileExistsError, "reserved again"):
                sb.main(["--case", "signed", "--evidence", str(target)])
        self.assertEqual(list(self.root.iterdir()), [target])
        self.assertEqual(list(target.iterdir()), [])

    def test_crashed_case_keeps_other_reports_and_fails(self):
        target = self.root / "partial-capture"
        runs = self.root.parent / "runs"

        def fake_run_case(case, *_):
            if case == "wrong-key":
                raise RuntimeError("boom")
            run_dir = runs / case
            run_dir.mkdir(parents=True)
            (run_dir / "serial.txt").write_text(f"serial {case}")
            expected = sb.CASES[case][3]
            return dict(report(case, expected, True), run_directory=str(run_dir),
                        raw_qemu_exit=33 if expected == "boot" else -9,
                        timed_out=expected != "boot", duration_s=1.0)

        with unittest.mock.patch.object(sb, "prepare", return_value=({}, Path("loader"), "f")), \
                unittest.mock.patch.object(sb, "run_case", side_effect=fake_run_case):
            self.assertEqual(sb.main(["--case", "all", "--evidence", str(target)]), 1)
        self.assertEqual(sorted(p.name for p in target.iterdir()), sorted(sb.ORDER))
        crashed = json.loads((target / "wrong-key" / "result.json").read_text())
        self.assertFalse(crashed["passed"])
        self.assertIn("RuntimeError: boom", crashed["problems"][0])
        for case in ("unsigned", "signed", "tampered", "kernel-digest"):
            self.assertTrue(json.loads((target / case / "result.json").read_text())["passed"], case)
            self.assertEqual((target / case / "serial.txt").read_text(), f"serial {case}")


if __name__ == "__main__":
    unittest.main()
