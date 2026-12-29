"""AUTH-implying callers must select existing backends and inspect/export AUTH.

Exercise the actual main; compiler/linker/ELF checks are explicit host stubs.
Default, project-key and explicit canonical callers must retain their behavior.
"""
import contextlib
import importlib.util
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import types
import unittest
import unittest.mock as mock

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "sdk/examples/window-session/build.py"
BACKENDS = {f'{name}_backend="soft"' for name in ("chacha20", "poly1305", "sha2")}


class WindowSessionBuildFlagsTests(unittest.TestCase):
    def invoke(self, arguments, cargo_exit=0):
        calls, inspected = [], []
        with tempfile.TemporaryDirectory(prefix="window-build-flags-") as directory:
            directory = Path(directory)
            linker = directory / "lib/rustlib/host-test/bin/rust-lld"
            if os.name == "nt":
                linker = linker.with_suffix(".exe")
            linker.parent.mkdir(parents=True)
            linker.touch()
            common = types.ModuleType("common")
            common.environment = lambda: {"CARGO_TARGET_DIR": str(directory / "target")}
            common.sha256 = lambda path: "host-stub-not-an-ELF-hash"
            users = types.ModuleType("build_users")
            users.path_remaps = lambda env: []

            def inspect(path):
                inspected.append(path.name)
                return {"host_stub": True}

            users.inspect_user = inspect

            def run(command, **kwargs):
                calls.append((list(command), dict(kwargs["env"])))
                if command[0] == "rustc":
                    text = ("rustc 1.100.0 (host stub)\nhost: host-test\n"
                            if "-vV" in command else str(directory) + "\n")
                    return subprocess.CompletedProcess(command, 0, stdout=text)
                self.assertEqual(command[0], "cargo")
                return subprocess.CompletedProcess(command, cargo_exit)

            output = io.StringIO()
            with mock.patch.dict(sys.modules, {"common": common, "build_users": users}), \
                    mock.patch.object(sys, "path", list(sys.path)), \
                    mock.patch.object(sys, "argv", [str(SCRIPT), *arguments]):
                spec = importlib.util.spec_from_file_location("actual_window_build", SCRIPT)
                module = importlib.util.module_from_spec(spec)
                spec.loader.exec_module(module)
                with mock.patch.object(module.subprocess, "run", side_effect=run), \
                        contextlib.redirect_stdout(output):
                    status = module.main()
            cargo, env = calls[-1]
            self.assertEqual(cargo[:6], ["cargo", "+1.100.0", "build", "--offline", "--locked", "--release"])
            self.assertEqual(cargo[-3:], ["--bins", "--target", "x86_64-unknown-none"])
            words = env["CARGO_ENCODED_RUSTFLAGS"].split("\x1f")
            cfg = {words[i + 1] for i, word in enumerate(words) if word == "--cfg"}
            events = [json.loads(line) for line in output.getvalue().splitlines()]
            return status, cfg, inspected, events[-1], cargo[cargo.index("--features") + 1]

    def test_implied_auth_gets_existing_portable_backends(self):
        for flag, feature in [("--sign-in", "sign-in"), ("--auth-tpm-test", "auth-tpm-test")]:
            with self.subTest(flag=flag):
                status, cfg, _, _, features = self.invoke([flag])
                self.assertEqual(status, 0)
                self.assertEqual(cfg, BACKENDS)
                self.assertEqual(features, "native," + feature)

    def test_implied_auth_is_inspected_and_exported(self):
        for flag in ["--sign-in", "--auth-tpm-test"]:
            with self.subTest(flag=flag):
                _, _, inspected, result, _ = self.invoke([flag])
                self.assertEqual(inspected, ["window-compositor", "window-init", "window-auth"])
                self.assertTrue(result["extra_env"]["NOS_WINDOW_AUTH_ELF"].endswith("window-auth"))
                self.assertFalse(result["native_runtime_performed"])

    def test_default_profile_unchanged(self):
        status, cfg, inspected, result, features = self.invoke([])
        self.assertEqual((status, cfg, features), (0, set(), "native"))
        self.assertEqual(inspected, ["window-compositor", "window-init"])
        self.assertNotIn("NOS_WINDOW_AUTH_ELF", result["extra_env"])

    def test_project_keys_keep_backends_without_auth_export(self):
        status, cfg, inspected, result, features = self.invoke(["--project-keys"])
        self.assertEqual((status, cfg, features), (0, BACKENDS, "native,project-keys"))
        self.assertEqual(inspected, ["window-compositor", "window-init"])
        self.assertNotIn("NOS_WINDOW_AUTH_ELF", result["extra_env"])

    def test_explicit_canonical_profile_unchanged(self):
        status, cfg, inspected, result, features = self.invoke(
            ["--auth-principal", "--sign-in", "--document-apps"])
        self.assertEqual((status, cfg), (0, BACKENDS))
        self.assertEqual(features, "native,auth-principal,sign-in,document-apps")
        self.assertIn("window-auth", inspected)
        self.assertIn("NOS_WINDOW_AUTH_ELF", result["extra_env"])

    def test_compiler_failure_is_not_inspected_or_reported_as_pass(self):
        status, _, inspected, result, _ = self.invoke(["--sign-in"], cargo_exit=101)
        self.assertEqual(status, 101)
        self.assertEqual(inspected, [])
        self.assertNotIn("passed", result)


if __name__ == "__main__":
    unittest.main()
