"""One-off editorial listening sequences. Offline only. No transport or policy implementation."""
import json,subprocess
import numpy as np
from compose import HOME,read,write,save,digest,SR
from measure import metrics

def listening():
    events={e['id']:e for e in json.loads((HOME/'native/events.json').read_text())}
    preview=HOME/'listening'
    preview.mkdir(exist_ok=True)
    time=0
    reel=[]
    for k in ('startup','notice','message','device.connected','device.disconnected','error','recovered','timer','shutdown'):
        reel.append((time,k))
        time+=events[k]['ms']+605
    tests={'Symphony-of-Matter':reel,
        'desk':[(0,'device.connected'),(1430,'message'),(3350,'device.disconnected'),(5040,'file.failed'),(7400,'recovered')],
        'interrupt':[(0,'timer'),(780,'battery.critical'),(3750,'security')],
        'setup':[(0,'install.ready'),(1600,'install.failed'),(3730,'recovery.ready'),(6200,'recovered')],
        'hands':[(0,'select'),(552,'toggle.on'),(1360,'drop'),(2320,'confirm'),(3570,'toggle.off'),(4800,'lock'),(6430,'unlock')]}
    sheets={}
    for name,cues in tests.items():
        wave=np.zeros(((cues[-1][0]+events[cues[-1][1]]['ms']+120)*48,2))
        for i,(at,key) in enumerate(cues):
            y=read(HOME/events[key]['master'])
            if i+1<len(cues) and len(y)>(cues[i+1][0]-at)*48:
                assert events[cues[i+1][1]]['priority']>events[key]['priority']
                y=y[:(cues[i+1][0]-at)*48]
                y[-960:]*=np.cos(np.linspace(0,np.pi/2,960))[:,None]**2
            wave[at*48:at*48+len(y)]=y
        assert metrics(wave)['intersample_dBTP']<-9
        file=preview/(name+'.wav')
        write(file,wave,name)
        sheets[name]=dict(cues_ms=cues,frames=len(wave),sha256=digest(file))
        print(name,len(wave)/SR,'s')
    save(preview/'timeline.json',sheets)
    wav=preview/'Symphony-of-Matter.wav'
    mp3=wav.with_suffix('.mp3')
    subprocess.run(['ffmpeg','-v','error','-nostdin','-y','-i',str(wav),'-map_metadata','-1','-c:a','libmp3lame','-b:a','320k','-id3v2_version','0','-write_id3v1','0',str(mp3)],check=True)
    x=read(wav)
    b=subprocess.check_output(['ffmpeg','-v','error','-xerror','-i',str(mp3),'-f','f64le','pipe:1'])
    y=np.frombuffer(b,dtype='<f8').reshape(-1,2)
    assert x.shape==y.shape and np.corrcoef(y.ravel(),x.ravel())[0,1]>.995
    print('MP3 decode verified')
if __name__=='__main__':listening()
