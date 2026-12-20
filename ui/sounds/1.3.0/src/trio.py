"""Three chamber arrangements. Each pitched attack borrows its time from a piano onset.
Indices count from one. The lead list has one instrument per melodic note.
Additional parts use the same event grid. No sample files or recorded rooms.
"""
import numpy as np
from scipy.signal import fftconvolve
from chamber import hz, interp_noise, room
from instrument import SR, HOME, TAU, seed, write, read, level, master, unit, window, filtered
from motifs import TAKES, FLEX, phrase
from five import export_set, loudness
from piano import key, BOARD
from orchestra import struck

# (part, duration in ms, relative 80 ms level in dB, pan percent).
# A lead piano gets its written key-down time from the manuscript.
# Additional parts begin with the melody index and their own sounding pitch.
SCORES = {
 '01': (3790,.39,[
    ('piano',0,-4,-7), ('piano',0,-2,-7), ('viola',2040,-2,14),
    ('piano',0,-1,-7), ('piano',0,-3,-7), ('piano',0,-1,-7)],[
    (1,'harp','F#4',1190,-7,-31), (2,'harp','A4',1330,-6,-31),
    (3,'piano','E5',625,-2,-7), (3,'cello','F#3',1550,-9,-10),
    (6,'cello','D3',1530,-7,-10), (6,'harp','F#4',1570,-12,-31)]),
 '07': (2990,.38,[
    ('piano',0,-4,-10), ('piano',0,-2,-10), ('piano',0,0,-10),
    ('marimba',452,-3,18), ('marimba',683,-1,18), ('marimba',1170,-2,13)],[
    (6,'piano','B4',1060,-1,-10), (6,'cello','E3',1220,-9,-6),
    (6,'bloom','F#4',1520,-10,0)]),
 '08': (4050,.42,[
    ('felt',561,0,-8), ('felt',610,-2,-8), ('viola',955,-2,13), ('viola',1750,-2,13)],[
    (2,'strings','Ab3',2900,-9,-7), (3,'felt','Eb4',625,-5,-8),
    (4,'cello','Db3',1800,-6,-9), (4,'felt','F4',970,-10,-8)]),
}

def bow(k,f,t,rng):
    # A single stroke. Partial strength depends on bow position, pressure
    # and body transfer. Slow finger motion follows the initial pitch centre.
    bass=k=='cello'
    bed=k=='strings'
    u=t/t[-1]
    pressure=np.sin(np.pi*u)**.76+.07*interp_noise(rng,t,4)
    centres = ([85,121,161,224,288,373,456,631,830,1170,1520,2050,2730,4200,6100] if bass
          else [151,221,289,363,426,562,696,851,1090,1310,1640,2180,3010,4270,6030])
    body = ([.17,1.1,.72,.76,1.1,.53,1.1,.65,.59,.78,.49,.59,.48,.21,.08] if bass
          else [.25,.79,1.1,.75,.91,.56,1.12,.87,.51,.85,.58,.67,.77,.24,.1])
    modes=np.arange(1,min(51,int(7950/f)+1))
    out=np.zeros_like(t)
    players=[(-8,.49),(1,.57),(6,.51)] if bed else [(0,1.),(-5,.28)]
    for detune,weight in players:
        breath=interp_noise(rng,t,7)
        speed=(4.87 if bass else 5.42)+rng.uniform(-.19,.19)
        vibrato=np.sin(TAU*speed*t+.33*breath+rng.uniform(0,TAU))
        cents=detune+2.6*breath+(8 if bed else 16)*vibrato*(1-np.exp(-5*t))*(.48+.6*pressure)
        cents-=9*np.exp(-24*t)
        p=TAU*f*np.cumsum(2**(cents/1200))/SR
        z=rng.standard_normal(len(t))
        p+=.008*unit(filtered(z,250,'lowpass'))
        position=rng.uniform(.039,.062)+.012*np.cos(TAU*u)
        for n in modes:
            amp=np.interp(n*f,centres,body)*rng.uniform(.81,1.18)/n**(.87 if bass else .94)
            strength=np.sinc(n*position)*(.61+.39*pressure if n>2 else 1)
            if n>2:strength*=1+.105*np.sin(n+.43*vibrato+u*5.7)
            phase=n*p+rng.uniform(-2.2,2.2)
            out+=weight*amp*strength*np.sin(phase)
        air=unit(filtered(z,[540,4800]))+.44*unit(filtered(z,[f*.84,f*1.14]))
        out+=weight*.049*air*(.58+1.48*np.exp(-t*18))
    rise=.50 if bed else (.168 if bass else .105)
    fall=min(t[-1]*.42,.84 if bed else .56)
    if k=='viola' and f<350:
        if t[-1]<1:fall=.225
        else:rise=.072
        out=filtered(out,3100,'lowpass')
    shape=window(t,rise,fall)*(.80+.23*pressure)
    shape*=np.exp(-u*(1.46 if bass else .85 if not bed else .55))
    if k=='viola' and t[-1]<1:shape*=np.exp(.71*u)
    if k=='viola' and f>600:  # hold the upper note behind the returning melody
        shape*=np.interp(t,[0,.36,.78,1.32,t[-1]],[1,1,.52,.33,.23])
    return out*shape

