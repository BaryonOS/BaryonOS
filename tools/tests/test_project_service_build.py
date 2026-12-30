"""Native project binaries must use the private workspace and retain the frame check."""
import importlib.util
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import build_materiaal as builder


class ProjectBuild(unittest.TestCase):
    def test_staged_manifest_and_selected_binary(self):
        path = builder.ROOT / "sdk/examples/project-service/build.py"
        spec = importlib.util.spec_from_file_location("project_build", path)
        project = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(project)
        with (
            tempfile.TemporaryDirectory() as tmp,
            patch.object(project, "environment", return_value={"CARGO_TARGET_DIR": tmp}),
            patch.object(builder, "native_workspace") as workspace,
            patch.object(builder.subprocess, "run") as cargo,
            patch("builtins.print"),
        ):
            staged = Path(tmp) / "workspace"
            workspace.return_value.__enter__.return_value = staged
            release = Path(tmp) / "x86_64-unknown-none/release"
            release.mkdir(parents=True)
            cargo.return_value.returncode = 0
            for name in ("project-service", "project-probe"):
                with self.subTest(name=name), patch.object(sys, "argv", [str(path), "--bin", name]):
                    binary = release / name
                    binary.write_bytes(b"small frame")
                    self.assertEqual(project.main(), 0)
                    command = cargo.call_args.args[0]
                    manifest = staged / path.relative_to(builder.ROOT).with_name("Cargo.toml")
                    self.assertEqual(command[command.index("--manifest-path") + 1], str(manifest))
                    self.assertEqual(command[command.index("--bin") + 1], name)
                    binary.write_bytes(project.LARGE_FRAME)
                    self.assertEqual(project.main(), 1)
            cargo.return_value.returncode = 101
            with patch.object(sys, "argv", [str(path)]):
                self.assertEqual(project.main(), 101)
