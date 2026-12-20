"""Independent container framing check. No access to keys or content."""
import subprocess,sys
from pathlib import Path
from construct import Struct,Const,Bytes,Byte,Int64ul,Int32ul
header=Struct("magic"/Const(b"BYUF\r\n\x1a\nPRV1"), "rs"/Byte, "count"/Byte, Const(bytes(2)), "id"/Bytes(16), "slots"/Bytes(480))
trailer=Struct(Const(b"BYUFCMT1"), "header"/Bytes(32), "revision"/Int64ul, "prev"/Int64ul, "parent"/Bytes(32), "dir"/Int64ul, "length"/Int32ul, Const(bytes(4)), "directory"/Bytes(32), "transaction"/Bytes(32), Const(bytes(344)))
def digest(b):
    return subprocess.check_output(['b3sum','--raw'],input=b)
def check(data):
    h=header.parse(data[:512])
    assert h.rs<=1 and 1<=h.count<=6 and not any(h.slots[72*h.count:])
    end=len(data); rev=0; target=None
    while end>512:
        assert end%512==0 and end>=2048
        raw=data[end-512:end]; f=trailer.parse(raw)
        if target is not None:assert digest(raw)==target and f.revision==rev-1
        assert f.header==digest(data[:512]) and f.revision>0
        assert 512<=f.prev<=f.dir<end-512 and f.prev%512==f.dir%512==0
        assert 97<=f.length<=4096*66+33
        sectors=(f.length+511)//512
        assert f.dir+(sectors+h.rs*((sectors+15)//16))*512==end-512
        assert digest(data[f.dir:end-512])==f.directory
        assert digest(data[f.prev:end-512])==f.transaction
        print('revision',f.revision,'end',end,'directory',f.dir,'parity',h.rs,'slots',h.count)
        end,target,rev=f.prev,f.parent,f.revision
    assert end==512 and rev==1 and target==bytes(32)
if __name__=='__main__':
    assert not sys.flags.optimize
    d=Path(sys.argv[1]).read_bytes()
    check(d)
    m=bytearray(d);m[512]^=1
    try:check(m)
    except AssertionError:print('independent history check rejected earlier mutation')
    else:raise AssertionError('history mutation accepted')
