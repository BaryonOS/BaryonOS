"""Local instrumental models for five independent scores. No oscillator loops or sample assets."""
from chamber import *
from chamber import note as string_note

# Instrument locations are near-centre. Formants are design parameters, not measurements.
PAN={'piano':.07,'wood':-.18,'celeste':.22,'bassoon':-.18,'oboe':.09,'flute':.21,
     'clarinet':-.06,'alto':-.2,'soprano':.18,'tenor':-.095,'bass':.05,
     'horn':-.21,'bow':.14,'bassbow':-.08,'string':.22,'pluck':-.18,'pluck2':.17}
# relative stiffness, loss per second, high partial damping, impact length, strike position
KEYS={'piano':(.000133,1.67,.184,.0029,.132),'wood':(0,5.63,.37,.0036,.18),'celeste':(0,2.4,.285,.00193,.29)}
# Absolute frequency resonances, width, gain. Excitation = source plus pressure noise.
VOWEL={'soprano':(5.5,17,((795,101,1),(1250,154,.68),(2800,210,.43))),
       'alto':(5.3,15,((545,77,1),(1050,143,.86),(2680,233,.33))),
       'tenor':(5.19,16,((478,80,1),(943,125,.67),(2470,212,.35))),
       'bass':(4.79,11,((417,71,1),(873,115,.76),(2220,211,.31)))}
PIPE={'bassoon':(4.54,5,((477,78,1.34),(704,122,.86),(1705,255,.55))),
      'oboe':(5.62,10,((888,155,.9),(1390,221,1.52),(2480,271,.45))),
      'flute':(5.24,10,((680,180,.39),(1420,175,.32),(2660,350,.16))),
      'clarinet':(4.39,4,((421,101,.74),(1122,178,.74),(1880,257,.44))),
      'horn':(4.43,6,((342,117,1.12),(624,179,1.6),(1302,340,.56)))}

def struck(part,f,t,pressure,rng,concert):
    stiffness,loss,hfd,tc,pos=KEYS[part]
    # Time-limited hammer/contact pulse. Softer pressure and lower notes give longer contact.
    tc*=((290/f)**.28)*(1.12-.43*pressure)
    if concert:
        tc*={'piano':.33,'wood':.225,'celeste':.27}[part]
        if part=='wood':loss*=.7
    L=max(10,int(tc*SR))
    force=np.sin(np.linspace(0,np.pi,L))**(1.65+pressure)
    force=force/force.sum()
    z=rng.standard_normal(len(t))
    x=np.zeros(len(t))
    ratios={'wood':(1,4.027,10.17,16.9),'celeste':(1,2.978,5.41,8.94,12.53)}.get(part,range(1,28))
    for j,k in enumerate(ratios):
        freq=f*k*np.sqrt((1+stiffness*k*k)/(1+stiffness))
        if freq>8800:break
        # Complex impulse response of a damped normal mode, convolved with the hammer force.
        fall=loss*(f/300)**.29+hfd*k**1.25
        if part=='wood' and j:fall*=1.6
        exposed=np.sin(np.pi*(j+1)*pos)
        strength=exposed/(1+j)**(.83 if part=='piano' else 1.11)
        if part=='piano':strength*=1+.34*np.exp(-((freq-841)/266)**2)
        for detune,weight in ([(0,1),(-1.3,.51),(1.72,.44)] if part=='piano' else [(0,1)]):
            pole=complex(-fall,TAU*freq*2**(detune/1200))
            response=np.dot(force,np.exp(-pole*np.arange(L)/SR))
            x+=strength*weight*(response*np.exp(pole*t)).imag
            # At impact only the already applied part of the force can excite the string.
            x[:L]+=strength*weight*(np.exp(pole*t[:L])*(np.cumsum(force*np.exp(-pole*t[:L]))-response)).imag
    # Return from a small resonant sounding board. Gain is fixed independently of note level.
    board=0
    for freq,q in [(197,3),(438,4),(931,5),(1802,4)]:
        board+=signal.lfilter(*signal.iirpeak(freq,q,SR),x)
    hit=unit(filtered(z,[300,2900]))*.051*np.exp(-t*101)*window(t,.002,.013)
    return (.84*x+.21*board+hit)*window(t,.0013,min(t[-1]*.4,.211))

