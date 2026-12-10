"""HOST_ONLY serial-parser counterexamples for run_ai_job; generated text is no native evidence."""
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_ai_job as gate
from run import is_success
from common import DEVICE_EXECUTION_MARKER, EXPECTED_ACPI_MARKER

BITS = [(0x3f800000 + 7 * i) & 0xffffffff for i in range(64)]
FORWARD = {"tokens": [72, 101, 108, 108, 111, 33], "macs": 164352, "digest": 13890032472379265390,
           "argmax": [139, 133, 22, 22, 22, 22], "corrupt_digest": 3823736197571620700}
ORACLE = {"macs": 4992, "digest": 17951869293258106953, "argmax": [6, 6, 6, 6], "bits": BITS, "forward": FORWARD}


def run_lines(number, start, end, bits=BITS, irqs=25, forward=None):
    values = {"ITERATIONS": 2101, "START_TICKS": start, "END_TICKS": end, "TIMER_IRQS": irqs, "MACS": 4992,
              "DIGEST": ORACLE["digest"], "ARGMAX": int.from_bytes(bytes([6, 6, 6, 6]), "little"),
              "FORWARD_DIGEST": FORWARD["digest"], "FORWARD_ARGMAX": int.from_bytes(bytes(FORWARD["argmax"]), "little"),
              "FORWARD_CORRUPT_DIGEST": FORWARD["corrupt_digest"], "FORWARD_MACS": FORWARD["macs"],
              "FORWARD_START_TICKS": start - 1, "FORWARD_END_TICKS": start, "FORWARD_REPS": 32, **(forward or {})}
    values.update({f"BITS{i:02d}": bits[2 * i] | (bits[2 * i + 1] << 32) for i in range(32)})
    return ([f"AIJOB:RUN{number}:{marker}" for marker in gate.RUN_MARKERS]
            + [f"AIJOB:RUN{number}:{name}:{values[name]:020d}" for name in gate.RUN_FIELDS])


def fixture(run2_bits=BITS, totals=None, run2_irqs=25, run2_forward=None):
    boot = list(gate.BOOT)
    at = boot.index("KS-02:PASS") + 1
    boot[at:at] = [EXPECTED_ACPI_MARKER, DEVICE_EXECUTION_MARKER]
    values = {"RUNS": 2, "SLOT_REUSES": 1, "TIMER_A": 50, "TIMER_B": 57, "TIMER_IRQS": 107,
              "SYSCALL_CALLS": 545, "SAVES": 652, "RESTORES": 652, "BASELINE_FRAMES": 49063,
              "FREE_FRAMES": 49063, "CONTEXT_BYTES_WIPED": 8192, **(totals or {})}
    lines = (["noise before handoff"] + boot + ["AIJOB:MANIFEST:PASS"] + run_lines(1, 1, 51)
             + ["AIJOB:SURVIVOR:PASS", "AIJOB:SLOT_REUSE:PASS"] + run_lines(2, 56, 106, run2_bits, run2_irqs, run2_forward)
             + [f"AIJOB:{name}:{values[name]:020d}" for name in gate.TOTAL_FIELDS] + list(gate.END))
    return "\n".join(lines) + "\n"


