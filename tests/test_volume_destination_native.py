"""S09 R5 destination-native: the test-dest-id build gate and its evidence contract."""
from pathlib import Path
import re
import sys
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import build  # noqa: E402
import dest_format_check  # noqa: E402

CRATE = ROOT / "services/destination-native"


def rust_test_id() -> bytes:
    literal = re.search(r'pub const TEST_ID: \[u8; ID\] = \*b"([^"]*)";',
                        (CRATE / "src/lib.rs").read_text(encoding="utf-8")).group(1)
    return literal.encode().decode("unicode_escape").encode("latin-1")


class DestServiceFeatureGate(unittest.TestCase):
    def test_dest_negative_profiles_are_single_feature_builds(self):
        negative = ("test-volume-dest-format-red", "test-volume-dest-format-revoke",
                    "test-volume-dest-format-closed", "test-volume-dest-grant-once-red",
                    "test-volume-dest-export-red", "test-volume-dest-export-badseal")
        for profile in negative:
            build.validate_dest_negative_profile(profile)
            with self.subTest(profile=profile), self.assertRaisesRegex(
                    ValueError, "single-feature build"):
                build.validate_dest_negative_profile(profile + ",test-volume-k5")
        for left in negative:
            for right in negative:
                if left != right:
                    with self.subTest(left=left, right=right), self.assertRaisesRegex(
                            ValueError, "single-feature build"):
                        build.validate_dest_negative_profile(left + "," + right)

    def test_loss_code_is_only_in_the_two_negative_dialog_builds(self):
        base = "destination-native/test-dest-id"
        for profile in ("test-volume-dest-format", "test-volume-dest-format-red",
                        "test-volume-dest-grant-once", "test-volume-dest-grant-once-red"):
            self.assertEqual(build.dest_example_features(profile), base)
        for profile in ("test-volume-dest-format-revoke", "test-volume-dest-format-closed"):
            self.assertEqual(build.dest_example_features(profile), base + ",facility-loss-test")
        # The portal and the dialog's export script exist only in the two export builds.
        for profile in ("test-volume-dest-export", "test-volume-dest-export-red"):
            self.assertEqual(build.dest_example_features(profile), base + ",export-test")
        # Each further export stage builds only its own ring-3 variant.
        for profile, stage in (("test-volume-dest-export-tail", "tail"),
                               ("test-volume-dest-export-badseal", "badseal"),
                               ("test-volume-dest-export-2", "second"),
                               ("test-volume-dest-full", "full"),
                               ("test-volume-dest-full-verify", "full-verify"),
                               ("test-volume-dest-restore", "restore"),
                               ("test-volume-dest-verify", "verify")):
            self.assertEqual(build.dest_example_features(profile), base + ",export-test,export-" + stage)

    def test_bound_volume_service_matches_exactly_the_portal_profiles(self):
        actual = {f"test-volume-{case}" for case in build.VOLUME_DEST_CASES
                  if "export-test" in build.dest_example_features(f"test-volume-{case}").split(",")}
        self.assertEqual(build.VOLUME_DEST_PORTAL_FEATURES, actual)
        self.assertNotIn("native-volume", build.VOLUME_DEST_PORTAL_FEATURES)
        self.assertIn("test-volume-dest-restore", actual)
        self.assertIn("test-volume-dest-verify", actual)

    def test_dest_profiles_get_the_fixed_id(self):
        for profile in ("test-volume-dest-format", "test-volume-dest-export-2", "test-volume-dest-restore"):
            self.assertEqual(build.dest_service_features(profile), ("test-dest-id",))

    def test_every_other_profile_is_refused(self):
        for profile in (None, "", "native-volume", "native-system", "test-volume-archive-device",
                        "test-volume-dest", "test-volume-dest-", "test-volume-k5",
                        "xtest-volume-dest-format", "TEST-VOLUME-DEST-FORMAT"):
            with self.subTest(profile=profile), self.assertRaises(SystemExit):
                build.dest_service_features(profile)

    def test_feature_is_off_by_default(self):
        manifest = (CRATE / "Cargo.toml").read_text(encoding="utf-8")
        self.assertIn('test-dest-id = ["dep:volume-core"]', manifest)
        self.assertRegex(manifest, r"(?m)^volume-core = .*optional = true")
        self.assertNotRegex(manifest, r"(?m)^default\s*=")

    def test_dialog_exists_only_with_the_fixed_id(self):
        # B's D3: the test-only dialog driver is gated like test-dest-id.
        lib = (CRATE / "src/lib.rs").read_text(encoding="utf-8")
        self.assertIn('#[cfg(feature = "test-dest-id")]\npub mod dialog;', lib)
        self.assertIn('#[cfg(feature = "test-dest-id")]\npub mod restore;', lib)

    def test_dest_dialog_elf_reaches_only_a_dest_kernel(self):
        # B's D3 on #821: the same gate as test-dest-id, in both env sources.
        for elf in ({"NOS_DEST_DIALOG_ELF": "dialog.elf"}, {"NOS_DEST_PORTAL_ELF": "portal.elf"}):
            for profile in ("test-volume-dest-format", "test-volume-dest-export"):
                build.refuse_dest_dialog(profile, elf, {})
                build.refuse_dest_dialog(profile, None, elf)
            for profile in (None, "", "native-volume", "test-volume-archive-device",
                            "test-volume-dest-", "xtest-volume-dest-format"):
                for extra, environ in ((elf, {}), (None, elf)):
                    with self.subTest(profile=profile, elf=elf, inherited=not extra), \
                            self.assertRaises(SystemExit):
                        build.refuse_dest_dialog(profile, extra, environ)
            build.refuse_dest_dialog(profile, {"NOS_DEST_SERVICE_ELF": "x"}, {})

    def test_no_other_manifest_names_the_fixed_id_feature(self):
        # B's G1 on #823: Cargo feature unification must not be able to switch
        # test-dest-id on through a dependent; only build.py enables it.
        own = ROOT / "services/destination-native/Cargo.toml"
        manifests = [p for p in ROOT.rglob("Cargo.toml")
                     if not {"target", "build", ".git"} & set(p.relative_to(ROOT).parts)]
        self.assertIn(own, manifests)
        offenders = [str(p.relative_to(ROOT)) for p in manifests
                     if p != own and "test-dest-id" in p.read_text()]
        self.assertEqual(offenders, [])


class DestEvidenceContract(unittest.TestCase):
    def test_rust_fixed_id_equals_the_oracle_id(self):
        self.assertEqual(rust_test_id(), dest_format_check.TEST_ID)

    def test_golden_evidence_passes_the_host_rule(self):
        # The Rust unit test pins `evidence()` to this fixture byte for byte.
        golden = (CRATE / "tests/format-evidence.txt").read_text(encoding="utf-8")
        stdout = golden + "DEST:CASE:dest-format:PASS\n"
        self.assertEqual(dest_format_check.check_output(stdout, 33), [])

    def test_golden_evidence_without_the_label_fails(self):
        golden = (CRATE / "tests/format-evidence.txt").read_text(encoding="utf-8")
        stdout = golden.replace("DEST:ID:TEST-ONLY\n", "") + "DEST:CASE:dest-format:PASS\n"
        self.assertIn("missing DEST:ID:TEST-ONLY", dest_format_check.check_output(stdout, 33))


if __name__ == "__main__":
    unittest.main()
