"""FR-S02 host negatives for the opt-in shutdown gate. No guest acceptance."""
from pathlib import Path
import json
import sys
import tempfile
import unittest
from contextlib import nullcontext
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_signed_desktop as signed
import run_tpm
import run_window_session as session
import tpm_seed


def init_snapshot(mask=31, started=1, state=1):
    fields = (("INIT_PID", 1), ("INITMASK", mask), ("INIT_STARTED", started),
              ("STORAGE_STATE", state), ("GENERATION", 1), ("RECOVERIES", 0), ("REBIND_ACKS", 0))
    return (b"WINDOW:INIT:SNAPSHOT:BEGIN", *(f"WINDOW:{name}:{value:020d}".encode() for name, value in fields),
            b"WINDOW:INIT:SNAPSHOT:END")


class WindowKeylock(unittest.TestCase):
    def test_a_wrong_tpm_count_or_an_open_secret_fails_both_reports(self):
        for last, shown, passed in ((3, [], True), (2, [], False), (4, [], False), (3, ["a secret"], False)):
            with self.subTest(last=last, shown=shown), tempfile.TemporaryDirectory() as temporary:
                build = Path(temporary)
                directory = build / "run" / "window-x"
                directory.mkdir(parents=True)
                counts = iter([0] * session.AUTH_TPM_CUTS + [last])
                backend = lambda record, _, traffic: record.update(backend={}) or nullcontext()
                with patch.object(session, "BUILD", build), patch.object(run_tpm, "backend", backend), \
                        patch.object(session, "publish_json", lambda path, value: path.write_text(json.dumps(value))), \
                        patch.object(run_tpm, "fresh_state"), patch.object(run_tpm, "swtpm", return_value=()), \
                        patch.object(tpm_seed, "server"), patch.object(tpm_seed, "set_test_policy"), \
                        patch.object(run_tpm, "exposed", return_value=shown), \
                        patch.object(tpm_seed, "snapshot", lambda *_: {"lockout_counter": next(counts)}), \
                        patch.object(session, "run", lambda **_: {
                            "passed": True, "run_directory": "<build>/run/window-x"}):
                    self.assertEqual(session.run_auth_tpm()["passed"], passed)
                for path in (directory / "result.json", build / "window-session-report.json"):
                    report = json.loads(path.read_text())
                    self.assertEqual((report["passed"], report["tpm_failed_attempts"][-1]), (passed, last))

    def test_an_unhealthy_trial_needs_a_complete_clear_line(self):
        for end in (b"\n", b"\r\n"):
            for line, passed in ((b"TPMCRB:CLEAR", True), (b"TPMCRB:CLEAR_REFUSED", False), (b"", False)):
                serial = end.join((signed.SIGNED, b"TPMCRB:CLEAR", b"UPDATE:TRIAL:UNHEALTHY", line, b""))
                with self.subTest(end=end, line=line):
                    self.assertEqual(signed.verdict(serial, [], (b"UNHEALTHY",), runs=False)[0], passed)

    def test_partial_or_ambiguous_teardown_is_insufficient(self):
        for transcript in (b"", b"SYSTEM:LOCK:LOCKED\n", b"WINDOW:CLEANUP:PASS\nPOWER:S5:WRITE\n",
                           b"POWER:S5:WRITE\nSYSTEM:LOCK:LOCKED\n", b"SYSTEM:LOCK:LOCKED\n" * 2,
                           b"WINDOW:FAIL:KEY_NOT_ERASED\n"):
            with self.subTest(transcript=transcript), self.assertRaises(ValueError):
                session.check_keylock_shutdown(transcript, 0)

    def test_shutdown_requires_complete_serial_lines(self):
        for apps, mask in ((False, 31), (True, 255)):
            lines = (b"KERNEL:ENTRY", b"WINDOW:MANIFEST:PASS", *init_snapshot(mask),
                     b"SYSTEM:LOCK:LOCKED", b"WINDOW:LIVE_PROCESSES:00000000000000000000",
                     b"WINDOW:LIVE_HANDLES:00000000000000000000", b"WINDOW:CLEANUP:PASS",
                     b"WINDOW:CASE:PASS", b"M1:PASS", b"POWER:S5:WRITE")
            for delimiter in (b"\n", b"\r", b"\r\n"):
                with self.subTest(apps=apps, delimiter=delimiter):
                    raw = delimiter.join((*lines, b""))
                    session.check_keylock_shutdown(raw, 0, apps=apps)
                    with self.assertRaises(ValueError):
                        session.check_keylock_shutdown(raw[:-1], 0, apps=apps)

    def test_keylock_cannot_replace_another_gate(self):
        for options in (dict(smoke=False), dict(smoke=True, xhci_session=True),
                        dict(smoke=True, recovery_handshake=True), dict(smoke=True, av=True)):
            with self.subTest(options=options), self.assertRaises(ValueError):
                session.run(timeout=100, bios_rom=None, vga_rom=None, keylock_shutdown=True, **options)

    def test_auth_cannot_replace_the_plain_shutdown_or_other_gates(self):
        for options in (dict(smoke=False), dict(smoke=True, keylock_shutdown=True),
                        dict(smoke=True, recovery_handshake=True), dict(smoke=True, scale=2)):
            with self.subTest(options=options), self.assertRaises(ValueError):
                session.run(timeout=100, bios_rom=None, vga_rom=None, auth_shutdown=True, **options)

    def test_auth_tpm_requires_every_case_once_over_a_usable_tpm(self):
        locked = b"SYSTEM:LOCK:LOCKED"
        end = [locked, b"TPMCRB:STOP:WITHHELD", b"M1:PASS", b"POWER:S5:WRITE"]
        cases = session.AUTH_TPM_CASES
        block = session.AUTH_BLOCK_CASES
        lines = [b"TPMCRB:READY", b"SYSTEM:LOCK:LOCKED", *cases[:8], block[0], b"TPMCRB:CLEAR", *cases[8:],
                 block[1]]
        session.check_auth_tpm(b"\n".join([*lines, *end, b""]))
        for wrong in (*(lines[:i] + lines[i + 1:] for i in range(len(lines))), [*lines[:-1], *lines[-2:]],
                      [b"TPMCRB:CLEAR", *(line for line in lines if line != b"TPMCRB:CLEAR")],
                      [*(line for line in lines if line != b"TPMCRB:CLEAR"), b"TPMCRB:CLEAR"],
                      [*lines, b"TPMCRB:CLEAR"],  # after the last wrong secret
                      [*lines[:-2], b"TPMCRB:CLEAR", *lines[-2:]],  # and before the end of the session
                      [*lines[:-2], lines[-1], lines[-2]],  # wiped while AUTH still ran
                      [*lines, b"TPMCRB:UNAVAILABLE:TIMEOUT"]):
            with self.subTest(wrong=wrong), self.assertRaises(ValueError):
                session.check_auth_tpm(b"\n".join([*wrong, *end, b""]))
        for wrong in ([], end[1:], end[::-1], [locked, *end], [end[1], locked, *end[2:]],
                      [locked, b"TPMCRB:STOP:ORDERLY", *end[2:]],
                      [*end[:2], b"TPMCRB:CLEAR", *end[2:]]):
            with self.subTest(end=wrong), self.assertRaises(ValueError):
                session.check_auth_tpm(b"\n".join([*lines, *wrong, b""]))
        lines = [b"TPMCRB:READY", *session.AUTH_TPM_CASES[:2], b"TPMCRB:CLEAR"]
        session.check_auth_tpm(b"\n".join([*lines, b""]), cut=True)
        for wrong in (*(lines[:i] + lines[i + 1:] for i in range(len(lines))), [lines[-1], *lines[:-1]],
                      [*lines, session.AUTH_TPM_CASES[2]], [*lines, b"SYSTEM:LOCK:LOCKED"], [*lines, *end]):
            with self.subTest(cut=wrong), self.assertRaises(ValueError):
                session.check_auth_tpm(b"\n".join([*wrong, b""]), cut=True)
        with self.assertRaises(ValueError):
            session.run(timeout=100, bios_rom=None, vga_rom=None, smoke=True, auth_shutdown=True, tpm=Path("control"))

    def test_auth_build_rejects_mixed_profiles_before_accessing_files(self):
        from unittest.mock import patch
        import build_materiaal
        with patch.object(build_materiaal, "private_path", side_effect=AssertionError):
            with self.assertRaises(ValueError):
                build_materiaal.build_users(auth=True)
            for option in ("probe", "fault_injection", "session_preview"):
                with self.subTest(option=option), self.assertRaises(ValueError):
                    build_materiaal.build_users(auth=True, window_session=True, **{option: True})
            # The apps are allowed: every networked profile has them, beside AUTH.
            with self.assertRaises(AssertionError):
                build_materiaal.build_users(auth=True, window_session=True, image_viewer=True)

    def test_auth_binary_cannot_be_missing_extra_or_duplicated(self):
        from unittest.mock import patch
        for feature, extra in ((session.AUTH_FEATURE, 0), (session.AUTH_FEATURE, 2),
                               (session.KEYLOCK_FEATURE, 1)):
            names = sorted(session.NAMES) + ["window-auth"] * extra
            manifest = {"kernel_feature": feature, "loader_feature": "desktop-mode",
                        "source_sha256": "fixture", "source_fingerprint_version": 3,
                        "materiaal": {"apps": [{"name": name} for name in names]}}
            with self.subTest(feature=feature, extra=extra), patch.object(session, "private_path"), \
                    patch.object(session, "load_json", return_value=manifest), patch.object(session, "check_esp"), \
                    self.assertRaisesRegex(ValueError, "Wrong native app set"):
                session.validate_build("fixture", feature)

    def test_auth_elf_inspection_uses_the_compilers_absolute_target(self):
        import runpy
        from types import SimpleNamespace
        from unittest.mock import patch
        import build_users
        script = Path(__file__).resolve().parents[2] / "sdk/examples/window-session/build.py"
        with patch.object(sys, "path", sys.path.copy()):
            build = runpy.run_path(str(script))
        outputs = [SimpleNamespace(stdout=f"rustc {build['TOOLCHAIN']} test\nhost: test"),
                   SimpleNamespace(stdout="sysroot"), SimpleNamespace(returncode=0)]
        env = {"CARGO_TARGET_DIR": "target/session"}
        with patch.object(sys, "argv", [str(script), "--auth-principal"]), \
                patch.dict(build["main"].__globals__, toolchain_environment=lambda: env,
                           sha256=lambda _: "fixture", path_remaps=lambda _: []), \
                patch("build_materiaal.native_workspace", return_value=nullcontext(script.parents[3])), \
                patch.object(build_users, "inspect_user", return_value={}) as inspect, \
                patch.object(Path, "is_file", return_value=True), patch("builtins.print"), \
                patch("subprocess.run", side_effect=outputs) as run:
            self.assertEqual(build["main"](), 0)
        target = Path(run.call_args.kwargs["env"]["CARGO_TARGET_DIR"])
        self.assertEqual(target, (script.parents[3] / "target/session").resolve())
        self.assertEqual({call.args[0] for call in inspect.call_args_list},
                         {target / "x86_64-unknown-none/release" / name
                          for name in ("window-init", "window-compositor", "window-auth")})


