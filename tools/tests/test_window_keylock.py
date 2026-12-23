"""FR-S02 host negatives for the opt-in shutdown gate. No guest acceptance."""
from pathlib import Path
import json
import sys
import tempfile
import unittest
from contextlib import nullcontext
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_signed_desktop as signed
import run_tpm
import run_window_session as session
import tpm_seed


class WindowKeylock(unittest.TestCase):
    def test_a_wrong_tpm_count_fails_both_reports(self):
        for last, passed in ((3, True), (2, False), (4, False)):
            with self.subTest(last=last), tempfile.TemporaryDirectory() as temporary:
                build = Path(temporary)
                directory = build / "run" / "window-x"
                directory.mkdir(parents=True)
                counts = iter([0] * session.AUTH_TPM_CUTS + [last])
                backend = lambda record, _: record.update(backend={}) or nullcontext()
                with patch.object(session, "BUILD", build), patch.object(run_tpm, "backend", backend), \
                        patch.object(session, "publish_json", lambda path, value: path.write_text(json.dumps(value))), \
                        patch.object(run_tpm, "fresh_state"), patch.object(run_tpm, "swtpm", return_value=()), \
                        patch.object(tpm_seed, "server"), patch.object(tpm_seed, "set_test_policy"), \
                        patch.object(tpm_seed, "snapshot", lambda *_: {"lockout_counter": next(counts)}), \
                        patch.object(session, "run", lambda **_: {
                            "passed": True, "run_directory": "<build>/run/window-x"}):
                    self.assertEqual(session.run_auth_tpm()["passed"], passed)
                for path in (directory / "result.json", build / "window-session-report.json"):
                    report = json.loads(path.read_text())
                    self.assertEqual((report["passed"], report["tpm_failed_attempts"][-1]), (passed, last))

    def test_an_unhealthy_trial_needs_a_complete_clear_line(self):
        for end in (b"\n", b"\r\n"):
            for line, passed in ((b"TPMCRB:CLEAR", True), (b"TPMCRB:CLEAR_REFUSED", False), (b"", False)):
                serial = end.join((signed.SIGNED, b"TPMCRB:CLEAR", b"UPDATE:TRIAL:UNHEALTHY", line, b""))
                with self.subTest(end=end, line=line):
                    self.assertEqual(signed.verdict(serial, [], (b"UNHEALTHY",), runs=False)[0], passed)

    def test_partial_or_ambiguous_teardown_is_insufficient(self):
        for transcript in (b"", b"SYSTEM:LOCK:LOCKED\n", b"WINDOW:CLEANUP:PASS\nPOWER:S5:WRITE\n",
                           b"POWER:S5:WRITE\nSYSTEM:LOCK:LOCKED\n", b"SYSTEM:LOCK:LOCKED\n" * 2,
                           b"WINDOW:FAIL:KEY_NOT_ERASED\n"):
            with self.subTest(transcript=transcript), self.assertRaises(ValueError):
                session.check_keylock_shutdown(transcript, 0)

    def test_shutdown_requires_complete_serial_lines(self):
        for apps, mask in ((False, 31), (True, 255)):
            lines = (b"KERNEL:ENTRY", b"WINDOW:MANIFEST:PASS", f"WINDOW:INITMASK:{mask:020d}".encode(),
                     b"SYSTEM:LOCK:LOCKED", b"WINDOW:LIVE_PROCESSES:00000000000000000000",
                     b"WINDOW:LIVE_HANDLES:00000000000000000000", b"WINDOW:CLEANUP:PASS",
                     b"WINDOW:CASE:PASS", b"M1:PASS", b"POWER:S5:WRITE")
            for delimiter in (b"\n", b"\r", b"\r\n"):
                with self.subTest(apps=apps, delimiter=delimiter):
                    raw = delimiter.join((*lines, b""))
                    session.check_keylock_shutdown(raw, 0, apps=apps)
                    with self.assertRaises(ValueError):
                        session.check_keylock_shutdown(raw[:-1], 0, apps=apps)

    def test_keylock_cannot_replace_another_gate(self):
        for options in (dict(smoke=False), dict(smoke=True, xhci_session=True),
                        dict(smoke=True, recovery_handshake=True), dict(smoke=True, av=True)):
            with self.subTest(options=options), self.assertRaises(ValueError):
                session.run(timeout=100, bios_rom=None, vga_rom=None, keylock_shutdown=True, **options)

    def test_auth_cannot_replace_the_plain_shutdown_or_other_gates(self):
        for options in (dict(smoke=False), dict(smoke=True, keylock_shutdown=True),
                        dict(smoke=True, recovery_handshake=True), dict(smoke=True, scale=2)):
            with self.subTest(options=options), self.assertRaises(ValueError):
                session.run(timeout=100, bios_rom=None, vga_rom=None, auth_shutdown=True, **options)

    def test_auth_tpm_requires_every_case_once_over_a_usable_tpm(self):
        locked = b"SYSTEM:LOCK:LOCKED"
        end = [locked, b"TPMCRB:STOP:WITHHELD", b"M1:PASS", b"POWER:S5:WRITE"]
        cases = session.AUTH_TPM_CASES
        lines = [b"TPMCRB:READY", b"SYSTEM:LOCK:LOCKED", *cases[:8], b"TPMCRB:CLEAR", *cases[8:]]
        session.check_auth_tpm(b"\n".join([*lines, *end, b""]))
        for wrong in (*(lines[:i] + lines[i + 1:] for i in range(len(lines))), [*lines[:-1], *lines[-2:]],
                      [b"TPMCRB:CLEAR", *(line for line in lines if line != b"TPMCRB:CLEAR")],
                      [*(line for line in lines if line != b"TPMCRB:CLEAR"), b"TPMCRB:CLEAR"],
                      [*lines, b"TPMCRB:CLEAR"],  # after the last wrong secret
                      [*lines[:-1], b"TPMCRB:CLEAR", lines[-1]],  # and before the end of the session
                      [*lines, b"TPMCRB:UNAVAILABLE:TIMEOUT"]):
            with self.subTest(wrong=wrong), self.assertRaises(ValueError):
                session.check_auth_tpm(b"\n".join([*wrong, *end, b""]))
        for wrong in ([], end[1:], end[::-1], [locked, *end], [end[1], locked, *end[2:]],
                      [locked, b"TPMCRB:STOP:ORDERLY", *end[2:]],
                      [*end[:2], b"TPMCRB:CLEAR", *end[2:]]):
            with self.subTest(end=wrong), self.assertRaises(ValueError):
                session.check_auth_tpm(b"\n".join([*lines, *wrong, b""]))
        lines = [b"TPMCRB:READY", *session.AUTH_TPM_CASES[:2], b"TPMCRB:CLEAR"]
        session.check_auth_tpm(b"\n".join([*lines, b""]), cut=True)
        for wrong in (*(lines[:i] + lines[i + 1:] for i in range(len(lines))), [lines[-1], *lines[:-1]],
                      [*lines, session.AUTH_TPM_CASES[2]], [*lines, b"SYSTEM:LOCK:LOCKED"], [*lines, *end]):
            with self.subTest(cut=wrong), self.assertRaises(ValueError):
                session.check_auth_tpm(b"\n".join([*wrong, b""]), cut=True)
        with self.assertRaises(ValueError):
            session.run(timeout=100, bios_rom=None, vga_rom=None, smoke=True, auth_shutdown=True, tpm=Path("control"))

    def test_auth_build_rejects_mixed_profiles_before_accessing_files(self):
        from unittest.mock import patch
        import build_materiaal
        with patch.object(build_materiaal, "private_path", side_effect=AssertionError):
            with self.assertRaises(ValueError):
                build_materiaal.build_users(auth=True)
            for option in ("probe", "fault_injection", "session_preview", "hid_probe"):
                with self.subTest(option=option), self.assertRaises(ValueError):
                    build_materiaal.build_users(auth=True, window_session=True, **{option: True})
            # The apps are allowed: every networked profile has them, beside AUTH.
            with self.assertRaises(AssertionError):
                build_materiaal.build_users(auth=True, window_session=True, image_viewer=True)

    def test_auth_binary_cannot_be_missing_extra_or_duplicated(self):
        from unittest.mock import patch
        for feature, extra in ((session.AUTH_FEATURE, 0), (session.AUTH_FEATURE, 2),
                               (session.KEYLOCK_FEATURE, 1)):
            names = sorted(session.NAMES) + ["window-auth"] * extra
            manifest = {"kernel_feature": feature, "loader_feature": "desktop-mode",
                        "source_sha256": "fixture", "source_fingerprint_version": 3,
                        "materiaal": {"apps": [{"name": name} for name in names]}}
            with self.subTest(feature=feature, extra=extra), patch.object(session, "private_path"), \
                    patch.object(session, "load_json", return_value=manifest), patch.object(session, "check_esp"), \
                    self.assertRaisesRegex(ValueError, "Wrong native app set"):
                session.validate_build("fixture", feature)

    def test_auth_elf_inspection_uses_the_compilers_absolute_target(self):
        import runpy
        from types import SimpleNamespace
        from unittest.mock import patch
        import build_users
        script = Path(__file__).resolve().parents[2] / "sdk/examples/window-session/build.py"
        with patch.object(sys, "path", sys.path.copy()):
            build = runpy.run_path(str(script))
        outputs = [SimpleNamespace(stdout=f"rustc {build['TOOLCHAIN']} test\nhost: test"),
                   SimpleNamespace(stdout="sysroot"), SimpleNamespace(returncode=0)]
        env = {"CARGO_TARGET_DIR": "target/session"}
        with patch.object(sys, "argv", [str(script), "--auth-principal"]), \
                patch.dict(build["main"].__globals__, toolchain_environment=lambda: env,
                           sha256=lambda _: "fixture", path_remaps=lambda _: []), \
                patch.object(build_users, "inspect_user", return_value={}) as inspect, \
                patch.object(Path, "is_file", return_value=True), patch("builtins.print"), \
                patch("subprocess.run", side_effect=outputs) as run:
            self.assertEqual(build["main"](), 0)
        target = Path(run.call_args.kwargs["env"]["CARGO_TARGET_DIR"])
        self.assertEqual(target, (script.parents[3] / "target/session").resolve())
        self.assertEqual({call.args[0] for call in inspect.call_args_list},
                         {target / "x86_64-unknown-none/release" / name
                          for name in ("window-init", "window-compositor", "window-auth")})
