"""Execute the actual installer READ hint fragments with explicit hardware stubs.

This checks bulk-read negotiation and role-page publication, not kernel lifecycle,
capability enforcement, MMIO or native timing. No decision logic is copied.
"""
from pathlib import Path
import re
import subprocess
import unittest

ROOT = Path(__file__).resolve().parents[1]


def item(source, marker):
    start = source.index(marker)
    opening = source.index("{", start)
    depth = 1
    end = opening + 1
    while depth:
        depth += (source[end] == "{") - (source[end] == "}")
        end += 1
    return source[start:end]


def constant(source, name):
    return re.search(rf"(?:pub )?const {name}: [^;]+;", source)[0]


class InstallerReadLimit(unittest.TestCase):
    def test_actual_producer_consumer_and_device_expression(self):
        kernel = (ROOT / "kernel/src/m2/m3/window_installer.rs").read_text()
        consumer = (ROOT / "sdk/examples/installer-service/src/main.rs").read_text()
        volume = (ROOT / "kernel/src/m2/m3/volume.rs").read_text()
        block = (ROOT / "sdk/runtime/src/block.rs").read_text()
        bootstrap = item(item(kernel, "pub fn manifest(s: &State)"),
                         "for (at, value) in [")
        link = item(kernel, "pub fn link(s: &State, comp:")
        relink = item(link, "for (at, value) in [(56, from_screen)")
        relink += next(line for line in link.splitlines()
                       if "put(s, VOLUME, LINK," in line)
        method = item(consumer, "fn read_limit(&self)")
        expression = item(volume, "pub(super) fn read_limit()")
        pair = item(volume, "fn virtio_read_pair(&self)")
        block_constants = "\n".join(constant(block, name) for name in
                                    ("SECTOR_SIZE", "RUN_MAX", "READ_RUN_MAX"))
        program = r'''
use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
const VOLUME:usize=0; const COMP:usize=1;
thread_local! { static PAGE:RefCell<[[u64;128];2]>=const{RefCell::new([[0;128];2])}; }
struct State;
fn put(_: &State, slot:usize, at:u64, value:u64){PAGE.with(|p|p.borrow_mut()[slot][at as usize/8]=value);}
fn word(_: &State, slot:usize, at:u64)->u64{PAGE.with(|p|p.borrow()[slot][at as usize/8])}
mod support {pub fn word(at:u64)->u64{super::word(&super::State,super::VOLUME,at)}}
mod nieuw_os_sdk_runtime { pub mod block {
''' + block_constants + r'''
}}
mod m5 {
 use super::*;
 use nieuw_os_sdk_runtime::block::RUN_MAX as RUN;
 pub static MODE:AtomicU64=AtomicU64::new(0);
 #[derive(Clone,Copy)] struct Geometry{sector_bytes:u32}
 struct Device{geometry:Option<Geometry>}
 impl Device{fn disk(&mut self)->Option<Geometry>{self.geometry}}
 struct DiskState{present:bool,device:Device}
 impl DiskState{fn device(&mut self)->Option<&mut Device>{self.present.then_some(&mut self.device)}}
 struct Port{disk:DiskState}
 struct Lane{nvme:Option<Port>,read_tail:Option<()>,device:Option<()>}
 impl Lane{
''' + pair + r'''
 }
 struct Runtime{lanes:[Lane;1]}
 pub fn zero_limit()->u64{77}
 fn runtime()->Runtime{
  let mode=MODE.load(Ordering::SeqCst);
  let virtio=mode>=3&&mode<=5;
  Runtime{lanes:[Lane{read_tail:(virtio&&mode!=4).then_some(()),device:(virtio&&mode!=5).then_some(()),nvme:(mode!=0&&!virtio).then_some(Port{disk:DiskState{present:mode!=1,device:Device{geometry:(mode!=2).then_some(Geometry{sector_bytes:mode as u32})}}})}]}
 }
''' + expression + r'''
}
''' + constant(consumer, "READ_LIMIT") + r'''
trait TargetRead {fn read_limit(&self)->usize;}
struct Disk;
impl TargetRead for Disk {
''' + method + r'''
}
mod producer {
 use super::*;
''' + "\n".join(constant(kernel, n) for n in
                 ("READ_LIMIT", "ZERO_LIMIT", "IMAGES", "MEDIUM", "TARGET", "SIZE", "LINK")) + r'''
 struct Identity;
 impl Identity{fn size(&self)->Option<u64>{Some(1234)}}
 pub fn bootstrap(s:&State){
  let (medium,images,target,entropy,init,identity)=(7,6,8,9,10,Identity);
''' + bootstrap + r'''
 }
 pub fn relink(s:&State){
  let (from_screen,to_screen,comp)=(20,21,22);
''' + relink + r'''
 }
}
#[test]
fn actual_fragments(){
 let s=State;
 // Explicit hardware stubs: pending/no device/no geometry/512/4096/other, and
 // virtio with a read pair/without a second page/without a device.
 for mode in [0,1,2,512,4096,1024,3,4,5]{
  m5::MODE.store(mode,Ordering::SeqCst);
  let expected=if mode==3 || cfg!(feature="native-window-session-net") && mode==512{8192}else{4096};
  PAGE.with(|p|*p.borrow_mut()=[[0;128];2]);
  producer::bootstrap(&s);
  assert_eq!(support::word(READ_LIMIT),expected);
  assert_eq!(Disk.read_limit() as u64,expected);
  assert_eq!(word(&s,VOLUME,112),0); // No WRITE metadata introduced.
  assert_eq!(word(&s,VOLUME,480),77);
  assert_eq!(word(&s,COMP,READ_LIMIT),0);
  // Restart/cold bootstrap must overwrite even a stale larger hint.
  put(&s,VOLUME,READ_LIMIT,8192);
  producer::bootstrap(&s);
  assert_eq!(support::word(READ_LIMIT),expected);
  producer::relink(&s);
  assert_eq!(support::word(READ_LIMIT),expected);
  assert_eq!(word(&s,VOLUME,112),0);
 }
 for hint in [0,1,4096,8191,8192,8193,u64::MAX]{
  put(&s,VOLUME,READ_LIMIT,hint);
  assert_eq!(Disk.read_limit(),if hint==8192{8192}else{4096});
 }
}
'''
        logs = ROOT / "build/readbatch/hint-host"
        logs.mkdir(parents=True, exist_ok=True)
        source = logs / "actual.rs"
        source.write_text(program)
        for name, cfg in (("native", ["--cfg", 'feature="native-window-session-net"']),
                          ("default", [])):
            exe = logs / name
            for phase, command in (
                ("compile", ["rustc", "+1.101.0", "--edition=2021", "--test", *cfg,
                             str(source), "-o", str(exe)]),
                ("run", [str(exe)]),
            ):
                result = subprocess.run(command, cwd=ROOT, capture_output=True,
                                        text=True, timeout=120)
                log = logs / f"{name}-{phase}.log"
                log.write_text(result.stdout + result.stderr)
                self.assertEqual(result.returncode, 0, f"see {log}")


if __name__ == "__main__":
    unittest.main()
