"""Local comparison. One fresh process per operation. Synthetic fixture only."""
import os,subprocess as sp,statistics as st,csv,shutil,tempfile,sys,resource,time
from pathlib import Path as P
B=P(os.getenv('BYUF_TOOL','work/compare'))
LIMIT=int(os.getenv('BYUF_LIMIT_MIB','0'))*1024**2
PREFIX=['prlimit','--as='+str(LIMIT)+':'+str(LIMIT),'--'] if LIMIT else []
names=['report.md','table.cbor','image.png','index.tsv']
def call(*args,err=False):
    started=time.perf_counter_ns()
    r=sp.run([*PREFIX,B,*map(str,args)],capture_output=True,text=True)
    wall=time.perf_counter_ns()-started
    if r.returncode!=(2 if err else 0):
        raise AssertionError((args[0],r.returncode,r.stdout,r.stderr))
    if err:return r.stderr.strip()
    fields=r.stdout.strip().splitlines()
    if not fields:return {}
    if args[0]=='locations':return {l.split()[0]:tuple(map(int,l.split()[1:])) for l in fields[:-1]}
    action,ns,rss,answer,*extra=fields[-1].split()
    return dict(ns=int(ns),wall=wall,rss=int(rss),answer=answer,**{k:int(v)for k,v in (x.split('=')for x in extra)})
def need(a,b):
    sp.run(['cmp',a,b],check=True)
def sizes(p):
    return sum((p/n).stat().st_size for n in names) if p.is_dir() else p.stat().st_size
def run():
    assert not sys.flags.optimize
    os.umask(0o077)
    rows=[]
    src=P('inputs/large')
    old=src/'table.cbor'
    new=P('inputs/large-edit.cbor')
    oldhash=sp.check_output(['b3sum',old],text=True).split()[0]
    newhash=sp.check_output(['b3sum',new],text=True).split()[0]
    modes=['folder','tar','byuf','rs']
    with tempfile.TemporaryDirectory(dir='/dev/shm') as vault, tempfile.TemporaryDirectory(dir='work') as scratch:
        tmp=P(scratch)
        for rep in range(6):
            for mode in modes[rep%4:]+modes[:rep%4]:
                f=tmp/f'{mode}{rep}'; key=P(vault)/f.name
                native=mode in ['rs','byuf']
                def do(op,arg=None):
                    if native:
                        cmd='parity' if op=='pack' and mode=='rs' else op
                        params=[key]+([arg] if arg else [])
                    else:cmd=mode+'-'+op;params=[arg or '-']
                    m=call(cmd,f,*params)
                    if op not in ('interrupt',):
                        assert m.get('size',sizes(f))==sizes(f)
                        rows.append(dict(m,mode=mode,trial=rep,op=op,size=sizes(f)))
                    return m
                do('pack',src)
                m=do('read');assert m['answer']==oldhash
                m=do('update',new);assert m['answer']==oldhash
                if native:assert m['image_reads']==0
                m=do('search');assert m['answer']=='found'
                if native:
                    assert m['content_keys']==0 and m['image_reads']==0 and m['index_keys']==1
                    m=call('interrupt',f,key,old,769);assert m['answer']=='interrupted'
                else:do('interrupt',old)
                do('recover')
                prefix='' if native else mode+'-'
                assert call(prefix+'read',f,key)['answer']==newhash
                if rep==5:
                    if native:
                        call('verify',f,key)
                        out=tmp/(f.name+'-export');call('export',f,key,out)
                    elif mode=='tar':
                        out=tmp/'archive-export';call('tar-export',f,out)
                    else:out=f
                    for n in names:need(out/n,new if n=='table.cbor' else src/n)
                    if mode=='rs':
                        print('RS first block locations',call('locations',f,key))
                        print('Byte-exact export OK')
                if f.is_file():f.unlink()
            print('round',rep,'ok',flush=True)
    with open(os.getenv('BYUF_RESULTS','evidence/measurements.csv'),'w') as stream:
        w=csv.DictWriter(stream,fieldnames='mode trial op size ns wall rss answer rev read written image_reads content_keys metadata_keys index_keys'.split())
        w.writeheader();w.writerows(rows)
    print('mode op median-operation-ms median-process-ms peak-KiB bytes')
    for mode in modes:
        for op in ('pack','read','update','search','recover'):
            r=[x for x in rows if x['trial'] and x['mode']==mode and x['op']==op]
            assert len(r)==5
            print(mode,op,*[round(st.median(x[k] for x in r)/factor,4)for k,factor in [('ns',1e6),('wall',1e6),('rss',1),('size',1)]])
if __name__=='__main__':run()
