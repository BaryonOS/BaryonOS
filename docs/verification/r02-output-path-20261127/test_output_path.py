#!/usr/bin/env python3
"""Exercise the diagnostic runner's output location without a QEMU build."""
import os
from pathlib import Path
import subprocess
import tempfile

runner = Path(__file__).resolve().parents[1] / 'r02-repaint-tick-split-20261127' / 'run.sh'
with tempfile.TemporaryDirectory(prefix='r02 output ') as tmp:
    root = Path(tmp)
    scratch = root / 'scratch with spaces'
    worktrees = root / 'worktrees with spaces'
    (scratch / 'diag-tick/src').mkdir(parents=True)
    (worktrees / 'r-tick').mkdir(parents=True)
    bindir = root / 'bin'
    bindir.mkdir()
    for name in ('git', 'python3'):
        stub = bindir / name
        stub.write_text('#!/bin/sh\nprintf "stub %s\\n" "$*"\n')
        stub.chmod(0o755)
    for output_name in ('relative evidence/output', 'relative evidence/newline\n'):
        env = dict(os.environ, R02_SCRATCH=str(scratch), R02_WORKTREES=str(worktrees), PATH=str(bindir) + os.pathsep + os.environ['PATH'],
                   R02_OUTPUT_DIR=output_name, BUILD_ONLY='1')
        result = subprocess.run(['bash', str(runner)], cwd=root, env=env, capture_output=True, text=True)
        assert result.returncode == 0, (result.returncode, result.stdout, result.stderr)
        output = root / output_name
        for name in ('meta.txt', 'build-D.log', 'build-M.log'):
            assert (output / name).is_file(), (output_name, name)
        assert 'build-only' in (output / 'meta.txt').read_text()
print('relative output paths with spaces and trailing newline: PASS')
