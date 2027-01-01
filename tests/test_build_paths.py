"""QEMU runners must reject unsupported output roots before any mutation."""
from contextlib import ExitStack
from pathlib import Path
import re
import struct
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import build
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


class KernelRange(unittest.TestCase):
    """Loader, linker script and build check hold one range (#1717)."""

    def test_the_three_places_agree(self):
        for name in ("stable", "legacy"):
            text = (build.ROOT / f"crates/boot-protocol/src/{name}.rs").read_text()
            start, length = (int(re.search(rf"pub const KERNEL_{part}: u64 = (\w+);", text)[1], 0) for part in ("START", "LEN"))
            self.assertEqual((start, start + length), (build.KERNEL_START, build.KERNEL_END), name)
        script = (build.ROOT / "kernel/linker.ld").read_text()
        self.assertEqual(int(re.search(r"^  \. = (\w+);", script, re.M)[1], 0), build.KERNEL_START)
        self.assertEqual(int(re.search(r"__kernel_end <= (\w+),", script)[1], 0), build.KERNEL_END)

    def test_a_kernel_may_fill_the_range_and_not_a_byte_more(self):
        length = build.KERNEL_END - build.KERNEL_START
        # Within the range the inspection goes on, to the section table that this file does not have.
        for size, reason in ((length, "section table"), (length + 1, "invalid load segment")):
            header = b"\x7fELF\x02\x01\x01".ljust(16, b"\0") + struct.pack(
                "<HHIQQQIHHHHHH", 2, 62, 1, build.KERNEL_START, 64, 0, 0, 64, 56, 1, 0, 0, 0)
            segment = struct.pack("<IIQQQQQQ", 1, 5, 4096, build.KERNEL_START, build.KERNEL_START, 16, size, 4096)
            with tempfile.TemporaryDirectory() as directory:
                kernel = Path(directory) / "kernel"
                kernel.write_bytes((header + segment).ljust(4096 + 16, b"\0"))
                with self.assertRaisesRegex(ValueError, reason):
                    build.inspect_elf(kernel)

    def test_a_product_stops_below_one_mebibyte(self):
        def room(left, feature):
            with patch("builtins.print") as shown:
                left = build.kernel_room(feature, [{"page_end": build.KERNEL_END - left}, {"page_end": build.KERNEL_START}])
            shown.assert_called_once()
            return left

        self.assertEqual(room(1 << 20, build.WINDOW_PRODUCT_FEATURE), 1 << 20)
        self.assertEqual(room(0, "native-m3"), 0)
        for feature in (*build.PRODUCT_DISPLAY_FEATURES, *build.WINDOW_TRY_FEATURES):
            with self.assertRaisesRegex(ValueError, "less than 1 MiB"):
                room((1 << 20) - 4096, feature)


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
