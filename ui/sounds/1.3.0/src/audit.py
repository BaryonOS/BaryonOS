"""Audit both formats, earlier takes and reference provenance independently of the player."""
import csv, json, itertools, math
from concurrent.futures import ThreadPoolExecutor
from measure import measure_wav, measure_pcm, features, digest, metrics, read, db
from compose import HOME, SR, REF, TONE, scores, save
from catalogue import catalogue
from choices import EDITS, POWER
import numpy as np
from scipy import signal

def table(name,rows):
    with (HOME/'records'/name).open('w',newline='') as f:
        out=csv.DictWriter(f,fieldnames=rows[0].keys())
        out.writeheader()
        for row in rows:
            out.writerow({k:f'{v:.7g}' if isinstance(v,float) else v for k,v in row.items()})

def one(e):
    k=e['id']
    a=measure_wav(dict(path=e['master'],seconds=e['ms']/1000,sha256=e['master_sha256']))
    b=measure_pcm(e)
    assert b['sha256']==e['pcm_sha256'] and e['frames']==e['ms']*48
    for m in (a,b):
        assert m['intersample_dBTP']<-9 and m['edge_dBFS']<-70 and m['dc_max']<.0005,(k,m)
        assert m['mono_delta']>-.95 and m['correlation']>.6,(k,m)
        assert m['above4000_pct']<2 and m['step_vs_peak']<.63 and m['curvature_vs_peak']<.55,(k,m)
        assert abs(m['K80']-e['target'])<.13,(k,m)
    assert abs(a['K80']-b['K80'])<.02 and abs(a['intersample_dBTP']-b['intersample_dBTP'])<.1
    return (a,b,features(e['master']))

def draft(path):
    x=read(path)
    expected=EDITS[path.stem][1] if path.parent.name=='C' else scores()[path.stem][1]
    if path.parent.name=="counterpoint":
        assert path.stem==POWER[0]
        expected=POWER[2]
    assert x.shape==(expected*48,2)
    assert np.isfinite(x).all() and np.max(np.abs(x))<.32
    return dict(file=str(path.relative_to(HOME)),sha256=digest(path),**metrics(x))

def verify():
    events=json.loads((HOME/'native/events.json').read_text())
    assert len(events)==len({e['id'] for e in events})==len(catalogue())
    for e,policy in zip(events,catalogue(),strict=True):
        assert all(e[k]==v for k,v in policy.items()) and e['default'] in ('on','off','background')
        assert 0<=e['priority']<=4 and e['repeat_s']>0
        assert e['origin']!='extension' or e['default']=='off'
        assert e['master']==f"masters/{e['id']}.wav" and e['asset']==f"native/pcm/{e['id']}.s16le"
    assert len({e['master_sha256'] for e in events})==len(events)
    assert digest(HOME/'masters/startup.wav')==digest(HOME/'reference/01-08.wav')==REF
    assert digest(HOME/'reference/01.wav')==TONE
    assert {e['master'] for e in events}=={str(p.relative_to(HOME)) for p in (HOME/'masters').glob('*.wav')}
    assert {e['asset'] for e in events}=={str(p.relative_to(HOME)) for p in (HOME/'native/pcm').glob('*')}
    drafts=sorted(p for tag in ('A','B','C','counterpoint') for p in (HOME/'studies'/tag).glob('*.wav'))
    assert len(drafts)==2*(len(events)-1)+len(EDITS)+1
    with ThreadPoolExecutor(4) as pool:
        a,b,v=zip(*pool.map(one,events))
        d=list(pool.map(draft,drafts))
    table('measurements.csv',list(a)+list(b))
    table('auditions.csv',d)
    with (HOME/'records/map.csv').open('w',newline='') as f:
        w=csv.writer(f)
        w.writerow(events[0].keys())
        for e in events: w.writerow([' '.join(e[k]) if isinstance(e[k],list) else e[k] for k in events[0]])
    pairs=[]
    for i,j in itertools.combinations(range(len(a)),2):
        pairs.append(dict(left=events[i]['id'],right=events[j]['id'],spectral_time_cosine=float(v[i]@v[j]),
                          worst_peak_dBTP=db(sum(10**(a[k]['intersample_dBTP']/20) for k in (i,j)))))
    pairs.sort(key=lambda r:-r['spectral_time_cosine'])
    table('pairs.csv',pairs)
    top=max(r['worst_peak_dBTP'] for r in pairs)
    assert top<-3
    for field in ('K80','intersample_dBTP','mono_delta','correlation','small_delta','limited_delta','above4000_pct','edge_dBFS','dc_max','step_vs_peak','curvature_vs_peak'):
        print(field,*(f"{r['path']} {r[field]:.5g}" for r in (min(a,key=lambda r:r[field]),max(a,key=lambda r:r[field]))))
    print('Worst overlap upper bound',top,'dBTP, including duplicate',max(r['intersample_dBTP'] for r in a)+6.021)
    print('PASS',len(a),'WAV and PCM pairs',len(d),'auditions',len(pairs),'pairs')
if __name__=='__main__':verify()
