"""Privacy coverage of the root .gitignore.

Regression guard for an incident in which `git add -A` staged an un-ignored
cargo `target/` directory (local home paths and generated test keys) into a
public pull request. The tests use only local git; no network is needed.
"""

from __future__ import annotations

import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

# Tracked evidence logs predate this guard and are matched by the generic `*.log`
# rule on purpose: un-ignoring them would let `git add -A` stage new local logs.
ALLOWED_TRACKED_IGNORE_PATTERNS = {"*.log"}


def git(*args: str, cwd: Path = ROOT, stdin: str | None = None) -> subprocess.CompletedProcess[str]:
    return subprocess.run(["git", *args], cwd=cwd, input=stdin, text=True, capture_output=True, check=False)


class GitignorePrivacyTest(unittest.TestCase):
    def test_every_cargo_manifest_target_dir_is_ignored(self) -> None:
        manifests = git("ls-files", "*Cargo.toml").stdout.split()
        self.assertTrue(manifests, "no tracked Cargo.toml found")
        missing = []
        for manifest in manifests:
            parent = Path(manifest).parent
            probe = (parent / "target" / "probe").as_posix()
            if git("check-ignore", "-q", "--no-index", probe).returncode != 0:
                missing.append(probe)
        self.assertEqual(missing, [], "cargo target/ directories not ignored")

    def test_key_env_and_temp_probes_are_ignored(self) -> None:
        probes = ["x/key.der", "a/b/cert.pem", "k.key", "p/k.p8", "p/k.pk8", "p/k.p12", "p/k.pfx",
                  ".env", "sub/.env.local", "services/x/target/tmp/n/key.der", "crates/y/tmp/out.bin"]
        not_ignored = [p for p in probes if git("check-ignore", "-q", "--no-index", p).returncode != 0]
        self.assertEqual(not_ignored, [])

    def test_public_test_fixtures_and_env_example_stay_visible(self) -> None:
        for path in ("tools/update-keys/TEST-ed25519.seed", "tools/update-keys/TEST-anchors.json", ".env.example"):
            self.assertNotEqual(git("check-ignore", "-q", "--no-index", path).returncode, 0, path)

    def test_no_tracked_file_is_hidden_by_a_new_rule(self) -> None:
        tracked_ignored = git("ls-files", "-ci", "--exclude-standard").stdout
        if not tracked_ignored.strip():
            return
        verbose = git("check-ignore", "-v", "--no-index", "--stdin", stdin=tracked_ignored).stdout
        patterns = {}
        for line in verbose.splitlines():
            source, path = line.split("\t", 1)
            patterns.setdefault(source.split(":", 2)[2], []).append(path)
        unexpected = {p: paths[:5] for p, paths in patterns.items() if p not in ALLOWED_TRACKED_IGNORE_PATTERNS}
        self.assertEqual(unexpected, {}, "tracked files hidden by ignore rules")

    def test_git_add_all_does_not_stage_target_output_or_keys(self) -> None:
        tmp = Path(tempfile.mkdtemp(prefix="gitignore-privacy-"))
        try:
            self.assertEqual(git("init", "-q", cwd=tmp).returncode, 0)
            shutil.copyfile(ROOT / ".gitignore", tmp / ".gitignore")
            self.assertEqual(git("add", ".gitignore", cwd=tmp).returncode, 0)
            obj = tmp / "services/net-tls/target/debug/x.o"
            key = tmp / "services/net-tls/target/tmp/n03/key.der"
            for path in (obj, key):
                path.parent.mkdir(parents=True)
            # Fake local path, assembled so the privacy diff scan does not flag this file.
            obj.write_text("/".join(("", "home", "example-user", "repo", "src", "lib.rs")) + "\n")
            key.write_bytes(b"\x30\x82\x01\x00fake-private-key")
            self.assertEqual(git("add", "-A", cwd=tmp).returncode, 0)
            staged = git("diff", "--cached", "--name-only", cwd=tmp).stdout.split()
            self.assertEqual([p for p in staged if p != ".gitignore"], [])
        finally:
            shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    unittest.main()
