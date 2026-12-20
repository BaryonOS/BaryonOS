"""Generate original, deterministic data, once. Never open an input for writing again."""
from pathlib import Path
import struct,zlib,random
def png(width,height):
    # This is a byte-level decoder fixture with deliberately incompressible pixels.
    rng=random.Random(741)
    c=zlib.compressobj(6)
    def chunk(t,x):return struct.pack('>I',len(x))+t+x+struct.pack('>I',zlib.crc32(t+x))
    pixels=b''.join(c.compress(b'\0'+rng.randbytes(width*3)) for _ in range(height))+c.flush()
    return b'\x89PNG\r\n\x1a\n'+chunk(b'IHDR',struct.pack('>IIBBBBB',width,height,8,2,0,0,0))+chunk(b'IDAT',pixels)+chunk(b'IEND',b'')
def table(n,new):
    # CBOR array of [row, value], both canonical unsigned values 256..65535.
    return b'\x99'+struct.pack('>H',n)+b''.join(struct.pack('>BBHBH',0x82,25,i+256,25,1967+i+(new and i==5)) for i in range(n))
def put(p,b):
    with p.open('xb') as f:f.write(b)
def create(p,small):
    p.mkdir()
    r=random.Random(903)
    with (p/'report.md').open('xb') as f:
        f.write(b'# Veldlab\n\nBYUF-private-control-sample\n\n')
        for i in range(10 if small else 210000):
            f.write(f'| Meetpunt {i:06} | zone {r.randrange(50):02} | materiaal {r.randrange(300):03} | waarde {r.randrange(100000):05} | controle {i%7} |\n'.encode())
    put(p/'image.png',png(24,24) if small else png(4096,3584))
    put(p/'table.cbor',table(256 if small else 1024,False))
    put(p.parent/(p.name+'-edit.cbor'),table(256 if small else 1024,True))
    # The summary indexes only the immutable title and part types, never row values.
    put(p/'index.tsv',b'veldlab\treport.md\ttable.cbor\timage.png\n')
    print(p,sum(x.stat().st_size for x in p.iterdir()))
if __name__=='__main__':
    create(Path('inputs/small'),True)
    create(Path('inputs/large'),False)
