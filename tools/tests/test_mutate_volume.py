import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
from unittest import TestCase, mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import mutate_volume as runner


class VolumeMutations(TestCase):
    def setUp(self):
        source = self.enterContext(tempfile.TemporaryDirectory())
        self.root = Path(source)
        (self.root / "rule").write_text("original")
        self.report = self.root / "report.json"
        self.mutants = [
            ("r1", "rule", "original", "r1", "rust"),
            ("p1", "rule", "original", "p1", "python"),
            ("r2", "rule", "original", "r2", "rust"),
        ]
        self.enterContext(mock.patch.multiple(runner, ROOT=self.root, MUTANTS=self.mutants,
                                                   LANES={"rust": 2, "python": 1}))
        self.enterContext(mock.patch.object(runner, "source_hash", return_value="frozen"))
        self.enterContext(mock.patch.object(sys, "argv", ["mutate_volume.py", "--output", str(self.report)]))
        self.enterContext(mock.patch.object(runner, "print", create=True))

    def test_isolated_overlap_after_baselines_with_ordered_results(self):
        paths = {key: str(self.root) for key in
                 ("NOS_BUILD_DIR", "NOS_TARGET_DIR", "CARGO_TARGET_DIR", "CARGO_BUILD_BUILD_DIR",
                  "DEST_REVERSE_OUT")}
        copies = set()
        rendezvous = threading.Barrier(3, timeout=5)

        def execute(command, *, cwd, env=None, **kwargs):
            suite = "rust" if command == runner.RUST else "python"
            self.assertEqual(cwd.name.split("-")[0], suite)
            self.assertIsNotNone(env)
            for key in paths:
                self.assertTrue(Path(env[key]).is_relative_to(cwd), key)
            rule = (cwd / "rule").read_text()
            if rule == "original":
                copies.add(cwd)
                return subprocess.CompletedProcess(command, 0, "", "")
            self.assertEqual(len(copies), 3)
            self.assertIn(cwd, copies)
            rendezvous.wait()
            self.assertEqual((cwd / "rule").read_text(), rule)
            return subprocess.CompletedProcess(command, 1, f"FAIL: test_{rule}", "")

        with mock.patch.dict(os.environ, paths), mock.patch.object(subprocess, "run", execute):
            self.assertEqual(runner.main(), 0)
            self.assertEqual({key: os.environ[key] for key in paths}, paths)
        report = json.loads(self.report.read_text())
        self.assertEqual([(item["suite"], item["lane"]) for item in report["baseline"]],
                         [("rust", 0), ("rust", 1), ("python", 0)])
        self.assertEqual([item["failed_tests"] for item in report["mutants"]],
                         [["test_r1"], ["test_p1"], ["test_r2"]])
        self.assertEqual((self.root / "rule").read_text(), "original")

    def test_recovery_mutant_uses_its_baseline_with_checks_enabled(self):
        self.mutants.append(("reset", "rule", "original", "reset", "recovery"))
        with mock.patch.dict(runner.LANES, recovery=1), mock.patch.object(
            runner, "run", return_value={"exit": 0, "failed_tests": [], "compile_error": False}
        ) as run:
            self.assertEqual(runner.main(), 1)  # all mutants survived
        commands = [call.args[0] for call in run.call_args_list if call.args[1].name == "recovery-0"]
        expected = [*runner.RUST, "--test", "lost_change",
                    "--config", "profile.test.opt-level=1",
                    "--config", "profile.test.debug-assertions=true",
                    "--config", "profile.test.overflow-checks=true"]
        self.assertEqual(commands, [expected, expected])
        self.assertNotIn("--config", runner.RUST)

    def test_one_failed_baseline_prevents_all_mutations(self):
        with mock.patch.object(runner, "run", side_effect=[{"exit": 0}, {"exit": 1}, {"exit": 0}]):
            self.assertEqual(runner.main(), 1)
        report = json.loads(self.report.read_text())
        self.assertFalse(report["passed"])
        self.assertEqual(report["mutants"], [])

    def test_survivor_compiler_error_and_unidentified_failure_are_not_caught(self):
        def execute(command, *, cwd, **kwargs):
            rule = (cwd / "rule").read_text()
            output = {"p1": "FAIL: test_case\ncould not compile", "r2": "unknown failure"}
            return subprocess.CompletedProcess(command, int(rule in output), output.get(rule, ""), "")

        with mock.patch.object(subprocess, "run", execute):
            self.assertEqual(runner.main(), 1)
        report = json.loads(self.report.read_text())
        self.assertFalse(report["passed"])
        self.assertEqual([item["caught"] for item in report["mutants"]], [False] * 3)

    def test_worker_failure_propagates(self):
        self.mutants[1] = ("missing", "rule", "absent", "p1", "python")
        with mock.patch.object(runner, "run", return_value={"exit": 0, "failed_tests": []}):
            with self.assertRaisesRegex(SystemExit, "missing: text occurs 0 times"):
                runner.main()
        self.assertFalse(self.report.exists())

    def test_subprocess_failure_restores_source(self):
        with mock.patch.object(runner, "run", side_effect=OSError("spawn failed")):
            with self.assertRaisesRegex(OSError, "spawn failed"):
                runner.check_lane("rust", 0, runner.RUST, self.root)
        self.assertEqual((self.root / "rule").read_text(), "original")
