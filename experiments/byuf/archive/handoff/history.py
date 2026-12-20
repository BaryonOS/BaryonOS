"""Synthetic version cost, review decisions and held-copy tests. No network."""
import hashlib
from pathlib import Path
import struct
import itertools

def review(proposals):
    choices=set()
    for base,key,val in proposals:
        if base!=7 or key not in ('unit','total'):
            raise ValueError('incompatible base or key')
        choices.add((key,val))
    return sorted(choices),False

def offline():
    x,y,z=(7,'total',26),(7,'total',30),(7,'unit','boxes')
    for seq in itertools.permutations([x,y,x]):
        assert review(seq)==([('total',26),('total',30)],False)
    for seq in ((z,y),(y,z)):
        assert review(seq)==([('total',30),('unit','boxes')],False)
    try:review([(8,'total',26)])
    except ValueError:pass
    else:raise AssertionError
    print('OfflineDecisions two values retained, no automatic issue, stale base refused')

def history(all_pages):
    source=[bytes([i])*65536 for i in range(16)]
    pool=source[:]
    indexes=list(range(16))
    references=[]
    originals=[]
    for step in range(101):
        if step:
            for i in (range(16) if all_pages else [step%16]):
                old=source[i]
                replacement=bytes([step])*65536 if all_pages else old[:step]+bytes([255])+old[step+1:]
                source[i]=replacement
                indexes[i]=len(pool)
                pool.append(replacement)
        references.append(struct.pack("<16I",*indexes))
        originals.append(hashlib.sha256(b''.join(source)).digest())
    def restore(step):
        parts=[pool[i] for i in struct.unpack("<16I",references[step])]
        if None in parts:return None
        raw=b''.join(parts)
        return raw if hashlib.sha256(raw).digest()==originals[step] else None
    target=[bytes([i])*65536 for i in range(16)]
    for step in range(101):
        if step:
            if all_pages:target=[bytes([step])*65536 for _ in range(16)]
            else:
                i=step%16
                patch=bytearray(target[i])
                patch[step]=255
                target[i]=bytes(patch)
        assert restore(step)==b''.join(target)
    tables=sum(map(len,references))
    payload=sum(map(len,pool))
    print("history", "full" if all_pages else "sparse", "101 matches",101*16*65536,payload,tables,payload+tables)
    held=bytes(bytearray(pool[-1]))
    for broken in [None,held[:-1]+bytes([held[-1]^1])]:
        pool[-1]=broken
        assert restore(100) is None and restore(99) is not None
        pool[-1]=held
        assert restore(100)==b''.join(target)
    print("DamageAndRecovery missing and changed refused, exact held copy restored")

if __name__=="__main__":
    if not __debug__:raise SystemExit("Require assertions")
    plain=Path(__file__).with_name('reading.txt').read_text(encoding="utf-8")
    assert plain=="Count: 26 units.\n"
    offline()
    history(False)
    history(True)
