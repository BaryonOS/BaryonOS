"""Five independent startup manuscripts. onset_ms/pitch/audible_ms/pressure_percent.
A trailing hyphen on a pitch requests a connected next attack in that line."""
from orchestra import *
from instrument import read
from chamber import lines as L
from pathlib import Path
import subprocess,json,re,csv

works={
 '01':('After the rain',5250,.41,L(
   ('piano','0/G4/1388/42 233/Bb4/1137/36 461/C3/1679/52 498/Eb4/1009/36 527/Ab4/1208/55 633/G3/1306/37 1035/G4/938/43 1511/Bb2/1458/38 1560/Eb4/977/34 1672/G4/837/29 2190/Ab2/980/44 2222/C4/796/39 2250/F4/772/32 2801/Bb2/908/43 2840/Ab3/744/34 2856/D4/743/32 3048/F4/901/28 3331/Eb2/1476/45 3398/G3/1438/41 3490/Bb3/1330/32 3565/Eb4/1297/30 3760/C5/1111/27 4012/Bb4/925/19'),
   ('bassbow','504/Ab3-/706/54 1090/Bb3-/513/56 1511/G3-/743/55 2159/F3-/503/57 2586/C4-/462/61 2950/Bb3-/519/50 3377/Eb3/1349/53'))),
 '02':('Kinship',3870,.31,L(
   ('clarinet','0/A4/196/56 209/C5-/184/43 342/B4-/198/41 481/A4/224/47 784/E4-/287/45 1029/G4/163/46 1277/B4/197/48 1494/A4-/275/45 1704/G4/162/37 1940/F#4-/262/42 2160/E4/186/47 2435/C4-/284/42 2643/B3-/268/46 2855/A3/625/56'),
   ('bassoon','486/A3/193/67 695/C4-/181/49 836/B3-/197/56 971/A3/208/56 1257/D3-/275/65 1467/E3/199/52 1709/G3/207/57 1944/D3/206/53 2151/C3/191/57 2396/D3-/277/59 2630/E3/203/56 2841/A2/649/73'),
   ('flute','1000/E5/163/44 1202/C5-/180/43 1341/D5-/211/45 1493/E5/217/41 1745/B4-/219/41 1924/A4/177/43 2144/G4-/206/46 2297/A4-/191/47 2446/B4/213/47 2670/C5-/244/48 2868/A4/589/51'),
   ('oboe','1515/C5/210/31 1766/B4/174/30 2016/D5-/274/30 2238/C5/201/36 2467/E4-/271/29 2685/G4-/236/33 2879/A4/514/28'))),
 '03':('One breath',5690,.61,L(
   ('tenor','0/G3-/1579/51 1455/Ab3-/957/45 2297/G3-/1706/56 3855/C4/1301/47'),
   ('alto','486/C4-/1073/50 1418/Db4-/931/43 2242/Eb4-/1058/54 3161/D4-/759/37 3795/C4/1311/45'),
   ('bass','1234/F3-/1217/48 2292/Eb3-/848/51 2999/Bb2-/929/46 3781/C3/1402/60'),
   ('soprano','1892/F4-/717/34 2477/G4-/974/42 3329/F4-/617/29 3817/G4/1210/38'),
   ('string','2764/Bb4-/813/17 3491/Ab4-/555/18 3905/G4/1168/18'))),
 '04':('A garden in five',3570,.37,L(
   ('wood','0/C5/339/54 146/D5/335/44 449/B4/345/56 738/G4/378/42 1191/A4/326/51 1484/E5/340/39 1640/C5/314/43 2063/G4/392/55 2376/B4/375/46 2669/C5/564/41'),
   ('pluck','14/F3/305/69 448/C4/239/46 743/E3/240/62 1039/B3/256/51 1486/D3/280/62 1918/A3/238/44 2224/G3/241/54 2517/C4/278/46 2673/F3/545/62'),
   ('pluck2','290/A4/195/43 590/F4/257/36 889/G4/244/42 1336/E4/209/44 1791/F4/249/43 2083/C4/204/47 2413/D4/210/42 2677/A4/392/28'),
   ('celeste','297/C6/578/35 891/B5/486/30 1177/A5/620/37 1769/F5/582/36 2221/G5/505/29 2530/E5/589/32 2698/G5/558/24'))),
 '05':('The far shore',5160,.52,L(
   ('horn','0/F#3-/980/40 898/E#3-/561/39 1366/F#3-/683/42 1952/F3-/888/45 2736/E3-/716/43 3363/D3/1256/43'),
   ('string','214/C#5-/664/38 793/G#4-/536/48 1228/A#4-/727/55 1869/C5-/566/49 2363/D5-/575/44 2844/B4-/649/44 3381/A4/1079/32'),
   ('bassbow','490/B2-/918/46 1327/F#2-/724/56 1951/Bb2-/885/61 2752/C3-/706/56 3355/G2/1263/69'),
   ('bow','802/D#4-/558/41 1269/C#4-/762/53 1955/D4-/628/41 2483/F4-/402/39 2784/G4-/662/46 3341/B3/1355/56'),
   ('oboe','1524/F#4-/476/26 1927/F4-/896/28 2730/E4-/763/26 3376/F#4/1076/22'),
   ('flute','2385/Bb4-/473/24 2782/G4-/702/29 3379/D5/1014/32'))),
}

