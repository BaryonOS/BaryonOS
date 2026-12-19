"""B04 same-source build comparison; fake builders are host unit fixtures only."""
import hashlib
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import repro_check as repro
import run_fpu


def fixture(build, target, kernel=b"kernel", loader=b"loader", *, source="frozen",
            kernel_feature=None, loader_feature=None):
    for path, data in [(target / "x86_64-unknown-none/release/os-kernel", kernel),
                       (target / "x86_64-unknown-uefi/release/os-loader.efi", loader),
                       (build / "esp/kernel.elf", kernel),
                       (build / "esp/EFI/BOOT/BOOTX64.EFI", loader)]:
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
    manifest = {name: {"sha256": hashlib.sha256(data).hexdigest()}
                for name, data in [("kernel", kernel), ("loader", loader)]}
    manifest.update(source_sha256=source, source_fingerprint_version=3,
                    kernel_feature=kernel_feature, loader_feature=loader_feature,
                    sdk_runtime=False, document_session=False)
    (build / "manifest.json").write_text(json.dumps(manifest))


class ReproTests(unittest.TestCase):
    def test_cargo_hardlinked_output_is_read_without_mutation(self):
        def builder(build, target):
            fixture(build, target)
            path = target / "x86_64-unknown-none/release/os-kernel"
            os.link(path, path.with_suffix(".link"))
        with tempfile.TemporaryDirectory() as root:
            report = repro.compare(Path(root), builder=builder, fingerprint=lambda: "frozen")
            self.assertTrue(report["passed"])

    def test_identical_artifacts_in_distinct_directories(self):
        with tempfile.TemporaryDirectory() as root:
            report = repro.compare(Path(root), builder=fixture, fingerprint=lambda: "frozen")
            self.assertTrue(report["passed"])
            self.assertEqual(report["differences"], [])
            self.assertNotEqual(report["runs"][0]["target"], report["runs"][1]["target"])

    def test_real_content_difference_names_kernel_and_esp_payload(self):
        def builder(build, target):
            fixture(build, target, kernel=build.parent.name.encode())
        with tempfile.TemporaryDirectory() as root:
            report = repro.compare(Path(root), builder=builder, fingerprint=lambda: "frozen")
            self.assertFalse(report["passed"])
            self.assertEqual(report["differences"], ["kernel", "image_payload"])

    def test_source_change_fails_before_accepting_artifacts(self):
        stamps = iter(["frozen", "changed"])
        with tempfile.TemporaryDirectory() as root:
            with self.assertRaisesRegex(ValueError, "source changed"):
                repro.compare(Path(root), builder=fixture, fingerprint=lambda: next(stamps))

    def test_build_failure_and_missing_artifacts_are_not_reproducible(self):
        def fail(*args):
            raise ValueError("build exit 7")
        for builder in [fail, lambda *args: None]:
            with tempfile.TemporaryDirectory() as root:
                with self.assertRaises((ValueError, FileNotFoundError)):
                    repro.compare(Path(root), builder=builder, fingerprint=lambda: "frozen")

    def test_esp_or_target_tampering_rejected(self):
        for relative in ["esp/kernel.elf", "target"]:
            def builder(build, target):
                fixture(build, target)
                path = (build / relative if relative != "target" else
                        target / "x86_64-unknown-none/release/os-kernel")
                path.write_bytes(b"different")
            with tempfile.TemporaryDirectory() as root:
                with self.assertRaises(ValueError):
                    repro.compare(Path(root), builder=builder, fingerprint=lambda: "frozen")

    def test_existing_output_never_overwritten(self):
        with tempfile.TemporaryDirectory() as root:
            build = Path(root) / "a/build"
            build.mkdir(parents=True)
            marker = build / "keep"
            marker.write_bytes(b"wip")
            with self.assertRaises(FileExistsError):
                repro.compare(Path(root), builder=fixture, fingerprint=lambda: "frozen")
            self.assertEqual(marker.read_bytes(), b"wip")

    def test_existing_second_target_refuses_before_either_build(self):
        calls = []
        with tempfile.TemporaryDirectory() as root:
            target = Path(root) / "b/target"
            target.mkdir(parents=True)
            marker = target / "keep"
            marker.write_bytes(b"old cache")
            with self.assertRaises(FileExistsError):
                repro.compare(Path(root), builder=lambda *args: calls.append(args),
                              fingerprint=lambda: "frozen")
            self.assertEqual(marker.read_bytes(), b"old cache")
        self.assertEqual(calls, [])

    def test_builder_isolates_environment_and_retains_raw_failure(self):
        with tempfile.TemporaryDirectory() as root:
            build, target = Path(root) / "build", Path(root) / "target"
            build.mkdir()
            before = dict(os.environ)
            with patch.object(repro.subprocess, "run", return_value=subprocess.CompletedProcess([], 7)) as run:
                with self.assertRaisesRegex(ValueError, "build exit 7"):
                    repro.build_once(build, target)
            env = run.call_args.kwargs["env"]
            self.assertEqual(env["NOS_BUILD_DIR"], str(build))
            self.assertEqual(env["NOS_TARGET_DIR"], str(target))
            self.assertEqual(env["CARGO_TARGET_DIR"], str(target))
            self.assertEqual(dict(os.environ), before)
            self.assertTrue((build / "repro-build.log").exists())

    def test_source_change_before_first_build_does_not_compile(self):
        stamps = iter(["frozen", "changed"])
        calls = []
        with tempfile.TemporaryDirectory() as root:
            with self.assertRaisesRegex(ValueError, "source changed"):
                repro.compare(Path(root), builder=lambda *args: calls.append(args),
                              fingerprint=lambda: next(stamps))
        self.assertEqual(calls, [])

    def test_source_change_between_or_after_artifact_checks_is_rejected(self):
        original = repro.artifacts
        for change_at in (1, 2):
            with self.subTest(change_at=change_at), tempfile.TemporaryDirectory() as root:
                state = {"source": "frozen", "checks": 0}
                builds = []

                def builder(build, target):
                    builds.append(build.parent.name)
                    fixture(build, target)

                def artifacts(*args, **kwargs):
                    result = original(*args, **kwargs)
                    state["checks"] += 1
                    if state["checks"] == change_at:
                        state["source"] = "changed"
                    return result

                with patch.object(repro, "artifacts", side_effect=artifacts):
                    with self.assertRaisesRegex(ValueError, "source changed"):
                        repro.compare(Path(root), builder=builder,
                                      fingerprint=lambda: state["source"])
                self.assertEqual(builds, ["a"] if change_at == 1 else ["a", "b"])

    def test_first_run_artifact_changed_by_second_build_is_rejected(self):
        with tempfile.TemporaryDirectory() as root:
            output = Path(root)

            def builder(build, target):
                fixture(build, target)
                if build.parent.name == "b":
                    (output / "a/build/esp/kernel.elf").write_bytes(b"changed later")

            with self.assertRaisesRegex(ValueError, "artifact differs"):
                repro.compare(output, builder=builder, fingerprint=lambda: "frozen")

    def test_default_does_not_accept_a_native_profile(self):
        def builder(build, target):
            fixture(build, target, kernel_feature="native-window-session-net",
                    loader_feature="desktop-mode")
        with tempfile.TemporaryDirectory() as root:
            with self.assertRaisesRegex(ValueError, "profile"):
                repro.compare(Path(root), builder=builder, fingerprint=lambda: "frozen")


