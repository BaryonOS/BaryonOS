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

    def test_deleting_the_registry_is_refused(self):
        with self.assertRaisesRegex(rr.RegistryError, "deleted"):
            rr.check(None, HEADER)

    def test_malformed_rows_are_refused(self):
        for text in (HEADER + release(0, A), HEADER + release(2**32 + 1, A), HEADER + release('"1"', A),
                     HEADER + release(1, A.upper()), HEADER + release(1, A[:63]),
                     HEADER + release(1, A) + "label = 'x'\n", "schema_version = 2\n",
                     HEADER + "extra = 1\n", HEADER + "[[release]\n", HEADER + "[[release]]\nversion = true\n"):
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
        self.git("init", "-q")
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
        self.assertEqual(self.run_cli("verify", "--rev", head, "--version", "2", "--sha256", B), 0)
        self.assertEqual(self.run_cli("verify", "--rev", base, "--version", "2", "--sha256", B), 1)

    def test_verify_ignores_an_uncommitted_entry(self):
        rev = self.commit(HEADER + release(1, A))
        (self.repo / rr.REGISTRY).write_text(HEADER + release(1, A) + release(2, B), encoding="utf-8")
        self.assertEqual(self.run_cli("verify", "--rev", rev, "--version", "2", "--sha256", B), 1)

    def test_an_unknown_revision_fails_closed(self):
        self.commit(HEADER)
        self.assertEqual(self.run_cli("check", "--base", "0" * 40), 1)
        self.assertEqual(self.run_cli("verify", "--rev", "no-such-ref", "--version", "1", "--sha256", A), 1)

    def test_a_deleted_registry_fails_at_the_head_revision(self):
        base = self.commit(HEADER)
        self.git("rm", "-q", rr.REGISTRY)
        self.git("commit", "-q", "-m", "drop")
        self.assertEqual(self.run_cli("check", "--base", base, "--head", "HEAD"), 1)


if __name__ == "__main__":
    unittest.main()
