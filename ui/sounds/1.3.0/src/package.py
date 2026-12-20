"""Build local Builder and Orbital archives in the sibling delivery directory."""
import csv, json, shutil, subprocess, tempfile, zipfile
from pathlib import Path
from compose import HOME, VERSION, digest
ROOT=HOME.parent/'delivery'
DATE=1797638400
def run(*args,**kwargs):
    return subprocess.run(args,check=True,stdout=subprocess.PIPE,**kwargs).stdout
def listing(root):
    return sorted(p for p in root.rglob('*') if p.is_file())
def manifest(root):
    (root/'SHA256SUMS').write_text(''.join(f'{digest(p)}  {p.relative_to(root)}\n' for p in listing(root)))
def package(work,name):
    root=work/name
    manifest(root)
    base='Baryon-OS-Sound-'+VERSION+'-'+name
    # Fixed timestamps and read-only permissions. Each image stands alone.
    for p in root.rglob('*'):
        if p.is_file():p.chmod(0o444)
    image=work/(base+'.sqfs')
    run('mksquashfs',root,image,'-processors','2','-quiet','-no-progress','-noappend','-all-root','-all-time',str(DATE),'-mkfs-time',str(DATE))
    check=work/('checked-'+name)
    run('unsquashfs','-quiet','-no-progress','-d',check,image)
    assert (check/'SHA256SUMS').read_bytes()==(root/'SHA256SUMS').read_bytes()
    run('sha256sum','-c','--quiet','SHA256SUMS',cwd=check)
    archive=work/(base+'.zip')
    with zipfile.ZipFile(archive,'w') as z:
        for p in listing(root):
            info=zipfile.ZipInfo(str(p.relative_to(root)),(2026,12,19,0,0,0))
            info.external_attr=0o100444<<16
            z.writestr(info,p.read_bytes(),compress_type=zipfile.ZIP_DEFLATED,compresslevel=6)
    with zipfile.ZipFile(archive) as z:
        assert z.testzip() is None
        assert z.namelist()==[str(p.relative_to(root)) for p in listing(root)]
        for p in listing(root):assert p.read_bytes()==z.read(str(p.relative_to(root)))
    print(name,len(listing(root)),'files checked from both archives')
    return [image,archive]
def builder(out):
    from page import DESIGN, CSS, FONT, NOTICE
    for folder in ('src','docs','native','masters','records','reference'):
        shutil.copytree(HOME/folder,out/folder,ignore=shutil.ignore_patterns('__pycache__','*.pyc'))
    for path in (CSS, FONT, NOTICE):
        dest=out/'reference/design'/path
        dest.parent.mkdir(parents=True,exist_ok=True)
        shutil.copyfile(DESIGN/path, dest)
    shutil.copyfile(HOME/'README.md',out/'README.md')
    return out

def orbital(out):
    (out/'sounds').mkdir(parents=True)
    shutil.copyfile(HOME/'docs/ORBΙTAL.md'.replace('Ι','I'),out/'README.md')
    timing=[]
    for e in json.loads((HOME/'native/events.json').read_text()):
        key=e['id']
        clip=out/'sounds'/(key+'.flac')
        data=(HOME/e['asset']).read_bytes()[:e['frames']*4]
        run('ffmpeg','-nostdin','-v','error','-f','s16le','-ar','48000','-ac','2','-i','pipe:0','-c:a','flac','-compression_level','8',clip,input=data)
        stream=json.loads(run('ffprobe','-v','error','-show_entries','stream=codec_name,channels,sample_rate,bits_per_raw_sample,duration_ts','-of','json',clip))['streams'][0]
        assert (stream['codec_name'],stream['channels'],int(stream['sample_rate']),int(stream['bits_per_raw_sample']),stream['duration_ts'])==('flac',2,48000,16,e['frames'])
        assert run('ffmpeg','-nostdin','-v','error','-xerror','-i',clip,'-f','s16le','pipe:1')==data
        timing.append({k:e[k] for k in ['id','name','meaning','text','equivalent','default','focus','reduced','priority','repeat_s','ms','arrival_ms','frames']}|dict(asset='sounds/'+clip.name,sha256=digest(clip)))
    with (out/'timing.csv').open('w',newline='') as f:
        w=csv.DictWriter(f,fieldnames=timing[0].keys());w.writeheader();w.writerows(timing)
    assert len(timing)==59
    print('59 FLAC streams decoded bit-exactly to unpadded PCM.')
    return out

def main():
    ROOT.mkdir(exist_ok=True)
    run('sha256sum','-c','--quiet','records/generated.sha256',cwd=HOME)
    with tempfile.TemporaryDirectory(dir=ROOT) as tmp:
        work=Path(tmp)
        builder(work/'Builder')
        orbital(work/'Orbital')
        files=package(work,'Builder')+package(work,'Orbital')
        hashes=work/('SHA256SUMS-'+VERSION)
        hashes.write_text(''.join(f'{digest(p)}  {p.name}\n' for p in files))
        for p in files+[hashes]:
            dest=ROOT/p.name
            if dest.exists():
                assert digest(dest)==digest(p),f'Preserve {dest.name}. Use a new version.'
        for p in files+[hashes]:
            dest=ROOT/p.name
            if not dest.exists():
                p.chmod(0o444)
                p.rename(dest)
            print(p.name,dest.stat().st_size,digest(dest))
        run('sha256sum','--quiet','-c',hashes.name,cwd=ROOT)
if __name__=='__main__':main()