class SourceArchiveTests(unittest.TestCase):
    """Real Git-free inputs; artifact builders remain host unit fixtures."""

    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.directory = Path(self.temp.name).resolve()
        self.source = self.directory / "source"
        self.source.mkdir()
        (self.source / "Cargo.toml").write_text("[workspace]\n")
        self.output = self.directory / "output"
        self.output.mkdir()
        self.calls = []
        root_patch = patch.object(repro, "ROOT", self.source)
        root_patch.start()
        self.addCleanup(root_patch.stop)

    def builder(self, build, target):
        self.calls.append((build, target))
        fixture(build, target, source=repro.source_hash(self.source))

    def compare(self, **kwargs):
        options = dict(builder=self.builder,
                       fingerprint=lambda: repro.source_hash(self.source))
        options.update(kwargs)
        return repro.compare(self.output, **options)

    def test_default_archive_compares_without_claiming_git_identity(self):
        report = self.compare()
        self.assertTrue(report["passed"])
        self.assertEqual(len(self.calls), 2)
        self.assertFalse(report["canonical_source_requested"])
        for key in ("build_source", "checker_source"):
            self.assertIsNone(report[key]["commit"])
            self.assertIsNone(report[key]["status"])
            self.assertEqual(report[key]["source_sha256"], repro.source_hash(self.source))
        self.assertEqual(report["build_source"], report["checker_source"])

    def test_archive_source_change_is_rejected_after_first_build(self):
        def builder(build, target):
            self.builder(build, target)
            (self.source / "Cargo.toml").write_text("[workspace]\n# changed\n")

        with self.assertRaisesRegex(ValueError, "source changed"):
            self.compare(builder=builder)
        self.assertEqual(len(self.calls), 1)

    def test_git_marker_appearing_during_fingerprint_is_rejected(self):
        def fingerprint():
            digest = repro.source_hash(self.source)
            (self.source / ".git").write_text("not Git metadata\n")
            return digest

        with self.assertRaisesRegex(ValueError, "source changed"):
            self.compare(fingerprint=fingerprint)
        self.assertEqual(self.calls, [])

    def test_invalid_git_markers_never_fall_back_to_archive(self):
        marker = self.source / ".git"
        for kind in ("file", "directory", "dangling-symlink"):
            with self.subTest(kind=kind):
                if kind == "file":
                    marker.write_text("not Git metadata\n")
                elif kind == "directory":
                    marker.mkdir()
                else:
                    marker.symlink_to(self.directory / "missing-git")
                try:
                    with self.assertRaisesRegex(ValueError, "cannot inspect checkout|checkout root"):
                        self.compare()
                    self.assertEqual(self.calls, [])
                finally:
                    if kind == "directory":
                        marker.rmdir()
                    else:
                        marker.unlink()

    def test_canonical_build_source_without_git_is_rejected(self):
        with self.assertRaisesRegex(ValueError, "cannot inspect checkout|checkout root"):
            self.compare(canonical_source=self.source, expected_source="0" * 40,
                         kernel_feature="native-window-session-net")
        self.assertEqual(self.calls, [])


