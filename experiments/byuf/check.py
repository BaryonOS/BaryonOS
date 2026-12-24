"""Synthetic local fault and transfer checks. Do not use personal files."""
from bench import call,need,names,P
import os,shutil,tempfile,random,subprocess as sp,sys
def damage(path,offset,n):
    with path.open('r+b') as f:
        f.seek(offset)
        while n:
            block=f.read(min(n,65536))
            assert block
            f.seek(-len(block),1)
            f.write(bytes(x^0x5a for x in block))
            n-=len(block)
        f.flush();os.fsync(f.fileno())
def digest(path):
    return sp.check_output(['b3sum',path]).split()[0]
def committed_revision(directory):
    raw=(directory/'head').read_bytes()
    assert len(raw)==48
    return int.from_bytes(raw[:8],'little')
def small(t,v):
    a,b,c=[v/x for x in ('sender','recipient','other')]
    f=t/'project.byuf'; original=t/'old.byuf';copy=t/'copy.byuf'
    for k in (b,c):call('provision','-',k)
    call('parity',f,a,'inputs/small',b)
    assert f.read_bytes()[13]==2
    shutil.copyfile(f,original)
    early=call('locations',f,a)
    m=call('update',f,a,'inputs/small-edit.cbor')
    assert m['image_reads']==0 and committed_revision(a)==2 and m['size']<=64896
    late=call('locations',f,a)
    assert early['index.tsv'][0]==512
    for part in names:
        assert (early[part]==late[part])==(part!='table.cbor')
    assert 'Rollback' in call('verify',original,a,err=True)
    with original.open('ab') as h:h.truncate(m['size'])
    assert 'Rollback' in call('verify',original,a,err=True)
    shutil.copyfile(f,copy)
    for k in (b,c):shutil.copyfile(a/'head',k/'head') # authenticated transfer assumed
    assert 'Authorization' in call('verify',copy,c,err=True)
    assert 'Locked' in call('read',copy,v/'missing',err=True)
    call('verify',copy,b)
    out=t/'export'
    call('export',copy,b,out)
    for n in names:need(out/n,P('inputs/small-edit.cbor') if n=='table.cbor' else P('inputs/small')/n)
    q=call('search',copy,b)
    assert q['content_keys']==0 and q['index_keys']==1 and q['image_reads']==0
    print('two authorized envelopes of 72 bytes, one unrelated party denied, stale and padded revisions denied, exact transfer',m['size'],'B')
    old='inputs/small/table.cbor'
    p=call('unpublished',f,a,old)
    assert p['answer']=='interrupted' and (a/'pending').exists()
    # The save is complete, only its confirmation failed. Nothing may be cut unasked.
    whole=f.read_bytes()
    assert 'Later' in call('recover',f,a,err=True)
    assert f.read_bytes()==whole
    os.truncate(f,copy.stat().st_size)
    call('recover',f,a);need(f,copy);assert not (a/'pending').exists()
    total=p['written']
    cuts=sorted({0,1,511,512,513,total-1,total-512,total-513,*random.Random(714).sample(range(total),100)})
    for n in cuts:
        r=call('interrupt',f,a,old,n)
        assert r['answer']=='interrupted' and r['written']==n
        call('recover',f,a)
        assert committed_revision(a)==2
        need(f,copy)
    print('cuts',len(cuts),'of',total,'bytes, plus unpublished head. Confirmed bytes lost: 0')
    print('offsets',cuts)
    for at in (0,15,32,512,late['table.cbor'][0],early['table.cbor'][0],m['size']-1024,m['size']-16):
        damaged=t/'damaged'
        shutil.copyfile(f,damaged);damage(damaged,at,1)
        call('verify',damaged,a,err=True)
    swapped=bytearray(f.read_bytes())
    x,y=late['image.png'][0],late['table.cbor'][0]
    swapped[x:x+512],swapped[y:y+512]=swapped[y:y+512],swapped[x:x+512]
    damaged.write_bytes(swapped)
    assert 'Integrity' in call('read',damaged,a,err=True)
    print('8 mutations and a sector swap rejected')
    shutil.copyfile(f,'work/small.byuf') # ciphertext only, no keys
def sectors(t,v):
    for mode in ('folder','tar','pack','parity'):
        f=t/mode; key=v/mode;src=P('inputs/large')
        if mode in ('folder','tar'):
            call(mode+'-pack',f,src)
            if mode=='folder':
                damage(f/'image.png',4096,512)
                assert digest(f/'image.png')!=digest(src/'image.png')
            else:
                damage(f,f.stat().st_size//2,512)
                dest=t/'unpacked'
                result=sp.run(['work/compare','tar-export',f,dest],capture_output=True)
                assert result.returncode==2 or (result.returncode==0 and digest(dest/'image.png')!=digest(src/'image.png'))
                print('damaged tar export exit',result.returncode)
            print(mode,'damaged sector, original bytes not restored by baseline')
            continue
        call(mode,f,key,src)
        at,n=call('locations',f,key)['image.png']
        sample=t/'scratch'
        out=t/'fixed'
        shutil.copyfile(f,sample)
        damage(sample,at+4096,512)
        assert 'Integrity' in call('verify',sample,key,err=True)
        if mode=='pack':
            assert 'Unsupported' in call('repair',sample,key,out,err=True)
            assert not out.exists()
            print('no parity: detected, no repair')
            continue
        damaged=digest(sample)
        m=call('repair',sample,key,out)
        need(out,f)
        assert damaged==digest(sample)
        print('512-byte image sector repaired on copy, cmp exact',m)
        out.unlink()
        shutil.copyfile(f,sample)
        end=sample.stat().st_size
        with f.open('rb') as h:
            h.seek(end-512+88);directory=int.from_bytes(h.read(8),'little')
        damage(sample,directory+512,512)
        m=call('repair',sample,key,out);need(out,f)
        print('512-byte directory sector repaired on copy, cmp exact',m)
        out.unlink()
        shutil.copyfile(f,sample)
        damage(sample,at,end//10)
        before=digest(sample)
        assert 'Integrity' in call('repair',sample,key,out,err=True)
        assert before==digest(sample) and not out.exists()
        print('10% contiguous burst',end//10,'of',end,'rejected, no changed original or bad copy')
if __name__=='__main__':
    assert not sys.flags.optimize
    os.umask(0o077)
    with tempfile.TemporaryDirectory(dir='/dev/shm') as v, tempfile.TemporaryDirectory(dir='work') as t:
        small(P(t),P(v))
        sectors(P(t),P(v))
