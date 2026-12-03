"""Host-only parser tests for the K05 runner. Synthetic transcripts here are
never emulator evidence; they pin that the verdict rejects what it must."""
from __future__ import annotations
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import run_supervisor as rs  # noqa: E402


ONE = f"{1:020d}"
CYCLE = [f"CYCLE:BEGIN:{ONE}", f"MEM:CYCLE:{ONE}:FREE=903:BASE=1000:USED=97",
         f"MEM:PROC:{ONE}:0:ROLE=4294967295:COMMITTED=30:KERNEL=4:TABLES=5",
         f"MEM:PROC:{ONE}:1:ROLE=1:COMMITTED=20:KERNEL=4:TABLES=5",
         f"MEM:PROC:{ONE}:3:ROLE=0:COMMITTED=20:KERNEL=4:TABLES=5"]


def transcript(case: str, values: dict[str, int], extra: str = "", cycle=None) -> str:
    lines = list(rs.BOOT) + ["SUPERVISOR:MANIFEST:PASS", "SUPERVISOR:READY"]
    lines += (CYCLE if case == "cycle-memory" else []) if cycle is None else cycle
    lines += [f"SUPERVISOR:{key}:{value:020d}" for key, value in values.items()]
    lines += [f"SUPERVISOR:CASE:{rs.CASE_MARKER[case]}:PASS", "SUPERVISOR:RESOURCES:PASS",
              "SUPERVISOR:PASS", "M1:PASS"]
    return "\n".join(lines) + ("\n" + extra if extra else "") + "\n"


def good(case: str) -> dict[str, int]:
    values = dict(rs.EXPECT[case])
    values.update(rs.AT_LEAST[case])
    values.setdefault("TICKS", 1234)
    return values


class Numbers(unittest.TestCase):
    def test_numbers_require_twenty_digits_and_reject_duplicates(self):
        self.assertEqual(rs.numbers("SUPERVISOR:SPAWNS:00000000000000000003\n"), {"SPAWNS": 3})
        self.assertEqual(rs.numbers("SUPERVISOR:SPAWNS:3\n"), {})
        with self.assertRaises(ValueError):
            rs.numbers("SUPERVISOR:SPAWNS:00000000000000000003\nSUPERVISOR:SPAWNS:00000000000000000004\n")

    def test_every_case_has_a_marker_and_expectations(self):
        for case in rs.FEATURE:
            self.assertIn(case, rs.CASE_MARKER)
            self.assertIn(case, rs.EXPECT)
            self.assertIn(case, rs.AT_LEAST)
            self.assertEqual(rs.expected_markers(case)[-1], "M1:PASS")


