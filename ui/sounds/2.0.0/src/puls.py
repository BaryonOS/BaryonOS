"""Baryon OS system sounds 2.0.0: every event is a short rhythm on one grid.

One unit is 80 ms. A score is a list of hits: time voice pitch gain pan; ...
Pitches are octaves and fourths on C; only a clash adds D flat.
Usage, from this directory: python3 -B puls.py   (needs NumPy, SciPy and FFmpeg)
Writes ../pcm/*.s16le and ../events.json from events.source.json.
"""
import functools
import hashlib
import json
import subprocess
import zlib
from multiprocessing import Pool
from pathlib import Path

import numpy as np
from scipy.signal import butter, fftconvolve, lfilter, sosfilt

HERE = Path(__file__).resolve().parent
SR = 48000
C2 = 65.406
G = .16  # one sixteenth note
U = G / 2
PERIOD = 480  # frames
n = lambda s, o=0: C2 * 2 ** (o + s / 12)
rng = lambda tag: np.random.default_rng(zlib.crc32(tag.encode()))
T = lambda d: np.arange(int(d * SR)) / SR
hp = lambda x, f, k=2: sosfilt(butter(k, f, 'high', fs=SR, output='sos'), x, axis=0)


def bp(x, lo, hi, n=2): return sosfilt(butter(n, [lo, hi], 'band', fs=SR, output='sos'), x)


def tail(n, sec=.12): return np.clip((n - 1 - np.arange(n)) / (sec * SR), 0, 1) ** 2


class Mix:
    def __init__(self, d): self.b = np.zeros((int(d * SR), 2))


def kmax(x):
    a = lfilter([1.53512485958697, -2.69169618940638, 1.19839281085285], [1, -1.69065929318241, .73248077421585], x, axis=0); a = lfilter([1, -2, 1], [1, -1.99004745483398, .99007225036621], a, axis=0)
    p = (a ** 2).sum(1); c = np.cumsum(np.r_[0, p]); w = 4800; c = np.pad(c, (0, w), 'edge'); return -.691 + 10 * np.log10((c[w:] - c[:-w]).max() / w)


def finish(x, target=-19., ceil=.7):
    f = int(.15 * SR); x = x.copy(); x[-f:] *= np.linspace(1, 0, f)[:, None] ** 2
    x = x - x.mean(0) * np.hanning(len(x))[:, None]; x *= 10 ** ((target - kmax(x)) / 20); pk = np.abs(x).max()
    if pk > ceil: k = .45; y = np.abs(x); x = np.where(y > k, np.sign(x) * (k + (ceil - k) * np.tanh((y - k) / (ceil - k))), x)
    return x, pk


@functools.lru_cache(None)
def raw(w):
    x=np.frombuffer(subprocess.run(['ffmpeg','-v','error','-i',str(HERE / 'samples' / f'{w}.wav'),'-f','f32le','-ar',str(SR),'-ac','2','-'],capture_output=True).stdout,'f4').reshape(-1,2).astype(float)
    x=hp(x,28); e=np.abs(x).max(1); o=int(np.argmax(e>.3*e.max())); return x/e.max(),o


def smp(w,rate=1.,dur=None,dec=None,lo=None,hi=None,pre=.002,rev=False):
    """recorded hit, cut so that its attack lies exactly on the grid"""
    x,o=raw(w); x=x[max(0,o-int(pre*SR)):]
    if dur: x=x[:int(dur*rate*SR)+1]
    if rate!=1: x=np.stack([np.interp(np.arange(0,len(x)-1,rate),np.arange(len(x)),x[:,c]) for c in (0,1)],1)
    t=np.arange(len(x))/SR
    if dec: x=x*np.exp(-t/dec)[:,None]
    x=x*tail(len(x),.05)[:,None]*np.clip(t/.0006,0,1)[:,None]
    if lo: x=hp(x,lo)
    if hi: x=sosfilt(butter(2,hi,'low',fs=SR,output='sos'),x,axis=0)
    return x[::-1] if rev else x


