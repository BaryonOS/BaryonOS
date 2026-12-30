"""Only the three compatible app builds may share a private Cargo target."""
import importlib.util
import os
import sys
import tempfile
import threading
import tomllib
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import build_materiaal as builder
import run_fpu


def checkout_fixture():
    # Parallel reproducibility tests check Git status throughout each build.
    parent = run_fpu.private_path(builder.ROOT / "build")
    parent.mkdir(exist_ok=True)
    return tempfile.TemporaryDirectory(dir=parent)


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
            builder.stage(root, source, manifests)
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
            {"manifest_path": str(manifest), "source": None, "targets": []},
            {"source": "registry+external"},
        ]})
        for features in ("native", "native,test-save-conflict"):
            with self.subTest(features=features), patch.object(
                    self.files.subprocess, "check_output", return_value=metadata) as command:
                inputs = builder.sources(self.files.EXAMPLE, {}, features)
                args = command.call_args.args[0]
                self.assertEqual(args[args.index("--features") + 1], features)
                self.assertIn("--locked", args)
                self.assertIn("--offline", args)
                self.assertIn(manifest.relative_to(builder.ROOT), inputs)
                self.assertIn(Path("sdk/examples/materiaal/src/lib.rs"), inputs)

    def test_nested_assets_and_explicit_native_sources_are_staged(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            package = root / "crates/example"
            package.mkdir(parents=True)
            assets = root / "ui/graphics/assets"
            paths = [assets / "icons/close.bin", package / "build.rs", package / "custom/lib.rs"]
            for path in paths:
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(b"fixture")
            targets = [{"src_path": str(path), "kind": [kind]}
                       for path, kind in zip(paths[1:], ("custom-build", "lib"))]
            metadata = self.files.json.dumps({"packages": [{
                "source": None, "manifest_path": str(package / "Cargo.toml"), "targets": targets,
            }]})
            with patch.object(builder, "ROOT", root), patch.object(
                    self.files.subprocess, "check_output", return_value=metadata):
                selected = builder.sources(root / "sdk/examples/materiaal", {}, "native")
            self.assertLessEqual({path.relative_to(root) for path in paths}, selected)

    def test_refuse_input_outside_workspace(self):
        with tempfile.TemporaryDirectory() as tmp:
            for name in (Path("../Cargo.toml"), builder.ROOT / "Cargo.toml"):
                with self.assertRaises(ValueError):
                    builder.stage(Path(tmp) / "workspace", self.files.EXAMPLE, {name})

    def test_refuse_source_links(self):
        with checkout_fixture() as tmp:
            root = Path(tmp)
            (root / "link").symlink_to(self.files.EXAMPLE / "Cargo.toml")
            with self.assertRaises(ValueError):
                builder.stage(root / "out", self.files.EXAMPLE, {(root / "link").relative_to(builder.ROOT)})

    def test_stable_path_tracks_inputs_and_never_takes_over_an_existing_directory(self):
        paths = []

        def build(root, env, features):
            sources.assert_called_with(self.files.EXAMPLE, env, features)
            self.assertTrue(root.is_dir())
            paths.append(root)
            return 0

        with checkout_fixture() as tmp, \
                patch.dict(os.environ, NOS_BUILD_DIR=tmp), \
                patch.object(self.files, "build", side_effect=build), \
                patch.object(builder, "sources") as sources:
            sources.return_value = {Path("sdk/examples/materiaal/Cargo.toml")}
            self.files.main()
            self.assertFalse(paths[-1].exists())
            self.files.main()
            self.assertEqual(paths[0], paths[1])
            owner = paths[0].parent
            self.assertEqual(owner.parent, Path(tmp))
            owner.mkdir()
            marker = owner / "existing"
            marker.write_bytes(b"other build")
            self.assertEqual(self.files.main(), 0)
            self.assertNotEqual(paths[-1], paths[0])
            self.assertFalse(paths[-1].exists())
            self.assertEqual(marker.read_bytes(), b"other build")
            sources.return_value.add(Path("sdk/examples/materiaal/linker.ld"))
            self.files.main()
            self.assertNotEqual(paths[0], paths[-1])
            self.assertEqual(paths[-1].parent.parent, Path(tmp))
            self.assertTrue(owner.is_dir())


def local_metadata(path):
    import json
    return json.dumps({"packages": [{
        "manifest_path": str(path.with_name("Cargo.toml")), "source": None, "targets": [], "dependencies": [],
    }]})


class AccountBuild(unittest.TestCase):
    def test_log_matches_actual_sdk_command_and_scoped_flags(self):
        import json
        from contextlib import nullcontext
        command = ["cargo", "build", "--manifest-path", "sdk/Cargo.toml",
                   "-p", "nieuw-os-keyring-example", "--features", "native"]
        env = {"CARGO_TARGET_DIR": "target", "CARGO_ENCODED_RUSTFLAGS": "pinned"}
        with (patch.object(builder, "native_workspace", return_value=nullcontext(Path("private"))),
              patch.object(builder.subprocess, "run") as run, patch("builtins.print") as log):
            builder.run_native(Path("keyring"), command, env)
        actual = run.call_args.args[0]
        self.assertEqual(json.loads(log.call_args.args[0])["command"], actual)
        self.assertEqual(actual[3], str(Path("private/Cargo.toml")))
        self.assertEqual(actual[4:], command[4:])
        self.assertEqual(run.call_args.kwargs["env"]["CARGO_ENCODED_RUSTFLAGS"],
                         "pinned\x1f--remap-path-prefix=private=/baryon-os")
        self.assertEqual(env["CARGO_ENCODED_RUSTFLAGS"], "pinned")

    def test_sdk_path_dependencies_do_not_pull_in_other_workspace_members(self):
        def package(name, *deps):
            path = builder.ROOT / name
            return {"manifest_path": str(path / "Cargo.toml"),
                    "dependencies": [{"path": str(builder.ROOT / d), "kind": None} for d in deps] + [{"name": "registry"}]}

        app = package("sdk/examples/keyring", "services/keyring")
        service = package("services/keyring", "services/keyring/vendor/hkdf-0.13.0")
        vendor = package("services/keyring/vendor/hkdf-0.13.0")
        other = package("kernel")
        service["dependencies"].append({"path": str(builder.ROOT / "kernel"), "kind": "dev"})
        workspace = builder.json.dumps({"packages": [service, vendor, other]})
        with patch.object(builder.subprocess, "check_output", return_value=workspace) as query:
            self.assertEqual(list(builder.sdk_packages([app], {})), [app, service, vendor])
            query.assert_called_once()
            for flag in ("--offline", "--locked", "--no-deps"):
                self.assertIn(flag, query.call_args.args[0])

    def test_native_resolver_profile_and_workspace_members(self):
        for app in ("network-service", "input-service", "keyring", "volume-docs"):
            example = builder.ROOT / "sdk/examples" / app
            sdk = app in ("keyring", "volume-docs")
            source = builder.ROOT / "sdk" if sdk else example
            original = tomllib.loads((source / "Cargo.toml").read_text())
            members = ["sdk/" + name for name in original["workspace"]["members"]] if sdk else [
                "sdk/examples/" + app]
            with (self.subTest(app=app), checkout_fixture() as tmp,
                  patch.dict(os.environ, NOS_BUILD_DIR=tmp),
                  patch.object(builder.subprocess, "check_output",
                               return_value=local_metadata(example / "Cargo.toml")) as metadata,
                  builder.native_workspace(example, {}, "native") as root):
                staged = tomllib.loads((root / "Cargo.toml").read_text())
                self.assertEqual(staged["workspace"]["members"], members)
                self.assertEqual(staged["workspace"]["resolver"], "3" if app == "network-service" else "2")
                self.assertEqual(staged["profile"], original["profile"])
                self.assertEqual((root / "Cargo.lock").read_bytes(), (source / "Cargo.lock").read_bytes())
                if sdk:
                    self.assertIn("--no-deps", metadata.call_args.args[0])
                    self.assertIn(f"nieuw-os-{app}-example/native", metadata.call_args.args[0])
                    self.assertEqual((root / example.relative_to(builder.ROOT) / "Cargo.toml").read_bytes(),
                                     (example / "Cargo.toml").read_bytes())


class DocumentAppBuild(unittest.TestCase):
    def test_workspace_preserves_profiles_shared_sources_and_test_picture(self):
        for app, features in (("image-viewer", "native,test-picture"),
                              ("table-editor", "native,sample"),
                              ("diagnostics-help", "native")):
            example = builder.ROOT / "sdk/examples" / app
            manifest = example / "Cargo.toml"
            native = tomllib.loads(manifest.read_text())
            with (self.subTest(app=app), checkout_fixture() as tmp,
                  patch.dict(os.environ, NOS_BUILD_DIR=tmp),
                  patch.object(builder.subprocess, "check_output", return_value=local_metadata(manifest)),
                  builder.native_workspace(example, {}, features) as root):
                workspace = tomllib.loads((root / "Cargo.toml").read_text())
                self.assertEqual(workspace["profile"], native.pop("profile"))
                self.assertEqual(workspace["workspace"]["resolver"], native.pop("workspace")["resolver"])
                member = root / example.relative_to(builder.ROOT)
                self.assertEqual(tomllib.loads((member / "Cargo.toml").read_text()), native)
                self.assertEqual((root / "Cargo.lock").read_bytes(), (example / "Cargo.lock").read_bytes())
                bootstrap = Path("sdk/examples/calculator/src/bootstrap.rs")
                self.assertEqual((root / bootstrap).read_bytes(), (builder.ROOT / bootstrap).read_bytes())
                fixture = root / "services/image-codec/fixtures/alpha.png"
                self.assertEqual(fixture.exists(), app == "image-viewer")


    def test_serial_profiles_share_only_the_private_target_workspace_path(self):
        with checkout_fixture() as tmp:
            root = Path(tmp)
            example = builder.ROOT / "sdk/examples/calculator"
            inputs = {Path("sdk/examples/calculator/Cargo.toml")}
            env = {"NOS_TARGET_DIR": str(root / "target")}
            with patch.object(builder, "sources", return_value=inputs):
                with patch.dict(os.environ, NOS_BUILD_DIR=str(root / "readonly")):
                    with builder.native_workspace(example, env, "native") as first:
                        with builder.native_workspace(example, env, "native") as concurrent:
                            self.assertNotEqual(first, concurrent)
                        self.assertTrue((first / "Cargo.toml").is_file())
                self.assertFalse(first.exists())
                with patch.dict(os.environ, NOS_BUILD_DIR=str(root / "documents")):
                    with builder.native_workspace(example, env, "native") as second:
                        self.assertEqual(second, first)
                    with builder.native_workspace(example, {}, "native") as default:
                        self.assertTrue(default.is_relative_to(root / "documents"))
                    env["NOS_TARGET_DIR"] = str(root / "installer")
                    with builder.native_workspace(example, env, "native") as isolated:
                        self.assertNotEqual(isolated, first)
                    (root / "link").symlink_to(root / "target", target_is_directory=True)
                    env["NOS_TARGET_DIR"] = str(root / "link")
                    with self.assertRaises(ValueError), builder.native_workspace(example, env, "native"):
                        self.fail("accepted a symlinked target")

    def test_isolated_workspace_tracks_inputs_without_unrelated_kernel_edits(self):
        with checkout_fixture() as tmp:
            root = Path(tmp)
            relative = Path("sdk/examples/calculator")
            example = root / relative
            example.mkdir(parents=True)
            shared = Path("sdk/examples/window-session/src/probe.rs")
            inputs = {relative / "Cargo.toml", relative / "linker.ld", shared}
            for file in inputs | {relative / "Cargo.lock", Path(".cargo/config.toml"), Path("rust-toolchain.toml")}:
                (root / file).parent.mkdir(parents=True, exist_ok=True)
                (root / file).write_bytes((builder.ROOT / file).read_bytes())

            def workspace():
                with builder.native_workspace(example, {}, "native") as staged:
                    return staged

            with (patch.object(builder, "ROOT", root), patch.object(builder, "sources", return_value=inputs),
                  patch.dict(os.environ, NOS_BUILD_DIR=str(root / "build"))):
                before = workspace()
                (root / "kernel").mkdir()
                (root / "kernel/unrelated.rs").write_text("// unrelated")
                self.assertEqual(workspace(), before)
                for file in (shared, relative / "linker.ld", relative / "Cargo.lock", Path(".cargo/config.toml"),
                             Path("rust-toolchain.toml")):
                    path = root / file
                    stamp = path.stat().st_mtime_ns
                    original = path.read_bytes()
                    path.write_bytes(bytes([original[0] ^ 1]) + original[1:])
                    os.utime(path, ns=(stamp, stamp))
                    self.assertNotEqual(workspace(), before, file)
                    path.write_bytes(original)
                    self.assertEqual(workspace(), before, file)

    def test_document_workspace_changes_with_content_even_at_equal_timestamp(self):
        with checkout_fixture() as tmp:
            root = Path(tmp)
            data = root / "ui/graphics/assets/pixels.bin"
            data.parent.mkdir(parents=True)
            data.write_bytes(b"first")
            stamp = data.stat().st_mtime_ns
            paths = []
            for name in ("image-viewer", "table-editor"):
                sample = builder.ROOT / "sdk/examples" / name
                example = root / "sdk/examples" / name
                example.mkdir(parents=True, exist_ok=True)
                for file in ("Cargo.toml", "Cargo.lock"):
                    (example / file).write_bytes((sample / file).read_bytes())
            with patch.object(builder, "ROOT", root), patch.dict(os.environ, NOS_BUILD_DIR=str(root / "build")):
                for name in ("image-viewer", "table-editor", "image-viewer"):
                    if len(paths) == 2:
                        data.write_bytes(b"other")
                        os.utime(data, ns=(stamp, stamp))
                    example = root / "sdk/examples" / name
                    inputs = {(example / "Cargo.toml").relative_to(root), data.relative_to(root)}
                    with patch.object(builder, "sources", return_value=inputs), \
                            builder.native_workspace(example, {}, "native") as staged:
                        paths.append(staged)
            self.assertEqual(paths[0], paths[1])
            self.assertNotEqual(paths[0], paths[2])

    def test_only_the_final_binary_receives_its_linker_script(self):
        for app in ("image-viewer", "table-editor", "diagnostics-help"):
            path = builder.ROOT / "sdk/examples" / app / "build.py"
            spec = importlib.util.spec_from_file_location("app_builder", path)
            module = importlib.util.module_from_spec(spec)
            spec.loader.exec_module(module)
            with (self.subTest(app=app), patch.object(sys, "argv", [str(path)]),
                  patch.object(module, "toolchain_environment", return_value={}),
                  patch.object(builder.subprocess, "check_output", return_value=local_metadata(path)),
                  patch.object(module.subprocess, "run", return_value=Mock(returncode=7)) as run,
                  patch("builtins.print")):
                self.assertEqual(module.main(), 7)
                command = run.call_args.args[0]
                self.assertEqual(command[2], "rustc")
                self.assertEqual(command[-3:], ["--", "-C", f"link-arg=-T{path.parent / 'linker.ld'}"])
                self.assertNotIn("link-arg=-T", run.call_args.kwargs["env"]["CARGO_ENCODED_RUSTFLAGS"])

    def test_desktop_build_joins_both_workers_before_publishing(self):
        apps = ("image-viewer", "table-editor", "diagnostics-help")
        overlap = threading.Barrier(2, timeout=5)
        calls = {}

        def build(command, label, *, extra_env):
            package = Path(command[2]).parent.name
            self.assertEqual(extra_env["CARGO_BUILD_JOBS"], "2")
            self.assertNotIn(package, calls)
            calls[package] = threading.get_ident()
            if package in (first, "keyring"):
                overlap.wait()
            if package == "window-session":
                raise RuntimeError("compositor build failed")

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            for app in (*apps, "volume-docs", "keyring", "materiaal", "input-service", "calculator", "window-session"):
                script = root / "sdk/examples" / app / "linker.ld"
                script.parent.mkdir(parents=True)
                script.write_bytes(app.encode())
            with (patch.multiple(builder, ROOT=root, BUILD=root / "build", TARGET=root / "target"),
                  patch.object(run_fpu, "ROOT", root), patch.object(builder, "publish") as publish,
                  patch.object(os, "sched_getaffinity", return_value=set(range(4)), create=True),
                  patch.dict(os.environ, {}, clear=True), patch.object(builder, "run_logged", side_effect=build)):
                first = "image-viewer"
                with self.assertRaisesRegex(RuntimeError, "compositor build failed"):
                    builder.build_users(window_session=True, image_viewer=True)
                publish.assert_not_called()
                self.assertEqual(len({calls[app] for app in apps}), 1)
                self.assertNotEqual(calls["keyring"], calls["image-viewer"])
                self.assertIn("calculator", calls)

                # Plain probes have no shared document target. The compositor
                # can start immediately, alongside the service builds.
                first = "window-session"
                calls.clear()
                with self.assertRaisesRegex(RuntimeError, "compositor build failed"):
                    builder.build_users(window_session=True, fault_injection=True)
                publish.assert_not_called()
                self.assertEqual(set(calls), {"window-session", "keyring", "volume-docs",
                                              "materiaal", "input-service", "calculator"})
                self.assertNotEqual(calls["keyring"], calls["window-session"])

                def fail_both(command, label, *, extra_env):
                    overlap.wait()
                    raise RuntimeError(label)

                with patch.object(builder, "run_logged", side_effect=fail_both):
                    with self.assertRaisesRegex(RuntimeError, "build-materiaal-window-session") as caught:
                        builder.build_users(window_session=True, fault_injection=True)
                    self.assertEqual(str(caught.exception.__context__), "build-materiaal-keyring")
                    publish.assert_not_called()

                # An explicit Cargo budget or a small CPU set keeps the serial path.
                for documents in (True, False):
                    for cpus, env in ((4, {"CARGO_BUILD_JOBS": "1"}), (3, {})):
                        with (self.subTest(documents=documents, cpus=cpus),
                              patch.dict(os.environ, env),
                              patch.object(os, "sched_getaffinity", return_value=set(range(cpus))),
                              patch.object(builder, "run_logged", side_effect=RuntimeError("serial")) as serial):
                            with self.assertRaisesRegex(RuntimeError, "serial"):
                                builder.build_users(window_session=True, image_viewer=documents)
                            serial.assert_called_once()
                            self.assertNotIn("CARGO_BUILD_JOBS", serial.call_args.kwargs["extra_env"])
                            self.assertEqual(serial.call_args.args[1], "build-materiaal-keyring")

                with (patch.object(os, "sched_getaffinity", side_effect=OSError("unavailable")) as affinity,
                      patch.object(builder, "run_logged", side_effect=RuntimeError("serial")) as serial):
                    with self.assertRaisesRegex(RuntimeError, "serial"):
                        builder.build_users(window_session=True)
                    serial.assert_called_once()
                    self.assertNotIn("CARGO_BUILD_JOBS", serial.call_args.kwargs["extra_env"])
                    affinity.reset_mock()
                    with patch.dict(os.environ, {"MAKEFLAGS": "-j1"}), self.assertRaisesRegex(RuntimeError, "serial"):
                        builder.build_users(window_session=True)
                    affinity.assert_not_called()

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
