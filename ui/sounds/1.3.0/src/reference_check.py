"""Independently re-synthesise both selected recordings in disposable storage."""
import json, tempfile
from pathlib import Path
import continuum, trio
from compose import HOME, digest, REF, TONE, write
with tempfile.TemporaryDirectory(dir=HOME) as work:
    root=Path(work)
    continuum.HOME=root
    continuum.concert()
    assert digest(root/'continuum/01-08.wav')==digest(HOME/'reference/01-08.wav')==REF
    assert (root/'continuum/score.json').read_bytes()==(HOME/'reference/score.json').read_bytes()
    item=json.loads((HOME/'reference/trio.json').read_text())[0]
    assert item['id']=='01'
    write(root/'01.wav',trio.mix('01')*10**(item['trim_dB']/20),item['label'])
    assert digest(root/'01.wav')==digest(HOME/'reference/01.wav')==TONE
    print('Both selected recordings regenerated from score and instrument models, byte-identical.')