class KeyGatesLockedDiagnostics(unittest.TestCase):
    """Execute the actual TEST-kernel app prerequisite and terminal formatter."""

    def test_actual_kernel_prerequisites_and_failure_output(self):
        import subprocess
        source = (Path(__file__).resolve().parents[2] /
                  "kernel/src/m2/m3/window_key_gates.rs").read_text()

        def function(name):
            start = source.index("fn " + name + "(")
            body = source.index("{", start)
            depth = 1
            end = body + 1
            while depth:
                depth += (source[end] == "{") - (source[end] == "}")
                end += 1
            return source[start:end]

        harness = r'''
use std::cell::RefCell;
thread_local! { static OUTPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) }; }
#[derive(Clone,Copy,PartialEq)] enum Status { Dead, Running, Waiting, Ready, Dying }
struct Process { status: Status, pid: u64, context: [u64;22] }
struct State { processes: [Process;3], bootstrap:u64, reads:std::cell::Cell<u64> }
#[derive(Clone,Copy,PartialEq)] #[allow(dead_code)]
enum Step { Boot,Locked,Opening,Answer,Open,Keys,Serving,Save,Lock,Ended,SignIn,SignInEnded,Done }
struct Save { stage:u8 }
struct Test { app:(u8,u64), others:[u64;3], locked_wait:&'static[u8], step:Step,run:u64,save:Save }
const SEND:u64=1; const COMP:usize=0; const INIT:usize=1;
const CALCULATOR:usize=0; const APPS:[usize;1]=[2];
mod capability_core { pub const TRANSFER:u64=2; }
struct Runtime { compositor_control:u64 }
fn runtime()->Runtime { Runtime {compositor_control:9} }
struct Engine;
impl Engine { fn check_endpoint(&self,_:u64,_:u64,_:u64)->Result<(),()> {Err(())} }
mod m4 { pub fn engine()->super::Engine {super::Engine} }
fn dead(s:&State,i:usize)->bool {s.processes[i].status==Status::Dead}
fn word(s:&State,i:usize,at:u64)->u64 {
    assert!(i==COMP && at==472 && !dead(s,i));
    s.reads.set(s.reads.get()+1); s.bootstrap
}
fn start_app(_: &mut State,_:usize)->i64 {-28}
fn only(_: &State,_:usize,_:u64,_:u64)->bool {true}
fn require(b:bool,_:&[u8]) {assert!(b)}
fn fail(b:&[u8])->! { OUTPUT.with(|v| v.borrow_mut().extend_from_slice(b)); panic!("expected terminal") }
mod serial {
    pub fn write(b:&[u8]) {super::OUTPUT.with(|v|v.borrow_mut().extend_from_slice(b));}
    pub struct Line(Vec<u8>);
    impl Line {
        pub fn new()->Self {Self(Vec::new())}
        pub fn push(&mut self,b:&[u8])->&mut Self {self.0.extend_from_slice(b);self}
        pub fn decimal(&mut self,v:u64)->&mut Self {self.push(format!("{v:020}").as_bytes())}
        pub fn as_bytes(&self)->&[u8] {&self.0}
    }
}
fn fixture()->(State,Test) {
 (State {processes:[Process{status:Status::Running,pid:8,context:[7;22]},Process{status:Status::Waiting,pid:1,context:[7;22]},
 Process{status:Status::Running,pid:2,context:[7;22]}],bootstrap:0,reads:std::cell::Cell::new(0)},
 Test{app:(0,0),others:[0,0,8],locked_wait:b"NOT_POLLED",step:Step::Locked,run:23,save:Save{stage:2}})
}
#[test] fn calculator_and_compositor_exit_waits_are_distinct() {
 let(mut s,mut t)=fixture();
 assert!(!ended_app(&mut s,&mut t)); assert_eq!(t.locked_wait,b"CALC_WAIT");
 s.processes[2].status=Status::Waiting;
 assert!(!ended_app(&mut s,&mut t)); assert_eq!(t.locked_wait,b"CALC_EXIT");
 s.processes[2].status=Status::Dead;
 assert!(!ended_app(&mut s,&mut t)); assert_eq!(t.locked_wait,b"COMP_WAIT");
 s.processes[0].status=Status::Waiting;
 assert!(!ended_app(&mut s,&mut t)); assert_eq!(t.locked_wait,b"COMP_EXIT"); assert_eq!(t.app,(1,9));
}
#[test] fn compositor_retirement_accepts_ready_saved_context_without_faking_exit() {
 for status in [Status::Ready,Status::Waiting] {
  let(mut s,mut t)=fixture();s.processes[2].status=Status::Dead;s.processes[COMP].status=status;
  let before=s.processes[COMP].context;
  assert!(!ended_app(&mut s,&mut t));
  assert_eq!(t.locked_wait,b"COMP_EXIT");assert_eq!(t.app,(1,9));
  assert!(s.processes[COMP].status==status);assert_eq!(s.processes[COMP].context[17],0);
  for i in 0..22 {if i!=17 {assert_eq!(s.processes[COMP].context[i],before[i]);}}
  assert_eq!(s.processes[COMP].pid,8);assert_eq!(s.reads.get(),0);
 }
}
#[test] fn retirement_refuses_running_and_other_unsaved_states() {
 for status in [Status::Running,Status::Dead,Status::Dying] {
  let(mut s,_)=fixture();s.processes[COMP].status=status;
  let before=s.processes[COMP].context;
  assert!(!end_compositor(&mut s));
  assert!(s.processes[COMP].status==status);assert_eq!(s.processes[COMP].context,before);
 }
 let(mut s,_)=fixture();s.processes[2].status=Status::Ready;
 assert!(!end(&mut s,2));assert_eq!(s.processes[2].context,[7;22]);
}
#[test] fn dead_and_old_compositor_never_read_bootstrap() {
 let(mut s,mut t)=fixture(); t.app=(1,3); s.processes[0].status=Status::Dead;
 assert!(!ended_app(&mut s,&mut t)); assert_eq!(t.locked_wait,b"COMP_DEAD");
 s.processes[0].status=Status::Running;
 assert!(!ended_app(&mut s,&mut t)); assert_eq!(t.locked_wait,b"COMP_OLD"); assert_eq!(s.reads.get(),0);
}
#[test] fn fresh_compositor_needs_bootstrap_before_app_completion() {
 let(mut s,mut t)=fixture(); t.app=(1,3); s.processes[0].pid=10;
 assert!(!ended_app(&mut s,&mut t)); assert_eq!(t.locked_wait,b"COMP_BOOTSTRAP"); assert_eq!(t.app.0,1);
 s.bootstrap=1;
 assert!(!ended_app(&mut s,&mut t)); assert_eq!(t.locked_wait,b"APP_DONE"); assert_eq!(t.app.0,2);
 assert!(ended_app(&mut s,&mut t)); assert_eq!(t.others[2],10);
}
#[test] fn locked_failure_keeps_original_terminal_and_adds_only_static_wait() {
 let(_,mut t)=fixture(); t.locked_wait=b"GATE2_BUSY";
 assert!(std::panic::catch_unwind(||stuck(&t)).is_err());
 OUTPUT.with(|v|assert_eq!(&*v.borrow(),b"GATES_STUCK:RUN:00000000000000000023:LOCKED:WAIT:GATE2_BUSY"));
}
#[test] fn other_steps_keep_their_original_failure_without_locked_diagnostic() {
 let(_,mut t)=fixture(); t.step=Step::Save;
 assert!(std::panic::catch_unwind(||stuck(&t)).is_err());
 OUTPUT.with(|v|assert_eq!(&*v.borrow(),b"GATES_STUCK:RUN:00000000000000000023:SAVE:00000000000000000002"));
}
'''
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary)
            (path / "test.rs").write_text(harness + function("end") + function("end_compositor") + function("ended_app") + function("stuck"))
            compile_result = subprocess.run(
                ["rustup", "run", "1.101.0", "rustc", "--edition=2021",
                 "--test", str(path / "test.rs"), "-o", str(path / "test")],
                capture_output=True, text=True)
            self.assertEqual(compile_result.returncode, 0, compile_result.stderr)
            result = subprocess.run([str(path / "test")], capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)


