import importlib.util
import io
import os
import tempfile
import unittest
import unittest.mock
from pathlib import Path


def load(name):
    spec = importlib.util.spec_from_file_location(name, Path(__file__).with_name(f"{name}.py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


PCR4 = load("pcr4_boot")
HAUTH = load("hauth_policy")


class ProbeFailureTests(unittest.TestCase):
    def test_socket_wait_refuses_exit_and_timeout(self):
        class Process:
            def __init__(self, returncode):
                self.returncode = returncode

            def poll(self):
                return self.returncode

        socket_path = Path(self.enterContext(tempfile.TemporaryDirectory())) / "ctl.sock"
        with self.assertRaisesRegex(RuntimeError, "exited before creating"):
            PCR4.wait_for_socket(socket_path, Process(3))
        with self.assertRaisesRegex(TimeoutError, "timed out waiting"):
            PCR4.wait_for_socket(socket_path, Process(None), timeout=0)

    def test_failed_extend_is_refused(self):
        with self.assertRaisesRegex(RuntimeError, "PCR_Extend failed"):
            PCR4.require_successful_extends([(4, {"sha256": "00"}, 0x101)])

    def test_tpm_disconnect_is_refused(self):
        class Disconnected:
            def recv(self, _):
                return b""

        with self.assertRaisesRegex(ConnectionError, "TPM disconnected"):
            HAUTH.recv_exact(Disconnected(), 10)

    def test_probe_failure_restores_evidence_directory_and_records_transcript(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        evidence = root / "evidence"
        run = root / "run"
        evidence.mkdir()
        run.mkdir()
        previous = Path.cwd()
        self.addCleanup(os.chdir, previous)
        os.chdir(evidence)
        (evidence / "transcript-pcr4.txt").write_text("successful run\n")

        def fail(*_):
            os.chdir(run)
            PCR4.log("failure before summary")
            raise RuntimeError("boot failed")

        with unittest.mock.patch.object(PCR4, "main", side_effect=fail), \
                unittest.mock.patch.object(PCR4, "OUT", []), \
                self.assertRaisesRegex(RuntimeError, "boot failed"):
            PCR4.run_probe(("work", "repo", "loader"))

        self.assertTrue(os.path.samefile(Path.cwd(), evidence))
        self.assertEqual((evidence / "transcript-pcr4.txt").read_text(), "successful run\n")
        self.assertEqual((evidence / "transcript-pcr4-failed.txt").read_text(),
                         "failure before summary\n")
        self.assertFalse((run / "transcript-pcr4-failed.txt").exists())

    def test_failure_transcript_write_does_not_replace_probe_exception(self):
        evidence = Path(self.enterContext(tempfile.TemporaryDirectory()))
        previous = Path.cwd()
        self.addCleanup(os.chdir, previous)
        os.chdir(evidence)
        error = io.StringIO()

        with unittest.mock.patch.object(PCR4, "main", side_effect=RuntimeError("boot failed")), \
                unittest.mock.patch.object(PCR4, "OUT", ["partial"]), \
                unittest.mock.patch("builtins.open", side_effect=OSError("disk full")), \
                unittest.mock.patch.object(PCR4.sys, "stderr", error), \
                self.assertRaisesRegex(RuntimeError, "boot failed"):
            PCR4.run_probe(("work", "repo", "loader"))

        self.assertIn("disk full", error.getvalue())

    def test_failed_result_does_not_replace_successful_transcript(self):
        evidence = Path(self.enterContext(tempfile.TemporaryDirectory()))
        previous = Path.cwd()
        self.addCleanup(os.chdir, previous)
        os.chdir(evidence)
        (evidence / "transcript-pcr4.txt").write_text("successful run\n")

        def fail_checks(*_):
            PCR4.log("failed checks")
            return 1

        with unittest.mock.patch.object(PCR4, "main", side_effect=fail_checks), \
                unittest.mock.patch.object(PCR4, "OUT", []):
            self.assertEqual(PCR4.run_probe(("work", "repo", "loader")), 1)

        self.assertEqual((evidence / "transcript-pcr4.txt").read_text(), "successful run\n")
        self.assertEqual((evidence / "transcript-pcr4-failed.txt").read_text(), "failed checks\n")

    def test_second_probe_starts_a_fresh_transcript(self):
        evidence = Path(self.enterContext(tempfile.TemporaryDirectory()))
        previous = Path.cwd()
        self.addCleanup(os.chdir, previous)
        os.chdir(evidence)

        with unittest.mock.patch.object(PCR4, "OUT", []):
            for line in ("first run", "second run"):
                def succeed(*_, line=line):
                    PCR4.log(line)
                    return 0

                with unittest.mock.patch.object(PCR4, "main", side_effect=succeed):
                    self.assertEqual(PCR4.run_probe(("work", "repo", "loader")), 0)
                self.assertEqual((evidence / "transcript-pcr4.txt").read_text(), f"{line}\n")


if __name__ == "__main__":
    unittest.main()