class Verdict(unittest.TestCase):
    def test_complete_transcripts_pass_for_every_case(self):
        for case in rs.FEATURE:
            found = rs.evaluate(case, transcript(case, good(case)), 33, False)
            self.assertEqual(found["TICKS"], 1234)

    def test_failure_marker_rejects_even_with_all_pass_markers(self):
        text = transcript("normal", good("normal"), "SUPERVISOR:FAIL:LATE")
        with self.assertRaisesRegex(ValueError, "failure marker"):
            rs.evaluate("normal", text, 33, False)
        text = transcript("normal", good("normal"), "M2:PANIC_LINE:0000000012")
        with self.assertRaisesRegex(ValueError, "failure marker"):
            rs.evaluate("normal", text, 33, False)

    def test_wrong_exit_timeout_and_marker_order_reject(self):
        text = transcript("quota", good("quota"))
        with self.assertRaisesRegex(ValueError, "raw exit"):
            rs.evaluate("quota", text, 35, False)
        with self.assertRaisesRegex(ValueError, "raw exit"):
            rs.evaluate("quota", text, 33, True)
        reordered = text.replace("SUPERVISOR:READY\n", "").replace("SUPERVISOR:PASS\n",
                                                                   "SUPERVISOR:PASS\nSUPERVISOR:READY\n")
        with self.assertRaisesRegex(ValueError, "marker sequence"):
            rs.evaluate("quota", reordered, 33, False)
        with self.assertRaisesRegex(ValueError, "marker sequence"):
            rs.evaluate("crash", transcript("normal", good("normal")), 33, False)

    def test_each_expected_number_is_load_bearing(self):
        for case in rs.FEATURE:
            for key in rs.EXPECT[case]:
                values = good(case)
                values[key] += 1
                with self.assertRaisesRegex(ValueError, key):
                    rs.evaluate(case, transcript(case, values), 33, False)
            for key, minimum in rs.AT_LEAST[case].items():
                values = good(case)
                values[key] = minimum - 1
                with self.assertRaisesRegex(ValueError, key):
                    rs.evaluate(case, transcript(case, values), 33, False)
            values = good(case)
            del values["TICKS"]
            with self.assertRaisesRegex(ValueError, "tick budget"):
                rs.evaluate(case, transcript(case, values), 33, False)

    def test_missing_number_rejects(self):
        values = good("denied")
        del values["DENIED_TOTAL"]
        with self.assertRaisesRegex(ValueError, "DENIED_TOTAL"):
            rs.evaluate("denied", transcript("denied", values), 33, False)

    def test_wait_cannot_reuse_normal_evidence_or_invent_idle_ticks(self):
        with self.assertRaises(ValueError):
            rs.evaluate("wait", transcript("normal", good("normal")), 33, False)
        values = good("wait")
        values["WAIT_IDLE_IRQS"] = values["TICKS"] + 1
        with self.assertRaisesRegex(ValueError, "IRQ count"):
            rs.evaluate("wait", transcript("wait", values), 33, False)


class Cycle(unittest.TestCase):
    """FR-R02 #749 slice 1: the cycle lines exist exactly in the cycle-memory case."""

    def check(self, lines, error=None, case="cycle-memory"):
        text = transcript(case, good(case), cycle=lines)
        if error is None:
            return rs.evaluate(case, text, 33, False)
        with self.assertRaisesRegex(ValueError, error):
            rs.evaluate(case, text, 33, False)

    def test_one_cycle_passes_and_reports_its_memory(self):
        found = self.check(CYCLE)
        self.assertEqual((found["MEM_USED"], found["MEM_PROCESSES"], found["MEM_PROCESS_FRAMES"]),
                         (97, 3, 97))

    def test_order_fault_restart_and_stray_lines_reject(self):
        self.check(CYCLE + ["CYCLE:ORDER_FAULT"], "cycle sequence")
        self.check(CYCLE[:1] + CYCLE, "cycle sequence")  # a restart printed a second BEGIN
        self.check(CYCLE[:2], "cycle sequence")
        self.check([], "cycle sequence")
        self.check(CYCLE, "outside the cycle-memory", case="normal")
        self.check(["CYCLE:ORDER_FAULT"], "outside the cycle-memory", case="crash")

    def test_memory_lines_are_checked(self):
        self.check([CYCLE[0], CYCLE[1].replace("USED=97", "USED=96"), *CYCLE[2:]], "USED")
        leak = CYCLE[1].replace("FREE=903", "FREE=902").replace("USED=97", "USED=98")
        self.check([CYCLE[0], leak, *CYCLE[2:]], "live processes")
        self.check(CYCLE[:2] + [CYCLE[3], CYCLE[2], CYCLE[4]], "slots")
        self.check(CYCLE[:4] + [CYCLE[4].replace("ROLE=0", "ROLE=1")], "roles")
        self.check(CYCLE[:4] + [CYCLE[4].replace(ONE, f"{2:020d}")], "cycle sequence")
        self.check(CYCLE + [CYCLE[4].replace(":3:", ":4:")], "roles")

    def test_cycle_memory_has_no_smp_profile(self):
        self.assertNotIn("cycle-memory", rs.SMP_FEATURE)
        with self.assertRaises(ValueError):
            rs.run_supervisor("cycle-memory", smp=True)


if __name__ == "__main__":
    unittest.main()
