"""Checks the supplied files: python3 -B check.py   (needs NumPy and SciPy)

These are signal checks. They say nothing about how a sound is liked or recognised.
"""
import hashlib
import json
from pathlib import Path

import numpy as np
from scipy.signal import stft

from sounds import LOOPS, PERIOD, SOUNDS, SR, kmax

if not __debug__:
    raise SystemExit('run this check without -O')
ROOT = Path(__file__).resolve().parents[1]
START = (0, .48, .96, 1.28)  # the three balls and the triangle

events = json.loads((ROOT / 'events.json').read_text())
source = json.loads((ROOT / 'src/events.source.json').read_text())
assert [{k: e[k] for k in s} for e, s in zip(events, source, strict=True)] == source
assert len({e['id'] for e in events}) == len(events)
assert {e['sound'] for e in events} == set(SOUNDS) == {p.stem if p.suffix == '.s16le' else p.name for p in (ROOT / 'pcm').iterdir()}
assert {e['sound'] for e in events if 'loop_ms' in e} == LOOPS
samples = json.loads((ROOT / 'src/samples/sources.json').read_text())['files']
assert {f['file'] for f in samples} == {p.name for p in (ROOT / 'src/samples').glob('*.wav')}
assert all(hashlib.sha256((ROOT / 'src/samples' / f['file']).read_bytes()).hexdigest() == f['sha256'] for f in samples)
measured = ('sound', 'asset', 'pcm_sha256', 'frames', 'pad', 'periods', 'ms', 'target', 'loop_ms')
by_sound = {e['sound']: e for e in events}
for e in events:
    assert all(e.get(k) == by_sound[e['sound']].get(k) for k in measured), (e['id'], 'differs from the other events with this sound')
for e in by_sound.values():
    data = (ROOT / e['asset']).read_bytes()
    assert hashlib.sha256(data).hexdigest() == e['pcm_sha256'], e['sound']
    assert e['frames'] + e['pad'] == e['periods'] * PERIOD and len(data) == e['periods'] * PERIOD * 4 and not any(data[e['frames'] * 4:]), e['sound']
    x = np.frombuffer(data, '<i2').reshape(-1, 2) / 32768
    assert abs(kmax(x) - SOUNDS[e['sound']][1]) < .5, (e['sound'], kmax(x))
    assert abs(x).max() < .9, e['sound']
    if e['sound'] in LOOPS:
        assert e['pad'] == 0 and e['loop_ms'] * SR // 1000 == e['frames'], e['sound']
        assert abs(np.r_[x[:1], x[-48:]]).max() < 1e-4, (e['sound'], 'clicks where it repeats')
    if e['sound'] == 'startup':
        _, t, z = stft(np.r_[np.zeros(960), x.mean(1)], SR, nperseg=480, noverlap=432, boundary=None)
        rise = np.maximum(np.diff(np.log1p(3e4 * abs(z)), axis=1), 0).sum(0); t = t[1:] - .02
        for h in START:
            near = np.flatnonzero(abs(t - h) < .03)
            assert abs(t[near[rise[near].argmax()]] - h) < .008, ('startup', h)
print(len(events), 'events and', len(SOUNDS), 'sounds match')
