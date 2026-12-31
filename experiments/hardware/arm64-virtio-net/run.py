"""Trusted bare ARM net fixture: only inherited AF_UNIX sockets, no host network."""
import hashlib
import json
import os
from pathlib import Path
import selectors
import socket
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / 'tools'))
from common import BUILD
from net_test_peer import framed, FrameDecoder

MAC = bytes.fromhex('020000000007')
PEER = bytes.fromhex('020000000001')
MARKERS = b'BOOT\nECAM\nPREFLIGHT\nINIT\nFRAME60\nFRAME1514\nLINK_WAIT_DOWN\nLINK_DOWN\nLINK_WAIT_UP\nLINK_UP\nRESET\nRESTART\nFRESH\nRESET2\n'
PCI = '/pcie@10000000'
MAP = {
 ('/memory@40000000','reg'): '0 40000000 0 8000000',
 (PCI,'reg'): '40 10000000 0 10000000',
 (PCI,'bus-range'): '0 ff', (PCI,'linux,pci-domain'): '0',
 (PCI,'ranges'): '1000000 0 0 0 3eff0000 0 10000 2000000 0 10000000 0 10000000 0 2eff0000 3000000 80 0 80 0 80 0',
 ('/pl011@9000000','reg'): '0 9000000 0 1000',
}

def verify_version(value):
 if value.split()[:4] != ['QEMU','emulator','version','10.2.1']: raise ValueError('QEMU 10.2.1 required')

def frame(length, rx=False):
 return (MAC + PEER if rx else PEER + MAC) + b'\x88\xb5' + bytes((i*17+length)&255 for i in range(length-14))

def verify_map(get):
 for (node,key),value in MAP.items():
  if get(node,key,True) != value: raise ValueError(f'Unexpected FDT {node} {key}')
 if get('/psci','method',False) != 'hvc': raise ValueError('PSCI conduit')

def command(binary, absent, fd=None, qmp=None, dump=False):
 args=['qemu-system-aarch64','-no-user-config','-nodefaults','-accel','tcg','-cpu','cortex-a57','-m','128M','-smp','1','-nic','none','-display','none','-monitor','none','-serial','stdio','-kernel',str(binary),'-machine','virt-10.2'+(',dumpdtb=map.dtb' if dump else '')]
 if not absent:
  if fd is None: raise ValueError('owned inherited socket required')
  args += ['-netdev',f'socket,id=net0,fd={fd}','-device','virtio-net-pci,netdev=net0,id=net,addr=07.0,disable-legacy=on,mac=02:00:00:00:00:07,romfile=']
 if qmp: args += ['-qmp',f'unix:{qmp},server=on,wait=off']
 return args

def sources():
 paths=[ROOT/'drivers/virtio-net',ROOT/'crates/virtio-core']
 return sorted([p for base in paths for p in (base/'src').rglob('*.rs')]+[base/'Cargo.toml' for base in paths]+[ROOT/'drivers/virtio-net/examples/arm64_net.rs',ROOT/'tools/net_test_peer.py',Path(__file__),Path(__file__).with_name('guest.rs'),Path(__file__).with_name('start.ld')])
def hashes(paths): return {str(p.relative_to(ROOT)):hashlib.sha256(p.read_bytes()).hexdigest() for p in paths}
def verify(absent, uart, packets):
 if uart != (b'BOOT\nABSENT\n' if absent else MARKERS): raise ValueError('whole guest trace')
 if packets != ([] if absent else [frame(n) for n in (60,1514,60)]): raise ValueError('whole TX packet oracle')

def remaining_timeout(deadline):
 remaining=deadline-time.monotonic()
 if remaining<=0: raise TimeoutError('fixture deadline')
 return min(2,remaining)

class QmpReader:
 def __init__(self,connection):
  self.connection=connection;self.pending=bytearray()
 def read(self,deadline):
  while True:
   self.connection.settimeout(remaining_timeout(deadline))
   newline=self.pending.find(b'\n')
   if newline>=0:
    if newline>=65536: raise ValueError('QMP line budget')
    line=bytes(self.pending[:newline]);del self.pending[:newline+1]
    return json.loads(line)
   if len(self.pending)>=65536: raise ValueError('QMP line budget')
   data=self.connection.recv(min(4096,65536-len(self.pending)))
   if not data: raise EOFError('partial QMP response')
   self.pending.extend(data)

def qmp_request(connection,reader,deadline,name,arguments=None):
 if name not in ('qmp_capabilities','set_link'): raise ValueError('QMP command')
 connection.settimeout(remaining_timeout(deadline))
 connection.sendall(json.dumps({'execute':name,'arguments':arguments or {}}).encode()+b'\n')
 while True:
  response=reader.read(deadline)
  if 'error' in response: raise ValueError(response)
  if 'return' in response: return response

def peer_send(peer,packet,deadline):
 peer.settimeout(remaining_timeout(deadline))
 peer.sendall(framed(packet))

def reap(process):
 if process.poll() is None:
  try:
   process.kill()
   process.wait(timeout=2)
  except (OSError,subprocess.TimeoutExpired) as error:
   raise RuntimeError(f'unreaped QEMU child PID {process.pid}') from error

