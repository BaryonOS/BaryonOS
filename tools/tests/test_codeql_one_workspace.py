"""The CodeQL workspace join keeps every package and never adds a dependency version."""

import subprocess
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import codeql_one_workspace as one  # noqa: E402

LOCK = 'version = 4\n[[package]]\nname = "dep"\nversion = "{}"\nsource = "registry+x"\nchecksum = "{}"\n'


class JoinTests(unittest.TestCase):
    def test_every_package_of_this_repository_is_a_member(self):
        paths = [path for path in one.tracked(ROOT, "*Cargo.toml") if not path.startswith(one.SEPARATE)]
        texts = {path: (ROOT / path).read_text() for path in paths}
        joined = one.join_manifests(texts)
        packages = {path for path in paths if "package" in tomllib.loads(texts[path])}
        self.assertEqual(set(joined), packages | {"Cargo.toml"})
        top = tomllib.loads(joined["Cargo.toml"])
        self.assertEqual({f"{folder}/Cargo.toml" for folder in top["workspace"]["members"]}, packages)
        names = set()
        for path in packages:
            before, after = tomllib.loads(texts[path]), tomllib.loads(joined[path])
            self.assertNotIn("workspace", after, path)
            names.add(after["package"]["name"])
            for table in ("dependencies", "dev-dependencies", "build-dependencies", "features", "target", "lib", "bin"):
                self.assertEqual(before.get(table), after.get(table), f"{path} {table}")
        self.assertEqual(len(names), len(packages))

    def run_main(self, resolved):
        """Run the join on a small repository where Cargo resolves to the given lockfile."""
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            files = {"Cargo.toml": '[workspace]\nmembers = ["a"]\n', "a/Cargo.toml": '[package]\nname = "a"\n',
                     "b/Cargo.toml": '[package]\nname = "b"\n[workspace]\n',
                     "c/Cargo.toml": '[workspace]\nmembers = ["d"]\n', "c/d/Cargo.toml": '[package]\nname = "d"\n',
                     "Cargo.lock": LOCK.format("1.0.0", "aa")}
            for path, text in files.items():
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_text(text)
            subprocess.run(["git", "init", "-q"], cwd=root, check=True)
            subprocess.run(["git", "add", "."], cwd=root, check=True)
            real = subprocess.run

            def run(command, **options):
                if command[0] != "cargo":
                    return real(command, **options)
                if resolved is None:
                    raise subprocess.CalledProcessError(101, command)
                (root / "Cargo.lock").write_text(resolved)

            with mock.patch.object(one.subprocess, "run", run), mock.patch("builtins.print") as printed:
                one.main(root)
            unchanged = all((root / path).is_file() and (root / path).read_text() == text for path, text in files.items())
            if not unchanged:
                self.assertFalse((root / "c/Cargo.toml").exists(), "a nested workspace would hide its members")
            return unchanged, printed.call_args[0][0]

    def test_committed_versions_are_accepted(self):
        unchanged, message = self.run_main(LOCK.format("1.0.0", "aa"))
        self.assertFalse(unchanged)
        self.assertIn("Joined 3 packages", message)

    def test_failure_or_a_new_version_restores_the_separate_workspaces(self):
        for resolved in (None, LOCK.format("1.0.1", "bb"), LOCK.format("1.0.0", "bb")):
            with self.subTest(resolved=resolved):
                unchanged, message = self.run_main(resolved)
                self.assertTrue(unchanged)
                self.assertTrue(message.startswith("::warning::"))


if __name__ == "__main__":
    unittest.main()
