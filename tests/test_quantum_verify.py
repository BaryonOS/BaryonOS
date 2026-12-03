"""The quantum verifier must not record local install paths in its report."""
from __future__ import annotations

import importlib.util
from pathlib import Path
import unittest

SCRIPT = Path(__file__).resolve().parents[1] / "experiments/quantum/verify.py"
SPEC = importlib.util.spec_from_file_location("quantum_verify", SCRIPT)
assert SPEC is not None and SPEC.loader is not None
verify = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(verify)


class RecordedArgvTests(unittest.TestCase):
    def test_posix_install_path_is_reduced_to_tool_name(self) -> None:
        argv = ["/opt/tools/cargo/bin/cargo", "+1.100.0", "test", "--locked"]
        self.assertEqual(verify.recorded_argv(argv), ["cargo", "+1.100.0", "test", "--locked"])

    def test_bare_tool_name_and_arguments_are_unchanged(self) -> None:
        argv = ["rustc", "+1.100.0", "-vV"]
        self.assertEqual(verify.recorded_argv(argv), argv)

    def test_only_argv0_is_rewritten(self) -> None:
        argv = ["/opt/cargo/bin/cargo", "--manifest-path", "/opt/x/Cargo.toml"]
        self.assertEqual(verify.recorded_argv(argv)[1:], argv[1:])


if __name__ == "__main__":
    unittest.main()
