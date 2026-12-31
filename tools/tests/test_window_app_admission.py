"""HOST_ONLY actual admission/selection/Turns probes, with process and memory stubs."""
from pathlib import Path
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]


def braced(source, start):
    end = source.index('{', start) + 1
    depth = 1
    while depth:
        depth += (source[end] == '{') - (source[end] == '}')
        end += 1
    return source[start:end]


def statement(source, start):
    stack = []
    pairs = {')': '(', ']': '[', '}': '{'}
    for end in range(start, len(source)):
        char = source[end]
        if char in '([{':
            stack.append(char)
        elif char in ')]}':
            if stack.pop() != pairs[char]:
                raise AssertionError('unbalanced source statement')
        elif char == ';' and not stack:
            return source[start:end + 1]
    raise AssertionError('unterminated production statement')


class WindowAppAdmission(unittest.TestCase):
    def test_actual_single_cpu_selection_and_lifecycle(self):
        window = (ROOT / 'kernel/src/m2/m3/window_session.rs').read_text()
        scheduler = (ROOT / 'kernel/src/m2/m3.rs').read_text()
        helpers = '\n'.join(braced(window, window.index('pub(super) fn ' + name + '('))
                            for name in ('initial_apps_ready', 'initial_app_admitted'))
        method = braced(scheduler, scheduler.index('fn ready_for_dispatch('))
        start = scheduler.index('fn select_with_continuation(')
        snapshot = statement(scheduler, scheduler.index('let initial_apps_ready =', start))
        candidate = statement(scheduler, scheduler.index('let candidate = continuation.take().filter', start))
        choice = statement(scheduler, scheduler.index('let Some(slot) = candidate.or_else', start))
        invalid = braced(scheduler, scheduler.index('if !valid {', start))
        turns = (ROOT / 'crates/kernel-core/src/turns.rs').read_text().split('#[cfg(test)]')[0]
        harness = r'''
use std::cell::Cell;
const INIT:usize=0; const APPS:[usize;2]=[3,7]; const RECOVERY:bool=false;
#[derive(Clone,Copy,PartialEq,Debug)] enum Status {Ready,Running,Waiting,Dead,Dying}
#[derive(Clone,Copy)] struct Process {pid:u64,status:Status,selected:u64}
struct Quantum {allow:bool}
impl Quantum {fn can_continue(&self,_:())->bool {self.allow}}
#[allow(dead_code)] struct EventRecord {pid:u64,code:u64,vector:u64,rip:u64,cr2:u64}
struct State {processes:[Process;8],amount:usize,current:usize,quantum:Quantum,
 turns:turns::Turns,go:u64,reads:Cell<usize>,valid:[bool;8],fault:bool,
 last_event:EventRecord,observed:usize,kill_init_after_fault:bool}
#[derive(Clone,Copy)] struct Runtime {init_pid:u64}
thread_local! {
 static RUNTIME:Cell<Runtime>=const{Cell::new(Runtime{init_pid:11})};
 static CLOCK:Cell<u64>=const{Cell::new(0)};
}
fn runtime()->Runtime {RUNTIME.with(Cell::get)}
fn clock()->u64 {CLOCK.with(|v| {let next=v.get()+1;v.set(next);next})}
fn word(s:&State,slot:usize,at:u64)->u64 {
 assert_eq!((slot,at),(INIT,440));
 assert!(!matches!(s.processes[slot].status,Status::Dead|Status::Dying));
 s.reads.set(s.reads.get()+1);s.go
}
fn fixture()->State {
 RUNTIME.with(|r|r.set(Runtime{init_pid:11}));
 State{processes:core::array::from_fn(|i|Process{pid:11+i as u64,status:Status::Ready,selected:0}),
 amount:8,current:INIT,quantum:Quantum{allow:true},turns:turns::Turns::NEW,go:0,reads:Cell::new(0),
 valid:[true;8],fault:false,last_event:EventRecord{pid:0,code:0,vector:0,rip:0,cr2:0},
 observed:0,kill_init_after_fault:false}
}
#[cfg(feature="native-window-session")]
#[test] fn pending_over_100000_opportunities_runs_services_not_fresh_apps() {
 let mut s=fixture();let mut counts=[0usize;8];
 for i in 0..200_001 {
  let slot=s.pick(None).unwrap();counts[slot]+=1;s.processes[slot].selected+=1;
  if i%100==99 {s.turns.tick(clock());}
 }
 for slot in 0..8 {
  if APPS.contains(&slot) {assert_eq!(counts[slot],0);assert_eq!(s.processes[slot].selected,0);}
  else {assert!(counts[slot]>0,"service/observer {slot} starved");}
 }
 s.go=1;
 for _ in 0..100 {let slot=s.pick(None).unwrap();s.processes[slot].selected+=1;}
 for slot in APPS {assert!(s.processes[slot].selected>0);}
 s.go=0;
 for slot in APPS {assert!(s.processes[slot].ready_for_dispatch(slot,false));}
}
#[cfg(feature="native-window-session")]
#[test] fn continuation_uses_the_same_barrier_and_quantum_limit() {
 let mut s=fixture();s.current=APPS[0];
 assert!(!APPS.contains(&s.pick(Some(APPS[0])).unwrap()));
 s.go=1;assert_eq!(s.pick(Some(APPS[0])),Some(APPS[0]));
 s.processes[APPS[0]].selected=1;s.go=0;
 assert_eq!(s.pick(Some(APPS[0])),Some(APPS[0]));
 s.quantum.allow=false;s.processes[APPS[0]].status=Status::Waiting;
 assert_ne!(s.pick(Some(APPS[0])),Some(APPS[0]));
}
#[cfg(feature="native-window-session")]
#[test] fn dead_dying_and_replaced_init_are_not_read() {
 for status in [Status::Dead,Status::Dying] {
  let mut s=fixture();s.go=1;s.processes[INIT].status=status;
  assert!(!window_session::initial_apps_ready(&s));assert_eq!(s.reads.get(),0);
 }
 let mut s=fixture();s.go=1;s.processes[INIT].pid=12;
 assert!(!window_session::initial_apps_ready(&s));assert_eq!(s.reads.get(),0);
}
#[cfg(feature="native-window-session")]
#[test] fn only_exact_go_from_current_live_init_admits_first_dispatch() {
 let mut s=fixture();
 for status in [Status::Ready,Status::Running,Status::Waiting] {
  s.processes[INIT].status=status;
  for go in [0,2,u64::MAX] {s.go=go;assert!(!window_session::initial_apps_ready(&s));}
  s.go=1;assert!(window_session::initial_apps_ready(&s));
 }
}
#[cfg(feature="native-window-session")]
#[test] fn nonapps_and_dispatched_apps_keep_existing_status_eligibility() {
 let mut s=fixture();
 for slot in 0..8 {
  assert_eq!(s.processes[slot].ready_for_dispatch(slot,false),!APPS.contains(&slot));
  s.processes[slot].selected=1;assert!(s.processes[slot].ready_for_dispatch(slot,false));
  for status in [Status::Waiting,Status::Running,Status::Dead,Status::Dying] {
   s.processes[slot].status=status;assert!(!s.processes[slot].ready_for_dispatch(slot,true));
  }
 }
}
#[cfg(feature="native-window-session")]
#[test] fn inactive_window_runtime_does_not_gate_other_startup() {
 let s=fixture();RUNTIME.with(|r|r.set(Runtime{init_pid:0}));
 assert!(window_session::initial_apps_ready(&s));assert_eq!(s.reads.get(),0);
}
#[cfg(feature="native-window-session")]
#[test] fn invalid_init_return_restarts_selection_with_fresh_liveness() {
 let mut s=fixture();s.go=1;s.valid[INIT]=false;s.current=INIT;
 let next=s.pick(Some(INIT)).unwrap();
 assert!(!APPS.contains(&next));assert_eq!(s.processes[INIT].status,Status::Dead);
 assert_eq!(s.observed,1);assert_eq!(s.reads.get(),1);
}
#[cfg(feature="native-window-session")]
#[test] fn observer_ending_init_cannot_leave_cached_go_true() {
 let mut s=fixture();s.go=1;s.current=6;s.valid[6]=false;s.kill_init_after_fault=true;
 let next=s.pick(Some(6)).unwrap();
 assert!(!APPS.contains(&next));assert_eq!(s.processes[INIT].status,Status::Dying);
 assert_eq!(s.observed,1);assert_eq!(s.reads.get(),1);
}
#[cfg(not(feature="native-window-session"))]
#[test] fn other_profiles_ignore_window_app_slots_and_never_read_init() {
 let mut s=fixture();s.processes[INIT].status=Status::Dying;
 for slot in APPS {assert!(s.processes[slot].ready_for_dispatch(slot,false));}
 for _ in 0..100 {s.pick(None).unwrap();}
 assert_eq!(s.reads.get(),0);
}
'''
        harness += '\nmod turns {\n' + turns + '\n}\n'
        harness += '\nmod window_session { use super::*;\n' + helpers
        harness += '\npub fn observe_invalid_return(s:&mut State,_:usize){s.observed+=1;}\n}\n'
        harness += '\nimpl Process {\n' + method + '\n}\n'
        harness += '''
impl State {
 fn schedule_events(&self) {}
 fn cleanup(&mut self,slot:usize){self.processes[slot].status=Status::Dead;self.processes[slot].pid=0;}
 fn progress_observers(&mut self)->Option<Option<usize>>{
  if self.kill_init_after_fault {self.processes[INIT].status=Status::Dying;} None
 }
 fn pick(&mut self,mut continuation:Option<usize>)->Option<usize>{
 'selection: loop {
'''
        harness += snapshot + '\n' + candidate + '\nfor _ in 0..self.amount {\n' + choice
        harness += '\nlet p=&self.processes[slot];let c=&[0u64;22];let valid=self.valid[slot];\n'
        # Only the window fault branch is under test; the legacy probe covers eligibility.
        harness += '#[cfg(feature="native-window-session")]\n' + invalid
        harness += '\nreturn Some(slot);\n} return None;\n}\n}\n}\n'
        with tempfile.TemporaryDirectory() as temporary:
            folder = Path(temporary)
            (folder / 'test.rs').write_text(harness)
            for features in (['--cfg', 'feature="native-window-session"'], []):
                compiled = subprocess.run(
                    ['rustup', 'run', '1.101.0', 'rustc', '--edition=2021', '--test', *features,
                     str(folder / 'test.rs'), '-o', str(folder / 'test')], capture_output=True, text=True)
                self.assertEqual(compiled.returncode, 0, compiled.stderr)
                run = subprocess.run([str(folder / 'test')], capture_output=True, text=True)
                self.assertEqual(run.returncode, 0, run.stdout + run.stderr)
                print(run.stdout, end='')
