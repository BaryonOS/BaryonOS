"""Synthetic member-access experiment for CPython 3.14 on the host."""
import io,json,random,struct,time,zipfile
from compression import zstd
from pathlib import Path
from xml.etree import ElementTree as ET
import sys
if not __debug__:raise SystemExit("Enable assertions")
K=1024
N=8192*K
R=64

class Counter(io.BytesIO):
    def reset(self):
        self.ranges=[]
    def read(self,n=-1):
        start=self.tell()
        data=super().read(n)
        if data:self.ranges.append((start,start+len(data)))
        return data
    @property
    def requested(self):
        return sum(b-a for a,b in self.ranges)

def payload(data,info):
    h=info.header_offset
    start=h+30+sum(struct.unpack_from('<HH',data,h+26))
    return start,start+info.compress_size

def touched(data,z,reader):
    names=[]
    for info in z.infolist():
        a,b=payload(data,info)
        if any(start<b and a<stop for start,stop in reader.ranges):
            names.append(info.filename)
    return names

def archive(pairs):
    f=io.BytesIO()
    with zipfile.ZipFile(f,'w') as z:
        for name,value in pairs:
            info=zipfile.ZipInfo(name,(2026,12,20,0,0,0))
            z.writestr(info,value,compress_type=zipfile.ZIP_ZSTANDARD,compresslevel=3)
    return f.getvalue()

def doc(data):
    stream=Counter(data)
    stream.reset()
    with zipfile.ZipFile(stream) as z:
        name='word/comments.xml'
        values=ET.fromstring(z.read(name))
        assert ''.join(values.itertext()).strip()=='Confirm the tide window.'
        hits=touched(data,z,stream)
        print('package bytes',len(data),'requested',stream.requested,'parts',len(z.namelist()),'payloads',hits)
        assert hits==[name]

def bench(label,data,block):
    size=block*K
    packed=archive((str(i//size),data[i:i+size]) for i in range(0,N,size)) if size else data
    stream=Counter(packed)
    stream.reset()
    z=zipfile.ZipFile(stream) if size else None
    def read(where):
        if not size:
            stream.seek(where)
            return stream.read(R)
        idx,offset=divmod(where,size)
        return z.read(str(idx))[offset:offset+R]
    where=3*N//4
    assert read(where)==data[where:where+R]
    first=stream.requested
    if z:assert touched(packed,z,stream)==[str(where//size)]
    rng=random.Random(236)
    times=[]
    warm=[]
    for i in range(30):
        where=R*rng.randrange(N//R)
        stream.reset()
        t=time.perf_counter_ns()
        actual=read(where)
        times.append((time.perf_counter_ns()-t)/1000)
        warm.append(stream.requested)
        assert actual==data[where:where+R]
        if z:assert touched(packed,z,stream)==[str(where//size)]
    stream.reset()
    t=time.perf_counter_ns()
    if z:restored=b''.join(z.read(n) for n in z.namelist())
    else:
        stream.seek(0)
        restored=stream.read()
    full=(time.perf_counter_ns()-t)/1e6
    assert restored==data
    if z:z.close()
    print(label,block,len(packed),first,sorted(warm)[14],size or R,
          round(sorted(times)[14],2),round(sorted(times)[28],2),round(full,3))

def scopes():
    values={"text":b"Public count 26","private":b"PRIVATE-ATTACHMENT"}
    reads=[]
    def selected(role,version):
        if role!="text" or version!=7:raise PermissionError
        reads.append(role)
        return values[role]
    for args in [("private",7),("absent",7),("text",8)]:
        try:selected(*args)
        except PermissionError:pass
        else:raise AssertionError
    assert not reads
    assert selected("text",7)==b"Public count 26" and reads==["text"]
    with zipfile.ZipFile(io.BytesIO(archive(values.items()))) as z:
        assert z.read("private")==b"PRIVATE-ATTACHMENT"
    print("scope model refusals 3 payload reads",reads,"full archive exposes private data")

def repeat(piece):
    batches=[]
    for count in (10,1):
        pairs=[(str(i),piece) for i in range(count)]+[("order",json.dumps([i%count for i in range(10)]).encode())]
        data=archive(pairs)
        with zipfile.ZipFile(io.BytesIO(data)) as z:
            copies=[z.read(str(i)) for i in json.loads(z.read('order'))]
            assert copies==[piece]*10
        batches.append(len(data))
    print("ten placements separate and reused bytes",*batches)

if __name__=="__main__":
    print('zstd',zstd.zstd_version)
    doc(Path(sys.argv[1]).read_bytes() if len(sys.argv)>1 else archive([
        ('word/document.xml',b'<report>Harbour</report>'),
        ('word/comments.xml',b'<comment>Confirm the tide window.</comment>'),
        ('word/media/attachment.bin',bytes(65536)),
    ]))
    print('kind block_KiB stored_B first_B warm_p50_B decoded_B p50_us p95_us full_ms')
    for kind in ('text','noise'):
        if kind=='text':
            raw=b''.join(f"Observation {i:06d} coast station {i%23:02d} verified count {i%157:03d}".encode().ljust(63)+b'\n' for i in range(N//R))
        else:
            raw=random.Random(384).randbytes(N)
        assert len(raw)==N
        for block in (0,8192,16,64,256,1024):
            bench(kind,raw,block)
    repeat(raw[:64*K])
    scopes()
