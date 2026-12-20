"""Synthetic M6a host-log routing tests; no native build or guest execution."""
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'tools'))
import capture_m6 as capture
import test_m6 as gate


class HostLogRouting(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve()
        self.build = self.root / 'build'
        self.logs = self.build / 'logs'
        self.logs.mkdir(parents=True)
        self.stem = 'm6a-user-artifact-tests'
        for name, value in (('ROOT', self.root), ('BUILD', self.build)):
            patcher = patch.object(capture, name, value)
            patcher.start()
            self.addCleanup(patcher.stop)

    def write_fixture(self, suffix, returncode=0):
        """Exercise the actual host-file branch; guest coverage is a double."""
        (self.logs / (self.stem + '.stdout.txt')).write_text('')
        (self.logs / (self.stem + '.stderr.txt')).write_text('Synthetic unittest result fixture.\n')
        (self.logs / (self.stem + '.json')).write_text(json.dumps({'returncode': returncode}))
        suite = {'status': 'completed', 'passed': True, 'source_sha256': 'synthetic-source',
                 'results': [{'name': 'm6-user-artifact-tests', 'passed': True,
                              'evidence': 'build/logs/' + self.stem + suffix,
                              'requirements': ['M6A-USER-ELF']}]}
        (self.build / 'm6-test-results.json').write_text(json.dumps(suite))

    def run_capture(self):
        with patch.object(capture, 'source_hash', return_value='synthetic-source'), \
                patch.object(capture, 'validate_coverage'):
            capture.capture()

    def test_stdout_and_stderr_evidence_capture_the_complete_host_log_trio(self):
        for suffix in ('.stdout.txt', '.stderr.txt'):
            with self.subTest(evidence=suffix):
                self.write_fixture(suffix)
                destination = self.root / 'docs/verification/m6a'
                if destination.exists():
                    for path in destination.iterdir():
                        path.unlink()
                self.run_capture()
                for member in ('.stdout.txt', '.json', '.stderr.txt'):
                    original = (self.logs / (self.stem + member)).read_text().rstrip()
                    expected = original + '\n' if original else ''
                    self.assertEqual((destination / (self.stem + member)).read_text(), expected)

    def test_sibling_raw_checks_are_bound_to_the_calling_suite(self):
        import capture_m6b
        import capture_m6c

        for tool in (capture_m6b, capture_m6c):
            build = self.root / tool.__name__
            with self.subTest(tool=tool.__name__), patch.object(tool, "BUILD", build), \
                    patch.object(tool, "is_success", return_value=True):
                for root in (build, self.build):
                    directory = root / "run" / tool.__name__
                    directory.mkdir(parents=True)
                    for name in (*tool.M1_ARTIFACTS, "serial.txt", "stderr.txt"):
                        path = directory / name
                        path.parent.mkdir(parents=True, exist_ok=True)
                        path.write_bytes(b"")
                    report = dict(passed=True, run_directory=str(directory), source_fingerprint_version=3,
                                  source_sha256="fixture", stdout="", stderr="", raw_qemu_exit=33,
                                  timed_out=False, artifact_sha256={name: tool.sha256(directory / name)
                                                                   for name in tool.M1_ARTIFACTS})
                    self.write_stream_hashes(directory, report)
                    if root == build:
                        tool.check_m1_run(directory, report, "fixture")
                    else:
                        with self.assertRaises(ValueError) as rejected:
                            tool.check_m1_run(directory, report, "fixture")
                        # Only inside_run compares the run directory with the calling suite's own run root.
                        message = str(rejected.exception)
                        self.assertEqual(message, "unexpected evidence source path")
                        self.assertNotIn(str(directory), message)
                        self.assertNotIn(str(build / "run"), message)

    def write_stream_hashes(self, directory, report):
        (directory / "result.json").write_text(json.dumps(report))
        hashes = {p.stem + "_sha256": capture.sha256(p)
                  for p in (directory / "serial.txt", directory / "stderr.txt", directory / "result.json")}
        (directory / "stream-hashes.json").write_text(json.dumps(hashes))
        return hashes

    def test_m1_raw_streams_require_both_hashes_even_when_decoded_text_matches(self):
        directory = self.build / "run" / "m1"
        directory.mkdir(parents=True)
        report = dict(passed=True, run_directory=str(directory), source_fingerprint_version=3,
                      source_sha256="fixture", stdout="\ufffd", stderr="\ufffd", artifact_sha256={})
        for stream in ("serial", "stderr"):
            path = directory / (stream + ".txt")
            path.write_bytes(b"\xff")
        hashes = self.write_stream_hashes(directory, report)
        capture.raw_checks(directory, report, "fixture", self.build)
        for stream in ("serial", "stderr"):
            with self.subTest(stream=stream):
                incomplete = hashes.copy()
                del incomplete[stream + "_sha256"]
                (directory / "stream-hashes.json").write_text(json.dumps(incomplete))
                with self.assertRaisesRegex(ValueError, "Changed raw byte hash"):
                    capture.raw_checks(directory, report, "fixture", self.build)
                (directory / "stream-hashes.json").write_text(json.dumps(hashes))
                path = directory / (stream + ".txt")
                path.write_bytes(b"\xfe")
                with self.assertRaisesRegex(ValueError, "Changed raw byte hash"):
                    capture.raw_checks(directory, report, "fixture", self.build)
                path.write_bytes(b"\xff")

    def test_stage_references_are_bound_to_the_selected_build(self):
        from unittest.mock import Mock
        import run_m6
        import run_m6b
        import run_m6c

        stage = self.build / "run" / "stage"
        stage.mkdir(parents=True)
        volume = Mock(directory=self.build / "run" / "volume", identity="fixture")
        volume.directory.mkdir()
        volume.path = volume.directory / "volume.img"
        volume.path.write_bytes(b"synthetic volume")
        (stage / "test-disk.after.img").write_bytes(volume.path.read_bytes())
        pointer = volume.directory / "last-stage.json"
        report = dict(passed=True, case="normal", source_fingerprint_version=3,
                      source_sha256="fixture", disk_oracle={"identity": volume.identity},
                      artifact_sha256={"test-disk.after.img": capture.sha256(volume.path)})
        for runner in (run_m6, run_m6b, run_m6c):
            with self.subTest(runner=runner.__name__), patch.object(runner, "BUILD", self.build), \
                    patch.object(runner, "source_hash", return_value="fixture"):
                for legacy in (False, True):
                    report["run_directory"] = str(stage) if legacy else "run/stage"
                    report["volume_path"] = str(volume.path) if legacy else "run/volume/volume.img"
                    pointer.write_text(json.dumps({"run_directory": report["run_directory"]}))
                    (stage / "result.json").write_text(json.dumps(report))
                    self.assertEqual(runner.previous_stage(volume), stage)
                report["volume_path"] = "run/stage/test-disk.after.img"
                (stage / "result.json").write_text(json.dumps(report))
                with self.assertRaises(ValueError):
                    runner.previous_stage(volume)
                report["volume_path"] = "run/volume/volume.img"
                (stage / "result.json").write_text(json.dumps(report))
                self.assertEqual(runner.previous_stage(volume), stage)
                for wrong in ("run/../run/stage", "../build/run/stage", str(self.root)):
                    pointer.write_text(json.dumps({"run_directory": wrong}))
                    with self.assertRaises(ValueError):
                        runner.previous_stage(volume)

    def test_sibling_capture_suites_reject_links_in_their_own_build_roots(self):
        import capture_m6b
        import capture_m6c

        outside = self.root / "other.json"
        outside.write_text("{}")
        for tool, phase in ((capture_m6b, "m6b"), (capture_m6c, "m6c")):
            with self.subTest(phase=phase), patch.object(tool, "ROOT", self.root), \
                    patch.object(tool, "BUILD", self.build), patch.object(tool, "source_hash", return_value="fixture"):
                suite = self.build / f"{phase}-test-results.json"
                suite.symlink_to(outside)
                with self.assertRaisesRegex(ValueError, "evidence source"):
                    tool.capture()
                self.assertFalse(tool.archive_destination().exists())

    def test_suite_and_guest_reports_refuse_source_links(self):
        self.write_fixture('.stderr.txt')
        suite = self.build / "m6-test-results.json"
        outside = self.root / "other.json"
        suite.rename(outside)
        suite.symlink_to(outside)
        with self.assertRaisesRegex(ValueError, "evidence source"):
            self.run_capture()
        suite.unlink()
        run = self.build / "run" / "sample"
        run.mkdir(parents=True)
        (run / "result.json").symlink_to(outside)
        data = json.loads(outside.read_text())
        data["results"][0]["evidence"] = str(run)
        suite.write_text(json.dumps(data))
        with self.assertRaisesRegex(ValueError, "evidence source"):
            self.run_capture()
        self.assertFalse((self.root / "docs/verification/m6a").exists())

    def test_rejected_log_leaves_existing_publication_unchanged(self):
        self.write_fixture('.stderr.txt')
        destination = self.root / 'docs/verification/m6a'
        destination.mkdir(parents=True)
        prior = destination / (self.stem + '.stderr.txt')
        prior.write_text('published')
        with patch.object(capture, 'scrub_tree', side_effect=ValueError("rejected")):
            with self.assertRaisesRegex(ValueError, "rejected"):
                self.run_capture()
        self.assertEqual(list(destination.iterdir()), [prior])
        self.assertEqual(prior.read_text(), 'published')

    def test_stdout_and_stderr_evidence_reject_failed_host_commands(self):
        for suffix in ('.stdout.txt', '.stderr.txt'):
            with self.subTest(evidence=suffix):
                self.write_fixture(suffix, returncode=1)
                with self.assertRaisesRegex(ValueError, 'Failed host command'):
                    self.run_capture()

    def test_stderr_evidence_requires_metadata_and_stdout_members(self):
        for missing in ('.json', '.stdout.txt'):
            with self.subTest(missing=missing):
                self.write_fixture('.stderr.txt')
                (self.logs / (self.stem + missing)).unlink()
                with self.assertRaises(FileNotFoundError):
                    self.run_capture()


class UserArtifactEvidenceProducer(unittest.TestCase):
    def test_user_artifact_group_points_to_the_result_on_stderr(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            build = root / 'build'
            logs = build / 'logs'
            logs.mkdir(parents=True)

            def command_double(args, stem):
                (logs / (stem + '.stdout.txt')).write_text('')
                (logs / (stem + '.stderr.txt')).write_text('Synthetic unittest result fixture.\n')

            stop = RuntimeError('synthetic stop before any guest execution')
            with patch.object(gate, 'BUILD', build), \
                    patch.object(gate, 'source_hash', return_value='synthetic-source'), \
                    patch.object(gate, 'run_logged', side_effect=command_double), \
                    patch.object(gate, 'build'), \
                    patch.object(gate, 'run_m6', side_effect=stop), \
                    self.assertRaises(RuntimeError) as raised:
                gate.test_m6()
            self.assertIs(raised.exception, stop)
            suite = json.loads((build / 'm6-test-results.json').read_text())
            group = next(group for group in suite['results'] if group['name'] == 'm6-user-artifact-tests')
            self.assertEqual(group['requirements'], ['M6A-USER-ELF'])
            self.assertEqual(group['evidence'], 'logs/m6a-user-artifact-tests.stderr.txt')
            self.assertEqual((build / group['evidence']).read_text(), 'Synthetic unittest result fixture.\n')


if __name__ == '__main__':
    unittest.main()
