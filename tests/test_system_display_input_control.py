"""Compile the actual fixture waits against scripted host-only CONTROL reads."""
from pathlib import Path
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]


class DisplayControlTests(unittest.TestCase):
    def test_control_transitions_and_refusals(self):
        source = (ROOT / "sdk/examples/display-input-probe/src/display.rs").read_text()
        first = source.index("\nfn phase(") + 1
        phase = source[first:source.index("\nfn batch_probe(", first)]
        first = source.index("    // Observe successful-close cleanup")
        closed = source[first:source.index("\n    output_denied(", first)]
        harness = r'''
use std::{cell::RefCell, collections::VecDeque};
struct Script { values: VecDeque<u64>, last: u64, yields: usize, reject: bool }
thread_local! { static SCRIPT: RefCell<Script> = RefCell::new(Script {
    values: VecDeque::new(), last: 0, yields: 0, reject: false,
}); }
const CONTROL: u64 = 8;
const FRAME_PHASE: u64 = 16;
fn script(values: &[u64], reject: bool) {
    SCRIPT.with(|s| *s.borrow_mut() = Script {
        values: values.iter().copied().collect(), last: 0, yields: 0, reject,
    });
}
fn word(at: u64) -> u64 {
    assert_eq!(at, CONTROL);
    SCRIPT.with(|s| {
        let mut s = s.borrow_mut();
        let value = s.values.pop_front().unwrap_or(s.last);
        s.last = value;
        value
    })
}
fn put(at: u64, _: u64) { assert_eq!(at, FRAME_PHASE); }
fn check(ok: bool, step: u64) { if !ok { panic!("step {step}"); } }
mod native {
    pub fn yield_now() -> Result<(), ()> {
        super::SCRIPT.with(|s| {
            let mut s = s.borrow_mut();
            s.yields += 1;
            if s.reject || s.yields > 8 { Err(()) } else { Ok(()) }
        })
    }
}
fn refused(action: impl FnOnce(), step: u64) {
    let error = std::panic::catch_unwind(std::panic::AssertUnwindSafe(action))
        .expect_err("an invalid observation must fail");
    assert_eq!(error.downcast_ref::<String>(), Some(&format!("step {step}")));
}
''' + phase + "\nfn closed() {\n" + closed + r'''
}
#[test]
fn legal_frame_transitions_never_become_invalid_between_reads() {
    for (number, waiting, next) in [(1, 0, 2), (2, 2, 3), (3, 3, 4), (4, 4, 5), (5, 5, 1)] {
        script(&[waiting, next], false);
        phase(number, next);
        script(&[next], true);
        phase(number, next);
    }
}
#[test]
fn legal_close_transition_never_becomes_invalid_between_reads() {
    script(&[1, 5], false);
    closed();
    script(&[5], true);
    closed();
}
#[test]
fn every_observed_unknown_state_is_still_refused() {
    for (number, waiting, next) in [(1, 0, 2), (2, 2, 3), (3, 3, 4), (4, 4, 5), (5, 5, 1)] {
        for bad in [0, 1, 2, 3, 4, 5, u64::MAX] {
            if bad != waiting && bad != next {
                script(&[bad], false);
                refused(|| phase(number, next), 104);
            }
        }
    }
    for bad in [0, 2, 3, 4, u64::MAX] {
        script(&[bad], false);
        refused(closed, 141);
    }
}
#[test]
fn refused_yields_keep_their_original_failure_steps() {
    script(&[0, 0], true);
    refused(|| phase(1, 2), 105);
    script(&[1, 1], true);
    refused(closed, 142);
}
'''
        with tempfile.TemporaryDirectory(prefix="baryon-display-control-") as temporary:
            code = Path(temporary) / "control.rs"
            binary = Path(temporary) / "control-tests"
            code.write_text(harness)
            built = subprocess.run(
                ["rustc", "+1.100.0", "--edition=2021", "--test", str(code), "-o", str(binary)],
                text=True, capture_output=True, timeout=60, check=False,
            )
            self.assertEqual(built.returncode, 0, built.stdout + built.stderr)
            tested = subprocess.run(
                [str(binary)], text=True, capture_output=True, timeout=60, check=False,
            )
            self.assertEqual(tested.returncode, 0, tested.stdout + tested.stderr)
            print(tested.stdout, end="")


if __name__ == "__main__":
    unittest.main()
