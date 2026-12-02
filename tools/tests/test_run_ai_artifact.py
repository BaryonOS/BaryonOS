"""HOST_ONLY serial-parser counterexamples for run_ai_artifact; generated text is no native evidence."""
import hashlib
from pathlib import Path
import struct
import sys
import tempfile
import unittest
import unittest.mock
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_ai_artifact as gate
from common import DEVICE_EXECUTION_MARKER, EXPECTED_ACPI_MARKER

DIGEST = "ab" * 32


def fixture(digest=DIGEST, private=300, free=49062, edit=None):
    boot = list(gate.BOOT)
    at = boot.index("KS-02:PASS") + 1
    boot[at:at] = [EXPECTED_ACPI_MARKER, DEVICE_EXECUTION_MARKER]
    values = {"AIART:HOLDER_PRIVATE_FRAMES:#": f"AIART:HOLDER_PRIVATE_FRAMES:{private:020d}",
              "AIART:FREE_FRAMES:#": f"AIART:FREE_FRAMES:{free:020d}"}
    lines = [values.get(line, line) for line in gate.expected_lines(digest)]
    if edit:
        edit(lines)
    return "\n".join(["noise before handoff"] + boot + lines) + "\n"


class Pattern(unittest.TestCase):
    def test_pattern_and_layout_constants(self):
        self.assertEqual(gate.pattern(0), 0xA5A5_5A5A_C3C3_3C3C)
        self.assertEqual(gate.pattern(1), 0x9E37_79B9_7F4A_7C15 ^ 0xA5A5_5A5A_C3C3_3C3C)
        self.assertEqual(gate.LENGTH, 3071 * 4096 + 8)
        self.assertEqual(-(-gate.LENGTH // 4096), gate.PAGES)
        self.assertGreater(gate.PAGES, gate.USER_QUOTA)
        self.assertEqual(gate.TABLES, 7)
        self.assertEqual(gate.READ_CALLS, 193)

    def test_digest_is_sha256_of_the_little_endian_words(self):
        small = struct.pack("<3Q", gate.pattern(0), gate.pattern(1), gate.pattern(2))
        self.assertEqual(gate.artifact_bytes(24), small)
        self.assertEqual(gate.reference_digest(24), hashlib.sha256(small).hexdigest())
        with self.assertRaises(ValueError):
            gate.artifact_bytes(12)


class SerialParser(unittest.TestCase):
    def test_complete_fixture_only_tests_the_parser(self):
        observed = gate.validate_sequence(fixture(), DIGEST)
        self.assertEqual(observed["holder_private_frames"], 300)
        self.assertEqual(observed["free_frames_after_cleanup"], 49062)

    def test_failed_reordered_truncated_or_extra_output_is_rejected(self):
        def swap(lines):
            i = lines.index("AIART:WRITE_FAULTS:PASS")
            lines[i], lines[i + 1] = lines[i + 1], lines[i]
        bad = [fixture().replace("AIART:PASS", "AIART:FAIL:X"),
               fixture(edit=swap),
               fixture(edit=lambda lines: lines.pop()),
               fixture(edit=lambda lines: lines.append("AIART:PASS")),
               fixture(edit=lambda lines: lines.remove("AIART:DUAL_RIGHT_REFUSED:PASS")),
               fixture(edit=lambda lines: lines.remove("AIART:APP_GRANT_REFUSED:PASS")),
               fixture().replace("KERNEL:PANIC", "x") + "PANIC\n"]
        for stdout in bad:
            with self.assertRaises(ValueError):
                gate.validate_sequence(stdout, DIGEST)

    def test_wrong_values_are_rejected(self):
        replacements = [
            (f"AIART:LINK:LINKS:{1:020d}", f"AIART:LINK:LINKS:{2:020d}"),
            (f"AIART:FAULT:CODE:{7:020d}", f"AIART:FAULT:CODE:{6:020d}"),
            (f"AIART:FAULT:CR2:{gate.BASE:020d}", f"AIART:FAULT:CR2:{gate.BASE + 4096:020d}"),
            (f"AIART:ZERO_PAGES:{gate.PAGES:020d}", f"AIART:ZERO_PAGES:{gate.PAGES - 1:020d}"),
            (f"AIART:READ_PLAN_PAGES:{17:020d}", f"AIART:READ_PLAN_PAGES:{16:020d}"),
            (f"AIART:UNLINKS:{5:020d}", f"AIART:UNLINKS:{4:020d}"),
            (f"AIART:UNLINK:CAUSE=CLOSE:LINKS:{0:020d}", f"AIART:UNLINK:CAUSE=CLOSE:LINKS:{1:020d}"),
            (f"AIART:SCANNED_WORDS:{gate.LENGTH // 8:020d}", f"AIART:SCANNED_WORDS:{0:020d}"),
        ]
        for old, new in replacements:
            stdout = fixture()
            self.assertIn(old, stdout)
            with self.assertRaises(ValueError):
                gate.validate_sequence(stdout.replace(old, new, 1), DIGEST)

    def test_digest_quota_and_free_frames_are_checked(self):
        with self.assertRaises(ValueError):
            gate.validate_sequence(fixture(digest="cd" * 32), DIGEST)
        with self.assertRaises(ValueError):
            gate.validate_sequence(fixture(private=gate.USER_QUOTA), DIGEST)
        with self.assertRaises(ValueError):
            gate.validate_sequence(fixture(free=0), DIGEST)
        with self.assertRaises(ValueError):
            gate.validate_sequence(fixture(), "AB" * 32)

    def test_failure_before_the_guarded_run_removes_an_earlier_result(self):
        with tempfile.TemporaryDirectory() as temp:
            stale = Path(temp) / "native-ai-artifact-result.json"
            stale.write_text('{"passed": true}\n')
            with unittest.mock.patch.object(gate, "BUILD", Path(temp)), unittest.mock.patch.object(gate, "ROOT", Path(temp).resolve()), \
                    unittest.mock.patch.object(gate, "private_path", side_effect=lambda path, **_: path), \
                    unittest.mock.patch.object(gate, "source_hash", return_value="0" * 64), \
                    unittest.mock.patch.object(gate, "validate_build", side_effect=ValueError("stale build")):
                with self.assertRaises(ValueError):
                    gate.run_ai_artifact()
            self.assertFalse(stale.exists())


if __name__ == "__main__":
    unittest.main()
