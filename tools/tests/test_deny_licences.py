"""Selection logic of the cargo-deny licence gate (tools/deny_licences.py)."""
import contextlib
import io
import os
import shutil
import subprocess
import sys
import tempfile
import unittest.mock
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


class GitRepositoryTests(unittest.TestCase):
    """The gate against a disposable git repository: what git itself reports."""

    def setUp(self):
        self.repo = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.repo)
        cwd = os.getcwd()
        os.chdir(self.repo)
        self.addCleanup(os.chdir, cwd)
        self.git("init", "-q")
        (self.repo / "Cargo.toml").write_text("[workspace]\n")
        (self.repo / "Cargo.lock").write_text("version = 4\n")
        self.base = self.commit("base")

    def git(self, *args):
        return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid",
                               "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", *args],
                              check=True, capture_output=True, text=True).stdout.strip()

    def commit(self, message):
        self.git("add", "-A")
        self.git("commit", "-q", "-m", message)
        return self.git("rev-parse", "HEAD")

    def run_gate(self, head="HEAD"):
        argv = ["deny_licences.py", "--base", self.base, "--head", head]
        with unittest.mock.patch.object(sys, "argv", argv), contextlib.redirect_stdout(io.StringIO()) as out:
            return deny_licences.main(), out.getvalue()

    def test_a_lockfile_renamed_away_fails_the_gate(self):
        self.git("mv", "Cargo.lock", "Cargo.lock.old")
        self.commit("move the lockfile away")
        status, out = self.run_gate()
        self.assertEqual(status, 1)
        self.assertIn("Cargo.lock was removed", out)

    def test_tracked_files_come_from_the_head_revision_not_the_checkout(self):
        (self.repo / "Cargo.lock").unlink()
        head = self.commit("remove the lockfile")
        self.git("checkout", "-q", self.base)  # this checkout still tracks Cargo.lock
        status, out = self.run_gate(head)
        self.assertEqual(status, 1)
        self.assertIn("Cargo.lock was removed", out)

    def test_non_utf8_path_names_do_not_crash_git_output_parsing(self):
        name = os.fsdecode(b"bad-\xff.txt")
        (self.repo / name).write_text("x")
        self.commit("non-UTF-8 name")
        self.assertIn(name, deny_licences.git_lines("ls-files"))


if __name__ == "__main__":
    unittest.main()