def fm(f,dur,dec,idx=4.,idec=.04,r=2.,wide=.003,drive=1.5,att=.0008):
    """charge: a tone that starts bright and hard and closes within a few hundredths of a second"""
    t=T(dur); o=[]
    for s in (-1,1):
        p=2*np.pi*f*(1+s*wide)*t; I=idx*np.exp(-t/idec)+.25*idx*np.exp(-t/(idec*6))
        o.append(np.tanh(drive*(np.sin(p+I*np.sin(r*p+s*.3))+.35*np.sin(p*.5)))*np.exp(-t/dec)*np.clip(t/att,0,1)*tail(len(t),.05))
    return np.stack(o,1)


def kick(f0,f1,dur,dec,sweep=.022,drive=2.2):
    t=T(dur); f=f1+(f0-f1)*np.exp(-t/sweep); x=np.tanh(drive*np.sin(2*np.pi*np.cumsum(f)/SR))*np.exp(-t/dec)*np.clip(t/.0005,0,1)*tail(len(t),.06); return np.stack([x,x],1)


def put(m,x,at,g=1.,pan=0.):
    i=int(round(at*SR)); k=min(len(x),len(m.b)-i); a=(pan+1)*np.pi/4; m.b[i:i+k]+=g*x[:k]*np.array([np.cos(a),np.sin(a)])*2**.5


def space(tag,sec,pre,lowcut=220,size=1.):
    N=int(sec*1.3*SR); r=rng('sp'+tag); t=np.arange(N)/SR; o=[]
    for _ in (0,1):
        y=0
        for a,b,k in ((120,500,.8),(500,2000,1.),(2000,6000,.65),(6000,14000,.35)): z=bp(r.standard_normal(N),a,b); y=y+z*np.exp(-6.9*t/(sec*k))
        y*=np.clip((t-.012*size)/(.03*size),0,1); y/=np.sqrt((y**2).sum())
        for j in range(9): y[int((.004+.021*size*r.random())*SR)]+=.28*r.choice([-1,1])*(1-.07*j)
        o.append(np.r_[np.zeros(int(pre*SR)),hp(y,lowcut)])
    return np.stack(o,1)


def wet(b,ir): return np.stack([fftconvolve(b[:,c],ir[:,c])[:len(b)] for c in (0,1)],1)


def master(dry,send,ir,w,ech=None):
    x=dry+w*wet(send+(ech if ech is not None else 0),ir)+(ech if ech is not None else 0); x=hp(x,38); x=x+1.1*hp(x,1800,1)+.9*hp(x,5500,1); x=x/np.abs(x).max(); x=np.tanh(1.3*x); return finish(x,-17.,.89)


def shaker(m,at,g,up,pan): put(m,smp('Mid_ShakerHighFaster_Up_rr1' if up else 'Cabasa1_Hit_rr1_Mid',1.15,.1,.03,lo=3000),at,g,pan)


P3 = (-.25, .6, -.6)  # where red, blue and green come to rest in the mark


