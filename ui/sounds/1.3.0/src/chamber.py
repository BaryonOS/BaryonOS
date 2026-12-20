"""The Symphony of Matter. A small, sample-free chamber ensemble.
Events are (part, onset in ms, written pitch, sounding ms, pressure[, balance]).
Lower-case suffix '-' after a pitch is a rest-free tie into the next note of that voice.
"""
import re
from functools import lru_cache
import numpy as np
from scipy import signal
from instrument import SR,TAU,seed,window,master,write,HOME,unit,filtered
from scipy.signal import fftconvolve

# Spectral envelopes in absolute Hz preserve body resonances across the compass.
# centre pan, attack ms, release ms, vibrato rate, depth cents, pitch tilt, breath, resonance peaks
PART={
 'cello':(-.16,84,214,4.76,13,1.14,.043,((273,82,.8),(491,130,1.4),(1080,330,.68),(1950,510,.7))),
 'viola':(.14,77,184,5.51,16,1.08,.044,((383,90,.58),(660,174,1.1),(1300,270,.7),(2470,390,.92))),
 'silk':(.21,112,215,5.89,12,1.31,.048,((553,154,.54),(976,340,.71),(2472,490,1.1))),
 'reed':(.035,52,136,4.2,5,1.21,.032,((401,110,.78),(795,230,.86),(1460,282,.93))),
 'air':(-.05,55,167,5.15,9,1.63,.085,((700,240,.79),(1390,240,.79),(2360,573,.47))),
 'harp':(-.095,4,162,0,0,1.24,.036,((321,90,.41),(705,170,.95),(1730,440,.47))),
 'pizz':(.12,7,112,0,0,1.29,.061,((281,90,.8),(570,131,.91),(1170,310,.56))),
 'felt':(.015,9,182,0,0,1.41,.03,((345,90,.48),(653,113,.57),(1300,310,.43))),
}
pluck={'harp','pizz','felt'}

def midi(note):
    m=re.fullmatch(r'([A-G])([b#]?)([1-7])-?',note)
    assert m,note
    return (int(m[3])+1)*12+'C D EF G A B'.index(m[1])+{'b':-1,'':0,'#':1}[m[2]]

def hz(note):
    return 440*2**((midi(note)-69)/12)

def interp_noise(rng,t,frequency):
    k=np.arange(0,t[-1]+1/frequency,1/frequency)
    return np.interp(t,k,rng.standard_normal(len(k)))

def note(part,pitch,n,rng,connected,previous,colour,expressive=False):
    pan,attack,release,rate,depth,slope,breath,formants=PART[part]
    f=hz(pitch)
    t=np.arange(n)/SR
    u=t/t[-1]
    stroke=part in pluck
    attack=min(t[-1]*(.15 if stroke else .234),attack*.001)
    if connected and not stroke: attack*=.55
    release=min(t[-1]*.44,release*.001)
    if pitch.endswith('-'): release*=.48
    v=TAU*rate*t+rng.uniform(0,6.28)+.19*interp_noise(rng,t,3)
    amount=(1-np.exp(-6*u))*np.minimum(1,t/.225)
    port=0.
    if connected and not stroke:
        port=np.clip((midi(previous)-midi(pitch))*16,-42,42)*np.exp(-t/.014)
    deviation=port+depth*np.sin(v)*amount + interp_noise(rng,t,16)*(1.55 if not stroke else .24)
    deviation+=rng.uniform(-1.6,1.6)+(-7 if not stroke else 4)*np.exp(-t/.028)
    p=TAU*f*np.cumsum(np.exp2(deviation/1200))/SR
    z=rng.standard_normal(n)
    transient=unit(filtered(z,[630,3970]))
    grit=unit(filtered(z,[max(105,f*.72),f*1.32]))
    # Friction perturbs the bow speed, not the whole ensemble's pitch.
    bow=.006*unit(filtered(z,210,'lowpass')) if not stroke else 0
    string=part in ('cello','viola','silk')
    if expressive:
        section=TAU*f*.0028*t+.029*interp_noise(rng,t,4)
        width=.22+.73*np.sin(u*np.pi)
    low=0.
    high=0.
    for i in range(1,min(29,int(8600/f)+1)):
        variance=0
        if stroke:
            variance={'pizz':.00028,'harp':.000051,'felt':.000162}[part]
        r=i*(1+variance*i*i)
        if f*r>8650: break
        form=.58+sum(g*np.exp(-.5*((f*r-c)/width)**2) for c,width,g in formants)
        a=(form if i>1 else 1.24)/i**slope
        if part=='reed' and not i%2:a*=.19
        if part=='air' and i>3:a*=.57
        if stroke:
            a*=abs(np.sin(np.pi*i*(.18 if part=='harp' else .26)))*1.53
        if i>1:a*=colour
        phase=p*r+r*bow+.36*i+rng.uniform(-.6,.6)
        y=np.sin(phase)
        if stroke:
            y+=.38*np.sin(phase*1.0018+.49)
            y*=np.exp(-u*(2.85+.9*(part=='pizz')+.75*i))
        elif i>1:
            y*=1+.044*np.sin(v*.622+i*2.7)
            y+=.24*np.sin(phase*.9987+.33*i)
        if expressive:
            if stroke:
                y*=.84+.16*np.exp(-u*16)
                if i>=3:y*=1.24
            else:
                if string:
                    y=.74*y+.34*np.sin(phase+section*i+1.6*i)+.23*np.sin(phase-section*i-.71*i)
                    if i>=2:y*=width
                if i>2:y*=.61+.28*np.cos(u*4+i)
        if i<=2: low+=a*y
        else: high+=a*y
    shape=window(t,attack,release)
    if stroke:
        x=low+high+breath*transient*np.exp(-t/.012)
    else:
        swell=.75+.21*np.sin(np.pi*u)+.048*np.sin(v)*amount+.021*interp_noise(rng,t,11)
        tone=.61+.34*np.sin(np.pi*u)+.32*np.exp(-t/.069)
        noise=breath*(grit*.65+(.36+.83*np.exp(-t/.052))*transient)
        x=(low+high*tone+noise)*swell
    if expressive and not stroke:
        # A long stroke loses bow pressure. The final quarter is handed to the hall.
        x*=np.exp(-1.06*u)*(.81+.43*np.sin(np.pi*u**.69))
        x+=breath*(.54*transient*np.exp(-t*14)+.25*grit)*np.exp(-u*3)
    return x*shape