def cleanup(process,qmp,peer):
 try: reap(process)
 finally:
  try:
   if qmp: qmp.close()
  finally:
   try: process.stdout.close()
   finally: peer.close()

def run(binary, absent):
 (BUILD/'run').mkdir(parents=True,exist_ok=True)
 directory=Path(tempfile.mkdtemp(prefix='arm64-net-',dir=BUILD/'run')).resolve()
 version=subprocess.check_output(['qemu-system-aarch64','--version'],text=True,timeout=5).splitlines()[0]
 verify_version(version)
 (directory/'qemu-version.txt').write_text(version+'\n')
 source=hashes(sources());guest=directory/'guest.bin';guest.write_bytes(binary.read_bytes())
 (directory/'sources.json').write_text(json.dumps(source,indent=2)+'\n')
 peer,child=socket.socketpair(socket.AF_UNIX,socket.SOCK_STREAM)
 try:
  with (directory/'dump.log').open('wb') as log:
   subprocess.run(command(guest,absent,child.fileno(),dump=True),cwd=directory,pass_fds=(() if absent else (child.fileno(),)),stdout=log,stderr=subprocess.STDOUT,timeout=10,check=True)
  def get(node,key,hexadecimal):
   return subprocess.check_output(['fdtget',*(['-tx'] if hexadecimal else []),str(directory/'map.dtb'),node,key],text=True,timeout=5).strip()
  verify_map(get)
  uart=bytearray();packets=[];decoder=FrameDecoder();pending=bytearray();actions=[]
  with tempfile.TemporaryDirectory(prefix='armnet-qmp-') as short, (directory/'stderr.log').open('wb') as err:
   qmp_path=Path(short)/'qmp.sock'
   process=subprocess.Popen(command(guest,absent,child.fileno(),None if absent else qmp_path),cwd=directory,pass_fds=(() if absent else (child.fileno(),)),stdout=subprocess.PIPE,stderr=err)
   child.close();qmp=None;reader=None
   try:
    deadline=time.monotonic()+30
    if not absent:
     while not qmp_path.exists():
      if process.poll() is not None or time.monotonic()>=deadline: raise TimeoutError('QMP startup')
      time.sleep(.01)
     qmp=socket.socket(socket.AF_UNIX,socket.SOCK_STREAM);qmp.settimeout(remaining_timeout(deadline));qmp.connect(str(qmp_path));reader=QmpReader(qmp);reader.read(deadline)
     def request(name,arguments=None):
      response=qmp_request(qmp,reader,deadline,name,arguments)
      actions.append({'command':name,'arguments':arguments or {},'response':response})
     request('qmp_capabilities')
    with selectors.DefaultSelector() as select:
     select.register(process.stdout,selectors.EVENT_READ,'uart')
     if not absent: select.register(peer,selectors.EVENT_READ,'packet')
     while process.poll() is None:
      if time.monotonic()>=deadline: raise TimeoutError('guest/peer deadline')
      for key,_ in select.select(.1):
       if key.data=='packet':
        data=peer.recv(4096)
        if not data: select.unregister(peer);continue
        for packet in decoder.feed(data):
         if len(packets)>=3 or packet!=frame((60,1514,60)[len(packets)]): raise ValueError('unexpected TX bytes')
         packets.append(packet)
         peer_send(peer,frame(len(packet),True),deadline)
       else:
        data=os.read(process.stdout.fileno(),4096)
        if not data: select.unregister(process.stdout);continue
        uart.extend(data);pending.extend(data)
        if len(uart)>8192: raise ValueError('serial budget')
        while b'\n' in pending:
         line,_,tail=pending.partition(b'\n');pending[:]=tail
         if line==b'LINK_WAIT_DOWN': request('set_link',{'name':'net','up':False})
         if line==b'LINK_WAIT_UP': request('set_link',{'name':'net','up':True})
     uart.extend(process.stdout.read(8193));rc=process.wait(timeout=2)
     if rc: raise ValueError(f'guest exit {rc}')
    decoder.finish();verify(absent,bytes(uart),packets)
   finally:
    cleanup_failed=False
    try: cleanup(process,qmp,peer)
    except BaseException:
     cleanup_failed=True
     raise
    finally:
     try:
      (directory/'uart.log').write_bytes(uart)
      (directory/'packets.bin').write_bytes(b''.join(framed(p) for p in packets))
      (directory/'qmp.json').write_text(json.dumps(actions,indent=2)+'\n')
     except OSError as error:
      if not cleanup_failed: raise
      print(f'failure diagnostics could not be retained: {error}',file=sys.stderr)
  if hashes(sources())!=source: raise ValueError('source changed')
  artifacts={p.name:hashlib.sha256(p.read_bytes()).hexdigest() for p in directory.iterdir() if p.is_file()}
  (directory/'artifacts.json').write_text(json.dumps(artifacts,indent=2)+'\n')
  print(f'{directory} absent={absent} raw_exit=0 trace/packets=PASS',flush=True)
 finally: peer.close();child.close()

if __name__=='__main__':
 binary=Path(sys.argv[1]).resolve();run(binary,True);run(binary,False)
