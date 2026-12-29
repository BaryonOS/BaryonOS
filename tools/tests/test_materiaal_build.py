"""Only the three compatible app builds may share a private Cargo target."""
import importlib.util
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import build_materiaal as builder
import run_fpu


class DocumentAppBuild(unittest.TestCase):
    def test_only_the_final_binary_receives_its_linker_script(self):
        for app in ("image-viewer", "table-editor", "diagnostics-help"):
            path = builder.ROOT / "sdk/examples" / app / "build.py"
            spec = importlib.util.spec_from_file_location("app_builder", path)
            module = importlib.util.module_from_spec(spec)
            spec.loader.exec_module(module)
            with (self.subTest(app=app), patch.object(sys, "argv", [str(path)]),
                  patch.object(module, "toolchain_environment", return_value={}),
                  patch.object(module.subprocess, "run", return_value=Mock(returncode=7)) as run,
                  patch("builtins.print")):
                self.assertEqual(module.main(), 7)
                command = run.call_args.args[0]
                self.assertEqual(command[2], "rustc")
                self.assertEqual(command[-3:], ["--", "-C", f"link-arg=-T{path.parent / 'linker.ld'}"])
                self.assertNotIn("link-arg=-T", run.call_args.kwargs["env"]["CARGO_ENCODED_RUSTFLAGS"])

    def test_target_is_private_and_tracks_linker_changes(self):
        apps = ("image-viewer", "table-editor", "diagnostics-help")
        targets = {}

        def build(command, label, *, extra_env):
            package = Path(command[2]).parent.name
            target = targets[package] = Path(extra_env["CARGO_TARGET_DIR"])
            release = target / "x86_64-unknown-none/release"
            release.mkdir(parents=True, exist_ok=True)
            names = {"installer-service": ["installer-service"], "keyring": ["keyring-service"], "volume-docs": ["volume-service"],
                     "input-service": ["input-source", "input-policy"],
                     "window-session": ["window-init", "window-compositor"]}
            for name in names.get(package, [package + "-app"]):
                (release / name).write_bytes(name.encode())

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            for app in (*apps, "volume-docs", "keyring", "materiaal", "input-service", "calculator", "window-session"):
                script = root / "sdk/examples" / app / "linker.ld"
                script.parent.mkdir(parents=True)
                script.write_bytes(app.encode())
            with (patch.multiple(builder, ROOT=root, BUILD=root / "build", TARGET=root / "target"),
                  patch.object(run_fpu, "ROOT", root), patch.object(builder, "inspect_user", return_value={}),
                  patch.object(builder, "run_logged", side_effect=build) as run):
                builder.build_users(window_session=True, image_viewer=True, installer=True)
                shared = targets[apps[0]]
                self.assertEqual({app for app, target in targets.items() if target == shared}, set(apps))
                for app in apps:
                    elf = root / "build/users/materiaal" / (app + "-app.elf")
                    self.assertEqual(elf.read_bytes(), (app + "-app").encode())
                original = targets.copy()
                self.assertNotEqual(original["volume-docs"], original["installer-service"])
                (root / "sdk/examples/volume-docs/linker.ld").write_bytes(b"changed")
                builder.build_users(window_session=True, image_viewer=True, installer=True)
                self.assertEqual({app for app in targets if targets[app] != original[app]},
                                 {"volume-docs", "installer-service"})
                (root / "sdk/examples/table-editor/linker.ld").write_bytes(b"changed")
                builder.build_users(window_session=True, image_viewer=True, installer=True)
                self.assertNotEqual(targets[apps[0]], shared)
                changed = targets[apps[0]]
                changed.rename(changed.with_suffix(".old"))
                changed.symlink_to(shared, target_is_directory=True)
                run.reset_mock()
                with self.assertRaisesRegex(ValueError, "Symlink"):
                    builder.build_users(window_session=True, image_viewer=True, installer=True)
                run.assert_not_called()
