"""Independent, bounded Files routing observation. No claim of native decryption."""
import hashlib, json, os, re, shutil, subprocess, sys, tempfile, time
from pathlib import Path
if not __debug__: raise SystemExit('require assertions')
here=Path(__file__).resolve().parent
root=here.parents[2]
sys.path.insert(0,str(root/'tools'))
import run_materiaal_probe as ui
import volume_disk as vd
assert Path.cwd()==root
build=ui.BUILD
frozen=ui.source_hash()
bound=ui.validate_build(build,frozen,'keyboard')
(here/'evidence').mkdir(exist_ok=True)
d=Path(tempfile.mkdtemp(prefix='files-routing-',dir=here/'evidence'))
print(d,flush=True)
for src,name in zip((*ui.firmware(),Path('/usr/share/seabios/vgabios-stdvga.bin')),('OVMF_CODE.fd','OVMF_VARS.fd','VGA.rom')):
    shutil.copyfile(src,d/name)
for name,digest in bound['expected'].items():
    (d/name).parent.mkdir(exist_ok=True,parents=True)
    shutil.copyfile(build/name,d/name)
    assert ui.sha256(d/name)==digest
raw=bytearray(vd.empty_image_bytes())
sectors=(here/'fixture/sectors').read_bytes()
assert len(sectors)==vd.VOLUME_SECTORS*vd.SECTOR
start=vd.FIRST*vd.SECTOR
raw[start:start+len(sectors)]=sectors
(d/'volume.img').write_bytes(raw)
ui.check_image(d/'volume.img')
sealed=(here/'fixture/report.bin').read_bytes()
assert sealed.startswith(b'BYUF') and sealed in sectors
cmd=ui.qemu_arguments(shutil.which('qemu-system-x86_64'),ui.qemu_machine(),'pipe','keyboard')
report={'command':cmd,'scope':'unprivileged Files open refusal only','source':frozen,'sealed':ui.sha256(here/'fixture/report.bin'),'bytes':len(sealed),'frames':{}}
with (d/'stderr.txt').open('wb') as err:
    p=subprocess.Popen(cmd,cwd=d,env=ui.environment(),stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=err,bufsize=0)
    deadline=time.monotonic()+175
    q=ui.QmpPipe(p,deadline)
    def capture(name,pressed):
        while p.poll() is None and time.monotonic()<deadline:
            data=(d/'serial.txt').read_text(errors='replace') if (d/'serial.txt').exists() else ''
            rows=re.findall(r'MATERIAAL:SNAPSHOT:BEGIN\n(.*?)MATERIAAL:SNAPSHOT:END',data,re.S)
            if rows:
                snap={k:int(v) for k,v in re.findall(r'MATERIAAL:(\w+):(\d+)',rows[-1])}
                if snap.get('READY')==1 and snap.get('KEYS',0)>=pressed and (pressed==0 or snap.get('ERRORS')==1):
                    assert snap['SCREEN']==1 and snap['DRAFT_BYTES']==snap['DRAFT_DIRTY']==snap['SAVE_ACKS']==0 and snap['OBJECT']==2**64-1
                    assert snap['ERRORS']==int(pressed!=0)
                    q.command('screendump',{'filename':name+'.ppm'})
                    report['frames'][name]=snap
                    print(name,snap['FRAMES'],snap['KEYS'],snap['ERRORS'],flush=True)
                    return
            time.sleep(.15)
        raise RuntimeError('No matching frame for '+name)
    try:
        capture('files',0)
        for key in ['tab']*4+['ret']:
            q.command('send-key',{'keys':[{'type':'qcode','data':key}],'hold-time':30})
            time.sleep(.32)
        capture('refusal',5)
        q.command('quit')
        p.wait(timeout=10)
        assert p.returncode==0
        assert ui.source_hash()==frozen
        assert (d/'volume.img').read_bytes()==raw
        report['volume_unchanged']=True
    finally:
        q.close()
        if p.poll() is None: p.kill();p.wait()
        report.update(qmp=q.trace,raw_qemu_exit=p.returncode)
        (d/'observation.json').write_text(json.dumps(report,indent=2))
for name in report['frames']:
    with (d/(name+'.png')).open('wb') as output:
        subprocess.run(['pnmtopng',str(d/(name+'.ppm'))],check=True,stdout=output)
