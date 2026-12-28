"""Host execution of Settings' production readiness code, with syscall stubs.

Requirement: a configured unpublished volume causes no clock/send/receive;
publication with the same held handles refreshes once. Descriptor-free profiles
retain bootstrap access. This does not prove native IPC or mount timing.
"""
from pathlib import Path
import json
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]


class SettingsReadiness(unittest.TestCase):
    def test_pending_constructor_and_background_wait_then_refresh_once(self):
        root = ROOT
        logs = root / "build/ready/settings"
        logs.mkdir(parents=True, exist_ok=True)
        target = root / "target/ready-settings-host"

        def run(name, command):
            result = subprocess.run(command, cwd=root, capture_output=True, text=True, timeout=600)
            log = logs / name
            log.write_text(result.stdout + result.stderr)
            self.assertEqual(result.returncode, 0, f"{command[0]} exit {result.returncode}; see {log}")
            return result.stdout

        raw = run("readiness-build.log", ["cargo", "+1.100.0", "build", "--locked", "--lib",
                  "--manifest-path", str(root / "sdk/examples/settings-volume/Cargo.toml"),
                  "--features", "native", "--target-dir", str(target), "--message-format=json"])
        artifacts = {}
        for line in raw.splitlines():
            data = json.loads(line)
            if data.get("reason") == "compiler-artifact":
                for name in data["filenames"]:
                    if name.endswith(".rlib"):
                        artifacts[data["target"]["name"]] = name
        source = (root / "sdk/examples/settings-volume/src/service.rs").read_text()

        def pick(first, after):
            start = source.index(first)
            return source[start:source.index(after, start)]

        actual = pick("fn passes()", "\n/// TEST-only") + pick("fn tick()", "\nfn reply(")
        construct = pick("    let media =", "    let mut from =")
        publish = pick("        let now = read_storage();", "        match native::receive(from)")
        program=r'''
use std::sync::Mutex;
use nieuw_os_sdk_runtime::{Handle,SendEndpoint,ReceiveEndpoint,Outgoing,peer::Storage};
use nieuw_os_settings_volume_example::{answers,proto::Service,VolumeMedia};
use volume_core::{client::{Client,Transport},wire,Status};
const LIMIT:u64=100;
mod support {
 use super::*;
 pub static WORDS:Mutex<[u64;128]>=Mutex::new([0;128]);
 pub fn word(at:u64)->u64{ WORDS.lock().unwrap()[at as usize/8] }
 pub fn put(at:u64,value:u64){ WORDS.lock().unwrap()[at as usize/8]=value; }
}
mod native {
 use super::*;
 pub static CALLS:Mutex<(u64,Vec<u64>,usize)>=Mutex::new((0,Vec::new(),0));
 #[derive(Debug)] pub struct Error;
 impl Error {pub fn is_again(&self)->bool{false}}
 pub fn monotonic_ticks()->Result<u64,Error>{let mut c=CALLS.lock().unwrap();c.0+=1;Ok(c.0)}
 pub fn send(to:SendEndpoint,_:&Outgoing)->Result<(),Error>{CALLS.lock().unwrap().1.push(to.handle().raw());Err(Error)}
 pub fn receive(_:ReceiveEndpoint)->Result<Received,Error>{CALLS.lock().unwrap().2+=1;Err(Error)}
 pub fn yield_now()->Result<(),Error>{panic!("unexpected yield")}
 pub fn close_received_caps(_:&Received)->Result<(),Error>{panic!("unexpected close")}
 pub struct Received;
 impl Received {pub fn cap_count(&self)->usize{0} pub fn sender(&self)->u64{0} pub fn tag(&self)->u64{0} pub fn payload(&self)->&[u8]{&[]}}
}
fn endpoint(at:u64,_:u64)->Handle{Handle::from_raw(support::word(at)).unwrap()}
'''+actual+r'''
fn scenario(mode:u8){
 *native::CALLS.lock().unwrap()=(0,Vec::new(),0);
 *support::WORDS.lock().unwrap()=[0;128];
 let held_send=(1<<32)|1; let held_receive=(1<<32)|2;
 support::put(32,9);support::put(176,44);support::put(64,held_send);support::put(56,held_receive);
 if mode==0 {support::put(216,held_send);support::put(224,held_receive);}
 if mode==1 {support::put(208,7);support::put(216,(1<<32)|3);support::put(224,(1<<32)|4);support::put(64,0);}
 let slot=3;let compositor=12;
'''+construct+r'''
 if mode!=0 {
   let calls=native::CALLS.lock().unwrap(); assert!(!calls.1.is_empty());
   assert!(calls.1.iter().all(|h|*h==if mode==1 {(1<<32)|3} else {held_send}));
   return;
 }
 assert_eq!(*native::CALLS.lock().unwrap(),(0,vec![],0));
 let _=service.media_mut().load();
 assert_eq!(*native::CALLS.lock().unwrap(),(0,vec![],0));
 let mut reports=nieuw_os_settings_volume_example::incidents::Reports::default();
 let publish_counts=|_: (u64,u64)|{};
 support::put(208,7);
 for _ in 0..2 {
'''+publish+r'''
  let calls=native::CALLS.lock().unwrap();
  assert_eq!(calls.1.len(),1,"one refresh stops at the injected first-send error");
  assert!(calls.1.iter().all(|h|*h==held_send));
  assert_eq!(calls.2,0);
 }
}
fn main(){scenario(0);scenario(1);scenario(2);}
'''
        with tempfile.TemporaryDirectory(dir=logs) as folder:
            path = Path(folder) / "readiness.rs"
            path.write_text(program)
            command = ["rustc", "+1.100.0", "--edition=2021", "-Cpanic=abort", str(path),
                       "-L", "dependency=" + str(target / "debug/deps"), "-o", str(path.with_suffix(""))]
            # Cached artifacts can live outside debug/deps; use Cargo's exact output paths.
            for directory in sorted({str(Path(value).parent) for value in artifacts.values()}):
                command += ["-L", "dependency=" + directory]
            for name in ("nieuw_os_sdk_runtime", "nieuw_os_settings_volume_example", "volume_core"):
                command += ["--extern", name + "=" + artifacts[name]]
            run("readiness-rustc.log", command)
            run("readiness-execution.log", [str(path.with_suffix(""))])


if __name__ == "__main__":
    unittest.main()