def wind(part,f,t,rng,pressure,slur,previous):
    sung=part in VOWEL
    rate,cents,body=(VOWEL if sung else PIPE)[part]
    u=t/t[-1]
    snap=(part=='oboe' or part=='bassoon') and not slur
    rise=min(t[-1]*.25,.126 if sung else .022 if snap else .071 if part=='horn' else .046)
    if slur:rise*=.5
    fall=min(t[-1]*.38,.214 if sung else .109)
    amp=window(t,rise,fall)
    p=.73+.24*np.sin(np.pi*u**.86)+.036*interp_noise(rng,t,8)
    if snap:p*=np.exp(-u*.87)
    if part=='horn':p*=.66+.36*np.sin(np.pi*u**1.3)
    noise=rng.standard_normal(len(t))
    air=unit(filtered(noise,[700,4470]))
    x=0.
    group=[-4.1,.2,3.8] if sung else [0]
    for detune in group:
        v=rate*t*TAU*(1+.015*detune)+rng.uniform(-np.pi,np.pi)+interp_noise(rng,t,5)*.24
        c=detune+np.sin(v)*cents*np.sin(np.minimum(1,t*3)*np.pi/2)+interp_noise(rng,t,15)*1.71
        if slur:c+=np.clip(18*np.log2(previous/f)*12,-51,51)*np.exp(-t/.017)
        else:c+=(-13 if sung else 5)*np.exp(-t/.028)
        phase=TAU*f*np.cumsum(np.exp2(c/1200))/SR+rng.uniform(-.45,.45)
        for i in range(1,min(28,1+int(8200/f))):
            a=sum(g*np.exp(-.5*((f*i-fc)/width)**2) for fc,width,g in body)
            if sung:
                a=(.135+1.39*a)/i**1.06
                if i==1:a+=.29
            else:
                a=(.5+a)/i**(1.06 if part in ('oboe','horn') else 1.3)
                if i==1:a=.94
                if part=='flute' and i>=2:a*=.51
                if part=='clarinet' and not i%2:a*=.17
                if part=='horn' and i>1:a*=.73
            bright=(.89 if sung else .7)+pressure*.41
            source=np.sin(i*phase+.21*i+np.sin(v*.54+i)*.093)
            x+=a*source*(bright*p if i>1 else 1)
    if sung:x*=.51
    turbulence=.071 if part=='flute' else .028
    return (x*p+turbulence*air*(.48+np.exp(-t*27)))*amp

def perform(label,ms,score,space=.48,concert=False):
    mix=np.zeros((ms*48,2))
    lasts={}
    for part,on,key,d,pressure in score:
        assert 0<=on and d>=50 and on+d<=ms and 0<pressure<=1,(part,key,d)
        rng=np.random.default_rng(seed(f'{label}/{part}/{on}/{key}'))
        end,prev=lasts.get(part,(-500,'A4'))
        slur=prev.endswith('-') and -202<=on-end<=40
        lasts[part]=(on+d,key)
        t=np.arange(d*48)/SR
        f=hz(key)
        if part in KEYS:y=struck(part,f,t,pressure,rng,concert)
        elif part in VOWEL or part in PIPE:y=wind(part,f,t,rng,pressure,slur,hz(prev))
        else:
            body={'bow':'viola','bassbow':'cello','string':'silk','pluck':'pizz','pluck2':'pizz'}[part]
            y=string_note(body,key,len(t),rng,slur,prev,.47+pressure*.3,True)
        if concert and part in KEYS:
            y*= {'piano':1.26 if f>=300 else .78,'wood':1.14,'celeste':1.06}[part]
        if concert and part in PIPE and d>500:
            y*=np.exp(-.51*t/t[-1])
        pan=PAN[part]
        mix[on*48:(on+d)*48]+=y[:,None]*pressure*np.sqrt([1-pan,1+pan])
    for side in range(2):
        wet=fftconvolve(mix[:,side],room(side))[:len(mix)]
        mix[:,side]+=wet*space
    return mix
