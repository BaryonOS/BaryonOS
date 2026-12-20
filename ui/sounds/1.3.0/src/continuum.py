"""One score for the 01 and 08 commission. No input audio or tempo conversion."""
import json,subprocess
import numpy as np
from scipy.signal import fftconvolve
from instrument import SR, HOME, TAU, seed, write, read, level, master, unit, window, filtered
from chamber import hz, interp_noise, room
from trio import voice
from five import loudness

# Score in concert pitch. A phrase is an onset, pitch and dynamic weight per note.
# The same bow continues through the whole phrase. Each key or pluck is struck once.
PICKUP=[(0,'F#4',58),(146,'A4',64),(308,'E5',75)]
RETURN=[(840,'C#5',63),(1026,'B4',60),(1186,'A4',63),(1490,'E4',60),(2014,'F#4',67)]
BOW_END=3360
LENGTH=3820
ROOM=.36

def viola(phrase, release):
    """Continuous phase, shared bow pressure, short retakes, a fixed resonating body."""
    rng=np.random.default_rng(seed('continuum/viola'))
    start=phrase[0][0]
    t=np.arange((release-start)*48)/SR
    times=np.array([(at-start)/1000 for at,_,_ in phrase])
    pitch=np.array([hz(p) for _,p,_ in phrase])
    weights=np.array([v/70 for _,_,v in phrase])
    speed=5.28+.17*interp_noise(rng,t,4)
    vib=np.sin(TAU*np.cumsum(speed)/SR)
    cents=1.6*interp_noise(rng,t,7)+vib*np.interp(t,[0,.24,.63,1.08,1.7,2.4,t[-1]],[0,11,7,5,11,12,4])
    # Finger placement is short. No portamento between the large jumps.
    freq=np.full_like(t,pitch[0])
    pressure=np.ones_like(t)
    for i,edge in enumerate(times[1:],1):
        gap=.018 if abs(pitch[i]-pitch[i-1])<70 else .007
        pos=np.clip((t-edge)/gap+.5,0,1)
        freq+=(pitch[i]-pitch[i-1])*(.5-.5*np.cos(np.pi*pos))
        pressure*=1-.255*np.exp(-((t-edge)/.031)**2)
    u=t/t[-1]
    pressure*=np.interp(t,times+.069,weights)
    pressure*=np.interp(t,[0,.27,.54,.88,1.12,1.53,1.65,1.98,2.25,t[-1]],[.78,1,.76,.93,.87,.95,.78,1,.76,.37])
    pressure*=1+.036*interp_noise(rng,t,8)
    noise=rng.standard_normal(len(t))
    phase=TAU*np.cumsum(freq*2**(cents/1200))/SR+.006*unit(filtered(noise,225,'lowpass'))
    x=np.zeros_like(t)
    pos=.058+.008*np.sin(2.6*t)+.002*interp_noise(rng,t,5)
    for n in range(1,20):
        f=freq*n
        power=np.interp(f,[150,270,342,409,528,640,788,965,1280,1680,2190,2810,3800,5600,8100],
                       [.27,.85,1.05,.82,.87,1.01,.71,.79,.64,.59,.77,.58,.31,.16,0])
        a=power*np.sinc(pos*n)/n**1.09
        a*=rng.uniform(.86,1.12)*(1+.058*np.sin(.5*vib+n*.61+t*4))
        if n>2:a*=.57+.44*pressure
        x+=a*np.sin(phase*n+rng.uniform(-2.2,2.2))
    texture=.024*unit(filtered(noise,[530,5460]))+.018*unit(filtered(noise,[320,1340]))
    x+=texture*(.80+.88*np.exp(-t*18)+.21*interp_noise(rng,t,13))
    return x*pressure*window(t,.118,.91)

