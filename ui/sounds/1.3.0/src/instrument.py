"""Original offline voices. All time parameters in seconds and all frequencies in Hz."""
import hashlib
from pathlib import Path
import numpy as np
from scipy import signal
from scipy.io import wavfile
import wave

SR = 48000
TAU = np.pi * 2
HOME = Path(__file__).resolve().parents[1]
F = 207.65235
def seed(label):
    return int.from_bytes(hashlib.sha256(('Baryon:1:'+label).encode()).digest()[:8], 'little')

def window(t, rise, fall):
    return np.sin(np.minimum(1,t/rise)*np.pi/2)**2 * np.sin(np.minimum(1,(t[-1]-t)/fall)*np.pi/2)**2

def filtered(x, band, mode='bandpass'):
    return signal.sosfilt(signal.butter(3,band,fs=SR,btype=mode,output='sos'),x,axis=0)

def unit(x):
    return x/(np.mean(x*x)**.5 + 1e-12)

def touch(t,f,u,exciter,edge):
    # A flexing shell. The travelling impulse drives modes with separate loss rates.
    hit = filtered(exciter,[260,3300])*np.exp(-u*33)
    impulse = np.exp(-u*95) + .27*hit
    body = 0.
    for r,level,loss in ((1,1,4.6),(2.016,.36,7),(2.743,.18,12),(4.15,.095,14),(5.62,.057,23),(7.7,.038,27)):
        if r*f>7000: continue
        pole = np.exp(-loss/len(t) + 1j*TAU*r*f/SR)
        response = signal.lfilter([1],[1,-pole],impulse).imag
        body += level*response/(max(abs(response).max(),1e-9))
    return (body + hit*.74 + .15*np.sin(TAU*f*.51*t)*np.exp(-u*16))*window(t,min(.0038,t[-1]*.07),t[-1]*.27)

def light(t,f,u,exciter,edge):
    # Two contracting phase trajectories, sharing a moving overtone after contact.
    p = TAU*f*t
    coat = unit(filtered(exciter,[max(150,f*.8),f*3.6]))
    grain = unit(filtered(exciter,21,'lowpass'))
    d = .19*edge*(1-np.exp(-u*6))+.012*grain
    spray = np.exp(-u*9)
    body = .56*np.sin(p-d+.43*np.sin(2*p+.61)*spray)+.44*np.sin(p+.71*d)
    body += (.37-.19*u)*np.sin(2*p+.26*np.sin(p*1.5+1.1)*np.exp(-u*5)+d*.5)
    body += .16*np.sin(3*p-.5*d+.4)*np.exp(-u*4)+.065*np.sin(5.005*p+1.3)*spray
    return (body+.047*coat*np.exp(-u*3))*np.exp(-u*2.35)*window(t,min(.085,t[-1]*.19),t[-1]*.64)

def dust(t,f,u,exciter,edge):
    # Many windowed packets reshape a noisy exciter into a pitched thread.
    x = np.zeros_like(t)
    for j in range(26):
        a,b,c = exciter[3*j:3*j+3]
        center = min(.86, .016+(.79*j/26)**1.37)
        q = int(center*len(t))
        n = min(len(t)-q,int(SR*(.013+.065*center+.008*abs(a))))
        if n<6: continue
        v=t[:n]
        spread = .081*b*(1-center)**3
        partial = (1,1.5,2,3,1,1,2.5)[j%7]
        z=TAU*f*partial*(v*(1+spread) + .0013*c*np.exp(-v*60))
        x[q:q+n] += np.sin(z+a)*np.hanning(n)*(.8+.2*np.sin(j)) / partial**.61
    reed=unit(filtered(exciter,[f*.91,f*1.15]))
    return (x*.47+reed*.14+.34*np.sin(TAU*f*t+edge*.7*np.exp(-u*6)))*np.exp(-2.2*u)*window(t,.008,t[-1]*.5)

def voice(key,f,n,rng,edge):
    t = np.arange(n)/SR
    u = t/t[-1]
    noise = rng.normal(size=n)
    if key=='t': return touch(t,f,u,noise,edge)
    if key=='l': return light(t,f,u,noise,edge)
    if key=='d': return dust(t,f,u,noise,edge)
    raise ValueError(key)

def sound(label,duration,score):
    rng = np.random.default_rng(seed(label))
    stereo = np.zeros((round(duration*SR),2))
    for key,start,pitch,length,level,pan,*bend in score:
        i = round(start*SR)
        n = min(len(stereo)-i,round(length*SR))
        assert i>=0 and n>200 and abs(pan)<.8
        sig=voice(key,F*pitch,n,rng,bend[0] if bend else 1)
        stereo[i:i+n] += sig[:,None] * level * np.array([1-pan,1+pan])
    return stereo

def kfilter(x):
    # BS.1770 nominal 48 kHz coefficients. Short sounds use no broadcast gate.
    y=signal.lfilter([1.53512485958697,-2.69169618940638,1.19839281085285],[1,-1.69065929318241,.73248077421585],x,axis=0)
    return signal.lfilter([1,-2,1],[1,-1.99004745483398,.99007225036621],y,axis=0)

def level(x,ms=80):
    p=np.sum(kfilter(x)**2,axis=1)
    n=min(len(x),SR*ms//1000)
    a=np.r_[0,np.cumsum(p)]
    return -.691+10*np.log10(1e-16+max(a[n:]-a[:-n])/n)

def master(x,target):
    x=filtered(filtered(x,72,'highpass'),7600,'lowpass')
    t=np.arange(len(x))/SR
    x*=window(t,.003,min(t[-1]*.21,.04))[:,None]
    return x * min(10**((target-level(x))/20), .29/np.max(np.abs(x)))

def pcm(x,bits,label):
    rng=np.random.default_rng(seed(label+'-pcm'+str(bits)))
    y=np.rint(x*2**(bits-1)+(rng.random(x.shape)-rng.random(x.shape))*(x!=0))
    assert np.abs(y).max()<2**(bits-1)
    if bits==16: return y.astype('<i2').tobytes()
    return y.astype('<i4',order='C').view(np.uint8).reshape(-1,4)[:,:3].tobytes()

def write(path,x,label):
    path.parent.mkdir(parents=True,exist_ok=True)
    with wave.open(str(path),'wb') as w:
        w.setparams((2,3,SR,0,'NONE','not compressed'))
        w.writeframes(pcm(x,24,label))
def read(path):
    sr,x=wavfile.read(path)
    assert sr==SR and x.ndim==2 and x.shape[1]==2 and x.dtype==np.int32
    return x/2147483648
