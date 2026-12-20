"""Symphony of Matter 1.3.0. Offline manuscript, no samples or device."""
import json, hashlib, shutil, sys
import numpy as np
from scipy.signal import fftconvolve
from instrument import HOME, SR, master, level, pcm, read, write, filtered, window
from chamber import hz, room
from trio import voice

VERSION='1.3.0'
REF='15a45e47cb108dbfcf13be5dc52491958a697abab4d6b7bdcdb8f5234c35ad0f'
TONE='fdaaab39fc0ea22ba3c1c2602f4851ea8cc246f67bba54bb3f63235fbfdc644a'
def digest(path): return hashlib.sha256(path.read_bytes()).hexdigest()
def save(path,data):
    path.parent.mkdir(parents=True,exist_ok=True)
    path.write_text(json.dumps(data,indent=2,ensure_ascii=False)+'\n')

def scores():
    out={}
    for line in (HOME/'src/scores.txt').read_text().splitlines():
        if line.startswith('#') or not line: continue
        key,target,ms,a,b=line.split('|')
        assert key not in out
        out[key]=(float(target),int(ms),a,b)
    return out

# Bowed body, piano, harp and room are the exact instruments of arrangement 01.
# K, X and Z alter contact and damping before the shared room.
VOICES={'P':('piano',-7),'F':('felt',-7),'K':('felt',-4),'H':('harp',-28),
        'X':('harp',-14),'Z':('harp',-9),'V':('viola',14),'C':('cello',-10),'S':('strings',3)}
ROOM=(room(0),room(1))
def part(k,n,d,g,label):
    key,pan=VOICES[k]
    size=d*48
    t=np.arange(size)/SR
    y=voice(key,n,max(34,int(d*.48)) if k in 'PFK' else max(d,390) if k in 'HXZ' else d,
            int(np.clip(68+g*1.7,43,76)),label)[:size]
    if k in 'KXZ':
        # The finger damps the upper partials first. A lower pluck excites the hollow body.
        low=filtered(y,1340 if k=='X' else 960,'lowpass')
        y=low+(y-low)*np.exp(-t*38)
        if k=='Z':
            y+=.74*voice('cello',n,max(d,360),53,label+'/body')[:size]*np.exp(-t*11)
        y*=np.exp(-t*3.4)
    y*=window(t,.002,min(.32,t[-1]*(.47 if k in 'PFK' else .34)))
    return y[:,None]*np.sqrt([1-pan/100,1+pan/100])

def render(id,target,ms,line,wet=None):
    wet=wet if wet is not None else (.36 if ms>1000 else .30 if ms>550 else .21 if ms>300 else .13)
    x=np.zeros((ms*48,2))
    parts=[]
    for note in line.split():
        a,name,d,g=note.split('/')
        a,d,g=int(a),int(d),float(g)
        k,n=name[0],name[1:]
        assert 0<=a<a+d<ms and 130<=hz(n)<=820, (id,n,a,d,ms)
        y=part(k,n,d,g,f'matter1/{id}/{k}/{a}/{n}')
        x[a*48:(a+d)*48]+=y*10**((g-level(y))/20)
        parts.append([a,k,n,d,g,VOICES[k][1]])
    assert min(p[0] for p in parts)==0
    dry=x.copy()
    for c in range(2):
        x[:,c]+=wet*fftconvolve(.84*dry[:,c]+.16*dry[:,1-c],ROOM[c])[:len(x)]
    return master(x,target),dict(notes=sorted(parts),room=wet,ms=ms,target=target)

def candidates():
    for key,(target,ms,a,b) in scores().items():
        for tag,line in [('A',a),('B',b)]:
            x,_=render(key,target,ms,line)
            write(HOME/'studies'/tag/(key+'.wav'),x,'matter1/'+key)
    from choices import EDITS, POWER, POWER_STUDY
    key,target,ms,wet=POWER
    x,_=render(key,target,ms,POWER_STUDY,wet)
    write(HOME/'studies'/'counterpoint'/(key+'.wav'),x,'matter1/'+key)
    for key,(target,ms,line,wet) in EDITS.items():
        x,_=render(key,target,ms,line,wet)
        write(HOME/'studies'/'C'/(key+'.wav'),x,'matter1/'+key)
    print('Rendered two manuscripts for each of',len(scores()),'cues')

def release():
    from catalogue import catalogue
    from choices import EDITS,B,REFINE
    events=catalogue()
    score=scores()
    assert len(events)==len(score)+1 and set(score)=={e['id'] for e in events}-{'startup'}
    assert B|set(EDITS)|set(REFINE)<=set(score)
    assert digest(HOME/'reference/01-08.wav')==REF and digest(HOME/'reference/01.wav')==TONE
    book={}
    for e in events:
        key=e['id']
        path=HOME/'masters'/(key+'.wav')
        path.parent.mkdir(parents=True,exist_ok=True)
        if key=='startup':
            shutil.copyfile(HOME/'reference/01-08.wav',path)
            book[key]=json.loads((HOME/'reference/score.json').read_text())
            e.update(target=-21.6,ms=3820,arrival_ms=2014,edition='Reference')
        else:
            target,ms,a,b=score[key]
            tag='B' if key in B else 'A'
            line=b if tag=='B' else a
            wet=None
            if key in REFINE:
                target,ms,line,wet=REFINE[key]
                tag="D"
            elif key in EDITS:
                target,ms,line,wet=EDITS[key]
                tag='C'
            x,parts=render(key,target,ms,line,wet)
            write(path,x,'matter1/'+key)
            if tag in ('A','B'):assert digest(path)==digest(HOME/'studies'/tag/(key+'.wav'))
            e.update(target=target,ms=ms,arrival_ms=max(p[0] for p in parts['notes']),edition=tag)
            book[key]=parts
        x=read(path)
        raw=HOME/'native/pcm'/(key+'.s16le')
        raw.parent.mkdir(parents=True,exist_ok=True)
        pad=(-len(x))%480
        raw.write_bytes(pcm(x,16,'matter1/'+key)+bytes(4*pad))
        e.update(master=str(path.relative_to(HOME)),asset=str(raw.relative_to(HOME)),frames=len(x),pad=pad,
                 periods=(len(x)+pad)//480,master_sha256=digest(path),pcm_sha256=digest(raw))
    save(HOME/'records/score.json',book)
    save(HOME/'native/events.json',events)
    print('Release',VERSION,len(events),'master/PCM pairs')

if __name__=='__main__':
    candidates()
    if '--studies' not in sys.argv: release()
