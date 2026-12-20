"""Portable synthetic capture-validator regressions; no guest execution/evidence.

Requirements: bind distinct host requirements to their actual command contracts,
and require every fixed guest artifact before validating any claimed hashes.
All inputs live in a fresh temporary directory; no previous VM run is needed.
"""
import hashlib
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'tools'))
import capture_m6c as capture
import test_m6c as gate


HOST_CONTRACTS = {
    'strict-development-inventory': ('m6c-preflight', 'python',
        ['-B', 'tools/preflight.py', '--strict']),
    'catalog-core-and-wire-host-tests': ('m6c-host-tests', 'cargo',
        ['+1.100.0', 'test', '--locked', '--offline', '-p', 'catalog-core']),
    'external-oracle-and-crash-harness-tests': ('m6c-harness-tests', 'python',
        ['-B', '-m', 'unittest', 'discover', '-s', 'tests', '-p', 'test_m6c_*.py']),
}
M1_KEYS = {'esp/EFI/BOOT/BOOTX64.EFI', 'esp/kernel.elf', 'OVMF_CODE.fd', 'OVMF_VARS.template.fd'}
M6C_KEYS = M1_KEYS | {'OVMF_VARS.fd', 'test-disk.before.img', 'test-disk.after.img',
                      'build-manifest.json', 'volume-manifest.json'}


