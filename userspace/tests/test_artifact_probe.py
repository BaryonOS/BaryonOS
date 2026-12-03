#!/usr/bin/env python3
"""L01 S1 artifact probe layout checks; does not execute the probe or the kernel."""
from __future__ import annotations

import argparse
import importlib.util
import shutil
import subprocess
from pathlib import Path
import sys
import unittest

sys.dont_write_bytecode = True
ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / 'tools'))
spec = importlib.util.spec_from_file_location('artifact_build_inspector', ROOT / 'tools/build_users.py')
if spec is None or spec.loader is None:
    raise ImportError('cannot load tools/build_users.py')
inspector = importlib.util.module_from_spec(spec)
spec.loader.exec_module(inspector)
DATA, GUARD = 0x40010000, 0x40023000


def exact_artifact_probe(path):
    """The kernel script depends on these addresses: DATA command page, 18 RW
    buffer pages ending at the guard, and one read-only, non-executable guard page
    (the 17th page of the refused unaligned 64 KiB read)."""
    plan = inspector.inspect_user(path)
    if plan['entry'] != 0x40000000 or len(plan['segments']) != 3:
        raise ValueError('artifact probe entry/segment count')
    text, data, guard = plan['segments']
    if not (text['address'] == 0x40000000 and text['flags'] == 5 and 0 < text['memsz'] <= 0x10000
            and data['address'] == DATA and data['flags'] == 6 and data['filesz'] == 0x1000
            and data['address'] + data['memsz'] == GUARD
            and guard['address'] == GUARD and guard['flags'] == 4 and guard['memsz'] == 0x1000):
        raise ValueError('artifact probe private memory ABI')
    return plan


class ArtifactProbe(unittest.TestCase):
    def test_layout_matches_the_kernel_script(self):
        plan = exact_artifact_probe(ELF)
        text, data, guard = plan['segments']
        # An unaligned 64 KiB range from 0x40013001 ends exactly on the guard page.
        self.assertEqual((0x40013001 + 65536 - 1) & ~0xfff, GUARD)
        # The good unaligned read at 0x40012001 stays in writable pages (17 of them).
        last = 0x40012001 + 65536 - 1
        self.assertLess(last, GUARD)
        self.assertEqual((last >> 12) - (0x40012001 >> 12) + 1, 17)
        self.assertFalse(guard['flags'] & 1 or guard['flags'] & 2)
        self.assertFalse(data['flags'] & 1)

    def test_probe_uses_only_the_int_0x80_gate(self):
        raw = ELF.read_bytes()
        text = inspector.inspect_user(ELF)['segments'][0]
        code = raw[text['offset']:text['offset'] + text['filesz']]
        self.assertIn(b'\xcd\x80', code)
        objdump = shutil.which('objdump')
        if objdump is None:
            self.skipTest('objdump unavailable; byte search alone would be ambiguous')
        listing = subprocess.run([objdump, '-d', '-M', 'intel', str(ELF)], capture_output=True,
                                 text=True, check=True).stdout
        mnemonics = {line.split('\t')[2].split()[0] for line in listing.splitlines()
                     if line.count('\t') >= 2 and line.split('\t')[2].strip()}
        self.assertFalse({'syscall', 'sysenter'} & mnemonics)

    def test_probe_holds_no_digest_it_could_submit(self):
        # R3a: the verifier hashes; neither generation's digest nor a FIPS
        # known answer is a constant the probe could replay to 0xA1.
        import run_ai_artifact
        raw = ELF.read_bytes()
        known = [*run_ai_artifact.generation_digests(), run_ai_artifact.reference_digest(),
                 'e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855',
                 'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad']
        for digest in known:
            self.assertNotIn(bytes.fromhex(digest), raw)
            self.assertNotIn(digest.encode(), raw)

    def test_source_keeps_the_kernel_canary(self):
        source = (ROOT / 'userspace/artifact_probe.rs').read_text()
        self.assertNotIn('wr(16', source)
        self.assertIn('0x9E37_79B9_7F4A_7C15', source)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--elf', type=Path, default=ROOT / 'build/users/artifact_probe.elf')
    arguments, rest = parser.parse_known_args()
    ELF = arguments.elf.resolve(strict=True)
    unittest.main(argv=[sys.argv[0], *rest], verbosity=2)
