"""Selection logic of the cargo-deny licence gate (tools/deny_licences.py)."""
import contextlib
import io
import os
import shutil
import subprocess
import sys
import tempfile
import unittest.mock
from pathlib import Path, PurePosixPath

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import deny_licences  # noqa: E402

TRACKED = [
    "Cargo.toml", "Cargo.lock",
    "crates/a/Cargo.toml", "crates/a/Cargo.lock",
    "services/x/vendor/y/Cargo.toml", "services/x/vendor/y/Cargo.lock",
    "services/net-stack-vendor/y/Cargo.toml", "services/net-stack-vendor/y/Cargo.lock",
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
                     "services/net-stack-vendor/y/Cargo.lock", "services/net-stack-vendor/y/Cargo.toml",
                     "experiments/quantum/third-party/q/Cargo.toml"):
            self.assertEqual(deny_licences.selected([path], self.roots), [])

    def test_only_established_vendor_roots_are_excluded(self):
        self.assertTrue(deny_licences.excluded(PurePosixPath("services/x/vendor/y/Cargo.lock")))
        self.assertTrue(deny_licences.excluded(PurePosixPath("services/net-stack-vendor/y/Cargo.lock")))
        self.assertFalse(deny_licences.excluded(PurePosixPath("services/payments-vendor/y/Cargo.lock")))
        self.assertFalse(deny_licences.excluded(PurePosixPath("app/net-stack-vendor/y/Cargo.lock")))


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

    def run_gate(self, head="HEAD", *extra):
        argv = ["deny_licences.py", "--base", self.base, "--head", head, *extra]
        with unittest.mock.patch.object(sys, "argv", argv), contextlib.redirect_stdout(io.StringIO()) as out:
            return deny_licences.main(), out.getvalue()

    def test_a_lockfile_renamed_away_fails_the_gate(self):
        self.git("mv", "Cargo.lock", "Cargo.lock.old")
        self.commit("move the lockfile away")
        status, out = self.run_gate()
        self.assertEqual(status, 1)
        self.assertIn("Cargo.lock was removed", out)

    def test_the_advisory_check_runs_cargo_deny_advisories_on_the_changed_workspace(self):
        (self.repo / "Cargo.lock").write_text("version = 4\n# changed\n")
        self.commit("change the lockfile")
        real_run = subprocess.run
        with unittest.mock.patch.object(deny_licences.subprocess, "run") as run:
            run.side_effect = lambda command, *a, **k: (
                subprocess.CompletedProcess(command, 1) if command[:2] == ["cargo", "deny"]
                else real_run(command, *a, **k))
            status, out = self.run_gate("HEAD", "--check", "advisories")
        deny = [c.args[0] for c in run.call_args_list if c.args[0][:2] == ["cargo", "deny"]]
        self.assertEqual([command[-2:] for command in deny], [["check", "advisories"]])
        self.assertEqual(status, 1)
        self.assertIn("title=Advisory gate", out)
        self.assertNotIn("Specialist J", out)

    def test_batch_refreshes_advisories_once_and_fails_closed(self):
        (self.repo / "deny.toml").write_text("")
        other = self.repo / "second"
        other.mkdir()
        (other / "Cargo.toml").write_text("[workspace]\n")
        (other / "Cargo.lock").write_text("version = 4\n")
        self.commit("audit both workspaces")
        real_run = subprocess.run
        for failure in (None, "db", "index", "advisories"):
            calls = []

            def invoke(command, *args, **kwargs):
                if command[:2] != ["cargo", "deny"]:
                    return real_run(command, *args, **kwargs)
                calls.append(command)
                return subprocess.CompletedProcess(command, int(command[-1] == failure))

            with self.subTest(failure=failure), unittest.mock.patch.object(subprocess, "run", invoke):
                status, _ = self.run_gate("HEAD", "--check", "advisories")
                self.assertEqual(status, int(failure is not None))
                self.assertEqual(calls[0][-2:], ["fetch", "db"])
                self.assertNotIn("--offline", calls[0])
                if failure == "db":
                    self.assertEqual(len(calls), 1)
                    continue
                self.assertEqual([cmd[-1] for cmd in calls].count("db"), 1)
                for manifest in ("Cargo.toml", "second/Cargo.toml"):
                    steps = [cmd for cmd in calls if manifest in cmd]
                    self.assertEqual(steps[0][-2:], ["fetch", "index"])
                    self.assertNotIn("--offline", steps[0])
                    if failure == "index":
                        self.assertEqual(len(steps), 1)
                    else:
                        self.assertEqual(steps[1][-3:], ["--offline", "check", "advisories"])
                        self.assertIn("--locked", steps[1])

    def test_an_unknown_check_is_refused(self):
        with self.assertRaises(SystemExit):
            self.run_gate("HEAD", "--check", "bans")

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

    def cargo_stub(self):
        """A `cargo` on PATH that passes, so the gate's selection can be tested without cargo-deny."""
        stub = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, stub)
        (stub / "cargo").write_text("#!/bin/sh\nexit 0\n")
        (stub / "cargo").chmod(0o755)
        return {**os.environ, "PATH": f"{stub}{os.pathsep}{os.environ['PATH']}"}

    def test_running_from_a_subfolder_still_checks_the_changed_workspace(self):
        (self.repo / "crates/app").mkdir(parents=True)
        (self.repo / "crates/app/Cargo.toml").write_text("[workspace]\n")
        (self.repo / "crates/app/Cargo.lock").write_text("version = 4\n")
        self.base = self.commit("nested workspace")
        (self.repo / "crates/app/Cargo.lock").write_text("version = 4\n# changed\n")
        self.commit("change the nested lockfile")
        os.chdir(self.repo / "crates")
        with unittest.mock.patch.dict(os.environ, self.cargo_stub()):
            status, out = self.run_gate()
        self.assertEqual(status, 0)
        self.assertIn("1/1 workspaces passed", out)

    def test_a_non_utf8_workspace_name_is_printed_not_a_crash(self):
        workspace = self.repo / os.fsdecode(b"ws-\xff")
        workspace.mkdir()
        (workspace / "Cargo.toml").write_text("[workspace]\n")
        (workspace / "Cargo.lock").write_text("version = 4\n")
        self.commit("non-UTF-8 workspace")
        env = {**self.cargo_stub(), "PYTHONIOENCODING": "utf-8", "LC_ALL": "C.UTF-8"}
        result = subprocess.run([sys.executable, "-B", deny_licences.__file__, "--base", self.base],
                                capture_output=True, text=True, errors="replace", env=env, check=False)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("ws-\\udcff", result.stdout)


if __name__ == "__main__":
    unittest.main()