class HostEvidenceBinding(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve()
        self.build = self.root/'build'
        self.logs = self.build/'logs'
        self.logs.mkdir(parents=True)
        self.executables = {'python': str(self.root/'tool-bin/python'),
                            'cargo': str(self.root/'tool-bin/cargo')}
        for name, value in (('ROOT', self.root), ('BUILD', self.build)):
            patcher = patch.object(capture, name, value)
            patcher.start()
            self.addCleanup(patcher.stop)
        # These are command-resolution doubles, not installed test tools. No
        # subprocess is executed and the fixture does not need Rust or QEMU.
        patcher = patch.object(capture, 'environment', return_value={'PATH': 'synthetic-tool-path'})
        patcher.start()
        self.addCleanup(patcher.stop)
        patcher = patch.object(capture.shutil, 'which', side_effect=lambda name, path:
            self.executables['python' if name == sys.executable else 'cargo'])
        patcher.start()
        self.addCleanup(patcher.stop)
        for name in HOST_CONTRACTS:
            self.write_host(name)

    def files(self, name):
        stem = HOST_CONTRACTS[name][0]
        return tuple(self.logs/(stem+suffix) for suffix in ('.stdout.txt', '.json', '.stderr.txt'))

    def write_host(self, name, metadata=None):
        _, program, arguments = HOST_CONTRACTS[name]
        stdout, meta, stderr = self.files(name)
        stdout.write_text('Synthetic host-validator fixture; not executed test output.\n', encoding='utf-8')
        stderr.write_text('', encoding='utf-8')
        if metadata is None:
            metadata = {'command': [self.executables[program], *arguments],
                        'cwd': str(self.root), 'returncode': 0}
        meta.write_text(json.dumps(metadata), encoding='utf-8')

    def hashes(self, name):
        return {path.name: hashlib.sha256(path.read_bytes()).hexdigest()
                for path in self.files(name)}

    def completed_synthetic_suite(self):
        """Only host-log binding is real here; all guest records are doubles."""
        groups = []
        for name, case, parent in capture.required_groups():
            group = {'name': name, 'passed': True}
            if name in HOST_CONTRACTS:
                group.update(evidence=str(self.files(name)[0]), log_sha256=self.hashes(name))
            elif case is not None:
                directory = self.build/'run'/name
                directory.mkdir(parents=True, exist_ok=True)
                report = {'case': case, 'run_directory': str(directory),
                          'previous_stage': str(self.build/'run'/parent) if parent else None,
                          'artifact_sha256': {'esp/kernel.elf': '1'*64,
                                              'esp/EFI/BOOT/BOOTX64.EFI': '2'*64},
                          'disk_oracle': {'sha256_initial': ('a' if name == 'normal-a' else 'b')*64,
                                          'state': {'synthetic': True}}}
                (directory/'result.json').write_text(json.dumps(report))
                group['evidence'] = str(directory)
            else:
                evidence = self.logs/'m6c-two-image-check.json'
                pair = [str(self.build/'run'/label) for label in ('normal-a', 'normal-b')]
                evidence.write_text(json.dumps({'passed': True, 'run_directories': pair, 'checks': {
                    'same_kernel': True, 'same_loader': True,
                    'different_canary_images': True, 'same_explicit_fixture_state': True}}))
                group['evidence'] = str(evidence)
                group['log_sha256'] = {evidence.name: hashlib.sha256(evidence.read_bytes()).hexdigest()}
            groups.append(group)
        return {'status': 'completed', 'passed': True, 'source_sha256': 'synthetic-source',
                'host_test_sha256': {}, 'results': groups}

    def capture_synthetic_suite(self, suite):
        (self.build/'m6c-test-results.json').write_text(json.dumps(suite))
        with patch.object(capture, 'source_hash', return_value='synthetic-source'), \
                patch.object(capture, 'test_sources', return_value={}), \
                patch.object(capture, 'check_run'), \
                patch.object(capture, 'check_m1_run'):
            capture.capture('docs/verification/m6c')

    def test_capture_accepts_unchanged_host_logs_with_gate_hashes(self):
        suite = self.completed_synthetic_suite()
        self.capture_synthetic_suite(suite)
        destination = self.root/'docs/verification/m6c'
        for name in HOST_CONTRACTS:
            for filename, expected in self.hashes(name).items():
                self.assertEqual(hashlib.sha256((destination/filename).read_bytes()).hexdigest(), expected)

    def test_capture_binds_two_image_comparison_to_exact_bytes_path_and_runs(self):
        for defect in ('unhashed', 'extra', 'changed', 'renamed', 'swapped'):
            with self.subTest(defect=defect):
                suite = self.completed_synthetic_suite()
                group = next(g for g in suite['results'] if g['name'] == 'same-binary-two-canary-images')
                path = Path(group['evidence'])
                if defect == 'unhashed':
                    del group['log_sha256']
                elif defect == 'extra':
                    group['log_sha256']['other.json'] = '0'*64
                elif defect == 'changed':
                    path.write_bytes(path.read_bytes() + b'\n')
                elif defect == 'renamed':
                    path = path.rename(self.logs/'other.json')
                    group['evidence'] = str(path)
                    group['log_sha256'] = {path.name: hashlib.sha256(path.read_bytes()).hexdigest()}
                else:
                    saved = json.loads(path.read_bytes())
                    saved['run_directories'].reverse()
                    path.write_text(json.dumps(saved))
                    group['log_sha256'] = {path.name: hashlib.sha256(path.read_bytes()).hexdigest()}
                with patch.object(capture, '_replace_archive') as replace, \
                        self.assertRaisesRegex(ValueError, 'Two-image'):
                    self.capture_synthetic_suite(suite)
                replace.assert_not_called()

    def test_capture_rejects_each_host_log_changed_after_gate(self):
        name = 'catalog-core-and-wire-host-tests'
        for index in range(3):
            with self.subTest(member=index):
                self.write_host(name)
                suite = self.completed_synthetic_suite()
                path = self.files(name)[index]
                # Whitespace preserves JSON command/cwd/exit semantics, while
                # changing the exact bytes recorded at the end of the command.
                path.write_bytes(path.read_bytes() + b'\n ')
                with patch.object(capture, '_replace_archive') as replace, \
                        self.assertRaisesRegex(ValueError, 'Host logs changed after the gate'):
                    self.capture_synthetic_suite(suite)
                replace.assert_not_called()

    def test_capture_requires_exact_well_formed_gate_hash_map(self):
        name = 'strict-development-inventory'
        original = self.hashes(name)
        first = self.files(name)[0].name
        malformed = [None, [], {}, {**original, 'extra.txt': '0'*64},
                     {key: value for key, value in original.items() if key != first},
                     {**original, first: '0'*63}, {**original, first: 'g'*64},
                     {**original, first: 0}]
        for expected in malformed:
            with self.subTest(expected=expected):
                suite = self.completed_synthetic_suite()
                suite['results'][0]['log_sha256'] = expected
                with patch.object(capture, '_replace_archive') as replace, \
                        self.assertRaisesRegex(ValueError, 'gate-time SHA-256 hashes'):
                    self.capture_synthetic_suite(suite)
                replace.assert_not_called()
        suite = self.completed_synthetic_suite()
        del suite['results'][0]['log_sha256']
        with patch.object(capture, '_replace_archive') as replace, \
                self.assertRaisesRegex(ValueError, 'gate-time SHA-256 hashes'):
            self.capture_synthetic_suite(suite)
        replace.assert_not_called()

    def test_capture_rechecks_each_host_log_after_copy_before_archive_install(self):
        name = 'catalog-core-and-wire-host-tests'
        original_copy = capture.shutil.copy2
        destination = self.root/'docs/verification/m6c'
        destination.mkdir(parents=True)
        preserved = destination/'preserved.txt'
        preserved.write_bytes(b'existing archive remains unchanged')
        for changed in (*self.files(name), self.logs/'m6c-two-image-check.json'):
            with self.subTest(member=changed.name):
                self.write_host(name)
                suite = self.completed_synthetic_suite()

                def change_during_copy(source, target):
                    if source == changed:
                        source.write_bytes(source.read_bytes() + b'\n ')
                    return original_copy(source, target)

                with patch.object(capture.shutil, 'copy2', side_effect=change_during_copy), \
                        patch.object(capture, '_replace_archive') as replace, \
                        self.assertRaisesRegex(ValueError, 'Host logs changed while archiving'):
                    self.capture_synthetic_suite(suite)
                replace.assert_not_called()
                self.assertEqual(preserved.read_bytes(), b'existing archive remains unchanged')
                self.assertEqual(list(destination.iterdir()), [preserved])

    def test_exact_three_separate_host_contracts_are_accepted(self):
        seen = set()
        files = []
        for name in HOST_CONTRACTS:
            actual = capture.check_host_group(name, self.files(name)[0], self.hashes(name), seen)
            self.assertEqual(actual, self.files(name))
            files.extend(actual)
        self.assertEqual(len(files), 9)
        self.assertEqual(len(set(files)), 9)

    def test_preflight_cannot_replace_rust_or_python_test_log_paths(self):
        preflight = self.files('strict-development-inventory')[0]
        for name in ('catalog-core-and-wire-host-tests', 'external-oracle-and-crash-harness-tests'):
            with self.subTest(group=name), self.assertRaisesRegex(ValueError, 'fixed exact log path'):
                capture.check_host_group(name, preflight, self.hashes(name))

    def test_renaming_preflight_metadata_does_not_satisfy_test_commands(self):
        preflight = json.loads(self.files('strict-development-inventory')[1].read_text())
        for name in ('catalog-core-and-wire-host-tests', 'external-oracle-and-crash-harness-tests'):
            self.write_host(name, preflight)
            with self.subTest(group=name), self.assertRaisesRegex(ValueError, 'command/working-directory/exit'):
                capture.check_host_group(name, self.files(name)[0], self.hashes(name))

    def test_exact_argv_cwd_exit_and_timeout_are_required(self):
        name = 'catalog-core-and-wire-host-tests'
        original = json.loads(self.files(name)[1].read_text())
        mutations = [
            ('different-executable', {'command': ['other/cargo', *original['command'][1:]]}),
            ('missing-lock', {'command': [arg for arg in original['command'] if arg != '--locked']}),
            ('wrong-package', {'command': [*original['command'][:-1], 'boot-protocol']}),
            ('different-cwd', {'cwd': str(self.root/'elsewhere')}),
            ('nonzero-exit', {'returncode': 1}),
            ('missing-exit', {'returncode': None}),
            ('boolean-exit', {'returncode': False}),
            ('float-exit', {'returncode': 0.0}),
            ('timed-out', {'timed_out': True}),
        ]
        for label, change in mutations:
            self.write_host(name, {**original, **change})
            with self.subTest(mutation=label), self.assertRaisesRegex(ValueError, 'command/working-directory/exit'):
                capture.check_host_group(name, self.files(name)[0], self.hashes(name))

    def test_one_log_trio_cannot_count_twice(self):
        name = 'strict-development-inventory'
        seen = set()
        capture.check_host_group(name, self.files(name)[0], self.hashes(name), seen)
        with self.assertRaisesRegex(ValueError, 'reuse the same physical log'):
            capture.check_host_group(name, self.files(name)[0], self.hashes(name), seen)

    def test_missing_member_of_host_log_trio_is_rejected(self):
        name = 'catalog-core-and-wire-host-tests'
        expected_hashes = self.hashes(name)
        self.files(name)[2].unlink()
        with self.assertRaisesRegex(ValueError, 'separate regular files'):
            capture.check_host_group(name, self.files(name)[0], expected_hashes)

    def test_capture_rejects_substitution_before_touching_existing_archive(self):
        destination = self.root/'docs/verification/m6c'
        destination.mkdir(parents=True)
        preserved = destination/'preserved.txt'
        preserved.write_bytes(b'existing archive remains unchanged')
        groups = [{'name': name, 'passed': True, 'evidence': 'unused-later-fixture'}
                  for name, _, _ in capture.required_groups()]
        groups[0]['evidence'] = str(self.files('strict-development-inventory')[0])
        groups[0]['log_sha256'] = self.hashes('strict-development-inventory')
        groups[1]['evidence'] = groups[0]['evidence']
        groups[1]['log_sha256'] = self.hashes('catalog-core-and-wire-host-tests')
        suite = {'status': 'completed', 'passed': True, 'source_sha256': 'synthetic-source',
                 'host_test_sha256': {}, 'results': groups}
        (self.build/'m6c-test-results.json').write_text(json.dumps(suite), encoding='utf-8')
        with patch.object(capture, 'source_hash', return_value='synthetic-source'), \
                patch.object(capture, 'test_sources', return_value={}), \
                patch.object(capture, '_replace_archive') as replace, \
                self.assertRaisesRegex(ValueError, 'fixed exact log path'):
            capture.capture('docs/verification/m6c')
        replace.assert_not_called()
        self.assertEqual(preserved.read_bytes(), b'existing archive remains unchanged')
        self.assertEqual(list(destination.iterdir()), [preserved])


class GateTimeHostLogBinding(unittest.TestCase):
    def test_each_completed_host_command_is_hashed_before_next_gate_step(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            build = root/'build'
            logs = build/'logs'
            logs.mkdir(parents=True)
            completed = []

            def verify_recorded():
                suite = json.loads((build/'m6c-test-results.json').read_text())
                self.assertEqual(len(suite['results']), len(completed))
                for group, expected in zip(suite['results'], completed):
                    self.assertIn('log_sha256', group)
                    self.assertEqual(group['log_sha256'], expected)

            def command_double(args, stem):
                verify_recorded()
                (logs/(stem+'.stdout.txt')).write_bytes(b'synthetic host stdout\r\n')
                (logs/(stem+'.stderr.txt')).write_bytes(b'synthetic host stderr\n')
                (logs/(stem+'.json')).write_text(json.dumps({'command': args, 'returncode': 0}))
                completed.append({path.name: hashlib.sha256(path.read_bytes()).hexdigest()
                                  for path in (logs/(stem+suffix)
                                               for suffix in ('.stdout.txt', '.json', '.stderr.txt'))})

            stop = RuntimeError('synthetic stop before any native build')

            def build_double(**kwargs):
                verify_recorded()
                raise stop

            with patch.object(gate, 'ROOT', root), patch.object(gate, 'BUILD', build), \
                    patch.object(gate, 'source_hash', return_value='synthetic-source'), \
                    patch.object(gate, 'test_sources', return_value={}), \
                    patch.object(gate, 'run_logged', side_effect=command_double), \
                    patch.object(gate, 'build', side_effect=build_double), \
                    patch.object(gate, 'run_m6c') as guest, \
                    self.assertRaises(RuntimeError) as raised:
                gate.test_m6c()
            self.assertIs(raised.exception, stop)
            self.assertEqual(len(completed), 3)
            guest.assert_not_called()
            verify_recorded()


class RequiredArtifactBinding(unittest.TestCase):
    def test_complete_fixed_m6c_and_m1_key_sets_are_accepted(self):
        self.assertEqual(len(M6C_KEYS), 9)
        self.assertEqual(len(M1_KEYS), 4)
        for phase, names in (('m6c', M6C_KEYS), ('m1', M1_KEYS)):
            capture.require_artifacts({'artifact_sha256': dict.fromkeys(names, '0'*64)}, phase)

    def test_each_missing_artifact_is_rejected_before_raw_hash_validation(self):
        for check, names in ((capture.check_run, M6C_KEYS), (capture.check_m1_run, M1_KEYS)):
            for missing in names:
                with self.subTest(check=check.__name__, missing=missing), \
                        patch.object(capture, 'raw_checks') as raw, \
                        self.assertRaisesRegex(ValueError, 'artifact set'):
                    check(Path('synthetic-run'), {'artifact_sha256': dict.fromkeys(names-{missing}, '0'*64)}, 'source')
                raw.assert_not_called()

    def test_empty_missing_extra_and_wrong_phase_artifact_maps_are_rejected(self):
        for phase, names in (('m6c', M6C_KEYS), ('m1', M1_KEYS)):
            wrong_phase = M1_KEYS if phase == 'm6c' else M6C_KEYS
            records = [
                {}, {'artifact_sha256': {}}, {'artifact_sha256': []},
                {'artifact_sha256': dict.fromkeys(names | {'unapproved.bin'}, '0'*64)},
                {'artifact_sha256': dict.fromkeys(wrong_phase, '0'*64)},
            ]
            for report in records:
                with self.subTest(phase=phase, report=report), self.assertRaisesRegex(ValueError, 'artifact set'):
                    capture.require_artifacts(report, phase)


class ObserverCasesInGate(unittest.TestCase):
    # Literal names (#1305): deriving them from OBSERVER_CASES would not catch a dropped entry.
    OBSERVERS = ('observer-order', 'observer-repeat-write', 'observer-repeat-flush',
                 'observer-busy', 'observer-abi', 'observer-get-abi',
                 'observer-live-order', 'observer-live-write', 'observer-live-flush')

    def test_gate_runs_each_observer_case_in_the_captured_group_order(self):
        calls = []

        def command_double(args, stem):
            for suffix in ('.stdout.txt', '.json', '.stderr.txt'):
                (build/'logs'/(stem+suffix)).write_text('synthetic')

        def build_double(**kwargs):
            calls.append(('build', kwargs.get('kernel_feature')))
            return {'kernel': {'sha256': 'k'}, 'loader': {'sha256': 'l'}}

        def guest_double(case, label, volume=None):
            calls.append(('guest', case))
            result = dict(passed=True, source_sha256='synthetic-source', run_directory='run-'+label,
                          volume_path='volume', previous_stage=volume,
                          disk_oracle=dict(identity='identity', sha256_initial=label, state='state'),
                          artifact_sha256={'test-disk.before.img': 'disk', 'test-disk.after.img': 'disk',
                                           'esp/kernel.elf': 'k', 'esp/EFI/BOOT/BOOTX64.EFI': 'l'})
            return result, result['run_directory']

        with tempfile.TemporaryDirectory() as temporary:
            build = Path(temporary)
            (build/'logs').mkdir()
            with patch.object(gate, 'BUILD', build), \
                    patch.object(gate, 'source_hash', return_value='synthetic-source'), \
                    patch.object(gate, 'test_sources', return_value={}), \
                    patch.object(gate, 'run_logged', side_effect=command_double), \
                    patch.object(gate, 'build', side_effect=build_double), \
                    patch.object(gate, 'run_m6c', side_effect=guest_double), \
                    patch.object(gate, 'run_guest', return_value=dict(
                        passed=True, source_sha256='synthetic-source', run_directory='run-m1')):
                gate.test_m6c()
            suite = json.loads((build/'m6c-test-results.json').read_text())
        self.assertEqual(suite['status'], 'completed')
        self.assertEqual(suite['results'][0]['evidence'], 'logs/m6c-preflight.stdout.txt')
        self.assertTrue(all(not Path(item['evidence']).is_absolute() for item in suite['results']))
        self.assertEqual([group['name'] for group in suite['results']],
                         [name for name, _, _ in capture.required_groups()])
        for case in self.OBSERVERS:
            with self.subTest(case=case):
                self.assertIn(('guest', case), calls)
                at = calls.index(('guest', case))
                self.assertEqual(calls[at-1], ('build', 'test-m6c-'+case))


if __name__ == '__main__':
    unittest.main()