def puls(k):
    d=Mix({'start':2.9,'message':1.3,'done':1.2}[k]); s=Mix(len(d.b)/SR)
    def drum(at,f,g,p,br=1.):                      # body (slit drum), skin (slap), charge (tone)
        for m,q in ((d,1),(s,.5)):
            put(m,smp('LogDrumLo_MedM_v3_rr1_Sum',f/183,.5,.16),at,.8*g*q,p*.6); put(m,smp('Darbuka_2_hit_vl2_rr1',.9+.1*br,.25,.05,lo=500),at,.42*g*br*q,p)
            put(m,fm(f*2,.5,.10,4.5*br,.03),at,.30*g*q,p); put(m,smp('claves_mf',.62,.12,.018,lo=900),at,.16*g*br*q,p)
    def land(at,g,long=.3):
        put(d,kick(210,n(0,1)/1.0*.5+32,.5,.10),at,.50*g); put(d,smp('Cajon_hit1_f_rr1',1.1,.4,.12),at,.55*g); put(d,smp('BDrumNew_hit_v3_rr1_Sum',1.55,.4,.14),at,.45*g)
        for m,q in ((d,1),(s,.7)): put(m,fm(n(0,2),.9,long*.75,6,.045,1.),at,.34*g*q); put(m,fm(n(0,1),.9,long,5,.06,1.),at,.42*g*q); put(m,smp('BrakeDrum1_YarnM_v3_rr1_Mid',1.,.7,long*.7,lo=600),at,.3*g*q,.1)
    if k=='start':
        t0=.12; L=t0+8*G
        for i,(st,f) in enumerate(((0,n(0,1)),(3,n(5,1)),(6,n(10,1)))): drum(t0+st*G,f,.62+.14*i,P3[i],.7+.2*i)
        for st in range(8): shaker(d,t0+st*G,.10+.022*st,st%2,(-1)**st*.45)
        for st,g in ((7,.3),(7.5,.45)): put(d,smp('Darbuka_3_hit_vl2_rr1',1.2+.25*(st-7),.15,.04,lo=300),t0+st*G,g,.2)
        r=smp('BrakeDrum1_Bowed_rr2_Mid',1.,.5,.17,lo=500,rev=True); put(d,r,L-.018-len(r)/SR,.4)
        land(L,1.)
        for i in range(3): put(d,smp('Anvil_Hit2_v2_rr1_Mid',1.0+.12*i,.3,.04,lo=2500),L+i*G/2,.17-.03*i,(-.6,0,.6)[i]); put(s,smp('Anvil_Hit2_v2_rr1_Mid',1.0+.12*i,.3,.05,lo=2500),L+i*G/2,.2)
        put(d,fm(n(0,2),.4,.08,3,.03),L+3*G,.13,.5); put(d,fm(n(0,3),.4,.06,2,.02),L+4.5*G,.06,-.5)
    if k=='message':
        for st,f,g,p in ((0,n(5,1),.75,-.3),(3,n(10,1),.85,.3),(5,n(0,2),1.05,0)): drum(st*G/2,f,g,p,.6+.15*st/2); put(d,kick(190,95,.25,.05),st*G/2,.35*g)
        for st in (1,2,4,6): shaker(d,st*G/2,.12+.02*(st%2),st%2,(-1)**st*.5)
        put(s,fm(n(0,3),.5,.1,3,.03),5*G/2,.14)
    if k=='done':
        drum(0,n(10,1),.72,-.3,.9); shaker(d,G/2,.16,1,.4); land(G,.9,.2); put(d,smp('claves_mf',.8,.12,.02,lo=900),G,.2)
    return master(d.b,s.b,space('p',.38,.006,260,.6),.5)


DEG={'C':0,'D':1,'E':3,'F':5,'G':7,'B':10}
pitch=lambda s: n(DEG[s[0]],int(s[1]))
def glide(f0,f1,dur,dec,idx=2.,r=1.):
    t=T(dur); f=f0*(f1/f0)**np.clip(t/(dur*.55),0,1)**1.4; o=[]
    for s in (-1,1):
        p=2*np.pi*np.cumsum(f*(1+s*.003))/SR; o.append(np.tanh(1.5*np.sin(p+idx*np.exp(-t/.1)*np.sin(r*p)+.5*idx*np.sin(2*p)*.3))*np.exp(-t/dec)*np.clip(t/.002,0,1)*tail(len(t),.05))
    return np.stack(o,1)
def both(d,s,x,at,g,p,w=.5): put(d,x,at,g,p); put(s,x,at,g*w,p)
def D(d,s,at,f,g,p):                               # body: slit drum, skin, charge. The system and people
    both(d,s,smp('LogDrumLo_MedM_v3_rr1_Sum',f/183,.5,.16),at,.8*g,p*.6); both(d,s,smp('Darbuka_2_hit_vl2_rr1',1.,.25,.05,lo=500),at,.42*g,p)
    both(d,s,fm(f*2,.5,.10,4.5,.03),at,.30*g,p); both(d,s,smp('claves_mf',.62,.12,.018,lo=900),at,.16*g,p); put(d,kick(190,95,.25,.05),at,.3*g)
