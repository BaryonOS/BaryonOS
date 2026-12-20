"""Dry single-key model for the registers in motifs.py. Synthetic string and board modes."""
import numpy as np
from scipy.signal import fftconvolve
from instrument import SR, TAU, seed, window, filtered, unit, master, HOME, write, read
from chamber import hz, midi
from motifs import TAKES, FLEX, phrase
from five import loudness, export_set

RELEASE = 680

def key(name, ms, velocity, label):
    f = hz(name)
    t = np.arange((ms+RELEASE)*48)/SR
    v = velocity/74
    # The unisons, strike point and response of a key stay the same between takes.
    key_rng = np.random.default_rng(seed('grand/'+name))
    rng = np.random.default_rng(seed(label))
    B = .00034*(f/305)**1.37
    contact = .127 + key_rng.uniform(-.009,.009)
    damper = np.maximum(0,t-ms/1000)
    x = np.zeros_like(t)
    for n in range(1,36):
        h = f*n*np.sqrt((1+B*n*n)/(1+B))
        if h>9800: break
        # The felt's finite contact patch suppresses the upper modes at soft dynamics.
        shape = np.sin(np.pi*n*contact)/np.sin(np.pi*contact)
        brightness = 1/(1+(h/(2290*v**.88))**2.35)
        bridge = np.interp(h,[200,300,470,650,850,1320,1750,2800,3800,7600],
                             [.87,.86,1,.95,1.1,.94,.85,.98,.79,.53])
        gain = shape * n**(-1.31) * brightness * bridge * key_rng.uniform(.74,1.15)
        phase = TAU*h*t + key_rng.uniform(-np.pi,np.pi)
        split = TAU*h*.00085*key_rng.uniform(.82,1.13)*t
        wave = .42*np.sin(phase)+.29*np.sin(phase-split-.5)+.29*np.sin(phase+1.23*split+.42)
        loss = (.55+.00029*h+.051*n)*key_rng.uniform(.81,1.28)
        env = (.58*np.exp(-loss*t)+.42*np.exp(-(4.8+2*n)*t))
        env *= 1-np.exp(-(6+n)*t)*key_rng.uniform(-.36,.39)
        # Energy remaining in the bridge outlives the directly damped string.
        env *= .72*np.exp(-(12+.47*n)*damper*(1-np.exp(-damper/.059)))+.28*np.exp(-4.6*damper)
        x += gain * env * wave
    x *= (1-np.exp(-t/.0054))
    # Hammer noise, coupled modes of the soundboard, soft mechanical release.
    z = rng.normal(size=t.size)
    knock = unit(filtered(z,[110,560]))*.22 + unit(filtered(z,[760,5200]))*.086
    x += knock*np.exp(-t*82)*window(t,.0022,.015)
    modes = np.random.default_rng(seed('board'))
    board = 0.
    for freq in np.geomspace(94,5100,63):
        freq *= modes.uniform(.974,1.026)
        motion = np.sin(TAU*freq*t+modes.uniform(-np.pi,np.pi))
        board += motion * np.exp(-t*(16+freq*.006))/(1+(freq/1200)**1.5)
    x += board*.046*window(t,.0032,.03)
    x += .004*unit(filtered(z,[95,610]))*np.exp(-damper*31)*np.minimum(1,damper/.022)
    return v**1.21*x*window(t,.0009,.055)

def bridge_response():
    # One stationary board, excited by all keys. Densely spaced modes split the decay.
    rng = np.random.default_rng(seed('piano/board'))
    t = np.arange(SR//2)/SR
    response = np.zeros_like(t)
    for mode in np.geomspace(88,4700,331):
        f = mode*rng.uniform(.984,1.016)
        phase = rng.uniform(-np.pi,np.pi)
        loss = rng.uniform(9,24)+f*.002
        response += np.sin(TAU*f*t+phase)*np.exp(-loss*t)*np.sqrt(f/480)/(1+(f/2100)**2)
    return response*window(t,.002,.07)/np.linalg.norm(response)

BOARD = bridge_response()

def take(number, notes):
    duration = notes[-1][1]+notes[-1][3]+RELEASE
    track = np.zeros(duration*48)
    for _,start,pitch,hold,pressure,_ in notes:
        note = key(pitch,hold,pressure,'piano/'+number+'/'+str(start))
        track[start*48:start*48+len(note)] += note
    track += .24*fftconvolve(track,BOARD)[:len(track)]
    return master(np.column_stack([track,track]), -20)

def render(folder, number, entry, flex=None):
    notes = phrase(entry, flex)
    x = take(number,notes)
    label = folder+'/'+number
    path = HOME/(label+'.wav')
    # Quiet tail blocks can cross the meter's gate after a gain change.
    trim = 0.
    for attempt in range(4):
        y = x*10**(trim/20)
        assert np.abs(y).max()<.35, (label, np.abs(y).max())
        write(path,y,label)
        level = loudness(path)
        if abs(level+25)<.12:
            break
        trim += -25-level
    else:
        raise ValueError((label,level))
    return dict(path=label+'.wav',id=number,family=folder.split('/')[-1],score=notes,
                tempo=entry[0],source=entry[1],offsets_ms=flex,label=label,seconds=len(x)/SR,
                model='dry piano',trim_dB=trim,integrated_LUFS=level)

def write_midi(path, item):
    """Single track, no pedal. Preserve the performed timing on the written grid."""
    tempo = round(60_000_000/item['tempo'])
    track = bytearray(b'\x00\xff\x51\x03'+tempo.to_bytes(3,'big')+b'\x00\xc0\x00')
    last = 0
    for _, start, pitch, hold, touch, _ in item['score']:
        for ms, status, value in [(start,0x90,touch),(start+hold,0x80,0)]:
            now = round(ms*960_000/tempo)
            delta = now-last
            assert 0<=delta<16384
            if delta>=128:
                track.append(128+(delta>>7))
            track.extend([delta%128,status,midi(pitch),value])
            last=now
    track.extend(b'\x00\xff\x2f\x00')
    path.write_bytes(b'MThd\x00\x00\x00\x06\x00\x00\x00\x01\x03\xc0MTrk'+len(track).to_bytes(4,'big')+track)

def concert():
    out = HOME/'motifs'
    items, timeline, tracks = [], [], []
    clock = 0
    for number, line in TAKES.items():
        item = render('motifs', number, line, FLEX[number])
        write_midi(out/(number+'.mid'),item)
        items.append(item)
        tracks.append(read(HOME/item['path']))
        ms = round(item['seconds']*1000)
        timeline.append((number,clock,ms))
        clock += ms+1700
    export_set(out,items,timeline,tracks)
    return items

if __name__=='__main__':
    concert()
