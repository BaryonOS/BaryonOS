"""Host execution of Settings' production readiness code, with syscall stubs.

Requirement: a configured unpublished volume causes no volume clock/send/receive;
AUTH reads report pending until publication. Publication with the same held handles
refreshes once before AUTH reads. Descriptor-free profiles retain bootstrap access.
This does not prove native IPC or mount timing.
"""
from pathlib import Path
import json
import os
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]


class SettingsReadiness(unittest.TestCase):
    def test_pending_constructor_and_background_wait_then_refresh_once(self):
        root = ROOT
        logs = root / "build/ready/settings"
        logs.mkdir(parents=True, exist_ok=True)
        target = Path(os.environ.get("CARGO_TARGET_DIR", root / "target/ready-settings-host"))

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
        publish = pick("        let now = read_storage();", "        let busy = sign_in.turn(")
        sign_in = pick("/// The channel of the authentication service.",
                       "\n/// A separate private channel;")
        preferences = (root / "sdk/examples/settings-volume/src/preferences.rs").read_text()
        first = preferences.index("#[derive(Default)]\npub struct AuthSettlement")
        last = preferences.index("\nimpl<T: Transport> Volume", first)
        settlement = "mod preferences {\n" + preferences[first:last] + "\n}\n"
        auth_start = source.index("                    let auth_ok =")
        auth_ok = source[auth_start:source.index(";", auth_start) + 1]
        loop_start = source.index("        match native::receive(from) {")
        branch_start = source.index("                let answer =", loop_start)
        branch_end = source.index("            // The settings go first:", branch_start)
        compositor_branch = source[branch_start:branch_end].rsplit("            }", 1)[0]
        auth_turn = pick("        let busy = sign_in.turn(", "        match native::receive(from)")
        program=r'''
use std::sync::Mutex;
use nieuw_os_sdk_runtime::{Handle,SendEndpoint,ReceiveEndpoint,Outgoing,peer::Storage};
use nieuw_os_settings_volume_example::{answers,proto::Service,records::{self,Records},VolumeMedia};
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
 pub static AUTH:Mutex<(Option<u64>,Vec<Vec<u8>>)>=Mutex::new((None,Vec::new()));
 pub static MODE:Mutex<u8>=Mutex::new(0);
 #[derive(Debug)] pub struct Error(bool);
 impl Error {pub fn is_again(&self)->bool{self.0}}
 pub fn monotonic_ticks()->Result<u64,Error>{let mut c=CALLS.lock().unwrap();c.0+=1;Ok(c.0)}
 pub fn send(to:SendEndpoint,message:&Outgoing)->Result<(),Error>{
  CALLS.lock().unwrap().1.push(to.handle().raw());
  if to.handle().raw()==(1<<32)|6 {
   AUTH.lock().unwrap().1.push(message.as_bytes()[64..64+records::SIZE].to_vec());return Ok(());
  }
  if *MODE.lock().unwrap()!=0 {Ok(())} else {Err(Error(false))}
 }
 pub fn receive(from:ReceiveEndpoint)->Result<Received,Error>{
  CALLS.lock().unwrap().2+=1;
  if from.handle().raw()==(1<<32)|5 {
   if let Some(id)=AUTH.lock().unwrap().0.take() {
    return Ok(Received{sender:42,tag:records::TAG,body:records::Message{op:records::OP_READ,id,epoch:1,status:0,side:0,revision:0,total:0,offset:0,data:&[]}.encode().to_vec()});
   }
  }
  match *MODE.lock().unwrap(){1=>Err(Error(true)),2=>Ok(Received{sender:0,tag:0,body:vec![]}),_=>Err(Error(false))}
 }
 pub fn yield_now()->Result<(),Error>{assert_eq!(*MODE.lock().unwrap(),1);Ok(())}
 pub fn close_received_caps(_:&Received)->Result<(),Error>{panic!("unexpected close")}
 pub struct Received {sender:u64,tag:u64,body:Vec<u8>}
 impl Received {pub fn cap_count(&self)->usize{0} pub fn sender(&self)->u64{self.sender} pub fn tag(&self)->u64{self.tag} pub fn payload(&self)->&[u8]{&self.body}}
}
fn endpoint(at:u64,_:u64)->Handle{Handle::from_raw(support::word(at)).unwrap()}
'''+actual+settlement+sign_in+r'''
fn auth_available(sign_in:&SignIn, storage:&Storage)->bool {
'''+auth_ok+r'''
 auth_ok
}

fn scenario(mode:u8){
 *native::CALLS.lock().unwrap()=(0,Vec::new(),0);
 *support::WORDS.lock().unwrap()=[0;128];
 let held_send=(1<<32)|1; let held_receive=(1<<32)|2;
 support::put(32,9);support::put(176,44);support::put(64,held_send);support::put(56,held_receive);
 if mode==0 || mode==3 {support::put(216,held_send);support::put(224,held_receive);}
 if mode==1 {support::put(208,7);support::put(216,(1<<32)|3);support::put(224,(1<<32)|4);support::put(64,0);}
 let slot=3;let compositor=12;
'''+construct+r'''
 if mode!=0 && mode!=3 {
   let calls=native::CALLS.lock().unwrap(); assert!(!calls.1.is_empty());
   assert!(calls.1.iter().all(|h|*h==if mode==1 {(1<<32)|3} else {held_send}));
   return;
 }
 assert_eq!(*native::CALLS.lock().unwrap(),(0,vec![],0));
 let _=service.media_mut().load();
 assert_eq!(*native::CALLS.lock().unwrap(),(0,vec![],0));
 let mut reports=nieuw_os_settings_volume_example::incidents::Reports::default();
 let publish_counts=|_: (u64,u64)|{};
 if mode==3 {
  support::put(88,(1<<32)|5);support::put(96,(1<<32)|6);support::put(104,42);support::put(112,1);
  let mut sign_in=SignIn{link:0,auth:0,from:None,to:None,records:Records::new(0),settlement:preferences::AuthSettlement::default()};
  // Feed external canonical AUTH replies to the real settlement keeper. A
  // pending read or failed transport must not clear an uncertain publication.
  let write=records::Message{op:records::OP_WRITE,id:3,epoch:1,status:0,side:0,revision:0,total:1,offset:0,data:b"x"};
  let unknown=records::Message{op:write.op|nieuw_os_settings_volume_example::proto::REPLY,status:records::UNCERTAIN,data:&[],..write};
  assert!(sign_in.settlement.settled());
  assert!(!auth_available(&sign_in,&storage),"configured pending storage blocks admission independently");
  sign_in.settlement.observe(&write.encode(),Some(&unknown.encode()));
  assert!(!sign_in.settlement.settled());
  native::AUTH.lock().unwrap().0=Some(1);
'''+auth_turn+r'''
  assert!(busy);
  let pending=native::AUTH.lock().unwrap().1.pop().unwrap();
  assert_eq!(u64::from_le_bytes(pending[24..32].try_into().unwrap()),records::PENDING);
  assert!(!sign_in.settlement.settled(),"PENDING and the actual AUTH rebind preserve uncertainty");
  assert!(!auth_available(&sign_in,&storage));
  assert_eq!(native::CALLS.lock().unwrap().1.len(),1,"pending AUTH read sends only its reply");
  support::put(208,7);
  native::AUTH.lock().unwrap().0=Some(2);
'''+publish+auth_turn+r'''
  assert!(busy);
  let answer=native::AUTH.lock().unwrap().1.pop().unwrap();
  assert_eq!(u64::from_le_bytes(answer[24..32].try_into().unwrap()),records::FAILED,"publication before AUTH turn must try the transport and keep its failure");
  assert_eq!(native::CALLS.lock().unwrap().1.iter().filter(|h|**h==held_send).count(),2,"one reconnect and one record STAT on the newly published held channel");
  assert!(!sign_in.settlement.settled(),"FAILED does not prove a record's settled state");
  assert!(!auth_available(&sign_in,&storage));
  let read=records::Message{op:records::OP_READ,id:9,total:0,data:&[],..write};
  let done=records::Message{op:read.op|nieuw_os_settings_volume_example::proto::REPLY,status:records::DONE,revision:1,total:1,data:b"x",..read};
  let other=records::Message{side:1,..read};
  let other_done=records::Message{side:1,..done};
  sign_in.settlement.observe(&other.encode(),Some(&other_done.encode()));
  assert!(!auth_available(&sign_in,&storage),"a complete read of the other side cannot settle this side");
  sign_in.settlement.observe(&read.encode(),Some(&done.encode()));
  assert!(sign_in.settlement.settled());
  assert!(auth_available(&sign_in,&storage),"published storage and canonical same-side settlement enable the existing adapter gate");
  return;
 }
 support::put(208,7);
 for _ in 0..2 {
'''+publish+r'''
  let calls=native::CALLS.lock().unwrap();
  assert_eq!(calls.1.len(),1,"one refresh stops at the injected first-send error");
  assert!(calls.1.iter().all(|h|*h==held_send));
  assert_eq!(calls.2,0);
 }
}
fn transport_outcomes(){
 let mut media=Native{send:SendEndpoint::from_handle(Handle::from_raw((1<<32)|1).unwrap()),receive:ReceiveEndpoint::from_handle(Handle::from_raw((1<<32)|2).unwrap()),service:7,available:true};
 for operation in [wire::STAT,wire::READ,wire::COMMIT] {
  let mut request=[0;wire::SIZE];request[2..4].copy_from_slice(&operation.to_le_bytes());
  *native::MODE.lock().unwrap()=1;
  assert_eq!(media.call(&request),Err(if operation==wire::COMMIT{Status::Unknown}else{Status::Timeout}));
  *native::MODE.lock().unwrap()=2;
  assert_eq!(media.call(&request),Err(Status::Unknown),"malformed received answers stay failures");
 }
 *native::MODE.lock().unwrap()=0;
}
static ORDER:Mutex<Vec<&'static str>>=Mutex::new(Vec::new());
struct DenseService{media:(),served:u64}
impl DenseService {
 fn handle(&mut self,_:u64,_:usize,_:u64,_:&[u8])->Option<Vec<u8>> {ORDER.lock().unwrap().push("SET1");self.served+=1;None}
 fn served(&self)->u64{self.served} fn dropped(&self)->u64{0}
 fn generation(&mut self)->Result<u64,()>{Ok(1)} fn media_mut(&mut self)->&mut(){&mut self.media}
}
struct DensePreferences {turns:usize}
impl DensePreferences {
 fn turn(&mut self,_:&mut(),generation_ok:bool,auth_ok:bool)->bool {
  assert!(generation_ok&&auth_ok);ORDER.lock().unwrap().push("PPR");self.turns+=1;true
 }
}
struct DenseSettlement;
impl DenseSettlement{fn settled(&self)->bool{true}}
struct DenseSignIn{settlement:DenseSettlement}
struct DenseStorage{there:Option<()>}
impl DenseStorage{fn configured(&self)->bool{true}}
fn reply(_:SendEndpoint,_:&[u8]){panic!("no SET1 reply in dense scheduler fixture")}
fn dense_compositor_traffic(){
 for busy in [false,true] {
  ORDER.lock().unwrap().clear();
  let mut service=DenseService{media:(),served:0};let mut preferences=DensePreferences{turns:0};
  let sign_in=DenseSignIn{settlement:DenseSettlement};let storage=DenseStorage{there:Some(())};
  let to=SendEndpoint::from_handle(Handle::from_raw((1<<32)|9).unwrap());
  *native::MODE.lock().unwrap()=2;
  for _ in 0..128 {
   let message=native::receive(ReceiveEndpoint::from_handle(Handle::from_raw((1<<32)|9).unwrap())).unwrap();
'''+compositor_branch+r'''
  }
  assert_eq!(service.served,128);
  assert_eq!(preferences.turns,if busy {0}else{128},"dense SET1 cannot starve PPR; AUTH retains its priority");
  let expected:Vec<_>=(0..128).flat_map(|_|if busy {vec!["SET1"]}else{vec!["SET1","PPR"]}).collect();
  assert_eq!(*ORDER.lock().unwrap(),expected,"SET1 runs first and PPR runs at most once per turn");
 }
}
fn main(){scenario(0);scenario(1);scenario(2);scenario(3);transport_outcomes();dense_compositor_traffic();}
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