@lru_cache(maxsize=10)
def room(side):
    rng=np.random.default_rng(seed('hall/'+str(side)))
    t=np.arange(SR*12//10)/SR
    air=filtered(rng.normal(size=len(t)),[182,5100])
    air*=np.minimum(1,t/.057)**2*np.exp(-t*5.6)
    air[:807]=0
    air=air/np.linalg.norm(air)*.62
    for offset,gain in ((857,.34),(1283,.24),(1649,.21),(2221,.146),(3191,.094)):
        air[offset+side*141]+=gain
    return air

def chamber(label,ms,score,space=.32,colour=.73,expressive=False):
    stereo=np.zeros((ms*48,2))
    lasts={}
    for part,start,pitch,dur,pressure,*pos in score:
        assert 0<=start and dur>=22 and start+dur<=ms,(label,start,pitch,dur,ms)
        lastend,previous=lasts.get(part,(-100,'A4'))
        linked=previous.endswith('-') and -165<=start-lastend<=20
        lasts[part]=(start+dur,pitch)
        rng=np.random.default_rng(seed(f'{label}/{part}/{start}/{pitch}'))
        x=note(part,pitch,dur*48,rng,linked,previous,colour,expressive)
        balance=pos[0] if pos else PART[part][0]
        stereo[start*48:(start+dur)*48]+=pressure*x[:,None]*np.sqrt([1-balance,1+balance])
    # Linear field keeps isolated stems summable before the playback trim.
    for side in range(2):
        stereo[:,side]+=space*fftconvolve(stereo[:,side],room(side))[:len(stereo)]
    return stereo

def lines(*parts):
    result=[]
    for part,phrase in parts:
        for unit in phrase.split():
            at,key,length,velocity=unit.split('/')
            result.append((part,int(at),key,int(length),float(velocity)/100))
    return result

# Three approaches to becoming. Slurs are indicated by a trailing hyphen.
TRIOS={
 'estuary':(3840, lines(
    ('cello','0/D3-/725/58 638/A3-/562/58 1117/B3-/552/66 1584/G3-/493/61 1980/A3-/417/55 2300/D3/1150/78'),
    ('reed','306/F#4-/452/55 674/E4-/401/49 1001/D4-/522/57 1430/F#4-/400/58 1742/E4-/599/51 2220/D4/909/62'),
    ('silk','837/A4-/499/49 1258/B4-/336/51 1510/A4-/422/58 1844/C#5-/443/42 2207/F#4-/385/47 2508/A4/890/45'))),
 'canopy':(4090, lines(
    ('air','0/E5-/477/45 412/B4-/405/54 753/C#5-/671/61 1356/A4-/580/49 1840/G#4-/372/53 2148/B4-/676/61 2731/E5/851/40'),
    ('viola','396/E4-/529/46 835/A3-/455/65 1203/B3-/408/63 1520/C#4-/638/57 2091/F#4-/408/47 2413/E4/1059/51'),
    ('cello','1230/F#3-/522/51 1660/D3-/634/61 2220/E3-/538/55 2640/A2/1068/80'))),
 'invention':(3350, lines(
    ('harp','0/B3/1095/69 227/F#4/801/56 338/D4/980/60 906/E4/819/56 1240/A3/801/54 1761/B3/629/55 2097/F#4/775/45 2187/A4/891/29'),
    ('viola','467/E4-/375/51 770/B3-/267/50 968/G3-/521/52 1400/B3-/426/58 1753/A3-/416/53 2082/D4/914/61'),
    ('air','866/G4-/377/44 1176/D5-/273/46 1370/B4-/452/54 1748/E5-/286/37 1974/D5-/396/42 2298/A4/728/49'))),
}
def sketches():
    for name,(ms,score) in TRIOS.items():
        key='chamber/'+name
        x=chamber(key,ms,score,.39)
        write(HOME/('explorations/'+key+'.wav'),master(x,-20),key)
if __name__=='__main__': sketches()
