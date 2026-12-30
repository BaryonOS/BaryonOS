"""Host tests for the AArch64 portability check; they start no compiler."""
import unittest
from unittest.mock import patch

from tools import check_arm64_portable as check


class PortabilityTests(unittest.TestCase):
    def setUp(self):
        self.found = sorted(check.X86_ONLY | {"crates/kernel-core"})

    def problems(self, failing, found=None):
        """Run the decision with a build that fails for the named libraries."""
        def build(manifest):
            name = manifest.removesuffix("/Cargo.toml")
            return (101, f"error in {name}") if name in failing else (0, "")
        return check.problems(self.found if found is None else found, build)

    def test_the_recorded_state_passes(self):
        self.assertEqual(self.problems(check.X86_ONLY), [])

    def test_a_portable_library_that_stops_compiling_fails_with_its_output(self):
        message, = self.problems(check.X86_ONLY | {"crates/kernel-core"})
        self.assertIn("crates/kernel-core: does not compile", message)
        self.assertIn("error in crates/kernel-core", message)

    @patch.object(check, "X86_ONLY", frozenset({"drivers/example"}))
    def test_a_listed_library_that_compiles_must_leave_the_list(self):
        message, = self.problems(set(), ["drivers/example"])
        self.assertIn("drivers/example: compiles", message)

    @patch.object(check, "X86_ONLY", frozenset({"drivers/example"}))
    def test_a_listed_library_that_is_gone_must_leave_the_list(self):
        message, = self.problems(set(), ["crates/kernel-core"])
        self.assertIn("drivers/example: listed", message)

    def test_every_listed_library_has_a_tracked_manifest_and_vendored_code_is_left_out(self):
        tracked = check.manifests()
        self.assertLessEqual({f"{name}/Cargo.toml" for name in check.X86_ONLY}, set(tracked))
        self.assertFalse([path for path in tracked if "vendor" in path])


if __name__ == "__main__":
    unittest.main()
