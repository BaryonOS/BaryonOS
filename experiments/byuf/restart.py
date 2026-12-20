"""Rehydrate a synthetic vault after simulated RAM loss. No physical power test."""
import os,subprocess,tempfile,shutil
from pathlib import Path
from bench import need
from contextlib import contextmanager

@contextmanager
def vault():
    with tempfile.TemporaryDirectory(dir='/dev/shm') as tmp:
        yield Path(tmp)/'key'

def run(op,file,key,*args):
    subprocess.run(['host/target/release/byuf',op,file,key,*args],check=True)

def persist(path,data):
    with path.open('xb') as f:
        f.write(data)
        f.flush()
        os.fsync(f.fileno())

def simulate(root):
    # The test supervisor represents the owner's out-of-band key custody.
    external=bytearray(32)
    try:
        f=root/'source.byuf';snapshot=root/'confirmed'
        with vault() as a:
            run('parity',f,a,'inputs/small')
            run('update',f,a,'inputs/small-edit.cbor')
            shutil.copyfile(f,snapshot)
            with (a/'provision').open('rb') as r:
                if r.readinto(external)!=32:raise ValueError("invalid test secret length")
                sealed=r.read()
                if len(sealed)!=76:raise ValueError("invalid recovery record")
            persist(root/'sealed',sealed)
            persist(root/'trusted-head',(a/'head').read_bytes())
            directory=os.open(root,os.O_DIRECTORY)
            try:os.fsync(directory)
            finally:os.close(directory)
            run('interrupt',f,a,'inputs/small/table.cbor','1555')
        assert not a.exists()
        with vault() as b:
            b.mkdir(mode=0o700)
            with (b/'provision').open('xb') as p:
                p.write(external)
                p.write((root/'sealed').read_bytes())
            shutil.copyfile(root/'trusted-head',b/'head')
            run('recover',f,b)
            need(f,snapshot)
            run('verify',f,b)
            run('export',f,b,root/'out')
            need(root/'out/table.cbor','inputs/small-edit.cbor')
            print('Vault rebuilt after simulated loss, 76-byte sealed blob + 48-byte trusted head + owner-held 32-byte secret, exact recovery')
    finally:
        external[:]=bytes(32)

if __name__=='__main__':
    if not __debug__:raise SystemExit("use Python without optimization")
    os.umask(0o077)
    with tempfile.TemporaryDirectory(dir='work') as tmp:simulate(Path(tmp))