def audition():
    for key,(title,ms,hall,score) in works.items():
        name='five/'+key
        x=master(perform(name,ms,score,hall),-20)
        write(HOME/('explorations/opening-drafts/'+key+'.wav'),x,name)
if __name__=='__main__':audition()

def loudness(path):
    report=subprocess.run(['ffmpeg','-hide_banner','-nostats','-i',str(path),'-af','ebur128=peak=true','-f','null','-'],
                          capture_output=True,check=True).stderr.decode().split('Summary:')[-1]
    return float(re.search(r'I:\s+(-?[0-9.]+) LUFS',report)[1])

def concert():
    out=HOME/'openings'
    out.mkdir(exist_ok=True)
    audition()
    items=[]
    clock=0
    tracks=[]
    timeline=[]
    for number,(title,ms,hall,draft) in works.items():
        key='five/'+number
        path='explorations/opening-drafts/'+number+'.wav'
        items.append(dict(path=path,id=number,family='opening-drafts',score=draft,label=key,
                          seconds=ms/1000,reflection=hall,concert=False,target=-20))
        notes=[]
        for part,on,n,d,v in draft:
            if number=='01' and part=='bassbow':v*=.79
            if number=='02' and on>=2840:v*=.84
            if number=='04' and part in ['pluck','pluck2']:v*=.83
            if number=='03' and part=='soprano':v*=.88
            if number=='05' and part=='horn':v*=.90
            notes.append((part,on,n,d,round(v,5)))
        if number=='01':hall=.47
        if number=='04':hall=.43
        x=master(perform(key,ms,notes,hall,True),-20)
        dest=out/(number+'.wav')
        write(dest,x,key)
        gain=-25-loudness(dest)
        x*=10**(gain/20)
        assert abs(x).max()<.355
        write(dest,x,key)
        result=loudness(dest)
        assert abs(result+25)<=.11
        tracks.append(read(dest))
        timeline.append((number,clock,ms))
        clock+=ms+1700
        items.append(dict(path='openings/'+number+'.wav',id=number,family='opening',title=title,
            score=notes,label=key,seconds=ms/1000,reflection=hall,concert=True,
            K80_before_match=-20,trim_dB=gain,integrated_LUFS=result))
    export_set(out,items,timeline,tracks)
    return items

def export_set(out,items,timeline,tracks,filename=None):
    (out/'scores.json').write_text(json.dumps(items,indent=2)+'\n')
    with (out/'timing.csv').open('w',newline='') as f:
        writer=csv.writer(f)
        writer.writerow(['number','start_ms','duration_ms'])
        writer.writerows(timeline)
    destination=out/(filename or f'01-{len(tracks):02d}.mp3')
    source=np.concatenate([x for track in tracks for x in (track,np.zeros((1700*48,2)))][:-1])
    subprocess.run(['ffmpeg','-nostdin','-v','error','-y','-f','f64le','-ar','48000','-ac','2','-i','pipe:0',
      '-map_metadata','-1','-c:a','libmp3lame','-b:a','320k','-id3v2_version','0','-write_id3v1','0',str(destination)],
        input=source.astype('<f8').tobytes(),check=True)
