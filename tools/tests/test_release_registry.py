"""Append-only release version registry (owner decision on #1269, option A)."""
import io
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
import unittest.mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import release_registry as rr  # noqa: E402

HEADER = "schema_version = 1\n"
A, B, C = "a" * 64, "b" * 64, "c" * 64


def release(version, digest):
    return f'\n[[release]]\nversion = {version}\nartifact_sha256 = "{digest}"\n'


class RegistryRules(unittest.TestCase):
    def test_the_committed_registry_is_valid_and_empty(self):
        self.assertEqual(rr.entries((rr.ROOT / rr.REGISTRY).read_text(encoding="utf-8")), [])

    def test_appending_a_higher_version_passes(self):
        base = HEADER + release(1, A)
        self.assertEqual(rr.check(base + release(2, B), base), [(1, A), (2, B)])

    def test_a_reused_or_lower_version_is_refused(self):
        # Also the merge-queue case: two pull requests that both appended version 2.
        for text in (HEADER + release(2, A) + release(2, B), HEADER + release(3, A) + release(2, B)):
            with self.assertRaisesRegex(rr.RegistryError, "does not exceed"):
                rr.entries(text)

    def test_one_artifact_cannot_hold_two_versions(self):
        with self.assertRaisesRegex(rr.RegistryError, "already registered"):
            rr.entries(HEADER + release(1, A) + release(2, A))

    def test_deleting_changing_or_reordering_a_base_entry_is_refused(self):
        base = HEADER + release(1, A) + release(2, B)
        for head in (HEADER + release(1, A),  # deletion
                     HEADER + release(1, A) + release(2, C),  # changed digest
                     HEADER + release(1, A) + release(3, B),  # changed version
                     HEADER + release(2, B) + release(3, C)):  # older entry dropped
            with self.assertRaisesRegex(rr.RegistryError, "append-only"):
                rr.check(head, base)

    def test_an_append_cannot_change_a_base_line_without_a_final_newline(self):
        # Review finding: "version = 5" + appended "00\n" would read as version 500.
        base = HEADER + f'\n[[release]]\nartifact_sha256 = "{A}"\nversion = 5'
        self.assertEqual(rr.entries(base), [(5, A)])
        head = base + "00\n" + release(501, B)
        self.assertEqual(rr.entries(head), [(500, A), (501, B)])
        with self.assertRaisesRegex(rr.RegistryError, "canonical"):
            rr.check(head, base)
        self.assertEqual(rr.check(base + release(6, B), base), [(5, A), (6, B)])

    def test_non_canonical_appends_are_refused(self):
        base = HEADER + release(1, A)
        for added in (f'\n[[release]]\nversion = 0x2\nartifact_sha256 = "{B}"\n',
                      f'\n[[release]]\nversion = +2\nartifact_sha256 = "{B}"\n',
                      f'\n[[release]]\nartifact_sha256 = "{B}"\nversion = 2\n',
                      release(2, B) + "# note\n",
                      release(2, B).replace("\n", "\r\n")):
            with self.assertRaisesRegex(rr.RegistryError, "canonical", msg=added):
                rr.check(base + added, base)

    def test_a_line_ending_rewrite_of_the_base_is_refused(self):
        base = HEADER + release(1, A)
        with self.assertRaisesRegex(rr.RegistryError, "append-only"):
            rr.check(base.replace("\n", "\r\n") + release(2, B), base)

    def test_a_new_registry_starts_empty(self):
        self.assertEqual(rr.check(HEADER, None), [])
        for head in (HEADER + release(1, A), HEADER + "release = []\n"):
            with self.assertRaisesRegex(rr.RegistryError, "must not hold releases"):
                rr.check(head, None)

    def test_deleting_the_registry_is_refused(self):
        with self.assertRaisesRegex(rr.RegistryError, "deleted"):
            rr.check(None, HEADER)

    def test_malformed_rows_are_refused(self):
        for text in (HEADER + release(0, A), HEADER + release(2**32 + 1, A), HEADER + release('"1"', A),
                     HEADER + release(1, A.upper()), HEADER + release(1, A[:63]),
                     HEADER + release(1, A) + "label = 'x'\n", "schema_version = 2\n",
                     HEADER + "extra = 1\n", HEADER + "[[release]\n", HEADER + "[[release]]\nversion = true\n",
                     "schema_version = true\n"):
            with self.assertRaises(rr.RegistryError, msg=text):
                rr.entries(text)

    def test_a_broken_trusted_base_is_not_extended(self):
        # The head completes a row the base left without a digest: the head alone is valid.
        base = HEADER + "\n[[release]]\nversion = 1\n"
        head = base + f'artifact_sha256 = "{A}"\n'
        self.assertEqual(rr.entries(head), [(1, A)])
        with self.assertRaisesRegex(rr.RegistryError, "exactly version and artifact_sha256"):
            rr.check(head, base)

    def test_verify_needs_the_exact_pair(self):
        text = HEADER + release(1, A) + release(2, B)
        rr.verify(text, 2, B)
        for version, digest in ((2, A), (3, B), (1, B)):
            with self.assertRaisesRegex(rr.RegistryError, "not registered"):
                rr.verify(text, version, digest)


