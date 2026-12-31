"""QEMU runners must reject unsupported output roots before any mutation."""
from contextlib import ExitStack
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import run
import run_m6
import run_m6b
import run_m6c


class PrivateBuildRoots(unittest.TestCase):
    def reject_without_side_effects(self, root, build):
        for module, function in ((run, run.run_guest), (run_m6, run_m6.run_m6),
                                 (run_m6b, run_m6b.run_m6b), (run_m6c, run_m6c.run_m6c)):
            with self.subTest(runner=module.__name__), ExitStack() as stack:
                stack.enter_context(patch.object(module, "ROOT", root))
                stack.enter_context(patch.object(module, "BUILD", build))
                env = stack.enter_context(patch.object(module, "environment"))
                firmware = stack.enter_context(patch.object(module, "firmware"))
                with self.assertRaisesRegex(ValueError, "inside the checkout"):
                    function()
                env.assert_not_called()
                firmware.assert_not_called()
                self.assertFalse((build / "run").exists())

    def test_external_build_fails_before_creation_or_tool_invocation(self):
        with tempfile.TemporaryDirectory() as directory:
            parent = Path(directory)
            root = parent / "repo"
            root.mkdir()
            self.reject_without_side_effects(root, parent / "outside")
            self.assertFalse((parent / "outside").exists())

    def test_similarly_named_sibling_is_not_inside_the_checkout(self):
        with tempfile.TemporaryDirectory() as directory:
            parent = Path(directory)
            root = parent / "repo"
            root.mkdir()
            self.reject_without_side_effects(root, parent / "repo-other")

    def test_symlink_cannot_disguise_an_external_build_root(self):
        with tempfile.TemporaryDirectory() as directory:
            parent = Path(directory)
            root, external = parent / "repo", parent / "outside"
            root.mkdir()
            external.mkdir()
            link = root / "build-link"
            try:
                link.symlink_to(external, target_is_directory=True)
            except OSError as error:
                self.skipTest(f"Directory symlinks unavailable: {error}")
            self.reject_without_side_effects(root, link)


class ToolchainPaths(unittest.TestCase):
    def test_native_rust_src_uses_the_pinned_compiler_commit_when_installed(self):
        """B04: local rust-src paths must match the compiler's virtual source root."""
        import build_users

        with tempfile.TemporaryDirectory() as folder, patch("build_users.subprocess.check_output") as query:
            home = Path(folder).absolute()
            rustup = home / ".rustup"
            sysroot = rustup / "toolchains" / "rust with spaces"
            sysroot.mkdir(parents=True)
            source = sysroot / "lib/rustlib/src/rust"
            commit = "0123456789abcdef" * 2 + "1234abcd"
            env = {"HOME": str(home)}
            defaults = build_users.path_remaps(env)
            query.assert_not_called()

            env["PATH"] = str(home / "bin")
            query.return_value = f"{sysroot}\n"
            self.assertEqual(build_users.path_remaps(env), defaults)
            query.reset_mock()
            source.mkdir(parents=True)
            query.side_effect = [f"{sysroot}\n", f"rustc 1.101.0\ncommit-hash: {commit}\n"]
            flags = build_users.path_remaps(env)
            self.assertEqual([call.args[0] for call in query.call_args_list],
                             [["rustc", "+1.101.0", "--print", "sysroot"], ["rustc", "+1.101.0", "-vV"]])
            for call in query.call_args_list:
                self.assertIs(call.kwargs["text"], True)
            self.assertEqual(flags, [*defaults[:-1], f"--remap-path-prefix={source}=/rustc/{commit}", defaults[-1]])
            query.side_effect = [f"{sysroot}\n", "commit-hash: unknown\n"]
            with self.assertRaises(ValueError):
                build_users.path_remaps(env)

    def test_only_cargo_uses_the_compiler_override(self):
        import build_users

        with tempfile.TemporaryDirectory() as folder, patch("build_users.subprocess.check_output") as query:
            env = {"HOME": folder, "PATH": folder, "RUSTC": str(Path(folder) / "alternate rustc")}
            query.return_value = folder
            build_users.path_remaps(env)
            self.assertEqual(query.call_args.args[0], [env["RUSTC"], "--print", "sysroot"])
            build_users.path_remaps(env, cargo=False)
            self.assertEqual(query.call_args.args[0], ["rustc", "+1.101.0", "--print", "sysroot"])

    def test_native_remaps_include_default_and_configured_toolchain_roots(self):
        import build_users

        with tempfile.TemporaryDirectory() as folder:
            home = Path(folder).absolute()
            custom = home / "tool chains"
            for extra, root in (({}, home / ".rustup"), ({"RUSTUP_HOME": str(custom)}, custom)):
                with self.subTest(root=root):
                    flags = build_users.path_remaps({"HOME": str(home), **extra})
                    self.assertIn(f"--remap-path-prefix={root}=/rustup-home", flags)
                    self.assertIn(f"--remap-path-prefix={build_users.ROOT}=/baryon-os", flags)
                    self.assertEqual(flags[-1], f"--remap-path-prefix={home / '.cargo'}=/cargo-home")


if __name__ == "__main__":
    unittest.main()
