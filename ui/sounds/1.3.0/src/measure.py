"""Decode, measure and cross-check every published sample. Offline, no audio device."""
from instrument import *
import subprocess, json, csv, re, itertools
from concurrent.futures import ThreadPoolExecutor

report=HOME/'records'
def db(x):return float(20*np.log10(max(x,1e-12)))
def rms(x):return np.sqrt(np.mean(x*x))
def digest(path): return hashlib.sha256(path.read_bytes()).hexdigest()
def command(*args):
    return subprocess.run(args,capture_output=True,check=True)
def metrics(x):
    mono=x.mean(axis=1)
    peak=abs(x).max()
    true=abs(signal.resample_poly(x,4,1,axis=0,window=('kaiser',8.6))).max()
    step=abs(np.diff(x,axis=0)).max()
    # Discontinuity screen: largest change of slope compared with first difference.
    delta2=abs(np.diff(x,n=2,axis=0)).max()
    freq,psd=signal.welch(mono,SR,nperseg=min(3072,len(x)))
    psd/=psd.sum()
    small=filtered(x,[350,5200])
    bandwidth=filtered(x,1700,'lowpass')
    return dict(sample_dBFS=db(peak),intersample_dBTP=db(true),K80=level(x),K400=level(x,400),rms_dBFS=db(rms(x)),
                dc_max=float(abs(x.mean(axis=0)).max()),step_vs_peak=step/peak,curvature_vs_peak=delta2/peak,
                edge_dBFS=db(max(abs(x[:12]).max(),abs(x[-12:]).max())),centroid_Hz=freq@psd,
                above1600_pct=100*psd[freq>1600].sum(),above4000_pct=100*psd[freq>4000].sum(),
                mono_delta=db(rms(mono)/rms(x)),correlation=np.corrcoef(x.T)[0,1],
                small_delta=level(small)-level(x),limited_delta=level(bandwidth)-level(x))
def measure_wav(row):
    rel=row['path']
    path=HOME/rel
    assert digest(path)==row['sha256']
    stream=json.loads(command('ffprobe','-v','error','-select_streams','a','-show_entries','stream=codec_name,channels,sample_rate,bits_per_sample,duration_ts','-of','json',str(path)).stdout)['streams']
    assert len(stream)==1
    s=stream[0]
    assert (s['codec_name'],s['channels'],int(s['sample_rate']),s['bits_per_sample'])==('pcm_s24le',2,48000,24)
    x=read(path)
    assert len(x)==s['duration_ts']==round(row['seconds']*SR)
    proc=command('ffmpeg','-hide_banner','-nostats','-xerror','-threads','1','-filter_threads','1','-i',str(path),'-af','ebur128=peak=true','-f','f64le','pipe:1')
    y=np.frombuffer(proc.stdout,dtype='<f8').reshape(-1,2)
    assert np.array_equal(x,y),rel
    summary=proc.stderr.decode().split('Summary:')[-1]
    measured=float(re.search(r'I:\s+(-?[0-9.]+) LUFS',summary)[1])
    tp=float(re.search(r'Peak:\s+(-?[0-9.]+) dBFS',summary)[1])
    return dict(path=rel,rate=48000,bits=24,channels=2,frames=len(x),sha256=row['sha256'],**metrics(x),
             ffmpeg_TP=tp,integrated_LUFS=measured if len(x)>=19200 and measured>-70 else '')
def measure_pcm(e):
    path=HOME/e['asset']
    b=path.read_bytes()
    assert len(b)==e['periods']*1920 and e['frames']+e['pad']==len(b)//4 and e['pad']<480
    assert not any(b[e['frames']*4:])
    x=np.frombuffer(b,dtype='<i2').reshape(-1,2)/32768
    y=read(HOME/e['master'])
    assert len(y)==e['frames'] and abs(y-x[:len(y)]).max()<=1.5/32768
    out=command('ffmpeg','-v','error','-xerror','-f','s16le','-ar','48000','-ac','2','-i',str(path),'-f','s16le','pipe:1')
    assert out.stdout==b
    return dict(path=e['asset'],rate=48000,bits=16,channels=2,frames=len(x),sha256=digest(path),**metrics(x),ffmpeg_TP='',integrated_LUFS='')
def features(key):
    x=read(HOME/key).mean(1)
    f,t,p=signal.stft(x,SR,nperseg=1920,noverlap=1440)
    # Absolute-time comparison of 20 log-spaced frequency bands, downsampled every 40 ms.
    feat=np.zeros((20,130))
    for j,(a,b) in enumerate(zip(np.geomspace(80,8000,21),np.geomspace(80,8000,21)[1:])):
        band=(abs(p[(f>=a)&(f<b)])**2).sum(axis=0)
        amp=np.sqrt(signal.convolve(band,np.ones(4)/4,mode='same').clip(min=0))[::4]
        feat[j,:len(amp)]=amp
    return feat.ravel()/np.linalg.norm(feat)