def pluck(f,t,rng):
    x=0.
    for n in range(1,int(7800/f)):
        r=n*np.sqrt(1+.000079*(n*n-1))
        mode=TAU*f*r*t
        a=np.sin(np.pi*.206*n)/n**1.34
        x+=a*(np.cos(mode)+.32*np.cos(mode*.99917+.24*n))*np.exp(-t*(1.9+.68*n))
    air=unit(filtered(rng.normal(size=len(t)),[750,4700]))
    return (x+.063*air*np.exp(-t*107))*window(t,.0041,.34)

def voice(k,pitch,hold,pressure,label):
    f=hz(pitch)
    rng=np.random.default_rng(seed(label))
    t=np.arange(hold*48)/SR
    if k in ('piano','felt'):
        x=key(pitch,hold,pressure*(.74 if k=='felt' else 1),label)
        if k=='felt':
            x=filtered(x,1850,'lowpass')
        return x+.24*fftconvolve(x,BOARD)[:len(x)]
    if k=='harp':
        return pluck(f,t,rng)
    if k=='marimba':
        bar=struck('wood',f,t,pressure/100,rng,True)
        tube=np.sin(TAU*f*t-.93)+.13*np.sin(3*TAU*f*t-.32)
        return bar+.26*tube*window(t,.016,min(.32,t[-1]*.4))*np.exp(-3.7*t)
    if k=='bloom':
        # The mallet's unison leaves a lightly split sympathetic fifth.
        x=0.
        for n,a in [(1,1),(2,.26),(3,.19),(5,.052),(7,.025)]:
            p=TAU*f*n*t
            x+=a*(np.sin(p*.9987)+np.sin(p*1.0014+.29*n))*np.exp(-t*n*.56)
        return x*window(t,.182,.96)
    assert k in ('viola','cello','strings')
    return bow(k,f,t,rng)

def score(number):
    ms,space,lead,parts=SCORES[number]
    melody=phrase(TAKES[number],FLEX[number])
    assert len(lead)==len(melody)
    lines=[]
    for (_,at,pitch,d,v,_),(k,hold,gain,pan) in zip(melody,lead):
        lines.append((k,at,pitch,hold or d,v,pan,gain))
    for index,k,pitch,hold,gain,pan in parts:
        _,at,_,_,v,_=melody[index-1]
        lines.append((k,at,pitch,hold,v,pan,gain))
    return ms,space,len(lead),lines

def mix(number):
    ms,space,count,lines=score(number)
    x=np.zeros((ms*48,2))
    for k,at,pitch,d,v,pan,gain in lines:
        label=f'trio/{number}/{k}/{at}/{pitch}'
        y=voice(k,pitch,d,v,label)
        stereo=y[:,None]*np.sqrt([1-pan/100,1+pan/100])
        assert at*48+len(y)<=len(x)
        x[at*48:at*48+len(y)] += stereo*10**((gain-level(stereo))/20)
    # A common, short acoustic made of local reflections.
    direct=x.copy()
    for c in range(2):
        x[:,c]+=space*fftconvolve(.84*direct[:,c]+.16*direct[:,1-c],room(c))[:len(x)]
    return master(x,-20)

def concert():
    out=HOME/'trio'
    items,timing,tracks=[],[],[]
    clock=0
    for number in SCORES:
        ms,space,count,lines=score(number)
        x=mix(number)
        label='trio/'+number
        path=HOME/(label+'.wav')
        trim=0.
        for attempt in range(4):
            y=x*10**(trim/20)
            write(path,y,label)
            lu=loudness(path)
            if abs(lu+25)<.12:break
            trim+=-25-lu
        assert abs(lu+25)<.12 and abs(y).max()<.355,(number,lu,abs(y).max())
        items.append(dict(path=label+'.wav',id=number,family='trio',label=label,score=lines,
                 lead_notes=count,seconds=ms/1000,space=space,trim_dB=trim,integrated_LUFS=lu))
        tracks.append(read(path))
        timing.append((number,clock,ms))
        clock+=ms+1700
    export_set(out,items,timing,tracks,'01-07-08.mp3')
    return items

if __name__=='__main__':
    concert()
