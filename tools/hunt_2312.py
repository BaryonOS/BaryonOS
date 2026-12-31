# Repeats firmware starts until one hangs; writes the state of the guest.
import sys,os,time,json,shutil,subprocess,select,threading
sys.path.insert(0,'tools')
from pathlib import Path
import run_virtio_snd as g
qemu,base,workers,end=sys.argv[1],Path(sys.argv[2]),int(sys.argv[3]),time.time()+float(sys.argv[4])
extra=sys.argv[5:]
F='/usr/share/OVMF/OVMF_%s.fd'
count=[0];hangs=[];times=[];lock=threading.Lock()
def one(w,n):
    d=base/f'w{w}'; shutil.rmtree(d,ignore_errors=True); (d/'esp').mkdir(parents=True)
    os.symlink(F%'CODE_4M',d/'OVMF_CODE.fd'); shutil.copy(F%'VARS_4M',d/'OVMF_VARS.fd')
    args=g.qemu_arguments('normal',qemu,'.',g.MACHINE)+extra
    args=[a.replace('fat:./esp','fat:esp') for a in args]
    t=time.time()
    p=subprocess.Popen(args,cwd=d,stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=open(d/'err','wb'))
    out=b''
    while b'BdsDxe' not in out:
        if select.select([p.stdout],[],[],1)[0]:
            b=os.read(p.stdout.fileno(),4096)
            if not b: break
            out+=b
        if time.time()-t>40:
            st=g.guest_state(d,p)
            with lock: hangs.append(1); json.dump(dict(t=t,out=out.decode(),state=st),open(base/f'hang-{len(hangs)}.json','w'),indent=1)
            break
    with lock: count[0]+=1; times.append(time.time()-t)
    p.kill(); p.wait(); p.stdout.close()
def work(w):
    n=0
    while time.time()<end and len(hangs)<5: one(w,n); n+=1
T=[threading.Thread(target=work,args=(w,)) for w in range(workers)]
[t.start() for t in T]
while any(t.is_alive() for t in T):
    time.sleep(60); print(count[0],len(hangs),round(sum(times)/max(1,len(times)),2),round(max(times or [0]),1),flush=True)
