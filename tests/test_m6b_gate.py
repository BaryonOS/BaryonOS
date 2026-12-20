"""M6b cleanup contract with doubles; these tests build and boot no artifacts."""
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'tools'))
import capture_m6b as capture
import test_m6b as gate


class FailedGateRestoration(unittest.TestCase):
    def test_restore_preserves_original_error_and_failed_suite(self):
        for restore_error in (None, RuntimeError('synthetic restore failure')):
            with self.subTest(restore_error=restore_error), tempfile.TemporaryDirectory() as temporary:
                build = Path(temporary)
                original = RuntimeError('synthetic gate failure')

                def restore():
                    # A failed result must already be durable before cleanup starts.
                    failed = json.loads((build/'m6b-test-results.json').read_text())
                    self.assertEqual(failed['status'], 'failed')
                    self.assertFalse(failed['passed'])
                    if restore_error:
                        raise restore_error

                with patch.object(gate, 'BUILD', build), \
                        patch.object(gate, 'source_hash', return_value='synthetic-source'), \
                        patch.object(gate, 'test_sources', return_value={}), \
                        patch.object(gate, 'run_logged', side_effect=original), \
                        patch.object(gate, 'build', side_effect=restore) as builder, \
                        patch.object(gate, 'run_m6b') as guest, \
                        self.assertRaises(RuntimeError) as raised:
                    gate.test_m6b()

                self.assertIs(raised.exception, original)
                builder.assert_called_once_with()
                guest.assert_not_called()
                suite = json.loads((build/'m6b-test-results.json').read_text())
                self.assertEqual(suite['error'], str(original))
                self.assertEqual(suite['status'], 'failed')
                self.assertFalse(suite['passed'])
                self.assertIn('finished_utc', suite)
                if restore_error:
                    self.assertEqual(suite['restore_error'], str(restore_error))
                else:
                    self.assertNotIn('restore_error', suite)


class ObserverCasesInGate(unittest.TestCase):
    # Literal names (#1305): deriving them from OBSERVER_CASES would not catch a dropped entry.
    OBSERVERS = ('observer-order', 'observer-repeat-write', 'observer-repeat-flush',
                 'observer-busy', 'observer-abi', 'observer-get-abi',
                 'observer-live-order', 'observer-live-write', 'observer-live-flush')

    def test_gate_runs_each_observer_case_in_the_captured_group_order(self):
        calls = []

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
            with patch.object(gate, 'BUILD', build), \
                    patch.object(gate, 'source_hash', return_value='synthetic-source'), \
                    patch.object(gate, 'test_sources', return_value={}), \
                    patch.object(gate, 'run_logged'), \
                    patch.object(gate, 'build', side_effect=build_double), \
                    patch.object(gate, 'run_m6b', side_effect=guest_double), \
                    patch.object(gate, 'run_guest', return_value=dict(
                        passed=True, source_sha256='synthetic-source', run_directory='run-m1')):
                gate.test_m6b()
            suite = json.loads((build/'m6b-test-results.json').read_text())
        self.assertEqual(suite['status'], 'completed')
        self.assertEqual(suite['results'][0]['evidence'], 'logs/m6b-preflight.stdout.txt')
        self.assertTrue(all(not Path(item['evidence']).is_absolute() for item in suite['results']))
        self.assertEqual([group['name'] for group in suite['results']],
                         [name for name, _, _ in capture.required_groups()])
        for case in self.OBSERVERS:
            with self.subTest(case=case):
                self.assertIn(('guest', case), calls)
                at = calls.index(('guest', case))
                self.assertEqual(calls[at-1], ('build', 'test-m6b-'+case))


if __name__ == '__main__':
    unittest.main()
