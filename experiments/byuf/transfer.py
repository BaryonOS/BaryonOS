"""Offline receiver model. Test supervisor represents independent PSK custody."""
from pathlib import Path
import tempfile, subprocess as sp, random, os, sys, shutil
from bench import need,names
B=Path(os.environ.get("BYUF_TOOL","host/target/release/byuf"))
LIMIT=int(os.environ.get("BYUF_LIMIT_MIB","0"))
def invoke(key,op,f,arg="-",fail=False):
    cmd=[str(B),"snapshot-"+op,str(f),str(arg)]
    if LIMIT:cmd=['prlimit','--as='+str(LIMIT*1024**2)+':'+str(LIMIT*1024**2),'--',*cmd]
    p=sp.run(cmd,input=key,capture_output=True)
    if p.returncode!=(2 if fail else 0):
        raise AssertionError((op,p.returncode,p.stdout,p.stderr))
    return (p.stderr if fail else p.stdout).decode().strip()
def alter(f,at,n,kind):
    with f.open('r+b') as out:
        out.seek(at)
        while n:
            block=out.read(min(n,65536))
            assert block
            out.seek(-len(block),1)
            out.write(bytes(len(block)) if kind==0 else bytes(x^0x5a for x in block))
            n-=len(block)
        out.flush()
        os.fsync(out.fileno())
def digest(f):
    return sp.check_output(['b3sum',str(f)]).split()[0]
def case(t,scale):
    src=Path('inputs')/scale
    file=t/'transfer.byuf';received=t/'received.byuf';rekey=t/'rotated.byuf'
    bad=t/'damaged.byuf';out=t/'repaired.byuf'
    key=os.urandom(32);other=os.urandom(32)
    print(scale,invoke(key,'seal',file,src),flush=True)
    original=digest(file)
    shutil.copyfile(file,received)
    # Every reader starts in a fresh process. Only file + PSK are available.
    assert 'Integrity' in invoke(other,'verify',received,fail=True)
    assert 'Locked' in invoke(key[:31],'read',received,fail=True)
    assert digest(src/'table.cbor').decode() in invoke(key,'read',received)
    assert 'found' in invoke(key,'search',received)
    invoke(key,'verify',received)
    for pos in (32,103,8*(file.stat().st_size//10)-512+47):
        shutil.copyfile(received,bad);alter(bad,pos,1,1)
        assert 'Integrity' in invoke(key,'read',bad,fail=True)
    print('wrong key, truncation, invalid envelope or checkpoint rejected')
    print('rotation',invoke(key+other,'rotate',received,rekey))
    assert 'Integrity' in invoke(key,'read',rekey,fail=True)
    invoke(other,'verify',rekey)
    assert invoke(key+other,'rotate',received,rekey,fail=True).endswith('Io')
    invoke(other,'export',rekey,t/'out')
    for part in names:need(src/part,t/'out'/part)
    need(file,received)
    n=file.stat().st_size; length=(n+9)//10
    assert n==length*10
    offsets={0,1,n-length,n-length-1,n//2-1,8*length-512}
    gen=random.Random(8550)
    offsets.update(gen.sample(range(n-length+1),64 if scale=='small' else 6))
    if scale=='small':
        offsets.update(i*length+j for i in range(1,9) for j in [-1,0,1])
    print(scale,'burst',length,'of',n,'offsets',sorted(offsets),flush=True)
    times=[]
    for i,at in enumerate(sorted(offsets)):
        shutil.copyfile(file,bad)
        alter(bad,at,length,i%2)
        before=digest(bad)
        if before==original: # The full interval was zero padding. Force a real overwrite.
            alter(bad,at,length,1)
            before=digest(bad)
        assert before!=original
        invoke(key,'verify',bad,fail=True)
        row=invoke(key,'repair',bad,out)
        times.append(int(row.split()[1]))
        need(file,out)
        assert before==digest(bad)
        out.unlink()
    print('byte exact',len(times),'median ns',sorted(times)[len(times)//2],flush=True)
    shutil.copyfile(file,bad)
    alter(bad,0,length+1,1)
    invoke(key,'repair',bad,out,fail=True)
    assert not out.exists() and digest(file)==original
    print('burst beyond budget rejected, no failed output')
if __name__=='__main__':
    if not __debug__:raise SystemExit('disable Python optimization')
    os.umask(0o077)
    for size in (sys.argv[1:] or ['small','large']):
        with tempfile.TemporaryDirectory(dir='work') as t:case(Path(t),size)
