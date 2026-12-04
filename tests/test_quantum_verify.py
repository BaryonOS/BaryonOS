"""The quantum verifier must not record local install paths in its report."""
from __future__ import annotations

import importlib.util
from pathlib import Path
import unittest

SCRIPT = Path(__file__).resolve().parents[1] / "experiments/quantum/verify.py"


class RecordedArgvTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        # A load failure must error the run, not skip a privacy check.
        spec = importlib.util.spec_from_file_location("quantum_verify", SCRIPT)
        if spec is None or spec.loader is None:
            raise ImportError(f"cannot load {SCRIPT.name}")
        cls.verify = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(cls.verify)

    def test_posix_install_path_is_reduced_to_tool_name(self) -> None:
        argv = ["/opt/tools/cargo/bin/cargo", "+1.100.0", "test", "--locked"]
        self.assertEqual(self.verify.recorded_argv(argv), ["cargo", "+1.100.0", "test", "--locked"])

    def test_windows_install_path_is_reduced_on_any_host(self) -> None:
        argv = ["C:\\Tools\\cargo\\bin\\rustc.exe", "+1.100.0", "-vV"]
        self.assertEqual(self.verify.recorded_argv(argv), ["rustc.exe", "+1.100.0", "-vV"])

    def test_bare_tool_name_and_arguments_are_unchanged(self) -> None:
        argv = ["rustc", "+1.100.0", "-vV"]
        self.assertEqual(self.verify.recorded_argv(argv), argv)

    def test_only_argv0_is_rewritten(self) -> None:
        argv = ["/opt/cargo/bin/cargo", "--manifest-path", "/opt/x/Cargo.toml"]
        self.assertEqual(self.verify.recorded_argv(argv)[1:], argv[1:])

    def test_empty_argv_is_rejected(self) -> None:
        with self.assertRaises(ValueError):
            self.verify.recorded_argv([])


if __name__ == "__main__":
    unittest.main()
