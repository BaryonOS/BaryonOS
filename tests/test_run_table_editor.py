"""A-FMT-1 / FR-A14 step 1: host checks of the table-editor smoke contract.

These tests check the key script, the expected snapshot outcome, the shared
oracle contract with the Rust fixture and the build opt-in; they never claim a
guest run. The native evidence is tools/run_table_editor.py --smoke.
"""
import os
import re
import sys
from pathlib import Path
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import build
import run_table_editor as table

FIXTURE = Path(table.ROOT) / "sdk/examples/table-editor/tests/native_fixture.rs"
# QEMU qcode -> ui_core::PhysicalKey name used by the Rust fixture.
QCODES = {"down": "Down", "right": "Right", "1": "Digit1", "2": "Digit2", "ret": "Enter",
          "x": "X", "esc": "Escape", "insert": "Insert"}


class SmokeContract(unittest.TestCase):
    def test_script_matches_the_host_fixture_script(self):
        source = FIXTURE.read_text()
        body = re.search(r"const SCRIPT: \[PhysicalKey; (\d+)\] = \{.*?\[(.*?)\]", source, re.S)
        self.assertIsNotNone(body)
        keys = [key.strip() for key in body[2].split(",") if key.strip()]
        self.assertEqual(int(body[1]), len(table.SCRIPT))
        self.assertEqual(keys, [QCODES[key] for key in table.SCRIPT])

    def test_expected_outcome_matches_the_host_fixture_assertions(self):
        source = FIXTURE.read_text()
        e = table.EXPECTED
        self.assertIn(f"editor.cursor(), ({e['CURRENT']}, {e['CARET']})", source)
        self.assertIn(f"(editor.edits(), editor.refusals()), ({e['EVALUATIONS']}, {e['FAILURES']})", source)
        self.assertIn(f"editor.table().columns()), ({e['ANSWER_LOW']}, {e['ANSWER_HIGH']})", source)
        self.assertEqual(e["ACTIVE"], 0)

    def test_outcome_reads_only_expected_fields_and_detects_differences(self):
        snapshot = {**table.EXPECTED, "READY": 1, "GEN": 9}
        self.assertEqual(table.outcome(snapshot), table.EXPECTED)
        self.assertNotEqual(table.outcome({**snapshot, "FAILURES": 0}), table.EXPECTED)
        self.assertNotEqual(table.outcome({"READY": 1}), table.EXPECTED)

    def test_missing_progress_counts_as_zero(self):
        raw = b"WINDOW:CALCULATOR:KEYS:00000000000000000004\n"
        self.assertEqual(table.last_number(raw, "WINDOW:CALCULATOR:KEYS"), 4)
        self.assertEqual(table.last_number(raw, "WINDOW:CALCULATOR:INPUT_ACKS"), 0)

    def test_oracle_body_is_the_calculator_slot_body(self):
        self.assertEqual(table.CALCULATOR_BODY[2:], (320, 484))
        self.assertIn("const BODY: (u32, u32) = (320, 484);", FIXTURE.read_text())


class FormatAppOptIn(unittest.TestCase):
    def test_table_editor_needs_the_window_session_profile(self):
        with patch.dict(os.environ, {"NOS_FORMAT_APP": "table-editor"}), \
                patch.object(build, "source_hash", return_value="0" * 64), \
                patch.object(build, "ensure_lockfile"), \
                patch.object(build, "run_logged") as run_logged:
            with self.assertRaisesRegex(ValueError, "NOS_FORMAT_APP"):
                build.build(None, None)
            run_logged.assert_not_called()


if __name__ == "__main__":
    unittest.main()
