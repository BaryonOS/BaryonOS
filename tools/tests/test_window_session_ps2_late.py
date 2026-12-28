"""Host checks for the opt-in late PS/2 gate; never native evidence."""
from pathlib import Path
import inspect
import subprocess
import sys
import unittest.mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_window_session as runner


def transcript(count=5):
    return b"USB:STARTED\n" + b"\n".join(runner.PS2_LATE_MARKERS[:count]) + b"\n"


class LatePs2(unittest.TestCase):
    def test_only_ordered_recovery_allows_input_and_key_completes_it(self):
        for count in range(4):
            self.assertFalse(runner.ps2_late_progress(transcript(count)))
        self.assertTrue(runner.ps2_late_progress(transcript(4)))
        self.assertFalse(runner.ps2_late_progress(transcript(4), complete=True))
        self.assertTrue(runner.ps2_late_progress(transcript(), complete=True))
        self.assertFalse(runner.ps2_late_progress(transcript().replace(b"USB:STARTED\n", b""), complete=True))
        # A partial marker cannot authorize input.
        self.assertFalse(runner.ps2_late_progress(transcript(3) + b"PS2:TEST_LATE:READY"))

    def test_missing_repeated_wrong_order_and_failure_markers_are_rejected(self):
        valid = transcript()
        for marker in runner.PS2_LATE_MARKERS:
            malformed = valid.replace(marker + b"\n", b"")
            if marker == runner.PS2_LATE_MARKERS[-1]:
                self.assertFalse(runner.ps2_late_progress(malformed, complete=True))
            else:
                with self.assertRaises(ValueError):
                    runner.ps2_late_progress(malformed, complete=True)
            with self.assertRaises(ValueError):
                runner.ps2_late_progress(valid + marker + b"\n", complete=True)
        for extra in (b"PS2:TEST_LATE:FAIL", b"PS2:TEST_LATE:UNKNOWN", b"USB:READY",
                      b"USB:UNAVAILABLE:0000000000000009", b"USB:STOPPED:0000000000000001"):
            with self.subTest(extra=extra), self.assertRaises(ValueError):
                runner.ps2_late_progress(valid + extra + b"\n", complete=True)
        stages = runner.PS2_LATE_MARKERS
        with self.assertRaises(ValueError):
            runner.ps2_late_progress(b"\n".join((stages[0], stages[2], stages[1])) + b"\n")

    def test_guest_has_exact_existing_iommu_controller_but_no_usb_input(self):
        devices = runner.ps2_late_devices()
        self.assertEqual(devices, runner.session_av_devices(".")[:4])
        self.assertEqual(devices, ["-device", "intel-iommu,caching-mode=on,intremap=off,device-iotlb=off,aw-bits=39",
                                   "-device", "qemu-xhci,id=xhci,bus=pcie.0,addr=0x9,p2=2,p3=0"])
        self.assertNotIn("i8042=off", " ".join(devices))
        self.assertFalse(any("usb-" in item or "sound" in item for item in devices))

    def test_separate_test_profile_rejects_all_other_modes_before_build(self):
        options = dict(timeout=600, bios_rom=Path("bios"), vga_rom=Path("vga"), ps2_late=True)
        modes = {"smoke": True, "recovery_handshake": True, "clipboard": True, "workspace": True,
                 "switcher": True, "scale": 2, "session_route": True, "library": True,
                 "library_parent": Path("other"), "calculator_recall": True, "calculator_undo": True,
                 "calculator_result": True, "readonly": True, "readonly_parent": Path("other"),
                 "readonly_mode": True, "av": True, "xhci_session": True, "no_input": "absent",
                 "leaf_loss": True, "keylock_shutdown": True, "auth_shutdown": True,
                 "assist_shutdown": True, "foreign_disk": "gpt", "foreign_marked": True,
                 "tpm": Path("tpm"), "tpm_cut": True}
        with unittest.mock.patch.object(runner, "validate_build") as build:
            for name, value in modes.items():
                with self.subTest(mode=name), self.assertRaisesRegex(ValueError, "separate 100% TEST"):
                    runner.run(**{**options, name: value})
            build.assert_not_called()
        self.assertIs(inspect.signature(runner.run).parameters["ps2_late"].default, False)
        self.assertEqual(runner.max_harness_timeout(1, False, False), 1800)

    def test_auth_tpm_cli_cannot_bypass_test_mode_isolation(self):
        result = subprocess.run([sys.executable, "-B", str(Path(runner.__file__)),
                                 "--ps2-late", "--auth-tpm", "--bios-rom", "unused",
                                 "--vga-rom", "unused"], capture_output=True, text=True)
        self.assertEqual(result.returncode, 2)
        self.assertIn("--ps2-late cannot be combined with --auth-tpm", result.stderr)

    def test_manifest_must_match_test_feature_without_affecting_existing_profiles(self):
        for feature in (runner.PS2_LATE_FEATURE, runner.FEATURE, runner.XHCI_SESSION_FEATURE):
            manifest = dict(kernel_feature=feature, loader_feature="desktop-mode", source_sha256="frozen",
                            source_fingerprint_version=3, materiaal={"apps": []})
            path = unittest.mock.Mock()
            path.read_bytes.return_value = b"kernel"
            with unittest.mock.patch.object(runner, "load_json", return_value=manifest), \
                    unittest.mock.patch.object(runner, "private_path", return_value=path), \
                    unittest.mock.patch.object(runner, "check_esp"), unittest.mock.patch.object(runner, "NAMES", set()):
                self.assertIs(runner.validate_build("frozen", feature), manifest)
                manifest["kernel_feature"] = "wrong-profile"
                with self.assertRaisesRegex(ValueError, "kernel_feature"):
                    runner.validate_build("frozen", feature)
                if feature == runner.PS2_LATE_FEATURE:
                    with self.assertRaisesRegex(ValueError, "100% scale"):
                        runner.validate_build("frozen", feature, 2)


if __name__ == "__main__":
    unittest.main()