class FramedInitShutdown(unittest.TestCase):
    terminal = (b"SYSTEM:LOCK:LOCKED", b"WINDOW:LIVE_PROCESSES:00000000000000000000",
                b"WINDOW:LIVE_HANDLES:00000000000000000000", b"WINDOW:CLEANUP:PASS",
                b"WINDOW:CASE:PASS", b"M1:PASS", b"POWER:S5:WRITE")

    def raw(self, before=None, after=()):
        return b"\n".join((b"KERNEL:ENTRY", b"WINDOW:MANIFEST:PASS",
                            *(init_snapshot() if before is None else before),
                            self.terminal[0], *after, *self.terminal[1:], b""))

    def test_ci_ready_and_final_observations_do_not_repeat_terminal_evidence(self):
        # Hosted qsim 52346588314: ready before LOCK, storage closed afterwards.
        for apps, mask in ((False, 31), (True, 255)):
            for state in (0, 1, 2):
                raw = self.raw(init_snapshot(mask, state=state), init_snapshot(mask, state=0))
                session.check_keylock_shutdown(raw, 0, apps=apps)

    def test_latest_prelock_snapshot_must_show_the_complete_local_ui(self):
        ready = init_snapshot()
        for latest in (init_snapshot(15), init_snapshot(started=0)):
            with self.subTest(latest=latest), self.assertRaises(ValueError):
                session.check_keylock_shutdown(self.raw((*ready, *latest)), 0)
        for before in ((), init_snapshot(15), init_snapshot(started=0)):
            with self.subTest(before=before), self.assertRaises(ValueError):
                session.check_keylock_shutdown(self.raw(before, ready), 0)

    def test_partial_nested_malformed_or_unframed_init_is_rejected(self):
        ready = init_snapshot()
        cases = [ready[:-1], ready[1:], (*ready[:2], *ready, *ready[2:]),
                 (ready[0], *ready[2:]), (*ready[:2], ready[1], *ready[2:]),
                 (b"WINDOW:INITMASK:00000000000000000031",),
                 (*ready, b"WINDOW:INIT:SNAPSHOT:BROKEN")]
        for offset, value in ((1, b"WINDOW:INIT_PID:00000000000000000000"),
                              (3, b"WINDOW:INIT_STARTED:00000000000000000002"),
                              (4, b"WINDOW:STORAGE_STATE:00000000000000000003"),
                              (5, b"WINDOW:GENERATION:18446744073709551616"),
                              (6, b"WINDOW:RECOVERIES:1")):
            cases.append((*ready[:offset], value, *ready[offset + 1:]))
        for before in cases:
            with self.subTest(before=before), self.assertRaises(ValueError):
                session.check_keylock_shutdown(self.raw(before), 0)
        for after in (ready[:-1], ready[1:], (b"WINDOW:INITMASK:00000000000000000031",)):
            with self.subTest(after=after), self.assertRaises(ValueError):
                session.check_keylock_shutdown(self.raw(after=after), 0)

    def test_every_terminal_marker_stays_unique_complete_and_ordered(self):
        raw = self.raw()
        for marker in (b"KERNEL:ENTRY", b"WINDOW:MANIFEST:PASS", *self.terminal):
            for bad in (raw.replace(marker + b"\n", b""), raw.replace(marker, marker + b"\n" + marker)):
                with self.subTest(marker=marker), self.assertRaises(ValueError):
                    session.check_keylock_shutdown(bad, 0)
        for suffix in (b"PANIC\n", b"WINDOW:FAIL:UNKNOWN\n", b"\0\n"):
            with self.subTest(suffix=suffix), self.assertRaises(ValueError):
                session.check_keylock_shutdown(raw + suffix, 0)
        with self.assertRaises(ValueError):
            session.check_keylock_shutdown(raw, 33)