def score():
    melody=PICKUP+RETURN
    arrival=melody[-1][0]
    inner=melody[-3][0]
    fifth,root='A3','D3'
    # Instrument, onset, pitch, hold duration, touch, pan, relative level (K80 dB).
    parts=[('piano',0,'F#4',171,58,-7,-4),('piano',146,'A4',207,64,-7,-2),
           ('harp',0,'F#4',1210,59,-27,-7),('harp',146,'A4',1360,64,-27,-6),
           ('piano',308,'E5',507,75,-7,-1),('cello',318,'F#3',1060,61,-12,-10),
           ('strings',inner-85,fifth,3280-inner+85,57,-4,-10),
           ('cello',arrival-32,root,3460-arrival+32,64,-11,-6)]
    for i,(at,n,touch) in enumerate(melody[3:],3):
        if i==4:continue  # The viola alone carries the passing B.
        length=melody[i+1][0]-at if i+1<len(melody) else 830
        gain=-3 if i==3 else (-10 if i==len(melody)-1 else -7 if i==len(melody)-2 else -6)
        if i==3:length+=104
        parts.append(('felt' if i>=5 else 'piano',at,n,length,touch,-7,gain))
    parts.append(('harp',arrival+8,'A4',1330,49,-27,-15))
    return melody,parts

def mix():
    melody,parts=score()
    x=np.zeros((48*LENGTH,2))
    def add(y,at,pan,gain):
        stereo=y[:,None]*np.sqrt([1-pan/100,1+pan/100])
        x[at*48:at*48+len(y)]+=stereo*10**((gain-level(stereo))/20)
    add(viola(melody[2:],BOW_END),melody[2][0],12,-1)
    for k,at,pitch,d,v,pan,gain in parts:
        add(voice(k,pitch,d,v,f'continuum/{k}/{at}/{pitch}'),at,pan,gain)
    direct=x.copy()
    for c in range(2):
        x[:,c]+=ROOM*fftconvolve(.84*direct[:,c]+.16*direct[:,1-c],room(c))[:len(x)]
    return master(x,-20)

def render(path,label):
    x=mix()
    gain=0.
    for _ in range(4):
        y=x*10**(gain/20)
        assert np.max(abs(y))<.355
        write(path,y,label)
        lu=loudness(path)
        if abs(lu+25)<.12:return gain,lu
        gain+=-25-lu
    raise ValueError((path,lu))

def concert():
    path=HOME/'continuum/01-08.wav'
    label='continuum/silk'
    gain,lu=render(path,label)
    melody,parts=score()
    item=dict(family='continuum',id='01-08',path='continuum/01-08.wav',label=label,
              score=melody,viola=melody[2:],bow_end_ms=BOW_END,parts=parts,
              space=ROOM,trim_dB=gain,seconds=LENGTH/1000,integrated_LUFS=lu)
    path.with_name('score.json').write_text(json.dumps(item,indent=2)+'\n')
    subprocess.run(['ffmpeg','-nostdin','-v','error','-y','-i',str(path),'-map_metadata','-1',
                    '-c:a','libmp3lame','-b:a','320k','-id3v2_version','0','-write_id3v1','0',
                    str(path.with_suffix('.mp3'))],check=True)
    return [item]

def check(results):
    path=HOME/'continuum/01-08.wav'
    info=json.loads(path.with_name('score.json').read_text())
    x=read(path)
    assert 3.5*SR<=len(x)==LENGTH*48<=4*SR
    assert info['viola']==info['score'][2:] and info['bow_end_ms']>info['score'][-1][0]
    assert [n for _,n,_ in info['score']]==['F#4','A4','E5','C#5','B4','A4','E4','F#4']
    assert all(at!=1026 for _,at,*_ in info['parts'])
    assert {k for k,*_ in info['parts']}=={'piano','felt','harp','strings','cello'}
    r=next(r for r in results if r['path']==info['path'])
    assert abs(r['integrated_LUFS']+25)<.12 and r['intersample_dBTP']<-9 and r['mono_delta']>-.75
    assert r['curvature_vs_peak']<.4 and r['step_vs_peak']<.6 and r['above4000_pct']<4
    raw=subprocess.check_output(['ffmpeg','-v','error','-xerror','-i',str(path.with_suffix('.mp3')),
                                 '-f','f64le','pipe:1'])
    preview=np.frombuffer(raw,dtype='<f8')
    assert preview.size==x.size and np.corrcoef(preview,x.ravel())[0,1]>.995
    print('Recomposition timing, score, level, peaks, mono, WAV and MP3 PASS')

if __name__=='__main__': concert()
