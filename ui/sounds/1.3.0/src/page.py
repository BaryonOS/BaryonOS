"""Compile a single local document. No runtime network or file server."""
import json,base64
from html import escape
from instrument import *

def encoded(path):
    return base64.b64encode((HOME/path).read_bytes()).decode()

# The archive carries these same three repository inputs for standalone use.
DESIGN = HOME.parent.parent / 'design'
if not (DESIGN / 'system/tokens.css').is_file():
    DESIGN = HOME / 'reference/design'
FONT = 'fonts/Inter[opsz,wght].ttf'
NOTICE = 'fonts/OFL-Inter.txt'
CSS = 'system/tokens.css'


def orbital(template):
    # The static mark owns its palette. Only product roles belong in the lab.
    css = ''.join(line for line in (DESIGN / CSS).read_text().splitlines(keepends=True)
                  if not line.lstrip().startswith('--brand-'))
    if '--brand-' in css or '--brand-' in template:
        raise ValueError('The listening lab must not use brand identity tokens')
    url = '../fonts/Inter%5Bopsz,wght%5D.ttf'
    if css.count(url) != 1:
        raise ValueError('Check the canonical Inter URL before embedding the stylesheet')
    css = css.replace(url, 'data:font/ttf;base64,' + encoded(DESIGN / FONT))
    notice = '\n'.join(line.rstrip() for line in (DESIGN / NOTICE).read_text().splitlines())
    return template.replace('ORBITAL_CSS', css).replace('INTER_NOTICE', escape(notice))


def plot(x):
    peak=np.max(np.abs(x),axis=1)
    bars=np.array([p.max() for p in np.array_split(peak,252)])
    f,p=signal.welch(x.mean(axis=1),SR,nperseg=min(4096,len(x)))
    bounds=np.geomspace(75,10000,81)
    power=np.array([p[(f>=l)&(f<r)].sum() for l,r in zip(bounds,bounds[1:])])
    spectrum=np.clip(10*np.log10(1e-12+power/power.max())+60,0,60)
    return np.round(bars/bars.max()*100).astype(int).tolist(),np.round(spectrum*100/60).astype(int).tolist()

from chamber import hz
from continuum import score,viola,voice,room,BOW_END,LENGTH,ROOM,fftconvolve

# Reconstitute the actual opening from the independent players, then verify the sum.
def sections():
    melody,parts=score()
    stems={k:np.zeros((48*LENGTH,2)) for k in ('Keys','Harp','Viola','Low strings')}
    def add(name,y,at,pan,gain):
        image=y[:,None]*np.sqrt([1-pan/100,1+pan/100])
        stems[name][at*48:at*48+len(y)]+=image*10**((gain-level(image))/20)
    add('Viola',viola(melody[2:],BOW_END),melody[2][0],12,-1)
    for k,at,pitch,d,v,pan,gain in parts:
        name={'piano':'Keys','felt':'Keys','harp':'Harp'}.get(k,'Low strings')
        add(name,voice(k,pitch,d,v,f'continuum/{k}/{at}/{pitch}'),at,pan,gain)
    ref=read(HOME/'masters/startup.wav')
    for s in stems.values():
        dry=s.copy()
        for c in (0,1):
            s[:,c]+=ROOM*fftconvolve(.84*dry[:,c]+.16*dry[:,1-c],room(c))[:len(dry)]
        s[:]=filtered(filtered(s,72,'highpass'),7600,'lowpass')*window(np.arange(len(s))/SR,.003,.04)[:,None]
    mix=sum(stems.values())
    gain=np.sum(mix*ref)/np.sum(mix*mix)
    assert np.max(np.abs(gain*mix-ref))<1.6/2**23
    for name,x in stems.items():write(HOME/'voices'/(name+'.wav'),x*gain,name)
    assert np.max(abs(sum(read(HOME/'voices'/(k+'.wav')) for k in stems)-ref))<8/2**23
    return stems.keys()

def build():
    events=json.loads((HOME/'native/events.json').read_text())
    data={}
    def add(k,id,rel,title,story):
        x=read(HOME/rel)
        w,s=plot(x)
        data[k]=dict(id=id,ms=len(x)//48,w=w,s=s,pcm=encoded(rel),title=title,story=story)
    for e in events:
        k=e['id']
        add('family/'+k,k,e['master'],e['name'],e['text'])
        if k!='startup':
            for t in 'AB':
                if t!=e['edition']:add(t+'/'+k,k,'studies/'+t+'/'+k+'.wav',e['name']+' · Study '+t,'Alternate performance for the same event.')
    add('ref/01','startup','reference/01.wav','Arrangement 01','The original piano, harp, viola and cello balance.')
    add('ref/join','startup','reference/join.wav','Earlier mix','Two phrases joined on the common piano key.')
    for k,text in zip(sections(),['The piano leaves the passing B to the viola.','Two plucks give the initial impulse. A softer A returns at the close.','The bow carries a single line from the upper E to F sharp.','Cello and strings change the harmonic meaning of the first note.'],strict=True):
        add('part/'+k,'startup','voices/'+k+'.wav',k,text)
    melody,lines=score()
    notes=[({'piano':0,'felt':0,'harp':1,'strings':3,'cello':3}[k],a,d,hz(n)) for k,a,n,d,*_ in lines]
    notes.extend((2,a,(melody[i+1][0] if i+1<len(melody) else BOW_END)-a,hz(n)) for i,(a,n,_) in enumerate(melody) if i>=2)
    template=orbital((HOME/'src/lab.html').read_text())
    html=template.replace('MARK_DATA',encoded('reference/mark-primary.svg')).replace(
        'SOUND_DATA',json.dumps([events,data,notes],ensure_ascii=False,separators=(',',':')).replace('</','<\\/'))
    (HOME/'index.html').write_text(html)
    print(len(events),'events,',len(data),'audio files,',len(html),'characters. Four stems recombine within 8 PCM24 steps.')
if __name__=='__main__':build()
