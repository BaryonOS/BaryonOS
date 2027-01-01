"""A wait request only reads the permission state of the kernel.

The kernel no longer copies and compares that state around every wait, because `wait.rs` works
on a shared `&Engine`. That is a proof only while the file has no other way to the state. This
check reads text, so it names what the file may use and refuses every other name.
"""
import re
import unittest
from pathlib import Path

SOURCE = Path(__file__).resolve().parents[1] / "kernel/src/m2/m3/wait.rs"
# The one way to the state, and the fault that shows that the gate notices a change. No
# product has the feature of that fault.
OWN = ("fn authority() -> &'static Engine {\n    super::m4::engine()\n}",
       """    #[cfg(feature = "test-ipc-wait-authority-change")]
    super::m4::plant_authority_change();
""")
# None of these changes the state. `plan` and `read_plan` read the memory of the caller, and the
# comparison is for the gate alone. The two functions of the console answer from a shared `&Engine`
# and from who has the console, and only a test profile has them. The two methods put a process that waited in a queue to run.
PARENT = {"State", "Status::Waiting", "Status::Ready", "ASPACE", "cpu", "smp::m3_reschedule",
          "m4::plan", "m4::read_plan", "m4::observe_authority",
          "window_session::console::missed", "window_session::console::withheld"}
METHODS = {"wake_ready", "wake_remote_ready"}
OUTSIDE = {"serial::fail"}


def ways_in(text: str) -> list[str]:
    """What is wrong with the native part of the file: everything before its tests."""
    text, _, tests = text.partition("\n#[cfg(test)]\nmod tests {")
    code = "\n".join(line for line in text.splitlines() if not line.lstrip().startswith("//")) + "\n"
    found = [] if tests.find("\n}\n") == len(tests) - 3 else ["code after the tests"]
    for own in OWN:
        if code.count(own) != 1:
            found.append(f"not exactly once: {own}")
        code = code.replace(own, "")
    for allowed, pattern in ((PARENT, r"\bsuper::(\w+(?:::\w+)*)"), (OUTSIDE, r"\bcrate::(\w+(?:::\w+)*)"),
                             (METHODS, r"\bstate\s*\.\s*(\w+)\s*\(")):
        found += sorted(set(re.findall(pattern, code)) - allowed)
    # An import of a parent or a path that the patterns above do not read.
    found += re.findall(r"\b(?:super|crate)\b(?!::\w)", re.sub(r"\bpub\(super\)", "pub", code))
    found += re.findall(r"\buse\s+(?:super|crate)\b.*", code)
    # Another name for the state of the kernel, which the pattern for its methods would not see.
    found += re.findall(r"\bstate\b(?!\s*\.|: &mut super::State\b|, slot, args|\")", code)
    found += re.findall(r"(?<!\bstate: &mut )\bsuper::State\b|\bmod\b|\binclude\w*!", code)
    found += re.findall(r"\bengine\s*\(|\bENGINE\b|\bunsafe\b|\bmut\s+(?:\w+::)*Engine\b|\bmacro_rules\b", code)
    return found


class WaitReadsAuthority(unittest.TestCase):
    def setUp(self):
        self.text = SOURCE.read_text(encoding="utf-8")

    def test_the_source_has_one_way_in_and_it_only_reads(self):
        self.assertEqual(ways_in(self.text), [])

    def test_every_other_way_is_found(self):
        place = "    let pid = state.processes[slot].pid;\n"
        self.assertIn(place, self.text)
        for line in ("let _ = super::m4::engine().close(pid, 1);", "let f = super::m4::engine; f().close(pid, 1).ok();",
                     "super::m4::evidence().calls += 1;", "super::m4::plant_authority_change();",
                     "super::m4::process_exit(pid);", "super::supervisor::stop(state, pid);", "super::process_exit(pid);",
                     "crate::m2::m3::m4::process_exit(pid);", "state.cleanup(slot);", "use super::m4;", "use super::*;",
                     "use crate::m2::m3::*;", "use super::{m4::engine as other};", "let e = m4::engine();",
                     "let e: &mut Engine = other();", "fn other(e: &mut capability_core::Engine) {}",
                     "let s = &mut *state; s.cleanup(slot);",
                     "let f = |s: &mut super::State| s.cleanup(slot);", "other(state);", "mod other;", 'include!("x.rs");',
                     "unsafe { write(p) };", 'let s = "//"; super::m4::engine().close(pid, 1).ok();'):
            with self.subTest(line):
                self.assertNotEqual(ways_in(self.text.replace(place, f"{place}    {line}\n", 1)), [])

        after = self.text + "\nfn other() { super::m4::engine().close(1, 1).ok(); }\n"
        self.assertNotEqual(ways_in(after), [])


if __name__ == "__main__":
    unittest.main()