def L(d,s,at,f,g,p):                               # landing: something closes and stays closed
    put(d,kick(210,f*.5+32,.5,.10),at,.50*g); put(d,smp('Cajon_hit1_f_rr1',1.1,.4,.12),at,.55*g); put(d,smp('BDrumNew_hit_v3_rr1_Sum',1.55,.4,.14),at,.45*g)
    both(d,s,fm(f*2,.9,.15,6,.045,1.),at,.34*g,0,.7); both(d,s,fm(f,.9,.2,5,.06,1.),at,.42*g,0,.7); both(d,s,smp('BrakeDrum1_YarnM_v3_rr1_Mid',1.,.7,.14,lo=600),at,.3*g,.1,.7)
def M(d,s,at,f,g,p):                               # metal: a device, something you plug in
    both(d,s,smp('BrakeDrum2_Hammer1_v2_rr1_Mid',f/330,.5,.11,lo=250),at,.6*g,p); both(d,s,fm(f*2,.5,.09,3.5,.05,1.41),at,.28*g,p); put(d,kick(240,120,.2,.03),at,.3*g); both(d,s,smp('Anvil_Hit2_v2_rr1_Mid',f/300,.2,.03,lo=2000),at,.12*g,p)
def W(d,s,at,f,g,p):                               # wood: a door, permission
    both(d,s,smp('LogDrumHi_MedM_v3_rr1_Sum',f/300,.4,.09),at,.8*g,p); both(d,s,smp('Claves1_Hit_v2_rr1_Mid',f/420,.25,.035,lo=400),at,.6*g,p); put(d,smp('Cajon_hit3_f_rr1',1.2,.25,.05),at,.28*g,p)
def P(d,s,at,f,g,p):                               # ping: signals, lines, watching
    both(d,s,fm(f*2,.6,.11,2.2,.03,3.01,att=.001),at,.42*g,p,.9); both(d,s,smp('glass4_D5_Fast_1_Decay',f*2/1181,.5,.10),at,.3*g,p,.9); put(d,smp('claves_mf',.9,.1,.012,lo=1500),at,.16*g,p)
def H(d,s,at,f,g,p):                               # glass and tick: time
    both(d,s,smp('glass1_D#4_Fast_1_Decay',f*2/622,.9,.2),at,.55*g,p,.6); both(d,s,fm(f,.7,.16,2.5,.06,2.),at,.34*g,p,.6); put(d,smp('claves_mf',.75,.12,.02,lo=900),at,.3*g,p); put(d,smp('Darbuka_3_hit_vl2_rr1',1.1,.15,.03,lo=400),at,.2*g,p)
def O(d,s,at,f,g,p):                               # open: rises and does not land. A proposal or question
    both(d,s,glide(f*.89,f*1.0,.7,.2,3.,1.),at,.5*g,p,1.); both(d,s,glide(f*1.78,f*2.0,.6,.13,1.5,2.),at,.22*g,-p,1.); put(d,smp('Darbuka_1_hit_vl2_rr1',1.2,.2,.04,lo=400),at,.35*g,p)
def X(d,s,at,f,g,p):                               # clash: two tones that do not fit
    for q,pp in ((1.,-.3),(1.0595,.3)): both(d,s,fm(f*2*q,.6,.14,7,.09,1.),at,.34*g,pp,.4); both(d,s,fm(f*q,.6,.16,6,.1,1.),at,.3*g,pp,.4)
    put(d,smp('BrakeDrum2_Hammer1_v2_rr1_Mid',.62,.5,.10,lo=150),at,.55*g); put(d,smp('Cajon_hit2_f_rr1',.9,.3,.08),at,.5*g); put(d,kick(180,60,.3,.07),at,.4*g)
