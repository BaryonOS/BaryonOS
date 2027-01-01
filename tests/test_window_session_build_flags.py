"""AUTH callers select existing backends; admitted PPR profiles include Settings.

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
import tomllib
import types
import unittest
import unittest.mock as mock

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "sdk/examples/window-session/build.py"
BACKENDS = {f'{name}_backend="soft"' for name in ("chacha20", "poly1305", "sha2")}


class KernelPreferencesProfilesTests(unittest.TestCase):
    def check_profiles(self, profiles):
        features = tomllib.loads((ROOT / "kernel/Cargo.toml").read_text())["features"]
        signed = []
        for profile in profiles:
            found, pending = set(), [profile]
            while pending:
                feature = pending.pop()
                if feature in found:
                    continue
                found.add(feature)
                pending.extend(name for name in features.get(feature, []) if name in features)
            if "native-sign-in" in found:
                self.assertIn("native-window-session-settings", found,
                              f"{profile} needs native-window-session-settings for preferences")
                signed.append(profile)
        return signed

    def test_every_admitted_sign_in_profile_supplies_settings(self):
        with mock.patch.object(sys, "path", [str(ROOT / "tools"), *sys.path]):
            import build
        signed = self.check_profiles(build.KERNEL_FEATURES)
        self.assertIn("native-window-session-product", signed)
        self.assertIn("test-window-session-sign-in", signed)

    def test_exposing_the_internal_flag_without_settings_is_rejected(self):
        with self.assertRaisesRegex(AssertionError, "needs native-window-session-settings"):
            self.check_profiles(["native-sign-in"])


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
                    text = ("rustc 1.101.0 (host stub)\nhost: host-test\n"
                            if "-vV" in command else str(directory) + "\n")
                    return subprocess.CompletedProcess(command, 0, stdout=text)
                self.assertEqual(command[0], "cargo")
                return subprocess.CompletedProcess(command, cargo_exit)

            native = types.ModuleType("build_materiaal")

            def run_native(example, command, environment, **details):
                self.assertEqual(example, SCRIPT.parent)
                print(json.dumps({"command": command, **details}))
                return run(command, env=environment)

            native.run_native = run_native
            output = io.StringIO()
            with mock.patch.dict(sys.modules, {"common": common, "build_users": users,
                                               "build_materiaal": native}), \
                    mock.patch.object(sys, "path", list(sys.path)), \
                    mock.patch.object(sys, "argv", [str(SCRIPT), *arguments]):
                spec = importlib.util.spec_from_file_location("actual_window_build", SCRIPT)
                module = importlib.util.module_from_spec(spec)
                spec.loader.exec_module(module)
                with mock.patch.object(module.subprocess, "run", side_effect=run), \
                        contextlib.redirect_stdout(output):
                    status = module.main()
            cargo, env = calls[-1]
            self.assertEqual(cargo[:6], ["cargo", "+1.101.0", "build", "--offline", "--locked", "--release"])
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
                self.assertEqual(features, "native,dutch-from-file," + feature)

    def test_implied_auth_is_inspected_and_exported(self):
        for flag in ["--sign-in", "--auth-tpm-test"]:
            with self.subTest(flag=flag):
                _, _, inspected, result, _ = self.invoke([flag])
                assist = ["window-assist"] if flag == "--sign-in" else []
                self.assertEqual(inspected, ["window-compositor", "window-init", "window-auth"] + assist)
                self.assertTrue(result["extra_env"]["NOS_WINDOW_AUTH_ELF"].endswith("window-auth"))
                self.assertFalse(result["native_runtime_performed"])

    def test_default_profile_loads_dutch_without_auth(self):
        status, cfg, inspected, result, features = self.invoke([])
        self.assertEqual((status, cfg, features), (0, set(), "native,dutch-from-file"))
        self.assertEqual(inspected, ["window-compositor", "window-init"])
        self.assertNotIn("NOS_WINDOW_AUTH_ELF", result["extra_env"])

    def test_project_keys_keep_backends_without_auth_export(self):
        status, cfg, inspected, result, features = self.invoke(["--project-keys"])
        self.assertEqual((status, cfg, features), (0, BACKENDS, "native,dutch-from-file,project-keys"))
        self.assertEqual(inspected, ["window-compositor", "window-init"])
        self.assertNotIn("NOS_WINDOW_AUTH_ELF", result["extra_env"])

    def test_explicit_canonical_profile_loads_dutch_with_auth(self):
        status, cfg, inspected, result, features = self.invoke(
            ["--auth-principal", "--sign-in", "--document-apps"])
        self.assertEqual((status, cfg), (0, BACKENDS))
        self.assertEqual(features, "native,dutch-from-file,auth-principal,sign-in,document-apps")
        self.assertIn("window-auth", inspected)
        self.assertIn("NOS_WINDOW_AUTH_ELF", result["extra_env"])

    def test_compiler_failure_is_not_inspected_or_reported_as_pass(self):
        status, _, inspected, result, _ = self.invoke(["--sign-in"], cargo_exit=101)
        self.assertEqual(status, 101)
        self.assertEqual(inspected, [])
        self.assertNotIn("passed", result)


if __name__ == "__main__":
    unittest.main()
