"""Inventory validation fixtures; no security audit evidence."""
import copy
import json
from pathlib import Path
import sys
import tempfile
import unittest
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import b05_scope_check as scope


class ScopeTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.data = json.loads((scope.ROOT / scope.SCOPE).read_text())
        (self.root / scope.SCOPE).parent.mkdir(parents=True)
        for row in self.data['boundaries']:
            for key in ('files', 'tests', 'evidence'):
                for name in row[key]:
                    p = self.root / name
                    p.parent.mkdir(parents=True, exist_ok=True)
                    p.write_text('synthetic reference')

    def check(self, data=None):
        (self.root / scope.SCOPE).write_text(json.dumps(self.data if data is None else data))
        return scope.check(self.root)

    def test_complete_proposal_and_required_boundaries(self):
        result = self.check()
        self.assertEqual(result['required'], 7)
        self.assertEqual(result['boundaries'], result['required'] + result['optional'])
        required = [i for i, row in enumerate(self.data['boundaries']) if row['id'] in scope.BOUNDARIES]
        for mutate in (lambda d: d.update(status='ACCEPTED'),
                       *(lambda d, i=i: d['boundaries'].pop(i) for i in required),
                       lambda d: d['boundaries'].append(copy.deepcopy(d['boundaries'][0])),
                       lambda d: d['boundaries'][0].update(invariants=[]),
                       lambda d: d['boundaries'][0].update(tests=[]),
                       lambda d: d['boundaries'][0].update(id='unknown')):
            data = copy.deepcopy(self.data)
            mutate(data)
            with self.assertRaises(ValueError):
                self.check(data)

    def test_optional_boundaries_never_replace_required_ones(self):
        optional = [row for row in self.data['boundaries'] if row['id'] in scope.OPTIONAL_BOUNDARIES]
        self.assertEqual({row['id'] for row in optional}, scope.OPTIONAL_BOUNDARIES)
        data = copy.deepcopy(self.data)
        data['boundaries'] = [row for row in data['boundaries'] if row['id'] in scope.BOUNDARIES]
        self.assertEqual(self.check(data)['optional'], 0)
        data = copy.deepcopy(self.data)
        data['boundaries'] = [row for row in data['boundaries'] if row['id'] != 'elf-loader']
        with self.assertRaises(ValueError):
            self.check(data)

    def test_every_missing_or_escaping_reference_fails(self):
        for field in ('files', 'tests', 'evidence'):
            for name in ('missing/file', '../escape', '/etc/passwd', 'C:\\escape', 'docs//bad'):
                data = copy.deepcopy(self.data)
                data['boundaries'][0][field] = [name]
                with self.assertRaises((ValueError, OSError)):
                    self.check(data)
        with tempfile.TemporaryDirectory() as outside:
            p = Path(outside) / 'reference'
            p.write_text('outside')
            (self.root / 'docs/link').symlink_to(p)
            self.data['boundaries'][0]['evidence'] = ['docs/link']
            with self.assertRaises(ValueError):
                self.check()


if __name__ == '__main__':
    unittest.main()