class SerialParser(unittest.TestCase):
    def test_complete_fixture_only_tests_the_parser(self):
        observed = gate.validate_sequence(fixture(), ORACLE)
        self.assertEqual([run["ticks"] for run in observed["runs"]], [50, 50])
        self.assertEqual(observed["runs"][0]["macs_per_second"], 4992 * 2101 * 100 // 50)
        self.assertEqual(observed["runs"][1]["bits"], BITS)

    def test_one_flipped_bit_in_run_two_is_rejected(self):
        bits = list(BITS)
        bits[17] ^= 1
        with self.assertRaises(ValueError):
            gate.validate_sequence(fixture(run2_bits=bits), ORACLE)

    def test_oracle_mismatch_is_rejected(self):
        with self.assertRaises(ValueError):
            gate.validate_sequence(fixture(), {**ORACLE, "digest": ORACLE["digest"] ^ 1})

    def test_forward_pass_reported_and_timed(self):
        forward = gate.validate_sequence(fixture(), ORACLE)["runs"][1]["forward"]
        self.assertEqual(forward["argmax"], FORWARD["argmax"])
        self.assertEqual(forward["ticks"], 1)
        self.assertEqual(forward["microseconds_per_token"], 10_000 // (32 * 6))

    def test_forward_mismatch_or_missing_corruption_is_rejected(self):
        # R5a negative cases: native forward output that differs from the host
        # oracle, a corrupted run equal to the clean one, or a fixed answer.
        for run2 in ({"FORWARD_DIGEST": FORWARD["digest"] ^ 1},
                     {"FORWARD_CORRUPT_DIGEST": FORWARD["digest"]},
                     {"FORWARD_MACS": 0},
                     {"FORWARD_ARGMAX": int.from_bytes(bytes([139, 133, 22, 22, 22, 23]), "little")},
                     {"FORWARD_ARGMAX": int.from_bytes(bytes([139, 133, 22, 22, 22, 22, 1]), "little")},
                     {"FORWARD_REPS": 0},
                     {"FORWARD_END_TICKS": 57}):
            with self.subTest(run2=run2), self.assertRaises(ValueError):
                gate.validate_sequence(fixture(run2_forward=run2), ORACLE)
        for oracle in ({**ORACLE, "forward": {**FORWARD, "corrupt_digest": FORWARD["digest"]}},
                       {**ORACLE, "forward": {**FORWARD, "argmax": []}},
                       {key: value for key, value in ORACLE.items() if key != "forward"}):
            with self.assertRaises(ValueError):
                gate.validate_sequence(fixture(), oracle)
        text = fixture()
        for bad in (text.replace("AIJOB:RUN2:FORWARD:CORRUPTION_DETECTED\n", ""),
                    text.replace("AIJOB:FORWARD:PASS\n", "")):
            with self.subTest(bad=bad[-80:]), self.assertRaises(ValueError):
                gate.validate_sequence(bad, ORACLE)

    def test_failed_unknown_reordered_or_truncated_output_is_rejected(self):
        text = fixture()
        for bad in (text.replace("AIJOB:PASS\n", "AIJOB:FAIL:LIFECYCLE\n"),
                    text.replace("AIJOB:SLOT_REUSE:PASS\n", ""),
                    text.replace("AIJOB:SURVIVOR:PASS\nAIJOB:SLOT_REUSE:PASS\n",
                                 "AIJOB:SLOT_REUSE:PASS\nAIJOB:SURVIVOR:PASS\n"),
                    text + "AIJOB:EXTRA:PASS\n",
                    text.removesuffix("M1:PASS\n"),
                    text.replace("AIJOB:RUN1:MACS:", "AIJOB:RUN1:MACS:1")):
            with self.subTest(bad=bad[-80:]), self.assertRaises(ValueError):
                gate.validate_sequence(bad, ORACLE)

    def test_missing_or_reordered_refusal_markers_are_rejected(self):
        # R9: a run without all three refusal outcomes, or with them out of order, is no pass.
        text = fixture()
        for bad in (text.replace("AIJOB:RUN1:REFUSED:CONTEXT_LIMIT\n", ""),
                    text.replace("AIJOB:RUN2:CANCELLED\n", ""),
                    text.replace("AIJOB:RUN1:REFUSED:CONTEXT_LIMIT\nAIJOB:RUN1:CANCELLED\n",
                                 "AIJOB:RUN1:CANCELLED\nAIJOB:RUN1:REFUSED:CONTEXT_LIMIT\n"),
                    text.replace("AIJOB:RUN2:CANCELLED\n", "AIJOB:RUN2:CANCELLED\nAIJOB:RUN2:CANCELLED\n"),
                    text.replace("AIJOB:RUN1:REFUSED:MEMORY_QUOTA\n", ""),
                    text.replace("AIJOB:RUN2:CANCELLED\nAIJOB:RUN2:REFUSED:MEMORY_QUOTA\n",
                                 "AIJOB:RUN2:REFUSED:MEMORY_QUOTA\nAIJOB:RUN2:CANCELLED\n")):
            with self.subTest(bad=bad[-80:]), self.assertRaises(ValueError):
                gate.validate_sequence(bad, ORACLE)

    def test_required_markers_include_both_refusals_per_run(self):
        for marker in ("AIJOB:RUN1:REFUSED:CONTEXT_LIMIT", "AIJOB:RUN1:CANCELLED",
                       "AIJOB:RUN2:REFUSED:CONTEXT_LIMIT", "AIJOB:RUN2:CANCELLED",
                       "AIJOB:RUN1:REFUSED:MEMORY_QUOTA", "AIJOB:RUN2:REFUSED:MEMORY_QUOTA",
                       "AIJOB:RUN1:FORWARD:CORRUPTION_DETECTED", "AIJOB:RUN2:FORWARD:CORRUPTION_DETECTED",
                       "AIJOB:FORWARD:PASS"):
            self.assertIn(marker, gate.REQUIRED)
        self.assertFalse(any(word in marker for marker in gate.REQUIRED for word in gate.FORBIDDEN))
        # run_guest matches REQUIRED in serial order against the complete fixture.
        self.assertTrue(is_success(33, fixture(), required_markers=gate.REQUIRED, expected_exit=33,
                                        forbidden_markers=gate.FORBIDDEN))

    def test_inconsistent_counts_are_rejected(self):
        for totals in ({"SAVES": 653}, {"RESTORES": 651}, {"FREE_FRAMES": 49062},
                       {"TIMER_IRQS": 108}, {"SLOT_REUSES": 0}, {"TIMER_B": 1, "TIMER_IRQS": 51},
                       {"TIMER_A": 49, "TIMER_IRQS": 106}):
            with self.subTest(totals=totals), self.assertRaises(ValueError):
                gate.validate_sequence(fixture(totals=totals), ORACLE)

    def test_run_without_job_preemption_is_rejected(self):
        # The job can reach its duration by yielding while every tick lands on the canary.
        with self.assertRaises(ValueError):
            gate.validate_sequence(fixture(run2_irqs=2, totals={"TIMER_A": 27, "TIMER_IRQS": 84}), ORACLE)


class StaleResult(unittest.TestCase):
    def test_failure_before_the_guarded_run_removes_an_earlier_result(self):
        (gate.ROOT / "build").mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(dir=gate.ROOT / "build") as temp:
            stale = Path(temp) / "native-ai-job-result.json"
            stale.write_text('{"passed": true}\n')
            with mock.patch.object(gate, "BUILD", Path(temp)), \
                    mock.patch.object(gate, "source_hash", return_value="0" * 64), \
                    mock.patch.object(gate, "validate_build", side_effect=ValueError("stale build")):
                with self.assertRaises(ValueError):
                    gate.run_ai_job()
            self.assertFalse(stale.exists())


if __name__ == "__main__":
    unittest.main()
