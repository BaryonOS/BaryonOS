"""Comparison of the injection image with the product image, on synthetic builds (#530)."""
import copy
import json
from pathlib import Path
import sys
import tempfile
import tomllib
import unittest

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))
import build
from public_secret_scan import PUBLIC_SECRETS
import recovery_image_check as ic
from common import ROOT, sha256_bytes

PRODUCT, INJECTION = "native-window-session-net", "test-window-session-net-recovery"
FEATURES = {PRODUCT: ["native-window-session"], "native-window-session": [], INJECTION: [PRODUCT]}
KERNELS = (b"\x7fELF product", b"\x7fELF " + ic.MARKER)


def manifest(feature, kernel):
    return {"schema_version": 1, "profile": feature, "kernel_feature": feature, "loader_feature": "desktop-product",
            "source_sha256": "a" * 64, "loader": {"sha256": "b" * 64}, "kernel": {"sha256": sha256_bytes(kernel)},
            "materiaal": {"apps": [{"name": "compositor", "sha256": "c" * 64}, {"name": "files", "sha256": "d" * 64}]}}


def starts(kernel, shift=0.0, **changes):
    return json.dumps({"format": "recovery-starts", "version": 1, "kernel_sha256": sha256_bytes(kernel),
                       "hardware_class": "vm-kvm", "hardware_label": "synthetic", "foreign_load": 0.01,
                       "ready_s": [5 + i / 100 + shift for i in range(100)],
                       "latency_ms": [1 + i / 100 for i in range(100)]} | changes).encode()


class ImageCheck(unittest.TestCase):
    def setUp(self):
        self.product, self.injection = manifest(PRODUCT, KERNELS[0]), manifest(INJECTION, KERNELS[1])

    def check(self, features=FEATURES, kernels=KERNELS, a=None, b=None, changed=()):
        return ic.check(features, self.product, self.injection, *kernels, a or starts(KERNELS[0]),
                        b or starts(KERNELS[1]), list(changed))

    def test_equal_images_pass(self):
        result = self.check()
        self.assertTrue(result["passed"])
        self.assertEqual(result["kernel_sha256"], sha256_bytes(KERNELS[1]))

    def test_any_other_difference_is_refused(self):
        original = copy.deepcopy(self.injection)
        for name, change in {"source": lambda m: m.update(source_sha256="e" * 64),
                             "loader": lambda m: m["loader"].update(sha256="e" * 64),
                             "process": lambda m: m["materiaal"]["apps"][1].update(sha256="e" * 64),
                             "extra process": lambda m: m["materiaal"]["apps"].append({"name": "x", "sha256": "e" * 64}),
                             "extra field": lambda m: m.update(probe=True)}.items():
            self.injection = copy.deepcopy(original)
            change(self.injection)
            with self.subTest(name), self.assertRaisesRegex(ValueError, "outside the injection"):
                self.check(changed=["compositor"])

    def test_only_a_named_process_may_carry_the_fault(self):
        self.injection["materiaal"]["apps"][0]["sha256"] = "e" * 64
        with self.assertRaisesRegex(ValueError, "outside the injection"):
            self.check()
        self.assertEqual(self.check(changed=["compositor"])["changed"], ["compositor"])
        with self.assertRaisesRegex(ValueError, "named as changed but equal"):
            self.check(changed=["compositor", "files"])
        with self.assertRaisesRegex(ValueError, "not a process"):
            self.check(changed=["apps"])

    def test_marker_and_kernel_binding(self):
        for product, injection, reason in ((KERNELS[1], KERNELS[1], "product kernel contains"),
                                           (KERNELS[0], b"\x7fELF none", "does not contain")):
            self.product, self.injection = manifest(PRODUCT, product), manifest(INJECTION, injection)
            with self.subTest(reason), self.assertRaisesRegex(ValueError, reason):
                self.check(kernels=(product, injection))
        with self.assertRaisesRegex(ValueError, "does not match its manifest"):
            self.check(kernels=(KERNELS[0], b"other"))

    def test_feature_rules(self):
        for features, reason in ((FEATURES | {INJECTION: [PRODUCT, "native-smp"]}, "enables only"),
                                 (FEATURES | {"native-window-session": [INJECTION]}, "reaches")):
            with self.subTest(reason), self.assertRaisesRegex(ValueError, reason):
                self.check(features=features)

    def test_changed_behaviour_fails_and_shows_the_difference(self):
        result = self.check(b=starts(KERNELS[1], 0.5))
        self.assertFalse(result["passed"])
        self.assertAlmostEqual(result["behaviour"]["ready_s"]["difference"]["p50"], 0.5)
        self.assertTrue(self.check(b=starts(KERNELS[1], 0.4))["passed"])

    def test_bad_starts_are_refused(self):
        for changes in ({"ready_s": [1.0] * 99}, {"latency_ms": [0] * 100}, {"foreign_load": 0.11},
                        {"kernel_sha256": "f" * 64}, {"hardware_label": "other"}):
            with self.subTest(changes=list(changes)), self.assertRaisesRegex(ValueError, "starts"):
                self.check(b=starts(KERNELS[1], **changes))


