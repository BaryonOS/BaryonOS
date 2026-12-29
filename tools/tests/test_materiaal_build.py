"""Only the three compatible app builds may share a private Cargo target."""
import importlib.util
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import build_materiaal as builder
import run_fpu


class FilesBuild(unittest.TestCase):
    def setUp(self):
        path = builder.ROOT / "sdk/examples/materiaal/build.py"
        spec = importlib.util.spec_from_file_location("files_builder", path)
        self.files = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(self.files)

    def test_native_workspace_encloses_dependencies_and_preserves_package(self):
        source = self.files.EXAMPLE
        before = (source / "Cargo.toml").read_bytes()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            deps = tomllib.loads(before.decode())["dependencies"].values()
            manifests = {(source / dep["path"] / "Cargo.toml").resolve().relative_to(builder.ROOT)
                         for dep in deps}
            manifests.add(Path("sdk/examples/materiaal/Cargo.toml"))
            self.files.stage(root, manifests)
            member = root / "sdk/examples/materiaal"
            original = tomllib.loads(before.decode())
            workspace = tomllib.loads((root / "Cargo.toml").read_text())
            self.assertEqual(workspace["profile"], original.pop("profile"))
            self.assertEqual(workspace["workspace"]["resolver"], original.pop("workspace")["resolver"])
            self.assertEqual(tomllib.loads((member / "Cargo.toml").read_text()), original)
            self.assertEqual((root / "Cargo.lock").read_bytes(), (source / "Cargo.lock").read_bytes())
            for dep in original["dependencies"].values():
                path = (member / dep["path"]).resolve()
                self.assertTrue(path.is_relative_to(root))
                self.assertEqual((path / "Cargo.toml").read_bytes(),
                                 (source / dep["path"] / "Cargo.toml").read_bytes())
        self.assertEqual((source / "Cargo.toml").read_bytes(), before)

    def test_source_selection_uses_the_locked_native_profile(self):
        manifest = self.files.EXAMPLE / "Cargo.toml"
        metadata = self.files.json.dumps({"packages": [
            {"manifest_path": str(manifest), "source": None},
            {"source": "registry+external"},
        ]})
        for features in ("native", "native,test-save-conflict"):
            with self.subTest(features=features), patch.object(
                    self.files.subprocess, "check_output", return_value=metadata) as command:
                inputs = self.files.sources({}, features)
                args = command.call_args.args[0]
                self.assertEqual(args[args.index("--features") + 1], features)
                self.assertIn("--locked", args)
                self.assertIn("--offline", args)
                self.assertIn(manifest.relative_to(builder.ROOT), inputs)
                self.assertIn(Path("sdk/examples/materiaal/src/lib.rs"), inputs)

    def test_refuse_input_outside_workspace(self):
        with tempfile.TemporaryDirectory() as tmp:
            for name in (Path("../Cargo.toml"), builder.ROOT / "Cargo.toml"):
                with self.assertRaises(ValueError):
                    self.files.stage(Path(tmp) / "workspace", {name})

    def test_refuse_source_links(self):
        with tempfile.TemporaryDirectory(dir=builder.ROOT) as tmp:
            root = Path(tmp)
            (root / "link").symlink_to(self.files.EXAMPLE / "Cargo.toml")
            with self.assertRaises(ValueError):
                self.files.stage(root / "out", {(root / "link").relative_to(builder.ROOT)})

    def test_stable_path_tracks_inputs_and_never_takes_over_an_existing_directory(self):
        paths = []

        def build(root, env, features):
            sources.assert_called_with(env, features)
            self.assertTrue(root.is_dir())
            paths.append(root)
            return 0

        with tempfile.TemporaryDirectory(dir=builder.ROOT) as tmp, \
                patch.dict(self.files.os.environ, NOS_BUILD_DIR=tmp), \
                patch.object(self.files, "build", side_effect=build), \
                patch.object(self.files, "sources") as sources:
            sources.return_value = {Path("sdk/examples/materiaal/Cargo.toml")}
            self.files.main()
            self.assertFalse(paths[-1].exists())
            self.files.main()
            self.assertEqual(paths[0], paths[1])
            owner = paths[0].parent
            self.assertEqual(owner.parent, Path(tmp))
            owner.mkdir()
            with self.assertRaises(FileExistsError):
                self.files.main()
            sources.return_value.add(Path("sdk/examples/materiaal/linker.ld"))
            self.files.main()
            self.assertNotEqual(paths[0], paths[-1])
            self.assertTrue(owner.is_dir())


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
