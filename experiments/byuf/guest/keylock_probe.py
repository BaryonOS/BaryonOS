"""Fresh disposable window-session image. Delay F10 until after mount and rendering."""
import json,shutil,subprocess,sys,tempfile,time
from pathlib import Path
if not __debug__: raise SystemExit('require assertions')
here=Path(__file__).resolve().parent
root=here.parents[2]
sys.path.insert(0,str(root/'tools'))
import run_window_session as win
from run_graphics import QmpPipe
import volume_disk as vd
source=Path(sys.argv[1]).resolve()
assert Path.cwd()==root and source.parent==(root/'build/run').resolve() and source.name.startswith('window-')
r=json.loads((source/'result.json').read_text())
assert r['source_sha256']==win.source_hash()
(here/'evidence').mkdir(exist_ok=True)
d=Path(tempfile.mkdtemp(prefix='after-mount-',dir=here/'evidence'))
print(d,flush=True)
for path,digest in r['immutable'].items():
    assert not Path(path).is_absolute() and '..' not in Path(path).parts
    (d/path).parent.mkdir(parents=True,exist_ok=True)
    shutil.copyfile(source/path,d/path)
    assert win.sha256(d/path)==digest
shutil.copyfile(d/'OVMF_VARS.template.fd',d/'OVMF_VARS.fd')
vd.create_image(d/'volume.img','empty')
win.check_image(d/'volume.img')
cmd=[shutil.which("qemu-system-x86_64"),"-L",".","-machine",win.qemu_machine(),"-accel","tcg,thread=single","-cpu","qemu64","-smp","1","-m","256M",
"-nodefaults","-display","none","-monitor","none","-serial","file:serial.txt","-nic","none","-no-reboot",
"-device","VGA,vgamem_mb=16,romfile=VGA.rom","-qmp","stdio","-device","isa-debug-exit,iobase=0xf4,iosize=0x04",
"-drive","if=pflash,unit=0,format=raw,readonly=on,file=OVMF_CODE.fd","-drive","if=pflash,unit=1,format=raw,file=OVMF_VARS.fd",
"-drive","if=virtio,index=0,format=raw,readonly=on,file=fat:esp","-object","rng-random,id=rng0,filename=/dev/urandom",
"-device","virtio-rng-pci,rng=rng0,id=rng,addr=0x6,disable-legacy=on,max-bytes=1048576,period=1000",
"-drive","if=none,id=volume,format=raw,cache=writeback,file=volume.img",
"-device","virtio-blk-pci,drive=volume,id=volblk,addr=0x5,disable-legacy=on,num-queues=1,queue-size=8,serial=NOS-SYSTEM-TEST"]
assert cmd==r['command'] and win.sha256(Path(cmd[0]))==r['qemu_sha256']
report=dict(command=cmd,scope="F10 after volume mount. No project key operation.",source=r['source_sha256'],checked=False)
with (d/'stderr.txt').open('wb') as err:
    p=subprocess.Popen(cmd,cwd=d,env=win.environment(),stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=err,bufsize=0)
    deadline=time.monotonic()+120
    q=QmpPipe(p,deadline)
    try:
        while p.poll() is None and time.monotonic()<deadline:
            data=(d/'serial.txt').read_bytes() if (d/'serial.txt').exists() else b''
            if b'WINDOW:VOLUME:FOREIGN:00000000000000000000' in data and b'WINDOW:INITMASK:00000000000000000031' in data:break
            time.sleep(.2)
        else: raise RuntimeError("no volume mount")
        time.sleep(8)
        q.command('screendump',{'filename':'before.ppm'})
        q.command('send-key',{'keys':[{'type':'qcode','data':'f10'}],'hold-time':30})
        try:p.wait(timeout=15)
        except subprocess.TimeoutExpired:
            q.command('screendump',{'filename':'after.ppm'})
            p.wait(timeout=45)
        win.check_keylock_shutdown((d/'serial.txt').read_bytes(),p.returncode)
        assert win.source_hash()==report['source']
        report['checked']=True
    finally:
        q.close()
        if p.poll() is None:p.kill();p.wait()
        report.update(qmp=q.trace,raw_qemu_exit=p.returncode)
        (d/'observation.json').write_text(json.dumps(report,indent=2))
        for shot in d.glob('*.ppm'):
            with shot.with_suffix('.png').open('wb') as out:
                subprocess.run(['pnmtopng',str(shot)],stdout=out,check=True)
print('Verified',report['checked'],p.returncode)