class RegistryAtRevisions(unittest.TestCase):
    """The CLI reads Git revisions: verify never consults the working tree."""

    def setUp(self):
        self.repo = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.git("init", "-q", "-b", "main")
        self.git("config", "user.email", "ci@example.invalid")
        self.git("config", "user.name", "ci")
        self.enterContext(unittest.mock.patch.object(rr, "ROOT", self.repo))

    def git(self, *args):
        return subprocess.run(["git", *args], cwd=self.repo, check=True, capture_output=True, text=True).stdout.strip()

    def commit(self, text):
        path = self.repo / rr.REGISTRY
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "registry")
        return self.git("rev-parse", "HEAD")

    def run_cli(self, *args):
        with redirect_stderr(io.StringIO()), redirect_stdout(io.StringIO()):
            return rr.main(list(args))

    def test_check_and_verify_against_revisions(self):
        base = self.commit(HEADER + release(1, A))
        head = self.commit(HEADER + release(1, A) + release(2, B))
        self.assertEqual(self.run_cli("check", "--base", base, "--head", head), 0)
        self.assertEqual(self.run_cli("check", "--base", head, "--head", base), 1)  # rollback
        self.assertEqual(self.verify(head, 2, B), 0)
        self.assertEqual(self.verify(base, 2, B), 1)

    def verify(self, rev, version, digest, trusted="refs/heads/main"):
        return self.run_cli("verify", "--rev", rev, "--trusted-ref", trusted,
                            "--version", str(version), "--sha256", digest)

    def test_verify_ignores_an_uncommitted_entry(self):
        rev = self.commit(HEADER + release(1, A))
        (self.repo / rr.REGISTRY).write_text(HEADER + release(1, A) + release(2, B), encoding="utf-8")
        self.assertEqual(self.verify(rev, 2, B), 1)

    def test_verify_refuses_an_unmerged_commit_or_a_short_revision(self):
        merged = self.commit(HEADER + release(1, A))
        self.git("checkout", "-q", "-b", "side")
        unmerged = self.commit(HEADER + release(1, A) + release(2, B))
        self.git("checkout", "-q", "main")
        self.assertEqual(self.verify(unmerged, 2, B), 1)
        self.assertEqual(self.verify(merged[:12], 1, A), 1)
        self.assertEqual(self.verify("main", 1, A), 1)
        self.assertEqual(self.verify(merged, 1, A), 0)
        # A short trusted ref can be shadowed by a local tag of the same name.
        self.git("tag", "trusted", unmerged)
        self.assertEqual(self.verify(unmerged, 2, B, trusted="trusted"), 1)
        self.git("tag", "refs/heads/main", unmerged)
        self.assertEqual(self.verify(unmerged, 2, B), 1)
        for version in ("\uff11", "1_0", "+1", "01"):
            self.assertEqual(self.verify(merged, version, A), 1, version)

    def test_verify_refuses_a_side_commit_even_with_the_same_registry(self):
        self.commit(HEADER + release(1, A))
        self.git("checkout", "-q", "-b", "side")
        (self.repo / "other.txt").write_text("x", encoding="utf-8")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "side")
        side = self.git("rev-parse", "HEAD")
        self.git("checkout", "-q", "main")
        self.assertEqual(self.verify(side, 1, A), 1)

    def test_a_missing_trusted_ref_is_not_found_through_a_tag(self):
        # Third review: with refs/remotes/origin/main absent, Git's short-name lookup
        # found refs/tags/refs/remotes/origin/main.
        self.commit(HEADER)
        self.git("checkout", "-q", "-b", "side")
        unmerged = self.commit(HEADER + release(1, A))
        self.git("checkout", "-q", "main")
        self.git("tag", "refs/remotes/origin/main", unmerged)
        self.assertEqual(self.verify(unmerged, 1, A, trusted="refs/remotes/origin/main"), 1)
        self.assertEqual(self.verify(unmerged, 1, A, trusted="refs/tags/refs/remotes/origin/main"), 0)
        self.assertEqual(self.verify(unmerged, 1, A, trusted=unmerged), 1)  # a SHA is no trusted ref
        for suffix in ("@{0}", "~0", "^0"):
            self.assertEqual(self.verify(unmerged, 1, A, trusted="refs/tags/refs/remotes/origin/main" + suffix), 1)

    def test_check_takes_only_exact_revisions(self):
        base = self.commit(HEADER)
        self.assertEqual(self.run_cli("check", "--base", "main", "--head", "refs/heads/main"), 1)
        self.assertEqual(self.run_cli("check", "--base", "refs/heads/main", "--head", "refs/heads/main"), 0)
        with self.assertRaises(SystemExit):  # no working-tree mode
            self.run_cli("check", "--base", base)
        self.assertEqual(self.run_cli("check", "--base", base, "--head", "HEAD"), 1)

    def test_a_symlinked_registry_is_refused(self):
        # Fourth review: a symlink's blob is its target name, which can hold forged TOML.
        base = self.commit(HEADER)
        forged = HEADER + release(1, C)
        (self.repo / "docs/release" / forged).write_text(HEADER, encoding="utf-8")
        path = self.repo / rr.REGISTRY
        path.unlink()
        path.symlink_to(forged)
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "link")
        self.assertEqual(self.run_cli("check", "--base", base, "--head", "refs/heads/main"), 1)
        self.assertEqual(self.verify(self.git("rev-parse", "HEAD"), 1, C), 1)

    def test_a_tag_object_resolves_to_its_commit(self):
        rev = self.commit(HEADER + release(1, A))
        self.git("tag", "-a", "-m", "t", "annotated", rev)
        tag_object = self.git("rev-parse", "refs/tags/annotated")
        self.assertNotEqual(tag_object, rev)
        self.assertEqual(rr.resolve(tag_object), rev)

    def test_verify_refuses_an_entry_changed_before_the_merge(self):
        self.commit(HEADER)
        self.git("checkout", "-q", "-b", "pr")
        wip = self.commit(HEADER + release(7, A))
        self.commit(HEADER + release(8, B))
        self.git("checkout", "-q", "main")
        self.git("merge", "-q", "--no-ff", "-m", "merge", "pr")
        self.assertEqual(self.verify(wip, 7, A), 1)
        self.assertEqual(self.verify(self.git("rev-parse", "HEAD"), 8, B), 0)

    def test_verify_ignores_git_replace_objects(self):
        rev = self.commit(HEADER + release(1, A))
        old = self.git("rev-parse", f"{rev}:{rr.REGISTRY}")
        fake = subprocess.run(["git", "hash-object", "-w", "--stdin"], cwd=self.repo, check=True,
                              capture_output=True, text=True,
                              input=HEADER + release(1, A) + release(2, B)).stdout.strip()
        self.git("replace", old, fake)
        self.assertEqual(self.verify(rev, 2, B), 1)

    def test_an_unknown_revision_fails_closed(self):
        self.commit(HEADER)
        self.assertEqual(self.run_cli("check", "--base", "0" * 40, "--head", "refs/heads/main"), 1)
        self.assertEqual(self.verify("0" * 40, 1, A), 1)

    def test_a_deleted_registry_fails_at_the_head_revision(self):
        base = self.commit(HEADER)
        self.git("rm", "-q", rr.REGISTRY)
        self.git("commit", "-q", "-m", "drop")
        self.assertEqual(self.run_cli("check", "--base", base, "--head", "refs/heads/main"), 1)

    def test_a_symlinked_directory_hides_no_registry(self):
        # Fifth review: docs/release as a symlink to a directory holding the base bytes.
        base = self.commit(HEADER)
        (self.repo / "alt").mkdir()
        (self.repo / "alt/versions.toml").write_text(HEADER, encoding="utf-8")
        (self.repo / rr.REGISTRY).unlink()
        (self.repo / "docs/release").rmdir()
        (self.repo / "docs/release").symlink_to("../alt")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "link dir")
        self.assertEqual(self.run_cli("check", "--base", base, "--head", "refs/heads/main"), 1)


if __name__ == "__main__":
    unittest.main()