def S(d,s,at,f,g,p): put(d,smp('Cabasa1_Hit_rr1_Mid',1.15,.1,.03,lo=3000),at,.3*g,p)
def K(d,s,at,f,g,p): put(d,smp('claves_mf',f/330,.12,.016,lo=600),at,.5*g,p); put(d,smp('Darbuka_3_hit_vl2_rr1',f/220,.1,.02,lo=300),at,.5*g,p); put(d,fm(f*2,.12,.02,2,.01),at,.25*g,p)
def Up(d,s,at,f,g,p): both(d,s,glide(f*.5,f*2,.34,.25,2.5),at,.34*g,p,.6)
def Dn(d,s,at,f,g,p): both(d,s,glide(f*2,f*.5,.34,.14,2.5),at,.38*g,p,.6)
def V(d,s,at,f,g,p):                               # reversed metal that is swallowed by the next hit
    r=smp('BrakeDrum1_Bowed_rr2_Mid',1.,.30,.11,lo=500,rev=True); put(d,r,max(0,at-.012-len(r)/SR),.55*g,p)
def Z(d,s,at,f,g,p): put(d,smp('Cabasa1_Rub_v1_rr1_Mid',1.3,.16,.05,lo=1500),at,.6*g,p)
VO={k:v for k,v in globals().items() if k in('D','L','M','W','P','H','O','X','S','K','Up','Dn','V','Z')}
LEN=dict(L=.8,D=.5,M=.5,W=.4,P=.6,H=.8,O=.75,X=.6,S=.12,K=.14,Up=.36,Dn=.36,V=0,Z=.18)


def notes(s):
    for q in s.split(';'):
        a=q.split(); yield float(a[0])*U,a[1],a[2] if len(a)>2 else 'C1',float(a[3]) if len(a)>3 else 1.,float(a[4]) if len(a)>4 else 0.


def render(e):
    sc=e['score']
    if sc.startswith('@'): x,_=puls(sc[1:]); x=x[int((.12-.002)*SR):] if sc=='@start' else x   # the file begins at the first hit
    else:
        N=list(notes(sc)); dur=e.get('loop_ms',0)/1000 or max(t+LEN[v] for t,v,*_ in N)+.3
        d=Mix(dur); s=Mix(dur)
        for t,v,f,g,p in N: VO[v](d,s,t,pitch(f),g,p)
        x,_=master(d.b,s.b,space('p',.38,.006,260,.6),.35 if v=='K' else .5)
    x,_=finish(x,e['target'],.89)
    if 'loop_ms' not in e:                         # no soft tail: stop 46 dB below the loudest 10 ms, then fade for 40 ms
        w=480; r=np.sqrt((x[:len(x)//w*w]**2).mean(1).reshape(-1,w).mean(1)); last=int(np.flatnonzero(r>r.max()*.005)[-1]+1)*w; x=x[:min(len(x),last+960)].copy(); k=min(len(x),1920); x[-k:]*=np.linspace(1,0,k)[:,None]**1.5
    return e['id'],x


def s16(tag, x):
    d = rng('dither' + tag)
    return np.round(x * 32767 + d.random(x.shape) - d.random(x.shape)).astype('<i2').tobytes()


def one(e):
    _, x = render(e)
    # the dither tag keeps its historic name so that the recordings stay byte for byte the same
    data = s16(e['id'] + '.wav', x)
    frames = len(data) // 4
    pad = -frames % PERIOD
    data += bytes(pad * 4)
    (HERE.parent / 'pcm' / f"{e['id']}.s16le").write_bytes(data)
    return {**e, 'ms': round(frames / 48), 'frames': frames, 'pad': pad, 'periods': (frames + pad) // PERIOD,
            'asset': f"pcm/{e['id']}.s16le", 'pcm_sha256': hashlib.sha256(data).hexdigest()}


if __name__ == '__main__':
    events = json.loads((HERE / 'events.source.json').read_text())
    with Pool() as pool:
        out = pool.map(one, events, chunksize=1)
    (HERE.parent / 'events.json').write_text(json.dumps(out, indent=1) + '\n')
    print(len(out), 'sounds')
