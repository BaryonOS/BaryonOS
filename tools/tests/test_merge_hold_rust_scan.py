"""The rule that leaves the Rust scan out of a merge group (ADR-CI-RUST-SCAN-20261222)."""
from __future__ import annotations

import ast
import os
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import merge_hold  # noqa: E402

SELECT = {"mode": "select"}
GIT = ("git", "-c", "user.name=test", "-c", "user.email=test@example.invalid", "-c", "commit.gpgsign=false")


class MergeGroupDiffTests(unittest.TestCase):
    """Real commits: the base is main, each later commit is one entry of the merge group."""

    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.repo = Path(directory.name)
        self.addCleanup(os.chdir, os.getcwd())
        os.chdir(self.repo)
        self.run_git("init", "-q")
        self.base = self.entry({"docs/a.md": "a", "docs/old.md": "a longer text that git finds again after a rename",
                                "crates/x/src/lib.rs": "pub fn x() {}"})

    def run_git(self, *args):
        return subprocess.run([*GIT, *args], check=True, capture_output=True, text=True).stdout.strip()

    def entry(self, files, removed=()):
        for name, text in files.items():
            path = self.repo / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text, encoding="utf-8")
        for name in removed:
            (self.repo / name).unlink()
        self.run_git("add", "-A")
        self.run_git("commit", "-q", "--allow-empty", "-m", "entry")
        return self.run_git("rev-parse", "HEAD")

    def scan(self, head, plan=SELECT):
        return merge_hold.rust_scan(plan, self.base, head)

    def test_text_evidence_and_host_tests_leave_the_scan_out(self):
        head = self.entry({name: "x" for name in (
            "README.md", "docs/CI.md", "docs/progress/assessments/a.json", "tests/test_a.py", "tools/tests/test_b.py",
            "tools/run_window_session.py", "tools/test_window_session.py", "tools/windows-qemu/Start.ps1")})
        skip, reason = self.scan(head)
        self.assertIs(skip, True, reason)
        self.assertIn("none of the 8 changed files", reason)

    def test_every_direct_or_indirect_input_runs_the_scan(self):
        for name in ("crates/x/src/lib.rs", "Cargo.toml", "sdk/Cargo.toml", "Cargo.lock", "rust-toolchain.toml",
                     "rust-toolchain", ".cargo/config.toml", "docs/.cargo/config", "kernel/build.rs", "kernel/linker.ld",
                     "boot/entry.S", "services/pdf-render/vendor/a/README", "tests/vendor/a.txt", "deny.toml",
                     "clippy.toml", ".github/workflows/codeql.yml", ".github/workflows/ci.yml",
                     ".github/actions/setup-python/requirements.txt", ".github/ci-impact.toml", ".gitattributes",
                     "tools/build.py", "tools/build_users.py", "tools/common.py", "tools/codeql_one_workspace.py",
                     "tools/merge_hold.py", "docs/verification/a/reader.rs", "docs/verification/a/Cargo.toml",
                     "tests/fixture.c", "docs/a/entry.S", "tests/a/link.ld", "tests/a/x.h", "tests/build.py",
                     "docs/build.py/a.json", "docs/a/rust-toolchain", "tests/a/build.cxx", "docs/a.inc", "docs/a.a",
                     "docs/a.RS", "docs/a/src", "userspace/probe/data.bin", "userspace/probe/README.md",
                     "tools/windows-qemu/a.toml", "ui/system/icons.json", "services/image-codec/seed.bin",
                     "a new kind of file", "newtop/readme.md"):
            with self.subTest(name=name):
                self.run_git("checkout", "-q", "--detach", self.base)
                skip, reason = self.scan(self.entry({name: "changed", "docs/a.md": "b"}))
                self.assertIs(skip, False)
                self.assertIn("Rust scan runs: 1 of 2 changed files", reason)
                self.assertIn(name, reason)

    def test_a_rust_change_of_an_entry_ahead_runs_the_scan_for_the_whole_group(self):
        self.entry({"crates/x/src/lib.rs": "pub fn y() {}"})
        head = self.entry({"docs/a.md": "only text in this entry"})
        self.assertIs(self.scan(head)[0], False)

    def test_a_group_of_text_entries_leaves_the_scan_out(self):
        self.entry({"docs/a.md": "b"})
        self.assertIs(self.scan(self.entry({"tests/test_a.py": "c"}))[0], True)

    def test_a_removed_source_and_both_names_of_a_rename_count(self):
        self.assertIs(self.scan(self.entry({}, removed=["crates/x/src/lib.rs"]))[0], False)
        self.run_git("checkout", "-q", "--detach", self.base)
        text = (self.repo / "docs/old.md").read_text(encoding="utf-8")
        moved = self.entry({"crates/x/data.txt": text}, removed=["docs/old.md"])
        self.assertIs(self.scan(moved)[0], False)
        self.run_git("checkout", "-q", "--detach", self.base)
        self.assertIs(self.scan(self.entry({"docs/new.md": text}, removed=["docs/old.md"]))[0], True)

    def test_doubt_runs_the_scan(self):
        text = self.entry({"docs/a.md": "b"})
        self.assertIs(self.scan(text)[0], True)
        for plan in ({"mode": "full"}, {}):
            self.assertIs(self.scan(text, plan)[0], False)
        self.assertIs(self.scan("f" * 40)[0], False)  # an unknown commit: git fails
        self.assertIs(self.scan(self.base)[0], False)  # nothing listed
        for error in (OSError("no git"), subprocess.TimeoutExpired("git", 1),
                      UnicodeDecodeError("utf-8", b"\xff", 0, 1, "bad")):
            with mock.patch.object(merge_hold, "git", side_effect=error):
                self.assertIs(self.scan(text)[0], False)
        with mock.patch.object(merge_hold, "git", return_value=(1, "M\0docs/a.md\0")):
            self.assertIs(self.scan(text)[0], False)
        for listing in ("M\0docs/a.md\0M\0", "T\0docs/a.md\0", "R100\0docs/a.md\0docs/b.md\0", "docs/a.md\0"):
            with self.subTest(listing=listing), mock.patch.object(merge_hold, "git", return_value=(0, listing)):
                self.assertIs(self.scan(text)[0], False)