class Repository(unittest.TestCase):
    def test_no_product_image_reaches_a_test_feature(self):
        features = tomllib.loads((ROOT / "kernel/Cargo.toml").read_text(encoding="utf-8"))["features"]
        for product in build.PRODUCT_DISPLAY_FEATURES:
            with self.subTest(product):
                self.assertEqual([f for f in ic.closure(features, product) if f.startswith("test-")], [])
        self.assertEqual(features["default"], [])
        # A security key opens no computer before lost keys can be replaced (#2406).
        self.assertEqual([profile for profile in build.KERNEL_FEATURES
                          if "security-key" in ic.closure(features, profile)], ["test-security-key"])

    def test_no_service_of_the_sign_in_reaches_a_test_feature(self):
        path = ROOT / "sdk/examples/window-session/Cargo.toml"
        features = tomllib.loads(path.read_text(encoding="utf-8"))["features"]
        self.assertEqual([f for f in ic.closure(features, "sign-in") if "test" in f], [])

    def test_product_checks_only_the_selected_binaries_before_packaging(self):
        secret = next(iter(PUBLIC_SECRETS.values()))
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "unused.elf").write_bytes(secret)
            loader, kernel, app, service = files = [
                root / name for name in ("loader.efi", "kernel", "app.elf", "service.elf")]
            for path in files:
                path.write_bytes(b"clean")
            for path in files:
                with self.subTest(path=path.name):
                    path.write_bytes(secret)
                    with self.assertRaisesRegex(ValueError, "Public test secret"):
                        build.check_product_inputs(loader, kernel, [str(app), str(service)])
                    path.write_bytes(b"clean")
            build.check_product_inputs(loader, kernel, [str(app), str(service)])
            with self.assertRaisesRegex(ValueError, "No files to scan"):
                build.check_product_inputs(loader, kernel, [])

    def test_a_build_takes_each_marker_only_in_its_test_profile(self):
        self.assertEqual(build.WINDOW_RECOVERY_MARKER, ic.MARKER)
        source = (ROOT / "kernel/src/m2/m3/window_sign_in.rs").read_bytes()
        self.assertIn(b'*b"' + build.WINDOW_SIGN_IN_MARKER + b'"', source)
        markers = {build.WINDOW_RECOVERY_FEATURE: ic.MARKER, build.WINDOW_SIGN_IN_FEATURE: build.WINDOW_SIGN_IN_MARKER,
                   "test-security-key": build.SECURITY_KEY_MARKER}
        self.assertIn(build.SECURITY_KEY_MARKER, (ROOT / "kernel/src/m2/m3/security_key.rs").read_bytes())
        for feature in (*build.PRODUCT_DISPLAY_FEATURES, *markers, None):
            own = markers.get(feature, b"")
            with self.subTest(feature):
                build.check_injection(feature, b"x" + own)
                for wrong in {own, *markers.values()} - {own} | ({b""} if own else set()):
                    with self.assertRaises(ValueError):
                        build.check_injection(feature, b"x" + wrong)


if __name__ == "__main__":
    unittest.main()
