"""Baryon OS system sounds 2.0.0: one gesture for one notification, each from its own source.

One unit is 80 ms; tones are octaves and fourths on C where a sound has a pitch.
Usage, from this directory: python3 -B sounds.py   (needs NumPy, SciPy and FFmpeg)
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
U = .08
G = 2 * U  # one sixteenth note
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


def saw(f,dur,cut,q=2.5,wide=.004,voices=3):
    """detuned saws through a moving low-pass; cut(t) in Hz"""
    t=T(dur); cv=np.broadcast_to(cut(t),t.shape); o=[]
    for s in (-1,1):
        x=0
        for v in range(voices):
            d=f*(1+wide*(v-(voices-1)/2)*s+.0007*s)
            for k in range(1,int(9000/f)): x=x+np.sin(2*np.pi*k*d*t+v*1.7*k+s*.2*k)/k*(1/np.sqrt((1-np.minimum((k*f/cv)**2,40))**2+(k*f/cv/q)**2)) if k*f<9000 else x
        o.append(x/voices)
    return np.stack(o,1)


st=lambda x:np.stack([x,x],1)


def env(t,a,d,hold=0): return np.clip(t/a,0,1)**1.3*np.exp(-np.maximum(t-a-hold,0)/d)


def osc(f,t): return 2*np.pi*np.cumsum(np.broadcast_to(f,t.shape))/SR


def room(d,w,sec=.38,tag='p'): x=d.b+w*wet(d.b,space(tag,sec,.006,260,.6)); return hp(x,45)


def sat(x,g): x=x/np.abs(x).max(); return np.tanh(g*x)
# --- sources


def drop(f0,f1,dur,g=1.):                      # bubble: a round tone whose pitch jumps up as it closes
    t=T(dur); f=f0+(f1-f0)*np.clip(t/(dur*.5),0,1)**2.2; p=osc(f,t); x=(np.sin(p)+.28*np.sin(2*p)*np.exp(-t/.03)+.08*np.sin(3*p))*env(t,.004,dur*.24)*tail(len(t),.03); return g*st(x)


def horn(f,dur,bite,drop_=0.,rough=34.):       # low, rough, swelling: danger
    t=T(dur); g=f*2**(-drop_*np.clip((t-.12)/dur,0,1)/12); y=0
    for q in (1,1.0595,2.0):
        for k in range(1,16): y=y+np.sin(k*osc(g*q,t)+k*q)/k**.75*np.exp(-((k*f*q-bite*(.55+.45*np.clip(t/.14,0,1)))/1100)**2)
    return st(np.tanh(1.3*y/3)*(1+.55*np.sin(2*np.pi*rough*t))*env(t,.03,dur*.35,dur*.35)*tail(len(t),.06))


def noise(dur,lo,hi,tag): return bp(rng(tag).standard_normal(int(dur*SR)),lo,hi)


def sweepnoise(dur,a,b,tag,q=.22):
    t=T(dur); u=t/dur; x=rng(tag).standard_normal(len(t)); cs=np.geomspace(a,b,12); return sum(bp(x,c*(1-q),c*(1+q))*np.exp(-((u*11-i)/1.1)**2) for i,c in enumerate(cs))


# --- the sounds


def shaker(m,at,g,up,pan): put(m,smp('Mid_ShakerHighFaster_Up_rr1' if up else 'Cabasa1_Hit_rr1_Mid',1.15,.1,.03,lo=3000),at,g,pan)


P3 = (-.25, .6, -.6)  # where red, blue and green come to rest in the mark


def startup():                                 # three hits and a landing: the red, blue and green ball, then the triangle
    d=Mix(2.9); s=Mix(2.9)
    def drum(at,f,g,p,br=1.):                      # body (slit drum), skin (slap), charge (tone)
        for m,q in ((d,1),(s,.5)):
            put(m,smp('LogDrumLo_MedM_v3_rr1_Sum',f/183,.5,.16),at,.8*g*q,p*.6); put(m,smp('Darbuka_2_hit_vl2_rr1',.9+.1*br,.25,.05,lo=500),at,.42*g*br*q,p)
            put(m,fm(f*2,.5,.10,4.5*br,.03),at,.30*g*q,p); put(m,smp('claves_mf',.62,.12,.018,lo=900),at,.16*g*br*q,p)
    def land(at,g,long=.3):
        put(d,kick(210,n(0,1)/1.0*.5+32,.5,.10),at,.50*g); put(d,smp('Cajon_hit1_f_rr1',1.1,.4,.12),at,.55*g); put(d,smp('BDrumNew_hit_v3_rr1_Sum',1.55,.4,.14),at,.45*g)
        for m,q in ((d,1),(s,.7)): put(m,fm(n(0,2),.9,long*.75,6,.045,1.),at,.34*g*q); put(m,fm(n(0,1),.9,long,5,.06,1.),at,.42*g*q); put(m,smp('BrakeDrum1_YarnM_v3_rr1_Mid',1.,.7,long*.7,lo=600),at,.3*g*q,.1)
    t0=.12; L=t0+8*G
    for i,(st,f) in enumerate(((0,n(0,1)),(3,n(5,1)),(6,n(10,1)))): drum(t0+st*G,f,.62+.14*i,P3[i],.7+.2*i)
    for st in range(8): shaker(d,t0+st*G,.10+.022*st,st%2,(-1)**st*.45)
    for st,g in ((7,.3),(7.5,.45)): put(d,smp('Darbuka_3_hit_vl2_rr1',1.2+.25*(st-7),.15,.04,lo=300),t0+st*G,g,.2)
    r=smp('BrakeDrum1_Bowed_rr2_Mid',1.,.29,.17,lo=500,rev=True); put(d,r,L-.018-len(r)/SR,.4)
    land(L,1.)
    for i in range(3): put(d,smp('Anvil_Hit2_v2_rr1_Mid',1.0+.12*i,.3,.04,lo=2500),L+i*G/2,.17-.03*i,(-.6,0,.6)[i]); put(s,smp('Anvil_Hit2_v2_rr1_Mid',1.0+.12*i,.3,.05,lo=2500),L+i*G/2,.2)
    put(d,fm(n(0,2),.4,.08,3,.03),L+3*G,.13,.5); put(d,fm(n(0,3),.4,.06,2,.02),L+4.5*G,.06,-.5)
    x=hp(d.b+.5*wet(s.b,space('p',.38,.006,260,.6)),38); x=x+1.1*hp(x,1800,1)+.9*hp(x,5500,1); return np.tanh(1.3*x/np.abs(x).max())[int(.12*SR):]


def message(d):                                # one drop
    put(d,drop(400,1080,.3),0,1.); put(d,drop(200,420,.22),0,.5); return room(d,.4),1.


def purr(f,dur,rate=12.5):                     # the telephone: a soft low purr, shared by every sound about a call
    t=T(dur); q=osc(f,t); return st((np.sin(q)+.4*np.sin(1.3348*q)+.25*np.sin(2*q))*(1-.32*np.cos(2*np.pi*rate*t))*np.clip(t/.09,0,1)**1.3*np.clip((dur-t)/.16,0,1)**1.3)


def yoohoo(f0,f1):                             # somebody calls you from a distance: short and high, long and lower
    t=T(1.25); f=f0*(f1/f0)**np.clip((t-.19)/.07,0,1)*(1+.004*np.sin(2*np.pi*4.8*t)*np.clip((t-.35)/.3,0,1)); o=[]
    for s in (-1,1):
        q=osc(f*(1+s*.0016),t); o.append((np.sin(q)+.42*np.sin(2*q)+.10*np.sin(3*q)+.05*np.sin(4*q))*np.clip(t/.05,0,1)**1.3*(1-.55*np.exp(-((t-.21)/.035)**2))*np.exp(-np.maximum(t-.62,0)/.2)*tail(len(t),.1))
    return np.stack(o,1)


def call_incoming(d):                          # two calls over the purr, then a long rest
    for k in (0,20): put(d,yoohoo(n(10,2),n(7,2)),k*U,.8); put(d,yoohoo(n(10,1),n(7,1)),k*U,.25); put(d,purr(n(3,1),.85),k*U,.38)
    return room(d,.5,.8,'bel'),.8


def call_outgoing(d):                          # calling somebody: one long purr, then a rest
    put(d,purr(294,1.1),0,.7); return room(d,.35),.8


def call_joined(d):                            # somebody joins: one tone that opens
    t=T(.55); f=262*2**(5/12*np.clip((t-.04)/.16,0,1)**1.2); q=osc(f,t); put(d,st((np.sin(q)+.5*np.sin(2*q)*np.clip(t/.2,0,1)+.35*np.sin(3*q)*np.clip(t/.2,0,1))*env(t,.03,.14,.14)*tail(len(t),.06)),0,.7); return room(d,.4),.8


def call_waiting(d):                           # the same purr, once and short, a little higher
    put(d,purr(392,.36,17),0,.7); return room(d,.3),.8


def security(d):                               # a rough horn: short, then long and sinking. Two rounds
    for r,g in ((0,.85),(22,1.)):
        put(d,horn(220,.2,1300),r*U,.8*g); put(d,horn(220,1.0,1500,13.),(r+4)*U,1.*g); put(d,smp('Cajon_hit1_f_rr1',.8,.4,.1),(r+4)*U,.7*g)
    return room(d,.3),1.6


def battery_critical(d):                       # a motor that stalls: pitch and pulse both slow down
    t=T(1.65); u=t/1.65; f=420*2**(-2.1*u**1.3); q=osc(f,t); r=osc(17*(1-.82*u),t); g=np.clip(np.sin(r)*3+.6,0,1); x=sum(np.sin(k*q)/k**.8*(k%2*.7+.3) for k in range(1,6)); put(d,st(np.tanh(x)*g*np.clip(t/.01,0,1)*(1-.5*u)*tail(len(t),.08)),0,1.); return room(d,.2),1.5


def battery_low(d):                            # one tone that sags
    t=T(.75); q=osc(330*2**(-.95*np.clip((t-.1)/.6,0,1)**1.2),t); put(d,st((np.sin(q)+.5*np.sin(2*q)+.3*np.sin(3*q)+.12*np.sin(5*q))*env(t,.03,.25,.22)*tail(len(t),.1)),0,1.); return room(d,.25),1.2


def file_failed(d):                            # one thing that drops and stays down
    t=T(.32); q=osc(300*2**(-1.1*np.clip(t/.12,0,1)),t); put(d,st((np.sin(q)+.5*np.sin(2.4*q))*env(t,.002,.07)),0,.7); put(d,smp('LogDrumLo_MedM_v3_rr1_Sum',1.1,.4,.07),0,1.1); put(d,smp('Cajon_hit2_f_rr1',.9,.3,.06),0,1.); put(d,smp('Cabasa1_Rub_v1_rr1_Mid',1.,.12,.03,lo=900),0,.5)
    return room(d,.25),1.3


def timer(d):                                  # kitchen timer: tick, tock, tick, tock, and the spring runs off
    for i in range(8): put(d,smp('LogDrumHi_MedM_v3_rr1_Sum',(2.3,1.55)[i%2],.12,.03),i*2*U,1.05,(-.3,.3)[i%2]); put(d,smp('Claves1_Hit_v2_rr1_Mid',(1.,.7)[i%2],.1,.015),i*2*U,.4)
    for b in (16,):
        for i in range(30): t=b*U+i*.038; g=.75*(1-.6*i/30); put(d,smp('LogDrumHi_MedM_v3_rr1_Sum',2.3,.07,.02),t,g,(-.3,.3)[i%2]); put(d,smp('LogDrumHi_MedM_v3_rr1_Sum',3.1,.07,.02),t,g)
    return room(d,.3),1.4


def reminder(d):                               # one touch of glass that hangs in the air
    t=T(1.7); put(d,smp('glass1_D#4_Fast_1_Decay',.92,1.6,.55),0,1.)
    for s in (-1,1): q=osc(572*(1+s*.002),t); put(d,st((np.sin(q)+.3*np.sin(2.01*q))*env(t,.006,.5)*tail(len(t),.1)),0,.3,s*.7)
    return room(d,.6,.8,'gl'),1.


def felt(f,dur,dec,br):                        # soft mallet: no click, a warm tone that opens a little and sinks away
    t=T(dur); o=[]
    for s in (-1,1): q=osc(f*(1+s*.0012),t); o.append((np.sin(q)+br*.5*np.sin(2*q)*np.exp(-t/.5)+br*.3*np.sin(3*q+s)*np.exp(-t/.25)+br*.12*np.sin(5*q)*np.exp(-t/.12))*env(t,.022,dec)*tail(len(t),.15))
    return np.stack(o,1)
WAKE=((0,0),(6,5),(12,10),(20,5),(32,0),(38,5),(44,12),(54,10))


def alarm_clock(d,more=False):                 # waking up: a calm figure that climbs and rests, over a slow swell
    for i,(k,x) in enumerate(WAKE):
        p=(-.35,.35)[i%2]; put(d,felt(n(x,2),1.9,.55,.9 if more else .6),k*U,.62,p); put(d,smp('LogDrumLo_MedM_v2_rr1_Sum',n(x,2)/183,.5,.12,hi=1400),k*U+.004,.3,p)
        if more: put(d,felt(n(x,3),1.1,.3,.5),(k+3)*U,.3,-p); put(d,felt(n(x,2),1.,.3,.8),(k+2)*U,.3,p)
    for k,x in ((0,0),(32,-2)):
        L_=2.5; t=T(L_)
        for y,g in ((x,1.),(x+5,.6)):
            for s in (-1,1): q=osc(n(y,1)*(1+s*.002),t); put(d,st((np.sin(q)+.4*np.sin(2*q)+.15*np.sin(3*q))*np.sin(np.pi*t/L_)**1.5),k*U,.13*g,s*.6)
    if more:
        for k in range(0,64,8): put(d,smp('Cajon_hit1_f_rr1',.95,.3,.09,hi=900),k*U,.3); put(d,smp('LogDrumHi_MedM_v3_rr1_Sum',1.25,.25,.05,hi=2500),(k+4)*U,.3,.3)
    return room(d,.6,.9,'wk'),.8


def alarm_clock_more(d): return alarm_clock(d,True)


def servo(f0,f1,dur):
    t=T(dur); q=osc(f0*(f1/f0)**(t/dur),t); return st((np.sin(q)+.6*np.sin(3.02*q)+.4*np.sin(5.01*q))*(.6+.4*np.sin(2*np.pi*46*t))*np.clip(t/.02,0,1)*tail(len(t),.02))


def watch_started(d):                          # a lens: motor turns up, shutter snaps open
    put(d,servo(240,920,.34),0,.28); put(d,st(sweepnoise(.34,1200,6000,'w')),0,.28); put(d,smp('Anvil_Hit2_v2_rr1_Mid',1.5,.12,.015,lo=1200),.36,1.1,.2); return room(d,.2),1.3


def watch_stopped(d):                          # the lens closes: motor down, lid shut
    put(d,servo(700,130,.30),0,.3); put(d,smp('Cajon_hit2_f_rr1',.9,.3,.06),.31,1.3); put(d,smp('BrakeDrum1_YarnM_v3_rr1_Mid',.6,.3,.06,lo=150),.31,.8); return room(d,.2),1.3


def call_recording(d):                         # a recorder starts: key goes down, reels come up to speed, tape runs
    put(d,smp('Cajon_hit3_f_rr1',.85,.25,.04),0,1.2); put(d,smp('BrakeDrum2_Hammer1_v2_rr1_Mid',.9,.12,.02,lo=300),.012,.6); put(d,smp('claves_mf',.42,.12,.015),.03,.6)
    t=T(.95); up=1-np.exp(-t/.13); q=osc(70+190*up*(1+.012*np.sin(2*np.pi*7*t)),t); m=(np.sin(q)+.6*np.sin(2*q)+.45*np.sin(3*q)+.3*np.sin(5*q)); e=np.clip((t-.03)/.08,0,1)*np.clip((.95-t)/.4,0,1)
    put(d,st(m*e),0,.3); put(d,st(noise(.95,900,3800,'tape')*(.65+.35*np.sin(2*np.pi*9*t))*e*up),0,.55); return room(d,.15),1.1


def device_find(d):                            # whistles that shoot up, with a low partner for who hears high tones badly
    for k in (0,2,4,16,18,20):
        for a,b,g in ((620,1240,1.),(1900,3800,.5)): t=T(.13); q=osc(a*(b/a)**(t/.13)**.8,t); put(d,st((np.sin(q)+.3*np.sin(2*q))*np.clip(t/.004,0,1)*tail(len(t),.02)),k*U,g,(-.5,0,.5)[k//2%3])
    for k in (7,23): put(d,smp('LogDrumLo_MedM_v3_rr1_Sum',2.2,.3,.08),k*U,1.3); put(d,smp('Darbuka_1_hit_vl2_rr1',1.,.3,.05),k*U,.8)
    return room(d,.25),1.5


def listen_started(d):                         # a breath in
    x=sweepnoise(.42,500,3600,'br',.3); t=T(.42); put(d,st(x*(np.clip(t/.42,0,1)**1.3)),0,1.); q=osc(262*(1+.5*(t/.42)**2),t); put(d,st((np.sin(q)+.4*np.sin(2*q))*(t/.42)**2*tail(len(t),.03)),0,.22); return room(d,.2),1.


def done(d):                                   # a box that shuts softly and fits
    put(d,smp('LogDrumLo_MedM_v3_rr1_Sum',n(5,1)/183,.5,.13,hi=1800),0,1.); put(d,smp('Cajon_hit1_f_rr1',1.1,.3,.08,hi=900),0,.6); put(d,felt(n(5,1),.9,.24,.35),.004,.4); return room(d,.3),1.


def question(d):                               # a plucked string that is pulled up and keeps hanging: no landing
    t=T(1.1); f=n(0,1)*2**(4.98/12*np.clip((t-.12)/.3,0,1)**1.6); q=osc(f,t); put(d,st(sum(np.sin(k*q+k)*np.exp(-t*k/1.6)/k**.55*(k%3*.5+.3) for k in range(1,15))*env(t,.002,.4)*tail(len(t),.1)),0,.5); put(d,smp('claves_mf',.5,.1,.012),0,.25); return room(d,.45),1.


def refused(d):                                # a handle that does not give: locked
    for i in range(3): put(d,smp('BrakeDrum2_Hammer1_v2_rr1_Mid',.75-.05*i,.1,.022,lo=250,hi=3500),i*.042,.8-.2*i,(-.1,.1,0)[i])
    put(d,smp('Cajon_hit3_f_rr1',.7,.25,.05,hi=1500),.084,1.1); return room(d,.2),1.2


def lock(d):                                   # a bolt slides home
    put(d,st(sweepnoise(.12,2600,900,'bolt')*np.linspace(.3,1,int(.12*SR))),0,.35); put(d,smp('BrakeDrum2_Hammer1_v2_rr1_Mid',.6,.2,.035,lo=180),.12,1.); put(d,smp('Cajon_hit2_f_rr1',.8,.25,.05),.12,.9); return room(d,.2),1.2


def unlock(d):                                 # the bolt springs back and the room opens
    put(d,smp('BrakeDrum2_Hammer1_v2_rr1_Mid',1.15,.12,.02,lo=400),0,.9); put(d,st(sweepnoise(.24,700,3000,'open')*np.sin(np.pi*T(.24)/.24)),.01,.4); return room(d,.5),1.


def shutdown(d):                               # a large fan that runs down
    t=T(1.5); u=t/1.5; q=osc(210*2**(-2.*u**.8),t); put(d,st((np.sin(q)+.5*np.sin(2*q)+.3*np.sin(3*q))*(1-u)**1.4*np.clip(t/.03,0,1)),0,.6); put(d,st(sweepnoise(1.3,1800,200,'fan',.3)*(1-T(1.3)/1.3)**1.2),0,.5); return room(d,.35),1.


def connected(d):                              # a plug that clicks in
    put(d,smp('Claves1_Hit_v2_rr1_Mid',.55,.15,.02),0,.5); put(d,smp('BrakeDrum2_Hammer1_v2_rr1_Mid',1.5,.3,.06,lo=400),.05,1.); put(d,felt(n(0,3),.4,.1,.4),.05,.25); return room(d,.25),1.1


def disconnected(d):                           # the plug is pulled: it scrapes along the metal and pops free
    put(d,smp('Cabasa1_Rub_v1_rr1_Mid',1.3,.1,.08,lo=1500),0,.5); put(d,smp('BrakeDrum2_Hammer1_v2_rr1_Mid',.85,.3,.05,lo=250),.09,.6); t=T(.2); q=osc(620*2**(-1.5*np.clip(t/.07,0,1)),t); put(d,st(np.sin(q)*env(t,.002,.05)*tail(len(t),.03)),.09,.8); return room(d,.3),1.


def confirm(d): put(d,smp('LogDrumHi_MedM_v3_rr1_Sum',2.7,.12,.022),0,1.); put(d,smp('Claves1_Hit_v2_rr1_Mid',1.2,.08,.012),0,.5); return room(d,.1),1.


def cancel(d): put(d,smp('Cabasa1_Rub_v1_rr1_Mid',.8,.14,.04,lo=500,hi=4000),0,1.); return room(d,.12),1.


def select(d): put(d,smp('claves_mf',.7,.05,.008,lo=700),0,1.); return room(d,.08),1.


def toggle(d,a,b):                             # a small switch: the spring goes up or down
    t=T(.07); q=osc(a*(b/a)**np.clip(t/.03,0,1),t); put(d,st(np.sin(q)*env(t,.002,.014)*tail(len(t),.02)),0,.5); put(d,smp('Claves1_Hit_v2_rr1_Mid',b/900,.06,.01),.018,.6); return room(d,.1),1.


def toggle_on(d): return toggle(d,500,1000)


def toggle_off(d): return toggle(d,900,420)


def drop_(d): put(d,smp('Cajon_hit3_f_rr1',.8,.2,.04,hi=1500),0,1.); return room(d,.15),1.


def key_press(d): put(d,smp('Darbuka_3_hit_vl2_rr1',1.3,.04,.007,lo=400),0,1.); return room(d,.05),1.


def photo(d):                                  # a shutter: open and shut in one movement
    put(d,smp('Cabasa1_Hit_rr1_Mid',1.1,.06,.012,lo=900),0,.9); put(d,smp('BrakeDrum2_Hammer1_v2_rr1_Mid',1.9,.06,.01,lo=900),.045,.8); return room(d,.12),1.2


def call_ended(d):                             # the purr sinks and stops
    t=T(.42); q=osc(294*2**(-.75*(t/.42)**1.3),t); put(d,st((np.sin(q)+.4*np.sin(1.3348*q)+.25*np.sin(2*q))*(1-.32*np.cos(2*np.pi*15*t))*np.clip(t/.04,0,1)*(1-t/.42)**.8),0,.7); return room(d,.3),.8


def mic_muted(d):                              # a hand over the microphone
    t=T(.16); put(d,st(lowpassed(t)),0,1.); return room(d,.06),1.


def lowpassed(t): return bp(rng('hand').standard_normal(len(t)),90,500)*env(t,.01,.04)*tail(len(t),.03)


def listen_stopped(d):                         # a breath out
    x=sweepnoise(.36,2600,450,'bu',.3); t=T(.36); put(d,st(x*np.clip(t/.03,0,1)*(1-t/.36)**1.3),0,1.); return room(d,.2),1.


def name_heard(d):                             # somebody looks up: a whispered vowel that opens
    t=T(.36); u=t/.36; x=rng('whisper').standard_normal(len(t)); o=bp(x,350,650)*(1-u)+bp(x,750,1150)*u+.6*bp(x,1500,2400)*u; q=osc(330*(1+.3*u),t); put(d,st((o+.25*np.sin(q)*u)*np.sin(np.pi*u)**.8),0,.8); return room(d,.3),.9


# name: seconds to render, loudest 100 ms in LUFS
SOUNDS = {
    'startup': (0, -21.6), 'message': (.7, -29), 'reminder': (2.2, -26), 'timer': (2.75, -23), 'security': (3.5, -19),
    'battery.low': (1.1, -26), 'battery.critical': (1.9, -22.5), 'file.failed': (.7, -28), 'device.find': (2.56, -19),
    'call.incoming': (4.8, -24), 'call.outgoing': (4., -31), 'call.waiting': (.8, -31), 'call.joined': (.9, -30), 'call.recording': (1.1, -26),
    'watch.started': (.75, -25), 'watch.stopped': (.9, -27), 'listen.started': (.65, -28), 'alarm.clock': (5.12, -29), 'alarm.clock.more': (5.12, -22),
    'done': (1., -29), 'question': (1.4, -28), 'refused': (.5, -29), 'lock': (.6, -29), 'unlock': (.7, -28), 'shutdown': (1.8, -26),
    'connected': (.6, -30), 'disconnected': (.6, -30), 'confirm': (.35, -31), 'cancel': (.35, -33), 'select': (.25, -35),
    'toggle.on': (.3, -33), 'toggle.off': (.3, -33), 'drop': (.4, -32), 'key.press': (.2, -36), 'photo': (.35, -31),
    'call.ended': (.7, -31), 'mic.muted': (.35, -32), 'listen.stopped': (.6, -30), 'name.heard': (.6, -29),
}
LOOPS = {'call.incoming', 'call.outgoing', 'alarm.clock', 'alarm.clock.more', 'device.find'}


def render(name):
    dur, target = SOUNDS[name]
    if name == 'startup':
        x = startup()
    else:
        d = Mix(dur); make = {'drop': drop_}.get(name) or globals()[name.replace('.', '_')]; y, drive = make(d); x = sat(y, drive)
    x, _ = finish(x, target, .89)
    if name not in LOOPS:                          # stop where it has become inaudible, then fade for 40 ms
        w = PERIOD; r = np.sqrt((x[:len(x) // w * w] ** 2).mean(1).reshape(-1, w).mean(1)); x = x[:min(len(x), (int(np.flatnonzero(r > r.max() * .006)[-1]) + 3) * w)].copy(); m = min(len(x), 1920); x[-m:] *= np.linspace(1, 0, m)[:, None] ** 1.5
    d = rng('dither' + name + '.wav'); data = np.round(x * 32767 + d.random(x.shape) - d.random(x.shape)).astype('<i2').tobytes()
    frames = len(data) // 4; pad = -frames % PERIOD; data += bytes(pad * 4)
    (HERE.parent / 'pcm' / f'{name}.s16le').write_bytes(data)
    return name, {'target': target, **({'loop_ms': round(frames / 48)} if name in LOOPS else {}), 'ms': round(frames / 48), 'frames': frames, 'pad': pad,
                  'periods': (frames + pad) // PERIOD, 'asset': f'pcm/{name}.s16le', 'pcm_sha256': hashlib.sha256(data).hexdigest()}


if __name__ == '__main__':
    with Pool() as pool:
        made = dict(pool.imap(render, SOUNDS))
    events = json.loads((HERE / 'events.source.json').read_text())
    (HERE.parent / 'events.json').write_text(json.dumps([e | made[e['sound']] for e in events], indent=1) + '\n')
    print(len(events), 'events,', len(made), 'sounds')