class CanonicalSourceTests(unittest.TestCase):
    """Real Git identities and source hashes; artifact builders are host fixtures."""

    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.directory = Path(self.temp.name).resolve()
        self.source = self.repository("canonical")
        self.checker = self.repository("checker")
        self.expected = self.git(self.source, "rev-parse", "HEAD")
        self.checker_head = self.git(self.checker, "rev-parse", "HEAD")
        self.output = self.source / "build/repro-host-test"
        self.output.mkdir(parents=True)
        self.calls = []
        self.root_patch = patch.object(repro, "ROOT", self.checker)
        self.root_patch.start()
        self.addCleanup(self.root_patch.stop)

    git = staticmethod(repro.git)

    def repository(self, name):
        root = self.directory / name
        (root / "tools").mkdir(parents=True)
        (root / "tools/build.py").write_text("# Host fixture; never executed as a native builder.\n")
        (root / "Cargo.toml").write_text("[workspace]\n")
        (root / ".gitignore").write_text("/build/\n/target/\n")
        self.git(root, "init", "-q")
        self.git(root, "add", ".")
        self.git(root, "-c", "user.name=Repro fixture", "-c",
                 "user.email=repro-fixture@example.invalid", "commit", "-qm", name)
        return root

    def builder(self, build, target, *, source_root, kernel_feature):
        self.calls.append((build, target, source_root, kernel_feature))
        # Exercise the actual first boundary used by build_materiaal.build_users.
        # A fixture must not hide an output path the native builder refuses.
        with patch.object(run_fpu, "ROOT", source_root):
            run_fpu.private_path(build)
            run_fpu.private_path(target)
        fixture(build, target, source=repro.source_hash(source_root),
                kernel_feature=kernel_feature, loader_feature=repro.NATIVE_PROFILES[kernel_feature])

    def compare(self, **kwargs):
        options = dict(kernel_feature="native-window-session-net", canonical_source=self.source,
                       expected_source=self.expected, builder=self.builder)
        options.update(kwargs)
        return repro.compare(self.output, **options)

    def test_native_source_and_checker_are_bound_separately(self):
        report = self.compare()
        self.assertTrue(report["passed"])
        self.assertRegex(report["runs"][0]["sha256"]["boot_disk"], r"^[0-9a-f]{64}$")
        self.assertEqual(report["kernel_feature"], "native-window-session-net")
        self.assertEqual(report["source_sha256"], repro.source_hash(self.source))
        for key, root, commit in (("build_source", self.source, self.expected),
                                  ("checker_source", self.checker, self.checker_head)):
            self.assertEqual(report[key]["root"], str(root))
            self.assertEqual(report[key]["commit"], commit)
            self.assertEqual(report[key]["source_sha256"], repro.source_hash(root))
            self.assertEqual(report[key]["source_fingerprint_version"], 3)
        self.assertEqual([x[2:] for x in self.calls],
                         [(self.source, "native-window-session-net")] * 2)
        self.assertNotEqual(self.calls[0][1], self.calls[1][1])

    def test_plain_window_product_also_reconstructs_the_boot_disk(self):
        report = self.compare(kernel_feature="native-window-session")
        self.assertTrue(report["passed"])
        expected = hashlib.sha256(repro.product_image(b"kernel", b"loader")).hexdigest()
        self.assertEqual([run["sha256"].get("boot_disk") for run in report["runs"]], [expected, expected])

    def test_three_app_profile_requires_the_requested_kernel_on_both_builds(self):
        def substitute_second_build(build, target, **kwargs):
            if self.calls:
                kwargs["kernel_feature"] = "native-window-session-net"
            self.builder(build, target, **kwargs)

        with self.assertRaisesRegex(ValueError, "frozen requested profile"):
            self.compare(kernel_feature="native-window-session-apps", builder=substitute_second_build)
        self.assertEqual(len(self.calls), 2)

    def test_canonical_checker_without_git_is_rejected(self):
        (self.checker / ".git").rename(self.directory / "saved-checker-git")
        with self.assertRaisesRegex(ValueError, "cannot inspect checkout|checkout root"):
            self.compare()
        self.assertEqual(self.calls, [])

    def test_cli_rejects_archive_checker_before_creating_canonical_output(self):
        (self.checker / ".git").rename(self.directory / "saved-checker-git")
        output = self.source / "build/new-comparison"
        flags = ["repro_check.py", "--kernel-feature", "native-window-session-net",
                 "--canonical-source", str(self.source), "--expected-source", self.expected]
        with patch.object(sys, "argv", flags), patch.dict(os.environ, {"NOS_BUILD_DIR": str(output)}), \
                patch("sys.stdout", new_callable=io.StringIO) as stdout:
            self.assertEqual(repro.main(), 2)
        report = json.loads(stdout.getvalue())
        self.assertFalse(output.exists())
        self.assertIsNone(report["report"])
        self.assertIn("checker", report["error"])
        self.assertFalse(report["passed"])

    def test_default_git_checkout_retains_real_identity(self):
        output = self.directory / "default-git"
        output.mkdir()
        digest = repro.source_hash(self.checker)

        def builder(build, target):
            fixture(build, target, source=digest)

        report = repro.compare(output, builder=builder, fingerprint=lambda: digest)
        self.assertTrue(report["passed"])
        self.assertEqual(report["build_source"]["commit"], self.checker_head)
        self.assertEqual(report["build_source"]["status"], "")
        self.assertEqual(report["checker_source"], report["build_source"])

    def test_native_requires_physical_source_and_full_commit_pin(self):
        for options in [dict(canonical_source=None), dict(expected_source=None),
                        dict(expected_source=self.expected[:12]),
                        dict(kernel_feature="test-window-session-net-resolve")]:
            with self.subTest(options=options), self.assertRaises(ValueError):
                self.compare(**options)
        self.assertEqual(self.calls, [])

    def test_wrong_commit_and_dirty_checkout_fail_before_build(self):
        with self.assertRaisesRegex(ValueError, "commit"):
            self.compare(expected_source="0" * 40)
        (self.source / "Cargo.toml").write_text("[workspace]\n# changed\n")
        with self.assertRaisesRegex(ValueError, "clean"):
            self.compare()
        self.assertEqual(self.calls, [])

    def test_canonical_source_refuses_hidden_worktree_edits(self):
        for flag in ("assume-unchanged", "skip-worktree"):
            with self.subTest(flag=flag):
                path = self.source / "Cargo.toml"
                original = path.read_bytes()
                self.git(self.source, "update-index", "--" + flag, "Cargo.toml")
                try:
                    path.write_bytes(original + b"# uncommitted input\n")
                    self.assertEqual(self.git(self.source, "status", "--porcelain"), "")
                    with self.assertRaisesRegex(ValueError, "index"):
                        repro.source_record(self.source, lambda: repro.source_hash(self.source), self.expected)
                    self.assertEqual(self.calls, [])
                finally:
                    path.write_bytes(original)
                    self.git(self.source, "update-index", "--no-" + flag, "Cargo.toml")

    def test_fixture_and_source_inspection_ignore_foreign_git_environment(self):
        foreign = self.repository("foreign")
        tip = self.git(foreign, "rev-parse", "HEAD")
        with patch.dict(os.environ, {"GIT_DIR": str(foreign / ".git"),
                                     "GIT_WORK_TREE": str(foreign),
                                     "GIT_INDEX_FILE": str(foreign / ".git" / "index")}):
            fresh = self.repository("independent")
            self.assertTrue((fresh / ".git").is_dir())
            self.assertEqual(repro.git(self.source, "rev-parse", "HEAD"), self.expected)
        self.assertEqual(self.git(foreign, "rev-parse", "HEAD"), tip)
        self.assertEqual(self.git(foreign, "status", "--porcelain"), "")

    def test_canonical_source_rejects_root_and_ancestor_symlinks(self):
        direct = self.directory / "alias"
        direct.symlink_to(self.source, target_is_directory=True)
        parent = self.directory / "ancestor"
        parent.symlink_to(self.directory, target_is_directory=True)
        for path in (direct, parent / self.source.name):
            with self.subTest(path=path), self.assertRaisesRegex(ValueError, "physical"):
                self.compare(canonical_source=path)
        self.assertEqual(self.calls, [])

    def test_relative_or_nested_checkout_is_not_canonical(self):
        for path in (Path(os.path.relpath(self.source)), self.source / "tools"):
            with self.subTest(path=path), self.assertRaisesRegex(ValueError, "physical|checkout root"):
                self.compare(canonical_source=path)
        self.assertEqual(self.calls, [])

    def test_native_manifest_cannot_drift_features_or_source_contract(self):
        bad = [("kernel_feature", None), ("kernel_feature", "native-window-session"),
               ("loader_feature", "framebuffer"), ("source_fingerprint_version", 2),
               ("source_fingerprint_version", True), ("sdk_runtime", True),
               ("document_session", True), ("source_sha256", "0" * 64),
               ("format_app", {"name": "fixture"})]
        for index, (key, value) in enumerate(bad):
            with self.subTest(key=key, value=value):
                output = self.source / "build" / f"bad-{index}"
                output.mkdir()

                def builder(build, target, **kwargs):
                    self.builder(build, target, **kwargs)
                    path = build / "manifest.json"
                    data = json.loads(path.read_text())
                    data[key] = value
                    path.write_text(json.dumps(data))

                with self.assertRaisesRegex(ValueError, "profile"):
                    repro.compare(output, canonical_source=self.source, expected_source=self.expected,
                                  kernel_feature="native-window-session-net", builder=builder)

    def test_head_change_with_identical_source_hash_is_rejected(self):
        initial = repro.source_hash(self.source)

        def builder(build, target, **kwargs):
            self.builder(build, target, **kwargs)
            (self.source / "note.txt").write_text("Not included in the v3 build fingerprint.\n")
            self.git(self.source, "add", "note.txt")
            self.git(self.source, "-c", "user.name=Repro fixture", "-c",
                     "user.email=repro-fixture@example.invalid", "commit", "-qm", "new revision")

        with self.assertRaisesRegex(ValueError, "commit|source changed"):
            self.compare(builder=builder)
        self.assertEqual(initial, repro.source_hash(self.source))
        self.assertEqual(len(self.calls), 1)

    def test_checker_changes_are_rejected_even_with_frozen_build_source(self):
        def builder(build, target, **kwargs):
            self.builder(build, target, **kwargs)
            (self.checker / "tools/build.py").write_text("# changed checker source\n")
        with self.assertRaisesRegex(ValueError, "checker source changed"):
            self.compare(builder=builder)
        self.assertEqual(len(self.calls), 1)

    def test_source_replaced_by_symlink_during_build_is_rejected(self):
        def builder(build, target, **kwargs):
            self.builder(build, target, **kwargs)
            previous = self.directory / "previous-source"
            self.source.rename(previous)
            self.source.symlink_to(previous, target_is_directory=True)
        with self.assertRaisesRegex(ValueError, "physical"):
            self.compare(builder=builder)
        self.assertEqual(len(self.calls), 1)

    def test_native_builder_runs_selected_checkout_and_keeps_raw_log(self):
        build, target = self.source / "build/command", self.source / "target/command"
        build.mkdir(parents=True)
        with patch.object(repro.subprocess, "run", return_value=subprocess.CompletedProcess([], 0)) as run:
            repro.build_once(build, target, source_root=self.source,
                             kernel_feature="native-window-session-net")
        self.assertEqual(run.call_args.args[0],
                         [sys.executable, "-B", str(self.source / "tools/build.py"),
                          "--kernel-feature", "native-window-session-net"])
        self.assertEqual(run.call_args.kwargs["cwd"], self.source)
        self.assertEqual(run.call_args.kwargs["env"]["CARGO_TARGET_DIR"], str(target))
        self.assertTrue((build / "repro-build.log").is_file())

    def test_cli_passes_explicit_pin_and_keeps_default_selection(self):
        for flags, feature, source, expected in (
                ([], None, None, None),
                (["--kernel-feature", "native-window-session-net", "--canonical-source",
                  str(self.source), "--expected-source", self.expected],
                 "native-window-session-net", self.source, self.expected)):
            with self.subTest(flags=flags), patch.object(sys, "argv", ["repro_check.py", *flags]), \
                    patch.object(repro, "BUILD", self.directory / "reports"), \
                    patch.object(repro, "compare", return_value={"passed": True}) as compare, \
                    patch.dict(os.environ), \
                    patch("sys.stdout", new_callable=io.StringIO) as stdout:
                os.environ.pop("NOS_BUILD_DIR", None)
                self.assertEqual(repro.main(), 0)
                self.assertEqual(compare.call_args.kwargs,
                                 dict(kernel_feature=feature, canonical_source=source,
                                      expected_source=expected))
                report = json.loads(stdout.getvalue())
                self.assertTrue(Path(report["report"]).is_file())
                if source is not None:
                    self.assertTrue(compare.call_args.args[0].is_relative_to(source / "build"))
                    with patch.object(run_fpu, "ROOT", source):
                        run_fpu.private_path(compare.call_args.args[0])

    def test_cli_bad_source_keeps_prior_result_without_creating_output(self):
        output = self.directory / "reports/repro-check/previous"
        output.mkdir(parents=True)
        previous = output / "result.json"
        previous.write_text('{"passed":true}\n')
        flags = ["repro_check.py", "--kernel-feature", "native-window-session-net",
                 "--canonical-source", str(self.source), "--expected-source", "0" * 40]
        with patch.object(sys, "argv", flags), patch.object(repro, "BUILD", self.directory / "reports"), \
                patch("sys.stdout", new_callable=io.StringIO) as stdout:
            self.assertEqual(repro.main(), 2)
        report = json.loads(stdout.getvalue())
        self.assertFalse(report["passed"])
        self.assertIn("commit", report["error"])
        self.assertIsNone(report["report"])
        self.assertEqual(previous.read_text(), '{"passed":true}\n')
        self.assertEqual(list(output.parent.iterdir()), [output])

    def test_compare_refuses_foreign_output_before_native_builder_boundary(self):
        output = self.directory / "foreign"
        output.mkdir()
        with self.assertRaisesRegex(ValueError, "inside the canonical source"):
            repro.compare(output, canonical_source=self.source, expected_source=self.expected,
                          kernel_feature="native-window-session-net", builder=self.builder)
        self.assertEqual(self.calls, [])
        self.assertEqual(list(output.iterdir()), [])

    def test_builder_refuses_foreign_build_or_target_before_opening_log(self):
        inside = self.source / "build/direct"
        inside.mkdir()
        foreign = self.directory / "outside"
        foreign.mkdir()
        for build, target in ((foreign, inside), (inside, foreign)):
            with self.subTest(build=build), patch.object(repro.subprocess, "run") as run:
                with self.assertRaisesRegex(ValueError, "inside the canonical source"):
                    repro.build_once(build, target, source_root=self.source,
                                     kernel_feature="native-window-session-net")
                run.assert_not_called()
                self.assertFalse((build / "repro-build.log").exists())

    def test_cli_refuses_explicit_foreign_output_without_creating_directories(self):
        foreign = self.directory / "unrelated/new-output"
        flags = ["repro_check.py", "--kernel-feature", "native-window-session-net",
                 "--canonical-source", str(self.source), "--expected-source", self.expected]
        with patch.object(sys, "argv", flags), patch.object(repro, "BUILD", foreign), \
                patch.dict(os.environ, {"NOS_BUILD_DIR": str(foreign)}), \
                patch.object(repro, "compare", return_value={"passed": True}) as compare, \
                patch("sys.stdout", new_callable=io.StringIO) as stdout:
            self.assertEqual(repro.main(), 2)
        compare.assert_not_called()
        report = json.loads(stdout.getvalue())
        self.assertFalse(report["passed"])
        self.assertIsNone(report["report"])
        self.assertIn("inside the canonical source", report["error"])
        self.assertFalse(foreign.parent.exists())

    def test_cli_refuses_symlink_output_without_writing_through_it(self):
        foreign = self.directory / "link-destination"
        foreign.mkdir()
        alias = self.source / "build/alias"
        alias.symlink_to(foreign, target_is_directory=True)
        flags = ["repro_check.py", "--kernel-feature", "native-window-session-net",
                 "--canonical-source", str(self.source), "--expected-source", self.expected]
        with patch.object(sys, "argv", flags), patch.object(repro, "BUILD", alias), \
                patch.dict(os.environ, {"NOS_BUILD_DIR": str(alias)}), \
                patch.object(repro, "compare", return_value={"passed": True}) as compare, \
                patch("sys.stdout", new_callable=io.StringIO) as stdout:
            self.assertEqual(repro.main(), 2)
        compare.assert_not_called()
        self.assertIsNone(json.loads(stdout.getvalue())["report"])
        self.assertEqual(list(foreign.iterdir()), [])

    def test_explicit_inside_output_runs_both_actual_path_guards(self):
        output = self.source / "build/explicit"
        flags = ["repro_check.py", "--kernel-feature", "native-window-session-net",
                 "--canonical-source", str(self.source), "--expected-source", self.expected]
        compare = repro.compare

        def guarded_compare(path, **kwargs):
            return compare(path, builder=self.builder, **kwargs)

        with patch.object(sys, "argv", flags), patch.dict(os.environ, {"NOS_BUILD_DIR": str(output)}), \
                patch.object(repro, "compare", side_effect=guarded_compare), \
                patch("sys.stdout", new_callable=io.StringIO) as stdout:
            self.assertEqual(repro.main(), 0)
        report = json.loads(stdout.getvalue())
        self.assertTrue(report["passed"])
        self.assertEqual(report["build_source"]["commit"], self.expected)
        self.assertEqual(report["checker_source"]["commit"], self.checker_head)
        self.assertEqual(len(self.calls), 2)
        for build, target, root, _ in self.calls:
            self.assertEqual(root, self.source)
            self.assertTrue(build.is_relative_to(output))
            self.assertTrue(target.is_relative_to(output))
        self.assertEqual(self.git(self.source, "status", "--porcelain"), "")

    def test_missing_source_creates_neither_source_nor_foreign_output(self):
        missing, foreign = self.directory / "missing-source", self.directory / "unrelated/output"
        flags = ["repro_check.py", "--kernel-feature", "native-window-session-net",
                 "--canonical-source", str(missing), "--expected-source", self.expected]
        with patch.object(sys, "argv", flags), patch.dict(os.environ, {"NOS_BUILD_DIR": str(foreign)}), \
                patch.object(repro, "BUILD", foreign), patch("sys.stdout", new_callable=io.StringIO) as stdout:
            self.assertEqual(repro.main(), 2)
        self.assertIsNone(json.loads(stdout.getvalue())["report"])
        self.assertFalse(missing.exists())
        self.assertFalse(foreign.parent.exists())

    def test_failure_report_does_not_follow_source_replaced_by_symlink(self):
        flags = ["repro_check.py", "--kernel-feature", "native-window-session-net",
                 "--canonical-source", str(self.source), "--expected-source", self.expected]
        previous = self.directory / "moved-source"

        def replace(path, **kwargs):
            self.source.rename(previous)
            self.source.symlink_to(previous, target_is_directory=True)
            raise ValueError("source changed during comparison")

        with patch.object(sys, "argv", flags), patch.dict(os.environ), \
                patch.object(repro, "compare", side_effect=replace), \
                patch("sys.stdout", new_callable=io.StringIO) as stdout:
            os.environ.pop("NOS_BUILD_DIR", None)
            self.assertEqual(repro.main(), 2)
        report = json.loads(stdout.getvalue())
        self.assertFalse(report["passed"])
        self.assertIsNone(report["report"])
        self.assertIn("source changed", report["error"])
        self.assertEqual(list(previous.rglob("result.json")), [])


if __name__ == "__main__":
    unittest.main()
