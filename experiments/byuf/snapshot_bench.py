"""Measure immutable portable copies separately from mutable projects."""
import csv,os,statistics,tempfile,time
from pathlib import Path
from transfer import digest,invoke,LIMIT

if not __debug__:raise SystemExit("use Python without optimization")
os.umask(0o077)
src=Path('inputs/large')
expected=digest(src/'table.cbor').decode()
stats=[]
with tempfile.TemporaryDirectory(dir="work") as d:
    for trial in range(6):
        project=Path(d)/'archive.byuf'
        key=os.urandom(32)
        for op in ('seal','read','search','verify'):
            start=time.perf_counter_ns()
            row=invoke(key,op,project,src if op=='seal' else '-')
            wall=time.perf_counter_ns()-start
            action,ns,rss,result,*more=row.split()
            assert action==op and result=={'read':expected,'search':'found'}.get(op,'ok')
            if LIMIT:assert 0<int(rss)<LIMIT*1024
            stats.append(dict(trial=trial,op=op,ns=int(ns),wall=wall,rss=int(rss),**{k:int(v)for k,v in (x.split('=')for x in more)}))
        project.unlink()
with open('evidence/snapshot-'+str(LIMIT)+'.csv','w') as stream:
    writer=csv.DictWriter(stream,stats[0].keys());writer.writeheader();writer.writerows(stats)
for op in ('seal','read','search','verify'):
    vals=[r for r in stats if r['op']==op and r['trial']]
    print(op,'median ns/wall_ns/KiB/size/read',*[statistics.median(r[k] for r in vals)for k in ('ns','wall','rss','size','read')])
