from pathlib import Path
import sys,os,fcntl,subprocess,mmap
from hashlib import sha256
root=Path(__file__).resolve().parents[1]
if len(sys.argv)==2:
    fd=int(sys.argv[1])
    try:
        mmap.mmap(fd,4096,access=mmap.ACCESS_WRITE)
    except PermissionError:
        print("Writable mapping refused")
    else: raise AssertionError
    with mmap.mmap(fd,4096,access=mmap.ACCESS_READ) as view:
        assert view[:4]==b'BYUF' and view[209:]==bytes(4096-209)
        assert os.fstat(fd).st_size==4096
        print("shared",sha256(view).hexdigest())
else:
    raw=(root/'prototype/baryon-format/fixtures/editions/count.byuf').read_bytes()
    assert len(raw)==209 and mmap.PAGESIZE==4096
    fd=os.memfd_create('public-example',os.MFD_CLOEXEC|os.MFD_ALLOW_SEALING)
    try:
        page=raw.ljust(4096,b'\0')
        written=os.write(fd,page)
        assert written==len(page)
        flags=fcntl.F_SEAL_GROW|fcntl.F_SEAL_SHRINK|fcntl.F_SEAL_WRITE|fcntl.F_SEAL_SEAL
        fcntl.fcntl(fd,fcntl.F_ADD_SEALS,flags)
        assert fcntl.fcntl(fd,fcntl.F_GET_SEALS)&flags==flags
        proc=subprocess.run([sys.executable,'-IB',__file__,str(fd)],pass_fds=(fd,),capture_output=True,timeout=10)
        print(proc.returncode,proc.stdout.decode(),proc.stderr.decode())
        assert proc.returncode==0 and sha256(page).hexdigest().encode() in proc.stdout
    finally:
        os.close(fd)
