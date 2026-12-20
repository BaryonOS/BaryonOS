"""Verify the additional binary-specific diagnostics after the normal OS gate."""
import json,re,sys,struct
from pathlib import Path
if not __debug__:raise SystemExit('disable Python optimization')
run=Path(sys.argv[1])
raw=json.loads((run/'result.json').read_text())
assert raw['raw_qemu_exit']==33 and raw['passed'] is True
lines=(run/'serial.txt').read_text().splitlines()
obs=[s for s in lines if s.startswith('BYUF:')]
fields={}
for s in obs:
    key,value=re.fullmatch(r'BYUF:([A-Z_]+):([0-9]{20})',s).groups()
    assert key not in fields
    fields[key]=int(value)
source=Path('inputs/small/table.cbor').read_bytes()
count=int.from_bytes(source[1:3],'big')
values=[p[-1] for p in struct.iter_unpack('>BBHBH',source[3:])]
assert count==len(values)
assert fields['FILE_BYTES']==10240<=64896
assert fields['READ_BYTES']==3072 and fields['TABLE_BYTES']==len(source)
assert fields['ROWS_CHECKED']==count and fields['TABLE_SUM']==sum(values)
assert fields['BATCH_READS']==64 and fields['WRONG_KEY_REJECTED']==1
assert fields['ARENA_PEAK']>0 and 'SYSTEM:IMAGES:PASS' in lines and 'M1:PASS' in lines
assert lines.index(obs[-1])<lines.index('SYSTEM:IMAGES:PASS')
print('\n'.join(obs))
print('raw exit',raw['raw_qemu_exit'],'total elapsed s',raw['duration_s'])