class GateAnswerTests(unittest.TestCase):
    def test_the_gate_answers_for_the_scan_and_says_why(self):
        for skip in (True, False):
            with mock.patch.dict(os.environ, {"MERGE_GROUP_BASE_SHA": "b" * 40, "BASE_SHA": "a" * 40}), \
                    mock.patch.object(merge_hold, "queue_ref", return_value=("c" * 40, "", None)), \
                    mock.patch.object(merge_hold, "merge_group_plan", return_value=SELECT), \
                    mock.patch.object(merge_hold, "rust_scan", return_value=(skip, "the reason")) as rule, \
                    mock.patch("builtins.print") as shown:
                self.assertIs(merge_hold.merge_group_skip(merge_hold.RUST_SCAN), skip)
            rule.assert_called_once_with(SELECT, "a" * 40, "c" * 40)
            shown.assert_called_once_with("::notice::the reason")


class RepositoryInputTests(unittest.TestCase):
    def test_every_tool_that_a_build_script_imports_runs_the_scan(self):
        listed = subprocess.run(["git", "ls-files", "-z", "tools/build*.py", "*/build.py"], cwd=ROOT, check=True,
                                capture_output=True, text=True)
        unread = list(filter(None, listed.stdout.split("\0")))
        used = set(unread)
        while unread:  # also what an imported tool imports
            for node in ast.walk(ast.parse((ROOT / unread.pop()).read_text(encoding="utf-8"))):
                names = [alias.name for alias in node.names] if isinstance(node, (ast.Import, ast.ImportFrom)) else []
                names += [node.module or ""] if isinstance(node, ast.ImportFrom) else []
                found = {path for path in (f"tools/{module.removeprefix('tools.')}.py" for module in names)
                         if (ROOT / path).is_file()} - used
                used |= found
                unread += found
        self.assertIn("tools/run_memory.py", used)
        for path in sorted(used):
            with self.subTest(path=path):
                self.assertTrue(merge_hold.RUST_SCAN_INPUT.fullmatch(path)
                                or not merge_hold.RUST_SCAN_UNAFFECTED.fullmatch(path))

    def test_no_rust_source_reads_a_file_the_rule_treats_as_unaffecting(self):
        """include!, include_str!, include_bytes! and #[path] of tracked sources stay outside the list."""
        listed = subprocess.run(["git", "ls-files", "-z", "*.rs"], cwd=ROOT, check=True, capture_output=True)
        reads = re.compile(r'(?:include(?:_str|_bytes)?!\s*\(|#\[path\s*=)\s*'
                           r'(concat!\s*\(\s*env!\s*\(\s*"CARGO_MANIFEST_DIR"\s*\)\s*,)?\s*"([^"]+)"')
        seen = 0
        for name in filter(None, listed.stdout.decode().split("\0")):
            source = Path(name)
            for manifest, target in reads.findall((ROOT / name).read_text(encoding="utf-8", errors="replace")):
                start = source.parent
                if manifest:
                    start = next(folder for folder in source.parents if (ROOT / folder / "Cargo.toml").is_file())
                path = os.path.normpath(start / target.lstrip("/"))
                seen += 1
                with self.subTest(source=name, reads=path):
                    self.assertTrue(merge_hold.RUST_SCAN_INPUT.fullmatch(path)
                                    or not merge_hold.RUST_SCAN_UNAFFECTED.fullmatch(path))
        self.assertGreater(seen, 100)


if __name__ == "__main__":
    unittest.main()
