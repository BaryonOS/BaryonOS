"""Independent data-redundancy exercise, fixed 4 data + 2 recovery symbols.
RFC 5510 section 8, m=8. No protocol framing or unknown-error correction."""
from pathlib import Path
from itertools import combinations
def mul(x,y):
    result=0
    while y:
        if y&1:result^=x
        x<<=1
        if x>=256:x^=0x11d
        y>>=1
    return result
def coeff(points,index,at):
    top=bottom=1
    for other in points:
        if other!=index:
            top=mul(top,at^other)
            bottom=mul(bottom,index^other)
    return next(z for z in range(256) if mul(z,bottom)==top)
x=[1,2,4,8,16,32]
def rebuild(have):
    if len(have)<4:return None
    ids=sorted(have)[:4]
    points=[x[i] for i in ids]
    def produce(target):
        acc=bytearray(len(have[ids[0]]))
        for i in ids:
            w=coeff(points,x[i],x[target])
            for j,b in enumerate(have[i]):acc[j]^=mul(w,b)
        return bytes(acc)
    return [have[i] if i in have else produce(i) for i in range(6)]
# Check the interpolator against four independent data sequences with known values.
def samples(v):
    return bytes([1,v,mul(v,v),mul(mul(v,v),v)])
assert rebuild({i:samples(x[i]) for i in range(4)})==list(map(samples,x))
for name in ['count','briefing','locked']:
    data=(Path(__file__).resolve().parents[1]/'prototype/baryon-format/fixtures/editions'/(name+'.byuf')).read_bytes()
    k=(len(data)+3)//4
    padded=data.ljust(4*k,b'\0')
    all_parts=rebuild({i:padded[i*k:(i+1)*k] for i in range(4)})
    for missing in range(1,4):
        count=0
        for indices in combinations(range(6),missing):
            result=rebuild({i:part for i,part in enumerate(all_parts) if i not in indices})
            if missing>2:assert result is None
            else:
                assert result==all_parts and b''.join(result[:4])[:len(data)]==data
            count+=1
        print(name,len(data),'stored payload',6*k,'omitted',missing,'cases',count,'verified' if missing<=2 else 'refused')
