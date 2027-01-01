"""Checks the supplied files and the timing: python3 -B check.py   (needs NumPy and SciPy)

These are signal checks. They say nothing about how a sound is liked or recognised.
"""
import hashlib
import json
from pathlib import Path

import numpy as np
from scipy.signal import stft

ROOT = Path(__file__).resolve().parents[1]
FIXED = {'@start': [.002, .482, .962, 1.282], '@message': [0, .24, .4], '@done': [0, .16]}
GLIDES = {'V', 'S', 'Up', 'Dn', 'O'}  # no sharp attack, or too soft to measure under another hit

events = json.loads((ROOT / 'events.json').read_text())
source = json.loads((ROOT / 'src/events.source.json').read_text())
assert [{k: e[k] for k in s} for e, s in zip(events, source, strict=True)] == source
assert len({e['id'] for e in events}) == len({e['score'] for e in events}) == len(events)
assert {p.name for p in (ROOT / 'pcm').iterdir()} == {e['id'] + '.s16le' for e in events}
late = {}
for e in events:
    data = (ROOT / e['asset']).read_bytes()
    assert hashlib.sha256(data).hexdigest() == e['pcm_sha256'], e['id']
    assert e['frames'] + e['pad'] == e['periods'] * 480 and len(data) == e['periods'] * 1920 and not any(data[e['frames'] * 4:])
    x = np.frombuffer(data, '<i2').reshape(-1, 2).mean(1) / 32768 * 10 ** ((-20 - e['target']) / 20)
    _, t, z = stft(np.r_[np.zeros(960), x, np.zeros(4800)], 48000, nperseg=480, noverlap=432, boundary=None)
    rise = np.maximum(np.diff(np.log1p(3e4 * abs(z)), axis=1), 0).sum(0)
    t = t[1:] - .02
    hits = FIXED.get(e['score']) or [float(h.split()[0]) * .08 for h in e['score'].split(';') if h.split()[1] not in GLIDES]
    for h in hits:
        near = np.flatnonzero(abs(t - h) < .03)
        late[e['id']] = max(late.get(e['id'], 0), abs(t[near[rise[near].argmax()]] - h) * 1000)
print(len(events), 'files match; attacks more than 5 ms from the grid:', {k: round(float(v)) for k, v in late.items() if v > 5})
