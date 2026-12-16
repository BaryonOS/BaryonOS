"""Selection logic of the cargo-deny licence gate (tools/deny_licences.py)."""
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import deny_licences  # noqa: E402

TRACKED = [
    "Cargo.toml", "Cargo.lock",
    "crates/a/Cargo.toml", "crates/a/Cargo.lock",
    "services/x/vendor/y/Cargo.toml", "services/x/vendor/y/Cargo.lock",
    "experiments/quantum/third-party/q/Cargo.toml", "experiments/quantum/third-party/q/Cargo.lock",
    "fixtures/orphan/Cargo.lock",
    "deny.toml",
]


class GatedRootsTests(unittest.TestCase):
    def test_vendored_third_party_and_orphan_lockfiles_are_not_gated(self):
        self.assertEqual(deny_licences.gated_roots(TRACKED), [".", "crates/a"])


class SelectionTests(unittest.TestCase):
    roots = [".", "crates/a"]

    def test_only_changed_lockfiles_are_checked(self):
        self.assertEqual(deny_licences.selected(["crates/a/Cargo.lock", "crates/a/src/lib.rs"], self.roots),
                         ["crates/a"])
        self.assertEqual(deny_licences.selected(["Cargo.lock"], self.roots), ["."])

    def test_a_manifest_change_checks_the_nearest_enclosing_workspace(self):
        self.assertEqual(deny_licences.selected(["crates/a/Cargo.toml"], self.roots), ["crates/a"])
        self.assertEqual(deny_licences.selected(["crates/a/member/Cargo.toml"], self.roots), ["crates/a"])
        self.assertEqual(deny_licences.selected(["kernel/Cargo.toml"], self.roots), ["."])

    def test_source_changes_check_nothing(self):
        self.assertEqual(deny_licences.selected(["crates/a/src/lib.rs", "README.md"], self.roots), [])

    def test_a_policy_or_tool_change_checks_every_workspace(self):
        for path in ("deny.toml", "tools/deny_licences.py"):
            self.assertEqual(deny_licences.selected([path], self.roots), self.roots)

    def test_a_removed_gated_lockfile_is_reported(self):
        tracked = [path for path in TRACKED if path != "crates/a/Cargo.lock"]
        self.assertEqual(deny_licences.removed_lockfiles(["crates/a/Cargo.lock"], tracked), ["crates/a/Cargo.lock"])
        # Removing the whole workspace, or a lockfile that is still tracked, is not a removal finding.
        gone = [path for path in tracked if not path.startswith("crates/a/")]
        self.assertEqual(deny_licences.removed_lockfiles(["crates/a/Cargo.lock", "crates/a/Cargo.toml"], gone), [])
        self.assertEqual(deny_licences.removed_lockfiles(["crates/a/Cargo.lock"], TRACKED), [])

    def test_a_vendored_lockfile_change_checks_nothing(self):
        for path in ("services/x/vendor/y/Cargo.lock", "services/x/vendor/y/Cargo.toml",
                     "experiments/quantum/third-party/q/Cargo.toml"):
            self.assertEqual(deny_licences.selected([path], self.roots), [])


if __name__ == "__main__":
    unittest.main()
